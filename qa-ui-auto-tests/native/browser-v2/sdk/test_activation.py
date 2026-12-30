"""A QA desktop gets only the exact installed public proofs and selected version."""
from __future__ import annotations

from dataclasses import replace
from pathlib import Path
import tempfile
import unittest

import run_sdk
import desktop_box
import sdk_bundle as bundle


class BoundInstallation(unittest.TestCase):
    def test_compile_time_identity_is_specific_to_one_signature_and_version(self):
        x11, osr = bundle.DISPLAY, bundle.OFFSCREEN
        original = bundle.identity(x11, "a" * 64)
        different = bundle.identity(osr, "a" * 64)
        for key in ("archive", "pointer", "manifest", "inventory", "bytes", "version"):
            self.assertNotEqual(original[key], different[key])
        self.assertNotEqual(original, bundle.identity(x11, "b" * 64))
        for bad in (replace(x11, version=osr.version), replace(x11, archive=osr.archive),
                    replace(x11, inventory=osr.inventory), replace(x11, size=0)):
            with self.assertRaises(ValueError):
                bundle.identity(bad, original["envelope"])
        for malformed in ("", "a" * 65, "A" * 64, "a" * 63 + "/"):
            with self.assertRaises(ValueError):
                bundle.identity(x11, malformed)

    def test_no_data_tree_or_alternate_code_is_mounted(self):
        with tempfile.TemporaryDirectory() as name:
            root = Path(name).resolve() / "plugins/tao-browser"
            runtime = root / "runtime/linux"
            version = bundle.DISPLAY.version
            installed = root / "versions" / version
            proof = installed / ".taomni-trust"
            for folder in runtime, proof, root / "data":
                folder.mkdir(parents=True)
            for file in (root / "active.json", installed / "module.json", installed / "qa-inventory.json",
                         proof / "package.taomni-plugin", proof / "signature.minisig",
                         installed / "unrelated", root / "data/private"):
                file.write_bytes(b"fixture")
                file.chmod(0o600)
            mounts = desktop_box.signed_mounts(runtime, version)
            self.assertEqual(mounts[::3], ["--ro-bind"] * 5)
            self.assertTrue(all(p.startswith("/opt/qa-activation/tao-browser/") for p in mounts[2::3]))
            self.assertNotIn(str(root / "data/private"), mounts)
            self.assertNotIn(str(installed / "unrelated"), mounts)
            for invalid in ("", "..", "0.0.3", version + "/."):
                with self.assertRaises(ValueError):
                    desktop_box.signed_mounts(runtime, invalid)
            pointer = root / "active.json"
            pointer.chmod(0o620)
            with self.assertRaises(ValueError):
                desktop_box.signed_mounts(runtime, version)
            pointer.unlink()
            pointer.symlink_to(installed / "unrelated")
            with self.assertRaises(ValueError):
                desktop_box.signed_mounts(runtime, version)


if __name__ == "__main__":
    unittest.main()
