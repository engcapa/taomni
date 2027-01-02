"""Foreground-only input for synthetic documents and trusted application windows."""
from __future__ import annotations

from dataclasses import dataclass
import importlib
import io
import os
import platform
import subprocess
import time

from ...steps import StepError
from .monitor import alive, discover, until
from .package import check

MAC = platform.system() == "Darwin"
CTRL = "Meta" if MAC else "Control"
DEVTOOLS = "Meta+Alt+i" if MAC else "Control+Shift+i"
SOURCE = "Meta+Alt+u" if MAC else "Control+u"

INPUT = """
const e = document.querySelector("[data-testid=bv2-workbench] [data-testid=bv2-page-input]");
if (!e || !e.getClientRects().length) return null;
const canvas=e.parentNode.querySelector('canvas'), r=e.getBoundingClientRect();
const [w,h]=[canvas.width,canvas.height];
const x=r.x+r.width*X/w, y=r.y+r.height*Y/h;
if (!(x>=r.left && x<r.right && y>=r.top && y<r.bottom) || document.elementFromPoint(x,y)!==e)
  return null;
return {x,y,width:window.innerWidth,height:window.innerHeight,focused:document.activeElement===e,
  frame:Number(canvas.dataset.frame||0)};
"""
IME = """
const e=document.querySelector('[data-testid=bv2-workbench] [data-testid=bv2-page-input]');
if (!e || document.activeElement!==e) return null;
if (!e.bv3IME) {
  const watch=e.bv3IME={starts:0,updates:0,ends:0,exact:false,untrusted:0};
  for (const name of ['compositionstart','compositionend','compositionupdate']) {
    e.addEventListener(name, event=>{
      if (!event.isTrusted) { watch.untrusted++; return; }
      if (event.type==='compositionstart') watch.starts++;
      if (event.type==='compositionupdate' && event.data) watch.updates++;
      if (event.type==='compositionend') {
        watch.ends++; watch.exact=event.data==='你好';
      }
    },true);
  }
}
return {...e.bv3IME};
"""


def composition_receipt(ctx):
    # Neither diagnostics nor normal receipts may contain input text.
    state = ctx.session.execute(IME)
    if state is None:
        return None
    counters = ("starts", "updates", "ends", "untrusted")
    check(isinstance(state, dict) and type(state.get("exact")) is bool
          and all(type(state.get(k)) is int and state[k] >= 0 for k in counters),
          "Invalid host composition counters")
    return {k: state[k] for k in (*counters, "exact")}


@dataclass(frozen=True)
class Window:
    handle: int
    pid: int
    title: str


class Input:
    def __init__(self, case):
        check(os.getenv("TAOMNI_QA_BROWSER_OS_INPUT") == "1" and case.number in (*range(1, 12), *range(14, 27), 30, 33, 34, 35)
              and not os.getenv("TAOMNI_QA_BROWSER_PUBLIC"), "No isolated OS-input authorization")
        module = {"Windows": "windows", "Darwin": "macos", "Linux": "x11"}[platform.system()]
        if module == "x11" and os.getenv("GDK_BACKEND") == "wayland":
            module = "wayland"
        self.port = importlib.import_module(".input_" + module, __package__).Backend()
        case.stack.callback(self.port.close)
        self.case = case
        self.pinned = {}
        self.copied = ""
        self.operations = 0
        case.input = self

    def ensure(self, window, *, focused=True):
        owner = self.pinned[window.handle]
        check(owner.pid == window.pid and alive(owner) and
              any(wid == window.handle and pid == window.pid and title == window.title
                  for wid, pid, title in self.port.windows()), "Changed or replaced native input target")
        check(not focused or self.port.foreground() == window.handle, "Lost the intended foreground window")
        return True

    def select(self, owners, match, *, timeout=8, activate=True):
        def locate():
            current = {proc.pid: proc for proc in owners if alive(proc)}
            candidates = [Window(h, p, t) for h, p, t in self.port.windows() if p in current and match(t)]
            check(len(candidates) <= 1, "Ambiguous comparison window")
            if candidates:
                self.pinned[candidates[0].handle] = current[candidates[0].pid]
                return candidates[0]
        window = until(locate, "The exact owned native window is unavailable", timeout)
        if activate:
            self.focus(window)
        return window

    def desktop(self, ctx):
        pair = discover(self.case.package)
        check(pair, "Expected the verified browser host")
        title = ctx.session.execute("return document.title")
        check(title, "Missing the current desktop window title")
        return self.select([pair[0]], lambda candidate: title == candidate)

    def focus(self, window):
        self.ensure(window, focused=False)
        if self.port.foreground() != window.handle:
            self.port.activate(window)
            until(lambda: self.port.foreground() == window.handle, "Native activation refused", 3)
        self.ensure(window)

    def key(self, window, chord):
        self.ensure(window)
        self.port.key(chord.split("+"))
        self.operations += 1
        time.sleep(.095)

    def button(self, window, x, y, button=1):
        self.ensure(window)
        left, top, width, height = self.port.rect(window)
        check(0 <= x < width and 0 <= y < height, "Target outside the owning window")
        self.port.click(window, round(left+x), round(top+y), button)
        self.operations += 1
        time.sleep(.12)

    def page(self, ctx, x=90, y=71, button=1):
        check(isinstance(x, int) and isinstance(y, int), "Only integer lab points are supported")
        window = self.desktop(ctx)
        geometry = ctx.session.execute(INPUT.replace("*X/", f"*{x}/").replace("*Y/", f"*{y}/"))
        check(geometry and geometry["frame"] > 0, "The current live CEF frame does not own the point")
        left, top, width, height = self.port.rect(window)
        scale = width / geometry["width"]
        toolbar = height - geometry["height"] * scale
        check(.5 <= scale <= 4 and -2 <= toolbar <= 100,
              "Unsupported scale or unexpected shell decorations")
        self.button(window, geometry["x"] * scale, geometry["y"] * scale + toolbar, button)
        return window

    def link_hover(self, ctx):
        cursor = """
        const e = document.querySelector("[data-testid=bv2-workbench] [data-testid=bv2-page-input]");
        return e?.matches(":hover") && getComputedStyle(e).cursor;
        """
        # The plain area is an empty part of the colored banner. Deliver a
        # real mouse move without a button and observe the visible input.
        for x, y, shape in ((84, 131, "pointer"), (12, 175, "default"), (84, 131, "pointer")):
            self.page(ctx, x=x, y=y, button=None)
            until(lambda: ctx.session.execute(cursor) == shape, "Missing CEF link cursor transition", 4)

    def ime(self, ctx, task):
        lab = self.case.lab
        window = self.page(ctx)
        lab.wait(task, "focus")
        first = composition_receipt(ctx)
        check(first and not any(first.values()), "Not a fresh trusted IME target")

        def committed():
            observed = composition_receipt(ctx)
            check(observed and not observed["untrusted"] and observed["starts"] <= 1 and observed["ends"] <= 1,
                  "Lost IME focus or received unexpected composition events")
            return observed["ends"] == 1

        try:
            def send(chord):
                self.key(window, chord)
            if platform.system() == "Linux":
                self.port.ime(window, send, await_commit=lambda: until(committed, "Missing host IME commit", 4))
            else:
                self.port.ime(window, send)
            lab.wait(task, "typing", seconds=4)
            lab.wait(task, "exact", seconds=8)
            receipt = composition_receipt(ctx)
            check(receipt and receipt["starts"] == receipt["ends"] == 1 and receipt["exact"]
                  and receipt["updates"] > 0 and not receipt["untrusted"] and lab.seen(task, "exact") == 1,
                  "Missing a single trusted Chinese composition and exact browser text")
        except StepError as failure:
            try:
                counters = composition_receipt(ctx)
            except Exception:
                counters = None
            raise StepError(f"{failure} (host IME counters: {counters})") from failure
        return {"composition": receipt, "realPageValue": True}

    def capture(self, window):
        self.ensure(window)
        x, y, width, height = self.port.rect(window)
        check(50 < width <= 7680 and 35 < height <= 4600, "Abnormal window bounds")
        image = self.port.capture((x, y, x + width, y + height))
        self.ensure(window)
        return image

    def text(self, window, *, timeout=12, find=None):
        def recognize():
            data = io.BytesIO()
            image = self.capture(window).convert("RGB")
            # OCR returns raster pixels. AppKit pointer events and the
            # window bounds can be in points on a Retina display.
            _, _, width, height = self.port.rect(window)
            sx, sy = image.width / width, image.height / height
            check(.75 <= sx <= 4 and .75 <= sy <= 4 and abs(sx-sy) < .02,
                  "The capture no longer corresponds to this native window")
            image.resize((image.width * 2, image.height * 2)).save(data, format="PNG")
            result = subprocess.run(["tesseract", "stdin", "stdout", "-l", "eng", "--psm", "11", "tsv"],
                                    input=data.getvalue(), stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                    timeout=15, check=True, env={**os.environ, "OMP_THREAD_LIMIT": "1"})
            words = []
            for line in result.stdout.decode("utf-8", "replace").splitlines()[1:]:
                fields = line.split("\t", maxsplit=11)
                if len(fields) == 12 and fields[11].strip():
                    x, y, w, h = map(int, fields[6:10])
                    words.append((fields[11].casefold(), (x + w/2)/(2*sx), (y + h/2)/(2*sy)))
            if find:
                result = find(words)
                if not result:
                    return None
                return result
            return words
        return until(recognize, "Required visible native tool text or control not observed", timeout, .3)

    def click_label(self, window, label):
        def locate(words):
            hits = [(x, y) for word, x, y in words if word.strip(".,:[]{}<>") == label.casefold()]
            return min(hits, key=lambda hit: hit[1]) if hits else None
        point = self.text(window, find=locate)
        self.button(window, *point)

    def clipboard(self, needle):
        def copied():
            body = self.port.clipboard()
            if not body or body == self.copied:
                return None
            check(self.case.lab.token in body and len(body) < 256000, "Unknown clipboard owner")
            if needle not in body:
                return None
            return body
        body = until(copied, "The system clipboard did not receive the selected fixture source", 5)
        self.copied = body
        return body

    def clear(self):
        if self.copied and self.port.clipboard() == self.copied:
            self.port.clear()
        self.copied = ""
