"""Persistence-seeding verbs (R9 §8.19.10 native gate support).

Native folder pickers cannot be driven by WebDriver, so native gate cases
enter a workspace by seeding the app's own persisted recents
(`taomni.recentWorkspaces.v1`) and reloading the window — the same state an
end user produces by opening a workspace once. These verbs are controlled
fixtures (like seed_clipboard), not arbitrary JS: eval_readonly stays
read-only.
"""

from __future__ import annotations

import json
from typing import Any

from . import StepContext, StepError, verb


@verb("seed_storage")
def step_seed_storage(ctx: StepContext, args: Any) -> None:
    """Write one localStorage entry: {key, value} where value is JSON text."""
    if not isinstance(args, dict) or "key" not in args or "value" not in args:
        raise StepError("seed_storage: expected {key, value}")
    key = str(args["key"])
    value = str(args["value"])
    try:
        json.loads(value)
    except json.JSONDecodeError as e:
        raise StepError(f"seed_storage: value must be valid JSON ({e})") from e
    if ctx.dry_run:
        return
    ctx.page.evaluate(  # type: ignore[attr-defined]
        "([k, v]) => { window.localStorage.setItem(k, v); }",
        [key, value],
    )


@verb("reload_window")
def step_reload_window(ctx: StepContext, args: Any) -> None:
    """Reload the webview document so store bootstraps re-read storage."""
    if ctx.dry_run:
        return
    # Wait for the new document. Looking for the old welcome panel immediately
    # after setTimeout(location.reload) can return before navigation starts.
    # Recovery and startup-error pages intentionally do not render Welcome, so
    # wait for the application root rather than one normal-workspace route.
    args = args or {}
    timeout_sec = args.get("timeout_sec", 30)
    if isinstance(timeout_sec, bool) or not isinstance(timeout_sec, (int, float)) or timeout_sec <= 0:
        raise StepError("reload_window: timeout_sec must be a positive number")
    ctx.page.reload(wait_until="domcontentloaded")  # type: ignore[attr-defined]
    try:
        ctx.page.wait_for_selector(args.get("ready_selector", "#root > *"), state="attached", timeout=float(timeout_sec) * 1000)  # type: ignore[attr-defined]
    except Exception as e:  # noqa: BLE001
        raise StepError(f"reload_window: page did not come back up ({e})") from e
