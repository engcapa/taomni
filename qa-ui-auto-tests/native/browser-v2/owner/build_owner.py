"""Link a separate QA owner against the verified desktop release, never replace taomni."""
from __future__ import annotations

import json
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
import tempfile


HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
LINUX = HERE.parent / "linux"
OWNER_SCRIPTS = (HERE / "desktop_control.py", HERE / "broker_scope.py",
                 HERE / "service_view.py", HERE / "windowless_frame.py", HERE / "zygote_scope.py",
                 LINUX / "service_scope.py")
sys.path.insert(0, str(LINUX))

import desktop_support
from distribution import digest, index_hash, regular, relative, require
from runtime_image import check_root
from signed_package import PROFILE, REVIEWED


# Cargo 1.98.0 on Linux x86_64 retains the little-endian dependency
# selector used by 1.94. Keep the extra toolchain specific to the
# ordinary desktop pair. The SDK launchers have their own review.
RUSTC_198 = "rustc 1.98.0 (88d9e12ae 2026-08-18)"
CARGO_198 = "cargo 1.98.0 (797e8a9bc 2026-08-05)"
FINGERPRINT_198 = 2467252760697041086


def compiler_supported(rustc, evidence, *, sdk=False) -> bool:
    if isinstance(rustc, str) and rustc.startswith("rustc 1.94."):
        return evidence is None
    return (not sdk and rustc == RUSTC_198 and type(evidence) is dict
            and type(evidence.get("rustcFingerprint")) is int
            and evidence == {"cargo": CARGO_198, "rustcFingerprint": FINGERPRINT_198})


def compiler_evidence(toolchain: str, product: dict, deps: dict, *, sdk: bool):
    evidence = None
    if toolchain == RUSTC_198:
        cargo = subprocess.check_output(["cargo", "-V"], text=True).strip()
        evidence = {"cargo": cargo, "rustcFingerprint": product["rustc"]}
        for name, archive in deps.items():
            package = "taomni" if name == "taomni_lib" else name
            selector = archive.stem.rsplit("-", 1)[1]
            marker = archive.parents[1] / ".fingerprint" / (package + "-" + selector) / ("lib-" + name + ".json")
            regular(marker)
            require(json.loads(marker.read_bytes())["rustc"] == product["rustc"],
                    "mixed release compiler fingerprints")
    require(compiler_supported(toolchain, evidence, sdk=sdk), "unsupported Cargo fingerprint version")
    return evidence


def fingerprint(binary: Path) -> dict:
    """Only the actual hard-linked Cargo product determines the dependency graph."""
    release = binary.parent
    require(binary.name == "taomni" and release.name == "release"
            and release.parent.name == "qa-ui-auto", "wrong desktop product")
    matches = [p for p in (release / "deps").glob("taomni-*")
               if re.fullmatch(r"taomni-[0-9a-f]{16}", p.name)
               and stat.S_ISREG(p.lstat().st_mode) and binary.samefile(p)]
    require(len(matches) == 1, "ambiguous desktop artifact")
    path = release / ".fingerprint" / matches[0].name / "bin-taomni.json"
    regular(path)
    return json.loads(path.read_bytes())


def crate(release: Path, data: dict, name: str) -> Path:
    package = {"taomni_lib": "taomni", "libc": "libc", "sha2": "sha2", "serde_json": "serde_json",
               "taomni_plugin_api": "taomni-plugin-api",
               "taomni_profile_locks": "taomni-profile-locks", "base64": "base64",
               "minisign_verify": "minisign-verify"}[name]
    values = [item[3] for item in data["deps"] if item[1] == name]
    require(len(values) == 1 and type(values[0]) is int and 0 < values[0] < 2**64,
            "missing dependency identity")
    # Cargo 1.94 stores its build fingerprint as little endian hex. It is
    # only a selector. Hash the actual release archive separately below.
    token = values[0].to_bytes(8, "little").hex()
    selected = []
    for marker in (release / ".fingerprint").glob(package + "-*/lib-" + name):
        prefix = marker.parent.name
        if (re.fullmatch(package + "-[0-9a-f]{16}", prefix)
                and stat.S_ISREG(marker.lstat().st_mode) and marker.read_text() == token):
            selected.append(release / "deps" / ("lib" + name + "-" + prefix[-16:] + ".rlib"))
    require(len(selected) == 1, "ambiguous dependency archive")
    result = selected[0]
    info = regular(result)
    require(result.resolve() == result and info.st_uid == os.getuid()
            and not info.st_mode & 0o022, "untrusted release archive")
    return result


def desktop(root: Path) -> tuple[Path, dict]:
    require(root.resolve() == root and (root / "src-tauri/Cargo.lock").is_file(),
            "use the checkout that built the QA application")
    sys.path.insert(0, str(root / ".agents/skills/qa-ui-auto/scripts"))
    import native_build
    require(native_build.ROOT.resolve() == root, "wrong release checker")
    binary = native_build.qa_binary(release=True)
    record = native_build.verify_identity(binary)
    require(record["identifier"] == PROFILE, "not the QA app")
    inputs = native_build.build_inputs(release=True, rdp_probe=False)
    require(native_build.check_build(release=True, inputs=inputs)["reusable"], "stale QA app")
    return binary, {name: record[name] for name in ("identifier", "binary_sha256", "source_sha256")}


def sources(root: Path) -> dict:
    host = Path("src-tauri/src/plugin/host")
    result = {p.name: digest(p) for p in HERE.iterdir() if p.suffix in {".py", ".rs", ".sh"}}
    for name in ("containment.rs", "containment_linux.rs", "termination_unix.rs", "watchdog_unix.rs"):
        local = ROOT / host / name
        require(digest(local) == digest(root / host / name), "different process adapter")
        result[str(host / name)] = digest(local)
    return result


def harness() -> dict:
    from offline import private_mounts
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        private_mounts(root)
        deployed = {p.name: p for p in (root / "harness").iterdir()}
        deployed.update({path.name: path for path in OWNER_SCRIPTS})
        return {name: {"bytes": regular(p).st_size, "sha256": digest(p)}
                for name, p in deployed.items()}


def inventory(cache: Path) -> dict:
    path = cache / ("candidate-" + REVIEWED[:20]) / "qa-inventory.json"
    regular(path)
    record = json.loads(path.read_bytes())
    require(index_hash(record) == REVIEWED and len(record["files"]) == 234,
            "unknown candidate inventory")
    return record["files"]


def launch_table(files: dict) -> str:
    rows = []
    for name, item in sorted(files.items()):
        require(relative(name) == name and re.fullmatch("[a-zA-Z0-9_+./-]+", name)
                and type(item["bytes"]) is int and 0 < item["bytes"] < 2**32
                and re.fullmatch("[0-9a-f]{64}", item["sha256"]), "invalid image row")
        rows.append(f'    ("{name}", {item["bytes"]}, "{item["sha256"]}"),')
    return "&[\n" + "\n".join(rows) + "\n]\n"


def build(root: Path, cache: Path, target: Path, *,
          sdk_package=None, update=None) -> tuple[Path, dict, desktop_support.Support]:
    check_root(target, executable=True)
    binary, record = desktop(root)
    product = fingerprint(binary)
    names = ["taomni_lib", "libc", "sha2"]
    require(update is None or sdk_package is not None, "unpaired SDK replacement")
    if sdk_package is not None:
        # The SDK mode uses a distinct, fixed build and no raw launch commands.
        sdk = HERE.parent / "sdk"
        sys.path.insert(0, str(sdk))
        import sdk_bundle
        require(Path(sdk_bundle.__file__).resolve() == sdk / "sdk_bundle.py", "wrong SDK reviewer")
        variant = sdk_package.candidate.record
        pin = index_hash(variant)
        control_pin = sdk_bundle.pinned(pin)
        require(sdk_bundle.version(variant) == control_pin.version, "unexpected SDK host build")
        require(sdk_package.rollback_until is None, "cannot recompile a live transition")
        if update is not None:
            require(control_pin == sdk_bundle.DISPLAY and update.pin == sdk_bundle.CPU
                    and sdk_package.root == update.root and sdk_package.public == update.public
                    and sdk_package.base["envelopeSha256"] != update.base["envelopeSha256"]
                    and update.rollback_until is None, "wrong cold SDK pair")
        files = variant["files"]
        names.extend(("taomni_plugin_api", "taomni_profile_locks", "serde_json", "base64", "minisign_verify"))
    else:
        files, pin = inventory(cache), REVIEWED
    deps = {name: crate(binary.parent, product, name) for name in names}
    hashes = {k: digest(v) for k, v in deps.items()}
    source = sources(root)
    toolchain = subprocess.check_output(["rustc", "-V"], text=True).strip()
    compiler = compiler_evidence(toolchain, product, deps, sdk=sdk_package is not None)
    # Do not modify Cargo artifacts, the default binary, or any QA receipt.
    out = target / "taomni"
    require(not os.path.lexists(out), "use a fresh owner directory")
    with tempfile.TemporaryDirectory(dir=target) as temp:
        table = Path(temp) / "inventory.inc"
        table.write_text(launch_table(files))
        scripts = Path(temp) / "harness.inc"
        control = harness()
        support = desktop_support.prepare(target, OWNER_SCRIPTS, control)
        scripts.write_text(launch_table(control))
        settings = Path(temp) / "settings.inc"
        settings.write_text(launch_table(support.config))
        env = dict(os.environ, OWNER_INVENTORY=str(table), OWNER_HARNESS=str(scripts),
                   OWNER_OFFLINE_SETTINGS=str(settings))
        for key in ("OWNER_SIGNED_UPDATE", "OWNER_UPDATE_INVENTORY"):
            env.pop(key, None)
        command = ["rustc", "--edition=2024", "--crate-name=linux_owner_qa",
                   "-Copt-level=2", "-Cdebug-assertions=yes", "-Cstrip=debuginfo",
                   "-Ldependency=" + str(binary.parent / "deps")]
        if sdk_package is not None:
            command.extend(("--cfg", "sdk_compare"))
            if control_pin in (sdk_bundle.OFFSCREEN, sdk_bundle.CPU):
                command.extend(("--cfg", "qa_windowless"))
            if control_pin == sdk_bundle.CPU:
                command.extend(("--cfg", "qa_cpu_view"))
            if update is not None:
                command.extend(("--cfg", "qa_sdk_switch"))
                replacement = Path(temp) / "update.inc"
                replacement.write_text(launch_table(update.candidate.record["files"]))
                next_identity = Path(temp) / "signed-update.json"
                next_identity.write_bytes(sdk_bundle.binding(update))
                env.update(OWNER_UPDATE_INVENTORY=str(replacement), OWNER_SIGNED_UPDATE=str(next_identity))
            identity = Path(temp) / "signed-module.json"
            identity.write_bytes(sdk_bundle.binding(sdk_package))
            env["OWNER_SIGNED_MODULE"] = str(identity)
        else:
            env.pop("OWNER_SIGNED_MODULE", None)
        for name, path in deps.items():
            command.extend(("--extern", f"{name}={path}"))
        with (target / "build.log").open("xb") as log:
            subprocess.run([*command, str(HERE / "main.rs"), "-o", str(out)], env=env,
                           cwd=root, check=True, timeout=600, stdout=log, stderr=subprocess.STDOUT)
    require(sources(root) == source and {k: digest(v) for k, v in deps.items()} == hashes
            and harness() == control and desktop(root) == (binary, record), "changed owner input")
    require(out.resolve() == out and regular(out).st_uid == os.getuid(), "wrong owner")
    support.verify(out)
    info = {"qaDesktop": record, "stagedSupport": True, "archives": hashes, "sources": source, "rustc": toolchain,
            "inventory": pin, "harness": control, "owner": digest(out)}
    if compiler is not None:
        info["compilerEvidence"] = compiler
    if update is not None:
        info["inventories"] = [pin, update.pin.inventory]
    with (target / "owner.json").open("x") as file:
        json.dump(info, file, sort_keys=True, indent=2)
    return out, info, support


if __name__ == "__main__":
    os.umask(0o077)
    root, cache, target = map(Path, sys.argv[1:])
    target.mkdir(mode=0o700)
    print(build(root, cache, target)[1]["owner"])
