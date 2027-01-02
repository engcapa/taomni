"""Keyboard input with opt-in foreground verification before opening a prompt."""
import os
from pathlib import Path
import platform
import subprocess

from .steps import StepError


def activate_webview(ctx):
    from native_pointer_buttons import _native_window
    from .native_paste import WIN_OWNER

    # WebDriver can report DOM focus in a background application. Only the
    # owned Tauri frame and its single trusted WebView2 may receive this step.
    state = "unverified"
    try:
        env = {**os.environ, "QA_PASTE_APPLICATION": str(Path(ctx.session.application).resolve()),
               "QA_EDIT_TITLE": _native_window(ctx.session)["title"]}
        script = WIN_OWNER + "[QaPaste]::FocusOnly($owners[0].Id)"
        result = subprocess.run(
            ["powershell.exe", "-NoProfile", "-NonInteractive", "-STA", "-Command", script],
            env=env, text=True, capture_output=True, timeout=20, creationflags=0x08000000,
        )
        if not result.returncode and result.stdout.strip() in {"focused", "background", "inactive-child"}:
            state = result.stdout.strip()
        if state != "focused":
            raise StepError("press: could not verify Windows WebView focus")
    finally:
        # Do not record window titles, process details, scripts or driver output.
        with (ctx.case_dir / "windows-focus.log").open("a", encoding="ascii") as log:
            print(state, file=log)


def press(ctx, args) -> str:
    if isinstance(args, str):
        key, selector = args, None
    elif isinstance(args, dict) and "key" in args:
        key = str(args["key"])
        # IDEA's macOS keymap binds some actions to a different stroke.
        if platform.system() == "Darwin" and isinstance(args.get("macos_key"), str):
            key = str(args["macos_key"])
        selector = args.get("selector")
        activate = args.get("activate_windows", False)
        if not isinstance(activate, bool) or (activate and not selector):
            raise StepError("press: activate_windows requires a boolean and a target")
        if activate and platform.system() == "Windows":
            activate_webview(ctx)
    else:
        raise StepError(f"press: expected string or {{key, macos_key?, selector?}}, got {args!r}")
    if selector:
        ctx.session.focus(selector)
    # X input focus alone is insufficient: WebKit's automation browsing
    # context also needs activation after reloads and auxiliary windows.
    ctx.session.activate_linux_window()
    return ctx.session.press_combo(key)
