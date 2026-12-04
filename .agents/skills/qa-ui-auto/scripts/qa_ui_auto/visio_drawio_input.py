"""Focus the native diagrams.net canvas and use its Insert Rectangle shortcut."""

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
      // Focus the canvas just below the classic editor toolbar. The center
      // lies between the two side panels even when both are expanded.
      const x = rect.left + rect.width / 2;
      const y = rect.top + 132 * rect.height / frame.offsetHeight;
      return {x, y, width: innerWidth, height: innerHeight,
        hit: document.elementFromPoint(x, y) === frame,
        sandbox: frame.getAttribute('sandbox')};
    """)
    if not point or not point["hit"] or point["sandbox"] != "allow-scripts":
        raise StepError("The visible diagrams.net frame is unavailable")
    if platform.system() == "Darwin":
        env = os.environ.copy()
        env.update(
            QA_WEBVIEW_POINTER_ACTION="insert-rectangle",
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
        point["transport"] = "CoreGraphics and System Events"
    else:
        from native_pointer import click_viewport_point

        from .office_frame_input import frame
        selector = '[data-testid="taoffice-drawio-editor"][data-ready="true"] iframe'
        origin = ctx.session.execute(f"return document.querySelector('{selector}').getBoundingClientRect().toJSON()")
        with frame(ctx.session, selector):
            blank = ctx.session.execute("""
              const r = document.querySelector('.geDiagramContainer').getBoundingClientRect();
              return {x:r.right - 24, y:r.bottom - 32};
            """)
        point.update(x=origin["x"] + blank["x"], y=origin["y"] + blank["y"])
        click_viewport_point(ctx.session, round(point["x"]), round(point["y"]))
        ctx.session.press_combo("d")
        point["transport"] = "WebDriver viewport input"
    (Path(ctx.case_dir) / "drawio-insert-rectangle.json").write_text(json.dumps(point), encoding="utf-8")
    return "Invoked Insert Rectangle in the classic editor"
