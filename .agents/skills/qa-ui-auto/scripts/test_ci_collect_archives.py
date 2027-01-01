"""Verify per-shard restoration and timeout recovery without a network or desktop."""
from contextlib import chdir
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

import yaml

from ci_collect import collect, extract
from qa_ui_auto import ci_job_results
from qa_ui_auto.ci_report import aggregate, selection_digest
import test_ci_report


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
            path, digest = self.archive(i, files)
            artifacts.append(dict(name=f"qa-{name}-key", digest=digest, expired=False, id=i,
                                  workflow_run=dict(id=11, head_sha="workflow"), size_in_bytes=path.stat().st_size))
        attempts = []

        def run(command, stdout, **options):
            index = command[-1].split("/")[-2]
            if index == "1" and not attempts:
                attempts.append(index)
                stdout.write(b"truncated")
                return
            stdout.write((self.root / f"{index}.zip").read_bytes())

        with patch.dict(os.environ, GITHUB_RUN_ID="11", GITHUB_RUN_ATTEMPT="1",
                        QA_HEAD="abc", GITHUB_SHA="workflow", GITHUB_REPOSITORY="engcapa/taomni"), patch(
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

    def collect_fixture(self, folders, mutate):
        artifacts = []
        for i, (label, files) in enumerate(folders.items(), 1):
            path, digest = self.archive(i, files)
            artifacts.append(dict(id=i, name=f"qa-{label}-key", digest=digest, expired=False,
                                  workflow_run=dict(id=11, head_sha="workflow"), size_in_bytes=path.stat().st_size))
        mutate(artifacts)

        def download(command, stdout, **options):
            index = command[-1].split("/")[-2]
            stdout.write((self.root / f"{index}.zip").read_bytes())

        with patch.dict(os.environ, GITHUB_RUN_ID="11", GITHUB_RUN_ATTEMPT="1", QA_HEAD="commit",
                        GITHUB_SHA="workflow", GITHUB_REPOSITORY="engcapa/taomni"), patch(
                "ci_collect.GitHubArtifacts.listing", return_value=artifacts), patch(
                "ci_collect.subprocess.run", side_effect=download), patch("ci_collect.time.sleep"):
            collect(self.dest, "key")

    def test_bad_archives_keep_healthy_receipts_visible_and_fail_both_gates(self):
        plan, folder = test_ci_report.ReportTests().example(self.root, status="failed")
        plan["entries"].extend([dict(plan["entries"][0], id=f"other-{i}") for i in range(4)])
        outcome = folder.parent / "ci-outcome.json"
        updated = dict(json.loads(outcome.read_bytes()), selection_sha256=selection_digest(plan))
        outcome.write_text(json.dumps(updated))
        files = {str(p.relative_to(folder.parent).as_posix()): p.read_bytes()
                 for p in folder.parent.rglob("*") if p.is_file()}
        folders = {"selection": {"selection.json": json.dumps(plan)}, "linux-browser": files,
                   **{f"other-{i}": files for i in range(4)}}

        def damage(rows):
            rows[2]["digest"] = "sha256:" + "0" * 64
            rows[3]["size_in_bytes"] += 1
            rows[4]["workflow_run"]["id"] = 12
            rows.append(dict(rows[5], id=999))

        with self.assertRaisesRegex(RuntimeError, "other-0.*other-1.*other-2.*other-3"):
            self.collect_fixture(folders, damage)
        result = aggregate(plan, self.dest)
        self.assertFalse(result["report_ok"])
        self.assertFalse(result["passed"])
        self.assertEqual(result["entries"][0]["counts"], {"failed": 1})
        self.assertFalse(result["entries"][0]["errors"])
        for row in result["entries"][1:]:
            self.assertFalse(row["counts"])
            self.assertTrue(any("original ZIP" in error for error in row["errors"]))
            self.assertFalse((self.dest / row["id"] / "ci-outcome.json").exists())

    def test_stale_selection_never_reaches_the_always_run_report_step(self):
        files = {"selection": {"selection.json": json.dumps(dict(head="commit", run_id="11", attempt="2"))}}
        with self.assertRaisesRegex(ValueError, "selection differs"):
            self.collect_fixture(files, lambda rows: None)
        self.assertFalse((self.dest / "selection.json").exists())
        workflow = Path(__file__).resolve().parents[4] / ".github/workflows/qa-ui-auto-platforms.yml"
        steps = yaml.safe_load(workflow.read_text())["jobs"]["summarize"]["steps"]
        transfer = next(s for s in steps if "ci_collect.py" in s.get("run", ""))
        report = next(s for s in steps if s.get("name") == "Verify results")
        self.assertLess(steps.index(transfer), steps.index(report))
        self.assertNotIn("continue-on-error", transfer)
        self.assertNotIn("continue-on-error", report)
        for term in ("always()", "needs.plan.result == 'success'", "hashFiles('qa-ui-auto-report/selection.json')"):
            self.assertIn(term, report["if"])

    def test_requested_supporting_contracts_cannot_be_skipped(self):
        common = {"native-contracts"}
        cases = [("all", common | {"frontend-contracts", "tool-contracts", "sftp-contracts"}),
                 ("selected", common | {"selected-build-checks"})]
        for scope, required in cases:
            for skip in [None, *required]:
                jobs = {k: dict(result="success" if k != skip else "skipped") for k in required}
                jobs["plan"] = dict(result="success", outputs=dict(has_native="true", has_contracts="true"))
                with self.subTest(scope=scope, skip=skip), TemporaryDirectory() as tmp, chdir(tmp), patch.dict(
                        os.environ, GITHUB_STEP_SUMMARY="out", QA_JOB_RESULTS=json.dumps(jobs),
                        GITHUB_EVENT_NAME="workflow_dispatch"):
                    root = Path("qa-ui-auto-report")
                    root.mkdir()
                    (root / "selection.json").write_text(json.dumps(dict(scope=scope)))
                    summary = root / "ci-summary.json"
                    summary.write_text(json.dumps(dict(report_ok=True, passed=False, failures=[], infrastructure_errors=[])))
                    self.assertEqual(ci_job_results.main(), int(bool(skip)))
                    self.assertEqual(json.loads(summary.read_bytes())["report_ok"], not skip)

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
