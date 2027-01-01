"""Inert same-name residue in one disposable native profile. No module code."""
from __future__ import annotations

import hashlib
import json
from pathlib import Path

from .backup_policy import isolated_data_root

CASE = "TC-BV2-001"
AGENT_CASE = "TC-BV2-AGENT-OFF-001"
SLUG = "tao-browser"
FILES = {
    "active.json": b'{"activeVersion":"0.0.7","previousVersion":null}\n',
    "versions/0.0.7/module.json": (
        b'{"slug":"tao-browser","id":"taomni-plugin-tao-browser",'
        b'"name":"Unverified local residue","version":"0.0.7","status":"stable",'
        b'"permissions":["fs.dataDir","network.egress"],"commands":["browser/openPage"]}\n'
    ),
    "data/previous.txt": b"synthetic retained document, not an installation\n",
}


def inventory(root: Path) -> dict:
    """Never follow a link or hash an unknown file in a failed observation."""
    if root.resolve() != root or not root.is_dir():
        raise ValueError("Missing or redirected residue directory")
    expected_dirs = {"data", "versions", "versions/0.0.7"}
    seen_dirs, files = set(), {}
    pending = [root]
    while pending:
        for path in pending.pop().iterdir():
            name = path.relative_to(root).as_posix()
            if path.is_symlink() or path.resolve() != path:
                raise ValueError("Unexpected link in residue")
            if name in expected_dirs and path.is_dir():
                seen_dirs.add(name)
                pending.append(path)
                continue
            if name not in FILES or not path.is_file():
                raise ValueError("Unexpected artifact in residue")
            info = path.stat()
            if info.st_nlink != 1 or info.st_size != len(FILES[name]):
                raise ValueError("Retained file was linked or resized")
            raw = path.read_bytes()
            if raw != FILES[name]:
                raise ValueError("Retained file contents changed")
            files[name] = {"bytes": len(raw), "sha256": hashlib.sha256(raw).hexdigest()}
    if seen_dirs != expected_dirs or files.keys() != FILES.keys():
        raise ValueError("Residue tree is incomplete")
    return files


def setup(ctx):
    if ctx.case_id not in (CASE, AGENT_CASE):
        raise RuntimeError("The Browser residue fixture requires a registered native case")
    if ctx.case_id == AGENT_CASE and tuple(ctx.fixtures) != ("reset_db", "browser_site", "browser_residue"):
        raise RuntimeError("The Agent boundary fixture requires its isolated site and fresh profile")
    data = isolated_data_root(ctx)
    plugins = data / "plugins"
    if plugins.resolve() != plugins:
        raise RuntimeError("Refusing redirected module storage")
    plugins.mkdir(exist_ok=True)
    root = plugins / SLUG
    root.mkdir()
    for name, raw in FILES.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        with path.open("xb") as stream:
            stream.write(raw)
    # An old enabled preference must not promote an unsigned directory.
    with (plugins / "state.json").open("x", encoding="utf-8") as stream:
        json.dump({SLUG: True}, stream)
    ctx.browser_residue = inventory(root)
    (Path(ctx.case_dir) / "residue-before.json").write_text(
        json.dumps(ctx.browser_residue, indent=2, sort_keys=True), encoding="utf-8",
    )
