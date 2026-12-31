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


class MetalTests(unittest.TestCase):
    control = dict(exitCode=0, readbackPassed=True, step="complete", deviceCount=1, registryId=99,
                   redPixels=400000, whitePixels=400000, mac2=True, model="MacBookPro14,3")

    def test_native_readback_cannot_override_angle_requirements(self):
        from mac_graphics import blockers

        self.assertEqual(blockers(self.control), [])
        self.assertEqual(blockers(dict(self.control, model="Macmini6,2", mac2=False)),
                         ["angle-model", "angle-mac2"])
        self.assertEqual(blockers(dict(self.control, model="Macmini8,1")), [])
        self.assertEqual(blockers(dict(self.control, model="MacBookPro12,1")), ["angle-model"])
        self.assertEqual(blockers(dict(self.control, model="VirtualMac2,1", mac2=False)),
                         ["angle-mac2"])

    def test_only_confirmed_missing_macos_capabilities_skip_the_lifecycle(self):
        from hosted_build import check_blank
        from mac_graphics import assess

        missing = dict(self.control, exitCode=1, step="no-metal-device", deviceCount=0,
                       registryId=0, redPixels=0, whitePixels=0, readbackPassed=False, mac2=False)
        for sdk, control, reasons in (
                ("macosx64", dict(self.control, model="Macmini6,2", mac2=False), ["angle-model", "angle-mac2"]),
                ("macosarm64", dict(self.control, mac2=False), ["angle-mac2"]),
                ("macosarm64", missing, ["no-metal-device"])):
            record = dict(system="Darwin", graphics="angle", cefLaunched=False, metal=control,
                          passed=False, completed=["native_inventory"])
            with self.subTest(sdk=sdk, reasons=reasons), tempfile.TemporaryDirectory() as folder:
                summary = Path(folder) / "summary.md"
                with patch("hosted_blank.run", side_effect=lambda *_: assess(control)), \
                        patch.dict("os.environ", GITHUB_STEP_SUMMARY=str(summary)):
                    self.assertFalse(check_blank(None, None, sdk, record))
                self.assertEqual(record["macosAngle"], dict(status="unavailable", blocksRelease=False,
                                                            reasons=reasons))
                self.assertIn(", ".join(reasons), summary.read_text("utf8"))
                self.assertFalse(record["passed"] or record["cefLaunched"])
                self.assertEqual(record["completed"], ["native_inventory"])

    def test_unavailable_never_masks_mac_failures_or_other_platforms(self):
        from hosted_build import check_blank
        from mac_graphics import AngleUnavailable, assess

        metal = dict(self.control, mac2=False)
        for changes in ({"redPixels": 0}, {"exitCode": 1}, {"registryId": 0}, {"mac2": None},
                        {"step": "no-metal-device"}, {"step": "allocation"}):
            with self.subTest(changes=changes), self.assertRaises(ValueError) as failure:
                assess(dict(metal, **changes))
            self.assertNotIsInstance(failure.exception, AngleUnavailable)
        base = dict(system="Darwin", graphics="angle", cefLaunched=False, metal=metal, completed=[])
        with patch("hosted_blank.run", side_effect=lambda *_: assess(metal)):
            for changes in ({"system": "Linux"}, {"graphics": "cpu-blank"}, {"cefLaunched": True},
                            {"blank": {}}, {"blankRuns": []}):
                record = {**base, **changes}
                with self.subTest(changes=changes), self.assertRaises(AngleUnavailable):
                    check_blank(None, None, "macosx64", record)
                self.assertNotIn("macosAngle", record)
            with self.assertRaises(AngleUnavailable):
                check_blank(None, None, "linux64", base)
        with patch("hosted_blank.run", side_effect=ValueError("angle-mac2")), self.assertRaises(ValueError):
            check_blank(None, None, "macosx64", base)
        with patch("hosted_blank.run"):
            self.assertTrue(check_blank(None, None, "macosarm64", base))
            self.assertEqual(base["completed"], ["blank_lifecycle"])

    def test_bad_readback_or_abnormal_exit_is_fatal(self):
        from mac_graphics import blockers

        for field, bad in (("exitCode", 2), ("deviceCount", 0), ("registryId", 0),
                           ("redPixels", 399999), ("whitePixels", 0), ("readbackPassed", False)):
            with self.subTest(field=field):
                self.assertIn("metal-readback", blockers(dict(self.control, **{field: bad})))

    @patch("mac_graphics.subprocess.check_output")
    def test_only_the_observed_gpu_and_default_intel_device_can_supply_work(self, ioreg):
        from mac_graphics import sample_intel, verified_intel

        queue = {"IOObjectClass": "IGAccelCommandQueue", "IORegistryEntryID": 123,
                 "IOUserClientCreator": "pid 420, other", "lastSubmittedTime": 100,
                 "accumulatedGPUTime": 10}
        device = {"IOObjectClass": "IntelAccelerator", "IORegistryEntryID": 99,
                  "IORegistryEntryChildren": [queue]}
        control = dict(self.control, kind="intel", hypervisor=False)
        flags = b"--use-gl=angle --use-angle=metal"
        helpers = {42: {"role": "gpu"}}

        def inspect(command=flags):
            ioreg.return_value = plistlib.dumps([device])
            helpers[42]["metal"] = sample_intel(42, command)
            return verified_intel(control, helpers)

        self.assertFalse(inspect())
        self.assertEqual(helpers[42]["metal"]["queues"], [])
        queue["IOUserClientCreator"] = "pid 42, GPU"
        self.assertTrue(inspect())
        self.assertFalse(inspect(b"--use-gl=disabled"))
        self.assertFalse(inspect(flags + b" --use-angle=swiftshader"))
        self.assertTrue(inspect())
        for field, bad in (("hypervisor", True), ("hypervisor", None), ("kind", "paravirtual"),
                           ("registryId", 98), ("mac2", False)):
            with self.subTest(field=field):
                self.assertFalse(verified_intel(dict(control, **{field: bad}), helpers))
        self.assertFalse(verified_intel(control, {**helpers, 43: {"role": "gpu"}}))
        for field in ("accumulatedGPUTime", "lastSubmittedTime", "IORegistryEntryID"):
            with self.subTest(field=field), patch.dict(queue, {field: 0}):
                self.assertFalse(inspect())
        ioreg.side_effect = OSError()
        self.assertFalse(inspect())
