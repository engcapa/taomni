"""Attribute a live loopback stream without retaining the system TCP table."""
import os
from pathlib import Path


def owns_connection(peer, image=None, *, fixture=False):
    """Match both ends of one established stream and exactly one expected owner."""
    import psutil
    if (image is None) != fixture:
        return False
    try:
        local, remote = peer.getsockname(), peer.getpeername()
        if local[0] != "127.0.0.1" or remote[0] != "127.0.0.1" or local == remote:
            return False
        owners = [item.pid for item in psutil.net_connections(kind="tcp4")
                  if item.laddr == remote and item.raddr == local and item.status == psutil.CONN_ESTABLISHED]
        if len(owners) != 1 or not owners[0]:
            return False
        if fixture:
            return owners[0] == os.getpid()
        process = psutil.Process(owners[0])
        return (Path(process.exe()).resolve(strict=True) == image and process.is_running()
                and peer.getpeername() == remote and peer.getsockname() == local)
    except (OSError, psutil.Error):
        return False
