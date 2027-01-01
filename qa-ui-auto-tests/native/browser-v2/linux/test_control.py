"""Synthetic control, credential and observation checks without loading an engine."""
from __future__ import annotations

import os
import socket
import unittest
from unittest.mock import patch

from control import Link, check_owners
import sandbox_observer as observer
from mapped_system import GRAPHICS


def no_traffic():
    return dict(rxBytes=0, rxPackets=0, txBytes=0, txPackets=0, other=0)


class Credentials(unittest.TestCase):
    def setUp(self):
        self.owner, self.client = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET)
        for endpoint in (self.owner, self.client):
            endpoint.setsockopt(socket.SOL_SOCKET, socket.SO_PASSCRED, 1)
            self.addCleanup(endpoint.close)
        self.link = Link(self.owner, os.getpid())

    def test_each_packet_requires_kernel_credentials_from_the_exact_owner(self):
        self.client.send(b"hello")
        self.assertEqual(self.link.read(1), "hello")
        self.link.peer += 1
        self.client.send(b"hello")
        with self.assertRaisesRegex(ValueError, "wrong-peer"):
            self.link.read(1)
        self.link.peer = os.getpid()
        self.owner.setsockopt(socket.SOL_SOCKET, socket.SO_PASSCRED, 0)
        self.client.send(b"hello")
        with self.assertRaisesRegex(ValueError, "credential-count"):
            self.link.read(1)

    def test_host_display_link_is_blank_only_and_cannot_be_a_direct_probe(self):
        for role, flags in (("client", {}), ("host", {"gpu_order": True}), ("host", {"display_blank": True})):
            with self.assertRaisesRegex(ValueError, "invalid-handshake"):
                self.link.accept(role, hosted_display=True, **flags)
        child, parent = "a" * 32, "b" * 32
        prefix = (child + parent + "/").encode()
        self.client.send(b"QA2/host/" + child.encode())
        self.client.send(prefix + b"1/host-display-blank")
        with patch("control.secrets.token_hex", return_value=parent):
            self.link.accept("host", hosted_display=True)
        self.assertEqual(self.client.recv(100), b"QA2/host-pid/" + parent.encode())
        with self.assertRaisesRegex(ValueError, "unsupported-command"):
            self.link.send("fixture")
        self.link.send("close")
        self.assertEqual(self.client.recv(100), prefix + b"1/close")

    def test_ordinary_acknowledgement_does_not_authenticate_host_display(self):
        self.client.send(b"QA2/host/" + b"a" * 32)
        self.client.send(b"a" * 32 + b"b" * 32 + b"/1/accepted")
        with patch("control.secrets.token_hex", return_value="b" * 32):
            with self.assertRaisesRegex(ValueError, "unacknowledged-session"):
                self.link.accept("host", hosted_display=True)

    def test_nonce_binding_and_replays(self):
        child, parent = "a" * 32, "b" * 32
        prefix = (child + parent + "/").encode()
        self.client.send(b"QA2/client/" + child.encode())
        self.client.send(prefix + b"1/accepted")
        with patch("control.secrets.token_hex", return_value=parent):
            self.link.accept("client")
        self.assertEqual(self.client.recv(100), b"QA2/owner/" + parent.encode())
        self.link.send("ping")
        self.assertEqual(self.client.recv(100), prefix + b"1/ping")
        self.client.send(prefix + b"2/pong")
        self.assertEqual(self.link.receive(1), "pong")
        for bad in (prefix + b"2/pong", prefix + b"4/blank", b"foreign/3/blank"):
            self.client.send(bad)
            with self.subTest(packet=bad), self.assertRaisesRegex(ValueError, "stale-packet"):
                self.link.receive(1)
        for command in ("", "run", "url", "open-tab", "fixture extra"):
            with self.assertRaisesRegex(ValueError, "unsupported-command"):
                self.link.send(command)

    def test_wrong_role_empty_packet_and_truncation(self):
        for packet in (b"QA1/host/" + b"a" * 32, b"QA2/client/" + b"a" * 32, b"QA2/host/" + b"g" * 32, b"", b"z" * 161):
            self.client.send(packet)
            with self.subTest(packet=packet), self.assertRaises(ValueError):
                self.link.accept("host")
        with self.assertRaises(TimeoutError):
            self.link.read(0.01)


def sample(role: str, pid: int, parent: int) -> dict:
    group = 0 if role in ("browser", "supervisor") else pid
    filters = 3 if role in ("zygote", "renderer", "storage") else 2
    libraries = ["ld-linux-x86-64.so.2", "libc.so.6"]
    if role != "supervisor":
        libraries.extend(GRAPHICS)
    return {
        "role": role, "pid": pid, "parent": parent, "start": 4000 + pid,
        "serviceSandbox": "network" if role == "network" else "",
        "noNewPrivileges": True, "seccomp": 2, "filters": filters,
        "threads": dict(total=1, observed=1, stable=True, matchedLeader=True,
                        differentNamespaces=0, privileged=0, filters=[[2, filters, 1]]),
        "uidMatches": True, "gidMatches": True, "capable": False, "unsafeOption": False,
        "imageKnown": True, "mappedExpectedCef": True, "loaderOverride": False,
        "systemImages": sorted(libraries), "otherExecutableFiles": 0,
        "inheritedControl": role == "supervisor", "inheritedInternal": role in ("browser", "supervisor"),
        "controlVariable": role in ("browser", "supervisor"),
        "fdCount": 8, "channelsCloseOnExec": True,
        "channelEnds": {"supervisor": ["entry", "host"], "browser": ["client"]}.get(role, []),
        "identityScope": "single" if group else "controller",
        "pidDepth": 2 if group else 1, "pidInit": False, "capabilitySet": "none",
        "gpuFailureFatal": role == "gpu-process",
        "softwareDriverRequested": role == "gpu-process",
        "runtimeImages": (["libcef.so", "libvk_swiftshader.so", "libvulkan.so.1", "taomni_cef_qa"]
                          if role == "gpu-process" else ["taomni_cef_host_qa"] if role == "supervisor"
                          else ["libcef.so", "taomni_cef_qa"]),
        "privatePid": bool(group), "privateNet": bool(group), "privateUser": bool(group),
        "namespaceGroups": {"pid": group, "net": group, "user": group},
        "traffic": no_traffic(),
    }


class Sandbox(unittest.TestCase):
    def setUp(self):
        self.rows = [
            sample("supervisor", 41, os.getpid()), sample("browser", 42, 41),
            sample("renderer", 43, 42), sample("gpu-process", 44, 42), sample("network", 45, 42),
        ]
        self.baseline = {"filters": 1}

    def test_positive_control_and_owner_topologies(self):
        self.assertFalse(observer.blockers(self.rows, self.baseline, "host"))
        self.assertTrue(check_owners(self.rows, "host", 41))
        self.assertFalse(check_owners(self.rows, "direct", 41))
        self.rows.pop(0)
        self.assertFalse(check_owners(self.rows, "direct", 42))
        self.rows[0].update(parent=os.getpid(), inheritedControl=True, inheritedInternal=False, channelEnds=["entry"])
        self.assertTrue(check_owners(self.rows, "direct", 42))
        self.assertFalse(observer.blockers(self.rows, self.baseline, "direct"))
        self.rows.append(self.rows[0])
        self.assertFalse(check_owners(self.rows, "direct", 42))

    def test_baseline_alone_cannot_pass_and_missing_roles_cannot_pass(self):
        for i in range(len(self.rows)):
            with self.subTest(missing=i):
                self.assertTrue(observer.blockers(self.rows[:i] + self.rows[i+1:], self.baseline, "host"))
        for key, value in (
            ("noNewPrivileges", False), ("seccomp", 0), ("filters", 1), ("uidMatches", False),
            ("gidMatches", False), ("capable", True), ("unsafeOption", True), ("imageKnown", False),
            ("loaderOverride", True), ("inheritedControl", True), ("inheritedInternal", True), ("controlVariable", True),
            ("mappedExpectedCef", False),
            ("privatePid", False), ("privateNet", False), ("privateUser", False),
            ("serviceSandbox", "none"), ("serviceSandbox", ""), ("serviceSandbox", "utility"),
        ):
            with self.subTest(key=key, value=value):
                variant = self.rows[:-1] + [{**self.rows[-1], key: value}]
                self.assertTrue(observer.blockers(variant, self.baseline, "host"))
        for role in ("zygote", "unknown", "crashpad-handler"):
            row = sample(role, 50, 42)
            if role == "zygote":
                row["filters"] = 1
            self.assertTrue(observer.blockers(self.rows + [row], self.baseline, "host"))

    def test_zygote_entry_filter_never_substitutes_for_chromium(self):
        for role in ("zygote", "renderer", "storage"):
            child = sample(role, 90, 42)
            child["filters"] = 2
            child["threads"]["filters"] = [[2, 2, 1]]
            self.assertIn(role + ":seccomp", observer.blockers(self.rows + [child], self.baseline, "host"))

    def test_filter_count_does_not_attest_zygote_filter_origin(self):
        # The fixed CEF 158 ZygoteMain never starts a seccomp policy of
        # its own. A supplemental layer, even an unexplained third one,
        # cannot confer that property on the same binary.
        for retired in (False, True):
            for count in (3, 4, 7):
                child = sample("zygote", 90, 42)
                child["filters"] = count
                child["threads"]["filters"] = [[2, count, 1]]
                child["chromiumFilter"] = True
                reasons = observer.blockers(self.rows + [child], self.baseline, "host", retired=retired)
                self.assertIn("zygote:seccomp", reasons)
                self.assertEqual("zygote:unexpected-filter-stack" in reasons, count != 2 + int(retired))

    def test_duplicate_process_options_and_arbitrary_labels_do_not_become_roles(self):
        args = ["--type=utility", "--utility-sub-type=network.mojom.NetworkService",
                "--service-sandbox-type=network"]
        self.assertEqual(observer.classify(args, observer.CLIENT), ("network", "network"))
        self.assertEqual(observer.classify(args + [args[-1]], observer.CLIENT), ("network", "unrecognized"))
        self.assertEqual(observer.classify(args + ["--type=renderer"], observer.CLIENT)[0], "unknown")
        self.assertEqual(observer.classify(args, "/tmp/other")[0], "unknown")
        self.assertEqual(observer.classify(["--type=user-supplied"], observer.CLIENT)[0], "unknown")

    def test_missing_proc_state_and_changed_processes_are_explicit_blockers(self):
        table = {row["pid"]: (row["start"], row["parent"], "S") for row in self.rows}
        with patch.object(observer, "processes", side_effect=[table, {}]), \
             patch.object(observer, "inspect", side_effect=PermissionError), \
             patch.object(observer, "incomplete", return_value={"error": "unreadable"}), \
             patch.object(observer, "loopback_only", return_value=False):
            result = observer.observe(self.baseline, {}, "host")
        self.assertEqual(len(result["gaps"]), len(table))
        self.assertTrue({"network-isolation", "process-churn", "incomplete-observation"}
                        <= set(result["blockers"]))


if __name__ == "__main__":
    unittest.main()
