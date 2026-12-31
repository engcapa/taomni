"""Explicit Windows-only foreground check for TC-BV2-012's isolated notebook."""
import ctypes as ct
from ctypes import wintypes as wt
import json
from pathlib import Path
import time

from .browser_windows_input import _owner, _window, window_api
from .browser_windows_target import NativeInput, send_pointer_pair
from .steps import StepError


class GuiInfo(ct.Structure):
    _fields_ = [("size", wt.DWORD), ("flags", wt.DWORD), ("active", wt.HWND),
                ("focus", wt.HWND), ("capture", wt.HWND), ("menu", wt.HWND),
                ("move", wt.HWND), ("caret", wt.HWND), ("rect", wt.RECT)]


class Key(ct.Structure):
    _fields_ = [("vk", wt.WORD), ("scan", wt.WORD), ("flags", wt.DWORD),
                ("time", wt.DWORD), ("extra", ct.c_size_t)]


def require(condition, label):
    if not condition:
        raise StepError("Windows CEF OS input: " + label)


# This only observes trusted events and the signed fixture's CEF pixels.
# It cannot invoke a DOM click, change field contents or submit input.
WATCH = r"""
const node = document.querySelector('[data-testid=cef-qa-surface]');
if (!node || document.querySelector('[role=tab][aria-selected=true]')?.id !== 'cef-tab-1' ||
    document.querySelector('[data-testid=cef-qa-address]')?.value !== 'taomni.qa/notes') return null;
const rect = node.getBoundingClientRect();
const x = rect.left + rect.width / 2, y = rect.top + rect.height / 2;
if (document.elementFromPoint(x,y) !== node) return null;
if (!node.qaWatch) {
  const watch = node.qaWatch = {clicks:0, started:0, committed:0, correct:false, keys:0,
      updates:0, trustedUpdate:false, trustedInput:false, ends:0, endTrusted:null, events:[]};
  const observer = new AbortController();
  const expected = "\u4f60\u597d";
  const observe = e => {
    if (e.target !== node) return;
    // Blink queues compositionend with EventDispatcher::DispatchScopedEvent.
    // Use the underlying trusted update and insertion as the input proof.
    // The end notification must still match the exact text and occur once.
    if (e.type === "compositionend") {
      watch.ends++;
      watch.endTrusted = e.isTrusted;
      watch.correct = e.data === expected;
      if (watch.started === 1 && watch.trustedUpdate && watch.trustedInput && watch.correct)
        watch.committed++;
    } else if (!e.isTrusted) {
      return;
    }
    if (e.type === "click" && e.detail === 1) watch.clicks++;
    if (e.type === "keydown") watch.keys++;
    if (e.type === "compositionstart") watch.started++;
    if (e.type === "compositionupdate") {
      watch.updates++;
      watch.trustedUpdate = watch.started === 1 && !watch.ends && e.data === expected;
      watch.trustedInput = false;
    }
    if (e.type === "input" && !watch.ends) {
      watch.trustedInput = watch.trustedUpdate && e.isComposing &&
        e.inputType === "insertCompositionText" && e.data === expected && node.value === expected;
    }
    if (watch.events.length < 40)
      watch.events.push([e.type, e.inputType ?? "", e.data?.length ?? 0, !!e.isComposing]);
    if (e.type === "blur") observer.abort();
  };
  for (const name of ["blur", "click", "keydown", "compositionstart", "compositionupdate",
                      "compositionend", "input"])
    window.addEventListener(name, observe, {capture:true, signal:observer.signal});
}
const canvas = node.parentElement.querySelector("canvas");
const color = Array.from(canvas.getContext("2d").getImageData(50,90,1,1).data);
return {...node.qaWatch, color, x, y, w:innerWidth, h:innerHeight,
        focused:document.activeElement === node && document.hasFocus()};
"""


def run(ctx, *, workbench=False):
    from native_pointer_buttons import _native_window

    watch = WATCH
    if workbench:
        require(ctx.fixture_context.case_id == "TC-BV2-WIN-005", "unexpected workbench input owner")
        watch = """
const nodes = [...document.querySelectorAll('[data-testid=bv2-workbench] textarea')].filter(
  el => el.getClientRects().length);
const node = nodes.length === 1 && nodes[0];
if (!node || !document.querySelector('[data-testid=bv2-address]')?.value.endsWith('/3')) return null;
""" + WATCH[WATCH.index("const rect ="):]

    app = Path(ctx.session.application).resolve(strict=True)
    require(app.name.lower() == "taomni.exe" and "qa-ui-auto" in app.parts, "expected a QA build")
    title = _native_window(ctx.session).get("title")
    require(title, "no title for current QA window")
    user = window_api()
    hwnd, pid = _window(user, app, title)
    user.GetKeyboardLayout.argtypes = [wt.DWORD]
    user.GetKeyboardLayout.restype = wt.HANDLE
    user.PostMessageW.argtypes = [wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM]
    layouts = (wt.HANDLE * 32)()
    count = user.GetKeyboardLayoutList(len(layouts), layouts)
    available = {v & 0xffff: v for v in layouts[:count]}
    require(0x409 in available and 0x804 in available, "EN-US and zh-CN must already be installed")
    receipt = {"pid": pid, "window": hwnd, "passed": False, "keyPairs": 0}
    point, old = wt.POINT(), wt.POINT()
    moved = False
    original = None

    def owner():
        require(user.GetForegroundWindow() == hwnd and _owner(user, hwnd, app, title) == (hwnd, pid),
                "foreground changed")
        require(not any(user.GetAsyncKeyState(v) & 0x8000 for v in (1, 2, 4, 16, 17, 18, 91, 92)),
                "button or modifier held")
        return True

    def snapshot(focused=True):
        owner()
        data = ctx.session.execute(watch)
        require(data is not None and (not focused or data["focused"]), "notebook lost focus")
        return data

    def wait_for(condition, description):
        end = time.monotonic() + 3
        while True:
            data = snapshot()
            receipt["observed"] = data
            if condition(data):
                return data
            require(time.monotonic() < end, description)
            time.sleep(0.06)

    def focus():
        owner()
        info = GuiInfo(ct.sizeof(GuiInfo))
        require(user.GetGUIThreadInfo(0, ct.byref(info)) and info.active == hwnd and info.focus and
                (info.focus == hwnd or user.IsChild(hwnd, info.focus)), "unowned keyboard focus")
        return info.focus

    def layout(target):
        return user.GetKeyboardLayout(user.GetWindowThreadProcessId(target, None))

    def select(target, language):
        require(focus() == target, "unexpected input owner")
        if layout(target) == language:
            return
        require(user.PostMessageW(target, 0x0050, 0, language), "input language request refused")
        until = time.monotonic() + 2
        while layout(target) != language:
            require(time.monotonic() < until and focus() == target, "input language not activated")
            time.sleep(0.05)

    def key(code, composing=False):
        # WebDriver script evaluation may move the native selection during
        # an IME preedit. Keep checking Win32 ownership without entering the
        # WebView until the candidate has been confirmed.
        if not composing:
            snapshot()
        require(focus() == target, "keyboard target changed")
        pair = (NativeInput * 2)()
        for index in (0, 1):
            pair[index].kind = 1
            payload = Key(code, 0, 2 * index, 0, 0)
            ct.memmove(ct.byref(pair[index].mouse), ct.byref(payload), ct.sizeof(Key))
        accepted = user.SendInput(2, pair, ct.sizeof(NativeInput))
        if accepted == 1 and focus() == target:
            user.SendInput(1, ct.byref(pair[1]), ct.sizeof(NativeInput))
        require(accepted == 2, "incomplete key pair")
        receipt["keyPairs"] += 1
        time.sleep(0.08)

    try:
        data = snapshot(False)
        require(data["clicks"] == 0 and data["keys"] == 0, "unexpected prior input")
        rect = wt.RECT()
        require(user.GetClientRect(hwnd, ct.byref(rect)), "missing client area")
        point = wt.POINT(round(rect.right * data["x"] / data["w"]),
                         round(rect.bottom * data["y"] / data["h"]))
        require(user.ClientToScreen(hwnd, ct.byref(point)) and user.GetCursorPos(ct.byref(old)),
                "no cursor position")

        def still_owned():
            hit = user.WindowFromPoint(point)
            return owner() and hit and (hit == hwnd or user.IsChild(hwnd, hit))

        require(still_owned() and user.SetCursorPos(point.x, point.y), "covered QA target")
        moved = True
        time.sleep(0.08)
        actual = wt.POINT()
        require(user.GetCursorPos(ct.byref(actual)) and (actual.x, actual.y) == (point.x, point.y)
                and still_owned(), "cursor moved")
        send_pointer_pair(user, still_owned, receipt)
        time.sleep(0.12)
        wait_for(lambda d: d["clicks"] == 1, "no trusted click")
        target = focus()
        original = layout(target)
        require(original, "missing existing input language")
        select(target, available[0x409])
        key(ord("X"))
        wait_for(lambda d: d["color"] == [216, 150, 69, 255], "CEF did not paint exactly x")
        receipt["latin"] = True
        select(target, available[0x804])
        time.sleep(0.3)
        snapshot()
        for letter in "NIHAO":
            key(ord(letter), composing=True)
        time.sleep(0.2)
        key(32, composing=True)
        receipt["committed"] = wait_for(
            lambda d: d["started"] == d["committed"] == 1 and d["correct"]
            and d["updates"] > 0 and d["ends"] == 1 and d["keys"] == 7
            and d["trustedUpdate"] and d["trustedInput"]
            and d["color"] == [109, 228, 171, 255], "no exact x + Chinese result in CEF")
        select(target, available[0x409])
        for _ in range(3):
            key(8)
        wait_for(lambda d: d["color"] == [21, 57, 83, 255], "note marker did not clear")
        receipt["passed"] = True
    finally:
        try:
            if original and user.GetForegroundWindow() == hwnd:
                select(target, original)
                receipt["layoutRestored"] = layout(target) == original
        finally:
            actual = wt.POINT()
            if moved and user.GetCursorPos(ct.byref(actual)) and (actual.x, actual.y) == (point.x, point.y):
                user.SetCursorPos(old.x, old.y)
            with (Path(ctx.case_dir) / "cef-windows-os-input.json").open("x", encoding="utf8") as stream:
                json.dump(receipt, stream, indent=2)
