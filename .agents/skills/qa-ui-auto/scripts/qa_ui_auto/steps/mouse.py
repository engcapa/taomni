"""Mouse interactions: click variants, hover, drag."""

from __future__ import annotations

import json
import math
import platform
from typing import Any

from ..deadline import budget_time as time, remaining_timeout
from . import StepContext, StepError, verb


def _resolve_click(args: Any) -> tuple[str, dict[str, Any]]:
    if isinstance(args, str):
        return args, {}
    if isinstance(args, dict):
        sel = args["selector"]
        kwargs: dict[str, Any] = {}
        if "modifiers" in args:
            # Platform Command-Mod (mirrors the `press` verb): on macOS a
            # Control+click is delivered as a right-click by the OS/Chromium
            # convention, so `Mod` selects Meta there and Control elsewhere.
            is_mac = platform.system() == "Darwin"
            kwargs["modifiers"] = [
                ("Meta" if (str(m).lower() == "mod" and is_mac)
                 else "Control" if str(m).lower() == "mod" else m)
                for m in args["modifiers"]
            ]
        if "force" in args:
            kwargs["force"] = bool(args["force"])
        if "position" in args:
            kwargs["position"] = {"x": args["position"]["x"], "y": args["position"]["y"]}
        return sel, kwargs
    raise StepError(f"click arg must be string or object, got {type(args).__name__}")


@verb("click")
def step_click(ctx: StepContext, args: Any) -> None:
    selector, kwargs = _resolve_click(args)
    loc = ctx.page.locator(selector).first  # type: ignore[attr-defined]
    if ctx.dry_run:
        return
    loc.click(**kwargs)


@verb("dblclick")
def step_dblclick(ctx: StepContext, args: Any) -> None:
    selector, kwargs = _resolve_click(args)
    loc = ctx.page.locator(selector).first  # type: ignore[attr-defined]
    if ctx.dry_run:
        return
    loc.dblclick(**kwargs)


@verb("right_click")
def step_right_click(ctx: StepContext, args: Any) -> None:
    selector, kwargs = _resolve_click(args)
    kwargs["button"] = "right"
    loc = ctx.page.locator(selector).first  # type: ignore[attr-defined]
    if ctx.dry_run:
        return
    loc.click(**kwargs)


@verb("hover")
def step_hover(ctx: StepContext, args: Any) -> None:
    selector = args if isinstance(args, str) else args["selector"]
    loc = ctx.page.locator(selector).first  # type: ignore[attr-defined]
    if ctx.dry_run:
        return
    loc.hover()


@verb("mouse_wheel")
def step_mouse_wheel(ctx: StepContext, args: Any) -> None:
    from ..mouse_wheel import browser
    browser(ctx, args)


def mouse_path_points(args: Any) -> list[dict[str, Any]]:
    """Validate `mouse_path: {points: [{selector, dx?, dy?, steps?, pause_ms?}]}`.

    dx/dy are CSS-pixel offsets from the element's centre (the W3C element
    origin used by the native runner too); `steps` interpolates intermediate
    moves; `pause_ms` rests after reaching the point.
    """
    points = args.get("points") if isinstance(args, dict) else None
    if not isinstance(points, list) or not points:
        raise StepError("mouse_path: expected {points: [{selector, dx?, dy?, steps?, pause_ms?}, ...]}")
    out: list[dict[str, Any]] = []
    for point in points:
        if not isinstance(point, dict) or not isinstance(point.get("selector"), str):
            raise StepError(f"mouse_path: every point needs a selector, got {point!r}")
        out.append({
            "selector": point["selector"],
            "dx": float(point.get("dx", 0)),
            "dy": float(point.get("dy", 0)),
            "steps": max(1, int(point.get("steps", 1))),
            "pause_ms": max(0, int(point.get("pause_ms", 0))),
        })
    return out


def _mouse_path_target(page, point: dict[str, Any]) -> tuple[float, float]:
    # CodeMirror initially mounts tooltips at top:-10000px until its next
    # measurement. Moving to that provisional box leaves the document and
    # closes the popup. Wait for the requested point without scrolling it,
    # clamping offsets or issuing any pointer input during the layout wait.
    deadline = time.monotonic() + remaining_timeout(5)
    locator = page.locator(point["selector"]).first
    while True:
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise StepError(f"mouse_path: {point['selector']} target never entered the viewport")
        box = locator.bounding_box(timeout=remaining * 1000)
        if not box:
            raise StepError(f"mouse_path: {point['selector']} has no layout box")
        viewport = page.viewport_size or page.evaluate("({width: innerWidth, height: innerHeight})")
        x = box["x"] + box["width"] / 2 + point["dx"]
        y = box["y"] + box["height"] / 2 + point["dy"]
        if (all(math.isfinite(value) for value in (x, y, box["width"], box["height"]))
                and box["width"] > 0 and box["height"] > 0
                and 0 <= x < viewport["width"] and 0 <= y < viewport["height"]):
            return x, y
        page.wait_for_timeout(min(16, max(0, deadline - time.monotonic()) * 1000))


@verb("mouse_path")
def step_mouse_path(ctx: StepContext, args: Any) -> None:
    """Move the pointer through element-relative points without clicking."""
    points = mouse_path_points(args)
    if ctx.dry_run:
        return
    page = ctx.page  # type: ignore[attr-defined]
    for point in points:
        x, y = _mouse_path_target(page, point)
        page.mouse.move(x, y, steps=point["steps"])
        if point["pause_ms"]:
            page.wait_for_timeout(point["pause_ms"])


def mouse_button_action(args: Any) -> str:
    if args not in ("down", "up"):
        raise StepError("mouse_button: expected down or up")
    return args


@verb("mouse_button")
def step_mouse_button(ctx: StepContext, args: Any) -> None:
    action = mouse_button_action(args)
    if not ctx.dry_run:
        if action == "down":
            ctx.page.mouse.down()
        else:
            ctx.page.mouse.up()


@verb("middle_click")
def step_middle_click(ctx: StepContext, args: Any) -> None:
    selector = args if isinstance(args, str) else args["selector"]
    if not ctx.dry_run:
        ctx.page.locator(selector).first.click(button="middle")


def drag_offset(args: Any) -> tuple[float, float, int] | None:
    """`drag_to: {from, by: {dx, dy?, steps?}}` -> (dx, dy, steps); None for `to`."""
    by = args.get("by") if isinstance(args, dict) else None
    if by is None:
        return None
    if not isinstance(by, dict) or "dx" not in by:
        raise StepError(f"drag_to: `by` needs {{dx, dy?, steps?}}, got {by!r}")
    return float(by["dx"]), float(by.get("dy", 0)), max(1, int(by.get("steps", 8)))


def drag_modifiers(args: Any) -> list[str]:
    value = args.get("macos_modifiers", args.get("modifiers", [])) if platform.system() == "Darwin" else args.get("modifiers", [])
    if not isinstance(value, list) or any(item not in {"Alt", "Control", "Meta", "Shift"} for item in value) or len(set(value)) != len(value):
        raise StepError("drag_to: modifiers must be unique Alt/Control/Meta/Shift keys")
    return value


@verb("drag_to")
def step_drag_to(ctx: StepContext, args: Any) -> None:
    modifiers = drag_modifiers(args)
    if ctx.dry_run:
        return
    pressed = []
    try:
        for modifier in modifiers:
            ctx.page.keyboard.down(modifier)
            pressed.append(modifier)
        _drag_to_unmodified(ctx, args)
    finally:
        for modifier in reversed(pressed):
            ctx.page.keyboard.up(modifier)


def _drag_to_unmodified(ctx: StepContext, args: Any) -> None:
    src = ctx.page.locator(args["from"]).first  # type: ignore[attr-defined]
    offset = drag_offset(args)
    if offset is None:
        dst = ctx.page.locator(args["to"]).first  # type: ignore[attr-defined]
        if ctx.dry_run:
            return
        kwargs: dict = {"force": True}
        # Preserve explicit element offsets for screenshot canvas/handle drags.
        if args.get("from_position"):
            kwargs["source_position"] = args["from_position"]
        if args.get("to_position"):
            kwargs["target_position"] = args["to_position"]
        src.drag_to(dst, **kwargs)
        return
    if ctx.dry_run:
        return
    # An offset drag never scrolls a target into view mid-drag, so the moved
    # distance does not depend on how wide the scrolled container is.
    src.scroll_into_view_if_needed()
    box = src.bounding_box()
    if not box:
        raise StepError(f"drag_to: {args['from']} has no layout box")
    dx, dy, steps = offset
    x = box["x"] + box["width"] / 2
    y = box["y"] + box["height"] / 2
    mouse = ctx.page.mouse  # type: ignore[attr-defined]
    mouse.move(x, y)
    mouse.down()
    mouse.move(x + dx, y + dy, steps=steps)
    mouse.up()


def terminal_selection_args(args: Any) -> tuple[str, str, list[str]]:
    if not isinstance(args, dict) or not isinstance(args.get("selector"), str) or not args["selector"]:
        raise StepError("terminal_drag_selection: expected {selector, direction?, modifiers?}")
    direction = args.get("direction", "forward")
    if direction not in {"forward", "reverse"}:
        raise StepError("terminal_drag_selection: direction must be forward/reverse")
    modifiers = args.get("modifiers", [])
    if not isinstance(modifiers, list) or any(m not in {"Alt", "Control", "Meta", "Shift"} for m in modifiers):
        raise StepError("terminal_drag_selection: modifiers must contain only Alt/Control/Meta/Shift")
    return args["selector"], direction, modifiers


def terminal_selection_points(box: dict[str, float] | None, direction: str) -> tuple[dict[str, float], dict[str, float]]:
    if not box or box["width"] <= 4 or box["height"] <= 0:
        raise StepError("terminal_drag_selection: target has no usable layout box")
    # The search highlight identifies the output row without fixed font/row sizes.
    # Start in the gutter; end inside the last cell so block selection has no extra column.
    left = {"x": box["x"] - 4, "y": box["y"] + box["height"] / 2}
    right = {"x": box["x"] + box["width"] - 2, "y": left["y"]}
    return (left, right) if direction == "forward" else (right, left)


def record_terminal_drag(ctx: Any, observation: dict[str, Any]) -> None:
    path = ctx.case_dir / "terminal-selection-drags.json"
    entries = json.loads(path.read_text(encoding="utf-8")) if path.exists() else []
    entries.append(observation)
    path.write_text(json.dumps(entries, indent=2) + "\n", encoding="utf-8")


@verb("terminal_drag_selection")
def step_terminal_drag_selection(ctx: StepContext, args: Any) -> None:
    selector, direction, modifiers = terminal_selection_args(args)
    if ctx.dry_run:
        return
    box = ctx.page.locator(selector + " .terminal-search-hit-active").first.bounding_box()
    start, end = terminal_selection_points(box, direction)
    page = ctx.page
    held: list[str] = []
    try:
        for modifier in modifiers:
            page.keyboard.down(modifier)
            held.append(modifier)
        page.mouse.move(**start)
        page.mouse.down()
        page.mouse.move(**end, steps=8)
    finally:
        page.mouse.up()
        for modifier in reversed(held):
            page.keyboard.up(modifier)
    record_terminal_drag(ctx, {"mode": "browser", "selector": selector, "direction": direction,
                               "modifiers": modifiers, "box": box, "start": start, "end": end})


@verb("drag_path")
def step_drag_path(ctx: StepContext, args: Any) -> None:
    """Trace element-relative points with real browser pointer input, always releasing."""
    if not isinstance(args, dict) or set(args) != {"selector", "points"}:
        raise StepError("drag_path requires selector and points")
    points = args["points"]
    if not isinstance(points, list) or not 2 <= len(points) <= 256:
        raise StepError("drag_path requires 2..256 points")
    for p in points:
        if (not isinstance(p, dict) or set(p) != {"x", "y"}
                or any(isinstance(p[k], bool) or not isinstance(p[k], (int, float))
                       or not math.isfinite(p[k]) for k in ("x", "y"))):
            raise StepError("drag_path requires finite x/y coordinates")
    if ctx.dry_run:
        return
    box = ctx.page.locator(args["selector"]).first.bounding_box()
    if not box:
        raise StepError("drag_path element has no visible bounding box")
    if any(not 0 <= p["x"] <= box["width"] or not 0 <= p["y"] <= box["height"] for p in points):
        raise StepError("drag_path point is outside the selected element")
    mouse = ctx.page.mouse
    mouse.move(box["x"] + points[0]["x"], box["y"] + points[0]["y"])
    mouse.down()
    try:
        for p in points[1:]:
            mouse.move(box["x"] + p["x"], box["y"] + p["y"], steps=8)
    finally:
        mouse.up()


@verb("activate_app_menu")
def activate_menu(ctx: StepContext, args: Any) -> str:
    from . import REGISTRY
    from ..native_app_menu import activate_app_menu

    return activate_app_menu(ctx, args, REGISTRY, appkit=False)


@verb("platform_choice")
def assert_native_prompt_absent(ctx: StepContext, args: Any) -> str:
    """Renderer previews must never display a native-platform prompt."""
    dialog = args["dialog"]
    deadline = time.monotonic() + float(args.get("absent_sec", 3))
    while True:
        if ctx.page.locator(dialog).is_visible():
            raise StepError(f"platform_choice: unexpected native prompt in browser mode: {dialog}")
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            return f"Native prompt remained absent in browser mode: {dialog}"
        ctx.page.wait_for_timeout(min(100, remaining * 1000))
