"""Supplement an authenticated Native export with an independent Linux import."""

import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from exports import checked_exports, regular
from portable import CSV_NAME, JSON_NAME, NAME, URL, document, require


HERE = Path(__file__).resolve().parent
INNER = ("desktop.py", "import_bookmarks.py", "observe.sh", "portable.py")


def layer(path, overlay):
    if not overlay:
        return ["--ro-bind", path, path]
    # This is a trusted local desktop sysroot supplied by the operator,
    # never from a test case, an imported document or a run receipt.
    require(overlay.is_absolute() and overlay.resolve() == overlay and overlay.is_dir()
            and len(overlay.parts) > 2, "Invalid desktop sysroot")
    if path == "/usr":
        require(overlay.name == "usr" and (overlay / "lib").is_dir(), "Expected a /usr tree")
    else:
        require(regular(overlay / "taomni-qa-fonts.conf", overlay), "Expected QA font config")
    return ["--overlay-src", path, "--overlay-src", str(overlay), "--ro-overlay", path]


def launch(args, binary, stage, out, expected):
    command = [
        "/usr/bin/bwrap", "--clearenv", "--unshare-all", "--die-with-parent",
        "--new-session", "--hostname", "bv2-dialog", "--cap-drop", "ALL",
        *layer("/usr", args.usr_overlay),
        "--symlink", "usr/bin", "/bin", "--symlink", "usr/lib", "/lib",
        "--symlink", "usr/lib64", "/lib64", "--symlink", "usr/sbin", "/sbin",
        "--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--tmpfs", "/run",
        "--tmpfs", "/home", "--dir", "/home/qa", "--perms", "0700", "--dir", "/run/qa",
        *layer("/etc/fonts", args.fonts_overlay),
    ]
    for name in ("ld.so.cache", "passwd", "group", "ssl/certs", "xdg", "alternatives"):
        command += ["--ro-bind", "/etc/" + name, "/etc/" + name]
    for name in ("taomni", "resources", "rdp-probe"):
        path = binary.parent / name
        require(path.resolve() == path and path.exists(), "Missing QA payload")
        command += ["--ro-bind", str(path), "/opt/qa/" + name]
    command += [
        "--ro-bind", str(stage), "/opt/case", "--bind", str(out), "/output",
        "--setenv", "HOME", "/home/qa", "--setenv", "PATH", "/usr/bin:/bin",
        "--setenv", "LANG", "C.UTF-8", "--setenv", "XDG_RUNTIME_DIR", "/run/qa",
        "--setenv", "XDG_CURRENT_DESKTOP", "XFCE", "--setenv", "XDG_SESSION_TYPE", "x11",
        "--setenv", "GDK_BACKEND", "x11", "--setenv", "GTK_MODULES", "atk-bridge",
        "--setenv", "NO_AT_BRIDGE", "0", "--chdir", "/home/qa",
    ]
    if args.fonts_overlay:
        command += ["--setenv", "FONTCONFIG_FILE", "/etc/fonts/taomni-qa-fonts.conf"]
    command += [
        "dbus-run-session", "--", "xvfb-run", "-a", "-s", "-screen 0 1440x900x24 -nolisten tcp",
        "bash", "/opt/case/observe.sh", expected,
    ]
    subprocess.run(command, check=True, timeout=420, env={"PATH": "/usr/bin:/bin", "LANG": "C.UTF-8"})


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
    sources = {f: digest(HERE / f) for f in (*INNER, "exports.py", "run.py")}
    with tempfile.TemporaryDirectory(prefix="bv2-exports-") as dirname:
        stage = Path(dirname)
        (stage / "inputs").mkdir()
        for item in files:
            (stage / "inputs" / item.path.name).write_bytes(item.body)
        for name in INNER:
            target = stage / name
            target.write_bytes((HERE / name).read_bytes())
            require(digest(target) == sources[name], "Test source changed")
        launch(args, binary, stage, out, record["binary"])
    require(checked_exports(root, args.run.absolute())[2] == record, "Changed inputs")
    require(all(digest(HERE / f) == h for f, h in sources.items()), "Changed observer")
    result = {"native": record, "sources": sources, "evidence": validate_output(out)}
    report = out / "driverless.json"
    with report.open("x") as stream:
        json.dump(result, stream, indent=2, sort_keys=True)
    print("Supplementary local check passed", digest(report))


if __name__ == "__main__":
    main()
