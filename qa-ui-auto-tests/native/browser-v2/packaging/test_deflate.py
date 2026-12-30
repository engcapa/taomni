"""Inert ZIPs and detached observations. No installer, module or browser execution."""
from copy import deepcopy
import io
import json
from pathlib import Path
import stat
import unittest
import zipfile

import deflate_layout as layout
import linux_deflate as lifecycle
import rust_handoff as writer
from runtime_image import CLIENT, EXECUTABLES, HOST


class SharedWriter(unittest.TestCase):
    def setUp(self):
        self.names = sorted("runtime/" + n for n in (CLIENT, HOST, "libcef.so"))
        self.sizes = {name: (5, "") for name in self.names}

    def entries(self):
        buf = io.BytesIO()
        with zipfile.ZipFile(buf, mode="w") as archive:
            for name in [*self.names, "SHA256SUMS"]:
                info = zipfile.ZipInfo(name)
                info.create_system = 3
                info.compress_type = zipfile.ZIP_DEFLATED
                mode = 0o755 if name in ("runtime/" + CLIENT, "runtime/" + HOST) else 0o644
                info.external_attr = (stat.S_IFREG | mode) << 16
                archive.writestr(info, b"inert")
        with zipfile.ZipFile(buf) as archive:
            return archive.infolist()

    def test_preserve_only_the_two_reviewed_programs(self):
        layout.validate_directory(self.entries(), self.sizes, 5)
        for index, entry in enumerate(self.entries()):
            with self.subTest(name=entry.filename):
                for kind, bits in ((stat.S_IFLNK, 0o755), (stat.S_IFREG, 0o4755), (stat.S_IFREG, 0o777),
                                   (stat.S_IFREG, (entry.external_attr >> 16) ^ 0o111)):
                    changed = self.entries()
                    changed[index].external_attr = (kind | bits) << 16
                    with self.assertRaisesRegex(ValueError, "type or mode"):
                        layout.validate_directory(changed, self.sizes, 5)

    def test_no_aliases_stored_payload_encryption_or_changed_length(self):
        original = self.entries()
        for items in (original[::-1], original[1:], original + original):
            with self.assertRaises(ValueError):
                layout.validate_directory(items, self.sizes, 5)
        for field, value in (("orig_filename", "../other"), ("flag_bits", 1),
                             ("compress_type", zipfile.ZIP_STORED), ("file_size", 7), ("compress_size", 0)):
            items = self.entries()
            setattr(items[0], field, value)
            with self.subTest(field=field), self.assertRaises(ValueError):
                layout.validate_directory(items, self.sizes, 5)

    def test_exact_test_artifact_in_release_target_only(self):
        path = "/cargo/release/deps/taomni_plugin_package-" + "1" * 16
        entry = dict(reason="compiler-artifact", target=dict(name="taomni_plugin_package", kind=["lib"]),
                     manifest_path=str(writer.TOOL / "Cargo.toml"), profile=dict(test=True), executable=path)
        record = json.dumps(entry).encode()
        self.assertEqual(writer.executable(record), Path(path))
        for bad in (record + b"\n" + record, record.replace(b"release/", b"debug/"),
                    record.replace(b"true", b"false"), record.replace(b"Cargo.toml", b"other")):
            with self.assertRaises(ValueError):
                writer.executable(bad)

    def test_reject_swapped_missing_or_invented_results(self):
        base, update = "a" * 64, "b" * 64
        log = (f"running 1 test\ntest {writer.TEST} ... TAOMNI_CEF_QA_DEFLATED test {base}\n"
               f"TAOMNI_CEF_QA_DEFLATED next {update}\n"
               "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured;\n").encode()
        writer.check_log(log, base, update)
        for bad in (log * 2, log.replace(b"next", b"test"), log.replace(b"ok.", b"FAILED."),
                    log.replace(b"DEFLATED", b"OTHER"), log.replace(update.encode(), base.encode())):
            with self.assertRaises(ValueError):
                writer.check_log(bad, base, update)


class Receipt(unittest.TestCase):
    def test_no_launch_authority_or_partial_lifecycle(self):
        def package(version, letter, signature):
            return dict(version=version, programs=sorted(EXECUTABLES), files=237, bytes=400, uncompressed=1000,
                        sha256=letter * 64, envelopeSha256=signature * 64)

        row = dict(schema=lifecycle.SCHEMA, inventory=lifecycle.REVIEWED, stage="complete",
                   cleanup=True, retained=True, launched=False, sandboxGatePassed=False,
                   base=package(lifecycle.VERSION, "1", "2"), update=package(lifecycle.NEXT, "3", "4"),
                   qaPublicKeySha256="5" * 64, initialPointer="6" * 64, restoredPointer="7" * 64,
                   writer=dict(sha256="8" * 64), restoredRuntime="linux-" + "1" * 20,
                   upgrade=dict(rejected=["missing", "changed", "link"], rolledBack="3" * 64))
        self.assertEqual(lifecycle.check_summary(row), ("1" * 64, "3" * 64))
        for field, bad in (("cleanup", False), ("retained", 1), ("launched", True),
                           ("sandboxGatePassed", True), ("inventory", "0" * 64),
                           ("restoredPointer", "6" * 64), ("restoredRuntime", "linux-" + "3" * 20),
                           ("upgrade", dict(rejected=[], rolledBack="3" * 64))):
            with self.subTest(field=field), self.assertRaises(ValueError):
                lifecycle.check_summary(dict(row, **{field: bad}))
        for field, value in (("programs", [HOST]), ("files", 236), ("bytes", True),
                             ("sha256", row["base"]["sha256"]), ("version", lifecycle.VERSION)):
            changed = deepcopy(row)
            changed["update"][field] = value
            with self.subTest(field=field), self.assertRaises(ValueError):
                lifecycle.check_summary(changed)
