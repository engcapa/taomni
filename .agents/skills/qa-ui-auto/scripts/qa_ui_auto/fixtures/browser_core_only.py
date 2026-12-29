"""Fresh, closed TC-BV2-009 scope. No path, command, script or URL comes from the case."""
from __future__ import annotations

from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import platform
import re
from urllib.parse import urlsplit

from native_build import QA_APP_ID, ROOT, verify_identity

from ..browser_core_contract import inspect_registration, inspect_windows_package, retired_commands
from ..browser_core_linux import inspect_linux_package
from ..provenance import source_identity
from ..steps import StepError
from .backup_policy import isolated_data_root

CASE = "TC-BV2-009"
FIXTURES = ("reset_db", "browser_core_only", "browser_site")
FLOW = ("startup", "hash", "after-hash", "query", "after-query", "clean", "after-clean", "finished")
RETAINED = b"QA-only detached window history marker. No site credentials.\n"
MARKER = "qa-bv2-009-retained.txt"
ORIGINS = {"Windows": "http://tauri.localhost", "Linux": "tauri://localhost"}


@dataclass
class Scope:
    mode: str
    directory: Path
    names: tuple[str, ...]
    origin: str
    binary: Path | None = None
    binary_digest: str = ""
    current: int = 0
    application: tuple | None = None
    initial_uri: str | None = None
    system: str | None = None


def case_directory(owner) -> Path:
    directory = Path(owner.case_dir).absolute()
    if (owner.case_id != CASE or tuple(owner.fixtures) != FIXTURES
            or directory.name != CASE or directory.resolve() != directory or not directory.is_dir()):
        raise StepError("The Core retirement check requires its exact case, directory and fixtures")
    if owner.cfg["app"]["mode"] == "native" and Path(owner.report_root).absolute() != directory.parent:
        raise StepError("The native case is outside its report root")
    return directory


def preview_origin(url: str) -> str:
    value = urlsplit(url)
    if (value.scheme not in ("http", "https") or value.hostname not in ("localhost", "127.0.0.1", "::1")
            or value.username is not None or value.password is not None
            or value.query or value.fragment or value.path not in ("", "/", "/index.html")):
        raise StepError("Core retirement requires the local Browser QA origin")
    return f"{value.scheme}://{value.netloc}"


def retained_marker(owner, *, create=False) -> str:
    """Legacy files are opaque. Only an exclusive inert marker is ever created or read."""
    data = isolated_data_root(owner)
    plugins = data / "plugins"
    if plugins.is_symlink() or plugins.resolve() != plugins or os.path.lexists(plugins / "tao-browser"):
        raise StepError("Unexpected Browser module directory in the clean QA profile")
    root = data / "browser"
    private = root / "private"
    marker = private / MARKER
    if create:
        root.mkdir()
        private.mkdir()
        with marker.open("xb") as output:
            output.write(RETAINED)
    if (any(p.is_symlink() or p.resolve() != p for p in (root, private, marker))
            or not root.is_dir() or not private.is_dir() or not marker.is_file()
            or set(root.iterdir()) != {private} or set(private.iterdir()) != {marker}
            or marker.stat().st_size != len(RETAINED) or marker.stat().st_nlink != 1
            or marker.read_bytes() != RETAINED):
        raise StepError("The synthetic legacy Browser directory was modified or redirected")
    return hashlib.sha256(RETAINED).hexdigest()


def candidate(owner, scope: Scope) -> dict:
    system = platform.system()
    if system not in ORIGINS or scope.origin != ORIGINS[system]:
        raise StepError("Missing platform-specific Core application owner check")
    linux = system == "Linux"
    receipt = json.loads((scope.directory.parent / "native-isolation.json").read_text(encoding="utf-8"))
    binary = Path(receipt.get("binary", ""))
    if (receipt.get("identifier") != QA_APP_ID or not binary.is_absolute()
            or binary.resolve() != binary
            or (binary.name != "taomni" if linux else binary.name.casefold() != "taomni.exe")):
        raise StepError("Expected the isolated Taomni QA application")
    record = verify_identity(binary)
    if (not re.fullmatch("[0-9a-f]{64}", str(receipt.get("binary_sha256")))
            or any(record.get(k) != receipt.get(k) for k in ("binary_sha256", "source_sha256", "profile"))
            or record.get("platform") != system or record.get("profile") not in ("release", "debug")
            or record.get("source_sha256") != source_identity(ROOT)):
        raise StepError("The native isolation, current source and binary identities must agree")
    inspect = inspect_linux_package if linux else inspect_windows_package
    scope.binary = binary
    scope.binary_digest = record["binary_sha256"]
    scope.system = system
    return {
        "profile": record["profile"], "binarySha256": scope.binary_digest,
        "sourceSha256": record["source_sha256"],
        "application": QA_APP_ID, "package": inspect(binary, scope.names),
        "retainedSha256": retained_marker(owner, create=True),
    }


def setup(owner):
    directory = case_directory(owner)
    mode = owner.cfg["app"]["mode"]
    if mode not in ("browser", "native") or getattr(owner, "browser_core_only", None) is not None:
        raise StepError("Core retirement requires one fresh QA scope")
    names = retired_commands(ROOT)
    registration = inspect_registration(ROOT, names)
    origin = (preview_origin(owner.cfg["app"]["base_url"]) if mode == "browser"
              else ORIGINS.get(platform.system(), ""))
    scope = Scope(mode, directory, names, origin)
    evidence = {"case": CASE, "mode": mode, "registration": registration}
    if mode == "native":
        evidence["candidate"] = candidate(owner, scope)
    with (directory / "core-only-preflight.json").open("x", encoding="utf-8") as stream:
        json.dump(evidence, stream, indent=2, sort_keys=True)
    owner.browser_core_only = scope


def require_scope(ctx, phase: str) -> tuple[object, Scope]:
    owner = getattr(ctx, "fixture_context", None) or ctx
    scope = getattr(owner, "browser_core_only", None)
    if (not isinstance(scope, Scope) or scope.directory != case_directory(owner)
            or Path(ctx.case_dir).absolute() != scope.directory
            or ctx.cfg["app"]["mode"] != scope.mode or not hasattr(owner, "browser_site_servers")
            or scope.current >= len(FLOW) or phase != FLOW[scope.current]
            or scope.names != retired_commands(ROOT)):
        raise StepError("Unexpected TC-BV2-009 phase, inventory, site or ownership")
    return owner, scope
