"""Run the fixture peer on a raw terminal. Do not send diagnostic text over ZMODEM."""
import errno
import os
import pty
import select
import subprocess
import sys
import tty


def write_all(fd, data):
    while data:
        data = data[os.write(fd, data):]


def main():
    master, slave = pty.openpty()
    tty.setraw(slave)
    peer = subprocess.Popen(sys.argv[1:], stdin=slave, stdout=slave)
    os.close(slave)
    try:
        while True:
            readable, _, _ = select.select([master, 0], [], [])
            for source in readable:
                try:
                    data = os.read(source, 32768)
                except OSError as error:
                    if error.errno != errno.EIO:
                        raise
                    data = b""
                if not data:
                    return peer.wait(timeout=5) if source == master else 1
                write_all(master if source == 0 else 1, data)
    finally:
        os.close(master)
        if peer.poll() is None:
            peer.kill()
            peer.wait()


if __name__ == "__main__":
    sys.exit(main())
