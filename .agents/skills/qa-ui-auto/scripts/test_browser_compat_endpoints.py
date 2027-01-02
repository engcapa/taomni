"""Kernel delivery, endpoint ownership and loss must agree with the live census."""
from __future__ import annotations

import copy
import json
import unittest

from qa_ui_auto.fixtures.browser_compat import windows_trace as trace
from qa_ui_auto.steps import StepError


def row():
    summary = [1, 1, 1, 1, 4, 1, 0, 3, 10, 10, 0, 3, 6, 10, 1, 1, 0, 0, 1]
    counts = [5, 3, 1, 8, 2, 0, 0, 0, 0, 0, 0, 0, 3, 6, 10, 2048] + [0] * len(trace.REJECTIONS)
    return ("summary " + " ".join(map(str, summary)) + "\nowner 55 116444737000000000 1 " +
            " ".join(map(str, counts)) + "\n").encode()


class TraceTest(unittest.TestCase):
    def test_tcp_broker_does_not_imply_a_network_send(self):
        raw, parents, known = handoff()
        proof = trace.parse(raw, known, parents)
        self.assertEqual(proof["brokerStages"]["linked"], 1)
        link, = proof["links"]
        self.assertEqual(link["owner"], proof["peers"][0]["owner"])
        self.assertNotEqual(link["owner"], link["service"])
        self.assertNotIn("116444737", json.dumps(proof))
        with self.assertRaisesRegex(StepError, "Missing kernel sends"):
            trace.verify(proof, 3)
        for parent in ({}, {77: (55, 101)}, {77: (56, 100)}):
            with self.assertRaises(StepError):
                trace.parse(raw, known, parent)
        for target in ((100, "network"), (101, "renderer"), (101, "browser")):
            with self.assertRaises(StepError):
                trace.parse(raw, {**known, 77: target}, parents)
        self.assertEqual(trace.rejected(raw, {})["brokerStages"]["linked"], 1)

    def test_reject_inconsistent_broker_records(self):
        raw, parents, known = handoff()
        content, stage, link, _ = raw.rsplit(b"\n", 3)
        for bad in (stage + b"\n" + stage + b"\n" + link, stage, link, link + b"\n" + stage,
                    stage + b"\n" + link + b"\n" + link, stage + b"\nunknown"):
            with self.assertRaises(StepError):
                trace.parse(content + b"\n" + bad, known, parents)
        for i, number in enumerate((56, 0, 78, 0, 3, 2, 1, 2049), 1):
            fields = link.split()
            fields[i] = str(number).encode()
            with self.assertRaises(StepError):
                trace.parse(raw.replace(link, b" ".join(fields)), known, parents)

    def test_nine_unknown_network_events_always_veto_an_otherwise_valid_route(self):
        raw, parents, known = handoff()
        # Reproduce the 033 failure: one extra connect, six sends, two UDP.
        summary, browser, remaining = raw.split(b"\n", 2)
        totals = list(map(int, summary.split()[1:]))
        for key, n in dict(connects=1, sends=6, datagrams=2, udpMessages=2, matched=2).items():
            totals[trace.SUMMARY.index(key)] += n
        summary = b"summary " + b" ".join(str(n).encode() for n in totals)
        owner = dict(connects=1, sends=6, datagrams=2, unknown=9, bytes=2550, unknownTcp443=7, unknownPort53=2)
        service = b"owner 77 116444737010000000 1 " + b" ".join(
            str(owner.get(k, 0)).encode() for k in trace.METRICS)
        proof = trace.parse(b"\n".join((summary, browser, service, remaining)), known, parents)
        self.assertEqual(proof["peers"][1]["unknown"], 9)
        for number in (2, 3, 4, 33, 34, 35):
            with self.assertRaisesRegex(StepError, "Unattributed"):
                trace.verify(proof, number)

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


def handoff():
    counts = {key: 1 for key in trace.BROKER_STAGES}
    counts.update(kernelPaths=2, duplicates=0, stale=0, overflow=0, postUnsupported=0, postV0=0, postV1=0,
                  noConnectionId=0, outOfOrder=0, postAfterSend=0, lateSend=0)
    stages = "broker-stages " + " ".join(str(counts[k]) for k in trace.BROKER_STAGES)
    link = "broker 55 116444737000000000 77 116444737010000000 1 0 0 123"
    raw = row().replace(b"000000 1 ", b"000000 0 ") + f"{stages}\n{link}\n".encode()
    return raw, {77: (55, 100)}, {55: (100, "browser"), 77: (101, "network")}


if __name__ == "__main__":
    unittest.main()
