"""Bind two real GL draws to the CEF surface, supervised GPU and clean exit."""
from __future__ import annotations

import json
from pathlib import Path
import platform

from . import monitor, posix_metrics, recovery
from .desktop import painted
from .desktop_input import Input
from .package import check

INK = (((25, 120, 193), (233, 137, 42)), ((191, 57, 104), (33, 149, 116)))
ADAPTERS = {"Windows": {"d3d11", "warp", "virtual"}, "Darwin": {"metal", "virtual"},
            "Linux": {"egl", "virtual"}}
PAGE_FAILURES = {"bridge", "receipt", "ready", "scroll", "repaint"} | {
    f"{step}-{version}" for version in (1, 2)
    for step in ("context", "program", "vertex", "fragment", "link", "buffer", "draw", "adapter", "readback")
}
HOST_FAILURES = {"page", "pixel-proof", "paint", "visible-pixels", "evidence", "supervision"}
PIXELS = """
const canvas = [...document.querySelectorAll("[data-testid=bv2-surface] canvas")]
  .find(c => c.getClientRects().length);
if (!canvas || canvas.width < 296 || canvas.height < 206) return null;
const ctx=canvas.getContext("2d");
return [84,232].map(x=>[...ctx.getImageData(x,142,1,1).data]);
"""


def plan(number):
    check(number == 20, "Unexpected graphics case")
    return ("graphics-ready", "!graphics-scroll", "graphics-repainted", "before-close", "closed", "receipts", "stopped")


def failure_marker(lab, route, name):
    # The browser reports one stage, never a renderer string or exception.
    # The lab still records the original "failed" marker for every stage.
    check(lab.case.number == 20 and lab.paths == {"graphics"} and route == "direct"
          and lab.count("graphics", "direct") == 1 and not lab.seen("graphics", "failed")
          and name in PAGE_FAILURES and lab.seen("graphics", "bridge-absent") == int(name != "bridge"),
          "Unrecognized or replayed graphics failure")
    if not lab.case.graphics_fault:
        lab.case.graphics_fault = name


def pixel(value, expected, tolerance):
    return (isinstance(value, list) and len(value) == 4 and value[3] == 255
            and all(type(v) is int and 0 <= v <= 255 for v in value)
            and all(abs(a-b) <= tolerance for a, b in zip(value[:3], expected)))


def verify(data, turn, system):
    check(turn in (0, 1) and type(data) is list and len(data) == 2, "Missing both WebGL results")
    for idx, row in enumerate(data):
        check(type(row) is dict and set(row) == {"version", "adapter", "center", "corner"}
              and type(row["version"]) is int and row["version"] == idx + 1
              and isinstance(row["adapter"], str) and row["adapter"] in ADAPTERS[system]
              and pixel(row["center"], INK[turn][idx], 2)
              and pixel(row["corner"], (32, 64, 96), 2),
              "Missing compatible WebGL adapter, shader draw or readPixels evidence")
    check(data[0]["adapter"] == data[1]["adapter"], "WebGL1 and WebGL2 selected different adapters")
    return data[0]["adapter"]


def prepare(case):
    from aiohttp import web
    from .lab import Lab
    check(case.package.record.get("stockDesktop") is True, "Expected the stock signed desktop browser")
    lab = Lab(case, secure=False, paths=("graphics",))
    Input(case)
    case.proofs = []
    case.graphics_fault = None

    async def serve(request, route):
        check(not request.query and route == "direct", "Unexpected graphics route or query")
        if request.match_info["task"] == "graphics":
            check(request.method == "GET" and lab.count("graphics") == 1, "Unexpected graphics page visit")
            return web.Response(text=Path(__file__).with_name("graphics.html").read_text(encoding="utf-8"),
                                content_type="text/html", headers={"Cache-Control": "no-store"})
        check(request.method == "POST" and 0 < (request.content_length or 0) <= 512, "Unexpected GL receipt")
        try:
            data = json.loads(await request.read())
            adapter = verify(data, len(case.proofs), platform.system())
            check(not case.proofs or case.proofs[0]["adapter"] == adapter, "Adapter changed during repaint")
        except Exception:
            case.graphics_fault = "pixel-proof"
            raise
        case.proofs.append({"adapter": adapter, "layers": data})
        return web.Response(status=204)

    lab.extensions.update(graphics=serve, pixels=serve)


def pixels(ctx, turn):
    rows = ctx.session.execute(PIXELS)
    return rows and len(rows) == 2 and all(pixel(row, rgb, 15) for row, rgb in zip(rows, INK[turn]))


def gpu_processes(tree):
    found = []
    for proc in tree.children:
        if not monitor.alive(proc):
            continue
        args = posix_metrics.arguments(proc) if monitor.LINUX else proc.cmdline()
        if monitor.classify(args) == "gpu":
            found.append((monitor.process_key(proc), args))
    return found


def failure_backend(case):
    # One synchronous owner check after failure. This diagnostic cannot
    # replace either successful GPU observation or establish acceleration.
    tree = monitor.census(case.package)
    found = gpu_processes(tree) if tree else []
    if len(found) != 1:
        return "unverified"
    _, args = found[0]
    gl = [arg for arg in args if arg.startswith("--use-gl")]
    angle = [arg for arg in args if arg.startswith("--use-angle")]
    if gl == ["--use-gl=disabled"] and not angle:
        return "disabled"
    if gl == ["--use-gl=angle"] and len(angle) == 1:
        return {"--use-angle=gl-egl": "egl", "--use-angle=metal": "metal",
                "--use-angle=d3d11": "d3d11", "--use-angle=d3d11-warp-webgl": "warp"}.get(angle[0], "other")
    return "other"


def gpu(tree, adapter=None):
    found = gpu_processes(tree)
    check(len(found) == 1, "Expected one independently observed GPU process")
    key, args = found[0]
    system = platform.system()
    expected = {"Linux": "gl-egl", "Windows": "d3d11", "Darwin": "metal"}[system]
    if system == "Windows" and "--use-angle=d3d11-warp-webgl" in args:
        check(adapter == "warp" and not any(arg.startswith(("--disable-d3d11-warp",
              "--disable-software-rasterizer")) for arg in args),
              "The system WARP selection disagrees with WebGL evidence")
        expected = "d3d11-warp-webgl"
    check([s for s in args if s.startswith("--use-angle")] == ["--use-angle=" + expected]
          and [s for s in args if s.startswith("--use-gl")] == ["--use-gl=angle"]
          and not any(arg.startswith(("--disable-gpu", "--ignore-gpu-blocklist", "--ignore-gpu-blacklist",
                                      "--use-gpu-in-tests", "--enable-unsafe-swiftshader", "--no-sandbox",
                                      "--disable-webgl", "--disable-3d-apis")) for arg in args),
          "Unapproved GPU process, ANGLE selector or graphics override")
    return key


def report(case, ctx, turn):
    lab = case.lab
    def ready():
        lab.healthy()
        check(not lab.seen("graphics", "failed"), "The browser failed the real WebGL shader or device check")
        return lab.seen("graphics", "scrolled" if turn else "ready")
    case.graphics_check = "page"
    monitor.until(ready, "Missing graphical task acknowledgement", 24)
    case.graphics_check = "paint"
    page = painted(case, ctx, "graphics")
    case.graphics_check = "visible-pixels"
    monitor.until(lambda: pixels(ctx, turn), "The application canvas lacks the two actual WebGL layers", 6)
    case.graphics_check = "evidence"
    check(len(case.proofs) == turn+1 and lab.count("pixels", "direct") == turn+1
          and lab.seen("graphics", "ready") == lab.seen("graphics", "bridge-absent") == 1
          and lab.seen("graphics", "scrolled") == turn, "Repeated or missing graphical evidence")
    adapter = case.proofs[turn]["adapter"]
    case.graphics_check = "supervision"
    if turn:
        tree = monitor.sample(case.package)
        check(tree.roots == case.active.roots and tree.host == case.active.host and gpu(tree, adapter) == case.gpu
              and page["mount"] == case.opening["mount"] and page["document"] == case.opening["document"]
              and page["frame"] > case.opening["frame"], "The browser replaced its GPU, page or session on scroll")
    else:
        recovery.capture(case, ctx)
        tree = case.active
        case.gpu = gpu(tree, adapter)
        case.opening = page
    return {"page": page, "tree": tree.proof(), "gpu": monitor.redact(case.gpu),
            "draw": case.proofs[turn], "visiblePixels": True, "hardwareQualification": False}


def run(case, ctx, phase):
    if phase in ("graphics-ready", "graphics-repainted"):
        try:
            return report(case, ctx, int(phase == "graphics-repainted"))
        except Exception:
            stage = case.graphics_fault or case.graphics_check
            try:
                backend = failure_backend(case)
            except Exception:
                # The original failure must survive an unavailable OS sample.
                backend = "unverified"
            case.record("graphics-failure", {
                "draw": "initial" if phase == "graphics-ready" else "repaint",
                "stage": stage if stage in PAGE_FAILURES | HOST_FAILURES else "unverified",
                "gpuSelection": backend,
            })
            raise
    if phase == "graphics-scroll":
        case.input.page(ctx, 148, 174, 5)
        return {"nativeWheel": True}
    if phase == "before-close":
        return recovery.closing(case)
    if phase == "closed":
        return recovery.released(case, ctx)
    if phase == "receipts":
        return recovery.receipts(case, ctx)
    check(phase == "stopped" and len(case.proofs) == 2 and not case.lab.seen("graphics", "failed"),
          "Missing successful GL lifecycle")
    return recovery.stopped(case)
