"""Keep one real download in progress across the competing host write."""
from __future__ import annotations

import platform

from .fixtures.browser_route_origin import owned_windows_origin
from .steps import StepError

TASK = '[data-testid="browser-download-task"]'
PAUSE = '[data-testid="browser-download-pause"]'
ACTIVE = TASK + '[data-transport="engine-managed"][data-state="downloading"]'
COMPLETED = TASK + '[data-state="completed"]'


def transfer_barrier(ctx, phase: str) -> str:
    from .native_steps import run_native_step

    managed = {
        "ready": ("wait_for", PAUSE + ":not([disabled])"),
        "hold": ("click", PAUSE),
        "held": ("wait_for", TASK + '[data-state="paused"]'),
        "release": ("click", '[data-testid="browser-download-resume"]'),
        "published": ("wait_for", COMPLETED),
    }
    if phase not in managed:
        raise StepError("Unknown transfer phase")
    if getattr(ctx, "dry_run", False):
        return "dry-run: no download"
    fixture = ctx.fixture_context
    if fixture.case_id != "TC-BROWSER-052":
        raise StepError("Expected the publication conflict case")
    if platform.system() != "Windows":
        return run_native_step(ctx, *managed[phase])

    servers = fixture.browser_site_servers
    barrier = servers.download_barrier
    if not barrier or not owned_windows_origin(fixture, servers.origin):
        raise StepError("Expected the original Windows download fixture")
    if phase == "published":
        run_native_step(ctx, "wait_for", COMPLETED)
        if not barrier.released.is_set() or barrier.aborted.is_set():
            raise StepError("Original response was not released")
        return run_native_step(ctx, "assert_site_requests", {
            "role": "origin", "path": "/download/slow", "count": 1, "timeout_sec": 2,
        })
    run_native_step(ctx, "wait_for", ACTIVE)
    if phase == "hold" and not barrier.held.wait(15):
        raise StepError("The original download never reached the barrier")
    if phase != "ready" and not barrier.held.is_set():
        raise StepError("Download body was not held")
    if barrier.aborted.is_set() or barrier.released.is_set():
        raise StepError("Original response is no longer in progress")
    if ctx.session.count(TASK) != 1 or ctx.session.count(ACTIVE) != 1 or ctx.session.count(PAUSE):
        raise StepError("Expected one non-pausable, active engine download")
    if phase == "release":
        barrier.released.set()
    return f"Windows original response: {phase}"
