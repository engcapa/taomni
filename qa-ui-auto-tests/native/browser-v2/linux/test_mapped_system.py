"""Exercise file-backed mapping evidence with synthetic Linux rows."""
import copy
import hashlib
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import mapped_system as system
from control_review import process_evidence
from test_control_review import complete


IMAGE = "liblocal.so.2.0"
OTHER = "libother.so.1"
LOADS = ["ld-linux-x86-64.so.2", "libc.so.6"]
LIBRARY = b"\x7fELF" + bytes([2, 1, 1]) + bytes(9) + b"\x03\x00\x3e\x00" + bytes(120)


def mapping(path):
    info = path.stat()
    device = f"{os.major(info.st_dev):02x}:{os.minor(info.st_dev):02x}"
    return f"1000-3000 r-xp 00001000 {device} {info.st_ino} {path}"


class SystemImages(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.image = self.root / IMAGE
        self.image.write_bytes(LIBRARY)
        self.image.chmod(0o644)
        target = patch.object(system, "ROOT", self.root)
        target.start()
        self.addCleanup(target.stop)

    def test_match_executable_segments_to_regular_images_and_hash_once_per_snapshot(self):
        a = mapping(self.image)
        excluded = mapping(self.image).replace("r-xp", "r--p")
        other = self.root / OTHER
        other.write_bytes(LIBRARY + b"b")
        other.chmod(0o644)
        with patch.object(system, "fingerprint", wraps=system.fingerprint) as read:
            audit = system.Inventory()
            row = audit.inspect([a, a, excluded, mapping(other)])
            self.assertEqual(row, {"systemImages": [IMAGE, OTHER], "otherExecutableFiles": 0})
            self.assertEqual(audit.inspect([a])["systemImages"], [IMAGE])
            self.assertEqual(read.call_count, 2)
            files = audit.used([row])
        self.assertEqual(set(files), {IMAGE, OTHER})
        item = files[IMAGE]
        self.assertEqual(item["sha256"], hashlib.sha256(LIBRARY).hexdigest())
        self.assertEqual(item["bytes"], len(LIBRARY))
        self.assertEqual(item["inode"], self.image.stat().st_ino)
        self.assertNotIn(str(self.root), json.dumps(files))
        self.assertEqual(audit.used([]), {})

    def test_unknown_executable_files_are_counted_without_recording_untrusted_names(self):
        detail = "/tmp/private-name.so.3"
        a = mapping(self.image)
        record = system.Inventory().inspect([
            a.replace(str(self.image), detail),
            a.replace(str(self.image), "/memfd:private-name (deleted)"),
            a.replace(str(self.image), str(self.root / "folder" / "untrusted.so")),
            "10000-20000 r-xp 00000000 00:00 0 [vdso]",
            "10000-20000 r-xp 00000000 00:00 0",
        ])
        self.assertEqual(record, {"systemImages": [], "otherExecutableFiles": 3,
                                  "rejectedImageClasses": {"memfd": 1, "nested-system": 1, "outside-system": 1}})
        self.assertNotIn("private-name", json.dumps(record))

    def test_rejected_module_labels_neither_open_nor_admit_nested_files(self):
        prefix = mapping(self.image).rsplit(" ", 1)[0]
        candidates = [
            "gio/modules/libdconfsettings.so", "gio/modules/libgiognutls.so",
            "gio/modules/libdconfsettings.so", "gio/modules/private.so", "gconv/private.so",
            "pkcs11/token.so", "../gio/modules/libgiognutls.so", "untrusted.so (deleted)",
        ]
        rows = [prefix + " " + str(self.root / name) for name in candidates]
        with patch.object(Path, "lstat", side_effect=AssertionError), patch.object(system, "fingerprint") as read:
            audit = system.Inventory()
            rejected = audit.inspect(rows)
            read.assert_not_called()
        self.assertEqual(rejected["systemImages"], [])
        self.assertEqual(audit.used([rejected]), {})
        self.assertEqual(rejected["otherExecutableFiles"], len(rows))
        self.assertEqual(rejected["rejectedImageClasses"], {
            "gio-settings": 2, "gio-tls": 1, "gio-other": 1, "conversion": 1, "pkcs11": 1,
            "unclassified": 1, "deleted": 1,
        })
        for value in candidates:
            self.assertNotIn(value, json.dumps(rejected))

    def test_a_nonzero_inode_needs_a_name_even_if_anonymous_code_is_present(self):
        entry = "10000-20000 r-xp 00000000 00:00 "
        record = system.Inventory().inspect([entry + "0", entry + "1", entry + "?", entry + "0 [vdso]"])
        self.assertEqual(record["otherExecutableFiles"], 2)
        self.assertEqual(record["rejectedImageClasses"], {"unnamed-file": 2})

    def test_reject_stale_device_or_inode_and_mutable_or_redirected_images(self):
        a = mapping(self.image)
        link = self.root / OTHER
        link.symlink_to(self.image)
        for row in (a.replace(a.split()[3], "00:00"), a.replace(f" {a.split()[4]} ", " 0 "),
                    mapping(link), a.replace("r-xp", "rwxp"), a.replace("r-xp", "r-xs"),
                    a.replace(a.split()[3], "99:aa:0")):
            with self.subTest(row=row), self.assertRaises(ValueError):
                system.Inventory().inspect([row])
        self.image.chmod(0o666)
        with self.assertRaises(ValueError):
            system.Inventory().inspect([a])

    def test_cached_descriptor_identity_cannot_hide_in_place_changes_or_replacement(self):
        original = mapping(self.image)
        audit = system.Inventory()
        audit.inspect([original])
        self.image.write_bytes(LIBRARY + b"c")
        with self.assertRaises(ValueError):
            audit.inspect([original])
        self.image.rename(self.root / OTHER)
        self.image.write_bytes(LIBRARY)
        with self.assertRaises(ValueError):
            system.Inventory().inspect([original])
        with self.assertRaises(ValueError):
            audit.inspect([mapping(self.image)])

    def test_unexpected_and_non_elf_entries_are_rejected(self):
        for data in (b"wrong", LIBRARY.replace(b"\x3e", b"\xb7"), LIBRARY[:19]):
            self.image.write_bytes(data)
            with self.assertRaises(ValueError):
                system.Inventory().inspect([mapping(self.image)])
        self.image.write_bytes(LIBRARY)
        with patch.object(system, "MAX_FILES", 0), self.assertRaises(ValueError):
            system.Inventory().inspect([mapping(self.image)])


class Review(unittest.TestCase):
    def test_graphics_checks_each_role_even_if_the_shared_inventory_is_complete(self):
        for name in system.GRAPHICS:
            for index in range(3):
                for target in range(len(complete()["samples"][index]["roles"])):
                    data = complete()
                    row = data["samples"][index]["roles"][target]
                    row["systemImages"] = sorted(set(row["systemImages"]) ^ {name})
                    with self.subTest(name=name, sample=index, role=row["role"]):
                        self.assertIn("system-images", process_evidence(data))
            data = complete(host=False)
            for sample in data["samples"]:
                sample["systemFiles"][name]["sha256"] = "f" * 64
            self.assertIn("system-images", process_evidence(data))

    def test_complete_sample_requires_canonical_inventory_and_per_process_evidence(self):
        for index in range(3):
            for op in ("unknown", "hidden", "omitted", "extra", "duplicate", "changed", "path", "invalid", "alias"):
                data = complete()
                sample = data["samples"][index]
                row = sample["roles"][0]
                files = sample["systemFiles"]
                target = files[LOADS[0]]
                if op == "unknown":
                    row["otherExecutableFiles"] = 1
                elif op == "hidden":
                    row["rejectedImageClasses"] = {"gio-settings": 1}
                elif op == "omitted":
                    row["systemImages"] = LOADS[1:]
                elif op == "extra":
                    files[IMAGE] = copy.deepcopy(target)
                elif op == "duplicate":
                    row["systemImages"] *= 2
                elif op == "changed":
                    target["sha256"] = "7" * 64
                elif op == "path":
                    files["../other"] = target
                elif op == "invalid":
                    target["inode"] = True
                elif op == "alias":
                    files[LOADS[1]] = copy.deepcopy(target)
                with self.subTest(index=index, op=op):
                    self.assertIn("system-images", process_evidence(data))


if __name__ == "__main__":
    unittest.main()
