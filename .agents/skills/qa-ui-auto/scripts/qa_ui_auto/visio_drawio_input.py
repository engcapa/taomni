"""One native pointer action on the first shape in the classic editor palette."""

import json
import os
import platform
from pathlib import Path
import subprocess

from .steps import StepError


def add_rectangle(ctx, args):
    if args is not None:
        raise StepError("drawio_add_rectangle takes no arguments")
    point = ctx.session.execute("""
      const candidates = [...document.querySelectorAll(
        '[data-testid="taoffice-drawio-editor"][data-ready="true"] iframe'
      )].filter(frame => frame.getBoundingClientRect().width > 0);
      if (candidates.length !== 1) return null;
      const frame = candidates[0];
      const rect = frame.getBoundingClientRect();
      const x = rect.left + 33 * rect.width / frame.offsetWidth;
      const y = rect.top + 195 * rect.height / frame.offsetHeight;
      return {x, y, width: innerWidth, height: innerHeight,
        hit: document.elementFromPoint(x, y) === frame,
        sandbox: frame.getAttribute('sandbox')};
    """)
    if not point or not point["hit"] or point["sandbox"] != "allow-scripts":
        raise StepError("The visible diagrams.net palette is unavailable")
    if platform.system() == "Darwin":
        env = os.environ.copy()
        env.update(
            QA_WEBVIEW_POINTER_ACTION="click",
            QA_HTML_APPLICATION=str(Path(ctx.session.application).resolve()),
            QA_HTML_CLIENT_X=str(point["x"]), QA_HTML_CLIENT_Y=str(point["y"]),
            QA_HTML_CLIENT_WIDTH=str(point["width"]), QA_HTML_CLIENT_HEIGHT=str(point["height"]),
        )
        result = subprocess.run(
            ["osascript", "-l", "JavaScript", str(Path(__file__).with_name("html_preview_macos.js"))],
            env=env, capture_output=True, text=True, timeout=30,
        )
        if result.returncode:
            raise StepError(result.stderr.strip())
        point["transport"] = "CoreGraphics"
    else:
        from native_pointer import click_viewport_point

        click_viewport_point(ctx.session, round(point["x"]), round(point["y"]))
        point["transport"] = "WebDriver viewport pointer"
    (Path(ctx.case_dir) / "drawio-palette-click.json").write_text(json.dumps(point), encoding="utf-8")
    return "Clicked the classic editor rectangle palette"
