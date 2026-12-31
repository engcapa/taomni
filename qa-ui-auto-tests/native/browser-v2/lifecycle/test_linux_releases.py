"""Negative controls on synthetic bytes, independent of any machine's installed apps."""
from __future__ import annotations

from hashlib import sha256
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase

from linux_releases import HOST, MEMBER, PINS, check_catalog, inspect_payload, stage, updater


class LinuxReleaseInventory(TestCase):
    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name).resolve()
        self.private = self.root / "private"
        self.private.mkdir()

    def test_only_the_two_frozen_releases_have_the_complete_asset_set(self):
        self.assertEqual(set(PINS), {"v0.6.13", "v0.6.14"})
        for pin in PINS.values():
            self.assertEqual(len(pin["assets"]), 9)
            self.assertEqual(set(pin["payloads"]), {"AppImage", "deb", "rpm"})
            for info in [*pin["assets"].values(), *pin["payloads"].values()]:
                self.assertRegex(info["sha256"], "^[0-9a-f]{64}$")

    def test_ordinary_files_are_bound_to_their_pinned_digest(self):
        path = self.root / "file"
        path.write_bytes(b"good")
        pin = {"sha256": sha256(b"good").hexdigest(), "size": 4}
        stage(self.root, self.private, path.name, pin)
        self.assertEqual((self.private / path.name).read_bytes(), b"good")
        link = self.root / "redirect"
        link.symlink_to(path)
        with self.assertRaisesRegex(ValueError, "redirected"):
            stage(self.root, self.private, link.name, pin)
        other = self.root / "changed"
        other.write_bytes(b"evil")
        with self.assertRaisesRegex(ValueError, "digest"):
            stage(self.root, self.private, other.name, pin)
        (self.root / "alias").hardlink_to(path)
        with self.assertRaisesRegex(ValueError, "type or size"):
            stage(self.root, self.private, path.name, pin)

    def test_same_size_catalog_and_file_name_collisions(self):
        sample = {"sequence": 542, "plugins": {str(i): {} for i in range(19)}, "legacyUpgrade": list(range(10))}
        check_catalog(sample)
        sample["plugins"]["1"] = {"slug": "tao-browser"}
        with self.assertRaisesRegex(ValueError, "collision"):
            check_catalog(sample)
        elf = b"\x7fELF\x02\x01" + bytes(12) + b"\x3e\x00" + bytes(44)
        pin = {"entries": 2, "sha256": sha256(elf).hexdigest()}
        inspect_payload(["./" + MEMBER, "logo.png"], elf, pin)
        for name in [MEMBER, "libCEF.so", "plugins/tao-browser/module.json", "bundle.taomni-plugin"]:
            with self.assertRaises(ValueError):
                inspect_payload([MEMBER, name], elf, pin)
        with self.assertRaisesRegex(ValueError, "desktop binary"):
            inspect_payload([MEMBER, "icon"], elf + b"\0", pin)

    def test_each_linux_key_needs_its_correct_binding(self):
        tag = "v0.6.14"
        latest = {"version": "0.6.14", "platforms": {}}
        for filename in PINS[tag]["assets"]:
            if not filename.endswith(".sig"):
                continue
            name = filename[:-4]
            (self.root / filename).write_text("signature-" + name)
            key = "linux-x86_64-" + name.rsplit(".", 1)[1].lower()
            latest["platforms"][key] = {"url": HOST + tag + "/" + name, "signature": "signature-" + name}
        default = "linux-x86_64"
        latest["platforms"][default] = dict(latest["platforms"][default + "-appimage"])
        self.assertEqual(len(updater(tag, latest, self.root)), 3)
        for field, replacement in [("url", "https://example.invalid/payload"), ("signature", "")]:
            corrupted = json.loads(json.dumps(latest))
            corrupted["platforms"][default][field] = replacement
            with self.assertRaisesRegex(ValueError, "binding"):
                updater(tag, corrupted, self.root)
        del latest["platforms"][default + "-deb"]
        with self.assertRaisesRegex(ValueError, "Linux targets"):
            updater(tag, latest, self.root)
