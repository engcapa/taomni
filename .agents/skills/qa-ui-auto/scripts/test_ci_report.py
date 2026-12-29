import json
from pathlib import Path
import tempfile
import unittest

from qa_ui_auto.ci import aggregate, selection_digest, write_json
from qa_ui_auto.runner_receipt import emit_runner_receipt
from qa_ui_auto.linux_profiles import LINUX_PROFILES


class ReportTests(unittest.TestCase):
    def example(self, root, status='passed'):
        entry = dict(id="linux-browser", mode="browser", platform="Linux", platform_key="linux",
                     runner="ubuntu-24.04", arch="X64", workers=1, capabilities=[],
                     selected_ids=["TC-X"], case_digests={"TC-X": "case-hash"})
        manifest = dict(head="commit", run_id="11", attempt="1", entries=[entry], builds=[],
                        identity={"source_sha256": "source", "runner_sha256": "runner"}, gaps=[], unreviewed=[])
        run = root / "linux-browser" / "run-1"
        run.mkdir(parents=True)
        code = 1 if status == "failed" else 0
        summary = dict(exit_code=code, mode="browser", platform="Linux", workers=1, dry_run=False,
                       identity_stable=True, identity=manifest["identity"],
                       runner_image={"label": "ubuntu-24.04", "architecture": "X64"},
                       selection={"selected": ["TC-X"]}, cases=[{"id": "TC-X", "status": status,
                                                                "case_sha256": "case-hash"}])
        summary["totals"] = {"total": 1, **{k: int(status == k) for k in ("passed", "failed", "skipped")}}
        self.write_receipt(run, summary)
        outcome = dict(head="commit", run_id="11", attempt="1", entry="linux-browser", exit_code=0,
                       stage="complete", runner_exit_code=code, selection_sha256=selection_digest(manifest))
        if code:
            outcome["case_result_exit_code"] = code
        write_json(run.parent / "ci-outcome.json", outcome)
        return manifest, run

    @staticmethod
    def write_receipt(run, summary):
        write_json(run / "summary.json", summary)
        emit_runner_receipt(report_root=run, mode=summary["mode"], executed_cmd=["qa-test"],
                            started_at="2026-09-20T00:00:00+00:00", finished_at="2026-09-20T00:00:01+00:00",
                            duration_sec=1, exit_code=summary["exit_code"])

    def test_valid_receipt_still_requires_the_planned_runner_architecture_and_worker_count(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            manifest, run = self.example(root)
            summary = json.loads((run / "summary.json").read_bytes())
            for change in (dict(runner_image={}), dict(runner_image={"label": "ubuntu-24.04", "architecture": "ARM64"}),
                           dict(runner_image={"label": "ubuntu-22.04", "architecture": "X64"}), dict(workers=2)):
                with self.subTest(change=change):
                    self.write_receipt(run, {**summary, **change})
                    result = aggregate(manifest, root)
                    self.assertFalse(result["report_ok"])
                    self.assertIn("runner", result["infrastructure_errors"][0]["message"])

    def test_even_matching_exit_codes_must_agree_with_the_reported_case_status(self):
        for status, code in (("passed", 1), ("skipped", 1), ("failed", 0)):
            with self.subTest(status=status), tempfile.TemporaryDirectory() as d:
                root = Path(d)
                manifest, run = self.example(root, status)
                summary = json.loads((run / "summary.json").read_bytes())
                self.write_receipt(run, dict(summary, exit_code=code))
                path = run.parent / "ci-outcome.json"
                outcome = json.loads(path.read_bytes())
                outcome.update(runner_exit_code=code, case_result_exit_code=code)
                write_json(path, outcome)
                result = aggregate(manifest, root)
                self.assertFalse(result["report_ok"])
                self.assertFalse(result["passed"])
                self.assertEqual(result["entries"][0]["counts"], {status: 1})
                self.assertIn("exit code", result["infrastructure_errors"][0]["message"])

    def test_interrupted_or_incomplete_process_cannot_certify_an_ordinary_case_failure(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            manifest, run = self.example(root, "failed")
            outcome_path = run.parent / "ci-outcome.json"
            original = json.loads(outcome_path.read_bytes())
            self.assertTrue(aggregate(manifest, root)["report_ok"])
            for change in (dict(stage="cases"), dict(runner_exit_code=None), dict(runner_exit_code=-9),
                           dict(runner_exit_code=0), dict(case_result_exit_code=0), dict(exit_code=False)):
                with self.subTest(change=change):
                    write_json(outcome_path, {**original, **change})
                    result = aggregate(manifest, root)
                    self.assertFalse(result["report_ok"])
                    self.assertFalse(result["passed"])
                    self.assertEqual(result["entries"][0]["counts"], {"failed": 1})

    def test_an_incomplete_archive_keeps_case_counts_and_fails_workflow_evidence(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            manifest, run = self.example(root, "failed")
            (run.parent / "archive-error.txt").write_text("receipt payload missing from original archive")
            result = aggregate(manifest, root)
            self.assertFalse(result["report_ok"])
            self.assertEqual(result["entries"][0]["counts"], {"failed": 1})
            self.assertIn("receipt payload", result["infrastructure_errors"][0]["message"])

    def test_valid_receipt_and_exact_scope_pass(self):
        with tempfile.TemporaryDirectory() as d:
            root=Path(d); manifest,_=self.example(root)
            self.assertTrue(aggregate(manifest,root)['passed'])

    def test_green_paired_report_preserves_scope_without_importing_an_unexecuted_prior_pass(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            manifest, run = self.example(root)
            scope = {"kind":"explicit-platform-case-pairs", "requested":{"linux/browser":["TC-X"]},
                     "prerequisite_only":{}, "scope_only":True}
            manifest["paired_selection"] = scope
            outcome_path = run.parent / "ci-outcome.json"
            outcome = json.loads(outcome_path.read_text())
            outcome["selection_sha256"] = selection_digest(manifest)
            write_json(outcome_path, outcome)
            result = aggregate(manifest, root)
            self.assertTrue(result["passed"])
            self.assertEqual(result["paired_selection"], scope)
            self.assertEqual([g["selected"] for g in result["groups"]], [1])
            self.assertEqual(result["not_applicable"], [])

    def test_matching_source_without_a_profile_receipt_cannot_certify_the_profile(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            manifest, run = self.example(root)
            manifest['module_profile'] = {'name': 'core-only', 'modules': {}}
            outcome_path = run.parent / 'ci-outcome.json'
            outcome = json.loads(outcome_path.read_text())
            outcome['selection_sha256'] = selection_digest(manifest)
            write_json(outcome_path, outcome)
            result = aggregate(manifest, root)
            self.assertFalse(result['passed'])
            self.assertTrue(any('case lacks the selected installation profile' in error
                                for error in result['entries'][0]['errors']))

    def test_shard_group_failure_key_and_missing_shard_are_preserved(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            manifest, run = self.example(root, 'failed')
            entry = manifest['entries'][0]
            entry['group_id'] = 'logical-browser'
            manifest['groups'] = [{'id': 'logical-browser', 'selected_ids': ['TC-X', 'TC-Y']}]
            manifest['entries'].append({**entry, 'id': 'second-shard', 'selected_ids': ['TC-Y'],
                                        'case_digests': {'TC-Y': 'hash-y'}})
            outcome = json.loads((run.parent / 'ci-outcome.json').read_text())
            outcome['selection_sha256'] = selection_digest(manifest)
            write_json(run.parent / 'ci-outcome.json', outcome)
            result = aggregate(manifest, root)
            self.assertFalse(result['report_ok'])
            self.assertEqual(result['failures'][0]['group_id'], 'logical-browser')
            self.assertEqual(result['groups'][0]['selected'], 2)
            self.assertEqual(result['groups'][0]['counts']['failed'], 1)
            self.assertEqual(len(result['groups'][0]['shards']), 2)
            manifest['entries'][1]['selected_ids'] = ['TC-X']
            with self.assertRaisesRegex(ValueError, 'duplicate'):
                aggregate(manifest, root)

    def test_skip_never_becomes_pass(self):
        with tempfile.TemporaryDirectory() as d:
            root=Path(d); manifest,_=self.example(root,'skipped')
            result = aggregate(manifest,root)
            self.assertFalse(result['passed'])
            self.assertTrue(result['report_ok'])

    def test_case_failure_is_report_content_not_infrastructure_failure(self):
        with tempfile.TemporaryDirectory() as d:
            root=Path(d); manifest,_=self.example(root,'failed')
            result = aggregate(manifest,root)
            self.assertFalse(result['passed'])
            self.assertTrue(result['report_ok'])
            self.assertFalse(result['infrastructure_errors'])

    def test_tampered_summary_and_missing_combination_fail(self):
        with tempfile.TemporaryDirectory() as d:
            root=Path(d); manifest,run=self.example(root)
            (run/'summary.json').write_text((run/'summary.json').read_text()+' ')
            self.assertFalse(aggregate(manifest,root)['passed'])
            self.assertFalse(aggregate(manifest,root)['report_ok'])
            (run/'summary.json').unlink()
            self.assertFalse(aggregate(manifest,root)['passed'])

    def test_other_invocation_outcome_cannot_certify_selected_run(self):
        with tempfile.TemporaryDirectory() as d:
            root=Path(d); manifest,_=self.example(root)
            path=root/'linux-browser'/'ci-outcome.json'
            outcome=json.loads(path.read_text()); outcome['run_id']='another-run'
            write_json(path,outcome)
            result=aggregate(manifest,root)
            self.assertFalse(result['passed'])
            self.assertIn('execution selection/run identity differs',result['entries'][0]['errors'])

    def test_native_report_cannot_certify_a_different_linux_session(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            manifest, run = self.example(root)
            entry = manifest['entries'][0]
            entry.update(mode="native", runner="ubuntu-26.04", build_id="native-build-linux-x64-release",
                         capabilities=["release"], desktop=LINUX_PROFILES["ubuntu-26.04-wayland"].identity("ubuntu-26.04-wayland"))
            manifest["builds"] = [dict(id=entry["build_id"], platform_key="linux", arch="X64",
                                       runner="ubuntu-22.04", profile="release")]
            summary = json.loads((run / "summary.json").read_text())
            identity = dict(identifier="com.taomni.app.qa", binary_sha256="b" * 64, source_sha256="source", profile="release")
            summary.update(mode="native", native_identity=identity, desktop_identity={**entry["desktop"], "ready": True},
                           runner_image={"label": "ubuntu-26.04", "architecture": "X64"})
            build = run.parent / "build-identity.json"
            write_json(build, identity)
            outcome = json.loads((run.parent / 'ci-outcome.json').read_text())
            outcome['selection_sha256'] = selection_digest(manifest)
            write_json(run.parent / 'ci-outcome.json', outcome)

            self.write_receipt(run, summary)
            self.assertTrue(aggregate(manifest, root)['passed'])
            for change in (dict(profile="debug"), dict(source_sha256="other"), dict(identifier="com.taomni.app"),
                           dict(binary_sha256="different")):
                with self.subTest(change=change):
                    write_json(build, {**identity, **change})
                    self.assertFalse(aggregate(manifest, root)["report_ok"])
            debug = {**identity, "profile": "debug"}
            write_json(build, debug)
            self.write_receipt(run, dict(summary, native_identity=debug))
            self.assertFalse(aggregate(manifest, root)["report_ok"])
            write_json(build, identity)
            summary['desktop_identity']['session_type'] = 'x11'
            self.write_receipt(run, summary)
            result = aggregate(manifest, root)
            self.assertFalse(result['report_ok'])
            self.assertTrue(any('desktop profile/session differs' in error for error in result['entries'][0]['errors']))
