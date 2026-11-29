"""Passive evidence from the active media surface; never changes playback."""
import json

from .steps import StepError

EXPRESSION = """(() => {
  const surface = document.querySelector('[data-testid="file-viewer"][data-active="true"] [data-testid="taoffice-media"]');
  if (!surface) return null;
  return JSON.parse(surface.getAttribute('data-media-diagnostics') || '[]');
})()"""


def capture(ctx, args, evaluate):
    phase = (args or {}).get("phase")
    if phase not in {"metadata", "seeked", "playing", "paused"}:
        raise StepError("media_playback_trace: expected metadata, seeked, playing or paused")
    history = evaluate(EXPRESSION)
    if not isinstance(history, list) or not history or len(history) > 48:
        raise StepError("media_playback_trace: missing bounded media event history")
    path = ctx.case_dir / f"media-playback-{phase}.json"
    path.write_text(json.dumps(history, indent=2, ensure_ascii=False), encoding="utf-8")
    return f"recorded {len(history)} passive media events in {path.name}"


def native(ctx, args):
    return capture(ctx, args, lambda expression: ctx.session.execute(f"return ({expression});"))


def browser(ctx, args):
    if not ctx.dry_run:
        capture(ctx, args, lambda expression: ctx.page.evaluate(f"() => ({expression})"))
