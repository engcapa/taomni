"""Supplement an authenticated Native export with an independent Linux import."""

import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import sys
import tempfile

from exports import checked_exports, regular
from portable import CSV_NAME, JSON_NAME, NAME, URL, document, require


HERE = Path(__file__).resolve().parent
SHARED = HERE.parent / "x11"
sys.path.insert(0, str(SHARED))
from bv2_x11 import launch  # noqa: E402

INNER = ("desktop.py", "import_bookmarks.py", "observe.sh", "portable.py", "window_controls.py")
OBSERVER = {f: HERE / f for f in (*INNER, "exports.py", "run.py")}
OBSERVER.update({f: SHARED / f for f in ("bv2_x11.py", "window_controls.py")})


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def validate_output(out):
    checkpoint = out / "checkpoints.json"
    log = out / "system-urls.log"
    require(regular(checkpoint, out) and regular(log, out), "Expected a closed desktop")
    evidence = document(checkpoint.read_bytes())
    dialogs = evidence["dialogs"]
    require([r["file"] for r in dialogs] == [None, JSON_NAME, JSON_NAME, CSV_NAME]
            and all(row["dwellMs"] >= 8000 for row in dialogs[1:])
            and all(r["pid"] == evidence["pid"] and r["title"] == "Select File" for r in dialogs),
            "Incomplete native picker history")
    require(log.read_bytes() == ((URL + "\n") * 2).encode(), "Unexpected handoff")
    observations = evidence["observations"]
    expected = {
        "fresh": (0, 0), "dismiss": (0, 0), "cancel-preview": (0, 0), "cancel-after": (0, 0),
        "json-preview": (0, 0), "json-after": (1, 0),
        "csv-preview": (1, 0), "csv-after": (2, 0), "closed": (2, 2),
    }
    for index, kind in enumerate(("json", "csv")):
        for event in ("before-copy", "copied", "before-confirm"):
            expected[kind + "-" + event] = (2, index)
        expected[kind + "-opened"] = (2, index + 1)
    require(observations == {
        key: {"bookmarks": count, "deliveries": deliveries, "recent": [NAME, NAME + " (2)"][:deliveries]}
        for key, (count, deliveries) in expected.items()
    }, "Unexpected imported or recent sessions")
    for stem in ("dismiss", "cancel", "json", "csv"):
        suffixes = ["picker", "after"]
        if stem != "dismiss":
            suffixes.extend(("path", "preview"))
        if stem in ("json", "csv"):
            suffixes.extend(("dialog-copy", "dialog-open", "copied", "opened"))
        for suffix in suffixes:
            shot = out / (stem + "-" + suffix + ".png")
            require(regular(shot, out) and shot.stat().st_size > 0, "Missing visual record")
    records = {}
    for path in sorted(out.iterdir()):
        require(regular(path, out), "Unsafe report entry")
        records[path.name] = digest(path)
    return records


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path, help="Single-case Native run under qa-ui-auto-report")
    parser.add_argument("--usr-overlay", type=Path, help="Trusted local QA /usr layer")
    parser.add_argument("--fonts-overlay", type=Path, help="Trusted local QA font configuration")
    args = parser.parse_args()
    require(sys.platform == "linux" and os.geteuid() != 0, "Unprivileged Linux user required")
    os.umask(0o077)
    root = Path.cwd()
    binary, files, record = checked_exports(root, args.run.absolute())
    base = root / "qa-ui-auto-report" / "_local"
    require(base.resolve() == base, "Unexpected report root")
    base.mkdir(exist_ok=True)
    out = Path(tempfile.mkdtemp(prefix="linux-bookmarks-", dir=base))
    print("Driverless Linux evidence:", out, flush=True)
    sources = {f: digest(path) for f, path in OBSERVER.items()}
    with tempfile.TemporaryDirectory(prefix="bv2-exports-") as dirname:
        stage = Path(dirname)
        (stage / "inputs").mkdir()
        for item in files:
            (stage / "inputs" / item.path.name).write_bytes(item.body)
        for name in INNER:
            target = stage / name
            target.write_bytes(OBSERVER[name].read_bytes())
            require(digest(target) == sources[name], "Test source changed")
        launch(args, binary, stage, out, record["binary"], with_rdp=True)
    require(checked_exports(root, args.run.absolute())[2] == record, "Changed inputs")
    require(all(digest(OBSERVER[f]) == h for f, h in sources.items()), "Changed observer")
    result = {"native": record, "sources": sources, "evidence": validate_output(out)}
    report = out / "driverless.json"
    with report.open("x") as stream:
        json.dump(result, stream, indent=2, sort_keys=True)
    print("Supplementary local check passed", digest(report))


if __name__ == "__main__":
    main()
