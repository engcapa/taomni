#!/usr/bin/env python3
"""Build an isolated QA app and bind its identifier to the produced binary."""
from __future__ import annotations

import argparse
from contextlib import contextmanager
import hashlib
import json
import os
import platform
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

from qa_ui_auto.console_process import console_kwargs, logged_console_kwargs
from qa_ui_auto.provenance import fingerprint, source_identity

ROOT = Path(__file__).resolve().parents[4]
QA_APP_ID = "com.taomni.app.qa"
QA_CONFIG = Path(__file__).resolve().parent.parent / "assets" / "tauri.qa.conf.json"
BUILD_RECIPE = "python .agents/skills/qa-ui-auto/scripts/native_build.py"
REPLIT_NATIVE_SETUP = ROOT / "scripts" / "setup-replit-native-qa.sh"
PLATFORM_HELPERS = {
    "Windows": (
        ("taomni-sockscap-tools", "sockscap-helper", ".exe", "sockscap_helper_sha256"),
        ("taomni-vnc-key-helper", "taomni-vnc-key-helper", ".exe", "vnc_key_helper_sha256"),
    ),
    "Darwin": (
        ("taomni-sockscap-tools", "sockscap-redirector-bridge", "", "redirector_bridge_sha256"),
    ),
}


def add_target_bindgen_args(env: dict[str, str]) -> dict[str, str]:
    """Mirror bindgen flags to Cargo's target-specific environment names."""
    args = env.get("BINDGEN_EXTRA_CLANG_ARGS")
    if args:
        env["BINDGEN_EXTRA_CLANG_ARGS_x86_64-unknown-linux-gnu"] = args
        env["BINDGEN_EXTRA_CLANG_ARGS_x86_64_unknown_linux_gnu"] = args
    return env


def binary_digest(binary: Path) -> str:
    digest = hashlib.sha256()
    with binary.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def ensure_linux_link_deps() -> None:
    """Install system link libraries the Rust graph needs but the base image
    may not provide.

    xcap -> libwayshot-xcap -> gbm emits an unconditional #[link(name="gbm")]
    on Linux, so the final link needs libgbm.so. Some ubuntu-24.04 runner
    images (e.g. 20260920.314.1) ship only libgbm1 (runtime) without the
    libgbm-dev symlink, failing the link with "unable to find library -lgbm".
    The workflow's apt step is the natural home for this, but workflow files
    need the token's `workflows` permission to update via API, so the QA build
    ensures it here instead. Idempotent: skipped when -lgbm already resolves.
    """
    if platform.system() != "Linux":
        return
    try:
        probe = subprocess.run(
            ["cc", "-lgbm", "-o", os.devnull, "-x", "c", "-"],
            input="int main(){return 0;}",
            capture_output=True,
            text=True,
        )
    except OSError:
        probe = None
    if probe is not None and probe.returncode == 0:
        print("qa-ui-auto: -lgbm resolves; skipping apt install")
        return
    print("qa-ui-auto: installing libgbm-dev for the native Linux link")
    subprocess.run(["sudo", "apt-get", "install", "-y", "libgbm-dev"], check=True)


def identity_path(binary: Path) -> Path:
    return binary.with_name(binary.name + ".qa-identity.json")


def normalize_vendored_cargo_sources() -> None:
    """Pin vendored Cargo source mtimes before compiling when the cache experiment is on.

    The import stays local because ci_cargo_artifact imports ROOT and
    configured_environment from this module, so a top-level import would be
    circular.
    """
    from ci_cargo_artifact import normalize_vendor_mtimes, vendor_cache_enabled, vendor_mtime_epoch

    if not vendor_cache_enabled():
        return
    count = normalize_vendor_mtimes(ROOT, vendor_mtime_epoch())
    print(f"qa-ui-auto: normalized mtimes of {count} vendored Cargo files")


def verify_identity(binary: Path) -> dict:
    """Reject unrecorded, production, or replaced binaries without launching them."""
    try:
        record = json.loads(identity_path(binary).read_text(encoding="utf-8"))
        if not isinstance(record, dict) or record.get("identifier") != QA_APP_ID:
            raise ValueError("expected the independent QA application ID")
        if record.get("binary_sha256") != binary_digest(binary):
            raise ValueError("binary differs from its QA build record")
        for helpers in PLATFORM_HELPERS.values():
            for _, name, suffix, key in helpers:
                if key in record and record[key] != binary_digest(binary.with_name(f"{name}{suffix}")):
                    raise ValueError(f"{name} differs from its QA build record")
    except (OSError, ValueError) as exc:
        raise ValueError(f"Native QA identity check failed: {exc}. Build with: {BUILD_RECIPE}") from exc
    return record


def configured_environment(base: dict[str, str] | None = None) -> dict[str, str]:
    """Return the environment used for a Replit Linux native build.

    The shell helper is also sourced by the workflow and runbook. Keeping this
    direct-call path here prevents `python native_build.py` from silently
    bypassing the Replit toolchain fixes.
    """
    env = dict(os.environ if base is None else base)
    # Replit's runtime audit loader can be reintroduced between the shell
    # helper and Python subprocesses; rustc's bundled driver then fails with a
    # static-TLS allocation error. Native QA does not need that audit hook.
    env.pop("LD_AUDIT", None)
    if env.get("TAOMNI_REPLIT_NATIVE_QA") != "1" or not REPLIT_NATIVE_SETUP.is_file():
        return add_target_bindgen_args(env)
    if env.get("TAOMNI_NATIVE_QA_TOOLCHAIN_READY") == "1":
        return add_target_bindgen_args(env)

    command = [
        "bash",
        "-c",
        'set -e; source "$1"; env -0',
        "replit-native-qa-env",
        str(REPLIT_NATIVE_SETUP),
    ]
    try:
        output = subprocess.check_output(command, cwd=ROOT, env=env)
    except (OSError, subprocess.CalledProcessError) as exc:
        raise ValueError(f"Replit native QA environment setup failed: {exc}") from exc
    for item in output.split(b"\0"):
        if not item:
            continue
        key, value = item.split(b"=", 1)
        env[key.decode()] = value.decode()
    return add_target_bindgen_args(env)


def stable_platform() -> str:
    """Return an OS/architecture/distro identifier stable across kernel patches."""
    system = platform.system()
    machine = platform.machine().lower()
    if system == "Linux":
        os_release = Path("/etc/os-release")
        if os_release.is_file():
            distro = ""
            version = ""
            for line in os_release.read_text(encoding="utf-8", errors="replace").splitlines():
                if line.startswith("ID="):
                    distro = line.split("=", 1)[1].strip().strip('"')
                elif line.startswith("VERSION_ID="):
                    version = line.split("=", 1)[1].strip().strip('"')
            if distro or version:
                return f"{system}-{machine}-{distro}-{version}"
    return f"{system}-{machine}"


def requires_signed_mail(capabilities: list[str]) -> bool:
    return "signed-mail" in capabilities and "legacy-mail-imap" not in capabilities


def module_build_options(capabilities: list[str]) -> dict[str, bool]:
    modular_release = "modular-release" in capabilities
    # The rdp-probe binary is only consumed by RDP server/baseline fixtures.
    rdp_probe = any(capability in {"rdp", "rdp-baseline", "xrdp"} for capability in capabilities)
    return {"signed_mail": not modular_release and requires_signed_mail(capabilities),
            "modular_release": modular_release,
            "rdp_probe": rdp_probe}


def recipe_identity(*, signed_mail: bool = False, modular_release: bool = False,
                    rdp_probe: bool = True) -> str:
    try:
        config_rel = str(QA_CONFIG.relative_to(ROOT)).replace("\\", "/")
    except ValueError:
        config_rel = ".agents/skills/qa-ui-auto/assets/tauri.qa.conf.json"
    recipe = fingerprint(
        ROOT,
        [config_rel, ".agents/skills/qa-ui-auto/scripts/native_build.py"],
    )
    if modular_release:
        recipe = hashlib.sha256(f"{recipe}:modular-release".encode()).hexdigest()
    elif signed_mail:
        recipe = hashlib.sha256(f"{recipe}:signed-mail".encode()).hexdigest()
    if not rdp_probe:
        recipe = hashlib.sha256(f"{recipe}:no-rdp-probe".encode()).hexdigest()
    return recipe


def reusable_cache_key(*, platform_key: str, arch: str, runner: str, profile: str,
                       signed_mail: bool = False, modular_release: bool = False,
                       rdp_probe: bool = True) -> str:
    recipe = recipe_identity(signed_mail=signed_mail, modular_release=modular_release, rdp_probe=rdp_probe)
    return (
        f"runtime-reuse-v1-{platform_key}-{arch.lower()}-{runner}-{profile}-"
        f"{source_identity(ROOT)[:16]}-{recipe[:16]}"
    )


def build_inputs(*, release: bool = False, env: dict[str, str] | None = None,
                 signed_mail: bool = False, modular_release: bool = False,
                 rdp_probe: bool = True) -> dict:
    effective_env = configured_environment(env)

    def version(tool: str) -> str:
        return subprocess.check_output(
            [tool, "--version"], text=True, env=effective_env, **console_kwargs(),
        ).strip()

    return {
        "source_sha256": source_identity(ROOT),
        "recipe_sha256": recipe_identity(signed_mail=signed_mail, modular_release=modular_release,
                                         rdp_probe=rdp_probe),
        "platform": stable_platform(),
        "profile": "release" if release else "debug",
        "cargo": version("cargo"),
        "rustc": version("rustc"),
        "node": version("node"),
        "environment": {key: effective_env.get(key) for key in (
            "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "CARGO_BUILD_TARGET", "RUSTUP_TOOLCHAIN",
            "CARGO_BUILD_JOBS", "CARGO_PROFILE_DEV_DEBUG", "CC", "CXX", "CFLAGS",
            "CARGO_PROFILE_DEV_INCREMENTAL", "CARGO_PROFILE_RELEASE_CODEGEN_UNITS",
            "CARGO_PROFILE_RELEASE_LTO", "CARGO_PROFILE_RELEASE_OPT_LEVEL", "CARGO_PROFILE_RELEASE_STRIP",
            "CXXFLAGS", "BINDGEN_EXTRA_CLANG_ARGS",
            "CMAKE_C_FLAGS_RELEASE", "CMAKE_CXX_FLAGS_RELEASE",
            "BINDGEN_EXTRA_CLANG_ARGS_x86_64-unknown-linux-gnu",
            "BINDGEN_EXTRA_CLANG_ARGS_x86_64_unknown_linux_gnu",
            "LIBCLANG_PATH", "LIBRARY_PATH", "PKG_CONFIG_PATH", "LIBGSSAPI_IMPL",
            "TAOMNI_REPLIT_NATIVE_QA", "TAOMNI_NATIVE_QA_TOOLCHAIN",
            "TAOMNI_CEF_WORKBENCH_PIN", "TAOMNI_CEF_COMPAT_PIN", "TAOMNI_CEF_COMPAT_UPGRADE_PIN",
            "TAOMNI_CEF_COMPAT_LEGACY_PIN", "TAOMNI_LOCAL_QA_MODULE_PINS",
            "RUSTC", "OPENSSL_SRC_PERL", "PERL",
            "VITE_DEV_PROXY", "TAURI_ENV_PLATFORM", "NODE_ENV",
            "QA_VENDOR_CACHE", "QA_VENDOR_MTIME_EPOCH")},
    }


def qa_binary(*, release: bool = False) -> Path:
    name = "taomni.exe" if platform.system() == "Windows" else "taomni"
    return ROOT / "src-tauri" / "target" / "qa-ui-auto" / ("release" if release else "debug") / name


def check_build(*, release: bool = False, inputs: dict | None = None) -> dict:
    """Inspect reuse without compiling, launching, or changing the identity record."""
    binary = qa_binary(release=release)
    result = {"binary": str(binary), "reusable": False, "reason": "binary missing"}
    if not binary.is_file():
        return result
    try:
        previous = verify_identity(binary)
    except ValueError as exc:
        return dict(result, reason=str(exc))
    expected = inputs if inputs is not None else build_inputs(release=release)
    for _, name, _, key in PLATFORM_HELPERS.get(platform.system(), ()):
        if key not in previous:
            return dict(result, reason=f"{name} identity missing from its QA build record")
    recorded = previous.get("build_inputs")
    recorded = recorded if isinstance(recorded, dict) else {}
    changed = sorted(key for key in set(expected) | set(recorded)
                     if key not in expected or key not in recorded or expected[key] != recorded[key])
    return dict(result, reusable=not changed, changed_inputs=changed,
                reason="inputs match" if not changed else "build inputs changed",
                recorded_build_duration_sec=previous.get("build_duration_sec"))


@contextmanager
def tauri_config_path(*, signed_mail: bool = False, modular_release: bool = False,
                      rdp_probe: bool = True):
    del rdp_probe
    overlay = json.loads(QA_CONFIG.read_text(encoding="utf-8"))
    if overlay.get("identifier") != QA_APP_ID or overlay.get("mainBinaryName") != "taomni":
        raise ValueError("QA overlay must declare the independent QA ID and taomni binary name")
    if os.getenv("TAOMNI_LOCAL_QA_MODULE_PINS") and not modular_release:
        raise ValueError("Local module pins require the local modular QA build")
    if not (signed_mail or modular_release):
        yield QA_CONFIG, overlay["build"].get("features", [])
        return
    exclude = "legacy-" if modular_release else "legacy-mail-"
    features = [
        feature for feature in overlay["build"]["features"]
        if not feature.startswith(exclude)
    ]
    if os.environ.get("TAOMNI_LOCAL_QA_MODULE_PINS"):
        if not modular_release or signed_mail or os.getenv("GITHUB_ACTIONS") or os.getenv("CI"):
            raise ValueError("Local module trust requires an isolated local modular QA build")
        features.append("local-qa-module-trust")
    overlay["build"]["features"] = features
    # pnpm.cmd forwards the config argument through cmd.exe on Windows.
    # A file path keeps the build command in the JSON out of that shell.
    with tempfile.TemporaryDirectory(prefix="taomni-qa-config-") as directory:
        path = Path(directory) / QA_CONFIG.name
        path.write_text(json.dumps(overlay), encoding="utf-8")
        yield path, features


def build_qa(*, release: bool = False, force: bool = False, signed_mail: bool = False,
             modular_release: bool = False, rdp_probe: bool = True) -> Path:
    pnpm = shutil.which("pnpm")
    if not pnpm:
        raise ValueError("pnpm not found on PATH")
    ensure_linux_link_deps()
    target = ROOT / "src-tauri" / "target" / "qa-ui-auto"
    binary = qa_binary(release=release)
    record_path = identity_path(binary)
    env = configured_environment()
    if env.get("TAOMNI_LOCAL_QA_MODULE_PINS"):
        from qa_ui_auto.local_module_environment import require_local
        require_local(env, allow_pins=True)
        if not (release and modular_release) or signed_mail:
            raise ValueError("Local module trust requires an isolated modular QA release profile")
    module_options = {"signed_mail": signed_mail, "modular_release": modular_release,
                      "rdp_probe": rdp_probe}
    inputs = build_inputs(release=release, env=env, **module_options)
    if not force:
        reuse = check_build(release=release, inputs=inputs)
        if reuse["reusable"]:
            print("qa-ui-auto: reusing verified QA build (source, recipe, toolchain and environment match)")
            return binary
        print(f"qa-ui-auto: build needed: {reuse['reason']}; changed inputs: {reuse.get('changed_inputs', [])}")
    # A failed rebuild must not leave an old record authorizing a stale binary.
    record_path.unlink(missing_ok=True)
    env = dict(env)
    env["CARGO_TARGET_DIR"] = str(target)
    env.pop("TAURI_CONFIG", None)
    # The workspace dependency lock can declare a newer rust-version than the
    # Rust toolchain available in the verification container. Cargo's
    # ignore-rust-version flag lets the build reach actual compiler/system
    # compatibility checks instead of stopping on metadata alone.
    if release:
        # Measurement builds keep release optimisation but also debug
        # assertions for diagnostics. Isolated NEWMOB_* roots are guarded by
        # the explicit com.taomni.app.qa identifier in the native app, so they
        # remain effective for release QA without redirecting production.
        env["CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS"] = "true"
    # Cargo may otherwise rewrite the lockfile while resolving the QA overlay
    # on a newer toolchain. The provenance snapshot must describe the exact
    # checkout that was compiled, so a native build is locked.
    probe = ["cargo", "build", "--locked", "--manifest-path", "src-tauri/Cargo.toml",
             "--package", "taomni-rdp-probe", "--bin", "rdp-probe"]
    if release:
        probe.append("--release")
    normalize_vendored_cargo_sources()
    started = time.monotonic()
    with tauri_config_path(**module_options) as (config, features):
        command = [
            pnpm, "tauri", "build", "--no-bundle", "--config", str(config),
            "--ignore-version-mismatches",
        ]
        if not release:
            command.append("--debug")
        command.extend(["--", "--locked"])
        subprocess.run(command, cwd=ROOT, env=env, check=True, **logged_console_kwargs())
    if rdp_probe:
        subprocess.run(probe, cwd=ROOT, env=env, check=True, **logged_console_kwargs())
    tool_hashes = {}
    for package, name, suffix, key in PLATFORM_HELPERS.get(platform.system(), ()):
        helper = ["cargo", "build", "--locked", "--manifest-path", "src-tauri/Cargo.toml",
                  "--package", package, "--bin", name]
        if release:
            helper.append("--release")
        subprocess.run(helper, cwd=ROOT, env=env, check=True, **logged_console_kwargs())
        tool_hashes[key] = binary_digest(binary.with_name(f"{name}{suffix}"))
    if inputs != build_inputs(release=release, env=env, **module_options):
        raise ValueError("Build inputs changed during compilation; rebuild before collecting evidence")
    record = {
        "identifier": QA_APP_ID,
        "binary_sha256": binary_digest(binary),
        "platform": platform.system(),
        "profile": "release" if release else "debug",
        "command": command,
        "tauri_features": features,
        "rdp_probe_command": probe if rdp_probe else [],
        "source_sha256": inputs["source_sha256"],
        "build_inputs": inputs,
        "build_duration_sec": time.monotonic() - started,
        **tool_hashes,
    }
    record_path.write_text(json.dumps(record, indent=2) + "\n", encoding="utf-8")
    return binary


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--release", action="store_true", help="use release profile for measurements")
    parser.add_argument("--force", action="store_true", help="rebuild even when verified inputs match")
    parser.add_argument("--check", action="store_true", help="inspect build reuse only: exit 0 reusable, 1 build needed, 2 check error")
    args = parser.parse_args(argv)
    if args.check and args.force:
        parser.error("--check cannot be combined with --force")
    try:
        if args.check:
            result = check_build(release=args.release)
            print(json.dumps(result, indent=2))
            return 0 if result["reusable"] else 1
        binary = build_qa(release=args.release, force=args.force)
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        print(f"qa-ui-auto: QA build failed: {exc}", file=sys.stderr)
        return 2
    print(f"QA application: {binary}\nApplication ID: {QA_APP_ID}\nIdentity record: {identity_path(binary)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
