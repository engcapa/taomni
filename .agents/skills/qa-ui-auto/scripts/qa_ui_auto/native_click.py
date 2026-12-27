"""Native WebDriver clicks, including positions inside an embedded editor canvas."""
import json

from native_pointer import click_viewport_point
from .steps import StepError
from .steps.mouse import _resolve_click


def native_click(ctx, args):
    selector, options = _resolve_click(args)
    if "force" in options:
        raise StepError("Forced clicks are browser-only")
    if not options:
        from . import settings_x11_click
        if settings_x11_click.handles(ctx.session, selector):
            return settings_x11_click.click(ctx.session, selector)
    # WebKit can see adopted nodes via querySelector but cannot serialize
    # their element handles in the new browsing context. Hit-test the actual
    # child viewport and deliver a single W3C pointer action there.
    if selector.startswith("body[data-live-window] ") and not options:
        target = ctx.session.execute("""
const el = document.querySelector(SELECTOR);
if (!el || el.closest('[inert]') || el.matches(':disabled')) return null;
const rect = el.getBoundingClientRect();
const x = Math.floor(rect.x + rect.width / 2), y = Math.floor(rect.y + rect.height / 2);
const hit = document.elementFromPoint(x, y);
return hit && el.contains(hit) ? {x, y} : null;
""".replace("SELECTOR", json.dumps(selector)))
        if not target:
            raise StepError(f"Child viewport target is not clickable: {selector}")
        click_viewport_point(ctx.session, target["x"], target["y"])
        return f"Clicked {selector} in child viewport at {target}"
    if "position" not in options:
        if options.get("modifiers"):
            return ctx.session.pointer_button_click(selector, 0, options["modifiers"])
        return ctx.session.click(selector)
    if options.get("modifiers"):
        raise StepError("Native positioned clicks do not support modifiers")
    position = options["position"]
    ctx.session.find(selector, interactive=True)
    target = ctx.session.execute("""
const el = document.querySelector(SELECTOR);
if (!el || el.closest('[inert]') || el.matches(':disabled')) return null;
el.scrollIntoView({block:'nearest',inline:'nearest'});
const r = el.getBoundingClientRect(), offset = POSITION;
if (offset.x < 0 || offset.y < 0 || offset.x >= el.clientWidth || offset.y >= el.clientHeight) return null;
const x = Math.floor(r.left + el.clientLeft + offset.x), y = Math.floor(r.top + el.clientTop + offset.y);
const hit = document.elementFromPoint(x, y);
return hit && (hit === el || el.contains(hit)) ? {x, y} : null;
""".replace("SELECTOR", json.dumps(selector)).replace("POSITION", json.dumps(position)))
    if not target:
        raise StepError(f"Native click position is outside the visible target: {selector} {position}")
    click_viewport_point(ctx.session, target["x"], target["y"])
    return f"Clicked {selector} at {position}, viewport {target}"
