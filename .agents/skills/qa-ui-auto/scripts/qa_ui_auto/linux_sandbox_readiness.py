"""Independent GTK renderer launch evidence. Never change sandbox settings on the host."""
import json
from pathlib import Path
import platform
import subprocess

from .deadline import budget_time as time
from .steps import StepError


# A disposable independent process, no stdin, application code, profile or URL.
# A crash cannot take down the runner; only known sandbox launch refusals count.
PROBE = """
import resource
resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
try:
    import gi
    gi.require_version('Gtk', '3.0')
    gi.require_version('WebKit2','4.1')
    from gi.repository import Gtk, WebKit2, GLib
except (ImportError, ValueError):
    raise SystemExit(62)
if not Gtk.init_check()[0]: raise SystemExit(60)
ctx = WebKit2.WebContext.new_ephemeral()
ctx.set_sandbox_enabled(True)
if not ctx.get_sandbox_enabled():
    print('qa.gtk-independent:limited', flush=True)
    raise SystemExit(43)
view = WebKit2.WebView.new_with_context(ctx)
view.get_settings().set_enable_javascript(False)
win = Gtk.OffscreenWindow()
win.add(view)
loop = GLib.MainLoop()
flags = {'finished':False, 'proof':False}
def check(*_):
    if flags['finished'] and view.get_title() == 'Independent protected renderer' and view.get_uri() == 'about:blank':
        flags['proof']=True
        loop.quit()
def loaded(v, event):
    if event == WebKit2.LoadEvent.FINISHED:
        flags['finished']=True
        check()
view.connect('load-changed', loaded)
view.connect('notify::title', check)
view.connect('web-process-terminated', lambda *_: loop.quit())
GLib.timeout_add_seconds(7, lambda: (loop.quit(), False)[1])
win.show_all()
view.load_html('''<!doctype html><meta http-equiv="Content-Security-Policy" content="default-src 'none'"><title>Independent protected renderer</title>''', 'about:blank')
loop.run()
if flags['proof'] and ctx.get_sandbox_enabled():
    print('qa.gtk-independent:rendered', flush=True)
    raise SystemExit(0)
raise SystemExit(61)
"""


def unmeasured_reason(code):
    return {60: "display-unavailable", 61: "render-proof-missing",
            62: "introspection-unavailable", 0: "missing-render-receipt",
            43: "missing-limited-receipt"}.get(code, "unexpected-probe-exit")


def classification(result):
    marker = result.stdout.strip()
    if result.returncode == 0 and marker == "qa.gtk-independent:rendered":
        return "launched"
    if result.returncode == 43 and marker == "qa.gtk-independent:limited":
        return "reported-limited"
    err = result.stderr.lower()
    if result.returncode < 0 and "bwrap:" in err and "permission denied" in err and "failed to fully launch" in err:
        return "sandbox-launch-refused"
    raise StepError(f"independent sandbox qualification unavailable ({unmeasured_reason(result.returncode)}); no result accepted")


OBSERVE = """
const address = document.querySelector('[data-testid="browser-address"]');
const status = document.querySelector('[data-testid="browser-address-submit-status"][role="status"]');
return {
  startRejected: !!status && !status.hidden && status.dataset.state === 'not-started'
    && address?.getAttribute('aria-describedby') === status.id && !!status.textContent?.trim(),
  alive: !!document.querySelector('[data-testid="browser-workspace"][data-window-kind="main"]'),
  title: document.querySelector('[data-testid="browser-tab"][data-active="true"]')?.textContent?.trim() || '',
  hint: document.querySelector('[data-testid="browser-error-hint"]')?.dataset.sandboxState || '',
  review: !!document.querySelector('[data-testid="browser-sandbox-review-open"]'),
  retry: !!document.querySelector('[data-testid="browser-retry"]'),
  external: !!document.querySelector('[data-testid="browser-error-open-system"]')
};
"""


def matches(kind, state):
    if not state.get("alive"):
        return False
    if kind == "launched":
        return "Page A" in state["title"] and not state["hint"] and not state.get("startRejected")
    if kind == "reported-limited":
        return state["hint"] == "sandboxLimited" and state["review"] and not state["retry"] and not state["external"]
    return (kind == "sandbox-launch-refused" and state["hint"] == "sandboxLaunchUnverified"
            and state.get("startRejected") is True and not state["review"] and not state["retry"] and not state["external"])


def run(ctx, args):
    if args is not None or platform.system() != "Linux":
        raise StepError("assert_linux_browser_sandbox_launch is a fixed Linux native observation")
    if getattr(ctx, "dry_run", False):
        return "validated independent fixed sandbox observation (not executed)"
    report_path = Path(ctx.case_dir) / "linux-browser-sandbox-probe.json"

    def record(phase, code=None):
        # No stderr, path, environment, URL, address, stack or command line.
        data = {"schema": "qa.independent-gtk-probe.v1", "phase": phase, "returned": code}
        report_path.write_text(json.dumps(data) + "\n", encoding="utf-8")

    try:
        probe = subprocess.run(["/usr/bin/python3", "-I", "-c", PROBE], capture_output=True, text=True,
                               stdin=subprocess.DEVNULL, timeout=12, check=False)
    except (OSError, subprocess.TimeoutExpired) as exc:
        record("process-timeout" if isinstance(exc, subprocess.TimeoutExpired) else "process-unavailable")
        raise StepError("independent sandbox process did not complete") from exc
    try:
        kind = classification(probe)
    except StepError:
        record(unmeasured_reason(probe.returncode), probe.returncode)
        raise
    record(kind, probe.returncode)  # Evidence for this process only, before comparing desktop and server.
    deadline = time.monotonic()+15
    state = {}
    while time.monotonic() < deadline:
        state = ctx.session.execute(OBSERVE)
        if isinstance(state,dict) and matches(kind,state): break
        time.sleep(.15)
    else:
        raise StepError(f"native UI did not corroborate independently measured {kind}")
    from .browser_probes import assert_site_requests
    count = 1 if kind == "launched" else 0
    assert_site_requests(ctx, {"path":"/a", "method":"GET", "count":count, "timeout_sec":3})
    receipt={"host_qualification":kind, "owner_alive":True, "review":state["review"],
             "start_rejected_at_address":state["startRejected"], "retry":state["retry"], "external_recovery":state["external"], "origin_requests":count}
    (Path(ctx.case_dir)/"linux-browser-sandbox-launch.json").write_text(json.dumps(receipt)+"\n")
    return f"independent {kind}, matching desktop UI and {count} fixture request(s)"
