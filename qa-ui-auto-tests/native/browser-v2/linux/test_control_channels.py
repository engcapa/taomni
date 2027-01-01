"""Two different IPC connections cannot be proven by one matching descriptor."""
import os
from pathlib import Path
import socket
import tempfile
import unittest
from unittest.mock import patch

from control import admit
import control_channels as channels
from control_review import review
from test_control_admission import pending
from test_control_review import complete
import sandbox_observer as observer


PRIMARY = {"socket:[11]": "controller", "socket:[12]": "entry"}
BRIDGE = {"socket:[13]": "host", "socket:[14]": "client"}


class ChannelBindings(unittest.TestCase):
    def test_kernel_flags_and_socket_identity_are_both_checked(self):
        owner, child = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET)
        with owner, child:
            primary = channels.pair(owner, child)
            self.assertEqual(set(primary.values()), {"controller", "entry"})
            with self.assertRaises(ValueError):
                channels.pair(owner, owner)
            name = str(child.fileno())
            target = os.readlink("/proc/self/fd/" + name)
            entry = Path("/proc/self")
            self.assertEqual(primary[target], "entry")
            self.assertTrue(channels.close_on_exec(entry, name, target))
            with self.assertRaises(ValueError):
                channels.close_on_exec(entry, name, os.readlink(f"/proc/self/fd/{owner.fileno()}"))
            child.set_inheritable(True)
            self.assertFalse(channels.close_on_exec(entry, name, target))

    def test_missing_reused_and_swapped_endpoints_are_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            host, client = Path(tmp) / "host", Path(tmp) / "client"
            for root in (host, client):
                (root / "fd").mkdir(parents=True)
            (client / "environ").write_bytes(b"TAOMNI_CEF_QA_CHANNEL=7\0UNRELATED=value\0")
            left, right, peer = host / "fd/4", host / "fd/5", client / "fd/7"
            left.symlink_to("socket:[12]")
            right.symlink_to("socket:[13]")
            peer.symlink_to("socket:[14]")
            self.assertEqual(channels.second_pair(host, client, PRIMARY), BRIDGE)
            for path, bad in ((left, "socket:[11]"), (right, "socket:[12]"), (right, "pipe:[1]"),
                              (peer, "socket:[11]"), (peer, "socket:[12]"), (peer, "socket:[13]")):
                original = path.readlink()
                path.unlink()
                path.symlink_to(bad)
                with self.subTest(path=path.name, bad=bad), self.assertRaises(ValueError):
                    channels.second_pair(host, client, PRIMARY)
                path.unlink()
                path.symlink_to(original)
            peer.unlink()
            with self.assertRaises(FileNotFoundError):
                channels.second_pair(host, client, PRIMARY)

    def test_descriptor_walk_is_pinned_and_never_yields_a_partial_list(self):
        with tempfile.TemporaryDirectory() as temp:
            entry = Path(temp)
            table = entry / "fd"
            table.mkdir()
            for name in ("11", "12"):
                (table / name).symlink_to("socket:[" + name + "]")
            real = os.readlink
            seen = []

            def disappear(name, *, dir_fd):
                self.assertTrue(os.path.samestat(os.fstat(dir_fd), table.stat()))
                seen.append(name)
                if len(seen) == 2:
                    (table / name).unlink()
                return real(name, dir_fd=dir_fd)

            with patch.object(os, "readlink", side_effect=disappear), self.assertRaises(FileNotFoundError):
                next(channels.descriptors(entry))
            self.assertEqual(len(seen), 2)
            table.rename(entry / "new")
            table.symlink_to("new")
            with self.assertRaises(OSError):
                list(channels.descriptors(entry))

    def test_collection_keeps_duplicates_and_never_exports_socket_numbers(self):
        handles = [("7", "socket:[12]"), ("8", "socket:[12]"), ("9", "socket:[13]"),
                   ("10", "/private/must-not-appear")]
        with patch.object(channels, "descriptors", return_value=handles), \
             patch.object(channels, "close_on_exec", side_effect=(True, False, True)):
            result = channels.collect(Path("unused"), PRIMARY | BRIDGE)
        self.assertEqual(result["fdCount"], 4)
        self.assertEqual(result["channelEnds"], ["entry", "entry", "host"])
        self.assertFalse(result["channelsCloseOnExec"])
        self.assertNotIn("socket:", str(result))
        self.assertNotIn("/private", str(result))
        self.assertFalse(channels.consistent({**result, "role": "supervisor"}, "host"))

    def test_even_one_missing_or_misplaced_endpoint_blocks_live_and_replay(self):
        for make in (pending, complete):
            for i in range(3):
                for host, pos, ends in ((True, 0, ["entry"]), (True, 0, ["entry", "entry"]),
                                        (True, 1, ["host"]), (True, 2, ["client"]),
                                        (False, 0, ["controller"]), (False, 0, ["entry", "entry"]),
                                        (False, 2, ["entry"])):
                    result = make(host)
                    row = result["samples"][i]["roles"][pos]
                    row["channelEnds"] = ends
                    with self.subTest(i=i, host=host, pos=pos, ends=ends, make=make.__name__):
                        if make is pending:
                            self.assertFalse(admit(result))
                        else:
                            self.assertIn(row["role"] + ":control-descriptors", review(result))
        for host in (False, True):
            for key, value in (("channelsCloseOnExec", False), ("fdCount", True), ("fdCount", 0),
                               ("channelEnds", None), ("fdCount", channels.MAX_HANDLES + 1)):
                result = pending(host)
                result["samples"][0]["roles"][0][key] = value
                self.assertFalse(admit(result))
            result = pending(host)
            result["history"]["additionalSockets"] = 3 if host else 1
            self.assertFalse(admit(result))

    def test_desktop_observations_are_never_admission_evidence(self):
        for host in (True, False):
            for make in (pending, complete):
                result = make(host)
                for index in range(3):
                    row = next(r for r in result["samples"][index]["roles"] if r["role"] == "browser")
                    row["desktopHold"] = {"durationNs": 100, "threads": 1}
                    self.assertFalse(admit(result))
                    self.assertIn("desktop-ownership-only", review(result) if make is complete
                                  else observer.blockers(result["samples"][index]["roles"],
                                                         result["baseline"], result["topology"]))
                    del row["desktopHold"]
                result["hostDisplayBlankControl"] = False
                self.assertFalse(admit(result))

    def test_descriptor_race_is_redacted_and_incomplete(self):
        table = {71: (101, 21, "S")}
        with patch.object(observer, "processes", return_value=table), \
             patch.object(observer, "identity", return_value=table[71]), \
             patch.object(observer, "read_arguments", side_effect=lambda *_: {"role": "browser", "serviceSandbox": ""}), \
             patch.object(observer, "status", return_value={}), \
             patch.object(observer, "loopback_only", return_value=True), \
             patch.object(Path, "read_bytes", return_value=b""), \
             patch.object(os, "readlink", return_value=observer.CLIENT), \
             patch.object(channels, "collect", side_effect=FileNotFoundError("secret")):
            result = observer.observe({}, PRIMARY, "direct")
        self.assertEqual(result["gaps"][0]["stage"], "descriptors")
        self.assertNotIn("secret", str(result))
        self.assertIn("incomplete-observation", result["blockers"])
        self.assertEqual(result["roles"], [])
