"""Contract tests for local, non-executing Windows CEF inventory."""
from dataclasses import replace
import hashlib
from io import BytesIO
from pathlib import Path
import tarfile
import tempfile
import unittest

from verify_cef_windows import NOTICES, VERSION, Pin, check_distribution, inspect, relative


class InventoryTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.directory = Path(tmp.name)

    def archive(self, paths, link=False):
        path = self.directory / "sample.tar"
        with tarfile.open(path, "w") as tar:
            for name in paths:
                member = tarfile.TarInfo("root/" + name)
                if link:
                    member.type = tarfile.SYMTYPE
                    member.linkname = "../elsewhere"
                else:
                    member.size = 5
                tar.addfile(member, BytesIO(b"bytes"))
        data = path.read_bytes()
        return Pin(path.name, len(data), hashlib.sha256(data).hexdigest(), "root/",
                   hashlib.sha1(data).hexdigest())

    def test_inventory_is_root_relative_without_extraction(self):
        pin = self.archive(["Release/libcef.dll", "LICENSE.txt"])
        files, _ = inspect(self.directory, pin)
        self.assertEqual(files["Release/libcef.dll"], {
            "bytes": 5, "sha256": hashlib.sha256(b"bytes").hexdigest(),
        })
        self.assertEqual([p.name for p in self.directory.iterdir()], [pin.filename])

    def test_modified_missing_or_wrong_size_inputs_are_rejected(self):
        pin = self.archive(["Release/libcef.dll"])
        for broken in (replace(pin, size=1), replace(pin, digest="0" * 64),
                       replace(pin, upstream_sha1="0" * 40), replace(pin, filename="missing")):
            with self.subTest(pin=broken), self.assertRaises(ValueError):
                inspect(self.directory, broken)
        with (self.directory / pin.filename).open("r+b") as f:
            f.write(b"changed")
        with self.assertRaisesRegex(ValueError, "SHA-256"):
            inspect(self.directory, pin)

    def test_reject_links_and_case_collisions(self):
        with self.assertRaisesRegex(ValueError, "member type"):
            inspect(self.directory, self.archive(["link"], link=True))
        with self.assertRaisesRegex(ValueError, "duplicate"):
            inspect(self.directory, self.archive(["bin/a.dll", "Bin/A.dll"]))

    def test_windows_names_cannot_escape_or_alias(self):
        for path in ("X:/file", "con", "../escape", "/other", "x\\y", "a/b.", "c:file",
                     "root//other", "x/..", "NUL.txt", "path/dir "):
            with self.subTest(path=path), self.assertRaises(ValueError):
                relative("root/" + path, "root/")
        with self.assertRaises(ValueError):
            relative("other/file", "root/")

    def test_bootstrap_notices_and_runtime_are_required_independently(self):
        files = {name: {"sha256": digest} for name, digest in NOTICES.items()}
        for path in ("Release/bootstrap.exe", "Release/bootstrapc.exe", "Release/libcef.dll",
                     "Release/chrome_elf.dll", "Release/v8_context_snapshot.bin",
                     "Resources/icudtl.dat", "Resources/resources.pak", "Release/libcef.lib",
                     "include/cef_version.h"):
            files[path] = {"sha256": "fixture"}
        metadata = {"README.txt": VERSION.encode()}
        result = check_distribution("minimal", files, metadata)
        self.assertEqual(result["executables"], ["Release/bootstrap.exe", "Release/bootstrapc.exe"])
        for name in files:
            with self.subTest(name=name), self.assertRaises(ValueError):
                check_distribution("minimal", {p: value for p, value in files.items() if p != name},
                                   metadata)


if __name__ == "__main__":
    unittest.main()
