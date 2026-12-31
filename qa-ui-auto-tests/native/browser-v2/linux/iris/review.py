"""Offline cross-check of the fixed blank receipts, never the ordinary Linux gate."""
from __future__ import annotations

from collections import Counter
import hashlib
import json
from pathlib import Path
import subprocess
import sys

import matrix
sys.path.insert(0, str(matrix.ROOT / "owner"))
import broker_scope
import fixed_zygote
import linux_graphics
import sandbox_observer as sandbox
import service_view
import zygote_scope
from sandbox_observer import require

WHITE = hashlib.sha256(b"\xff" * 1_600_000).hexdigest()
PROFILES = {"x11": {"Xvfb"}, "xwayland": {"Xvfb", "weston", "Xwayland"}, "wayland": {"Xvfb", "weston"}}
TAIL = ["view-size 800 500", "blank", "paint 832 500", "heartbeat", "paint 800 500", "heartbeat",
        "paint 832 500", "heartbeat", "closed", "shutdown"]
START = ["launch gpu", "launch network", "launch zygote", "launch storage", "created", "loaded-blank",
         "launch renderer", "launch renderer", "launch renderer"]


def signed_tree(proof):
    payload = (proof / "manifest.json").read_bytes()
    subprocess.run(["/usr/bin/openssl", "dgst", "-sha256", "-verify", proof / "public.pem",
                    "-signature", proof / "tree.sig"], input=payload, stdout=subprocess.DEVNULL, check=True)
    require(json.loads(payload)["libcef.so"][-1] == matrix.LIBCEF, "wrong libcef")
    return hashlib.sha256(payload).hexdigest()


def work(points):
    require(len(points) == 4, "missing first frame")
    for first, second in zip(points, points[1:]):
        require(second.continues(first) and first.engine_ns < second.engine_ns and first.driver == "i915"
                and first.render_minor == 128, "wrong device or no work on repaint")
    return linux_graphics.measured_work(points[1:])


def review(report, mode, index, source, tree):
    matrix.check(report)
    require(report["source"] == source and report["treeSha256"] == tree
            and report["version"] == matrix.hosted_blank.VERSION and report["mode"] == mode
            and report["attempt"] == index and report["diagnosticPassed"] is True
            and report["adapter"] == "8086:1912" and report["node"] == str(matrix.NODE)
            and report["ozone"] == "headless", "incorrect diagnostic scope")
    events = report["events"]
    require(events[0] == "bootstrap " + report["version"] and events[-len(TAIL):] == TAIL
            and Counter(events[1:-len(TAIL)]) == Counter(START)
            and events.index("created") < events.index("loaded-blank"), "incomplete events")
    frame, seat = report["nativeFrame"], report["seat"]
    display = "GdkWaylandDisplay" if mode == "wayland" else "GdkX11Display"
    require(frame["display"] == display and frame["backend"] == seat["backend"] == mode
            and set(seat["peers"]) == PROFILES[mode] and frame["mapped"] is True
            and frame["afterPaint"] >= 0 and (frame["width"], frame["height"]) == (800, 500)
            and report["whitePixels"] == 400000 and frame["sha256"] == WHITE, "wrong frame or display")
    before = report["before"]
    floor = report["baselineFilters"]
    browser, = [r for r in before["roles"] if r["role"] == "browser"]
    pid = browser["pid"]
    original = fixed_zygote.generation(zygote_scope.family(before, pid, floor))
    points = []
    for sample in [before, *report["samples"]]:
        rows = sample["roles"]
        after = sample is not before
        require(len(rows) == sample["processCount"] == 13 and not sample["gaps"]
                and fixed_zygote.generation(rows) == fixed_zygote.generation(before["roles"])
                and sample["systemFiles"] == before["systemFiles"] and sample["driverImages"] == before["driverImages"]
                and sample["blockers"] == sandbox.blockers(rows, {"filters": floor}, "direct", retired=after),
                "changed tree or lost veto")
        if after:
            fixed_zygote.retired(sample, pid, floor, original)
        identities = set()
        for role in broker_scope.SERVICES:
            guard, inner = service_view.chain(rows, role, pid, floor, hardware=True)
            service, broker = broker_scope.pair(rows, role, pid, floor, guarded=True, hardware=True)
            service_view.clean(broker, floor)
            require(service is inner and min(broker["filters"], inner["filters"]) >= floor + 2,
                    "missing service isolation")
            identities.update((guard["pid"], broker["pid"]))
        require(identities == {row["pid"] for row in rows if row["role"] == "unknown"},
                "unaccounted raw roles")
        gpu, = [row for row in rows if row["role"] == "gpu-process"]
        point = linux_graphics.Graphics(**sample["drm"])
        require((point.pid, point.start) == (gpu["pid"], gpu["start"])
                and sample["gpuCpu"] == before["gpuCpu"] and type(sample["gpuCpu"]) is int, "wrong DRM owner")
        points.append(point)
    delta = work(points)
    require(delta == report["engineDeltaNs"], "incorrect render delta")
    return dict(mode=mode, attempt=index, browserStart=browser["start"], client=points[0].client,
                serverStart=seat["peers"]["Xvfb"]["start"], countersNs=[p.engine_ns for p in points],
                measuredNs=delta, elapsedMs=report["elapsedMs"], ordinaryVeto=report["samples"][-1]["blockers"])


def audit(folder, proof, source):
    tree = signed_tree(proof)
    items = []
    for mode in matrix.MODES:
        for index in (1, 2, 3):
            path = folder / f"{mode}-{index}.json"
            data = path.read_bytes()
            result = review(json.loads(data), mode, index, source, tree)
            result["receiptSha256"] = hashlib.sha256(data).hexdigest()
            items.append(result)
    require(all(len({i[key] for i in items}) == 9 for key in ("browserStart", "client", "serverStart")),
            "reused browser, GPU client or display")
    return dict(source=source, version=matrix.hosted_blank.VERSION, treeSha256=tree, runs=items,
                releaseEligible=False, documentReleased=False)


if __name__ == "__main__":
    print(json.dumps(audit(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3]), indent=2))
