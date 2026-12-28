"""Synthetic layout/PE tests. Runtime observations require the Windows SDK."""
import struct
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from candidate import (
    CLIENT, EXE, HOST, NEEDED, NOTICES, RELEASE, check_bootstrap, check_host_imports, runtime_map,
)


def inventory() -> dict:
    names = ["Release/" + name for name in RELEASE]
    names += ["Resources/" + key for key in NEEDED if key not in NOTICES]
    names += [*NOTICES, "Release/bootstrapc.exe", "Release/libcef.lib", "include/cef_app.h"]
    return dict.fromkeys(names)


class LayoutTests(unittest.TestCase):
    def test_gui_only_with_notices_and_locales(self):
        names = set(runtime_map(inventory()).values())
        self.assertTrue(NEEDED <= names)
        self.assertEqual({name for name in names if name.endswith(".exe")}, {EXE})
        self.assertFalse(any(name.endswith((".lib", ".h")) for name in names))
        self.assertNotIn(CLIENT, names)
        self.assertNotIn(HOST, names)

    def test_supervisor_has_no_cef_or_unreviewed_runtime_imports(self):
        baseline = b"bcrypt.dll\r\nWInTRUST.dll\r\nShell32.dll\r\nKERNEL32.dll\r\n"
        with patch("candidate.subprocess.run") as dump:
            dump.return_value.stdout = baseline
            check_host_imports(Path(HOST))
            for bad in [b"", b"KERNEL32.dll", baseline + b"libcef.dll", baseline + b"EXTRA.DLL"]:
                dump.return_value.stdout = bad
                with self.assertRaisesRegex(ValueError, "host DLL"):
                    check_host_imports(Path(HOST))

    def test_missing_binary_resource_or_notice(self):
        for name in ("Release/bootstrap.exe", "Release/chrome_elf.dll", "CREDITS.html",
                     "Resources/icudtl.dat", "Resources/locales/zh-CN.pak"):
            with self.subTest(name=name), self.assertRaisesRegex(ValueError, "missing"):
                files = inventory()
                del files[name]
                runtime_map(files)

    def test_alias_traversal_or_image_from_resources(self):
        for name in ("Resources/ICUDTL.dat", "Release/unknown.dll", "Resources/../bad",
                     "Resources/extra.dll", "Resources/aux", "Resources/" + CLIENT,
                     "Resources/LOCALES/en-US.pak", "Resources/bad.lib"):
            with self.subTest(name=name), self.assertRaises(ValueError):
                runtime_map({**inventory(), name: None})

    def test_bootstrap_must_be_gui_amd64_exe(self):
        with tempfile.TemporaryDirectory() as directory:
            file = Path(directory) / EXE
            image = bytearray(384)
            image[:2] = b"MZ"
            struct.pack_into("<I", image, 60, 128)
            struct.pack_into("<4sH", image, 128, b"PE\0\0", 0x8664)
            struct.pack_into("<HHH", image, 148, 224, 2, 0x20B)
            struct.pack_into("<H", image, 220, 2)
            file.write_bytes(image)
            check_bootstrap(file)
            for offset, value in ((0, 0), (60, 360), (128, 0), (132, 0xAA64),
                                  (148, 300), (150, 0x2002), (152, 0x10B), (220, 3)):
                with self.subTest(offset=offset), self.assertRaises(ValueError):
                    changed = image.copy()
                    struct.pack_into("<H", changed, offset, value)
                    file.write_bytes(changed)
                    check_bootstrap(file)


if __name__ == "__main__":
    unittest.main()
