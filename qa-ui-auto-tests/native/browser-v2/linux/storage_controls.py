"""Real ENOSPC and interrupted publication inside two tiny disposable tmpfs mounts.

No package input or user-selected destination. This exercises the same local
copy, preflight and no-replace publish functions as the signed Linux control.
"""
from __future__ import annotations

import errno
import hashlib
import json
import os
from pathlib import Path
import signal
import stat
import subprocess
import sys
import tempfile

from distribution import digest, require
from publication import budget, copy_file, publish


MIB = 1024 * 1024
BASE = Path("/qa/controls/native/browser-v2/linux")
STORE = Path("/volume")


def free(path):
    info = os.statvfs(path)
    return info.f_bavail * info.f_frsize


def verify_mount(path: Path, cap: int):
    stats = os.statvfs(path)
    require(stats.f_blocks * stats.f_frsize == cap, "unexpected test volume size")
    entries = [line.split() for line in Path("/proc/self/mountinfo").read_text().splitlines()]
    require(len([r for r in entries if r[4] == str(path) and r[r.index("-")+1] == "tmpfs"]) == 1,
            "a dedicated disposable tmpfs is required")


def verify_before(old, item, original, pointer, proof):
    require(os.path.samestat(original, old.lstat()) and item.read_bytes() == b"installed"
            and digest(pointer) == proof and not (old.parent / "new").exists(), "activation changed")


def exercise() -> dict:
    require(Path(__file__).resolve().parent == BASE and os.getuid() > 0 and os.getppid() == 1
            and os.readlink("/proc/1/exe").endswith("/bwrap") and not Path("/workspace").exists()
            and not Path("/home").exists(), "must use the private filesystem harness")
    verify_mount(STORE, 2*MIB)
    verify_mount(Path("/tmp"), 8*MIB)
    require(STORE.stat().st_dev != Path("/tmp").stat().st_dev, "not separate mounts")
    root = STORE / "runtime"
    root.mkdir(mode=0o700)
    old = root / "active"
    old.mkdir(mode=0o700)
    item = old / "marker"
    item.write_bytes(b"installed")
    original = old.stat()
    pointer = STORE / "active.json"
    pointer.write_bytes(b'{"activeVersion":"previous"}')
    proof = digest(pointer)
    source = Path("/tmp/entry")
    data = b"sample" * (MIB//4)  # 1.5 MiB
    source.write_bytes(data)
    source.chmod(0o600)
    info = {"bytes": len(data), "sha256": hashlib.sha256(data).hexdigest()}
    files = {"entry": info}
    initial = free(root)
    report = {"initialFreeBytes": initial, "mountBytes": 2*MIB, "copyBytes": len(data)}
    require(initial > budget(root, files), "unexpected initial quota")
    pressure = STORE / "allocation"
    pressure.write_bytes(b"A" * MIB)
    report["afterAllocationBytes"] = free(root)
    require(report["afterAllocationBytes"] < len(data), "expected volume pressure")
    try:
        budget(root, files)
    except ValueError as error:
        require(str(error) == "insufficient space", "unrelated preflight failure")
        report["preflightRefused"] = True
    else:
        raise ValueError("accepted an undersized mount")
    # Space can disappear after a successful preflight. The partial file must
    # never be reachable under a published name.
    with tempfile.TemporaryDirectory(dir=root, prefix=".incoming-") as name:
        stage = Path(name)
        try:
            copy_file(source, stage / "entry", info, False)
        except OSError as error:
            require(error.errno == errno.ENOSPC, "unexpected write failure")
            report["writeErrno"] = error.errno
        else:
            raise ValueError("expected a physical ENOSPC")
        verify_before(old, item, original, pointer, proof)
    require(not stage.exists(), "failed copy was retained")
    pressure.unlink()
    require(free(root) == initial, "failed allocation still consumes space")

    # A process disappears after the last file has been synced and before
    # publication. A fresh attempt must ignore the abandoned name.
    abandoned = root / ".incoming-interrupted"
    abandoned.mkdir(mode=0o700)
    pid = os.fork()
    if pid == 0:
        try:
            copy_file(source, abandoned / "entry", info, False)
            os.kill(os.getpid(), signal.SIGKILL)
        except BaseException:
            os._exit(123)
    require(os.waitpid(pid, 0) == (pid, signal.SIGKILL), "publisher did not stop before rename")
    verify_before(old, item, original, pointer, proof)
    require(digest(abandoned / "entry") == info["sha256"], "wrong interrupted copy")
    report["interruptedBeforePublish"] = True
    with tempfile.TemporaryDirectory(dir=root, prefix=".incoming-") as name:
        next_stage = Path(name)
        example = Path("/tmp/retry")
        example.write_bytes(b"small retry")
        example.chmod(0o600)
        expected = {"bytes": example.stat().st_size, "sha256": digest(example)}
        budget(next_stage, {"entry": expected})
        copy_file(example, next_stage / "entry", expected, False)
        try:
            publish(next_stage, old)
        except FileExistsError:
            report["existingVersionRefused"] = True
        else:
            raise ValueError("published over the running version")
        verify_before(old, item, original, pointer, proof)
        publish(next_stage, root / "new")
    installed = root / "new/entry"
    require(digest(installed) == expected["sha256"] and stat.S_IMODE(installed.stat().st_mode) == 0o400
            and os.path.samestat(original, old.lstat()) and item.read_bytes() == b"installed"
            and digest(pointer) == proof, "publication recovery failed")
    report.update(recovered=True, previousUnchanged=True)
    return report


def run() -> dict:
    here = Path(__file__).resolve().parent
    command = [
        "/usr/bin/bwrap", "--unshare-all", "--die-with-parent", "--new-session", "--clearenv",
        "--ro-bind", "/usr", "/usr", "--symlink", "usr/lib", "/lib", "--symlink", "usr/lib64", "/lib64",
        "--proc", "/proc", "--dev", "/dev", "--ro-bind", str(here), str(BASE),
        "--size", str(8*MIB), "--tmpfs", "/tmp", "--size", str(2*MIB), "--tmpfs", str(STORE),
        "/usr/bin/python3", "-B", str(BASE / "storage_controls.py"), "--isolated",
    ]
    output = subprocess.check_output(command, env={"PATH": "/usr/bin:/bin"}, timeout=60, text=True)
    result = json.loads(output)
    require(result["writeErrno"] == errno.ENOSPC and result["recovered"], "incomplete volume evidence")
    return result


if __name__ == "__main__":
    print(json.dumps(exercise() if sys.argv[1:] == ["--isolated"] else run(), sort_keys=True))
