"""The offline SDK controller belongs to the linked QA desktop."""
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import build_owner
import desktop_box
import desktop_support
import offline


class DesktopSupport(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.base = Path(folder.name).resolve()
        self.desktop = self.base / "taomni"
        self.control = build_owner.harness()
        self.support = desktop_support.prepare(self.base, build_owner.OWNER_SCRIPTS, self.control)
        self.root = self.support.root

    def test_two_opens_use_staged_code_and_separate_output(self):
        runtime = self.base / "installed"
        resources = self.base / "resources"
        runtime.mkdir(mode=0o700)
        resources.mkdir()
        self.assertEqual(self.support.control, self.control)
        self.assertEqual(set(self.support.config), desktop_support.CONFIG)
        self.assertFalse(os.path.lexists(self.root / "state"))
        for name in ("first", "next"):
            work = self.base / name
            work.mkdir(mode=0o700)
            with (patch.object(offline, "private_mounts", side_effect=AssertionError),
                  patch.object(build_owner, "harness", side_effect=AssertionError),
                  patch.object(desktop_box, "displays", return_value=([], {})),
                  patch.object(desktop_box, "system")):
                cmd = desktop_box.desktop_command(self.desktop, resources, work, runtime, support=self.support)
            index = cmd.index("/opt/input")
            self.assertEqual(cmd[index-2:index], ["--ro-bind", str(self.root)])
            state = cmd.index("/opt/state")
            self.assertEqual(cmd[state-2:state], ["--bind", str(work / "input/state")])
            self.assertEqual(list((work / "input").iterdir()), [work / "input/state"])

    def test_same_content_replacement(self):
        path = self.root / "harness/desktop_control.py"
        copy = self.base / "copy"
        copy.write_bytes(path.read_bytes())
        copy.chmod(0o400)
        os.replace(copy, path)
        with self.assertRaises(ValueError):
            self.support.verify(self.desktop)

    def test_cross_desktop_or_reuse(self):
        with self.assertRaises(ValueError):
            self.support.verify(self.base / "different" / "taomni")
        with self.assertRaises(FileExistsError):
            desktop_support.prepare(self.base, build_owner.OWNER_SCRIPTS, self.control)

    def test_mount_must_be_empty(self):
        for name in ("empty-gio", "images"):
            path = self.root / name / "extra"
            path.write_bytes(b"unexpected")
            with self.assertRaises(ValueError):
                desktop_support.inspect(self.root)
            path.unlink()
        (self.root / "state").mkdir()
        with self.assertRaises(ValueError):
            desktop_support.inspect(self.root)

    def test_changed_configuration(self):
        (self.root / "nsswitch.conf").write_bytes(b"hosts: files dns\n")
        with self.assertRaises(ValueError):
            self.support.verify(self.desktop)

    def test_linked_files(self):
        path = self.root / "hosts"
        old = self.base / "alias"
        os.link(path, old)
        with self.assertRaises(ValueError):
            desktop_support.inspect(self.root)
        path.unlink()
        path.symlink_to(old)
        with self.assertRaises(ValueError):
            desktop_support.inspect(self.root)
