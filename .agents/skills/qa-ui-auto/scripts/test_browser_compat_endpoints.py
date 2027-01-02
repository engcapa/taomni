"""Kernel delivery, endpoint ownership and loss must agree with the live census."""
from __future__ import annotations

import copy
import unittest

from qa_ui_auto.fixtures.browser_compat import windows_trace as trace
from qa_ui_auto.steps import StepError


def row():
    summary = [1, 1, 1, 1, 4, 1, 0, 3, 10, 10, 0, 3, 6, 10, 1, 1, 0, 0, 1]
    counts = [5, 3, 1, 8, 2, 0, 0, 0, 0, 0, 0, 0, 3, 6, 10, 2048] + [0] * len(trace.REJECTIONS)
    return ("summary " + " ".join(map(str, summary)) + "\nowner 55 116444737000000000 1 " +
            " ".join(map(str, counts)) + "\n").encode()


class TraceTest(unittest.TestCase):
    def test_kernel_emitter_requires_exact_process_lifetime_and_service(self):
        for mapping in ({}, {55: (99, "network")}, {55: (100, "renderer")}, {55: (100, "browser")}):
            with self.assertRaises(StepError):
                trace.parse(row(), mapping)
        proof = trace.parse(row(), {55: (100, "network")})
        self.assertNotIn("pid", proof["peers"][0])
        trace.verify(proof, 3)
        for key in trace.SUMMARY:
            if key in {"dns", "processes", "services"}:
                continue
            mismatch = copy.deepcopy(proof)
            mismatch["summary"][key] += 1
            with self.assertRaises(StepError, msg=key):
                trace.verify(mismatch, 3)
        for key in ("h3v6", "unknown", "turn", "sends", "origin6", *trace.REJECTIONS):
            mismatch = copy.deepcopy(proof)
            mismatch["peers"][0][key] += 1
            with self.assertRaises(StepError, msg=key):
                trace.verify(mismatch, 3)

    def test_three_network_scenarios_need_independent_endpoint_evidence(self):
        proof = trace.parse(row(), {55: (100, "network")})
        for number in (2, 4):
            with self.assertRaises(StepError):
                trace.verify(proof, number)
        peer = proof["peers"][0]
        peer.update(h3=0, h3v6=0, stun=2, turn=4, rtc=4)
        trace.verify(proof, 4)
        peer.update(stun=0, turn=0, rtc=0, datagrams=0)
        proof["summary"].update(datagrams=0, udpMessages=0, matched=0)
        trace.verify(proof, 2)


if __name__ == "__main__":
    unittest.main()
