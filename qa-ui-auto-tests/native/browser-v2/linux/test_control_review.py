"""Evidence reconciliation must reject gaps even if the last sample looks healthy."""
from __future__ import annotations

import copy
import hashlib
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from control_diagnostics import summarize
import launch_evidence
from control_clock import CONTROL_MS, HEARTBEAT_MS
from control_review import review, save_frames
from test_control import no_traffic, sample
from x11_surface import FRAME, png


def system_files():
    from mapped_system import GRAPHICS
    entries = {"ld-linux-x86-64.so.2": (1000, "a" * 64), "libc.so.6": (1000, "a" * 64), **GRAPHICS}
    return {name: {"major": 0, "minor": 82, "inode": index, "bytes": size, "sha256": sha}
            for index, (name, (size, sha)) in enumerate(entries.items(), 1)}


def complete(host=True):
    roles = [
        sample("browser", 41, 40 if host else 2),
        dict(sample("zygote", 45, 41), start=4041), dict(sample("zygote", 46, 45), start=4042),
        sample("gpu-process", 42, 41), sample("renderer", 43, 46), sample("network", 44, 41),
    ]
    if host:
        roles.insert(0, sample("supervisor", 40, 2))
    else:
        roles[0].update(inheritedControl=True, inheritedInternal=False, channelEnds=["entry"])
    events = ["accepted"] + (["engine"] if host else []) + [
        "initialized", "blank", "fixture-sent", "script", "pixels", "close-sent", "stopped", "exited",
    ]
    # Both layouts send the fixture at 400 ms, after sample three at 360 ms.
    timeline = [{"event": event, "ms": 100 * (i + int(not host and i >= 3))}
                for i, event in enumerate(events)]
    return {
        "controller": 2, "topology": "host" if host else "direct", "owner": 40 if host else 41,
        "events": events, "timeline": timeline,
        "pongs": 4, "heartbeatMs": [10.5, 45, 12, 25], "controlMs": 1200,
        "baseline": {"filters": 1, "capable": False, "noNewPrivileges": True,
                     "uidMatches": True, "gidMatches": True},
        "controlLimitMs": CONTROL_MS, "heartbeatLimitMs": HEARTBEAT_MS, "phase": "closed",
        "offlineProfile": {"readOnlyFiles": 2, "hosts": "files", "desktopModules": 0},
        "endProfile": {"readOnlyFiles": 2, "hosts": "files", "desktopModules": 0},
        "startTraffic": no_traffic(), "decisionTraffic": no_traffic(), "endTraffic": no_traffic(),
        "blankWindow": True, "onlyLoopback": True, "fixtureReleased": True, "exitCode": 0,
        "residueAfterCleanup": [], "residueBeforeCleanup": [], "forcedOwnerCleanup": False,
        "launchCounts": [launch_evidence.parse("pong/010101000000010000g") for _ in range(4)],
        "requestGuards": [True] * 4,
        "startupDiagnostics": {"stderr": summarize(b""), "cef": {"state": "absent"}},
        "finalDiagnostics": {"stderr": summarize(b""), "cef": {"state": "absent"}},
        "history": {"additionalSockets": 2 if host else 0, "blockers": [], "snapshots": 14,
                    "continuousObservation": False, "maxObservedGapMs": 125,
                    "processes": [{"pid": row["pid"], "start": row["start"], "parent": row["parent"],
                                   "firstMs": 105, "lastMs": 352, "lastSample": 14, "roleHint": row["role"],
                                   "childUsage": {"minorFaults": 0, "majorFaults": 0, "userTicks": 0, "systemTicks": 0},
                                   "serviceHint": row["serviceSandbox"]} for row in roles]},
        "samples": [{"roles": copy.deepcopy(roles), "ms": 310 + 25*i, "processCount": len(roles),
                     "systemFiles": system_files(),
                     "gaps": [], "blockers": []} for i in range(3)],
        "frames": {"blank": {"observed": True, "owner": 41, "marker": False, "xid": 71,
                             "x": 19, "y": 30, "bytes": 1200, "sha256": "b" * 64},
                   "fixture": {"observed": True, "owner": 41, "marker": True, "xid": 71,
                               "x": 19, "y": 30, "bytes": 1300, "sha256": "c" * 64}},
    }


class PinnedZygote(unittest.TestCase):
    def test_even_a_complete_simulation_cannot_authorize_this_sdk(self):
        from control import admit
        from test_control_admission import pending
        for host in (True, False):
            self.assertFalse(admit(pending(host)))
            self.assertIn("zygote:seccomp", review(complete(host)))


# Model a future independently attested zygote for unit tests of downstream
# decisions. Keep their existing positive controls and all refusal assertions.
# Never use this model in a live launch or in the pinned SDK regression above.
def model_zygote(test):
    return patch("sandbox_observer.ZYGOTE_FILTERS", ("qa-entry", "chromium"))(test)


@model_zygote
class Review(unittest.TestCase):
    def test_each_topology_reconciles(self):
        self.assertEqual(review(complete()), [])
        self.assertEqual(review(complete(False)), [])

    def test_violations_are_never_reclassified_as_successful_shutdown(self):
        for key, value in (
            ("controller", 1), ("owner", 41), ("onlyLoopback", False), ("controlMs", CONTROL_MS),
            ("pongs", 3), ("heartbeatMs", [10, 12, 3, HEARTBEAT_MS]), ("phase", "closing"),
            ("residueBeforeCleanup", [43]), ("residueAfterCleanup", [43]), ("exitCode", -9),
            ("forcedOwnerCleanup", True), ("failure", "heartbeat"), ("blankWindow", False),
            ("fixtureReleased", False), ("heartbeatLimitMs", 9999), ("controlLimitMs", 99999),
            ("events", []), ("timeline", []), ("samples", []), ("lateCommand", {"event": "close"}),
        ):
            with self.subTest(key=key):
                result = complete()
                result[key] = value
                self.assertTrue(review(result))

    def test_sample_order_and_history_are_bound_to_the_whole_run(self):
        for index in range(3):
            result = complete()
            row = result["samples"][index]
            row["roles"][-1]["serviceSandbox"] = "none"
            row["roles"][-1]["start"] += 1
            row["gaps"].append({"pid": 25})
            result["history"]["additionalSockets"] = 0
            result["history"]["processes"].append({"pid": 54, "start": 3244})
            result["timeline"][6]["ms"] = 1199
            self.assertTrue({"network:service-sandbox", "role-churn", "event-time", "second-channel",
                             "history-mismatch", "incomplete-observation"} <= set(review(result)))

    def test_saved_frames_are_exact_bounded_regular_files(self):
        with TemporaryDirectory() as tmp:
            directory = Path(tmp)
            output = directory / "out"
            output.mkdir()
            data = png(bytes(FRAME))
            name = directory / "blank.png"
            name.write_bytes(data)
            info = dict(observed=True, bytes=len(data), sha256=hashlib.sha256(data).hexdigest())
            result = dict(topology="host", frames={"blank": info})
            save_frames(result, directory, output)
            self.assertEqual((output / "host-blank.png").read_bytes(), data)
            name.write_bytes(data[:-1] + b"X")
            with self.assertRaisesRegex(ValueError, "frame changed"):
                save_frames(result, directory, output)
            name.unlink()
            name.symlink_to(output / "host-blank.png")
            with self.assertRaisesRegex(ValueError, "unexpected frame"):
                save_frames(result, directory, output)


if __name__ == "__main__":
    unittest.main()
