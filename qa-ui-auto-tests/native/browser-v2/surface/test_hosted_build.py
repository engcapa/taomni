"""Check the hosted CEF build contract without downloading or executing anything."""
from pathlib import Path
import plistlib
import struct
import tempfile
import unittest
from unittest.mock import patch

from hosted_build import HOSTS, SURFACE, PINS, fetch
from bundle_inventory import inventory, inspect_binary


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

    def test_binary_architecture_and_type(self):
        with tempfile.TemporaryDirectory() as scratch:
            path = Path(scratch) / "image"
            self.executable(path, cpu=0x01000007, kind=6)
            inspect_binary(path, "macosx64", library=True)
            for sdk, lib in [("macosarm64", True), ("macosx64", False), ("linux64", True)]:
                with self.assertRaises(ValueError):
                    inspect_binary(path, sdk, library=lib)
            path.write_bytes(b"short")
            with self.assertRaises(ValueError):
                inspect_binary(path, "linux64", library=False)

    def test_macos_requires_main_framework_and_all_helpers(self):
        with tempfile.TemporaryDirectory() as scratch:
            root = Path(scratch).resolve()
            name = "taomni_cef_qa"
            main = root / (name + ".app") / "Contents"
            frameworks = main / "Frameworks"
            identifier = "com.taomni.app.qa.cefsurface"
            self.app(main, name, identifier)
            for suffix in ["", " (GPU)", " (Alerts)", " (Plugin)", " (Renderer)"]:
                with self.assertRaises(ValueError):
                    inventory(root, "macosarm64")
                helper = name + " Helper" + suffix
                helper_dir = frameworks / (helper + ".app") / "Contents"
                role = "." + suffix[2:-1].lower() if suffix else ""
                self.app(helper_dir, helper, identifier + ".helper" + role)
            self.app(helper_dir, helper, identifier + ".helper.gpu")
            with self.assertRaisesRegex(ValueError, "bundle identity"):
                inventory(root, "macosarm64")
            self.app(helper_dir, helper, identifier + ".helper.renderer")
            title = "Chromium Embedded Framework"
            bundle = frameworks / (title + ".framework")
            version = bundle / "Versions/A"
            self.executable(version / title, cpu=0x0100000C, kind=6)
            for directory in ["Resources", "Libraries"]:
                (version / directory).mkdir()
            try:
                for member in ["Resources", "Libraries", title]:
                    (bundle / member).symlink_to(Path("Versions/A") / member, target_is_directory=member != title)
                (bundle / "Versions/Current").symlink_to("A", target_is_directory=True)
            except OSError as error:
                if getattr(error, "winerror", None) == 1314:
                    self.skipTest("symlinks require a POSIX runner or Windows developer mode")
                raise
            self.assertEqual(len(inventory(root, "macosarm64")), 7)
            with self.assertRaisesRegex(ValueError, "Mach-O"):
                inventory(root, "macosx64")
            (bundle / "Resources").unlink()
            (bundle / "Resources").symlink_to("Versions/A/Libraries", target_is_directory=True)
            with self.assertRaisesRegex(ValueError, "alias"):
                inventory(root, "macosarm64")

    def app(self, contents, name, identifier):
        self.executable(contents / "MacOS" / name, cpu=0x0100000C, kind=2)
        (contents / "Info.plist").write_bytes(plistlib.dumps({
            "CFBundlePackageType": "APPL", "CFBundleExecutable": name,
            "CFBundleIdentifier": identifier, "LSUIElement": True,
        }))

    @staticmethod
    def executable(path: Path, *, cpu=None, kind=3):
        path.parent.mkdir(parents=True, exist_ok=True)
        header = bytearray(64)
        if cpu is None:
            header[:7] = b"\x7fELF\x02\x01\x01"
            struct.pack_into("<HH", header, 16, kind, 62)
        else:
            struct.pack_into("<IIII", header, 0, 0xFEEDFACF, cpu, 0, kind)
        path.write_bytes(header)
        path.chmod(0o700)
