"""A passive Linux test recipient. No network, shell, user settings or URL data in receipts."""
import os
from pathlib import Path
import sys

NAME = "html-system-recipient.txt"
ORIGINAL = "https://example.invalid/external"
CASE = "TC-BROWSER-008"

def receive(path, uri):
    path = Path(path)
    if path.name != NAME or path.parent.name != CASE or path.resolve() != path:
        return 2
    flags = os.O_WRONLY | os.O_APPEND | getattr(os, "O_NOFOLLOW", 0)
    try:
        with os.fdopen(os.open(path, flags), "ab") as out:
            out.write(b"received-original\n" if uri == ORIGINAL else b"received-other\n")
    except OSError:
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(receive(*sys.argv[1:]) if len(sys.argv) == 3 else 2)
