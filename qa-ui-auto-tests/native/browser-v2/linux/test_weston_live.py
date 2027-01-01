"""A stable white surface is one input. It never overrules a sandbox refusal."""
from __future__ import annotations

import os
import socket
import sys
import unittest
from unittest.mock import patch

import weston_live as live
from control_channels import consistent
from test_weston import blank
from weston_evidence import check_observation


def records():
    report = blank()
    rows = report["weston"]["frames"]
    for row in rows:
        row["output"].update(status=0, x=2, y=100, window=297, sha256=live.WHITE,
                             difference=dict(row["difference"]))
    report["weston"]["outputBlank"] = True
    for i, sample in enumerate(report["samples"]):
        sample["ms"] = 250 + i * 150
    report.update(controlMs=1000, controlLimitMs=25000, timeline=[
        {"event": "accepted", "ms": 1}, {"event": "initialized", "ms": 55},
        {"event": "blank", "ms": 100}, {"event": "close-sent", "ms": 715},
        {"event": "stopped", "ms": 900}, {"event": "exited", "ms": 945}])
    return report


def packets(report):
    return [live.packet(row) for row in report["weston"]["frames"]]


def proven():
    report = records()
    report["seatProof"] = {"state": "observed", "originNs": 100000000, "checkedNs": 700000000,
                           **live.prove(packets(report), live.owner(report), 200000000, 700000000)}
    return report


class Proof(unittest.TestCase):
    def test_controller_and_reviewer_use_same_pre_shutdown_prefix(self):
        report = records()
        with (patch("weston_live.read_queue", return_value=packets(report)),
              patch("weston_live.time.monotonic_ns", return_value=700000000)):
            report["timeline"] = report["timeline"][:3]
            proof = live.observe(report, 100000000, None)
        report = proven()
        self.assertEqual(proof, report["seatProof"])
        rows = report["weston"]["frames"]
        rows.append(dict(rows[-1], seq=7, monotonicNs=800000000))
        self.assertIsNone(check_observation(report))
        report["fixtureReleased"] = True
        with self.assertRaises(ValueError):
            check_observation(report)

    def test_freshness_and_every_packet_are_required(self):
        samples = packets(records())
        for values, opened, checked in [
            (samples[:2], 10, 650000000),
            (samples, 400000000, 650000000),
            (samples, 10, 599999999),
            (samples, 10, 1100000001),
            (samples[:1] + samples, 10, 650000000),
            (samples * 86, 10, 650000000),
        ]:
            with self.assertRaises(ValueError):
                live.prove(values, (5, 44), opened, checked)
        for idx, changed in enumerate(("WB0", "8", "400000000", "6", "45", "7", "298", "1", "101", "refused")):
            fields = samples[1].split("/")
            fields[idx] = changed
            with self.subTest(idx=idx), self.assertRaises(ValueError):
                live.prove([samples[0], "/".join(fields), samples[2]], (5, 44), 10, 650000000)
        with self.assertRaises(ValueError):
            live.prove([samples[0].replace("/4/", "/04/"), *samples[1:]], (5, 44), 10, 650000000)

    def test_wrong_surface_or_output_is_not_blank(self):
        for key in ("sha256", "width", "outputs", "bufferHeight", "output"):
            report = records()
            row = report["weston"]["frames"][0]
            if key == "output":
                row[key]["sha256"] = "1" * 64
            else:
                row[key] = "2" * 64 if key == "sha256" else 2
            with self.subTest(key=key), self.assertRaises(ValueError):
                live.prove(packets(report), (5, 44), 10, 650000000)

    def test_missing_changed_or_late_proof_cannot_be_replayed(self):
        for delta in ({"originNs": True}, {"checkedNs": 600000000}, {"frames": 2},
                      {"checkedNs": 700000001}, {"originNs": 100000001},
                      {"checkedNs": 900000000}, {"fresh": 1}, {"last": 7},
                      {"sha256": "1" * 64}, {"approved": True}):
            report = proven()
            report["seatProof"].update(delta)
            with self.subTest(delta=delta), self.assertRaises(ValueError):
                check_observation(report)
        report = proven()
        del report["seatProof"]
        with self.assertRaises(ValueError):
            check_observation(report)

    def test_owner_time_and_sequence_are_independently_bound(self):
        for key, value in (("local", 4), ("pid", 777), ("object", 7), ("start", 45),
                           ("monotonicNs", 490000000), ("seq", 6)):
            report = proven()
            report["weston"]["frames"][1][key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                check_observation(report)
        for key in ("pid", "start", "imageKnown", "mappedExpectedCef"):
            report = proven()
            report["samples"][1]["roles"][0][key] = 0
            with self.subTest(key=key), self.assertRaises(ValueError):
                live.owner(report)

    def test_observer_fd_is_never_a_valid_browser_endpoint(self):
        row = {"role": "browser", "channelEnds": ["entry"], "channelsCloseOnExec": True,
               "inheritedControl": True, "inheritedInternal": False, "fdCount": 5}
        self.assertTrue(consistent(row, "direct"))
        row["channelEnds"].append("observer")
        self.assertFalse(consistent(row, "direct"))


@unittest.skipUnless(sys.platform == "linux", "Linux PID namespace credentials")
class Transport(unittest.TestCase):
    def test_channel_is_one_way_and_a_same_namespace_writer_is_refused(self):
        writer, reader = live.pair()
        with writer, reader:
            self.assertFalse(os.get_inheritable(writer.fileno()))
            self.assertFalse(os.get_inheritable(reader.fileno()))
            self.assertEqual(reader.getsockopt(socket.SOL_SOCKET, socket.SO_PASSCRED), 1)
            with self.assertRaises(BrokenPipeError):
                reader.send(b"unexpected")
            writer.send(packets(records())[0].encode("ascii"))
            with self.assertRaises(ValueError):
                live.read_queue(reader)
            report = records()
            report["timeline"] = report["timeline"][:3]
            self.assertEqual(live.observe(report, 1, reader), {"state": "unverified"})
            self.assertEqual(report, {**records(), "timeline": records()["timeline"][:3]})


if __name__ == "__main__":
    unittest.main()
