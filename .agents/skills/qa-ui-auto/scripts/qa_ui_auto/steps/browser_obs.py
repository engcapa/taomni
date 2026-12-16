"""Browser-mode observations for the unified web-link dispatcher and browser stubs."""
from __future__ import annotations

from typing import Any

from . import StepContext, verb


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
