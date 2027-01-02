"""Offline release contract tests. These do not claim an Apple signing receipt."""
from __future__ import annotations

import hashlib
import json
from pathlib import Path
import plistlib
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import portable as release
from portable import posix
import windows


class RuntimeTest(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.root = Path(work.name).resolve()
        self.runtime = self.root / "runtime"
        self.runtime.mkdir()
        self.index = self.root / "cef-index.json"

    def test_diagnostic_helper_never_accepts_an_ordinary_role_or_device_override(self):
        binary = self.root / "policy"
        source = Path(__file__).with_name("diagnostic_policy_test.cc")
        subprocess.run(["c++", "-std=c++20", "-Wall", "-Wextra", "-Werror",
                        "-I", release.NATIVE, source, "-o", binary], check=True)
        subprocess.run([binary], check=True)

    def test_release_and_media_builds_reject_qualification_controls(self):
        sdk = self.root / "sdk"
        self.write(sdk / "include/cef_version.h", b"contract")
        for label, flags, reason in (
            ("release", ["TAO_POSIX_RELEASE", "TAO_QA_MEDIA_SOURCE"], "cannot include comparison"),
            ("media", ["TAO_QA_MEDIA_SOURCE", "TAO_QA_FAILURE_PROBES"], "synthetic media"),
            ("media-dock", ["TAO_QA_MEDIA_SOURCE", "TAO_VIEWS_DOCK_PROTOTYPE"], "synthetic media"),
            ("release-dock", ["TAO_POSIX_RELEASE", "TAO_VIEWS_DOCK_PROTOTYPE"], "cannot include comparison"),
        ):
            with self.subTest(label=label):
                result = subprocess.run([
                    "cmake", "-S", release.NATIVE, "-B", self.root / label, f"-DCEF_ROOT={sdk}",
                    "-DCMAKE_BUILD_TYPE=Release", "-DTAO_POSIX_CANDIDATE=ON", "-DUSE_SANDBOX=ON",
                    *(f"-D{flag}=ON" for flag in flags),
                ], text=True, capture_output=True)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(reason, result.stderr)

    def test_windows_uses_the_pinned_public_shape_without_comparison_ports(self):
        self.write(self.runtime / "taomni_browser.dll", b"comparison")
        record = {"cef": "158.0.7", "files": {"taomni_browser.dll": {
            "sha256": hashlib.sha256(b"comparison").hexdigest(), "bytes": 10}}}
        for platform in ("windows-x86_64", "windows-aarch64"):
            self.assertEqual(release.inventory(self.runtime, platform),
                             json.dumps(record, separators=(",", ":"), sort_keys=True).encode())
        with self.assertRaisesRegex(ValueError, "differs from the approved"):
            windows.public_index(self.runtime)

    def test_linux_both_architectures_reject_a_substituted_or_incomplete_inventory(self):
        self.write(self.runtime / posix.APP, b"app")
        self.write(self.runtime / "chrome-sandbox", b"unexpected")
        for platform in ("linux-aarch64", "linux-x86_64"):
            with self.assertRaisesRegex(ValueError, "unrecognized Linux SDK"):
                release.inventory(self.runtime, platform)
        self.assertTrue(posix.executable(posix.APP))
        self.assertFalse(posix.executable("libcef.so"))
        self.assertFalse(posix.executable("locales/en-US.pak"))

    @staticmethod
    def write(path, data):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)

    def apple_fixture(self):
        host = "taomni-plugin-tao-browser"
        macho = bytes.fromhex("cffaedfe0c000001")
        self.write(self.root / host, macho)
        self.write(self.root / "module.json", json.dumps({"entry": {"host": host}}).encode())
        self.sdk = self.root / "sdk"
        for member, data in ((posix.FRAMEWORK, macho), ("Libraries/libEGL.dylib", macho),
                             ("Resources/Info.plist", b"framework info")):
            self.write(self.sdk / "Release" / f"{posix.FRAMEWORK}.framework" / member, data)
        for name in ("CREDITS.html", "LICENSE.txt"):
            self.write(self.sdk / name, b"vendor")
        for name, source in release.vendor("darwin-aarch64", self.sdk):
            self.write(self.runtime / name, source.read_bytes())
        self.framework = self.runtime / posix.CEF_DIR
        for diagnostic in (False, True):
            for bundle, name, identifier in posix.mac_bundles(posix.RELEASE_IDENTIFIER, diagnostic=diagnostic):
                self.write(self.runtime / bundle / "Contents/MacOS" / name, macho)
                self.write(self.runtime / bundle / "Contents/Info.plist", plistlib.dumps({
                    "CFBundleIdentifier": identifier, "CFBundleExecutable": name, "LSUIElement": True,
                    "CFBundlePackageType": "APPL", "NSCameraUsageDescription": "camera",
                    "NSMicrophoneUsageDescription": "microphone",
                }))
        self.index.write_bytes(release.inventory(self.runtime, "darwin-aarch64"))

    def test_mac_inventory_rejects_foreign_helpers_and_vendor_replacements(self):
        self.apple_fixture()
        release.verify("darwin-aarch64", self.sdk, self.root)
        record = json.loads(self.index.read_bytes())
        self.assertEqual(record.keys(), {"schema", "cef", "platform", "files"})
        self.assertEqual((record["schema"], record["platform"], record["cef"]),
                         (3, "darwin-aarch64", posix.CEF))
        self.assertEqual(sum(f["executable"] for f in record["files"].values()), 14)
        extra = self.runtime / posix.FRAMEWORKS / "tao_browser Helper.app/Contents/MacOS/other"
        self.write(extra, b"other")
        self.index.write_bytes(release.inventory(self.runtime, "darwin-aarch64"))
        with self.assertRaisesRegex(ValueError, "unexpected CEF resources"):
            release.verify("darwin-aarch64", self.sdk, self.root)
        extra.unlink()
        self.write(self.framework / "Versions/A/Libraries/libEGL.dylib", b"other")
        self.index.write_bytes(release.inventory(self.runtime, "darwin-aarch64"))
        with self.assertRaisesRegex(ValueError, "unexpected SDK bytes"):
            release.verify("darwin-aarch64", self.sdk, self.root)

    def test_only_exact_aliases_can_be_flattened_or_recreated(self):
        self.apple_fixture()
        for name, relative in posix.ALIASES.items():
            (self.framework / name).symlink_to(relative)
        posix.flatten(self.runtime)
        self.assertEqual(release.inventory(self.runtime, "darwin-aarch64"), self.index.read_bytes())
        with self.assertRaisesRegex(ValueError, "invalid framework link"):
            with posix.framework_links(self.runtime):
                self.assertEqual(sum(p.is_symlink() for p in self.runtime.rglob("*")), 4)
                alias = self.framework / "Libraries"
                alias.unlink()
                alias.symlink_to("Versions/A/Resources")
        self.assertFalse(any(p.is_symlink() for p in self.runtime.rglob("*")))
        foreign = self.runtime / "shortcut"
        foreign.symlink_to(self.sdk)
        with self.assertRaisesRegex(ValueError, "indirect CEF resource"):
            with posix.framework_links(self.runtime):
                self.fail("unexpected link accepted")
        with self.assertRaisesRegex(ValueError, "indirect browser resource"):
            release.inventory(self.runtime, "darwin-aarch64")

    def test_signing_failure_removes_aliases_and_never_updates_the_index(self):
        self.apple_fixture()
        unsigned = self.index.read_bytes()
        with patch.object(subprocess, "run", side_effect=subprocess.CalledProcessError(1, "codesign")):
            with self.assertRaises(subprocess.CalledProcessError):
                release.sign_macos("darwin-aarch64", self.root, "A" * 40, "--timestamp")
        self.assertFalse(any(p.is_symlink() for p in self.runtime.rglob("*")))
        self.assertEqual(self.index.read_bytes(), unsigned)

    def test_diagnostic_identity_and_single_framework_are_mandatory(self):
        self.apple_fixture()
        diagnostic = self.runtime / posix.DIAGNOSTIC
        info = diagnostic / posix.APP_DIR / "Contents/Info.plist"
        signed = info.read_bytes()
        for key, bad in [("CFBundleIdentifier", posix.RELEASE_IDENTIFIER),
                         ("NSMicrophoneUsageDescription", True)]:
            values = plistlib.loads(signed)
            values[key] = bad
            info.write_bytes(plistlib.dumps(values))
            self.index.write_bytes(release.inventory(self.runtime, "darwin-aarch64"))
            with self.assertRaisesRegex(ValueError, "unexpected signed browser identity"):
                release.verify("darwin-aarch64", self.sdk, self.root)
        info.write_bytes(signed)
        with posix.framework_links(self.runtime):
            with self.assertRaisesRegex(RuntimeError, "cancelled"):
                with posix.diagnostic_framework(self.runtime):
                    raise RuntimeError("cancelled")
            self.assertFalse((diagnostic / posix.CEF_DIR).exists())
        duplicate = diagnostic / posix.CEF_VERSION / posix.FRAMEWORK
        self.write(duplicate, b"untrusted")
        self.index.write_bytes(release.inventory(self.runtime, "darwin-aarch64"))
        with self.assertRaisesRegex(ValueError, "unexpected CEF resources"):
            release.verify("darwin-aarch64", self.sdk, self.root)
        with posix.framework_links(self.runtime):
            with self.assertRaisesRegex(ValueError, "duplicate diagnostic framework"):
                with posix.diagnostic_framework(self.runtime):
                    self.fail("duplicate framework accepted")
        self.assertEqual(duplicate.read_bytes(), b"untrusted")

    def test_valid_but_foreign_signing_identity_is_refused(self):
        def signed_by_other(args, **kwargs):
            if "-d" in args:
                Path(args[2].split("=", 1)[1] + "0").write_bytes(b"foreign certificate")
        with patch.object(subprocess, "run", side_effect=signed_by_other):
            with self.assertRaisesRegex(ValueError, "signing identity"):
                release.check_signature(self.runtime, "A" * 40)

    def test_nested_signatures_are_included_in_the_final_flat_index(self):
        self.apple_fixture()
        signed = []
        checked = []

        certificate = hashlib.sha1(b"test identity").hexdigest().upper()

        def codesign(args, check, **options):
            self.assertTrue(check)
            self.assertEqual(args[0], "/usr/bin/codesign")
            posix.validate_aliases(self.runtime, bundle_only=True)
            path = Path(args[-1])
            diagnostic = self.runtime / posix.DIAGNOSTIC in path.parents
            if diagnostic:
                posix.validate_aliases(self.runtime / posix.DIAGNOSTIC, bundle_only=True)
                self.assertEqual((self.runtime / posix.DIAGNOSTIC / posix.CEF_VERSION /
                                  "Libraries/libEGL.dylib").read_bytes(), b"signed library")
            if "-d" in args:
                self.assertTrue(args[2].startswith("--extract-certificates="))
                Path(args[2].split("=", 1)[1] + "0").write_bytes(b"test identity")
                return
            if "--verify" in args:
                self.assertTrue({"--deep", "--strict", "--all-architectures"} <= set(args))
                checked.append(path)
                return
            self.assertIn(certificate, args)
            self.assertIn("--timestamp", args)
            signed.append(path)
            if path.suffix == ".app":
                entitlements = plistlib.loads(Path(args[args.index("--entitlements") + 1]).read_bytes())
                for key in ("camera", "audio-input"):
                    self.assertEqual(bool(entitlements.get("com.apple.security.device." + key)),
                                     not diagnostic and path.stem in (posix.APP, posix.APP + " Helper"))
                self.write(path / "Contents/_CodeSignature/CodeResources", b"seal")
            elif path.suffix == ".framework":
                self.write(path / "Versions/A/_CodeSignature/CodeResources", b"seal")
            else:
                self.write(path, b"signed library")

        with patch.object(subprocess, "run", side_effect=codesign):
            release.sign_macos("darwin-aarch64", self.root, certificate, "--timestamp")
        self.assertEqual(signed[:2], [self.framework / "Versions/A/Libraries/libEGL.dylib", self.framework])
        self.assertEqual(len(checked), 14)
        self.assertEqual(signed, checked)
        self.assertEqual(checked[7], self.runtime / posix.APP_DIR)
        self.assertEqual(checked[-1], self.runtime / posix.DIAGNOSTIC / posix.APP_DIR)
        self.assertFalse((self.runtime / posix.DIAGNOSTIC / posix.CEF_DIR).exists())
        self.assertFalse(any(p.is_symlink() for p in self.runtime.rglob("*")))
        self.assertEqual(self.index.read_bytes(), release.inventory(self.runtime, "darwin-aarch64"))
        files = json.loads(self.index.read_bytes())["files"]
        self.assertEqual(sum(n.endswith("_CodeSignature/CodeResources") for n in files), 13)
        self.assertEqual(files[posix.CEF_VERSION + "Libraries/libEGL.dylib"]["sha256"],
                         hashlib.sha256(b"signed library").hexdigest())


if __name__ == "__main__":
    unittest.main()
