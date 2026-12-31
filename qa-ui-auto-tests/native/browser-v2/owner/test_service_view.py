"""A guardian is additional evidence, never an authorization or a GPU sample."""
import base64
from copy import deepcopy
import struct
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import build_owner  # Set the observer import path before using its helpers.
import broker_scope
import offline_traffic
import service_scope
import service_view
from test_broker_scope import family


def group(role, index, group_id):
    service, helper = family(role, index, group_id)
    for row in service, helper:
        row.update(uidMatches=True, gidMatches=True, capabilitySet="none", privatePid=True,
                   pidDepth=2, pidInit=row is service, traffic=dict.fromkeys(offline_traffic.FIELDS, 0))
        row["namespaceGroups"]["pid"] = group_id
    service.update(argumentCount=15, brokerHint="", unsafeSwitches=["--use-gl"],
                   displayProbeCommand=role == "gpu-process", displayNetworkCommand=role == "network",
                   serviceSandbox="network" if role == "network" else "", argumentFormat="title")
    guard = deepcopy(service)
    guard.update(pid=index-1, argumentFormat="argv", fdCount=1, pidDepth=1, privatePid=False,
                 pidInit=False, namespaceGroups=dict(user=index, net=index, pid=0))
    service["parent"] = guard["pid"]
    return [guard, service, helper]


def sample():
    rows = group("gpu-process", 5, 1) + group("network", 8, 2)
    return dict(roles=rows, gaps=[], processCount=len(rows), blockers=["unclassified-role"],
                pidGuards={"gpu-process": True, "network": True})


class GuardEvidence(unittest.TestCase):
    def test_raw_self_path_needs_identical_service_suffix(self):
        title = service_view.CLIENT.encode() + b" --type=gpu-process --use-gl=disabled\0"
        child = b"/proc/self/exe\0--type=gpu-process\0--use-gl=disabled\0"
        self.assertTrue(service_view.same_arguments(child, title, 3))
        for raw in (child.replace(b"self", b"1"), child.replace(b"gpu", b"other"),
                    child + b"--extra", child[:-3], child.replace(b"exe", b"exe ")):
            self.assertFalse(service_view.same_arguments(raw, title, 3))
        self.assertFalse(service_view.same_arguments(child, title + b"\0extra", 3))
        self.assertFalse(service_view.same_arguments(child, title, 4))

    def test_exact_offline_resolver_is_bound_to_the_guardian_argv(self):
        rule = b"--host-resolver-rules=MAP * ~NOTFOUND"
        before = b"/proc/self/exe\0--type=utility\0" + rule
        title = service_view.CLIENT.encode() + b" --type=utility " + rule
        self.assertTrue(service_view.same_arguments(before, title, 3))
        self.assertFalse(service_view.same_arguments(before, title.replace(b"*", b"x"), 3))
        self.assertFalse(service_view.same_arguments(before.replace(b" ", b"\0"), title, 5))
        self.assertFalse(service_view.same_arguments(before + b" x", title + b" x", 3))

    def test_gpu_sandbox_request_must_come_from_the_mojo_preferences(self):
        prefix = b"/proc/self/exe\0--type=gpu-process\0--gpu-preferences="
        encoded = struct.pack("<IIB7x", 16, 0, 0x10)
        command = prefix + base64.b64encode(encoded)
        self.assertTrue(service_view.early_gpu_request(command + b"\0"))
        for bad in (command + b"!", command.replace(b"--gpu-pref", b"-gpu-pref"),
                    command + b"\0--gpu-preferences=abc", command + b"\0-gpu-preferences",
                    prefix + b"x" * 8193, b"client\0--gpu-sandbox-start-early"):
            self.assertFalse(service_view.early_gpu_request(bad))
        for bad in (encoded[:8], encoded[:-1], struct.pack("<IIB7x", 24, 0, 16),
                    struct.pack("<IIB7x", 16, 1, 16), struct.pack("<IIB7x", 16, 0, 0xef)):
            self.assertFalse(service_view.early_gpu_request(prefix + base64.b64encode(bad)))

    def test_osr_filter_cannot_replace_chromium_service_or_broker_sandbox(self):
        row = sample()
        row["earlyGpuRequest"] = True
        for i in (1, 2, 4, 5):
            item = row["roles"][i]
            item["filters"] = 3
            item["threads"] = deepcopy(item["threads"])
            item["threads"]["filters"] = [[2, 3, 1]]
        data = dict(samples=[deepcopy(row) for _ in range(3)], mode="cpu-view", baseline={"filters": 1})
        broker_scope.check_osr_services(data, 3)
        for i in (1, 2, 4, 5):
            bad = deepcopy(data)
            item = bad["samples"][0]["roles"][i]
            item["filters"] = 2
            item["threads"]["filters"] = [[2, 2, 1]]
            with self.assertRaises(ValueError):
                broker_scope.check_osr_services(bad, 3)
        for bad in (data | {"mode": "display-blank"},
                    data | {"samples": [row, row | {"earlyGpuRequest": False}, row]},
                    data | {"samples": [row, row, row | {"earlyGpuRequest": 1}]},
                    data | {"samples": [sample(), row, row]}):
            with self.assertRaises(ValueError):
                broker_scope.check_osr_services(bad, 3)

    def test_calibration(self):
        results = {"exit": 61, "kill-owner": -9, "kill-guardian": 99, "kill-service": 137}
        self.assertTrue(service_scope.valid(results))
        for key in results:
            self.assertFalse(service_scope.valid(results | {key: 0}))
        self.assertFalse(service_scope.valid(results | {"extra": 3}))
        self.assertFalse(service_scope.valid(results | {"exit": 61.0}))

    def test_guard_not_included_in_service_pair(self):
        data = sample()
        for role in service_view.SERVICES:
            guardian, service = service_view.chain(data["roles"], role, 3, 1)
            pair = broker_scope.pair(data["roles"], role, 3, 1, guarded=True)
            self.assertIs(pair[0], service)
            self.assertNotIn(guardian, pair)
            with self.assertRaises(ValueError):
                broker_scope.pair(data["roles"], role, 3, 1)

    def test_reject_missing_process_or_bad_credentials(self):
        for index, change in ((0, {"fdCount": 2}), (0, {"uidMatches": False}), (0, {"filters": 3}),
                              (0, {"loaderOverride": True}), (0, {"capable": True}),
                              (0, {"argumentFormat": "title"}), (1, {"parent": 3}), (1, {"pidInit": False}),
                              (1, {"privatePid": False}), (1, {"pidDepth": 1}), (1, {"pidDepth": 3}),
                              (1, {"inheritedInternal": True}), (1, {"displayProbeCommand": False}),
                              (3, {"namespaceGroups": dict(net=5, user=1, pid=0)})):
            rows = sample()["roles"]
            rows[index].update(change)
            with self.subTest(delta=change), self.assertRaises(ValueError):
                service_view.chain(rows, "gpu-process", 3, 1)
        rows = sample()["roles"]
        with self.assertRaises(ValueError):
            service_view.chain(rows[1:], "gpu-process", 3, 1)
        with self.assertRaises(ValueError):
            service_view.chain(rows + [rows[2] | {"parent": 4}], "gpu-process", 3, 1)

    def test_pidfd_binding_or_failure_must_be_reported(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "fd").mkdir()
            (root / "fdinfo").mkdir()
            (root / "fd/3").symlink_to("anon_inode:[pidfd]")
            for content in ("Pid:\t64\n", "Pid:\t65\nPid:\t65\n", "Pid:\t65\n" + "a" * 1024):
                (root / "fdinfo/3").write_text(content)
                with self.assertRaises(ValueError):
                    service_scope.held(root, 65)
            (root / "fdinfo/3").write_text("Pid:\t65\n")
            service_scope.held(root, 65)
            (root / "fd/6").touch()
            with self.assertRaises(ValueError):
                service_scope.held(root, 65)

        with patch.object(service_view, "live", side_effect=[ValueError(), None]):
            result = service_view.observe(sample(), 3, 1)
        self.assertEqual(result, {"gpu-process": False, "network": True})

    def test_replay_binds_all_three_starts(self):
        rows = [sample() for _ in range(3)]
        data = dict(samples=rows, mode="host-display-blank", baseline={"filters": 1})
        self.assertTrue(service_view.checked(data, 3))
        with self.assertRaises(ValueError):
            service_view.checked(data | {"mode": "host"}, 3)
        rows[1]["roles"][1]["start"] += 1
        with self.assertRaises(ValueError):
            service_view.checked(data, 3)
        rows[1]["pidGuards"]["gpu-process"] = False
        self.assertFalse(service_view.checked(data, 3))
        rows[1]["pidGuards"]["gpu-process"] = 1
        with self.assertRaises(ValueError):
            service_view.checked(data, 3)
