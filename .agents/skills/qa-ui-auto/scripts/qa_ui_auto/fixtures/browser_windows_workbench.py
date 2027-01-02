"""An exact Windows QA installation, the normal workspace, and local test HTML."""
import json
import os
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import platform
import re
import shutil
import stat
import threading
import time

from native_build import ROOT, QA_APP_ID, verify_identity
from tauri_webdriver import native_binary
from .backup_policy import isolated_data_root
from .browser_windows_peer import owns_connection
from ..provenance import digest_file
from ..steps import StepError

CASE = "TC-BV2-WIN-005"
PHASES = ("first", "second", "restored", "navigation", "input", "closed", "reopened", "finished")
COLORS = {"1": "123456", "2": "234567", "3": "345678"}
PIXELS = {"first": "123456", "second": "234567", "restored": "123456", "navigation": "345678",
          "reopened": "123456"}
PAGE = """<!doctype html><meta charset="utf-8">
<style>html,body,input{box-sizing:border-box;width:100%;height:100%;border:0;margin:0}
input{background:transparent;text-align:center;font-size:28px;color:white}</style>
<input spellcheck="false" autocomplete="off"><script>
const field=document.querySelector("input"), root=document.documentElement;
for(const name of ["RTCPeerConnection","webkitRTCPeerConnection","RTCIceTransport","WebTransport"])
  if(typeof globalThis[name]!=="undefined")throw new Error("Unexpected transport");
root.style.background="#INITIAL";
field.oninput=()=>root.style.background=({"":"#153953","x":"#d89645","x你好":"#6de4ab"})[field.value]||"#662244";
</script>"""


class Document(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        key = self.path[1:]
        if (self.headers.get("Host") != self.server.expected or key not in COLORS
                or self.headers.get("Proxy-Authorization") or self.headers.get("Authorization")
                or not owns_connection(self.connection, self.server.module)):
            self.server.unexpected = True
            self.send_error(403)
            return
        self.server.seen.append(key)
        body = PAGE.replace("INITIAL", COLORS[key]).encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Security-Policy",
                         "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'")
        self.end_headers()
        time.sleep(0.15)
        self.wfile.write(body)


def snapshot():
    parent = ROOT / "qa-ui-auto-report/_local"
    raw = os.getenv("TAOMNI_CEF_WORKBENCH_SNAPSHOT", "")
    if not re.fullmatch("bv2-package-[a-f0-9]{16}", raw):
        raise StepError("A fresh pinned Windows workbench snapshot is required")
    root = parent / raw
    if root.resolve(strict=True) != root:
        raise StepError("Unexpected snapshot directory")
    return root


def setup(owner):
    if (owner.case_id != CASE or tuple(owner.fixtures) != ("reset_db", "browser_windows_workbench")
            or owner.cfg["app"]["mode"] != "native" or platform.system() != "Windows"
            or platform.machine() != "AMD64"):
        raise StepError("Expected the Windows x64 desktop workbench case")
    if os.getenv("TAOMNI_QA_CEF_WINDOWS_OS_INPUT") != "1":
        raise StepError("This case requires prior foreground keyboard and IME approval")
    package = install_snapshot(owner)
    # The application verifies the full proof again during discovery.
    server = ThreadingHTTPServer(("127.0.0.1", int(package["site"])), Document)
    server.module = owner.workbench_host
    server.expected = "document.taomni.test:" + str(server.server_port)
    server.seen, server.unexpected = [], False
    server.initial_lease = None
    owner.values["workbench_site"] = "http://" + server.expected
    owner.workbench = server
    owner.workbench_phase = 0
    threading.Thread(target=server.serve_forever, daemon=True).start()


def install_snapshot(owner):
    root = snapshot()
    package = json.loads((root / "receipt.json").read_bytes())
    data = isolated_data_root(owner)
    identity = verify_identity(native_binary(owner.cfg))
    pin = ":".join([package["workbench"]["sha256"], package["workbench"]["public"],
                    *(str(package[k]) for k in ("site", "tls", "reject", "proxy"))])
    if (identity["profile"] != "release" or identity["identifier"] != QA_APP_ID or
            identity["build_inputs"]["environment"].get("TAOMNI_CEF_WORKBENCH_PIN") != pin):
        raise StepError("The desktop build is not pinned to this workbench archive")
    source = root / "installed" / QA_APP_ID / "plugins/tao-browser"
    destination = data / "plugins/tao-browser"
    if (os.path.lexists(destination) or source.resolve(strict=True) != source
            or destination.resolve() != destination):
        raise StepError("Only a new isolated installation is supported")
    for path in source.rglob("*"):
        if path.resolve() != path or not (path.is_dir() or path.is_file() and path.stat().st_nlink == 1):
            raise StepError("Indirect installed archive entry")
    proof = source / "versions/0.3.0/.taomni-trust/package.taomni-plugin"
    previous = source / "versions/0.3.1-qa.1/.taomni-trust/package.taomni-plugin"
    pointer = json.loads((source / "active.json").read_bytes())
    if (digest_file(proof) != package["workbench"]["sha256"]
            or digest_file(previous) != package["upgrade"]["sha256"]
            or pointer["activeVersion"] != "0.3.0" or pointer["previousVersion"] != "0.3.1-qa.1"
            or os.path.lexists(source / "data")):
        raise StepError("Unexpected installed version or retained archive")
    shutil.copytree(source, destination)
    image = destination / "versions/0.3.0/taomni-plugin-tao-browser.exe"
    if image.resolve(strict=True) != image or not image.is_file():
        raise StepError("Missing installed browser host")
    owner.workbench_host = image
    owner.workbench_marker = destination / "data/.cef-owner"
    owner.on_native_failure = lambda session: close_after_failure(owner, session)
    return package


def teardown(owner):
    server = getattr(owner, "workbench", None)
    if server:
        server.shutdown()
        server.server_close()
        if server.unexpected or server.seen != ["1", "2", "3", "1"]:
            raise StepError("Late, unverified or missing workbench connection")


# Only the isolated renderer can ask the host to tear down its own live
# session. Never remove a marker, profile, process or directory from Python.
CLOSE_TAB = """
if (location.origin !== "http://tauri.localhost") return null;
const workspaces = document.querySelectorAll("[data-testid=bv2-workbench]");
if (workspaces.length !== 1) return null;
const root = workspaces[0];
const close = root.querySelectorAll("button[data-testid=bv2-close-tab]");
const tabs = root.querySelectorAll("[role=tab]").length;
const surfaces = root.querySelectorAll("canvas").length;
if (!tabs || tabs > 2 || surfaces > tabs || close.length !== 1 ||
    close[0].disabled || !close[0].getClientRects().length ||
    !["Close tab", "关闭标签"].includes(close[0].getAttribute("aria-label"))) return null;
const clicked = surfaces > 0 && tabs < PREVIOUS_TABS;
if (clicked) close[0].click();
return {tabs, surfaces, clicked};
"""


def close_after_failure(owner, session):
    """Best effort after evidence capture, before the driver kills the app."""
    marker = owner.workbench_marker
    if not os.path.lexists(marker):
        return {"status": "no-lease"}
    previous, closed = 3, 0
    until = time.monotonic() + 22
    while time.monotonic() < until:
        state = session.execute(CLOSE_TAB.replace("PREVIOUS_TABS", str(previous)))
        if (not isinstance(state, dict) or type(state.get("tabs")) is not int
                or state["tabs"] not in (1, 2) or type(state.get("surfaces")) is not int
                or not 0 <= state["surfaces"] <= state["tabs"] or type(state.get("clicked")) is not bool):
            return {"status": "unverified-window", "requested": closed}
        if state["clicked"]:
            previous = state["tabs"]
            closed += 1
        if not state["surfaces"] and not os.path.lexists(marker):
            return {"status": "released", "requested": closed}
        time.sleep(0.1)
    return {"status": "unconfirmed", "requested": closed}


OBSERVE = """
const area=document.querySelector('[data-testid=bv2-workbench]');
if(!area)return null;
const canvases=[...area.querySelectorAll("canvas")], canvas=canvases.find(n=>n.getClientRects().length);
const surface = area.querySelector('[data-testid="bv2-surface"]');
let pixel=null;
if(canvas && canvas.width>=64 && canvas.height>=96)
 pixel=[...canvas.getContext("2d").getImageData(50,90,1,1).data].slice(0,3)
   .map(n=>n.toString(16).padStart(2,"0")).join("");
return {pixel, transport:surface?.dataset.transport ?? null,
  sandbox:surface?.dataset.sandbox ?? null, surfaces:canvases.length, tabs:area.querySelectorAll('[role=tab]').length,
  pageFailure:area.querySelector('[data-page-failure]')?.dataset.pageFailure,
  errors:area.querySelectorAll('[role=alert]').length};
"""


def restricted(result, active):
    if active:
        return result.get("transport") == "restrictedFixture" and result.get("sandbox") == "enabled"
    return result.get("transport") is None and result.get("sandbox") is None


def verify_active_lease(marker, server, phase):
    # The host exclusively locks the nonce. Check the file identity without
    # reading it or relying on the redirected contents of a reparse point.
    info = marker.lstat()
    if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_size != 36
            or not info.st_ino or getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT):
        raise StepError("Unexpected CEF lease file")
    identity = info.st_dev, info.st_ino, getattr(info, "st_birthtime_ns", info.st_ctime_ns)
    if phase == "first":
        server.initial_lease = identity
    elif phase == "reopened":
        if server.initial_lease is None or identity == server.initial_lease:
            raise StepError("Restart did not renew the CEF profile lease")
    elif identity != server.initial_lease:
        raise StepError(f"CEF profile lease changed at {phase}")


def run(ctx, phase):
    owner = ctx.fixture_context
    if (owner.case_id != CASE or owner.workbench_phase >= len(PHASES)
            or PHASES[owner.workbench_phase] != phase
            or ctx.session.execute("return location.origin") != "http://tauri.localhost"):
        raise StepError("Wrong workbench owner, origin or step")
    server = owner.workbench
    expected = {"first": ["1"], "second": ["1", "2"], "restored": ["1", "2"]}.get(
        phase, ["1", "2", "3"])
    if phase in ("reopened", "finished"):
        expected.append("1")
    previous = time.monotonic()
    while True:
        result = ctx.session.execute(OBSERVE)
        if server.unexpected or (result and result["errors"]):
            raise StepError(f"Rejected workbench operation at {phase}, observed {server.seen}, {result}")
        count = 2 if phase == "second" else 0 if phase in ("closed", "finished") else 1
        if result:
            result["engineLease"] = os.path.lexists(owner.workbench_marker)
        if (server.seen == expected and result and result["surfaces"] == count
                and restricted(result, count) and result["engineLease"] == bool(count)
                and result["tabs"] == max(count, 1)
                and result["pixel"] == PIXELS.get(phase, "345678" if phase == "input" else None)):
            break
        if time.monotonic() - previous > (55 if phase in {"first", "reopened"} else 25):
            raise StepError(f"Unexpected workbench state at {phase}, observed {server.seen}, {result}")
        time.sleep(0.1)
    if count:
        verify_active_lease(owner.workbench_marker, server, phase)
        result["leaseIdentity"] = {"first": "acquired", "reopened": "renewed"}.get(phase, "retained")
    if phase == "input":
        if os.getenv("TAOMNI_QA_CEF_WINDOWS_OS_INPUT") != "1":
            raise StepError("Real keyboard and IME verification requires foreground opt-in")
        from ..browser_cef_windows_input import run as send_input
        send_input(ctx, workbench=True)
    owner.workbench_phase += 1
    with (Path(ctx.case_dir) / f"workbench-{phase}.json").open("x", encoding="utf8") as stream:
        json.dump(dict(phase=phase, requests=server.seen, moduleConnections=len(server.seen), **result), stream)
    return f"Verified workbench state {phase}"
