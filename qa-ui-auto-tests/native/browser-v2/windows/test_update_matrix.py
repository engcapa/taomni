"""Contract tests for individually signed Windows QA package controls."""
import base64
import hashlib
import json
from pathlib import Path
import stat
import struct
import tempfile
import unittest
import zipfile

from candidate import identity
from package_qa import Package, QaSigner, VERSION, canonical, signed_envelope
from update_matrix import (
    ARCHIVES, BOOTSTRAP, CONTROLS, DLL, LINK, NEXT, SUPERVISOR, record_outcomes, write_update,
)


class Updates(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        self.signer = QaSigner()
        seed = root / "base"
        seed.write_bytes(b"local QA")
        public, _ = signed_envelope(seed, identity(seed)["sha256"], signer=self.signer)
        self.package = Package(root, public, "base", {"inventory": {}})
        image = b"MZ" + bytes(58) + struct.pack("<I", 128) + bytes(64) + b"PE\0\0\x64\x86" + bytes(64)
        for name, content in [(DLL, image), (BOOTSTRAP, image), (SUPERVISOR, image), (LINK, b"locales")]:
            path = self.package.directory / name
            path.parent.mkdir(exist_ok=True, parents=True)
            path.write_bytes(content)
            self.package.proof["inventory"][name] = identity(path)

    def test_signed_updates_change_exactly_the_intended_check(self):
        for name in ARCHIVES:
            with self.subTest(name=name):
                before = self.package.proof["inventory"]
                record = write_update(self.package, self.signer, name)
                archive = self.package.root / (name + ".taomni-plugin")
                self.assertEqual(record["sha256"], identity(archive)["sha256"])
                _, packet, comment, outer = record["sidecar"].splitlines()
                raw = base64.b64decode(packet, validate=True)
                self.assertEqual(raw[:10], b"ED" + self.signer.key_id)
                public = self.signer.key.public_key()
                public.verify(raw[10:], hashlib.blake2b(archive.read_bytes()).digest())
                trusted = comment.removeprefix("trusted comment: ")
                public.verify(base64.b64decode(outer), raw[10:] + trusted.encode())
                self.assertIn("version=" + NEXT + " ", trusted)
                self.assertNotIn("version=" + VERSION + " ", trusted)
                with zipfile.ZipFile(archive) as current:
                    self.assertEqual(current.read("qa-inventory.json"), canonical(self.package.proof))
                    self.assertEqual(json.loads(current.read("module.json"))["version"], NEXT)
                    self.assertEqual(BOOTSTRAP in current.namelist(), name != "missing")
                    self.assertEqual(SUPERVISOR in current.namelist(), name != "missing-host")
                    self.assertEqual(stat.S_ISLNK(current.getinfo(LINK).external_attr >> 16), name == "linked")
                    declared = {line[66:]: line[:64] for line in current.read("SHA256SUMS").decode().splitlines()}
                    self.assertEqual(declared.keys(), set(current.namelist()) - {"SHA256SUMS"})
                    mismatches = [key for key, digest in declared.items()
                                  if hashlib.sha256(current.read(key)).hexdigest() != digest]
                    self.assertEqual(mismatches, [DLL] if name == "digest" else [])
                    if name.endswith("-arm64"):
                        target = {"bootstrap-arm64": BOOTSTRAP, "host-arm64": SUPERVISOR, "client-arm64": DLL}[name]
                        for image in (BOOTSTRAP, SUPERVISOR, DLL):
                            machine = b"\x64\xaa" if image == target else b"\x64\x86"
                            self.assertEqual(current.read(image)[132:134], machine)
                    if name == "client-bytes":
                        self.assertNotEqual(declared[DLL], before[DLL]["sha256"])
                    if name == "clean":
                        for member, entry in before.items():
                            self.assertEqual(declared[member], entry["sha256"])
                for member, entry in before.items():
                    self.assertEqual(identity(self.package.directory / member), entry)

    def test_no_unrelated_key_version_or_caller_supplied_output_name(self):
        with self.assertRaisesRegex(ValueError, "unknown upgrade variant"):
            write_update(self.package, self.signer, "../other")
        with self.assertRaisesRegex(ValueError, "installation key"):
            write_update(self.package, QaSigner(), "clean")
        with self.assertRaisesRegex(ValueError, "unexpected QA version"):
            signed_envelope(self.package.root / "base", "digest", version="1.0.0")

    def test_each_verdict_is_tied_to_its_archive_and_must_occur_once(self):
        archives = {name: {"sha256": "digest-" + name} for name in ARCHIVES}
        lines = [f"TAOMNI_CEF_QA_REFUSED {key} digest-{'clean' if key == 'space' else key} {reason}"
                 for key, reason in CONTROLS.items()]
        lines.append("TAOMNI_CEF_QA_ROLLED_BACK digest-clean")
        self.assertEqual(set(record_outcomes("\n".join(lines), archives)), set(CONTROLS))
        for index, line in enumerate(lines):
            for replacement in ["", line + "\n" + line, line.replace("digest-", "other-")]:
                with self.assertRaises(ValueError):
                    record_outcomes("\n".join([*lines[:index], replacement, *lines[index + 1:]]), archives)


if __name__ == "__main__":
    unittest.main()
