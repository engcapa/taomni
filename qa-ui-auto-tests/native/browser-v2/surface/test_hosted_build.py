"""Check the hosted CEF build contract without downloading or executing anything."""
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from hosted_build import HOSTS, SURFACE, PINS, fetch, inventory


class HostedBuildTests(unittest.TestCase):
    def test_verified_sdk_for_every_host(self):
        self.assertTrue((SURFACE / "engine_link.cc").is_file())
        self.assertEqual(set(HOSTS), set(PINS))
        with patch("hosted_build.subprocess.run") as run, patch("hosted_build.extract") as extract:
            for sdk in PINS:
                root = Path("cache")
                fetch(root, sdk)
                args = run.call_args.args[0]
                self.assertIn("=https", args)
                self.assertIn(str(PINS[sdk][0]), args)
                self.assertTrue(args[-1].startswith("https://cef-builds.spotifycdn.com/cef_binary_"))
                self.assertTrue(args[-1].endswith(f"_{sdk}_minimal.tar.bz2"))
                self.assertNotIn("+", args[-1])
                extract.assert_called_with(root, sdk, root / "verified", headers=False)

    def test_linux_missing_and_duplicate_surface_rejected(self):
        with tempfile.TemporaryDirectory() as scratch:
            root = Path(scratch).resolve()
            with self.assertRaises(ValueError):
                inventory(root, "linux64")
            self.executable(root / "taomni_cef_qa")
            self.assertEqual(len(inventory(root, "linux64")), 1)
            self.executable(root / "old/taomni_cef_qa")
            with self.assertRaises(ValueError):
                inventory(root, "linux64")

    def test_macos_requires_main_framework_and_all_helpers(self):
        with tempfile.TemporaryDirectory() as scratch:
            root = Path(scratch).resolve()
            name = "taomni_cef_qa"
            main = root / (name + ".app") / "Contents"
            frameworks = main / "Frameworks"
            self.executable(main / "MacOS" / name)
            self.executable(frameworks / "Chromium Embedded Framework.framework/Chromium Embedded Framework")
            for suffix in ["", " (GPU)", " (Alerts)", " (Plugin)", " (Renderer)"]:
                with self.assertRaises(FileNotFoundError):
                    inventory(root, "macosarm64")
                helper = name + " Helper" + suffix
                self.executable(frameworks / (helper + ".app") / "Contents/MacOS" / helper)
            self.assertEqual(len(inventory(root, "macosarm64")), 7)
            self.assertEqual(inventory(root, "macosarm64"), inventory(root, "macosx64"))

    @staticmethod
    def executable(path: Path):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(b"fixture")
        path.chmod(0o700)
