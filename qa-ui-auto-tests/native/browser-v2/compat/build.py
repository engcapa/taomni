"""Create a disposable signed comparison pack, independent of release keys.

All QA key material is generated in memory. The isolated desktop accepts
only the exact pinned archive pair or its verified installation. No
request, URL, environment on the running desktop or test page selects a key.
"""
from __future__ import annotations

import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import secrets
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import uuid
import zipfile

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from linux_drm import snapshot as drm_snapshot
from runtime import (
    ROOT, MODULE, current, prepare, windows, inventory, canonical, digest, ordinary, require,
)

CORE = ROOT / "src-tauri"
NAME = "taomni-plugin-tao-browser"
SLUG = "tao-browser"
FIXTURE = "plugin::verify::compat::qa::"
SUFFIX = ".exe" if os.name == "nt" else ""
HOST = NAME + SUFFIX
BASE = json.loads((MODULE / "module.json").read_bytes())["version"]
UPDATE = "0.2.1"
LEGACY = "0.1.0"
V2 = "09d56900f503533c19b44feb0efe2f4d77de9b02"
LOOPBACK = dict(zip(("site", "tls", "reject", "proxy"), range(39187, 39191)))


def encode(raw: bytes) -> str:
    return base64.b64encode(raw).decode("ascii")


class Signer:
    def __init__(self):
        self._secret = Ed25519PrivateKey.generate()
        self._id = secrets.token_bytes(8)
        key = encode(b"Ed" + self._id + self._secret.public_key().public_bytes_raw())
        self.public = encode(f"untrusted comment: comparison QA only\n{key}\n".encode())

    def envelope(self, archive: Path, sha: str, version: str) -> bytes:
        require((version in (BASE, UPDATE) or version == LEGACY and current() == "windows-x86_64") and archive.name == "browser.taomni-plugin",
                "unrecognized comparison archive")
        comment = (f"id={NAME} version={version} platform={current()} "
                   f"coreApiVersion=1 sha256={sha}").encode("ascii")
        with archive.open("rb") as stream:
            hashed = hashlib.file_digest(stream, "blake2b").digest()
        signature = self._secret.sign(hashed)
        outer = self._secret.sign(signature + comment)
        self._secret.public_key().verify(signature, hashed)
        self._secret.public_key().verify(outer, signature + comment)
        return (f"untrusted comment: ephemeral comparison\n{encode(b'ED' + self._id + signature)}\n"
                f"trusted comment: {comment.decode()}\n{encode(outer)}\n").encode()


def workspace(scratch: Path) -> Path:
    """Use version tooling on a temporary copy. Never edit the checkout."""
    scratch.mkdir(mode=0o700)
    with tempfile.TemporaryFile() as checkout:
        subprocess.run(["git", "archive", "--format=tar", "HEAD", "src-tauri", "package.json"],
                       cwd=ROOT, stdout=checkout, check=True)
        checkout.seek(0)
        with tarfile.open(fileobj=checkout) as archive:
            archive.extractall(scratch, filter="data")
    subprocess.run(["node", "scripts/bump-version.mjs", "--target", SLUG,
                    "--repo-root", str(scratch), "--bump", "patch", "--skip-cargo"], cwd=ROOT, check=True)
    staged = scratch / "src-tauri"
    module = json.loads((staged / "plugins/tao-browser/module.json").read_bytes())
    require(module["version"] == UPDATE, "unexpected rehearsal version")
    # Only the package's own version may move. A dependency update would
    # invalidate the controlled comparison. Both builds below are locked.
    path = staged / "Cargo.lock"
    raw = path.read_text(encoding="utf-8")
    identity = f'name = "{NAME}"\nversion = "{BASE}"'
    require(raw.count(identity) == 1, "ambiguous plugin lock")
    path.write_text(raw.replace(identity, identity.replace(BASE, UPDATE)), encoding="utf-8")
    return staged


def compile_host(core: Path, target: Path, pin: str, *, workbench: bool, namespace=False, relay=False,
                 stock=False, local_drm="") -> Path:
    env = dict(os.environ, TAOMNI_CEF_RUNTIME_SHA256=pin, CARGO_TARGET_DIR=str(target))
    require(not any(env.get(key) for key in ("TAOMNI_CEF_WORKBENCH_PIN", "TAOMNI_CEF_COMPAT_PIN",
                                                "TAOMNI_CEF_COMPAT_UPGRADE_PIN", "TAOMNI_CEF_COMPAT_LEGACY_PIN")),
            "do not reuse a desktop pin while constructing a new host")
    env.pop("TAOMNI_LOCAL_DRM", None)
    if local_drm:
        require(stock and sys.platform == "linux" and local_drm == drm_snapshot(),
                "Local stock DRM ownership changed before host compilation")
        env["TAOMNI_LOCAL_DRM"] = local_drm
    if stock:
        require(not (workbench or namespace or relay) and not any(
            env.get(key) for key in ("TAOMNI_CEF_DATAGRAM_AUTHORITIES",
                                     "TAOMNI_CEF_WEB_COMPARISON", "TAOMNI_CEF_COMPARISON_CONTROLS")),
            "The desktop route cannot inherit a controlled transport or a WFP enrollment")
    if os.name == "nt":
        feature = "windows-cef-candidate" if workbench else "windows-cef-comparison"
        if stock:
            feature = "windows-cef-stock-comparison"
        if workbench:
            env.pop("TAOMNI_CEF_DATAGRAM_AUTHORITIES", None)
    else:
        require(not workbench, "the loopback workbench requires Windows")
        feature = "linux-namespace-comparison" if namespace else "posix-cef-candidate"
    if relay:
        require(not workbench and not namespace and sys.platform in ("darwin", "linux"),
                "Only an isolated POSIX comparison may use the relay host")
        feature = "posix-cef-relay-control"
    elif sys.platform == "linux" and not namespace:
        feature = "linux-stock-comparison"
    subprocess.run(["cargo", "build", "--release", "--locked", "-p", NAME,
                    "--features", feature], cwd=core, env=env, check=True)
    result = target / "release" / HOST
    require(result.is_file() and result.resolve() == result, "host binary missing")
    if sys.platform == "darwin":
        subprocess.run(["/usr/bin/codesign", "--force", "--sign", "-", "--timestamp=none",
                        "--identifier", "com.taomni.app.qa.browserhost", str(result)], check=True)
        subprocess.run(["/usr/bin/codesign", "--verify", "--strict", str(result)], check=True)
    return result


def append(archive: zipfile.ZipFile, name: str, source: bytes | Path, execute=False) -> str:
    info = zipfile.ZipInfo(name, (2024, 1, 1, 0, 0, 0))
    info.create_system = 3
    info.external_attr = (stat.S_IFREG | (0o700 if execute else 0o600)) << 16
    info.compress_type = zipfile.ZIP_DEFLATED
    info.file_size = len(source) if isinstance(source, bytes) else source.stat().st_size
    value = hashlib.sha256()
    with archive.open(info, "w") as output:
        if isinstance(source, bytes):
            output.write(source)
            value.update(source)
        else:
            ordinary(source)
            with source.open("rb") as stream:
                while block := stream.read(1024 * 1024):
                    output.write(block)
                    value.update(block)
    return value.hexdigest()


def package(folder: Path, signer: Signer, host: Path, raw: bytes, files: dict,
            version: str, module: Path | None = None) -> dict:
    folder.mkdir(mode=0o700)
    module = module or MODULE
    frontend = module / "dist/frontend/index.js"
    require(set(frontend.parent.iterdir()) == {frontend}, "unexpected renderer assets")
    manifest = json.loads((module / "module.json").read_bytes())
    expected = LEGACY if version == LEGACY else BASE
    require(manifest["version"] == expected and manifest["permissions"] == ["fs.dataDir", "network.egress"]
            and manifest["entry"]["host"] == NAME, "browser declaration changed")
    manifest.update(name="Tao Browser (isolated QA)", platforms=[current()], version=version)
    manifest["entry"]["host"] = HOST
    image = folder / HOST
    shutil.copyfile(host, image)
    path = folder / "browser.taomni-plugin"
    index = json.loads(raw)["files"]
    with zipfile.ZipFile(path, "x", allowZip64=True) as archive:
        hashes = {
            "module.json": append(archive, "module.json", canonical(manifest)),
            "cef-index.json": append(archive, "cef-index.json", raw),
            "frontend/index.js": append(archive, "frontend/index.js", frontend),
            HOST: append(archive, HOST, image, True),
        }
        for name in sorted(files):
            source, execute = files[name]
            key = "runtime/" + name
            hashes[key] = append(archive, key, source, execute)
            require(hashes[key] == index[name]["sha256"] and source.stat().st_size == index[name]["bytes"],
                    "runtime changed during signing")
        checksums = "".join(f"{h}  {n}\n" for n, h in sorted(hashes.items())).encode()
        hashes["SHA256SUMS"] = append(archive, "SHA256SUMS", checksums)
    with zipfile.ZipFile(path) as archive:
        require(len(archive.namelist()) == len(hashes) and set(archive.namelist()) == set(hashes),
                "unexpected members in the comparison archive")
        for key, expected in hashes.items():
            with archive.open(key) as stream:
                require(hashlib.file_digest(stream, "sha256").hexdigest() == expected,
                        "archive byte mismatch")
    image.unlink()
    sha = digest(path)
    (folder / "browser.minisig").write_bytes(signer.envelope(path, sha, version))
    material = "".join(f"{index[n]['sha256']}  {n}\n" for n in sorted(index)).encode()
    pin = ":".join([current(), version, sha, hashes["cef-index.json"],
                    hashlib.sha256(material).hexdigest(), signer.public])
    (folder / "pin").write_text(pin + "\n", encoding="ascii")
    return {"version": version, "sha256": sha, "pin": pin, "host": hashes[HOST],
            "frontend": hashes["frontend/index.js"], "index": hashes["cef-index.json"]}


def migration(stage: Path, scratch: Path, cache: Path, target: Path, signer: Signer) -> dict:
    """Build the actual Windows-only V2 frontend, SDK host and DLL from the frozen tree."""
    require(current() == "windows-x86_64", "No V2 migration baseline exists for this platform")
    checkout = scratch / "v2"
    checkout.mkdir()
    with tempfile.TemporaryFile() as contents:
        subprocess.run(["git", "archive", "--format=tar", V2, "src-tauri", "package.json", "pnpm-lock.yaml"],
                       cwd=ROOT, stdout=contents, check=True)
        contents.seek(0)
        with tarfile.open(fileobj=contents) as archive:
            archive.extractall(checkout, filter="data")
    core = checkout / "src-tauri"
    module = core / "plugins/tao-browser"
    expected = json.loads((MODULE / "module.json").read_bytes())
    # The frozen SDK rehearsal predates the six-platform catalog.
    expected.update(version=LEGACY, minCoreVersion="0.6.15", platforms=["windows-x86_64"])
    require(json.loads((module / "module.json").read_bytes()) == expected
            and expected["platforms"] == ["windows-x86_64"]
            and (checkout / "pnpm-lock.yaml").read_text(encoding="utf-8") ==
            (ROOT / "pnpm-lock.yaml").read_text(encoding="utf-8"),
            "The migration package is not the frozen 0.1.0 Windows baseline")
    modules = checkout / "node_modules"
    subprocess.run(["cmd.exe", "/d", "/c", "mklink", "/J", str(modules), str(ROOT / "node_modules")], check=True)
    try:
        require(modules.resolve(strict=True) == (ROOT / "node_modules").resolve(strict=True),
                "Cannot verify the frozen renderer dependencies")
        subprocess.run(["pnpm.cmd", "exec", "vite", "build", "--config",
                        str(module / "vite.config.ts")], cwd=checkout, check=True)
    finally:
        modules.rmdir()  # remove only the junction
    objects = scratch / "legacy-engine"
    objects.mkdir()
    raw, files = windows(cache, objects, False, module=module)
    raw, pin = inventory(raw, files, LOOPBACK)
    (stage / "legacy-index.json").write_bytes(raw)
    host = compile_host(core, target, pin, workbench=True)
    result = package(stage / "legacy", signer, host, raw, files, LEGACY, module)
    return dict(result, source=V2)


def clean_source() -> str:
    roots = ["src-tauri", "src", "qa-ui-auto-tests/native/browser-v2",
             ".github/actions/tao-browser-runtime", "scripts/browser-v2",
             "scripts/bump-version.mjs", "package.json", "pnpm-lock.yaml"]
    changed = subprocess.check_output(["git", "status", "--porcelain", "-uall", "--", *roots],
                                      cwd=ROOT)
    require(not changed, "comparison inputs differ from the source commit")
    return subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()


def read_receipt(stage: Path, upgrade: bool) -> dict:
    record = json.loads((stage / "receipt.json").read_bytes())
    require(record["schema"] == 3 and record["platform"] == current()
            and record["source"] == clean_source(), "stale comparison package")
    versions = [("current", BASE)]
    if upgrade:
        versions.append(("upgrade", UPDATE))
    for name, version in versions:
        item = record[name]
        folder = stage / name
        pin = (folder / "pin").read_text(encoding="ascii").strip()
        require(item["pin"] == pin and item["version"] == version
                and digest(folder / "browser.taomni-plugin") == item["sha256"]
                and pin.split(":")[:4] == [current(), version, item["sha256"], item["index"]]
                and (folder / "browser.minisig").is_file(), "archive, pin or version changed")
    return record


# Match the V2 Linux installer for multi-gigabyte signed payloads. Keep
# the installer in the normal debug test profile, with all its assertions
# and production archive checks. These flags never enter a packaged build.
VERIFY_PROFILE = ("profile.test.package.minisign-verify.opt-level=3",
                  'profile.test.package."sha2@0.11.0".opt-level=3')


def fixture_command(test: str) -> list[str]:
    require(test in ("install_signed_engine", "verify_upgrade_and_retained_uninstall"),
            "No other ignored test may consume a staged browser")
    return ["cargo", "test", "--lib", "--locked",
            *(word for entry in VERIFY_PROFILE for word in ("--config", entry)),
            FIXTURE + test, "--", "--exact", "--ignored", "--nocapture", "--test-threads", "1"]


def run_fixture(stage: Path, upgrade: bool) -> None:
    receipt = read_receipt(stage, upgrade)
    test = "verify_upgrade_and_retained_uninstall" if upgrade else "install_signed_engine"
    env = dict(os.environ, TAOMNI_CEF_COMPAT_STAGE=str(stage))
    env.pop("TAOMNI_CEF_COMPAT_PIN", None)
    env.pop("TAOMNI_CEF_COMPAT_UPGRADE_PIN", None)
    env.pop("TAOMNI_CEF_COMPAT_LEGACY_PIN", None)
    env.pop("TAOMNI_CEF_WORKBENCH_PIN", None)
    run = subprocess.run(fixture_command(test), cwd=CORE, env=env, stdout=subprocess.PIPE, text=True)
    print(run.stdout, flush=True)
    run.check_returncode()
    require(read_receipt(stage, upgrade) == receipt, "package changed during installation")
    tag = "TAOMNI_COMPAT_RESTORED" if upgrade else "TAOMNI_COMPAT_INSTALLED"
    expected = ([receipt["current"]["sha256"], receipt["upgrade"]["sha256"]]
                if upgrade else [BASE, receipt["current"]["sha256"]])
    require(run.stdout.count(" ".join([tag, current(), *expected])) == 1
            and run.stdout.count("test " + FIXTURE + test + " ...") == 1
            and "test result: ok. 1 passed; 0 failed; 0 ignored;" in run.stdout,
            "missing, filtered or stale Core installation result")
    evidence = {"case": FIXTURE + test, "source": receipt["source"], "platform": current(),
                "profileOverrides": list(VERIFY_PROFILE),
                "versions": expected, "stdoutSha256": hashlib.sha256(run.stdout.encode()).hexdigest()}
    (stage / (test + ".json")).write_bytes(canonical(evidence))


def build(stage: Path, scratch: Path, cache: Path, target: Path,
          *, dock: bool, upgrade: bool, ports: dict | None, assemble_only: bool, probe: bool = False,
          media: bool = False, legacy: bool = False, kit=None, relay: bool = False, stock: bool = False) -> None:
    require(stage.name.startswith("bv3-") and len(stage.name) == 36 and not stage.exists()
            and stage.resolve() == stage and not scratch.exists(), "expected new isolated directories")
    source = clean_source()
    stage.mkdir(mode=0o700, parents=True)
    scratch.mkdir(mode=0o700, parents=True)
    require(not probe or (not ports and not dock), "Do not mix the failure probes with workbench or dock builds")
    require(not media or not (ports or probe or dock or upgrade), "Isolate the synthetic media package")
    require(not legacy or (current() == "windows-x86_64" and upgrade and not ports and not dock),
            "The V2 migration rehearsal requires an isolated Windows comparison pair")
    require(not relay or (not (ports or probe or dock or upgrade or kit or legacy or media)
                          and current().startswith(("darwin-", "linux-"))),
            "Only stock POSIX comparisons can qualify the relay")
    require(not stock or not (ports or probe or dock or upgrade or kit or legacy or media or relay),
            "The ordinary desktop package has no failure probes, private SDK or synthetic source")
    # One object identity for both halves of the comparison. A replaced
    # device is not an invitation to build a host with a different policy.
    local_drm = drm_snapshot() if stock and sys.platform == "linux" else ""
    raw, files = prepare(cache, scratch / "engine", dock, probe, media, kit, relay=relay,
                         stock=stock, local_drm=local_drm)
    raw, pin = inventory(raw, files, ports)
    (stage / "cef-index.json").write_bytes(raw)
    subprocess.run(["pnpm.cmd" if os.name == "nt" else "pnpm", "exec", "vite", "build",
                    "--config", "src-tauri/plugins/tao-browser/vite.config.ts"], cwd=ROOT, check=True)
    # The two Chromium endpoints in a meeting negotiate ephemeral ICE ports.
    # Use the desktop AppContainer path with a separately pinned test source.
    # The restricted comparison still enrolls only its fixed WFP peers. This
    # synthetic CEF binary can never qualify as the ordinary stock package.
    media_desktop = media and os.name == "nt"
    host = compile_host(CORE, target, pin, workbench=ports is not None, namespace=bool(kit),
                        relay=relay, stock=stock or media_desktop, local_drm=local_drm)
    signer = Signer()
    record = {"schema": 3, "platform": current(), "source": source, "dock": dock, "failureProbes": probe, "mediaSource": media,
              "current": package(stage / "current", signer, host, raw, files, BASE)}
    if relay:
        record["relayDesktop"] = True
    if stock:
        record["stockDesktop"] = True
    if media_desktop:
        record["mediaDesktopNetwork"] = True
    if kit:
        record["namespaceSdk"] = kit.identity
    if upgrade:
        host = compile_host(workspace(scratch / "next"), target, pin, workbench=ports is not None, namespace=bool(kit))
        record["upgrade"] = package(stage / "upgrade", signer, host, raw, files, UPDATE)
        require(record["upgrade"]["host"] != record["current"]["host"], "identical SDK hosts")
    if legacy:
        record["legacy"] = migration(stage, scratch, cache, target, signer)
        require(all(record["legacy"][key] != record["current"][key]
                    for key in ("host", "frontend", "index", "sha256")), "Duplicate V2 candidate")
    if ports:
        record["ports"] = ports
    require(source == clean_source(),
            "source changed during the build")
    (stage / "receipt.json").write_bytes(canonical(record))
    if not assemble_only:
        run_fixture(stage, False)
        if upgrade:
            run_fixture(stage, True)
    print("Isolated browser candidate", stage, record["platform"], record["current"]["sha256"], flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--stage", type=Path, default=Path(tempfile.gettempdir()) / ("bv3-" + uuid.uuid4().hex))
    parser.add_argument("--scratch", type=Path, required=True)
    parser.add_argument("--cache", type=Path, required=True)
    parser.add_argument("--target", type=Path, required=True)
    parser.add_argument("--upgrade", action="store_true")
    parser.add_argument("--legacy", action="store_true", help="also build the pinned V2 Windows migration baseline")
    parser.add_argument("--media-source", action="store_true")
    parser.add_argument("--failure-probes", action="store_true")
    parser.add_argument("--dock", action="store_true")
    parser.add_argument("--assemble-only", action="store_true")
    parser.add_argument("--windows-workbench", action="store_true",
                        help="pin exactly four loopback ports for WIN-005 to WIN-007 only")
    options = parser.parse_args()
    settings = None
    if options.windows_workbench:
        require(os.name == "nt" and not options.upgrade, "invalid workbench target")
        settings = LOOPBACK
    build(options.stage.resolve(), options.scratch.resolve(), options.cache.resolve(), options.target.resolve(),
          dock=options.dock, probe=options.failure_probes, media=options.media_source,
          upgrade=options.upgrade, legacy=options.legacy, ports=settings, assemble_only=options.assemble_only)
