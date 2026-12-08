"""Observe the installed Office editor resources and first-use time in the owned WebView."""
import json
from pathlib import Path
import time

from .steps import StepError


def observe(ctx, expected):
    if expected not in {"cold", "word", "word-shared"}:
        raise StepError("Expected cold start, first Word activation, or a shared Word runtime")
    if getattr(ctx, "dry_run", False):
        return "dry-run Office first-use evidence"
    state = ctx.session.execute("""const resources = performance.getEntriesByType('resource')
        .map(({name, startTime, duration}) => ({name, startTime, duration}))
        .filter(r => /\\/taoffice-(word|excel|ppt|pdf)\\/[^/]+\\/frontend\\//.test(r.name));
        const editors = [...document.querySelectorAll('[data-testid="taoffice-craft"] iframe')]
            .map(el => el.title);
        return {resources, editors, observedMs: performance.now(),
            navigation: performance.getEntriesByType('navigation').map(n=>({
                domContentLoadedMs:n.domContentLoadedEventEnd, loadMs:n.loadEventEnd}))};""")
    folder = Path(ctx.case_dir)
    logs = folder.parent / "native-appdata" / "com.taomni.app.qa" / "logs"
    until = time.monotonic() + 5
    current = []
    while time.monotonic() < until:
        files = sorted(logs.glob("*.log"), key=lambda path: path.stat().st_mtime_ns)
        trace = [line for path in files for line in path.read_text(encoding="utf-8", errors="replace").splitlines()
                 if "office-asset-trace " in line]
        starts = [index for index, line in enumerate(trace) if line.endswith("office-asset-trace started")]
        current = trace[starts[-1]:] if starts else []
        if current and (expected == "cold" or any(line.endswith("/craft-editor.wasm") for line in current)):
            break
        time.sleep(0.1)
    state["nativeAssetTrace"] = current
    (folder / f"office-startup-{expected}.json").write_text(json.dumps(state, indent=2), encoding="utf-8")
    if not current:
        raise StepError("The restarted QA process did not record its signed resource trace")
    loaded = [line.split("office-asset-trace ", 1)[1] for line in current[1:]]
    if expected == "cold":
        if state["editors"] or loaded:
            raise StepError(f"Enabled but unused editors loaded on cold startup: {state}")
    else:
        frames = 2 if expected == "word-shared" else 1
        wasm_requests = sum(row.endswith("/craft-editor.wasm") for row in loaded)
        if (state["editors"] != ["WordCraft"] * frames
                or any(not row.startswith("served taoffice-word/") for row in loaded)
                or wasm_requests != 1):
            raise StepError(f"Expected {frames} Word editor frames and one signed WASM request: {state}")
    return f"{expected}: observed {len(loaded)} Office resources and {len(state['editors'])} editors"
