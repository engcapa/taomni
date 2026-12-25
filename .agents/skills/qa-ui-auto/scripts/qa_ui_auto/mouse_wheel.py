"""Wheel input at an element's hit-tested point for browser and native runs."""
from __future__ import annotations

from typing import Any

from .steps import StepError


def validate(args: Any) -> tuple[str, int, int]:
    if not isinstance(args, dict) or not isinstance(args.get("selector"), str) or not args["selector"]:
        raise StepError("mouse_wheel: expected {selector, deltaY, deltaX?}")
    extra = set(args) - {"selector", "deltaX", "deltaY"}
    if extra:
        raise StepError(f"mouse_wheel: unexpected keys {sorted(extra)}")
    delta_x = args.get("deltaX", 0)
    delta_y = args.get("deltaY", 0)
    for label, value in (("deltaX", delta_x), ("deltaY", delta_y)):
        if isinstance(value, bool) or not isinstance(value, int):
            raise StepError(f"mouse_wheel: {label} must be an integer")
        if abs(value) > 1200:
            raise StepError(f"mouse_wheel: {label} must be within -1200..1200")
    if delta_x == 0 and delta_y == 0:
        raise StepError("mouse_wheel: deltaX or deltaY must be nonzero")
    return args["selector"], delta_x, delta_y


def browser(ctx: Any, args: Any) -> None:
    selector, delta_x, delta_y = validate(args)
    if getattr(ctx, "dry_run", False):
        return
    ctx.page.locator(selector).first.hover()
    ctx.page.mouse.wheel(delta_x, delta_y)


def native(ctx: Any, args: Any) -> str:
    selector, delta_x, delta_y = validate(args)
    if getattr(ctx, "dry_run", False):
        return "dry-run; no pointer input"
    from native_pointer import prepare_pointer_target

    element = {"element-6066-11e4-a52e-4f735466cecf": ctx.session.find(selector, interactive=False)}
    point = prepare_pointer_target(ctx.session, element)
    ctx.session.request("POST", ctx.session.endpoint("/actions"), {"actions": [{
        "type": "wheel", "id": "mouse-wheel", "actions": [{
            "type": "scroll", "x": point["x"], "y": point["y"],
            "deltaX": delta_x, "deltaY": delta_y, "duration": 100, "origin": "viewport",
        }],
    }]})
    return f"mouse wheel ({delta_x},{delta_y}) at {point}"
