"""Own a single kernel lease on the descriptor inherited from the QA fixture."""
import fcntl
import os
import signal
import sys


def hold(fd: int):
    # SIGIO belongs to this private helper, never the runner or the application.
    signal.signal(signal.SIGIO, lambda *_: os.write(1, b"pending\n"))
    fcntl.fcntl(fd, fcntl.F_SETOWN, os.getpid())
    fcntl.fcntl(fd, fcntl.F_SETLEASE, fcntl.F_WRLCK)
    try:
        os.write(1, b"armed\n")
        command = sys.stdin.buffer.readline(32)
    finally:
        # A lease that the OS already broke due to timeout must fail here.
        fcntl.fcntl(fd, fcntl.F_SETLEASE, fcntl.F_UNLCK)
        os.close(fd)
    if command == b"release\n":
        os.write(1, b"released\n")


if __name__ == "__main__":
    hold(int(sys.argv[1]))
