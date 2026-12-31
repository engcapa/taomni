"""A selected Cargo test binary must be unique, current, owned and executable."""
from __future__ import annotations

import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from distribution import digest
from installer_binary import Installer, select


class Binary(unittest.TestCase):
    def setUp(self):
        sandbox = TemporaryDirectory()
        self.addCleanup(sandbox.cleanup)
        self.root = Path(sandbox.name).resolve()
        self.path = self.root / "debug/deps/taomni_lib-b21ce9f5555487ab"
        self.path.parent.mkdir(parents=True)
        self.path.write_bytes(b"inert")
        self.path.chmod(0o700)
        self.manifest = self.root / "Cargo.toml"

    def test_artifact_requires_the_matching_manifest_and_test_target(self):
        row = dict(reason="compiler-artifact", executable=str(self.path), target={"name": "taomni_lib"},
                   profile={"test": True}, manifest_path=str(self.manifest))
        data = (json.dumps(row) + "\n").encode()
        self.assertEqual(select(data, self.manifest), self.path)
        for invalid in (b"", data + data, data.replace(b"true", b"false"),
                        data.replace(b"Cargo.toml", b"another.toml"), data.replace(b"debug", b"release"),
                        data.replace(b"taomni_lib", b"unrelated"), data.replace(b"/deps/", b"/else/")):
            with self.assertRaises(ValueError):
                select(invalid, self.manifest)

    def test_stale_file_permissions_and_missing_execution_bit_are_rejected(self):
        runner = Installer(self.path, digest(self.path))
        with patch("installer_binary.os.getuid", return_value=self.path.stat().st_uid):
            runner.verify()
            for mode in (0o600, 0o770, 0o702, 0o4700):
                self.path.chmod(mode)
                with self.assertRaisesRegex(ValueError, "unexpected"):
                    runner.verify()
            self.path.chmod(0o700)
            self.path.write_bytes(b"modified")
            with self.assertRaisesRegex(ValueError, "unexpected"):
                runner.verify()
        with self.assertRaisesRegex(ValueError, "unknown"):
            runner.execute("other", root=self.root, env={}, stream=None)


if __name__ == "__main__":
    unittest.main()
