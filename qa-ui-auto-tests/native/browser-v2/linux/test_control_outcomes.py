"""Loss monitoring must distinguish refusal, missing proof and controller exit."""
from __future__ import annotations

import os
import socket
import unittest

from control_channels import MAX_PACKET, ChannelReadTimeout, read_packet
from control_outcomes import receive, refused, write
from receipt_replay import check_disruption


class Outcomes(unittest.TestCase):
    def setUp(self):
        self.parent, self.child = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET)
        for channel in self.parent, self.child:
            self.addCleanup(channel.close)
            channel.setsockopt(socket.SOL_SOCKET, socket.SO_PASSCRED, 1)
        self.pid = os.getpid()

    def test_completed_startup_and_exit_are_separate_messages(self):
        proof = ["accepted", "engine", "initialized", "blank", "pong"]
        write(self.child, [9, proof])
        self.assertEqual(receive(self.parent, self.pid), (9, proof))
        self.parent.send(b"wait")
        self.assertEqual(read_packet(self.child, self.pid, 1), "wait")
        record = {"timeout": "heartbeat-deadline", "expiryMs": 3011.02739}
        write(self.child, [-9, record])
        self.assertEqual(receive(self.parent, self.pid), (-9, record))

    def test_preserve_stage_without_disclosing_payloads(self):
        for stage, error, category in [
            ("initialized", ValueError("channel-closed"), "channel-closed"),
            ("blank", ValueError("private filepath"), "protocol"),
            ("heartbeat", ChannelReadTimeout(), "read-timeout"),
            ("close", BrokenPipeError("private packet"), "broken-pipe"),
            ("exit", RuntimeError("detail"), "internal"),
        ]:
            refused(self.child, stage, error)
            with self.assertRaisesRegex(ValueError, f"^controller-{stage}-{category}$"):
                receive(self.parent, self.pid)

    def test_eof_without_a_report_is_not_an_empty_json_parse(self):
        self.child.close()
        with self.assertRaisesRegex(ValueError, "^channel-closed$"):
            receive(self.parent, self.pid)

    def test_reject_foreign_peer_even_for_a_valid_error(self):
        refused(self.child, "heartbeat", ValueError("control-deadline"))
        with self.assertRaisesRegex(ValueError, "^wrong-peer$"):
            receive(self.parent, self.pid + 1)

    def test_unrecognized_and_oversize_messages_fail_closed(self):
        for raw in [b"private", b"{}", b'["failed","private","reset"]',
                    b'["failed","blank","private"]', b'[true,[]]', b'[3,[],{}]']:
            self.child.send(raw)
            with self.assertRaisesRegex(ValueError, "^loss-report-format$"):
                receive(self.parent, self.pid)
        with self.assertRaisesRegex(ValueError, "^loss-report-size$"):
            write(self.child, [5, ["a" * MAX_PACKET]])

    def test_census_cannot_be_removed_retyped_or_promoted(self):
        observation = {"first": [4, 8], "exits": {"4": 128, "8": -9}, "remaining": []}
        raw = dict(action="blank-owner-loss", topology="host", scope="blank-and-heartbeat",
                   failure="controller-blank-channel-closed", failureObservation=observation)
        summary = dict(raw, passed=False, timeout=None, expiryMs=None, stoppedEntry=None,
                       stoppedClient=None, stoppedThreads=None, exitMs=None)
        check_disruption(summary, raw, False)
        for change in ({"first": []}, {"exits": {"4": 128.0, "8": -9}}, {"remaining": [4]}):
            with self.assertRaises(ValueError):
                check_disruption(dict(summary, failureObservation={**observation, **change}), raw, False)
        with self.assertRaises(ValueError):
            check_disruption(dict(summary, passed=True), raw, True)
