"""Exercise cold and forwarded OS file opens on an isolated, empty X11 desktop."""

import json
from pathlib import Path
import subprocess
import sys
import time

from open_contract import (
    PAGES, PENDING, SAMPLES, Site, birth, bodies, clipboard, digest, editor_ready,
    inspect_receipt, require, safe_images,
)
from window_controls import Atspi, OUT, Window, locate, read, screenshot


BINARY = Path("/opt/qa/taomni")
PROCESSES = Path("/proc")
WEBKIT = Path("/usr/lib/x86_64-linux-gnu/webkit2gtk-4.1")
CONTENT = WEBKIT / "WebKitWebProcess"
NETWORK = WEBKIT / "WebKitNetworkProcess"


def process_images(policy):
    # This PID namespace belongs exclusively to the observation. Read image
    # names only, never command lines, URLs, environment or application memory.
    images = {}
    for path in PROCESSES.glob("[0-9]*/exe"):
        try:
            images[int(path.parent.name)] = path.readlink()
        except (FileNotFoundError, ProcessLookupError):
            continue
    safe_images(policy, [path.name for path in images.values()])
    return images


def ownership(ui, policy):
    ui.active()
    images = process_images(policy)
    owner = PROCESSES / str(ui.pid)
    require(images.get(ui.pid) == BINARY and ui.exe.samefile(BINARY), "Foreign application image")
    libraries = set()
    for line in (owner / "maps").read_text().splitlines():
        fields = line.split(maxsplit=5)
        if len(fields) == 6 and fields[5].startswith("/"):
            libraries.add(Path(fields[5]).name)
    safe_images(policy, libraries)
    require("taomni" in libraries and any(n.startswith("libwebkit2gtk-4.1.so.") for n in libraries),
            "Expected a loaded WebKitGTK desktop")
    # Some kernels lack /proc/<pid>/task/<tid>/children. Verify each
    # required image itself and bracket the inode check with its parent and
    # start time, while the primary application is still our unreaped child.
    owned = []
    for pid, image in images.items():
        if image not in {CONTENT, NETWORK}:
            continue
        task = PROCESSES / str(pid)
        parent, started = birth(pid, (task / "stat").read_text())
        require(parent == ui.pid and (task / "exe").samefile(image), "Unexpected WebKit parent or binary")
        require((parent, started) == birth(pid, (task / "stat").read_text()), "Changed WebKit owner")
        owned.append(image)
    require(CONTENT in owned and NETWORK in owned, "Missing WebKit child")
    ui.active()
    return {
        "app": ui.pid, "window": int(ui.main, 16),
        "applicationCount": sum(path.name == "taomni" for path in images.values()),
        "mappedImages": len(libraries), "contentChildren": owned.count(CONTENT),
        "networkChildren": owned.count(NETWORK),
    }


def after_exit(policy):
    for _ in range(80):
        images = process_images(policy)
        if not any(p.name == "taomni" or p in {CONTENT, NETWORK} for p in images.values()):
            return 0
        time.sleep(.1)
    raise RuntimeError("Application or WebKit process remained after exit")


def sample_editor(node, rows, depth=0):
    # Inspect only the visible file tabs, active editor and Save button.
    require(depth < 60 and len(rows) < 128, "Oversized editor observation")
    role = node.get_role_name()
    if role in {"page tab", "entry", "button"}:
        name = node.get_name()
        state = node.get_state_set()
        target = role != "button" or name == "Save"
        if target and state.contains(Atspi.StateType.SHOWING):
            rect = node.get_extents(Atspi.CoordType.SCREEN)
            bounds = (rect.x, rect.y, rect.width, rect.height)
            if rect.width > 0 and rect.height > 0:
                if role == "entry":
                    text = Atspi.Text.get_text(node, 0, -1)
                    rows.append({"editor": digest(text.encode()), "bounds": bounds})
                elif role == "page tab":
                    rows.append({"tab": name.removesuffix(" Close tab"), "bounds": bounds,
                                 "selected": state.contains(Atspi.StateType.SELECTED)})
                else:
                    rows.append({"saveEnabled": state.contains(Atspi.StateType.ENABLED)})
    for index in range(node.get_child_count()):
        child = node.get_child_at_index(index)
        if child:
            sample_editor(child, rows, depth + 1)


def tabs(rows):
    return [("page tab", item["tab"], item["bounds"]) for item in rows if "tab" in item]


def read_clipboard():
    return subprocess.check_output(["xclip", "-selection", "clipboard", "-o"], timeout=5)


def inspect(ui, phase, page, expected, policy):
    def ready(rows):
        return editor_ready(rows, page.name, expected)

    before = ui.observe(phase + "-before", ready, attempts=100, sample=sample_editor)
    locate(tabs(before), "page tab", page.name)
    editors = [("entry", "", row["bounds"]) for row in before if "editor" in row]
    x, y, w, h = locate(editors, "entry", "")
    require(w > 600 and h > 200, "Expected a visible source editor")
    require(page.read_bytes() == expected, "Application changed the source file")
    # Replace the private clipboard. Wait for a real copy without ever
    # dispatching a key twice or accepting a previous copy of the same page.
    subprocess.run(["xclip", "-selection", "clipboard", "-i"], input=PENDING,
                   check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=5)
    require(read_clipboard() == PENDING, "Private clipboard preflight failed")
    ui.input("mousemove", str(x + 50), str(y + 20), "click", "1")
    ui.input("keydown", "Control_L", settle=.15)
    try:
        ui.input("key", "--delay", "120", "a")
        ui.input("key", "--delay", "120", "c")
        actual = clipboard(expected, read_clipboard, lambda: time.sleep(.2))
    finally:
        ui.input("keyup", "Control_L", settle=.15)
    ui.input("key", "--clearmodifiers", "Left")
    after = ui.observe(phase, ready, sample=sample_editor)
    return tabs(after), {**ownership(ui, policy), "phase": phase, "source": actual}


def close(ui, decision):
    ui.active()
    read("wmctrl", "-ic", ui.main)
    state = ui.wait_for("exit-" + decision.lower(), "dialog", "Exit")
    locate(state, "button", "Cancel")
    locate(state, "button", "Exit")
    time.sleep(.5)
    ui.active()
    screenshot("exit-" + decision.lower())
    ui.control(state, "button", decision)


def run(app, site, pages, data, policy, log, result):
    Atspi.set_timeout(8000, 8000)
    ui = Window(app.pid)
    rows = []
    for phase, index in SAMPLES:
        page = pages[index]
        if phase == "warm":
            forwarded = subprocess.run([str(BINARY), page.as_uri()], stdout=log, stderr=log,
                                       timeout=45, check=True)
            result["handoffExit"] = forwarded.returncode
        if phase == "recovered":
            close(ui, "Cancel")
            result["choices"].append("Cancel")
        if phase.endswith("-again"):
            ui.control(rows, "page tab", page.name)
        rows, facts = inspect(ui, phase, page, data[index], policy)
        if phase != "cold":
            for tab in pages:
                locate(rows, "page tab", tab.name)
        print(phase, facts, flush=True)
        result["measurements"].append(facts)
        require(app.poll() is None, "Primary process exited prematurely")
        site.no_traffic()
    close(ui, "Exit")
    result["choices"].append("Exit")
    result["exit"] = app.wait(timeout=25)
    result["remaining"] = after_exit(policy)


def main(binary_digest, profile):
    policy = json.loads(Path("/opt/case/images.json").read_text())
    folder = Path.home() / "Two pages"
    folder.mkdir()
    pages = [folder / name for name in PAGES]
    with Site() as site, (OUT / "desktop.log").open("x") as log:
        data = bodies(site.server_port)
        for page, content in zip(pages, data, strict=True):
            page.write_bytes(content)
        result = {"binary": binary_digest, "profile": profile, "port": site.server_port,
                  "measurements": [], "choices": [], "connections": [site.accepted]}
        app = subprocess.Popen([str(BINARY), str(pages[0])], stdout=log, stderr=log)
        try:
            run(app, site, pages, data, policy, log, result)
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)
        profiles = {path.name for path in (Path.home() / ".local/share").glob("com.taomni.*")
                    if path.is_dir() and not path.is_symlink()}
        require(profiles == {profile}, "Unexpected application profile")
        result["files"] = [digest(path.read_bytes()) for path in pages]
        site.no_traffic()
        result["connections"].append(site.accepted)
        site.control()
    result["connections"].append(site.accepted)
    inspect_receipt(result, binary_digest, profile)
    (OUT / "checkpoints.json").write_text(json.dumps(result, indent=2) + "\n")


if __name__ == "__main__":
    main(*sys.argv[1:])
