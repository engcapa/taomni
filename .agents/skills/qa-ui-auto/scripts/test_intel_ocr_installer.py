"""Contracts for the Intel runner bootstrap, without installing software."""
import os
from pathlib import Path
import re
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[4]
SCRIPT = ROOT / ".github/actions/qa-runtime/install-macos-ocr.sh"
PUBLISHED = ("2.10.0-0", "micromamba-osx-64",
             "7145a006d7885546b4e3fdfb5115eafa8a8a19b7e11f3d1fdb7ae3ac25bae2dc")


class IntelOcrInstaller(unittest.TestCase):
    def test_exact_published_executable_and_version(self):
        text = SCRIPT.read_text()
        url = re.search(r'^url="([^"]+)"$', text, re.M)[1]
        digest = re.search(r'^digest="([0-9a-f]{64})"$', text, re.M)[1]
        self.assertEqual((*(url.split("/")[-2:]), digest), PUBLISHED)
        self.assertTrue(url.startswith("https://github.com/mamba-org/micromamba-releases/releases/download/"))
        self.assertIn('"tesseract=5.5.5=h4f4a88a_0"', text)

    def test_unexpected_download_stops_before_execution_and_path_export(self):
        # Exercise the real shell path using the host SHA-256 checker and a
        # harmless local fixture instead of the remote macOS executable.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "scripts").mkdir()
            (root / "scripts/install-krb5-macos-x86_64.sh").write_text("exit 0\n")
            stubs = root / "stubs"
            stubs.mkdir()
            for name, body in {
                "uname": "printf '%s\\n' x86_64",
                "curl": 'for output; do :; done; printf "#!/bin/sh\\ntouch ran-unverified\\n" > "$output"',
            }.items():
                path = stubs / name
                path.write_text("#!/bin/sh\n" + body + "\n")
                path.chmod(0o755)
            env = {**os.environ, "PATH": f"{stubs}:{os.environ['PATH']}",
                   "RUNNER_TEMP": str(root), "GITHUB_PATH": str(root / "export")}
            result = subprocess.run(["bash", str(SCRIPT)], cwd=root, env=env,
                                    capture_output=True, text=True, check=False)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("FAILED", result.stdout + result.stderr)
            self.assertFalse((root / "ran-unverified").exists())
            self.assertFalse((root / "export").exists())


if __name__ == "__main__":
    unittest.main()
