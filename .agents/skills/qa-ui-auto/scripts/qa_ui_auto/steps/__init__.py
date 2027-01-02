"""Step library — each verb is a function that mutates page state or asserts.

Verbs are registered via @verb(name). The runner imports this package, which
populates REGISTRY by importing every submodule with side effects.

Each verb has the signature:

    def verb(ctx: StepContext, args) -> None

`ctx` carries the Playwright `page`, the report directory for screenshots,
the resolved config dict, and a logger. Verbs raise StepError on failure;
the runner converts that to a structured failure entry in summary.json.
"""

from __future__ import annotations

from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Callable, Protocol


class PageLike(Protocol):
    """Subset of playwright.sync_api.Page we touch (kept narrow for type-hint
    independence — the runtime always supplies the real Page).
    """
    def goto(self, url: str, **kwargs: Any) -> Any: ...
    def screenshot(self, **kwargs: Any) -> bytes: ...
    def locator(self, selector: str) -> Any: ...
    def wait_for_selector(self, selector: str, **kwargs: Any) -> Any: ...
    def evaluate(self, expression: str, *args: Any) -> Any: ...
    def set_viewport_size(self, viewport_size: dict[str, int]) -> Any: ...
    def keyboard(self) -> Any: ...
    def mouse(self) -> Any: ...


@dataclass
class StepContext:
    page: PageLike
    case_id: str
    case_dir: Path
    cfg: dict[str, Any]
    env: dict[str, str]
    case_state: dict[str, Any] = field(default_factory=dict)
    step_index: int = 0
    dry_run: bool = False
    values: dict[str, str] = field(default_factory=dict)
    # The serialized case declaration, not an invented set of default fixtures.
    fixtures: tuple[str, ...] = ()


class StepError(RuntimeError):
    """Raised by verbs to signal a failed assertion or interaction."""


VerbFn = Callable[[StepContext, Any], None]
REGISTRY: dict[str, VerbFn] = {}


def verb(name: str) -> Callable[[VerbFn], VerbFn]:
    def deco(fn: VerbFn) -> VerbFn:
        if name in REGISTRY:
            raise RuntimeError(f"verb {name!r} already registered")
        REGISTRY[name] = fn
        return fn
    return deco


def get(name: str) -> VerbFn:
    if name not in REGISTRY:
        raise StepError(f"unknown verb: {name}")
    return REGISTRY[name]


# Eagerly import submodules so registry is populated.
from . import navigation  # noqa: E402,F401
from . import mouse        # noqa: E402,F401
from . import keyboard     # noqa: E402,F401
from . import assertions   # noqa: E402,F401
from . import screenshot_mask  # noqa: E402,F401
from . import app_specific # noqa: E402,F401
from . import persistence  # noqa: E402,F401
from . import host_files   # noqa: E402,F401
from . import parity005    # noqa: E402,F401
from . import parity0089   # noqa: E402,F401
from . import parity007    # noqa: E402,F401
from . import mail         # noqa: E402,F401
from . import mfa          # noqa: E402,F401
from . import language_startup  # noqa: E402,F401
from . import file_open  # noqa: E402,F401
from . import wordcraft  # noqa: E402,F401
from . import craft_toolbar  # noqa: E402,F401
from . import gridcraft  # noqa: E402,F401
from . import deckcraft  # noqa: E402,F401
from . import pdfcraft  # noqa: E402,F401
from . import mobile_browser  # noqa: E402,F401
from . import terminal_rendering  # noqa: E402,F401
from . import browser_obs  # noqa: E402,F401

from ..window_context import browser_switch
verb("switch_window")(browser_switch)

from .. import storage_checks
verb("assert_storage_quiet")(storage_checks.browser_quiet)
verb("storage_fixture")(storage_checks.browser_fixture)
verb("assert_storage_scopes")(storage_checks.browser_scopes)

from ..runtime_errors import browser_assert
verb("assert_no_runtime_errors")(browser_assert)

from . import os_file_drag  # noqa: E402,F401
from . import file_clipboard  # noqa: E402,F401

from .. import ui_control_assertions

for name in ui_control_assertions.VERBS:
    verb(name)(ui_control_assertions.browser(name))
