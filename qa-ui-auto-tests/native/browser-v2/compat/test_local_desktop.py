"""Verify local desktop boundaries without running a driver or modifying user profiles."""
import hashlib
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import local_desktop as local
import local_checks
import tao_v3
import zipfile

sys.path.insert(0, str(local.SCRIPTS))
from qa_ui_auto.provenance import input_digest


class LocalDesktopTest(unittest.TestCase):
    def test_no_remote_launch_or_reused_trust(self):
        for system in ("Darwin", "Windows"):
            base = dict(system=system, clean=True, rosetta=False)
            local.guard(base, {})
            for override in (dict(system="Linux"), dict(clean=False), dict(rosetta=True)):
                with self.assertRaises(ValueError):
                    local.guard({**base, **override}, {})
            for key in ("GITHUB_ACTIONS", "QA_NATIVE_ARTIFACT", "TAOMNI_CEF_COMPAT_PIN",
                        "TAOMNI_QA_BROWSER_DIAGNOSTIC", "TAOMNI_QA_BROWSER_PUBLIC",
                        "TAOMNI_LOCAL_QA_MODULE_PINS", "NEWMOB_DATA_DIR"):
                with self.assertRaises(ValueError):
                    local.guard(base, {key: "1"})

    def test_only_fixed_contracts_no_credentials(self):
        for system in ("Darwin", "Windows"):
            plan = list(local_checks.schedule(system))
            self.assertEqual("session-pipes" in {k for k, _, _, _ in plan}, system == "Windows")
            self.assertEqual({v for _, tasks, _, _ in plan for v in tasks.split()},
                             {f"{i:02}" for i in range(1, 8)})
        with tempfile.TemporaryDirectory() as tmp:
            row = dict(id="test", exitCode=1)
            local_checks.summarize(row, "FAIL: test_safe (user.private)\nRan 1 test in 1s\nSECRET=private")
            self.assertEqual(row["status"], "failed")
            self.assertEqual(row["failures"], ["test_safe"])
            report = dict(runId="test", results=[row])
            with zipfile.ZipFile(tao_v3.export(report, Path(tmp))) as z:
                self.assertEqual(z.namelist(), ["report.json", "SHA256SUMS"])
                raw = z.read("report.json")
                self.assertNotIn(b"private", raw)
                self.assertEqual(json.loads(raw), report)
                self.assertEqual(hashlib.sha256(raw).hexdigest(), z.read("SHA256SUMS").decode().split()[0])

    def test_native_summary_must_match_profile_case_build_and_receipt(self):
        ids = local.cases("Darwin")
        case = ids[0]
        def record(cid):
            source, = (local.ROOT / "qa-ui-auto-tests/cases").glob(cid + "-*.testcase.yaml")
            return dict(id=cid, case_sha256=input_digest(source), status="passed")
        build = dict(identifier="com.taomni.app.qa", binary_sha256="a"*64, source_sha256="b"*64,
                     profile="release")
        result = dict(cases=[record(cid) for cid in ids],
                      platform="Darwin", mode="native", workers=1, identity_stable=True, dry_run=False,
                      native_identity=build, identity=dict(source_sha256="b"*64), exit_code=0,
                      selection=dict(selected=ids), totals=dict(passed=len(ids)))
        with tempfile.TemporaryDirectory() as tmp, patch(
                "qa_ui_auto.runner_receipt.verify_runner_receipt", return_value={"valid": True}) as verify:
            folder = Path(tmp) / "run-mac"
            folder.mkdir()
            def write(data):
                raw = json.dumps(data).encode()
                (folder / "summary.json").write_bytes(raw)
                binding = dict(path="summary.json", bytes=len(raw), sha256="sha256:" + hashlib.sha256(raw).hexdigest())
                (folder / "runner_receipt.json").write_text(json.dumps(dict(
                    artifacts=[binding], purpose="native-runner", exitCode=0)), encoding="utf-8")
            def read():
                return local.check_receipt(Path(tmp), build, "Darwin", 0)
            write(result)
            self.assertEqual([r["id"] for r in read()["cases"]], ids)
            self.assertTrue(read()["passed"])
            for mutation in (dict(platform="Windows"), dict(identity_stable=False), dict(dry_run=True),
                             dict(native_identity={**build, "identifier": "com.taomni.app"}),
                             dict(native_identity={**build, "binary_sha256": "other"}),
                             dict(cases=[dict(id=case, case_sha256="stale", status="passed")])):
                write({**result, **mutation})
                with self.assertRaises(ValueError):
                    read()
            write(result)
            verify.return_value = {"valid": False}
            with self.assertRaises(ValueError):
                read()
