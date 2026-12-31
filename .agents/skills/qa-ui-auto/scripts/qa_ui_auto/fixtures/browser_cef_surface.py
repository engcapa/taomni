"""QA-only pairing and canvas observations. Never store the one-use code in a case."""
import json
import os
from pathlib import Path
import platform
import re
import time

from ..steps import StepError

PHASES = ("pair", "notes", "input", "reading", "second", "restored")
ORIGIN = {"Windows": "http://tauri.localhost", "Linux": "tauri://localhost", "Darwin": "tauri://localhost"}


def setup(owner):
    if (owner.case_id != "TC-BV2-012" or tuple(owner.fixtures) != ("reset_db", "browser_cef_surface")
            or owner.cfg["app"]["mode"] != "native" or platform.system() not in ORIGIN):
        raise StepError("Expected a dedicated CEF surface case")
    owner.surface_step = 0


def run(ctx, phase):
    owner = getattr(ctx, "fixture_context", None)
    index = getattr(owner, "surface_step", -1)
    if (not 0 <= index < len(PHASES) or PHASES[index] != phase or owner.case_id != "TC-BV2-012"
            or Path(owner.case_dir).resolve() != Path(ctx.case_dir).resolve()
            or ctx.session.execute("return location.origin") != ORIGIN[platform.system()]):
        raise StepError("Wrong WebView or CEF surface phase")
    if phase == "pair":
        # A private, single-use file from the isolated operator, outside the report tree.
        path = Path(os.environ["TAOMNI_QA_CEF_SURFACE"])
        if (not path.is_absolute() or path.resolve(strict=True) != path
                or path.is_relative_to(Path(owner.report_root).resolve())
                or path.stat().st_size > 80 or not path.is_file() or path.stat().st_nlink != 1):
            raise StepError("Invalid CEF surface pairing source")
        code = path.read_text("ascii").strip()
        if not re.fullmatch(r"[1-9][0-9]{3,4}\.[a-f0-9]{64}", code):
            raise StepError("Invalid CEF surface pairing capability")
        try:
            result = ctx.session.execute("""
              const field = document.querySelector('[data-testid="cef-qa-code"]');
              if (!field || field.type !== 'password' || field.disabled) return false;
              field.value = """ + json.dumps(code) + """;
              field.form.requestSubmit();
              return field.value === "";
            """)
        except Exception:
            raise StepError("Pairing failed in the current WebView") from None
        if result is not True:
            raise StepError("The pairing form was not consumed")
    else:
        reading = phase in {"reading", "restored"}
        expected = {"tab": "cef-tab-2" if phase == "second" else "cef-tab-1",
                    "page": "taomni.qa/reading" if reading else "taomni.qa/notes",
                    "corner": [48, 67, 52, 255] if reading else [21, 57, 83, 255],
                    "ink": phase == "input"}
        deadline = time.monotonic() + 15
        while True:
            result = ctx.session.execute("""
              const root = document.querySelector('[data-testid="cef-qa-workbench"]');
              const canvas = root?.querySelector('canvas');
              if (!canvas || canvas.width !== 800 || canvas.height !== 500 ||
                  canvas.getBoundingClientRect().width <= 0) return null;
              const context = canvas.getContext('2d');
              const pixels = context.getImageData(0,0,1,1);
              const line = context.getImageData(60,160,110,52).data;
              let ink = 0;
              for (let i = 0; i < line.length; i += 4) {
                if (line[i] === 20 && line[i+1] === 54 && line[i+2] === 85) ink++;
              }
              return {tab: root.querySelector('[role=tab][aria-selected=true]')?.id,
                      page: root.querySelector('[data-testid=cef-qa-address]')?.value,
                      corner: Array.from(pixels.data), ink: ink > 40};
            """)
            if result == expected:
                break
            if time.monotonic() >= deadline:
                raise StepError("Wrong CEF tab, committed document or canvas pixels")
            time.sleep(0.1)
    if phase == "notes" and os.getenv("TAOMNI_QA_CEF_WINDOWS_OS_INPUT") == "1":
        if platform.system() != "Windows":
            raise StepError("Windows OS input cannot be executed on this platform")
        from ..browser_cef_windows_input import run as windows_input
        windows_input(ctx)
    owner.surface_step += 1
    return "CEF surface " + phase
