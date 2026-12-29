"""Synthetic checks for the historical Debian control. No install or GUI."""
from pathlib import Path, PurePosixPath
import tempfile
from unittest import TestCase
from unittest.mock import patch

import linux_deb as deb


class DebianControlTests(TestCase):
    def test_empty_overlay_only_covers_usr_parents(self):
        entries = ["./usr/share/sub/archive", "usr/bin/program", "./etc/raw", "usr/bin"]
        self.assertEqual(deb.parent_directories(entries), set(map(
            PurePosixPath, ["usr", "usr/share", "usr/share/sub", "usr/bin"])))

    def test_no_absolute_or_parent_names(self):
        for name in ["/usr/bin/other", "./usr/../../other", "../folder", "/etc/config"]:
            with self.subTest(name=name), self.assertRaisesRegex(ValueError, "invalid package"):
                deb.parent_directories([name])

    def test_forbid_developer_or_existing_installation(self):
        for uid, exists in ((0, False), (1102, True)):
            with self.subTest(uid=uid), patch.object(deb.platform, "system", return_value="Linux"), \
                 patch.object(deb.platform, "machine", return_value="x86_64"), \
                 patch.object(deb.os, "getuid", return_value=uid, create=True), \
                 patch.object(deb.os.path, "lexists", return_value=exists), self.assertRaises(ValueError):
                deb.require_clean_base()

    def test_only_evidence_directory_writable_and_host_database_read_only(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            report = root / "report"
            command = deb.sandbox(root, report, None)
        self.assertIn("--clearenv", command)
        self.assertIn("--unshare-all", command)
        self.assertNotIn("--share-net", command)
        self.assertNotIn("--uid", command)
        self.assertNotIn("--dev-bind", command)
        self.assertNotIn("/", command)
        self.assertEqual(command.count("--bind"), 1)
        writable = command.index("--bind")
        self.assertEqual(command[writable + 1:writable + 3], [str(report), "/output"])
        database = command.index("/var/lib/dpkg")
        self.assertEqual(command[database - 1:database + 2], ["--ro-bind", "/var/lib/dpkg", "/db"])
        self.assertEqual(command[command.index("--tmp-overlay") + 1], "/usr")
        temporary = [command[i + 1] for i, arg in enumerate(command) if arg == "--tmpfs"]
        self.assertEqual(set(temporary), {"/run", "/tmp", "/home", "/var"})

    def test_only_explicit_signed_release_pairs(self):
        for kind in ("deb", "rpm", "AppImage"):
            for version in ("0.6.13", "0.6.14"):
                with self.subTest(version=version, kind=kind):
                    asset = deb.selected_asset(kind, version)
                    self.assertIn(asset, deb.PINS["v" + version]["assets"])
                    self.assertEqual(Path(asset).suffix, "." + kind)
        for args in (("rpm", "../0.6.13"), ("appimage", "0.6.14"), ("deb", "0.6.15")):
            with self.subTest(args=args), self.assertRaisesRegex(ValueError, "unknown release"):
                deb.selected_asset(*args)

    def test_rpm_parent_preparation_is_relative_and_rejects_traversal(self):
        for entry in ("./usr/bin/taomni", "/usr/bin/taomni", "usr/bin/taomni"):
            with self.subTest(entry=entry), patch.object(
                    deb.subprocess, "check_output", return_value=entry + "\n"):
                self.assertEqual(deb.package_parents(Path("a.rpm")),
                                 {PurePosixPath("usr"), PurePosixPath("usr/bin")})
        for entry in ("//usr/bin/program", "/usr/../etc/problem"):
            with self.subTest(entry=entry), patch.object(
                    deb.subprocess, "check_output", return_value=entry), self.assertRaises(ValueError):
                deb.package_parents(Path("b.rpm"))
