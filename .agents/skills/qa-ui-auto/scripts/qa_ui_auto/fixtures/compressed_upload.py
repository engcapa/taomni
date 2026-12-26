"""Native SFTP inputs and independent hashes for a disposable SSH account."""
import hashlib
import os
from pathlib import Path
from uuid import uuid4

from . import platform_workspace_root


def setup(ctx):
    platform_workspace_root.setup(ctx)
    root = Path(ctx.values["platform_workspace_root"])
    source = root / "source"
    destination = root / "download"
    source.mkdir()
    destination.mkdir()
    token = uuid4().hex[:12]
    binary = source / f"noise-{token}.bin"
    with binary.open("wb") as stream:
        for _ in range(64):
            stream.write(os.urandom(1024 * 1024))
    text = source / f"text-{token}.txt"
    text.write_bytes(b"Compressed SFTP transfer\n" * 16384)
    # An empty directory cannot replace a regular file of the same name.
    conflict = root / "conflict"
    (conflict / text.name).mkdir(parents=True)
    ctx.values["upload_conflict"] = conflict.as_posix()
    ctx.values["upload_source"] = source.as_posix()
    ctx.values["download_target"] = destination.as_posix()
    for key, path in (("binary", binary), ("text", text)):
        ctx.values[f"{key}_name"] = path.name
        with path.open("rb") as stream:
            ctx.values[f"{key}_sha256"] = hashlib.file_digest(stream, "sha256").hexdigest()


def teardown(ctx):
    for folder in ("upload_source", "download_target"):
        for name in ("binary_name", "text_name"):
            if folder in ctx.values and name in ctx.values:
                (Path(ctx.values[folder]) / ctx.values[name]).unlink(missing_ok=True)
