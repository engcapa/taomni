"""Bind a local stock comparison to one physical render node before unshare.

The Linux lab creates an *outer* single-UID namespace before the application
starts. Host root is not representable there. The ordinary browser uses the
same object check around its own, inner namespace. No runtime switch or
application preference supplies a device or a trust decision.
"""
from pathlib import Path
import os
import stat
import sys


def snapshot():
    if (sys.platform != "linux" or "GITHUB_ACTIONS" in os.environ or "CI" in os.environ
            or os.getuid() in (0, 65534) or os.getuid() != os.geteuid()):
        return ""
    # Do not accept 'root' from an already-remapped build user.
    try:
        if (Path("/proc/self/uid_map").read_text().split() != ["0", "0", "4294967295"]
                or Path("/proc/sys/kernel/overflowuid").read_text().strip() != "65534"):
            return ""
    except (OSError, UnicodeError):
        return ""
    for index in range(128, 192):
        path = Path(f"/dev/dri/renderD{index}")
        try:
            node = path.lstat()
            if (node.st_uid != 0 or not stat.S_ISCHR(node.st_mode) or not node.st_ino
                    or node.st_rdev != os.makedev(226, index)
                    or not os.access(path, os.R_OK | os.W_OK)):
                continue
            key = _key(node)
            after = path.lstat()
            if after.st_uid == 0 and _key(after) == key:
                return key
        except OSError:
            continue
    return ""


def _key(node):
    return ":".join(str(item) for item in (node.st_dev, node.st_ino, node.st_rdev,
                                            node.st_mode, node.st_ctime_ns))
