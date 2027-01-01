"""Verify offline document policy through the real shell and independent fixtures.

Native captures are limited to the isolated WebView. No frame contents, preview
URLs, authorization tokens or raw console text are copied into the receipt.
"""
from __future__ import annotations

from collections import Counter
from collections.abc import Callable
import hashlib
import json
from pathlib import Path
import sys
from typing import Any

from .deadline import budget_time as time
from .steps import StepError

NATIVE = "TC-FILE-OPEN-009"
PARENT = "TC-FILE-OPEN-010"
STATES = {
    NATIVE: {
        "default": "default", "next": "next", "back": "default", "forward": "next",
        "custom": "custom", "none": "none", "invalid": "invalid", "security": "security",
        "slow": "slow", "closed": None, "reopened": "slow",
    },
    PARENT: {
        "default": "default", "first-button": "default", "second-button": "default",
        "cancelled": "default", "escaped": "default", "scripts": "scripts",
        "preference": "scripts", "scripts-cancel": "scripts", "closed": None,
    },
}
OBSERVATIONS = {"offline-ready"} | {"offline-" + name for states in STATES.values() for name in states}
COLORS = ((12, 34, 56), (227, 107, 66), (22, 105, 122))

READ = r"""(() => {
 const q=id=>document.querySelector('[data-testid="'+id+'"]');
 const tabs=[...document.querySelectorAll('[data-testid="html-document-tab"]')];
 const frame=q("html-frame"), doc=tabs[0], preview=q("html-preview");
 const sandbox=frame?.getAttribute("sandbox")==="allow-scripts" && frame.referrerPolicy==="no-referrer" &&
   frame.contentDocument===null;
 const log=q("html-console");
 const address=q("html-address");
 const policy=q("html-network-banner")?.textContent||"";
 const passive=window.__QA_HTML_PASSIVE__?.read();
 const sample={
   tabs:tabs.length, web:!!q("browser-tab"), frames:document.querySelectorAll('[data-testid="html-frame"]').length,
   dialog:!!q("html-external-dialog"), externalOpens:Array.isArray(window.__taomniExternalOpens)
     ? window.__taomniExternalOpens.length : (passive?.native ? 0 : null),
   installed:!!passive?.covered && !!passive?.intact, native:passive?.native===true, calls:passive?.calls.length,
   allowed:!!q("html-network-allow")||!!q("html-network-scope")||!!q("html-network-proxy")||!!q("html-network-block"),
   active:doc?.dataset.active==="true" && doc.dataset.phase==="ready",
   owner:doc?.dataset.tabId, generation:Number(doc?.dataset.generation||0),
   offline:policy.includes("Network requests blocked") && policy.includes("Page scripts are disabled"),
   logOpen:!!log, authorMarker:(log?.textContent||"").includes("HTML_QA"),
   opaque:!!sandbox, loaded:preview?.dataset.loaded==="true", local:preview?.dataset.localSource==="local",
   route:address?.readOnly ? address.value.split("/").pop() : null,
   closed:!preview && !frame && !doc && !q("side-tab-html-preview") && !q("html-source")
 };
 if(!frame || !frame.offsetWidth || !frame.offsetHeight)return sample;
 const box=frame.getBoundingClientRect();
 const centers=[32,96,160].map(x=>[box.left+x*box.width/frame.offsetWidth,box.top+132*box.height/frame.offsetHeight]);
 if(centers.every(([x,y])=>document.elementFromPoint(x,y)===frame))
   sample.geometry={width:innerWidth,height:innerHeight,centers};
 return sample;
})()"""


def verify_controls(events: list[dict]) -> None:
    expected = Counter()
    for route in ("direct", "app", "custom"):
        for via in (["origin"] if route == "direct" else [route, "origin"]):
            path = "/control/" + route
            expected["request", via, path, via != "origin", route if via == "origin" else "direct"] += 1
            expected["completed", via, path, None, None] += 1
    seen = Counter()
    for event in events:
        if event.get("event") == "request" and (event.get("auth") is not False or event.get("cookie") is not False):
            raise StepError("unexpected headers at the isolated HTML listener")
        seen[tuple(event.get(k) for k in ("event", "route", "path", "absolute", "forwarded"))] += 1
    if seen != expected:
        raise StepError("missing loopback controls or unexpected traffic after setup")


def verify_startup(records: list[dict], mode: str) -> int:
    verify_controls(records[:10])
    startup = records[10:]
    # No preview has been opened when the QA proxy denies these CONNECTs.
    # No other path, request, proxy or event is permitted before the marker.
    if any(mode != "native" or record.get("event") != "forbidden-connect" or
           record.get("route") != "app" or record.get("path") != "443" for record in startup):
        raise StepError("unexpected network traffic before entering the HTML fixture")
    return len(startup)


def verify_interval(records: list[dict], mode: str) -> int:
    """Require positive-control requests and an immutable pre-entry boundary."""
    if len(records) < 11 or records[-1].get("event") != "preview-boundary":
        raise StepError("missing pre-entry marker or new traffic after opening Explorer")
    return verify_startup(records[:-1], mode)


def await_macos_startup(snapshot: Callable[[], list[dict]], check_ready: Callable[[], None]) -> None:
    """Keep Explorer outside the fixture while the native shell starts its updater."""
    # useMainLayoutState schedules the first check 4s after mounting, including
    # on reload. A check may be skipped, so never require a connection attempt.
    start = quiet_since = time.monotonic()
    previous: list[dict] = []
    while True:
        check_ready()
        records = snapshot()
        verify_startup(records, "native")
        if records[:len(previous)] != previous:
            raise StepError("listener history changed during shell startup")
        now = time.monotonic()
        if now - start >= 10:
            raise StepError("app proxy did not settle before entering the HTML fixture")
        if len(records) != len(previous):
            quiet_since = now
            previous = records
        if now - start >= 4.5 and now - quiet_since >= 0.5:
            return
        time.sleep(0.2)


def mark_before_entry(ctx: Any, fixture: dict, mode: str) -> str:
    from .html_preview_observation import INSTALL, evaluate, read_events

    owner = ctx.fixture_context if mode == "native" else ctx
    servers = owner.html_network_servers
    if (owner.case_id != Path(ctx.case_dir).name or owner.case_id not in STATES
            or owner.case_id == NATIVE and mode != "native"
            or not servers.log.samefile(fixture["serverLog"])):
        raise StepError("unexpected pre-entry observation context")
    check_fixture(ctx, fixture, mode, "default.html")
    verify_receiver(Path(ctx.case_dir), mode)
    ready = """(() => {
      const address=document.querySelector('[data-testid="explorer-address"]');
      return address && document.activeElement===address &&
        address.value===EXPECTED &&
        !document.querySelector('[data-testid="html-document-tab"], [data-testid="html-frame"], [data-testid="html-preview"]');
    })()"""
    expression = ready.replace("EXPECTED", json.dumps(fixture["root"]))

    def check_ready() -> None:
        if evaluate(ctx, expression, mode) is not True:
            raise StepError("enter the fixture only after establishing a pre-preview baseline")

    def snapshot() -> list[dict]:
        with servers.lock:
            return read_events(fixture["serverLog"])

    if mode == "native" and sys.platform == "darwin":
        await_macos_startup(snapshot, check_ready)
        verify_receiver(Path(ctx.case_dir), mode)
    else:
        check_ready()
    if evaluate(ctx, INSTALL, mode) is not True:
        raise StepError("cannot observe the host link transport")
    servers.record("preview-boundary")
    denied = verify_interval(snapshot(), mode)
    return f"recorded 5 control requests and {denied} rejected app tunnels before opening the directory"


def check_fixture(ctx: Any, fixture: dict, mode: str, filename: str) -> str:
    from .fixtures.html_network_test import OUTSIDE_STYLE, TARGETS, fixture_files

    owner = ctx.fixture_context if mode == "native" else ctx
    servers = owner.html_network_servers
    if (servers.origin != fixture["origin"] or fixture["nonce"] != servers.nonce or
            servers.log.resolve() != Path(fixture["serverLog"]).resolve() or fixture["targets"] != TARGETS or
            fixture["root"] != owner.values["html_network_root"] or not all(t.is_alive() for t in servers.threads)):
        raise StepError("HTML listeners or fixture do not belong to this run")
    root = Path(fixture["root"])
    files = fixture_files(servers.origin, servers.nonce)
    expected = {name: hashlib.sha256(data).hexdigest() for name, data in files.items()}
    if fixture.get("files") != expected:
        raise StepError("HTML fixture file digests differ from the declared inputs")
    if mode == "native":
        if not root.resolve().is_relative_to(Path(owner.report_root).resolve()):
            raise StepError("expected an isolated workspace")
        if fixture["symlinkKind"] not in {"directory-symlink", "windows-directory-junction"}:
            raise StepError("a native directory link is required")
        link = root / "escape" / "boundary.css"
        outside = root.parent / ("html-outside-" + servers.nonce[:10]) / "boundary.css"
        if link.resolve() != outside.resolve() or outside.resolve().is_relative_to(root.resolve()) or outside.read_bytes() != OUTSIDE_STYLE:
            raise StepError("the real out-of-directory style control is missing")
        for name, data in files.items():
            path = root / name
            if path.is_symlink() or not path.resolve().is_relative_to(root.resolve()) or path.read_bytes() != data:
                raise StepError("unexpected file change in the offline preview fixture")
    else:
        from .file_open_observation import READ_VFS
        digest = ctx.page.evaluate(READ_VFS, fixture["root"] + "/" + filename)
        if not digest.get("exists") or digest.get("sha256") != expected[filename]:
            raise StepError("unexpected VFS change in the offline preview fixture")
    return expected[filename]


def verify_receiver(folder: Path, mode: str) -> None:
    if mode != "native":
        return
    site = json.loads((folder / "browser-site-fixture.json").read_text("utf8"))
    recorder = folder / "browser-system-urls.log"
    if (site.get("schema") != "qa.browser-site.v2" or site.get("mode") != "native"
            or Path(site["systemUrlLog"]).resolve() != recorder.resolve()
            or recorder.resolve().parent != folder.resolve() or recorder.is_symlink()
            or recorder.read_bytes() != b""):
        raise StepError("missing or nonempty system handoff receiver in the current run")


def matches(ui: dict, mode: str, route: str | None) -> bool:
    if (not ui.get("installed") or ui.get("native") is not (mode == "native") or ui.get("calls") != 0
            or ui.get("externalOpens") != 0 or any(ui.get(k) is not False for k in ("dialog", "allowed", "web"))):
        return False
    if route is None:
        return ui.get("closed") is True and ui.get("tabs") == ui.get("frames") == 0
    return (ui.get("tabs") == ui.get("frames") == 1 and ui.get("route") == route + ".html" and
            isinstance(ui.get("owner"), str) and bool(ui["owner"]) and type(ui.get("generation")) is int and ui["generation"] > 0 and
            all(ui.get(k) is True for k in ("active", "offline", "logOpen", "loaded", "local", "opaque")) and
            ui.get("authorMarker") is False)


def check_lifecycle(folder: Path, phase: str, sample: dict, mode: str) -> None:
    states = list(STATES[folder.name])
    position = states.index(phase)
    if position == 0:
        return
    name = states[position - 1]
    prior = json.loads((folder / f"html-offline-{name}.json").read_text("utf8"))
    if prior.get("phase") != name or prior.get("mode") != mode or prior.get("passed") is not True:
        raise StepError("missing the preceding offline document observation")
    if phase == "closed":
        return
    if phase == "reopened":
        prior = json.loads((folder / "html-offline-slow.json").read_text("utf8"))
        if prior.get("passed") is not True or prior.get("mode") != mode or prior.get("phase") != "slow":
            raise StepError("missing the previous slow document")
    before = prior["view"]
    same = phase in {"next", "back", "forward", "first-button", "second-button", "cancelled", "escaped", "scripts-cancel"}
    if same:
        if any(before[k] != sample[k] for k in ("owner", "generation")):
            raise StepError("navigation or dismissal replaced the original offline owner")
    elif before["owner"] == sample["owner"] or sample["generation"] <= before["generation"]:
        raise StepError("the new document did not receive a fresh owner and generation")


def observe(ctx: Any, fixture: dict, state: str, mode: str) -> str:
    from .html_preview_observation import evaluate, read_events
    from .html_asset_observation import matching_pixels

    if state == "offline-ready":
        return mark_before_entry(ctx, fixture, mode)

    folder = Path(ctx.case_dir)
    phase = state.removeprefix("offline-")
    owner = ctx.fixture_context if mode == "native" else ctx
    if (phase not in STATES.get(folder.name, {}) or owner.case_id != folder.name or
            mode not in ("native", "browser") or folder.name == NATIVE and mode != "native"):
        raise StepError("unregistered offline document test phase")
    route = STATES[folder.name][phase]
    name = route or ("slow" if folder.name == NATIVE else "scripts")
    output = folder / f"html-offline-{phase}.json"
    image = output.with_suffix(".png")
    if output.exists() or image.exists():
        raise StepError("the offline document phase has already been recorded")
    receipt = {"passed": False, "phase": phase, "mode": mode}
    try:
        receipt["sha256"] = check_fixture(ctx, fixture, mode, name + ".html")
        started, stable = time.monotonic(), None
        while time.monotonic() - started < 12:
            receipt["deniedBeforeEntry"] = verify_interval(read_events(fixture["serverLog"]), mode)
            verify_receiver(folder, mode)
            view = evaluate(ctx, READ, mode)
            receipt["view"] = view
            if not matches(view, mode, route):
                stable = None
            elif stable is None:
                stable = time.monotonic()
            elif time.monotonic() - stable >= 1.1:
                check_lifecycle(folder, phase, view, mode)
                if mode == "native" and route:
                    from PIL import Image
                    if not view.get("geometry"):
                        raise StepError("expected visible CSS, PNG and boundary controls")
                    ctx.session.screenshot(image)
                    if evaluate(ctx, READ, mode) != view:
                        stable = None
                        continue
                    with Image.open(image) as source:
                        hits = matching_pixels(source, view["geometry"], COLORS)
                    receipt["cssPngBoundaryPixels"] = hits
                    if min(hits) < 115:
                        raise StepError("offline document CSS, PNG or boundary control differed")
                receipt["deniedBeforeEntry"] = verify_interval(read_events(fixture["serverLog"]), mode)
                verify_receiver(folder, mode)
                receipt.update(passed=True, previewRequests=0, controlRequests=5, externalDispatches=0)
                return "offline document held for 1100 ms with five verified controls and no preview requests"
            time.sleep(.1)
        raise StepError("offline document, script policy or parent dispatch differed")
    finally:
        output.write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf8")
