"""TC-BV2-009. Inspect registration and packaging without invoking retired handlers."""
from __future__ import annotations

import hashlib
import json
import mmap
from pathlib import Path
import re

from .browser_core_windows import IMAGE_NAMES
from .steps import StepError

INVENTORY = "docs-feature/tao-browser-v2/legacy-compatibility-inventory.md"
INVENTORY_DIGEST = "56c2966ca463775fc91be7f18e78dc2ed95260a5969eaa6f0220e036f404d9e2"
TRANSITION = ("browser_retire_empty_main", "browser_transfer_pending")
RETIRED_DIGEST = "32973cf26d29760f92d610591f6e0cc374c62438e39b74396121bc0640f450dc"
LIVE = ("core_document_policy", "core_web_link", "get_app_proxy_config")
CEF = re.compile(
    r"(?:^|[._/-])(?:libcef(?:_dll_wrapper)?|cef(?:client|simple|_sandbox|_subprocess)?"
    r"|taomni[_-]cef\w*|taomni-plugin-tao-browser|chrome_elf)(?:$|[._/-])",
    re.IGNORECASE,
)
RESOURCE_ROOTS = frozenset((
    "resources", "assets", "runtime", "runtimes", "bin", "lib", "locales", "_up_", "plugins", "modules",
))
# CEF archive payload names from scripts/browser-v2/verify_cef_windows.py.
# These also overlap Chromium, so a hit is a reason to inspect the packaging.
RUNTIME_FILES = IMAGE_NAMES | {
    "libcef.so", "chrome-sandbox", "chrome_sandbox", "libcef.lib", "v8_context_snapshot.bin", "icudtl.dat", "resources.pak",
    "chrome_100_percent.pak", "chrome_200_percent.pak", "devtools_resources.pak",
}


def retired_commands(root: Path) -> tuple[str, ...]:
    """Use the actual reviewed inventory and pin both its members and cardinality."""
    source = (root / INVENTORY).read_text(encoding="utf-8")
    names = tuple(sorted(re.findall(r"^\| \x60(browser_\w+)\x60 \|", source, re.MULTILINE)))
    digest = hashlib.sha256("\n".join(names).encode("ascii")).hexdigest()
    if len(names) != 48 or len(set(names)) != 48 or digest != INVENTORY_DIGEST:
        raise StepError("The reviewed 48-command Browser inventory changed")
    reviewed = tuple(sorted((*names, *TRANSITION)))
    full_digest = hashlib.sha256(("\n".join(reviewed) + "\n").encode("ascii")).hexdigest()
    if len(set(reviewed)) != 50 or full_digest != RETIRED_DIGEST:
        raise StepError("The two transitional Browser command names changed")
    return reviewed


def _source(root: Path, relative: str) -> str:
    path = root / relative
    if not path.is_file() or path.resolve() != path or not path.stat().st_size:
        raise StepError(f"Missing or redirected dispatch input: {relative}")
    return path.read_text(encoding="utf-8")


def _reject_legacy(text: str, names: tuple[str, ...], label: str) -> None:
    hits = {item for item in names if re.search(r"\b" + item + r"\b", text)}
    if hits:
        raise StepError(f"Retired {label} IPC remains: {', '.join(sorted(hits))}")


def inspect_registration(root: Path, names: tuple[str, ...]) -> dict:
    """Cover generated handlers and the hand-written dispatcher outside generate_handler!."""
    lib = _source(root, "src-tauri/src/lib.rs")
    router = _source(root, "src-tauri/src/commands/mod.rs")
    sources = sorted(p.relative_to(root).as_posix()
                     for p in (root / "src-tauri/src/commands").rglob("*.rs"))
    rust = "\n".join([lib, *(_source(root, name) for name in sources)])
    stub = _source(root, "src/stubs/tauri-core.ts")
    native_menu = _source(root, "src/lib/nativeAppMenu.ts")
    windows = _source(root, "src-tauri/src/windowing/mod.rs")
    if (".invoke_handler(commands::handle)" not in lib or "invoke.message.command()" not in router
            or not re.search(r"_\s*=>\s*false\b", router)):
        raise StepError("Cannot establish the live Tauri command dispatcher")
    handlers = set()
    for body in re.findall(r"tauri::generate_handler!\s*\[([\s\S]*?)\]", rust):
        handlers.update(item.rsplit("::", 1)[-1].strip()
                        for item in re.sub(r"//[^\n]*", "", body).split(",") if item.strip())
    if not set(LIVE) <= handlers or any(f'"{name}"' not in rust for name in LIVE):
        raise StepError("The current Core handlers or their routes are missing")
    if (not re.search(r"export\s+async\s+function\s+invoke\b", stub)
            or not all(re.search(r"""['"]""" + name + r"""['"]""", stub) for name in LIVE)):
        raise StepError("The current preview command dispatcher is missing")
    _reject_legacy(rust, names, "native")
    _reject_legacy(stub, names, "preview")
    if (re.search(r"\bmod\s+browser\s*;|\bbrowser::commands\b|\bBrowserRuntime\b", rust)
            or re.search(r'command.*(?:starts_with|strip_prefix)\s*\(\s*"browser', router)
            or (root / "src-tauri/src/browser/commands.rs").exists()
            or (root / "src-tauri/capabilities/browser.json").exists()):
        raise StepError("An old native Browser route, runtime or capability remains")
    # Do not ask the OS to create a window as a negative control. Verify that
    # the real shared opener rejects the old kind before any window lookup.
    validator = re.search(r"fn validate_kind\([^)]*\)[^{]*\{(.*?)\n\}", windows, re.DOTALL)
    opener = windows.partition("pub async fn open_detached_window(")[2]
    if (not validator or '"browser"' in validator[1] or '"sftp"' not in validator[1]
            or "unsupported detached window kind" not in validator[1]
            or not re.match(r"[^{]*\{\s*validate_kind\(&kind\)\?;", opener)):
        raise StepError("The shared window opener lacks its detached Browser rejection")
    prefix = re.findall(r"""\bcmd\.(?:startsWith|includes)\(\s*['"]browser_?['"]\s*\)""", stub)
    denial = re.search(
        r"""cmd\.startsWith\(\s*['"]browser_['"]\s*\)\s*\)\s*\{?\s*throw\s+new\s+Error\(""", stub,
    )
    if not denial or len(prefix) != 1:
        raise StepError("The preview must reject the retired prefix before dispatch")
    if (re.search(r"""\binvokeBrowser\b|['"]\./commands/browser['"]""", stub)
            or (root / "src/stubs/commands/browser.ts").exists()):
        raise StepError("An old Browser preview dispatcher remains")
    if ("new-terminal" not in native_menu
            or re.search(r"""(?:action|id)\s*:\s*['"]browser(?:['":-])""", native_menu)):
        raise StepError("The native menu specification is missing or retains online actions")
    package = json.loads(_source(root, "src-tauri/tauri.conf.json"))
    bundle = package.get("bundle")
    if not isinstance(bundle, dict) or "resources" not in bundle:
        raise StepError("Cannot inspect the Core bundle resources")
    for key in ("resources", "externalBin"):
        values = bundle.get(key, [])
        if isinstance(values, dict):
            values = [*values.keys(), *values.values()]
        if not isinstance(values, list) or any(
            not isinstance(value, str) or CEF.search(value.replace("\\", "/"))
            or value.replace("\\", "/").rsplit("/", 1)[-1].casefold() in RUNTIME_FILES
            for value in values
        ):
            raise StepError("Unexpected CEF resource or launcher in the Core bundle")
    return {
        "inventorySha256": INVENTORY_DIGEST, "inventoryCount": len(names) - len(TRANSITION),
        "allNamesSha256": RETIRED_DIGEST, "transitional": list(TRANSITION), "reviewed": len(names),
        "retiredRoutes": {name: {"native": False, "preview": False} for name in names},
        "positiveControls": list(LIVE), "generatedHandlers": len(handlers),
        "nativeMenuBrowser": False, "declaredCefResources": False, "nativeDetachedKind": False,
        "preflightBusinessRequests": 0,
    }


def inspect_windows_package(binary: Path, names: tuple[str, ...]) -> dict:
    """Inspect the verified candidate only. Never traverse build caches or a user directory."""
    if binary.name.casefold() != "taomni.exe" or binary.resolve() != binary or not binary.is_file():
        raise StepError("Expected the unredirected Windows QA binary")
    return _inspect_image_and_resources(binary, names, b"MZ")


def _inspect_image_and_resources(binary: Path, names: tuple[str, ...], header: bytes) -> dict:
    with binary.open("rb") as stream, mmap.mmap(stream.fileno(), 0, access=mmap.ACCESS_READ) as image:
        if image[:len(header)] != header or not any(image.find(name.encode("ascii")) >= 0 for name in LIVE):
            raise StepError("The QA image lacks recognizable current Core commands")
        retired = tuple(name.encode("ascii") for name in names)
        width = max(map(len, retired))
        offset = image.find(b"browser_")
        while offset >= 0:
            if image[offset:offset + width].startswith(retired):
                raise StepError("The QA image contains a retired command name requiring review")
            offset = image.find(b"browser_", offset + 1)
    pending = [binary.parent]
    inspected = 0
    while pending:
        directory = pending.pop()
        for entry in directory.iterdir():
            name = entry.name.casefold()
            inspected += 1
            if inspected > 50_000:
                raise StepError("Unexpectedly large candidate resource tree")
            if name in RUNTIME_FILES or CEF.search(name):
                raise StepError("The Core package contains a CEF resource or helper")
            # Cargo release directories also contain deps, build and incremental.
            # Only application resource locations can belong to this package.
            if directory == binary.parent and name not in RESOURCE_ROOTS:
                continue
            if entry.is_symlink() or entry.resolve() != entry:
                raise StepError("Redirected Core resource path")
            if entry.is_dir():
                pending.append(entry)
            elif not entry.is_file():
                raise StepError("Unexpected Core resource entry")
    return {"positiveMarker": True, "retiredCommandMarkers": 0,
            "packageEntries": inspected, "cefResources": False}
