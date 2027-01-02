"""Official signed QA artifact; never installs a key or seeds plugin state.

The CI artifact is only an input. The unmodified application's pinned verifier
must accept its signature through the ordinary offline installation form.
Missing/mismatched artifacts are failures, never skips or invented installs.
"""
from __future__ import annotations

from contextlib import closing
import hashlib
import json
import os
import platform
import re
from pathlib import Path
import shutil
import socket
import sqlite3
import subprocess
import zipfile

from ..console_process import console_kwargs
from native_build import QA_APP_ID
from tauri_webdriver import native_isolation_env

from ..module_qa_versions import (
    LIFECYCLE_CASES,
    MAIL_LIFECYCLE_CASE,
    MFA_LIFECYCLE_CASE,
    RDP_SERVER_LIFECYCLE_CASE,
    SCREENSHOT_LIFECYCLE_CASE,
    SERVERS_LIFECYCLE_CASE,
    VNC_SERVER_LIFECYCLE_CASE,
    lifecycle_versions,
)
from .module_mfa_restore import CASE_ID as MFA_RESTORE_CASE, SIGNED_BACKUP_STATES
from .backup_policy import isolated_data_root


def platform_key(system=None, machine=None):
    system, machine = system or platform.system(), (machine or platform.machine()).lower()
    arch = "aarch64" if machine in {"arm64", "aarch64"} else "x86_64" if machine in {"x86_64", "amd64"} else "unsupported"
    name = {"Linux": "linux", "Windows": "windows", "Darwin": "darwin"}.get(system, "unsupported")
    return f"{name}-{arch}"


def load_artifact(root: Path, source_sha: str, expected_platform: str, slug: str = "hello-plugin", *, version="0.1.0"):
    frontend_path = "frontend/index.js" if slug in {"hello-plugin", "vnc-client", "rdp-client"} else None
    if version is None:
        manifest = Path(__file__).resolve().parents[6] / "src-tauri/plugins" / slug / "module.json"
        declared = json.loads(manifest.read_text(encoding="utf-8"))
        version = declared["version"]
        frontend_path = declared["entry"].get("frontend")
    root = root.absolute()
    if root.resolve() != root or not root.is_dir():
        raise RuntimeError("Signed module artifact must be a real directory")
    receipt = json.loads((root / "provenance.json").read_text(encoding="utf-8"))
    expected = {"schema": "taomni.plugin-package.v1", "id": f"taomni-plugin-{slug}",
                "slug": slug, "version": version, "platform": expected_platform,
                "sourceSha": source_sha, "coreApiVersion": "1", "trust": "plugins.updater.pubkey"}
    if any(receipt.get(key) != value for key, value in expected.items()):
        raise RuntimeError("Signed module source/platform/identity differs from current native inputs")
    archive_name = f"taomni-plugin-{slug}-{version}-{expected_platform}.taomni-plugin"
    if receipt.get("archive") != archive_name or receipt.get("signature") != archive_name + ".minisig":
        raise RuntimeError("Unexpected official module artifact filenames")
    archive, signature = root / archive_name, root / (archive_name + ".minisig")
    if any(p.is_symlink() or not p.is_file() for p in (archive, signature)):
        raise RuntimeError("Official module archive/signature must be ordinary files")
    with archive.open("rb") as stream:
        archive_digest = hashlib.file_digest(stream, "sha256").hexdigest()
    if archive_digest != receipt.get("sha256") or archive.stat().st_size != receipt.get("size"):
        raise RuntimeError("Official module artifact digest/size differs from provenance")
    detached = signature.read_text(encoding="utf-8")
    trusted = f"trusted comment: id={receipt['id']} version={version} platform={expected_platform} coreApiVersion=1 sha256={receipt['sha256']}"
    if len(detached.splitlines()) != 4 or detached.splitlines()[2] != trusted:
        raise RuntimeError("Official module signature does not bind the expected metadata")
    frontend = None
    if frontend_path is not None:
        with zipfile.ZipFile(archive) as zipped:
            frontend = zipped.read(frontend_path)
    return receipt, archive, detached, frontend


def restore_package_source(ctx, core_source, slug):
    """Allow a local core restore against a retained, independently signed module."""
    retained = (ctx.cfg.get("fixtures") or {}).get("retained_restore_module_sha")
    if not retained:
        return core_source
    cases = SIGNED_BACKUP_STATES if slug == "mfa" else {"TC-MODULES-033", "TC-MODULES-034", "TC-MODULES-035"}
    if ctx.case_id not in cases or os.environ.get("GITHUB_ACTIONS") == "true":
        raise RuntimeError("A retained module is an input to local restore compatibility cases only")
    if not isinstance(retained, str) or not re.fullmatch(r"[0-9a-f]{40}", retained):
        raise RuntimeError("Specify the full commit of the retained signed module")
    subprocess.run(["git", "merge-base", "--is-ancestor", retained, core_source], check=True, **console_kwargs())
    # The module producer and its dependencies must still match this checkout.
    # The core's renderer/host is evaluated at its own source in the runner receipt.
    inputs = [f"src-tauri/plugins/{slug}", "src-tauri/crates", "src-tauri/Cargo.lock", "src-tauri/Cargo.toml",
              ".cargo", "rust-toolchain.toml", "src/lib/mfa", "package.json", "pnpm-lock.yaml",
              "scripts/plugin-package", ".github/workflows/qa-modular-packages.yml"]
    subprocess.run(["git", "diff", "--quiet", retained, "--", *inputs], check=True, **console_kwargs())
    return retained


def setup(ctx):
    if (ctx.cfg.get("app") or {}).get("mode") != "native":
        raise RuntimeError("Official signed module fixture requires the native verifier")
    raw = os.environ.get("QA_SIGNED_MODULE_ROOT")
    if not raw:
        raise RuntimeError("QA_SIGNED_MODULE_ROOT is required; build official QA artifacts first")
    source = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True, **console_kwargs()).strip()
    package_source = restore_package_source(ctx, source, "hello-plugin")
    receipt, archive, signature, frontend = load_artifact(Path(raw), package_source, platform_key())
    if package_source != source:
        receipt["restoreCoreSourceSha"] = source
    owned = Path(ctx.case_dir).resolve() / "official-module"
    owned.mkdir(parents=True, exist_ok=False)
    destination = owned / archive.name
    shutil.copyfile(archive, destination)
    (owned / "frontend-index.js.original").write_bytes(frontend)
    isolation = native_isolation_env(Path(ctx.report_root))
    if any(os.environ.get(key) != value for key, value in isolation.items()):
        raise RuntimeError("Signed module case requires its verified isolated QA profile")
    data = Path(isolation.get("NEWMOB_DATA_DIR") or isolation["XDG_DATA_HOME"]) / QA_APP_ID
    receipt.update(pluginRoot=str(data / "plugins"), copiedArchive=str(destination),
                   frontendSha256=hashlib.sha256(frontend).hexdigest())
    (Path(ctx.case_dir) / "official-module-fixture.json").write_text(json.dumps(receipt, indent=2), encoding="utf-8")
    ctx.values.update(module_signed_archive=destination.as_posix(), module_signed_signature=signature)
    if ctx.case_id == "TC-MODULES-042":
        variants = {}
        for directory, version in [("previous", "0.0.9"), ("handshake-failure", "0.1.1")]:
            variant, archive, signature, _ = load_artifact(Path(raw) / directory, source, platform_key(), version=version)
            destination = owned / archive.name
            shutil.copyfile(archive, destination)
            key = directory.replace("-", "_")
            ctx.values.update({f"module_{key}_archive": destination.as_posix(), f"module_{key}_signature": signature})
            variants[version] = variant
        (owned / "variants.json").write_text(json.dumps(variants, indent=2), encoding="utf-8")


def setup_mfa(ctx):
    signed_cases = {"TC-MODULES-038", "TC-MODULES-039", "TC-MODULES-044", "TC-MODULES-090",
                    "TC-STORAGE-005", "TC-STORAGE-016", MFA_RESTORE_CASE, MFA_LIFECYCLE_CASE, *SIGNED_BACKUP_STATES}
    if ctx.case_id not in signed_cases or (ctx.cfg.get("app") or {}).get("mode") != "native":
        raise RuntimeError("Signed MFA input requires its registered native upgrade case")
    raw = os.environ.get("QA_SIGNED_MFA_ROOT")
    if not raw:
        raise RuntimeError("QA_SIGNED_MFA_ROOT is required; build the signed MFA artifact first")
    source = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True, **console_kwargs()).strip()
    package_source = restore_package_source(ctx, source, "mfa")
    receipt, archive, signature, frontend = load_artifact(Path(raw), package_source, platform_key(), "mfa", version=None)
    if package_source != source:
        receipt["restoreCoreSourceSha"] = source
    receipt["frontendSha256"] = hashlib.sha256(frontend).hexdigest()
    if ctx.case_id in SIGNED_BACKUP_STATES:
        receipt["hostSha256"] = mfa_host_digest(archive, receipt["platform"])
        ctx.signed_mfa_backup = receipt
    owned = Path(ctx.case_dir).resolve() / "signed-mfa"
    owned.mkdir()
    destination = owned / archive.name
    detached = owned / receipt["signature"]
    shutil.copyfile(archive, destination)
    detached.write_text(signature, encoding="utf-8")
    (owned / "provenance.json").write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf-8")
    ctx.values.update(mfa_signed_archive=destination.as_posix(), mfa_signed_signature=detached.as_posix(), mfa_signed_signature_text=signature)
    if ctx.case_id in {"TC-MODULES-090", "TC-STORAGE-005", "TC-STORAGE-016"}:
        root = isolated_data_root(ctx) / "plugins" / "mfa"
        ctx.values.update(
            mfa_signed_frontend=(root / "versions" / receipt["version"] / "frontend/index.js").as_posix(),
            mfa_signed_frontend_sha256=receipt["frontendSha256"],
            mfa_module_database=(root / "data/mfa.db").as_posix(),
        )
    if ctx.case_id == MFA_LIFECYCLE_CASE:
        setup_mfa_lifecycle(ctx, Path(raw), owned, receipt, archive)


def _archive_member_sha256(archive_path: Path, member: str) -> str:
    with zipfile.ZipFile(archive_path) as package, package.open(member) as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def setup_business_lifecycle(
    ctx,
    slug: str,
    artifact_root: Path,
    owned: Path,
    current: dict,
    current_archive: Path,
    *,
    prefix: str,
    frontend_path: str | None = "frontend/index.js",
) -> dict:
    previous, failing = lifecycle_versions(slug, current["version"])
    host = f"taomni-plugin-{slug}.exe" if current["platform"].startswith("windows") else f"taomni-plugin-{slug}"
    current.setdefault("hostSha256", _archive_member_sha256(current_archive, host))
    if frontend_path:
        current.setdefault("frontendSha256", _archive_member_sha256(current_archive, frontend_path))
    manifests = {"current": current}
    binaries = {"current": current["hostSha256"]}
    for label, directory, version in (("previous", "previous", previous), ("failed", "handshake-failure", failing)):
        receipt, archive, signature, _ = load_artifact(
            artifact_root / directory, current["sourceSha"], current["platform"], slug, version=version,
        )
        if frontend_path:
            receipt["frontendSha256"] = _archive_member_sha256(archive, frontend_path)
            if receipt["frontendSha256"] != current["frontendSha256"]:
                raise RuntimeError(f"The {slug} QA variant changed the approved frontend bytes")
        binaries[label] = _archive_member_sha256(archive, host)
        manifests[label] = receipt
        destination = owned / archive.name
        shutil.copyfile(archive, destination)
        ctx.values.update({
            f"{prefix}_{label}_archive": destination.as_posix(),
            f"{prefix}_{label}_signature": signature,
            f"{prefix}_{label}_version": version,
        })
    if binaries["previous"] == binaries["current"] or binaries["failed"] != binaries["current"]:
        raise RuntimeError(f"{slug} lifecycle inputs must contain two independently built host versions and one version mismatch")
    for label, receipt in manifests.items():
        receipt["hostSha256"] = binaries[label]
    lifecycle = getattr(ctx, "module_lifecycle", None)
    if lifecycle is None:
        lifecycle = {}
        ctx.module_lifecycle = lifecycle
    lifecycle[slug] = manifests
    ctx.values[f"{prefix}_current_version"] = current["version"]
    (owned / "lifecycle-provenance.json").write_text(json.dumps(manifests, indent=2) + "\n", encoding="utf-8")
    return manifests


def setup_mfa_lifecycle(ctx, artifact_root, owned, current, current_archive):
    ctx.mfa_lifecycle = setup_business_lifecycle(
        ctx, "mfa", artifact_root, owned, current, current_archive, prefix="mfa",
    )


def mfa_host_digest(archive, target):
    host = "taomni-plugin-mfa.exe" if target == "windows-x86_64" else "taomni-plugin-mfa"
    with zipfile.ZipFile(archive) as package, package.open(host) as binary:
        return hashlib.file_digest(binary, "sha256").hexdigest()


def setup_vnc(ctx):
    setup_desktop_client(ctx, "vnc")


def setup_rdp(ctx):
    setup_desktop_client(ctx, "rdp")


SIGNED_MAIL_CASES = {
    "TC-BROWSER-012",
    "TC-BV2-LINK-MAIL-001",
    "TC-MODULES-101",
    MAIL_LIFECYCLE_CASE,
    "TC-MAIL-BULK-03", "TC-MODULES-059", "TC-MODULES-068", "TC-MODULES-070", "TC-MODULES-076",
    "TC-MODULES-077", "TC-MODULES-079", "TC-MODULES-081", "TC-MODULES-083", "TC-MODULES-086",
    "TC-MODULES-088", "TC-MODULES-091", "TC-MODULES-092", "TC-MODULES-095", "TC-MODULES-096",
    "TC-MODULES-098",
}


def setup_mail(ctx):
    if ctx.case_id not in SIGNED_MAIL_CASES or (ctx.cfg.get("app") or {}).get("mode") != "native":
        raise RuntimeError("Signed Mail input requires the native package verifier")
    raw = os.environ.get("QA_SIGNED_MAIL_ROOT")
    if not raw:
        raise RuntimeError("QA_SIGNED_MAIL_ROOT is required to locate the signed artifact")
    source = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True, **console_kwargs()).strip()
    manifest = Path(__file__).resolve().parents[6] / "src-tauri/plugins/mail/module.json"
    expected = json.loads(manifest.read_text(encoding="utf-8"))
    version, frontend = expected["version"], expected["entry"]["frontend"]
    from .. import browser_mail
    platform_id = platform_key()
    pinned = browser_mail.release_input(Path(raw), ctx.case_id, platform_id)
    package_source = source
    if pinned:
        release_receipt, _ = browser_mail.release_profile(platform_id)
        package_source = release_receipt["sourceSha"]
        version, frontend = release_receipt["version"], "frontend/index.js"
    receipt, archive, signature, _ = load_artifact(Path(raw), package_source, platform_id, "mail", version=version)
    if pinned:
        receipt["testedCoreSourceSha"] = source
    host = "taomni-plugin-mail.exe" if platform.system() == "Windows" else "taomni-plugin-mail"
    with zipfile.ZipFile(archive) as package:
        with package.open(host) as binary:
            receipt["hostSha256"] = hashlib.file_digest(binary, "sha256").hexdigest()
        with package.open(frontend) as entry:
            receipt["frontendSha256"] = hashlib.file_digest(entry, "sha256").hexdigest()
    owned = Path(ctx.case_dir).resolve() / "signed-mail"
    owned.mkdir()
    destination = owned / archive.name
    shutil.copyfile(archive, destination)
    (owned / "provenance.json").write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf-8")
    ctx.signed_mail = {"host": host, "frontend": frontend, "receipt": receipt}
    ctx.values.update(mail_signed_archive=destination.as_posix(), mail_signed_signature=signature)
    if ctx.case_id == MAIL_LIFECYCLE_CASE:
        setup_business_lifecycle(
            ctx, "mail", Path(raw), owned, receipt, archive, prefix="mail",
        )


def setup_screenshot(ctx):
    if ctx.case_id not in {"TC-MODULES-061", "TC-MODULES-062", SCREENSHOT_LIFECYCLE_CASE} or (ctx.cfg.get("app") or {}).get("mode") != "native":
        raise RuntimeError("Signed Screenshot input requires its registered native case")
    setting = "QA_SIGNED_SCREENSHOT_ROOT"
    raw = os.environ.get(setting)
    if not raw:
        raise RuntimeError(f"{setting} is required to locate the signed artifact")
    source = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True, **console_kwargs()).strip()
    manifest = Path(__file__).resolve().parents[6] / "src-tauri/plugins/screenshot/module.json"
    expected = json.loads(manifest.read_text(encoding="utf-8"))
    version, frontend = expected["version"], expected["entry"]["frontend"]
    info, archive, signature, _ = load_artifact(
        Path(raw), source, platform_key(), "screenshot", version=version,
    )
    host = "taomni-plugin-screenshot.exe" if platform.system() == "Windows" else "taomni-plugin-screenshot"
    with zipfile.ZipFile(archive) as package:
        with package.open(host) as binary:
            info["hostSha256"] = hashlib.file_digest(binary, "sha256").hexdigest()
        with package.open(frontend) as script:
            info["frontendSha256"] = hashlib.file_digest(script, "sha256").hexdigest()
    owned = Path(ctx.case_dir).resolve() / "signed-screenshot"
    owned.mkdir()
    destination = owned / archive.name
    shutil.copyfile(archive, destination)
    (owned / "provenance.json").write_text(json.dumps(info, indent=2) + "\n", encoding="utf-8")
    ctx.signed_screenshot = {"host": host, "receipt": info}
    ctx.values.update(screenshot_signed_archive=destination.as_posix(), screenshot_signed_signature=signature)
    if ctx.case_id == SCREENSHOT_LIFECYCLE_CASE:
        setup_business_lifecycle(
            ctx, "screenshot", Path(raw), owned, info, archive, prefix="screenshot",
        )


VNC_SERVER_CASE = "TC-MODULES-063"


def server_settings_provenance(ctx, receipt, frontend):
    receipt["frontendSha256"] = hashlib.sha256(frontend).hexdigest()
    installed = isolated_data_root(ctx) / "plugins" / receipt["slug"] / "versions" / receipt["version"]
    ctx.values.update(server_settings_frontend=(installed / "frontend/index.js").as_posix(),
                      server_settings_frontend_sha256=receipt["frontendSha256"],
                      server_settings_module_version=receipt["version"])


def setup_vnc_server(ctx):
    if ctx.case_id not in {VNC_SERVER_CASE, VNC_SERVER_LIFECYCLE_CASE} or (ctx.cfg.get("app") or {}).get("mode") != "native":
        raise RuntimeError("Signed VNC Server input requires its registered native case")
    setting = "QA_SIGNED_VNC_SERVER_ROOT"
    raw = os.environ.get(setting)
    if not raw:
        raise RuntimeError(f"{setting} is required to locate the signed artifact")
    source = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True, **console_kwargs()).strip()
    info, archive, signature, frontend = load_artifact(
        Path(raw), source, platform_key(), "vnc-server", version=None,
    )
    server_settings_provenance(ctx, info, frontend)
    host = "taomni-plugin-vnc-server.exe" if platform.system() == "Windows" else "taomni-plugin-vnc-server"
    with zipfile.ZipFile(archive) as package, package.open(host) as binary:
        info["hostSha256"] = hashlib.file_digest(binary, "sha256").hexdigest()
    owned = Path(ctx.case_dir).resolve() / "signed-vnc-server"
    owned.mkdir()
    destination = owned / archive.name
    shutil.copyfile(archive, destination)
    (owned / "provenance.json").write_text(json.dumps(info, indent=2) + "\n", encoding="utf-8")
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = listener.getsockname()[1]
    legacy_settings = json.dumps({
        "port": port, "bindAddress": "127.0.0.1", "viewOnly": False,
        "sharedDesktop": True, "password": "qaVNC7pw",
    })
    database = isolated_data_root(ctx) / "taomni.db"
    with closing(sqlite3.connect(database)) as connection, connection:
        connection.execute(
            "CREATE TABLE IF NOT EXISTS server_configs "
            "(server_type TEXT PRIMARY KEY, config_json TEXT NOT NULL, updated_at INTEGER NOT NULL)"
        )
        connection.executemany("INSERT INTO server_configs VALUES (?, ?, 1)", [
            ("vnc", legacy_settings),
            ("http", '{"port":18080}'),
        ])
    ctx.signed_vnc_daemon = {"host": host, "receipt": info, "port": port, "legacy_settings": legacy_settings}
    ctx.values.update(vnc_daemon_archive=destination.as_posix(), vnc_daemon_signature=signature,
                      vnc_daemon_port=port)
    if ctx.case_id == VNC_SERVER_LIFECYCLE_CASE:
        setup_business_lifecycle(ctx, "vnc-server", Path(raw), owned, info, archive, prefix="vnc_server")


RDP_SERVER_CASE = "TC-MODULES-065"


def setup_rdp_server(ctx):
    if ctx.case_id not in {RDP_SERVER_CASE, RDP_SERVER_LIFECYCLE_CASE} or (ctx.cfg.get("app") or {}).get("mode") != "native":
        raise RuntimeError("Signed RDP Server input requires its registered native case")
    raw = os.environ.get("QA_SIGNED_RDP_SERVER_ROOT")
    if not raw:
        raise RuntimeError("QA_SIGNED_RDP_SERVER_ROOT is required to locate the signed artifact")
    source = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True, **console_kwargs()).strip()
    receipt, archive, signature, frontend = load_artifact(
        Path(raw), source, platform_key(), "rdp-server", version=None,
    )
    server_settings_provenance(ctx, receipt, frontend)
    host = "taomni-plugin-rdp-server.exe" if platform.system() == "Windows" else "taomni-plugin-rdp-server"
    with zipfile.ZipFile(archive) as package, package.open(host) as binary:
        receipt["hostSha256"] = hashlib.file_digest(binary, "sha256").hexdigest()
    owned = Path(ctx.case_dir).resolve() / "signed-rdp-server"
    owned.mkdir()
    destination = owned / archive.name
    shutil.copyfile(archive, destination)
    (owned / "provenance.json").write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf-8")
    port = int(os.environ["QA_RDP_PORT"])
    legacy_settings = json.dumps({
        "port": port,
        "bindAddress": "127.0.0.1",
        "username": os.environ["QA_RDP_USER"],
        "password": os.environ["QA_RDP_PASSWORD"],
        "viewOnly": True,
        "clipboardServerToClient": "text",
        "microphone": False,
    })
    database = isolated_data_root(ctx) / "taomni.db"
    with closing(sqlite3.connect(database)) as connection, connection:
        connection.execute(
            "CREATE TABLE IF NOT EXISTS server_configs "
            "(server_type TEXT PRIMARY KEY, config_json TEXT NOT NULL, updated_at INTEGER NOT NULL)"
        )
        connection.executemany("INSERT INTO server_configs VALUES (?, ?, 1)", [
            ("rdp", legacy_settings),
            ("http", '{"port":18080}'),
        ])
    ctx.signed_rdp_server = {
        "host": host, "receipt": receipt, "port": port, "legacy_settings": legacy_settings,
    }
    ctx.values.update(rdp_server_archive=destination.as_posix(), rdp_server_signature=signature)
    if ctx.case_id == RDP_SERVER_LIFECYCLE_CASE:
        setup_business_lifecycle(ctx, "rdp-server", Path(raw), owned, receipt, archive, prefix="rdp_server")


SERVERS_CASE = "TC-MODULES-066"


def setup_servers(ctx):
    if ctx.case_id not in {SERVERS_CASE, SERVERS_LIFECYCLE_CASE} or (ctx.cfg.get("app") or {}).get("mode") != "native":
        raise RuntimeError("Signed Local servers input requires its registered native case")
    raw = os.environ.get("QA_SIGNED_SERVERS_ROOT")
    if not raw:
        raise RuntimeError("QA_SIGNED_SERVERS_ROOT is required to locate the signed artifact")
    source = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True, **console_kwargs()).strip()
    info, archive, signature, frontend = load_artifact(
        Path(raw), source, platform_key(), "servers", version=None,
    )
    server_settings_provenance(ctx, info, frontend)
    host = "taomni-plugin-servers.exe" if platform.system() == "Windows" else "taomni-plugin-servers"
    with zipfile.ZipFile(archive) as package, package.open(host) as binary:
        info["hostSha256"] = hashlib.file_digest(binary, "sha256").hexdigest()
    owned = Path(ctx.case_dir).resolve() / "signed-servers"
    owned.mkdir()
    destination = owned / archive.name
    shutil.copyfile(archive, destination)
    (owned / "provenance.json").write_text(json.dumps(info, indent=2) + "\n", encoding="utf-8")
    ctx.signed_servers = {"host": host, "receipt": info}
    if ctx.case_id == SERVERS_LIFECYCLE_CASE:
        setup_business_lifecycle(
            ctx, "servers", Path(raw), owned, info, archive, prefix="servers",
        )
    if ctx.case_id == SERVERS_CASE:
        rows = {
            "http": json.dumps({"port": 28489, "bindAddress": "127.0.0.1", "rootDir": ctx.values["local_servers_http_root"]}),
            "ssh": json.dumps({
                "port": 28491, "bindAddress": "127.0.0.1", "rootDir": ctx.values["local_servers_ssh_root"],
                "password": ctx.values["local_servers_ssh_password"], "loginShell": False,
            }),
            "vnc": '{"port":15900}',
            "rdp": '{"port":13389}',
        }
        database = isolated_data_root(ctx) / "taomni.db"
        with closing(sqlite3.connect(database)) as connection, connection:
            connection.execute(
                "CREATE TABLE IF NOT EXISTS server_configs "
                "(server_type TEXT PRIMARY KEY, config_json TEXT NOT NULL, updated_at INTEGER NOT NULL)"
            )
            connection.executemany(
                "INSERT INTO server_configs VALUES (?, ?, 1)", rows.items(),
            )
        ctx.signed_servers["legacy_rows"] = rows
    ctx.values.update(local_servers_archive=destination.as_posix(), local_servers_signature=signature)


def setup_desktop_client(ctx, protocol):
    if (ctx.cfg.get("app") or {}).get("mode") != "native":
        raise RuntimeError("The signed desktop client requires the native package verifier")
    setting = f"QA_SIGNED_{protocol.upper()}_ROOT"
    raw = os.environ.get(setting)
    if not raw:
        raise RuntimeError(f"{setting} is required to locate the signed artifact")
    source = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True, **console_kwargs()).strip()
    slug = f"{protocol}-client"
    manifest = Path(__file__).resolve().parents[6] / "src-tauri" / "plugins" / slug / "module.json"
    version = json.loads(manifest.read_text(encoding="utf-8"))["version"]
    receipt, archive, signature, frontend = load_artifact(Path(raw), source, platform_key(), slug, version=version)
    if not frontend:
        raise RuntimeError("The signed package has no renderer bytes")
    receipt["frontendSha256"] = hashlib.sha256(frontend).hexdigest()
    owned = Path(ctx.case_dir).resolve() / f"signed-{protocol}"
    owned.mkdir()
    destination = owned / archive.name
    shutil.copyfile(archive, destination)
    (owned / "provenance.json").write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf-8")
    ctx.values.update({
        f"{protocol}_signed_archive": destination.as_posix(),
        f"{protocol}_signed_signature": signature,
        f"{protocol}_signed_version": receipt["version"],
    })
    if LIFECYCLE_CASES.get(ctx.case_id) == slug:
        setup_business_lifecycle(ctx, slug, Path(raw), owned, receipt, archive, prefix=f"{protocol}_client")

