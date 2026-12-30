"""Deterministic refusals for the Linux desktop/engine experiment."""
from __future__ import annotations

from contextlib import ExitStack
from copy import deepcopy
import hashlib
import os
from pathlib import Path
import socket
import tempfile
import unittest
from unittest.mock import patch

import build_owner
import offline_traffic
import owner_tree
from review_owner import pair, selection
from run_owner import blank_image, bound, check, save_blank


def blank():
    events = ["display-blank", "initialized", "blank"]
    app = dict(pid=3, start=27, parent=2, role="browser", inheritedControl=True,
               imageKnown=True, mappedExpectedCef=True, loaderOverride=False,
               desktopHold={"threads": 7, "durationNs": 1000})
    return dict(schema="taomni-linux-qa-blank-owner-v4", mode="display-blank", topology="direct",
                serviceSockets={role: ["incomplete"] * 3 for role in ("gpu-process", "network")},
                desktopBlank=dict(owner=3, observed=True, marker=False, xid=123, x=0, y=0,
                                  bytes=len(blank_image()), sha256=hashlib.sha256(blank_image()).hexdigest()),
                controller=2, owner=3, events=events, fixtureReleased=False, sandboxGatePassed=False,
                forcedOwnerCleanup=False, offlineProfile={"hosts": "files", "readOnlyFiles": 2,
                                                         "desktopModules": 0},
                displayBlankControl=True, pongs=3, requestGuards=[True] * 3,
                heartbeatMs=[1, 2, 3], samples=[
                    {"ms": i, "roles": [app.copy()], "blockers": ["desktop-ownership-only"],
                     "pidGuards": {"gpu-process": False, "network": False}} for i in range(4, 7)
                ],
                timeline=[{"event": name, "ms": i} for i, name in enumerate(events)],
                startTraffic=dict.fromkeys(offline_traffic.FIELDS, 0),
                decisionTraffic=dict.fromkeys(offline_traffic.FIELDS, 0))


class DesktopOwnerTests(unittest.TestCase):
    def test_requires_white_surface_bound_to_single_owner(self):
        for delta in ({"owner": 4}, {"observed": False}, {"marker": True}, {"bytes": 0},
                      {"xid": False}, {"sha256": "a" * 64}, {"y": -1}):
            row = blank()
            row["desktopBlank"].update(delta)
            with self.subTest(delta=delta), self.assertRaises(ValueError):
                check(row, "display-blank", "blank")
        row = blank()
        row["samples"][1]["roles"][0]["start"] += 1
        with self.assertRaises(ValueError):
            check(row, "display-blank", "blank")

    def test_captured_surface_file_is_rechecked_before_copy(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            image = blank_image()
            (root / "blank.png").write_bytes(image[:-1] + bytes([image[-1] ^ 1]))
            with self.assertRaises(ValueError):
                save_blank(root, root, "case")
            self.assertFalse((root / "case-blank.png").exists())
            (root / "blank.png").write_bytes(image)
            save_blank(root, root, "case")
            self.assertEqual((root / "case-blank.png").read_bytes(), image)

    def test_fixed_input_paths(self):
        item = dict(bytes=123, sha256="a" * 64)
        self.assertIn('"locales/en-US.pak"', build_owner.launch_table({"locales/en-US.pak": item}))
        for name in ("../bad", "/outside", '"', "a\nx", "dir//x"):
            with self.subTest(name=name), self.assertRaises(ValueError):
                build_owner.launch_table({name: item})

    def test_release_dependency_requires_exactly_one_match(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            markers = root / ".fingerprint"
            (root / "deps").mkdir()
            product = {"deps": [[0, "libc", False, 1]]}
            for rev in ("1", "2"):
                folder = markers / ("libc-" + rev * 16)
                folder.mkdir(parents=True)
                (folder / "lib-libc").write_text("0100000000000000")
                if rev == "1":
                    archive = root / "deps" / ("liblibc-" + rev * 16 + ".rlib")
                    archive.write_bytes(b"test")
                    archive.chmod(0o600)
                    self.assertEqual(archive, build_owner.crate(root, product, "libc"))
            with self.assertRaises(ValueError):
                build_owner.crate(root, product, "libc")

    def test_all_observations_bind_owner_and_refuse_navigation(self):
        check(blank(), "display-blank", "blank")
        for name, value in (("pongs", 4), ("fixtureReleased", True), ("frames", {}),
                            ("topology", "host"), ("sandboxGatePassed", True),
                            ("hostDisplayBlankControl", False), ("hostDisplayBlankControl", True),
                            ("requestGuards", [True, 1, True]), ("heartbeatMs", [1, 3000, 2]),
                            ("controller", 1), ("owner", 4), ("mode", "direct"),
                            ("forcedOwnerCleanup", True), ("gpuOrderControl", True)):
            with self.subTest(name=name), self.assertRaises(ValueError):
                check(blank() | {name: value}, "display-blank", "blank")
        for i in range(3):
            data = blank()
            data["samples"][i]["roles"][0]["parent"] = 9
            with self.assertRaises(ValueError):
                check(data, "display-blank", "blank")

    def test_reject_late_or_unaudited_descriptor_snapshot(self):
        for field, value in (("threads", 0), ("durationNs", -1), ("durationNs", 500_000_000)):
            row = blank()
            row["samples"][1]["roles"][0]["desktopHold"][field] = value
            with self.assertRaises(ValueError):
                check(row, "display-blank", "blank")
        row = blank()
        row["samples"][1]["blockers"].clear()
        with self.assertRaises(ValueError):
            check(row, "display-blank", "blank")

    def test_host_must_terminate_the_external_channel(self):
        host = dict(role="supervisor", pid=3, parent=2, inheritedControl=True)
        client = dict(role="browser", pid=4, parent=3, inheritedInternal=True, inheritedControl=False)
        expected = {"controller": 2, "topology": "host", "owner": 3}
        self.assertTrue(bound([host, client], expected))
        for bad in ({"parent": 2}, {"inheritedControl": True}, {"inheritedInternal": False}):
            self.assertFalse(bound([host, client | bad], expected))

    def test_replay_binds_close_and_cannot_mix_suites(self):
        data = blank()
        closed = deepcopy(data)
        closed["events"].extend(["close-sent", "stopped", "exited"])
        closed["timeline"].extend([None] * 3)
        pair(data, closed)
        closed["samples"][0]["ms"] += 1
        with self.assertRaises(ValueError):
            pair(data, closed)
        capture = {"schema": "taomni-linux-owner-v4", "displayOnly": True,
                   "complete": True, "cleanup": True, "fixtureReleased": False,
                   "sandboxGatePassed": False,
                   "runs": [{"mode": m, "action": a} for m in ("host-display-blank", "display-blank")
                            for a in ("close", "kill")]}
        selection(capture)
        for change in ({"controls": []}, {"displayOnly": False}, {"runs": capture["runs"][::-1]},
                       {"runs": capture["runs"][:1]}, {"sandboxGatePassed": True}, {"cleanup": False}):
            with self.assertRaises(ValueError):
                selection(capture | change)

    def test_pidfd_transfer_rejects_plain_file_and_wrong_sender(self):
        for real, sender in ((False, os.getpid()), (True, os.getpid() + 1)):
            with ExitStack() as stack:
                a, b = socket.socketpair(type=socket.SOCK_SEQPACKET)
                stack.callback(a.close)
                stack.callback(b.close)
                a.setsockopt(socket.SOL_SOCKET, socket.SO_PASSCRED, 1)
                fd = os.pidfd_open(os.getpid()) if real else os.open("/dev/null", os.O_RDONLY)
                stack.callback(os.close, fd)
                socket.send_fds(b, [b"contained"], [fd])
                with self.assertRaises(ValueError):
                    owner_tree.contained(stack, a, sender)

    def test_tree_does_not_require_kernel_children_listing(self):
        with tempfile.TemporaryDirectory() as temp, patch.object(owner_tree, "PROC", Path(temp)):
            for child, parent in ((20, 8), (21, 20), (22, 21), (34, 9), (35, 34)):
                folder = Path(temp) / str(child)
                folder.mkdir()
                (folder / "stat").write_text(f"{child} (test) S {parent} " + "0 " * 17 + "42")
            self.assertEqual(owner_tree.descendants(20), {21: (42, 20), 22: (42, 21)})


if __name__ == "__main__":
    unittest.main()
