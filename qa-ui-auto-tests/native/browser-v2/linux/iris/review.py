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
import role_proof
import fixed_zygote
import linux_graphics
import sandbox_observer as sandbox
import zygote_scope
from sandbox_observer import require

WHITE = hashlib.sha256(b"\xff" * 1_600_000).hexdigest()
PROFILES = {"x11": {"Xvfb"}, "xwayland": {"Xvfb", "weston", "Xwayland"}, "wayland": {"Xvfb", "weston"}}
TAIL = ["view-size 800 500", "blank", "paint 832 500", "heartbeat", "paint 800 500", "heartbeat",
        "paint 832 500", "heartbeat", "closed", "shutdown"]
START = ["launch gpu", "launch network", "launch zygote", "launch storage", "created", "loaded-blank",
         "launch renderer", "launch renderer", "launch renderer", "paint-held"]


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
            and events.index("created") < events.index("loaded-blank") < events.index("paint-held"), "incomplete events")
    frame, seat = report["nativeFrame"], report["seat"]
    display = "GdkWaylandDisplay" if mode == "wayland" else "GdkX11Display"
    require(frame["display"] == display and frame["backend"] == seat["backend"] == mode
            and set(seat["peers"]) == PROFILES[mode] and frame["mapped"] is True
            and frame["afterPaint"] >= 0 and (frame["width"], frame["height"]) == (800, 500)
            and report["whitePixels"] == 400000 and frame["sha256"] == WHITE, "wrong frame or display")
    before = report["before"]
    role_proof.startup_tree(report, before["roles"])
    polls = report["rosterPolls"]
    require(len(polls) == 6 and all(type(n) is int and (9 if i == 0 else 3) <= n <= 40
                                   for i, n in enumerate(polls)), "missing readiness evidence")
    floor = report["baselineFilters"]
    browser, = [r for r in before["roles"] if r["role"] == "browser"]
    pid = browser["pid"]
    original = fixed_zygote.generation(zygote_scope.family(before, pid, floor))
    points = []
    for sample in [before, report["sealed"], report["firstPaint"], *report["samples"]]:
        rows = sample["roles"]
        after = sample is not before
        require(len(rows) == sample["processCount"] == 13 and not sample["gaps"]
                and fixed_zygote.generation(rows) == fixed_zygote.generation(before["roles"])
                and sample["systemFiles"] == before["systemFiles"] and sample["driverImages"] == before["driverImages"]
                and sample["blockers"] == sandbox.blockers(rows, {"filters": floor}, "direct", retired=after),
                "changed tree or lost veto")
        if after:
            fixed_zygote.retired(sample, pid, floor, original)
        require(role_proof.resolve(sample, pid, floor, not after) == sample["verifiedRoles"]
                == before["verifiedRoles"], "incomplete or changed role evidence")
        role_proof.mappings(sample, report["dispatch"])
        gpu, = [row for row in rows if row["role"] == "gpu-process"]
        point = linux_graphics.Graphics(**sample["drm"])
        require((point.pid, point.start) == (gpu["pid"], gpu["start"])
                and sorted(sample["localProc"]) == ["gpu-process", "network"], "wrong DRM owner")
        points.append(point)
    require(points[1].continues(points[0]) and points[2].continues(points[1]),
            "GPU changed before first frame")
    delta = work(points[2:])
    require(delta == report["engineDeltaNs"], "incorrect render delta")
    return dict(mode=mode, attempt=index, browserStart=browser["start"], client=points[0].client,
                serverStart=seat["peers"]["Xvfb"]["start"], countersNs=[p.engine_ns for p in points],
                firstFrameNs=report["firstFrameDeltaNs"], measuredNs=delta,
                elapsedMs=report["elapsedMs"], ordinaryVeto=report["samples"][-1]["blockers"])


def audit(folder, proof, source, pin, receipt_pin):
    require(matrix.transcript(folder) == receipt_pin, "unexpected QA batch")
    tree = signed_tree(proof)
    inputs = matrix.binding.verify(proof, pin, source, tree)
    ready = json.loads((folder / "preflight.json").read_bytes())
    require(ready == dict(profile="isolated", exit=0, singleThread=True, extraThreads=False, cefStarted=False),
            "rejected driver preflight")
    items = []
    for mode in matrix.MODES:
        for index in (1, 2, 3):
            path = folder / f"{mode}-{index}.json"
            data = path.read_bytes()
            record = json.loads(data)
            require(record["bindingSha256"] == pin and record["driver"] == inputs["driver"]
                    and record["preflight"] == ready and record["dispatch"] == inputs["dispatch"]
                    and record["before"]["driverImages"]["libLLVM.so.1"] == inputs["llvm"],
                    "signed driver mismatch")
            result = review(record, mode, index, source, tree)
            result["receiptSha256"] = hashlib.sha256(data).hexdigest()
            items.append(result)
    require(all(len({i[key] for i in items}) == 9 for key in ("browserStart", "client", "serverStart")),
            "reused browser, GPU client or display")
    require(matrix.transcript(folder) == receipt_pin, "changed QA batch")
    return dict(source=source, bindingSha256=pin, receiptSha256=receipt_pin, version=matrix.hosted_blank.VERSION,
                treeSha256=tree, runs=items,
                releaseEligible=False, documentReleased=False)


if __name__ == "__main__":
    print(json.dumps(audit(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3], sys.argv[4], sys.argv[5]), indent=2))
