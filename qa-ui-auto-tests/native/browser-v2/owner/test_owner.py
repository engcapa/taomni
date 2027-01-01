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
from review_owner import order, selection
from run_owner import blank_image, bound, check, input_bytes, pair, save_blank, start_time


def startup_rows():
    table = [(4, 3, "unknown"), (5, 4, "gpu-process"), (6, 5, "unknown"),
             (7, 3, "unknown"), (8, 7, "network"), (9, 8, "unknown")]
    return [dict(pid=p, parent=parent, start=10+p, roleHint=role, firstMs=2, lastMs=6)
            for p, parent, role in table]


def blank():
    events = ["display-blank", "initialized", "blank"]
    app = dict(pid=3, start=27, parent=2, role="browser", inheritedControl=True,
               imageKnown=True, mappedExpectedCef=True, loaderOverride=False,
               desktopHold={"threads": 7, "durationNs": 1000})
    return dict(schema="taomni-linux-qa-blank-owner-v6", mode="display-blank", topology="direct",
                serviceSockets={role: ["incomplete"] * 3 for role in ("gpu-process", "network")},
                desktopBlank=dict(owner=3, observed=True, marker=False, xid=123, x=0, y=0,
                                  bytes=len(blank_image()), sha256=hashlib.sha256(blank_image()).hexdigest()),
                history={"processes": startup_rows()},
                serviceStart={"ms": 3, "services": {"gpu-process": [5, 15, 4], "network": [8, 18, 7]}},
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
    def test_service_census_precedes_every_formal_check(self):
        from service_view import started
        rows = startup_rows()
        self.assertIsNone(started(rows[:5], 3, 3))
        self.assertIsNone(started(rows[:4], 3, 3))
        self.assertEqual(started(rows, 3, 3), blank()["serviceStart"]["services"])
        for change in ({"exit": {}}, {"lastMs": 2.9}, {"firstMs": 3.1}, {"start": False}):
            data = blank()
            data["history"]["processes"][4].update(change)
            with self.subTest(change=change), self.assertRaises(ValueError):
                check(data, "display-blank", "blank")
        for stamp in (True, 1, 4.1, 3002):
            data = blank()
            data["serviceStart"]["ms"] = stamp
            with self.assertRaises(ValueError):
                check(data, "display-blank", "blank")
        with self.assertRaises(ValueError):
            started(rows + [rows[4] | {"pid": 10}], 3, 3)
        with self.assertRaises(ValueError):
            started(rows + [rows[5] | {"pid": 10}], 3, 3)

    def test_service_start_has_its_own_bound_within_the_original_deadline(self):
        from unittest.mock import Mock
        from service_view import await_start

        clock = Mock(report=blank())
        clock.elapsed.return_value = 3002
        history = Mock(last=4)
        history.observed = {r["pid"]: r for r in startup_rows()}
        with patch("service_view.processes", return_value={}):
            with self.assertRaisesRegex(ValueError, "deadline"):
                await_start(history, clock, 3)
            history.sample.assert_called_once_with({})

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

    def test_checkpoint_is_a_bounded_unchanged_private_file(self):
        with tempfile.TemporaryDirectory() as folder:
            base = Path(folder).resolve()
            path = base / "died.json"
            path.write_bytes(b"test")
            path.chmod(0o600)
            self.assertEqual(input_bytes(path, 4), b"test")
            with self.assertRaises(ValueError):
                input_bytes(path, 3)
            path.chmod(0o620)
            with self.assertRaises(ValueError):
                input_bytes(path)
            path.chmod(0o600)
            os.mkfifo(base / "pipe")
            (base / "link").symlink_to(path)
            for bad in (base / "pipe", base / "link"):
                with self.assertRaises(ValueError):
                    input_bytes(bad)
            os.link(path, base / "alias")
            with self.assertRaises(ValueError):
                input_bytes(path)

    def test_captured_surface_file_is_rechecked_before_copy(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            image = blank_image()
            frame = root / "blank.png"
            frame.write_bytes(image[:-1] + bytes([image[-1] ^ 1]))
            frame.chmod(0o600)
            with self.assertRaisesRegex(ValueError, "changed desktop QA surface"):
                save_blank(root, root, "case")
            self.assertFalse((root / "case-blank.png").exists())
            frame.write_bytes(image)
            frame.chmod(0o660)
            with self.assertRaisesRegex(ValueError, "wrong QA artifact"):
                save_blank(root, root, "case")
            self.assertFalse((root / "case-blank.png").exists())
            frame.chmod(0o600)
            save_blank(root, root, "case")
            self.assertEqual((root / "case-blank.png").read_bytes(), image)

    def test_loss_receipt_requires_signal_and_channel_end(self):
        data = blank()
        after = deepcopy(data)
        suffix = ["entry-killed", "exited", "channel-lost"]
        after["events"].extend(suffix)
        after["timeline"].extend({"event": name, "ms": i} for i, name in enumerate(suffix, 7))
        after.update(exitCode=-9, residueBeforeCleanup=[], residueAfterCleanup=[],
                     endTraffic=data["startTraffic"], endProfile=data["offlineProfile"])
        check(after, "display-blank", "lost")
        pair(data, after, "lost")
        died = deepcopy(after)
        died["events"][-3] = "entry-dead"
        died["timeline"][-3]["event"] = "entry-dead"
        check(died, "display-blank", "died")
        pair(data, died, "died")
        for proof, wrong in ((died, "lost"), (after, "died")):
            with self.assertRaises(ValueError):
                pair(data, proof, wrong)
            with self.assertRaises(ValueError):
                check(proof, "display-blank", wrong)
        with self.assertRaises(ValueError):
            check(died | {"exitCode": 0}, "display-blank", "died")
        with self.assertRaises(ValueError):
            pair(data, after, "closed")
        with self.assertRaises(ValueError):
            check(after, "display-blank", "closed")
        for delta in ({"exitCode": 0}, {"exitCode": -9.0}, {"forcedOwnerCleanup": True},
                      {"residueBeforeCleanup": [6]}, {"residueAfterCleanup": None}):
            with self.subTest(change=delta), self.assertRaises(ValueError):
                check(after | delta, "display-blank", "lost")

    def test_recovery_must_follow_a_confirmed_loss_and_end_normally(self):
        base = dict(watchdog=True, boundToDesktop=True, entryMatched=True, cefInDesktop=False,
                    tracked=16, exited=16)
        lost = base | dict(phase="lost", lost="a" * 64)
        closed = base | dict(phase="closed", closed="b" * 64)
        order("host-display-blank", "recover", [lost, closed])
        for pair_of_launches in ([lost], [closed, lost], [lost, lost], [lost, closed, closed],
                                 [lost | {"closed": "b" * 64}, closed], [lost, closed | {"exited": 15}]):
            with self.assertRaises(ValueError):
                order("host-display-blank", "recover", pair_of_launches)
        with self.assertRaises(ValueError):
            order("host", "recover", [lost, closed])

    def test_timestamp_is_for_the_entry_across_the_entire_session(self):
        data = blank()
        self.assertEqual(start_time(data), 27)
        data["samples"][1]["roles"][0]["start"] = 1
        with self.assertRaises(ValueError):
            start_time(data)
        data["samples"][1]["roles"].clear()
        with self.assertRaises(ValueError):
            start_time(data)

    def test_only_the_verified_linux_cargo_profile_can_select_new_archives(self):
        supported = build_owner.compiler_supported
        rustc = build_owner.RUSTC_198
        proof = {"cargo": build_owner.CARGO_198, "rustcFingerprint": build_owner.FINGERPRINT_198}
        self.assertTrue(supported(rustc, proof))
        self.assertTrue(supported("rustc 1.94.0", None))
        self.assertFalse(supported("rustc 1.94.0", proof))
        self.assertFalse(supported(rustc, proof, sdk=True))
        self.assertFalse(supported(rustc + "-nightly", proof))
        for bad in (None, {}, proof | {"cargo": "cargo 1.98.1"}, proof | {"rustcFingerprint": 1},
                    proof | {"rustcFingerprint": float(build_owner.FINGERPRINT_198)}, proof | {"extra": 1}):
            self.assertFalse(supported(rustc, bad))

    def test_release_compiler_must_match_selected_archive(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            selector = "a" * 16
            deps = {"taomni_lib": root / "deps" / ("libtaomni_lib-" + selector + ".rlib")}
            marker = root / ".fingerprint" / ("taomni-" + selector) / "lib-taomni_lib.json"
            marker.parent.mkdir(parents=True)
            product = {"rustc": build_owner.FINGERPRINT_198}
            args = (build_owner.RUSTC_198, product, deps)
            with patch("build_owner.subprocess.check_output", return_value=build_owner.CARGO_198):
                marker.write_text('{"rustc": 1}')
                with self.assertRaisesRegex(ValueError, "mixed release compiler"):
                    build_owner.compiler_evidence(*args, sdk=False)
                marker.write_text('{"rustc": ' + str(product["rustc"]) + '}')
                proof = build_owner.compiler_evidence(*args, sdk=False)
                self.assertTrue(build_owner.compiler_supported(args[0], proof))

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
        capture = {"schema": "taomni-linux-owner-v6", "displayOnly": True,
                   "complete": True, "cleanup": True, "fixtureReleased": False,
                   "sandboxGatePassed": False,
                   "runs": [{"mode": m, "action": a} for m in ("host-display-blank", "display-blank")
                            for a in ("close", "kill", "recover")]}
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
