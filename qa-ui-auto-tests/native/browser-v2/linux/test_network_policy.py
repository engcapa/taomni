"""Linux CEF network policy request and independent startup refusal tests."""
from __future__ import annotations

from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import build_candidate as candidate
from control_clock import Clock
from control_history import History
import sandbox_observer as observer


CLIENT = observer.CLIENT.encode()
NETWORK = [CLIENT, b"--type=utility", b"--utility-sub-type=network.mojom.NetworkService",
           b"--service-sandbox-type=network"]


class NetworkService(unittest.TestCase):
    def test_network_label_cannot_hide_an_explicit_override(self):
        for sep in (b"\0", b" "):
            for option in (
                b"--disable-features=Normal,NetworkServiceSandbox",
                b"--disable-features=NetworkServiceFileAllowlist<Trial:secret/value",
                b"--disable-features=NetworkServiceSyscallFilter,Normal",
                b"--enable-features=Normal,NetworkServiceInProcess",
                b"--disable-features", b"--enable-features",
            ):
                with self.subTest(sep=sep, option=option):
                    row = observer.describe_arguments(sep.join([*NETWORK, option]), observer.CLIENT)
                    self.assertEqual(row["role"], "network")
                    self.assertEqual(row["serviceSandbox"], "network")
                    self.assertTrue(row["unsafeOption"])
                    self.assertEqual(row["unsafeSwitches"], [option.decode().split("=")[0]])
                    self.assertNotIn("secret", repr(row))

    def test_ordinary_features_do_not_supply_service_proof(self):
        for names in (NETWORK, NETWORK[:-1]):
            raw = b"\0".join([*names, b"--enable-features=NetworkServiceSandbox",
                               b"--disable-features=SomethingElse"])
            result = observer.describe_arguments(raw, observer.CLIENT)
            self.assertFalse(result["unsafeOption"])
            self.assertEqual(result["serviceSandbox"], "network" if names == NETWORK else "unrecognized")

    def test_an_earlier_negative_switch_survives_a_later_correct_title(self):
        denied = observer.describe_arguments(b" ".join([*NETWORK, b"--disable-features=NetworkServiceSandbox"]))
        later = observer.describe_arguments(b"\0".join(NETWORK))
        with patch("control_history.processes", return_value={8: (31, 4, "S")}), \
                patch("control_history.child_usage", return_value={
                    "minorFaults": 0, "majorFaults": 0, "userTicks": 0, "systemTicks": 0}), \
                patch("control_history.read_arguments", side_effect=[denied, later]):
            history = History(Clock({}))
            history.sample()
            history.sample()
        self.assertIn("unsafe-option", history.failures)

    def test_compile_the_same_header_as_the_offline_candidate(self):
        self.assertIn("network_policy.h", candidate.SOURCES)
        with tempfile.TemporaryDirectory() as work:
            binary = str(Path(work) / "network-policy-test")
            subprocess.run([candidate.CXX, *candidate.FLAGS, "test_network_policy.cc", "-o", binary],
                           cwd=candidate.HERE, check=True, timeout=90, env=candidate.ENV)
            subprocess.run([binary], cwd=work, check=True, timeout=10, env=candidate.ENV)


if __name__ == "__main__":
    unittest.main()
