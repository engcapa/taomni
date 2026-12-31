"""Linux-only release observation must stay inside an empty private desktop."""

from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from bv2_x11 import sandbox


class Sandbox(unittest.TestCase):
    def setUp(self):
        self.temp = TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name).resolve()
        self.program = self.root / "taomni"
        self.program.touch()
        for sub in ("resources", "results", "observer"):
            (self.root / sub).mkdir()

    def command(self, **kw):
        return sandbox(self.program, self.root / "observer", self.root / "results", **kw)

    def test_closed_desktop_has_exactly_one_host_output(self):
        cmd = self.command()
        self.assertIn("--clearenv", cmd)
        self.assertIn("--unshare-all", cmd)
        self.assertIn("--die-with-parent", cmd)
        self.assertNotIn("--share-net", cmd)
        self.assertNotIn("--dev-bind", cmd)
        self.assertNotIn("/", cmd)
        self.assertEqual(cmd[cmd.index("--cap-drop") + 1], "ALL")
        self.assertEqual(cmd.count("--bind"), 1)
        i = cmd.index("--bind")
        self.assertEqual(cmd[i+1:i+3], [str(self.root / "results"), "/output"])
        mounts = {cmd[i+1] for i, flag in enumerate(cmd) if flag == "--tmpfs"}
        self.assertTrue({"/tmp", "/home", "/run"} <= mounts)
        payload = {cmd[i+2] for i, flag in enumerate(cmd)
                   if flag == "--ro-bind" and cmd[i+2].startswith("/opt/qa/")}
        self.assertEqual(payload, {"/opt/qa/taomni", "/opt/qa/resources"})

    def test_keep_bookmark_helper_requirement(self):
        with self.assertRaises(ValueError):
            self.command(with_rdp=True)
        (self.root / "rdp-probe").touch()
        self.assertIn("/opt/qa/rdp-probe", self.command(with_rdp=True))

    def test_redirected_payload_and_observer_are_refused(self):
        for name in ("taomni", "resources", "results", "observer"):
            with self.subTest(name=name):
                path = self.root / name
                target = self.root / (name + "-other")
                path.rename(target)
                path.symlink_to(target)
                with self.assertRaises(ValueError):
                    self.command()
                path.unlink()
                target.rename(path)

    def test_no_shared_home_or_unchecked_sysroot(self):
        with self.assertRaises(ValueError):
            self.command(usr=Path("/"))
        with self.assertRaises(ValueError):
            self.command(fonts=self.root)
        with self.assertRaises(ValueError):
            self.command(usr=Path("relative/path/usr"))
        with self.assertRaises(ValueError):
            sandbox(self.program, self.root / "observer", self.root / "observer")
