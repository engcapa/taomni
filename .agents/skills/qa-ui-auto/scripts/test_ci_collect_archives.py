"""Verify per-shard restoration and timeout recovery without a network or desktop."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
from unittest import TestCase
from unittest.mock import patch
import zipfile

from ci_collect import collect, extract


class CollectTests(TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.dest = self.root / "evidence"

    def archive(self, name, files):
        path = self.root / f"{name}.zip"
        with zipfile.ZipFile(path, "w") as archive:
            for k, value in files.items():
                archive.writestr(k, value)
        return path, "sha256:" + hashlib.sha256(path.read_bytes()).hexdigest()

    def test_exact_original_files_and_missing_evidence_survive_aggregate_staging(self):
        manifest = dict(run_id="11", attempt="1", head="abc", entries=[
            {"id": "windows-native-shard-3"}, {"id": "linux-native"}])
        rows = [
            ("selection", {"selection.json": json.dumps(manifest)}),
            ("windows-native-shard-3", {
                "run-123/summary.json": b"exact bytes", "run-123/runner_receipt.json": b"receipt",
                "ci-outcome.json": b"outcome", "build-identity.json": b"build",
                "../unsafe": b"unsafe", "run-123/TC-001/image.png": b"image"}),
            ("frontend-unit-shard-1", {"vitest-execution.json": b"exit", "vitest-receipt.json": b"unit"}),
        ]
        artifacts = []
        for i, (name, files) in enumerate(rows):
            _, digest = self.archive(i, files)
            artifacts.append(dict(name=f"qa-{name}-key", digest=digest, expired=False, id=i))
        attempts = []

        def run(command, stdout, **options):
            index = command[-1].split("/")[-2]
            if index == "1" and not attempts:
                attempts.append(index)
                stdout.write(b"truncated")
                return
            stdout.write((self.root / f"{index}.zip").read_bytes())

        with patch.dict(os.environ, GITHUB_RUN_ID="11", GITHUB_RUN_ATTEMPT="1",
                        QA_HEAD="abc", GITHUB_REPOSITORY="engcapa/taomni"), patch(
                "ci_collect.GitHubArtifacts.listing", return_value=artifacts), patch(
                "ci_collect.subprocess.run", side_effect=run), patch("ci_collect.time.sleep") as pause:
            collect(self.dest, "key")
            pause.assert_called_once()
        target = self.dest / "windows-native-shard-3"
        self.assertEqual((target / "run-123/summary.json").read_bytes(), b"exact bytes")
        self.assertEqual((target / "run-123/runner_receipt.json").read_bytes(), b"receipt")
        self.assertEqual((target / "ci-outcome.json").read_bytes(), b"outcome")
        self.assertEqual((target / "build-identity.json").read_bytes(), b"build")
        self.assertEqual((self.dest / "frontend-unit-shard-1/vitest-receipt.json").read_bytes(), b"unit")
        self.assertFalse((self.dest / "linux-native").exists())
        self.assertFalse(list(self.root.rglob("image.png")))
        self.assertFalse(list(self.root.rglob("unsafe")))

    def test_receipt_attachments_are_present_and_complete_without_unpacking_the_workspaces(self):
        record = json.dumps({"artifacts": [
            {"path": "summary.json", "bytes": 2, "sha256": "sha256:" + hashlib.sha256(b"{}").hexdigest()},
            {"path": r"TC-A\shot.png", "bytes": 3, "sha256": "sha256:" + hashlib.sha256(b"png").hexdigest()},
        ]}).encode()
        for i, data in enumerate((b"png", b"bad", b"x", None)):
            with self.subTest(data=data):
                files = {"run-123/summary.json": b"{}", "run-123/runner_receipt.json": record}
                if data is not None:
                    files["run-123/TC-A/shot.png"] = data
                path, digest = self.archive(f"case-{i}", files)
                folder = self.dest / str(i)
                extract(path, digest, folder, "entry")
                self.assertEqual((folder / "run-123/runner_receipt.json").read_bytes(), record)
                self.assertFalse((folder / "run-123/TC-A/shot.png").exists())
                self.assertEqual((folder / "archive-error.txt").is_file(), data != b"png")

    def test_wrong_digest_or_ambiguous_nested_summary_fails(self):
        path, digest = self.archive("bad", {"other/run-42/summary.json": "{}"})
        with self.assertRaisesRegex(ValueError, "SHA-256"):
            extract(path, "wrong", self.dest, "entry")
        with self.assertRaisesRegex(ValueError, "nested"):
            extract(path, digest, self.dest, "entry")

    def test_driver_mirror_requires_verified_source(self):
        helper = Path(__file__).with_name("ci_linux_apt.sh")
        bash = shutil.which("bash")
        if os.name == "nt":
            bash = Path(shutil.which("git")).parents[1] / "bin/bash.exe"
        script = r"""
source "$1"
attempt=0
curl() {
  attempt=$((attempt + 1))
  while [[ "$1" != --output ]]; do shift; done
  echo "partial" > "$2"
  if [[ "$attempt" == 1 ]]; then return 28; fi
  [[ "$3" == https://mirror.csclub.uwaterloo.ca/* ]]
}
sha256sum() { cat >/dev/null; return "$HASH_STATUS"; }
download_dummy_driver test.tar.xz
"""
        for status in ("1", "0"):
            result = subprocess.run([bash, "-euc", script, "test", str(helper.resolve())],
                                    cwd=self.root, env={**os.environ, "HASH_STATUS": status},
                                    capture_output=True, text=True)
            self.assertEqual(result.returncode, int(status), result.stderr)
            self.assertFalse((self.root / "test.tar.xz.partial").exists())
            self.assertEqual((self.root / "test.tar.xz").exists(), status == "0")
