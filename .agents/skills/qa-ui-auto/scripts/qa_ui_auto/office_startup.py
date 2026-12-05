"""Observe the installed Office editor resources and first-use time in the owned WebView."""
import json
from pathlib import Path

from .steps import StepError


def observe(ctx, expected):
    if expected not in {"cold", "word"}:
        raise StepError("Expected cold start or first Word activation")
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
    (Path(ctx.case_dir) / f"office-startup-{expected}.json").write_text(json.dumps(state, indent=2))
    loaded = state["resources"]
    if expected == "cold":
        if state["editors"] or loaded:
            raise StepError(f"Enabled but unused editors loaded on cold startup: {state}")
    else:
        if (len(state["editors"]) != 1 or not loaded
                or any("/taoffice-word/" not in r["name"] for r in loaded)
                or not any("craft-editor.wasm" in r["name"] for r in loaded)):
            raise StepError(f"Expected only the first-use Word runtime: {state}")
    return f"{expected}: observed {len(loaded)} Office resources and {len(state['editors'])} editors"
