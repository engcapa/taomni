"""Browser-mode observations and simulated controls for browser QA cases.

Native-only observers (real origin/proxy/identity logs and real OS pointer
clicks) are registered for native runs in native_extensions.py; browser
implementations here either read the stub projection or raise an explicit
mode error rather than passing without evidence.
"""
from __future__ import annotations

from typing import Any

from . import StepContext, StepError, verb


@verb("prepare_browser_core_route")
def step_prepare_browser_core_route(ctx: StepContext, phase: str) -> None:
    from ..browser_core_only import prepare_route
    prepare_route(ctx, phase)


@verb("assert_browser_core_only")
def step_assert_browser_core_only(ctx: StepContext, phase: str) -> None:
    from ..browser_core_only import observe
    observe(ctx, phase)


@verb("assert_html_system_handoff")
def step_assert_html_system_handoff(ctx: StepContext, args: Any) -> None:
    from ..html_system_observation import assert_handoff
    assert_handoff(ctx, args, mode="browser")


@verb("assert_system_open")
def step_assert_system_open(ctx: StepContext, args: Any) -> None:
    from ..browser_observations import browser

    browser(ctx, args)


@verb("save_download_path")
def step_save_download_path(ctx: StepContext, args: Any) -> None:
    from ..browser_observations import save_path_browser

    save_path_browser(ctx, args)


@verb("assert_browser_download")
def step_assert_browser_download(ctx: StepContext, args: Any) -> None:
    from ..browser_observations import browser_download

    browser_download(ctx, args)


@verb("assert_browser_requests")
def step_assert_browser_requests(ctx: StepContext, args: Any) -> None:
    from ..browser_probes import assert_browser_requests_browser

    assert_browser_requests_browser(ctx, args)


@verb("browser_site_click")
def step_browser_site_click(ctx: StepContext, args: Any) -> None:
    from ..browser_probes import browser_site_click_browser

    browser_site_click_browser(ctx, args)


@verb("record_browser_tabs")
def step_record_browser_tabs(ctx: StepContext, args: Any) -> None:
    from ..browser_tab_observations import browser_record

    browser_record(ctx, args)


@verb("assert_browser_tabs")
def step_assert_browser_tabs(ctx: StepContext, args: Any) -> None:
    from ..browser_tab_observations import browser_assert

    browser_assert(ctx, args)


def _native_only(verb_name: str):
    def run(ctx: StepContext, args: Any) -> None:
        if getattr(ctx, "dry_run", False):
            return None
        raise StepError(
            f"{verb_name}: requires native mode and real controlled-origin evidence; "
            "the browser stub cannot certify real network, identity, proxy or OS timing"
        )

    return run


@verb("assert_download_barrier")
def step_assert_download_barrier(ctx: StepContext, phase: Any) -> None:
    _native_only("assert_download_barrier")(ctx, phase)


@verb("browser_download_barrier")
def step_download_barrier(ctx: StepContext, phase: Any) -> None:
    _native_only("browser_download_barrier")(ctx, phase)


@verb("browser_confirm_generic_leave")
def step_confirm_generic_leave(ctx: StepContext, args: Any) -> None:
    if args not in ("switch", "close"):
        raise StepError("Expected switch or close")
    if not getattr(ctx, "dry_run", False) and ctx.page.locator('[data-testid="browser-leave-dialog"]').is_visible():
        raise StepError("The probing browser stub unexpectedly required a generic leave warning")


@verb("assert_held_navigation")
def step_held_navigation(ctx: StepContext, phase: Any) -> None:
    from ..slow_navigation_observation import check
    check(ctx, phase, mode="browser")


verb("assert_regular_store_continuity")(_native_only("assert_regular_store_continuity"))


@verb("browser_site_type")
def step_browser_site_type(ctx: StepContext, args: Any) -> None:
    _native_only("browser_site_type")(ctx, args)


@verb("assert_site_requests")
def step_assert_site_requests(ctx: StepContext, args: Any) -> None:
    _native_only("assert_site_requests")(ctx, args)


@verb("assert_site_events")
def step_assert_site_events(ctx: StepContext, args: Any) -> None:
    _native_only("assert_site_events")(ctx, args)


@verb("assert_site_quiescent")
def step_assert_site_quiescent(ctx: StepContext, args: Any) -> None:
    if getattr(ctx, "dry_run", False):
        return None
    from ..browser_probes import assert_site_quiescent_browser

    assert_site_quiescent_browser(ctx, args)


@verb("browser_complete_route")
def step_complete_route(ctx: StepContext, args: Any) -> None:
    if args not in ("custom", "app"):
        raise StepError("Expected a configured custom or app route")
    _native_only("browser_complete_route")(ctx, args)
