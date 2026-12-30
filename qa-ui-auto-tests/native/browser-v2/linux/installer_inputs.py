"""Local inputs for the signed QA installation probe, not a release SBOM."""
from __future__ import annotations

import hashlib
import os
from pathlib import Path
import re
import stat

from distribution import regular, require


def files(root: Path):
    """Walk only the named input trees. Do not enter package manager or build caches."""
    require(stat.S_ISDIR(root.lstat().st_mode) and root.resolve() == root, "linked input directory")
    for path in root.iterdir():
        if path.name in {"node_modules", "__pycache__", "target", ".git"}:
            continue
        mode = path.lstat().st_mode
        if stat.S_ISDIR(mode):
            yield from files(path)
        else:
            require(stat.S_ISREG(mode), "linked or special build input")
            yield path


def fingerprint(path: Path) -> str:
    def stamp(info):
        return info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns

    expected = stamp(regular(path))
    with os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as stream:
        require(stamp(os.fstat(stream.fileno())) == expected, "changed build input")
        value = hashlib.file_digest(stream, "sha256").hexdigest()
        require(stamp(os.fstat(stream.fileno())) == expected and stamp(regular(path)) == expected,
                "changed build input")
        return value


def capture(root: Path, here: Path) -> dict:
    # Cargo's Linux lib test includes Core modules, fixtures and embedded
    # assets outside the installer. Keep the original required anchors even
    # if a checkout is incomplete. Generated Rust code is covered by the
    # installer binary digest. Dependencies in the Cargo cache are not local
    # source inputs and are not traversed.
    cargo = root / "src-tauri"
    sources = {root / name for name in (
        ".cargo/config.toml", "package.json", "scripts/opencode-go-protocol-seed.json",
        "src/components/viewer/markdown/drawioFrame.js",
    )}
    sources.update(cargo / name for name in (
        "Cargo.lock", "Cargo.toml", "build.rs", "tauri.conf.json", "tauri.linux.conf.json",
        "tauri.macos.conf.json", "tauri.windows.conf.json", "crates/taomni-plugin-api/Cargo.toml",
        "crates/taomni-plugin-api/schema/module.schema.json", "src/plugin/verify/cef_linux_qa.rs",
        "src/plugin/verify.rs", "src/plugin/install.rs", "src/plugin/installation.rs",
        "src/plugin/verify/cef_linux_qa/admission.rs",
        "src/plugin/verify/cef_linux_qa/faults.rs",
        "src/plugin/verify/cef_linux_qa/replacement.rs", "resources/sockscap/linux/README.md",
    ))
    for name in ("src", "vendor", "crates", "capabilities", "proto", "thrift", "icons",
                 "tests/fixtures/backup", "resources/licenses"):
        sources.update(files(cargo / name))
    mobile = cargo / "resources/mobile-web"
    if os.path.lexists(mobile):
        sources.update(files(mobile))
    sources.update((cargo / "resources").glob("*.json"))
    sources.update((cargo / "plugins").glob("*/module.json"))
    for name in ("docs-feature/opencode-go-provider/fixtures", "qa-ui-auto-tests/fixtures/taoffice"):
        sources.update(files(root / name))
    sources.update(path for path in files(here) if path.suffix in (".c", ".cc", ".h", ".py", ".sh"))
    return {path.relative_to(root).as_posix(): fingerprint(path) for path in sorted(sources)}



ANCHORS = {"src-tauri/src/lib.rs", "src-tauri/src/plugin/install.rs", "src-tauri/src/plugin/verify.rs",
           "src-tauri/src/plugin/installation.rs", "src-tauri/src/plugin/verify/cef_linux_qa.rs",
           "src-tauri/src/plugin/verify/cef_linux_qa/admission.rs",
           "src-tauri/src/plugin/verify/cef_linux_qa/faults.rs",
           "src-tauri/src/plugin/verify/cef_linux_qa/replacement.rs"}
GENERATED = {"hbase.pb.rs", "mobile_assets.rs"}


def check_compiled(record: dict, sources: dict) -> None:
    """Check the redacted build summary without opening any path in the receipt."""
    local, generated = record["local"], record["generated"]
    require(isinstance(local, list) and all(isinstance(name, str) for name in local)
            and local == sorted(set(local)) and ANCHORS <= set(local) <= sources.keys(),
            "incomplete local installer inputs")
    require(isinstance(generated, dict) and GENERATED <= generated.keys() and 2 <= len(generated) <= 16
            and all((name in GENERATED or re.fullmatch("[0-9a-f]{64}", name))
                    and isinstance(value, str) and re.fullmatch("[0-9a-f]{64}", value)
                    for name, value in generated.items()), "unrecognized generated inputs")


def compiled(root: Path, binary: Path, sources: dict) -> dict:
    """Match rustc's two Makefile targets for this Linux lib test.

    The checkout may share a Cargo target with an older QA snapshot. Absolute
    dependencies in another checkout are not interchangeable. Do not publish
    absolute build paths or read any external dependency named by the file.
    """
    dep = binary.with_suffix(".d")
    require(0 < regular(dep).st_size <= 4 * 1024**2, "invalid dependency file")
    lines = dep.read_text().splitlines()
    require(len(lines) >= 3 and lines[1] == "" and lines[0].startswith(f"{dep}: ")
            and lines[2].startswith(f"{binary}: "), "different installer target")
    names = lines[0][len(str(dep)) + 2:]
    require(names == lines[2][len(str(binary)) + 2:] and "\0" not in names, "different target inputs")
    names = names.replace("\\ ", "\0")
    require("\\" not in names, "unsupported build path")
    parent = binary.parent.parent / "build"
    local, generated = set(), {}
    for word in names.split():
        path = Path(os.path.abspath(root / "src-tauri" / word.replace("\0", " ")))
        if path.is_relative_to(parent):
            parts = path.relative_to(parent).parts
            require(len(parts) == 3 and re.fullmatch(r"taomni-[0-9a-f]{16}", parts[0])
                    and parts[1] == "out" and path.name not in generated
                    and (path.name in GENERATED or re.fullmatch("[0-9a-f]{64}", path.name)),
                    "unexpected generated dependency")
            generated[path.name] = fingerprint(path)
        else:
            require(path.is_relative_to(root), "installer depends on a different checkout")
            local.add(path.relative_to(root).as_posix())
    record = {"local": sorted(local), "generated": generated}
    check_compiled(record, sources)
    return record
