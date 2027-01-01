"""Exercise the real WebKitGTK file picker, without WebDriver or DOM access."""

from contextlib import closing
import json
from pathlib import Path
import sqlite3
import subprocess
import sys
import time

from desktop import Desktop, OUT
from portable import CSV_NAME, JSON_NAME, NAME, URL, require, validate_csv, validate_json


DB = Path("/home/qa/data/com.taomni.app.qa/taomni.db")
RECORDER = OUT / "system-urls.log"
NAMES = (NAME, NAME + " (2)")


def state(count, deliveries):
    require(DB.is_file() and DB.resolve() == DB, "Unexpected test profile")
    with closing(sqlite3.connect(DB.as_uri() + "?mode=ro", uri=True, timeout=4)) as db:
        rows = db.execute(
            "SELECT name, session_type, host, last_connected_at FROM sessions ORDER BY name"
        ).fetchall()
    bookmarks = [row[:3] for row in rows]
    require(bookmarks == [(name, "Browser", URL) for name in NAMES[:count]],
            "Wrong set of imported bookmarks")
    recent = [row[0] for row in rows if row[3] is not None]
    require(recent == list(NAMES[:deliveries]), "Wrong recent bookmark")
    require(RECORDER.read_bytes() == ((URL + "\n") * deliveries).encode(),
            "Unexpected system delivery")
    return {"bookmarks": count, "deliveries": deliveries, "recent": recent}


def main(pid):
    inputs = Path("/opt/case/inputs")
    validate_json((inputs / JSON_NAME).read_bytes())
    validate_csv((inputs / CSV_NAME).read_bytes())
    app = Desktop(pid)
    evidence = {}

    def checkpoint(stem, count, sent=0):
        evidence[stem] = state(count, sent)
        print(stem, evidence[stem], flush=True)

    checkpoint("fresh", 0)
    app.cancel_picker()
    checkpoint("dismiss", 0)
    for stem, file, count, confirm in (
        ("cancel", JSON_NAME, 0, False),
        ("json", JSON_NAME, 0, True),
        ("csv", CSV_NAME, 1, True),
    ):
        rows = app.preview(stem, file, NAMES[count])
        checkpoint(stem + "-preview", count)
        app.decide(rows, stem + "-after", "Import" if confirm else "Cancel")
        checkpoint(stem + "-after", count + int(confirm))

    # Copy each displayed address on the private X server. Neither copying
    # nor previewing can mark a bookmark recent. Double-click once more to
    # choose the explicit system action. Match the exact row, not just a total.
    for index in range(2):
        key = ("json", "csv")[index]
        rows = app.open_row(index, key + "-dialog-copy")
        checkpoint(key + "-before-copy", 2, index)
        app.decide(rows, key + "-copied", "Copy link")
        require(subprocess.check_output(["xclip", "-selection", "clipboard", "-o"], timeout=4) == URL.encode(),
                "Clipboard mismatch")
        checkpoint(key + "-copied", 2, index)
        rows = app.open_row(index, key + "-dialog-open")
        checkpoint(key + "-before-confirm", 2, index)
        app.decide(rows, key + "-opened", "Open in system browser")
        time.sleep(1.3)
        checkpoint(key + "-opened", 2, index + 1)

    app.active()
    subprocess.run(["wmctrl", "-ic", app.main], check=True, timeout=5)
    for _ in range(150):
        if not app.exe.exists():
            break
        time.sleep(.1)
    require(not app.exe.exists(), "Expected normal desktop exit")
    checkpoint("closed", 2, 2)
    (OUT / "checkpoints.json").write_text(json.dumps({
        "pid": pid, "dialogs": app.pickers, "observations": evidence,
    }, indent=2) + "\n")


if __name__ == "__main__":
    main(int(sys.argv[1]))
