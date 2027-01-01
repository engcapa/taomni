"""Read-only post-run checks with disposable keys and tiny synthetic files."""
from hashlib import sha256
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase
from unittest.mock import patch
from zipfile import ZipFile

from endpoint_install import HOST, INDEX, PROOF, SIGNATURE, installation
from package_qa import MODULE, PLATFORM, PROFILE, QaSigner, _qa_envelope, canonical


def digest(data):
    return sha256(data).hexdigest()


class InstalledEvidence(TestCase):
    def setUp(self):
        self.run = Path(self.enterContext(TemporaryDirectory())).resolve()
        self.root = self.run / "native-appdata" / PROFILE / "plugins/tao-browser"
        self.first = self.root / "versions/0.1.0"
        self.upgrade = self.root / "versions/0.1.1-qa.1"
        self.signer = QaSigner()
        self.content = {f"file-{i}": b"x" for i in range(236)}
        names = digest("\n".join(sorted(self.content)).encode())
        self.enterContext(patch("endpoint_install.NAMES", names))
        self.public, self.initial = self.package(self.first)
        _, self.previous = self.package(self.upgrade)
        pointer = {"activeVersion": self.first.name, "previousVersion": self.upgrade.name}
        (self.root / "active.json").write_bytes(canonical(pointer))
        self.desktop = self.run / "desktop.exe"
        self.profile = self.run / "desktop.exe.qa-identity.json"
        self.pin = ":".join([self.initial, self.public, "5010", "5011", "5012", "5013"])
        self.build(self.pin)

    def build(self, pin):
        desktop = b"example\x00" + pin.encode()
        self.desktop.write_bytes(desktop)
        self.identity = dict(binary_sha256=digest(desktop), profile="release",
                             identifier=PROFILE, source_sha256="b" * 64)
        inputs = {"environment": {"TAOMNI_CEF_WORKBENCH_PIN": pin}}
        self.profile.write_bytes(canonical(dict(**self.identity, platform="Windows", build_inputs=inputs)))

    def package(self, directory, *, signer=None, host=b"sample"):
        manifest = dict(version=directory.name, id=MODULE, slug="tao-browser", platforms=[PLATFORM],
                        coreApiVersion="1", entry={"host": HOST}, permissions=["fs.dataDir", "network.egress"])
        runtime = {k: {"bytes": len(v), "sha256": digest(v)} for k, v in self.content.items()}
        index = dict(cef="158.0.7", files=runtime, site=5010, tls=5011, reject=5012, proxy=5013)
        files = {"module.json": canonical(manifest), HOST: host, "frontend/index.js": b"f",
                 INDEX: canonical(index), **{"runtime/" + k: v for k, v in self.content.items()}}
        files["SHA256SUMS"] = "".join(f"{digest(v)}  {k}\n" for k, v in sorted(files.items())).encode()
        path = directory / PROOF
        path.parent.mkdir(parents=True, exist_ok=True)
        with ZipFile(path, "w") as archive:
            for k, v in files.items():
                item = directory / k
                item.parent.mkdir(parents=True, exist_ok=True)
                item.write_bytes(v)
                archive.writestr(k, v)
        package = digest(path.read_bytes())
        public, signature = _qa_envelope(path, package, signer or self.signer, directory.name)
        (directory / SIGNATURE).write_bytes(signature)
        return public, package

    def verify(self):
        return installation(self.run, self.desktop, self.identity)

    def test_retain_both_archives_and_check_the_active_lease(self):
        result = self.verify()
        self.assertEqual(result["active"]["package"], self.initial)
        self.assertEqual(result["previous"]["package"], self.previous)
        self.assertEqual(result["previous"]["files"], 241)
        data = self.root / "data"
        data.mkdir()
        (data / ".cef-owner").touch()
        with self.assertRaisesRegex(ValueError, "lease remains"):
            self.verify()
        self.assertTrue((data / ".cef-owner").exists())

    def test_desktop_digest_embedded_pin_and_ports_are_independent_checks(self):
        self.desktop.write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "Unverified desktop"):
            self.verify()
        self.identity["binary_sha256"] = digest(b"changed")
        with self.assertRaisesRegex(ValueError, "desktop identity"):
            self.verify()
        self.build(self.pin.replace("5010", "5015"))
        with self.assertRaisesRegex(ValueError, "Desktop ports"):
            self.verify()
        self.build(self.pin.replace(self.initial, "b" * 64))
        with self.assertRaisesRegex(ValueError, "Active archive"):
            self.verify()

    def test_rollback_selection_and_version_tree_cannot_be_replaced(self):
        pointer = self.root / "active.json"
        original = pointer.read_bytes()
        pointer.write_bytes(canonical({"activeVersion": self.upgrade.name, "previousVersion": self.first.name}))
        with self.assertRaisesRegex(ValueError, "rollback selection"):
            self.verify()
        pointer.write_bytes(original)
        (self.upgrade.parent / "extra").mkdir()
        with self.assertRaisesRegex(ValueError, "retained versions"):
            self.verify()

    def test_signed_comment_alone_cannot_authenticate_another_archive(self):
        # A valid outer signature and target digest, but over a different ZIP.
        _, wrong = _qa_envelope(self.first / PROOF, self.previous, self.signer, self.upgrade.name)
        (self.upgrade / SIGNATURE).write_bytes(wrong)
        with self.assertRaisesRegex(ValueError, "unverified retained package"):
            self.verify()
        self.package(self.upgrade, signer=QaSigner())
        with self.assertRaisesRegex(ValueError, "mismatched QA metadata"):
            self.verify()
        self.package(self.upgrade, host=b"second")
        with self.assertRaisesRegex(ValueError, "Different host"):
            self.verify()

    def test_same_size_payload_changes_added_files_and_links_are_rejected(self):
        extra = self.first / "extra"
        extra.touch()
        with self.assertRaisesRegex(ValueError, "file set"):
            self.verify()
        extra.unlink()
        (self.upgrade / "runtime/file-5").write_bytes(b"y")
        with self.assertRaisesRegex(ValueError, "installed file bytes"):
            self.verify()
        extra.hardlink_to(self.first / HOST)
        with self.assertRaisesRegex(ValueError, "Indirect installation entry"):
            self.verify()
