"""The sealed resource set is required before and after each offline CEF session."""
import json
from pathlib import Path
import os
import tempfile
import unittest
from unittest.mock import Mock, patch

import receipt_replay

from control import admit
from control_review import review
from control_scenarios import accepted, actions
import offline_profile as profile
from test_control_admission import pending
from test_control_review import complete, model_zygote
from test_control_scenarios import result


@model_zygote
class PrivateDesktop(unittest.TestCase):
    def test_no_extra_aliases_or_synthetic_network_names(self):
        files = profile.configuration("test-node.local")
        self.assertEqual(files, {
            "hosts": b"127.0.0.1 localhost test-node.local\n::1 localhost test-node.local\n",
            "nsswitch.conf": b"hosts: files\n",
        })
        self.assertEqual(profile.configuration("LOCALHOST")["hosts"], b"127.0.0.1 localhost\n::1 localhost\n")
        for bad in ("", "-invalid", "qa.INVALID", "0.0.0.0", "127.1", "0x7f000001",
                    ".local", "two..labels", "two names", "#comment", "a\n1.2.3.4 bad",
                    "a\0b", "a" * 64, "a." * 127 + "a", "user/name", "ab:cd"):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                profile.configuration(bad)

    def test_each_binding_is_required_and_read_only(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            modules = root / "empty-gio"
            # Model the sealed directory after the namespace bind, never
            # modify the machine's GLib modules or resolver configuration.
            with (patch.object(profile, "ETC", root), patch.object(profile, "MODULES", modules),
                  patch.object(profile.socket, "gethostname", return_value="host"),
                  patch.object(profile.os, "statvfs") as status):
                modules.mkdir(mode=0o700)
                for name, data in profile.configuration("host").items():
                    (root / name).write_bytes(data)
                    (root / name).chmod(0o600)
                status.return_value.f_flag = 0
                with self.assertRaisesRegex(ValueError, "unexpected-offline-mount"):
                    profile.observe()
                status.return_value.f_flag = os.ST_RDONLY
                self.assertTrue(profile.valid(profile.observe()))
                (modules / "one").touch()
                self.assertIsNone(profile.after_cleanup())
                (modules / "one").unlink()
                conf = root / "nsswitch.conf"
                conf.write_bytes(b"hosts: other\n")
                self.assertIsNone(profile.after_cleanup())
                conf.write_bytes(b"hosts: files\n")
                conf.chmod(0o644)
                self.assertIsNone(profile.after_cleanup())
                conf.chmod(0o600)
                alias = root / "copy"
                alias.hardlink_to(conf)
                self.assertIsNone(profile.after_cleanup())
                alias.unlink()
                conf.rename(alias)
                conf.symlink_to(alias)
                self.assertIsNone(profile.after_cleanup())
                conf.unlink()
                self.assertIsNone(profile.after_cleanup())

    def test_replay_checks_the_profile_even_when_a_launch_was_refused(self):
        source = Mock()
        row = complete(True)
        row.update(packageSha256=receipt_replay.BASE_SHA, activeSha256="c" * 64,
                   backend="Xvfb", fixtureReleased=False)
        item = {"receipt": "a" * 64, "topology": "host"}
        source.read.return_value = json.dumps(row).encode()
        receipt_replay.case(source, "host", item, set(), "Xvfb")
        for key in ("offlineProfile", "endProfile"):
            broken = dict(row)
            del broken[key]
            source.read.return_value = json.dumps(broken).encode()
            with self.assertRaisesRegex(ValueError, "incomplete offline profile"):
                receipt_replay.case(source, "host", item, set(), "Xvfb")

    def test_malformed_or_missing_evidence_for_both_layouts(self):
        for host in (False, True):
            data = pending(host)
            good = data["offlineProfile"]
            for bad in (None, [], {}, dict(good, hosts="files dns"), dict(good, hosts=True),
                        dict(good, readOnlyFiles=2.0), dict(good, readOnlyFiles=1),
                        dict(good, desktopModules=1), dict(good, desktopModules=False), dict(good, other=True)):
                self.assertFalse(admit(dict(data, offlineProfile=bad)))
                self.assertIn("unauthorized-fixture", review(dict(complete(host), offlineProfile=bad)))
                reasons = review(dict(complete(host), endProfile=bad))
                self.assertIn("shutdown-offline-profile", reasons)
                self.assertNotIn("unauthorized-fixture", reasons)
            layout = "host" if host else "direct"
            for case in actions(layout):
                for key in ("offlineProfile", "endProfile"):
                    record = result(layout, case)
                    del record[key]
                    self.assertFalse(accepted(record, layout, case))
