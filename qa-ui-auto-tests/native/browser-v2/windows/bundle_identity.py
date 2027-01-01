"""Read-only comparison of extracted installers with a verified desktop."""
import argparse
from hashlib import sha256
import json
from pathlib import Path

# Tauri writes a single package-type marker after compilation. The original
# desktop and both installer payloads retain distinct artifact identities.
UNKNOWN = b"__TAURI_BUNDLE_TYPE_VAR_UNK"
TYPES = {"nsis": b"__TAURI_BUNDLE_TYPE_VAR_NSS", "msi": b"__TAURI_BUNDLE_TYPE_VAR_MSI"}
FORBIDDEN = {"libcef.dll", "chrome_elf.dll", "cef-index.json", "taomni_browser.exe",
             "taomni_browser.dll", "taomni-plugin-tao-browser.exe"}


def compare(original: bytes, payload: bytes, kind: str):
    marker = TYPES[kind]
    if original.count(UNKNOWN) != 1 or payload.count(marker) != 1:
        raise ValueError("Missing or ambiguous Tauri bundle type")
    if payload != original.replace(UNKNOWN, marker, 1):
        raise ValueError("Unexpected desktop payload change")
    return {"kind": kind, "desktop": sha256(original).hexdigest(), "marker": original.index(UNKNOWN),
            "installed": sha256(payload).hexdigest()}


def inspect(source, root, kind):
    identity = json.loads(source.with_name(source.name + ".qa-identity.json").read_bytes())
    if identity["identifier"] != "com.taomni.app.qa" or identity["profile"] != "release":
        raise ValueError("Missing isolated QA identity")
    original = source.read_bytes()
    if sha256(original).hexdigest() != identity["binary_sha256"]:
        raise ValueError("Build provenance mismatch")
    return payload(original, root, kind)


def payload(original, root, kind):
    if not root.is_dir() or root.resolve(strict=True) != root:
        raise ValueError("Expected a real installer extraction directory")
    candidates = []
    for path in root.rglob("*"):
        name = path.name.casefold()
        if (path.resolve(strict=True) != path or name in FORBIDDEN or name == "tao-browser"
                or name.endswith((".taomni-plugin", ".pak", ".qa-identity.json"))
                or (path.is_file() and path.stat().st_nlink != 1)):
            raise ValueError("Unexpected link or module content in desktop installer")
        if path.is_file() and name == "taomni.exe":
            candidates.append(path)
    executable, = candidates
    return compare(original, executable.read_bytes(), kind)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("source", type=Path)
    parser.add_argument("root", type=Path)
    parser.add_argument("kind", choices=TYPES)
    args = parser.parse_args()
    print(json.dumps(inspect(args.source.resolve(strict=True), args.root.resolve(strict=True), args.kind)))
