"""Synthetic cross-checks for the Linux ABI and executable image supplement."""

import copy
from hashlib import sha256
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from notices import loaded
from runtime_image import CLIENT, HOST


def dependency(name, needed):
    return {"ref": "runtime/" + name, "dependsOn": needed}


def system(target, needed):
    return {"target": target, "needed": needed, "sha256": "b" * 64, "bytes": 120}


def image(i):
    return {"major": 0, "minor": 1, "inode": i, "sha256": "b" * 64, "bytes": 120}


LIBS = {
    "libc.so.6": system("libc.so.6", ["ld-linux-x86-64.so.2"]),
    "ld-linux-x86-64.so.2": system("ld-linux-x86-64.so.2", []),
    "liba.so.1": system("liba.so.1.2", ["libb.so", "libc.so.6"]),
    "libb.so": system("libb.so", ["liba.so.1"]),
}
LINKS = [
    dependency(HOST, ["abi/libc.so.6"]),
    dependency(CLIENT, ["runtime/libcef.so", "abi/libc.so.6"]),
    dependency("libcef.so", ["abi/liba.so.1"]),
]
BASIC = ["ld-linux-x86-64.so.2", "libc.so.6"]


def sample():
    names = sorted([*BASIC, "liba.so.1.2", "libb.so", "libextra.so"])
    return {"roles": [
        {"pid": 3, "start": 20, "role": "supervisor", "runtimeImages": [HOST], "systemImages": BASIC,
         "otherExecutableFiles": 0},
        {"pid": 4, "start": 25, "role": "browser", "runtimeImages": sorted([CLIENT, "libcef.so"]),
         "systemImages": names, "otherExecutableFiles": 0},
    ], "systemFiles": {name: image(i) for i, name in enumerate(names, 1)}, "gaps": [], "processCount": 2}


class Loads(unittest.TestCase):
    def test_links_resolve_by_soname_and_canonical_filename_per_image(self):
        self.assertEqual(loaded.required([HOST], LINKS, LIBS), (set(), set(BASIC)))
        self.assertEqual(loaded.required([CLIENT], LINKS, LIBS),
                         ({"libcef.so"}, set(BASIC + ["liba.so.1.2", "libb.so"])))
        self.assertEqual(loaded.required(["libcef.so", CLIENT], LINKS, LIBS),
                         (set(), set(BASIC + ["liba.so.1.2", "libb.so"])))
        for images in ([CLIENT, CLIENT], [CLIENT, "libcef.so"], [], ["runtime/" + HOST], ["libother.so"]):
            with self.subTest(images=images), self.assertRaises(ValueError):
                loaded.required(images, LINKS, LIBS)

    def test_missing_and_additional_libraries_and_inaccessible_children_are_explicit(self):
        row = sample()
        seen = {}
        result = loaded.compare(row, LINKS, LIBS, seen)
        self.assertEqual(set(seen), set(row["systemFiles"]))
        host, browser = result["roles"]
        self.assertFalse(host["extra"] or host["missing"] or browser["missing"])
        self.assertEqual(browser["extra"], ["libextra.so"])
        self.assertEqual(result["gaps"], 0)
        row["roles"][1]["runtimeImages"].remove("libcef.so")
        row["roles"][1]["systemImages"].remove("libb.so")
        del row["systemFiles"]["libb.so"]
        row.update(gaps=[{"pid": 8}], processCount=3)
        result = loaded.compare(row, LINKS, LIBS, seen)
        self.assertEqual(result["gaps"], 1)
        self.assertEqual(result["roles"][1]["missing"], ["libb.so"])
        self.assertEqual(result["roles"][1]["missingBundled"], ["libcef.so"])

    def test_refuse_mismatched_digest_and_altered_later_identity(self):
        for field, value in (("bytes", 99), ("sha256", "9" * 64)):
            row = sample()
            row["systemFiles"]["libb.so"][field] = value
            with self.assertRaises(ValueError):
                loaded.compare(row, LINKS, LIBS, {})
        seen = {}
        loaded.compare(sample(), LINKS, LIBS, seen)
        for field in ("inode", "major", "minor"):
            altered = sample()
            altered["systemFiles"]["libextra.so"][field] += 7000
            with self.assertRaises(ValueError):
                loaded.compare(altered, LINKS, LIBS, copy.deepcopy(seen))

    def test_receiver_comparison_validates_only_exact_default_system_files(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(loaded, "SYSTEM", Path(tmp)):
            name = "libok.so.1"
            target = Path(tmp) / name
            target.write_bytes(b"0" * 120)
            info = target.stat()
            entry = dict(image(info.st_ino), major=os.major(info.st_dev), minor=os.minor(info.st_dev),
                         sha256=sha256(target.read_bytes()).hexdigest())
            with patch.object(loaded, "checked_file", side_effect=lambda p, _: p.resolve()):
                loaded.verify_file(name, entry)
                for field in entry:
                    with self.subTest(field=field), self.assertRaises(ValueError):
                        loaded.verify_file(name, dict(entry, **{field: 92 if field != "sha256" else "3"*64}))
                for path in ("../libok.so.1", str(target), "nested/libok.so.1"):
                    with self.assertRaises(ValueError):
                        loaded.verify_file(path, entry)
                target.write_bytes(b"1" * 120)
                with self.assertRaises(ValueError):
                    loaded.verify_file(name, entry)


if __name__ == "__main__":
    unittest.main()
