"""Kernel traffic evidence for the signed Linux blank and loss controls."""
import unittest

from control import admit
from control_review import review
import offline_traffic as traffic
from test_control import no_traffic
from test_control_admission import pending
from test_control_review import complete, model_zygote


HEADER = (b"Inter-|   Receive                                      |  Transmit\n"
          b" face |bytes packets errs drop fifo frame compressed multicast|bytes packets errs drop fifo colls carrier compressed\n")


def interface(values=(0,) * 16):
    return b"    lo: " + b"  ".join(str(value).encode() for value in values) + b"\n"


@model_zygote
class OfflineTraffic(unittest.TestCase):
    def test_exact_loopback_identity_and_unsigned_layout(self):
        raw = HEADER + interface()
        self.assertEqual(traffic.parse(raw), no_traffic())
        self.assertTrue(traffic.silent(traffic.parse(raw)))
        for malformed in (b"", raw[:-1], raw + interface(), raw.replace(b"lo:", b"eth0:"),
                          raw.replace(b"multicast", b"other"), HEADER + interface([0] * 15),
                          HEADER + interface([0] * 17), HEADER + interface([0] * 15 + [-1]),
                          HEADER + interface([0] * 15 + [2**64]), b" " * 4096 + raw):
            with self.subTest(size=len(malformed)):
                self.assertIsNone(traffic.parse(malformed))
        for idx in range(16):
            values = [0] * 16
            values[idx] = 13
            actual = traffic.parse(HEADER + interface(values))
            key = {0: "rxBytes", 1: "rxPackets", 8: "txBytes", 9: "txPackets"}.get(idx, "other")
            self.assertEqual(actual, no_traffic() | {key: 13})
            self.assertFalse(traffic.silent(actual))

    def test_positive_transfer_cannot_be_confused_with_silence(self):
        row = dict(rxPackets=1, txPackets=1, rxBytes=29, txBytes=29, other=0)
        self.assertTrue(traffic.calibrated(row))
        self.assertFalse(traffic.silent(row))
        for variant in (None, {}, no_traffic(), dict(row, rxPackets=True), dict(row, other=1),
                        dict(row, rxBytes=31), dict(row, txPackets=0)):
            self.assertFalse(traffic.calibrated(variant))

    def test_traffic_or_gaps_cannot_be_superseded_by_a_clean_snapshot(self):
        for host in (False, True):
            for value in (None, {}, dict(no_traffic(), txPackets=1), dict(no_traffic(), rxBytes=False),
                          dict(no_traffic(), other=-1), dict(no_traffic(), unknown=0)):
                for field in ("startTraffic", "decisionTraffic", "endTraffic"):
                    self.assertIn("shutdown-traffic-or-gap" if field == "endTraffic"
                                  else "pre-navigation-traffic-or-gap", review(complete(host) | {field: value}))
                    if field != "endTraffic":
                        self.assertFalse(admit(pending(host) | {field: value}))
                for make in (pending, complete):
                    data = make(host)
                    data["samples"][0]["roles"][-1]["traffic"] = value
                    if make is pending:
                        self.assertFalse(admit(data))
                    else:
                        self.assertIn("network:traffic-or-gap", review(data))

    def test_the_shutdown_counter_cannot_supply_an_earlier_authorization(self):
        data = pending(True)
        del data["endTraffic"]
        self.assertTrue(admit(data))
        data["decisionTraffic"] = None
        self.assertFalse(admit(data))
