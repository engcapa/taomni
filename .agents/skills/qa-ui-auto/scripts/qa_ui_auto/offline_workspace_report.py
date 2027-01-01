"""Case-specific workspace probe with an independent loopback request log."""
from __future__ import annotations

import hashlib
from http.client import HTTPConnection
import io
import json
from pathlib import Path
import re

from .steps import StepError

PHASES = {
    "TC-BV2-005": ("workspace", "before-save", "after-save"),
    "TC-BV2-TRANSFER-001": ("detached",),
    "TC-FILE-OPEN-005": ("explorer", "refreshed", "reopened"),
    "TC-BROWSER-070": ("explorer", "refreshed"),
    "TC-BROWSER-071": ("explorer", "cancelled", "reopened"),
}
COLORS = ((12, 34, 56), (227, 107, 66), (93, 53, 177))
CONTROL = "offline-control"


def _port(origin: str) -> int:
    match = re.fullmatch(r"http://127\.0\.0\.1:([1-9][0-9]{3,4})", origin)
    if not match or not 1024 <= int(match[1]) <= 65535:
        raise StepError("expected the dedicated loopback fixture")
    return int(match[1])


def report_assets(origin: str) -> dict[str, bytes]:
    from PIL import Image
    from .fixtures.file_open_files import HTML
    from .html_asset_observation import asset_files
    _port(origin)
    # The old report used its own script to read the CSS color and one-pixel
    # PNG width. Stretch the same size PNG and paint the actual CSS currentColor
    # so the parent can verify the pixels without running author code.
    png = io.BytesIO()
    Image.new("RGB", (1, 1), COLORS[1]).save(png, format="PNG")
    probes = (
        '<img id="vector" src="assets/block.svg">'
        f'<img src="{origin}/offline-image" alt="">'
        '<script>document.body.replaceChildren()</script>'
    )
    content = HTML.replace("https://example.invalid/file-open-blocked", origin + "/offline-fetch")
    content = content.replace("</body>", probes + "</body>")
    styles = (
        'body{margin-top:72px}'
        '#resource,#pixel,#vector{position:fixed;top:0;width:64px;height:64px}'
        '#resource{left:0;color:rgb(12,34,56);background:currentColor;font-size:0}'
        '#pixel{left:64px}#vector{left:128px}'
        f'h1{{background-image:url("{origin}/offline-background")}}'
    )
    return {"report.html": content.encode(), "assets/local.css": styles.encode(),
            "assets/pixel.png": png.getvalue(), "assets/block.svg": asset_files()["assets/block.svg"]}


def prepare(ctx, files: dict[str, bytes]) -> None:
    site = ctx.browser_site_servers
    origin = site.origin
    port = _port(origin)
    if site.origin_port != port or site.origin_host != "127.0.0.1":
        raise StepError("workspace report fixture is not owned by this case")
    # Hit the actual server before loading the report. A missing or stale
    # negative result alone must not count as proof of refused requests.
    control = HTTPConnection("127.0.0.1", port, timeout=3)
    try:
        control.request("GET", "/a?" + CONTROL)
        response = control.getresponse()
        if response.status != 200 or not response.read():
            raise StepError("workspace loopback control failed")
    finally:
        control.close()
    files.update(report_assets(origin))


def verify_report(folder: Path, manifest: dict, mode: str, phase: str) -> None:
    site = json.loads((folder / "browser-site-fixture.json").read_text("utf8"))
    log = folder / "browser-site.jsonl"
    if (phase not in PHASES.get(folder.name, ()) or site.get("mode") != mode
            or site.get("schema") != "qa.browser-site.v2"
            or Path(site["serverLog"]).resolve() != log.resolve()
            or not all(manifest["files"].get(name) == hashlib.sha256(data).hexdigest()
                       for name, data in report_assets(site["origin"]).items())):
        raise StepError("workspace probe or file digest mismatch")


def verify_requests(folder: Path) -> dict:
    records = [json.loads(line) for line in (folder / "browser-site.jsonl").read_text("utf8").splitlines()]
    requests = [item for item in records if item.get("event") == "request"]
    if len(requests) != 1 or not all(requests[0].get(key) == value for key, value in {
        "role": "origin", "method": "GET", "path": "/a", "query": CONTROL, "status": 200,
    }.items()):
        raise StepError("expected the loopback control only, with no preview or proxy request")
    return {"controlRequests": 1, "previewRequests": 0}
