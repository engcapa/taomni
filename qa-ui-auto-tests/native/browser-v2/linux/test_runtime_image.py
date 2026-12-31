"""Runtime checks use fabricated metadata, never execute a test ELF."""
from __future__ import annotations

import os
from pathlib import Path
import struct
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import build_candidate as candidate
import runtime_image as images


TABLE = """
  GNU_STACK      0x0000 0x000 0x000 0x000 0x000 RW  0
  GNU_RELRO      0x0000 0x000 0x000 0x000 0x000 R   0x1
  [Requesting program interpreter: /lib64/ld-linux-x86-64.so.2]
  (FLAGS) BIND_NOW
  (FLAGS_1) Flags: NOW PIE
  (NEEDED) Shared library: [libcef.so]
  (NEEDED) Shared library: [libc.so.6]
  (RUNPATH) Library runpath: [$ORIGIN]
  Name: GLIBC_2.9  Flags: none
  Name: GLIBC_2.25  Flags: none
"""


class ElfTest(unittest.TestCase):
    def setUp(self):
        temporary = TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        self.path = self.root / images.CLIENT
        header = bytearray(64)
        header[:7] = b"\x7fELF\x02\x01\x01"
        struct.pack_into("<HHI", header, 16, 3, 62, 1)
        self.path.write_bytes(header)

    def test_only_client_depends_on_both_graphics_libraries(self):
        def check(client, host=()):
            candidate.check_graphics({images.CLIENT: {"needed": client}, images.HOST: {"needed": host}})

        libraries = ["libEGL.so.1", "libGL.so.1"]
        check(libraries, ["libc.so.6"])
        for name in libraries:
            with self.subTest(name=name), self.assertRaisesRegex(ValueError, "graphics linkage"):
                check([name])
            with self.subTest(host=name), self.assertRaisesRegex(ValueError, "graphics linkage"):
                check(libraries, [name])

    def test_machine_class_byte_order_and_type(self):
        images.check_machine(self.path)
        source = self.path.read_bytes()
        for offset, value in ((0, 0), (4, 1), (5, 2), (6, 0), (16, 2), (18, 183), (20, 0)):
            changed = bytearray(source)
            changed[offset] = value
            self.path.write_bytes(changed)
            with self.subTest(offset=offset), self.assertRaisesRegex(ValueError, "x86-64"):
                images.check_machine(self.path)
        self.path.write_bytes(source[:32])
        with self.assertRaisesRegex(ValueError, "x86-64"):
            images.check_machine(self.path)

    def test_noexec_free_space_and_private_ownership(self):
        info = SimpleNamespace(f_flag=os.ST_NOEXEC, f_bavail=2, f_frsize=8)
        with patch.object(images.os, "statvfs", return_value=info):
            images.check_root(self.root, executable=False, needed=16)
            with self.assertRaisesRegex(ValueError, "noexec"):
                images.check_root(self.root, executable=True, needed=16)
            info.f_flag = 0
            with self.assertRaisesRegex(ValueError, "space"):
                images.check_root(self.root, executable=True, needed=17)
            self.root.chmod(0o750)
            with self.assertRaisesRegex(ValueError, "private"):
                images.check_root(self.root, executable=True, needed=1)

    def test_elf_policy_uses_metadata_only_and_checks_glibc_numerically(self):
        with patch.object(images.platform, "machine", return_value="x86_64"), \
             patch.object(images.platform, "system", return_value="Linux"), \
             patch.object(images, "_system_library") as system, \
             patch.object(images.os, "confstr", return_value="glibc 2.25"), \
             patch.object(images.subprocess, "run") as read:
            read.return_value.stdout = TABLE
            read.return_value.stderr = ""
            result = images.inspect_image(self.path)
            self.assertEqual(result["glibc"], "2.25")
            system.assert_called_once_with("libc.so.6")
            self.assertEqual(read.call_args.args[0][0], "/usr/bin/readelf")
            for old, new in (
                ("$ORIGIN", "$ORIGIN:/tmp"), ("RUNPATH", "RPATH"), ("$ORIGIN", ""),
                ("libcef.so", "other.so"), ("2.25", "2.100"), ("GNU_RELRO", ""),
                ("BIND_NOW", ""), ("RW ", "RWE "), ("ld-linux", "ld-qa"),
            ):
                read.return_value.stdout = TABLE.replace(old, new)
                with self.subTest(old=old, new=new), self.assertRaises(ValueError):
                    images.inspect_image(self.path)
            read.return_value.stdout = TABLE
            read.return_value.stderr = "corrupt"
            with self.assertRaises(ValueError):
                images.inspect_image(self.path)

    def test_dynamic_dependencies_must_be_plain_sonames(self):
        for value in ("/tmp/lib.so", "$ORIGIN/vendor.so", "../libc.so.6", "lib.a", "a.so:extra"):
            with self.subTest(name=value), self.assertRaisesRegex(ValueError, "dependency"):
                images._system_library(value)


if __name__ == "__main__":
    unittest.main()
