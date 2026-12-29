"""Check rendered CSS, PNG and SVG in the sandboxed, script-disabled preview.

Use only the host iframe rectangle and a screenshot of the QA WebView. Never
read the opaque document, evaluate its scripts or persist a capability URL.
"""
from __future__ import annotations

import hashlib
import io
import json
from pathlib import Path

from .deadline import budget_time as time
from . import offline_workspace_report as report
from .steps import StepError

CASE = "TC-BV2-OFFLINE-NAV-001"
COLORS = ((22, 105, 122), (227, 107, 66), (93, 53, 177))
GEOMETRY = """(() => {
  const frames = document.querySelectorAll('[data-testid="html-frame"]');
  const active = document.querySelectorAll('[data-testid="html-document-tab"][data-active="true"]');
  if (frames.length !== 1 || active.length !== 1 || !active[0].textContent.includes("asset-check.htm")) return null;
  const frame = frames[0];
  const doc = active[0];
  const generation = Number(doc.dataset.generation);
  if (!doc.dataset.tabId || !Number.isSafeInteger(generation) || generation < 1 ||
      doc.dataset.phase !== 'ready' || !frame.closest('[data-testid="html-preview"][data-loaded="true"]') ||
      frame.referrerPolicy !== 'no-referrer' || frame.contentDocument !== null) return null;
  const box = frame.getBoundingClientRect();
  if (frame.getAttribute("sandbox") !== "allow-scripts" || frame.offsetWidth < 192 || frame.offsetHeight < 64) return null;
  const centers = [32, 96, 160].map(left => [
    box.x + left * box.width / frame.offsetWidth, box.y + 32 * box.height / frame.offsetHeight
  ]);
  if (!centers.every(([x, y]) => document.elementFromPoint(x, y) === frame)) return null;
  return {width: innerWidth, height: innerHeight, centers, generation, owner: doc.dataset.tabId,
    opaque: true, detached: !!frame.closest('[data-testid="html-preview-window"]')};
})()"""


def asset_files() -> dict[str, bytes]:
    from PIL import Image
    png = io.BytesIO()
    Image.new("RGB", (64, 64), COLORS[1]).save(png, format="PNG")
    return {
        "asset-check.htm": (
            b'<!doctype html><meta charset="utf-8"><link rel="stylesheet" href="assets/blocks.css">'
            b'<body><div></div><img src="assets/block.png"><img src="assets/block.svg">'
            b'<script>document.body.replaceChildren()</script></body>'
        ),
        "assets/blocks.css": (b'body{margin:0;display:flex}div,img{width:64px;height:64px}'
                              b'div{background:#16697a}'),
        "assets/block.png": png.getvalue(),
        "assets/block.svg": (b'<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64">'
                             b'<rect width="64" height="64" fill="#5d35b1"/></svg>'),
    }


def matching_pixels(image, geometry: dict, colors=COLORS) -> list[int]:
    if not geometry or len(geometry.get("centers", [])) != 3:
        raise StepError("expected the three unobscured asset positions")
    if not geometry.get("width") or not geometry.get("height"):
        raise StepError("empty HTML viewport")
    rgb = image.convert("RGB")
    counts = []
    for (x, y), expected in zip(geometry["centers"], colors, strict=True):
        px = round(x * rgb.width / geometry["width"])
        py = round(y * rgb.height / geometry["height"])
        if not (5 <= px < rgb.width - 5 and 5 <= py < rgb.height - 5):
            raise StepError("local resource sample outside the WebView")
        counts.append(sum(
            max(abs(a - b) for a, b in zip(rgb.getpixel((col, row)), expected)) <= 2
            for row in range(py - 5, py + 6) for col in range(px - 5, px + 6)
        ))
    return counts


def fresh_frame(view, label, saved):
    if not view or view["detached"] != (label == "detached"):
        return False
    if label in ("after-save", "refreshed", "reopened", "cancelled"):
        if not saved or saved["detached"]:
            return False
        same_owner = view["owner"] == saved["owner"]
        if label == "cancelled":
            return same_owner and view["generation"] == saved["generation"]
        return same_owner == (label != "reopened") and view["generation"] > saved["generation"]
    return True


def observe(ctx, label, mode: str) -> str:
    if label not in ("open", "return") and not any(label in phases for phases in report.PHASES.values()):
        raise StepError("unknown local HTML observation phase")
    if getattr(ctx, "dry_run", False):
        return ""
    from PIL import Image
    folder = Path(ctx.case_dir)
    manifest = json.loads((folder / "file-open-fixture.json").read_text("utf8"))
    if manifest.get("mode") != mode or manifest.get("schema") != "qa.file-open-fixture.v1":
        raise StepError("missing current offline asset fixture")
    workspace = folder.name in report.PHASES
    if workspace:
        report.verify_report(folder, manifest, mode, label)
    elif (folder.name != CASE or label not in ("open", "return")
          or not all(manifest["files"].get(name) == hashlib.sha256(data).hexdigest()
                     for name, data in asset_files().items())):
        raise StepError("missing current offline asset fixture")
    script = GEOMETRY.replace("asset-check.htm", "report.html") if workspace else GEOMETRY
    colors = report.COLORS if workspace else COLORS
    saved = None
    if label in ("after-save", "refreshed", "reopened", "cancelled"):
        phases = report.PHASES[folder.name]
        prior = phases[phases.index(label) - 1]
        previous = json.loads((folder / f"html-assets-{prior}.json").read_text("utf8"))
        if (previous.get("passed") is not True or previous.get("phase") != prior
                or previous.get("mode") != mode or previous.get("previewRequests") != 0
                or previous.get("controlRequests") != 1):
            raise StepError("no matching earlier offline observation")
        saved = previous["viewport"]
    image = folder / f"html-assets-{label}.png"
    log = image.with_suffix(".json")
    if image.exists() or log.exists():
        raise StepError("reused local asset observation")

    def geometry():
        if mode == "browser":
            return ctx.page.evaluate(script)
        return ctx.session.execute("return " + script)

    deadline = time.monotonic() + 8
    observation = {"mode": mode, "phase": label, "passed": False}
    try:
        while time.monotonic() < deadline:
            before = geometry()
            if fresh_frame(before, label, saved):
                if mode == "browser":
                    ctx.page.screenshot(path=str(image), full_page=False)
                else:
                    ctx.session.screenshot(image)
                if geometry() == before:
                    with Image.open(image) as source:
                        hits = matching_pixels(source, before, colors)
                    observation.update(viewport=before, cssPngSvgPixels=hits)
                    if min(hits) >= 115:  # 95% of each interior 11 x 11 patch
                        if workspace:
                            time.sleep(0.25)
                            if geometry() != before:
                                continue
                            observation.update(report.verify_requests(folder))
                        observation["passed"] = True
                        return f"HTML CSS, PNG and SVG matched {hits} of 121 pixels"
            time.sleep(0.1)
        raise StepError(f"Missing rendered HTML assets: {observation}")
    finally:
        log.write_text(json.dumps(observation, indent=2), "utf8")
