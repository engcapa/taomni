"""Synthetic images only. Real Core checks use the isolated release build."""
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase

from bundle_identity import UNKNOWN, TYPES
from release_identity import compare_images, dependencies, installer_payloads, updater_key


class ReleaseIdentity(TestCase):
    def test_complete_extractions_require_the_same_verified_production_bytes(self):
        with TemporaryDirectory() as tmp:
            base = Path(tmp).resolve()
            image = base / "taomni.exe"
            image.write_bytes(self.app + UNKNOWN)
            msi, nsis = base / "msi", base / "nsis"
            for folder in (msi, nsis):
                folder.mkdir()
                (folder / image.name).write_bytes(self.app + TYPES[folder.name])
            verified = dict(production=sha256(image.read_bytes()).hexdigest(), qa=sha256(self.qa).hexdigest())
            items = installer_payloads(image, verified, msi, nsis)
            self.assertEqual(set(items), {"msi", "nsis"})
            self.assertTrue(all(x["desktop"] == verified["production"] for x in items.values()))
            for roots in ((msi, None), (msi, msi), (msi, base), (nsis, msi)):
                with self.assertRaises(ValueError):
                    installer_payloads(image, verified, *roots)
            for leak in ("taomni.exe.qa-identity.json", "chrome_elf.dll", "browser.taomni-plugin"):
                file = msi / leak
                file.write_bytes(b"unexpected")
                with self.assertRaises(ValueError):
                    installer_payloads(image, verified, msi, nsis)
                file.unlink()
            for field in ("qa", "production"):
                swapped = {**verified, field: verified["qa" if field == "production" else "production"]}
                with self.assertRaisesRegex(ValueError, "Different production"):
                    installer_payloads(image, swapped, msi, nsis)
            image.write_bytes(self.qa + UNKNOWN)
            with self.assertRaisesRegex(ValueError, "Different production"):
                installer_payloads(image, verified, msi, nsis)

    def setUp(self):
        self.digest = "1" * 64
        self.public = "A" * 128
        self.updater = "X" * 128
        self.record = dict(workbench=dict(sha256=self.digest, public=self.public),
                           site=5018, tls=5015, reject=5014, proxy=5016)
        self.app = self.updater.encode()
        self.qa = self.app + f"{self.digest}:{self.public}:5018:5015:5014:5016".encode()

    def test_positive_control_requires_the_exact_digest_key_and_ordered_ports(self):
        compare_images(self.app, self.qa, self.record, self.updater)
        for control in [self.app, self.qa[:-1], self.qa.replace(b"5018:5015", b"5015:5018")]:
            with self.assertRaisesRegex(ValueError, "QA control"):
                compare_images(self.app, control, self.record, self.updater)
        with self.assertRaisesRegex(ValueError, "ports"):
            compare_images(self.app, self.qa, dict(self.record, site=5015), self.updater)
        with self.assertRaisesRegex(ValueError, "Separate updater"):
            compare_images(self.app, self.qa, self.record, self.public)

    def test_missing_updater_and_partial_qa_leaks_are_rejected(self):
        for marker in (self.public, self.digest):
            for encoding in ("ascii", "utf-16-le"):
                with self.assertRaisesRegex(ValueError, "Disposable QA"):
                    compare_images(self.app + marker.encode(encoding), self.qa, self.record, self.updater)
        for app, qa in [(b"missing", self.qa), (self.app, self.qa[len(self.app):])]:
            with self.assertRaisesRegex(ValueError, "updater public key"):
                compare_images(app, qa, self.record, self.updater)

    def test_imports_require_a_real_listing_and_reject_case_insensitive_cef(self):
        expected = dependencies(b" KERNEL32.DLL\r\n  wintrust.dll\r\n")
        self.assertEqual(expected, dependencies(b"WinTrust.DLL\n KERNEL32.dll\n"))
        with self.assertRaisesRegex(ValueError, "No usable"):
            dependencies(b"No report")
        for dll in [b"chrome_elf.dll", b"LiBCef.dLL", b"taomni_browser.dll"]:
            with self.assertRaisesRegex(ValueError, "CEF dependency"):
                dependencies(b"    kernel32.dll\r\n   " + dll + b"\r\n")

    def test_windows_overlay_cannot_select_a_different_release_identity(self):
        config = dict(identifier="com.taomni.app", bundle=dict(createUpdaterArtifacts=True),
                      plugins=dict(updater=dict(pubkey=self.updater)))
        self.assertEqual(updater_key(config, dict(bundle=dict(resources=[]))), self.updater)
        for change in [dict(identifier="com.taomni.app.qa"), dict(bundle=dict(createUpdaterArtifacts=False)),
                       dict(plugins=dict(updater=dict(pubkey=self.public)))]:
            with self.assertRaisesRegex(ValueError, "Windows signing override"):
                updater_key(config, change)
