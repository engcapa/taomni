"""Read-only build and controller comparisons. No platform trust or CEF calls."""
from __future__ import annotations

from contextlib import contextmanager
import hashlib
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import MagicMock, patch

from candidate import PIN, VERSION
import probe
import source_evidence as sources


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


class ControllerInputsTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        self.candidate = self.root / "candidate-test"
        self.candidate.mkdir()
        self.project = self.root / "windows"
        self.project.mkdir()
        self.enterContext(patch.object(sources, "PROJECT", self.project))
        self.enterContext(patch.object(sources, "ROOT", self.root))
        self.enterContext(patch.object(probe, "WORK", self.root))
        for name in sources.VERIFIERS:
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(name.encode())
        inputs = {}
        for name in ("candidate.py", "CMakeLists.txt", "client.cc", "control.h", "host.cc",
                     "qa_profile.h", "qa_services.h", "Authenticode.cs", "sign-qa.ps1",
                     "package_qa.py", "probe.py", "engine.py", "win_process.py", "test_probe.py"):
            data = name.encode()
            (self.project / name).write_bytes(data)
            inputs[name] = digest(data)
        self.record = {"platform": "windows-x86_64", "cef": VERSION,
                       "distributionSha256": PIN.digest, "sources": inputs}
        self.build = self.candidate / "build.json"
        self.expected = self.store()
        self.enterContext(patch("candidate.authenticode", side_effect=AssertionError("Windows trust")))
        self.enterContext(patch("package_qa.make_package", side_effect=AssertionError("signing")))

    def store(self, raw=None):
        data = json.dumps(self.record).encode() if raw is None else raw
        self.build.write_bytes(data)
        return digest(data)

    def compare(self):
        return sources.compare_sources(self.candidate, self.expected)

    def test_build_and_runner_remain_separate_and_reproducible(self):
        initial = self.compare()
        self.assertEqual(initial.changes, {"build": [], "controller": []})
        initial.require_pin(initial.controller_sha256)
        (self.project / "win_process.py").write_bytes(b"joint deadline")
        (self.project / "source_evidence.py").write_bytes(b"controller input")
        (self.project / "test_probe.py").unlink()
        changed = self.compare()
        self.assertEqual(changed.changes, {"build": [], "controller": [
            {"name": "source_evidence.py", "change": "added"},
            {"name": "test_probe.py", "change": "removed"},
            {"name": "win_process.py", "change": "modified"},
        ]})
        self.assertNotEqual(changed.controller_sha256, initial.controller_sha256)
        self.assertEqual(changed.pins()["buildReceiptSha256"], self.expected)
        self.assertEqual(changed.pins()["controllerSha256"], changed.controller_sha256)
        self.assertEqual(changed.report()["runner"]["win_process.py"], digest(b"joint deadline"))
        self.assertEqual(set(changed.report()["verifiers"]), set(sources.VERIFIERS))
        identity = {key: changed.report()[key] for key in ("buildReceiptSha256", "runner", "verifiers")}
        encoded = json.dumps(identity, sort_keys=True, separators=(",", ":")).encode("ascii")
        self.assertEqual(digest(encoded), changed.controller_sha256)
        self.assertEqual(self.compare().controller_sha256, changed.controller_sha256)
        changed.require_pin(changed.controller_sha256)
        with self.assertRaisesRegex(ValueError, "controller"):
            changed.require_pin(initial.controller_sha256)
        self.assertEqual(digest(self.build.read_bytes()), self.expected)
        self.assertEqual(list(self.candidate.iterdir()), [self.build])

    def test_replay_uses_recorded_digests_without_replacing_them_with_current_sources(self):
        report = self.compare().report()
        (self.project / "engine.py").write_bytes(b"different future engine")
        self.assertNotEqual(self.compare().controller_sha256, report["controllerSha256"])
        self.assertEqual(sources.recorded_build(self.candidate, self.expected), self.record)
        self.assertEqual(sources.controller_digest(self.expected, report["runner"], report["verifiers"]),
                         report["controllerSha256"])

    def test_only_the_documented_modes_can_share_a_receipt(self):
        for modes in [["window", "stop", "deny", "host-window", "host-stop", "host-deny", "host-crash"],
                      ["window"] * 10, ["registered-deny"], ["install-window"]]:
            with self.subTest(modes=modes):
                probe.validate_modes(modes)
        for modes in [[], ["window"] * 11, ["custom"], ["window", "install-window"],
                      ["registered-deny", "host-deny"], ["registered-deny", "registered-deny"]]:
            with self.subTest(modes=modes), self.assertRaises(ValueError):
                probe.validate_modes(modes)

    def test_shared_workbench_files_are_bound_to_the_correct_pin(self):
        directory = self.project.parent / "surface"
        directory.mkdir()
        (directory / "qa_workbench.h").write_bytes(b"compiled")
        (directory / "bridge.py").write_bytes(b"controller")
        evidence = self.compare()
        self.assertEqual(evidence.changes["build"], [{"name": "qa_workbench.h", "change": "added"}])
        self.assertEqual(evidence.changes["controller"], [{"name": "bridge.py", "change": "added"}])
        with self.assertRaisesRegex(ValueError, "build input"):
            evidence.require_pin(evidence.controller_sha256)
        (self.project / "bridge.py").write_bytes(b"shadow")
        with self.assertRaisesRegex(ValueError, "ambiguous shared source"):
            self.compare()

    def test_controller_pin_cannot_approve_changed_compilation_or_signing_inputs(self):
        for name in ("candidate.py", "client.cc", "control.h", "CMakeLists.txt",
                     "host.cc", "sign-qa.ps1", "Authenticode.cs", "new.cc"):
            path = self.project / name
            with self.subTest(name=name):
                path.write_bytes(b"changed")
                item = self.compare()
                self.assertEqual(item.changes["build"][0]["name"], name)
                with self.assertRaisesRegex(ValueError, "build input"):
                    item.require_pin(item.controller_sha256)
                if name in self.record["sources"]:
                    path.write_bytes(name.encode())
                else:
                    path.unlink()

    def test_verification_helpers_and_receipt_identity_change_the_controller_pin(self):
        initial = self.compare()
        for name in sources.VERIFIERS:
            path = self.root / name
            path.write_bytes(b"changed")
            with self.assertRaisesRegex(ValueError, "controller"):
                self.compare().require_pin(initial.controller_sha256)
            path.write_bytes(name.encode())
        self.record["inventory"] = {}
        self.expected = self.store()
        with self.assertRaisesRegex(ValueError, "controller"):
            self.compare().require_pin(initial.controller_sha256)
        with self.assertRaisesRegex(ValueError, "receipt"):
            initial.recheck()

    def test_no_inference_from_incomplete_or_aliasing_source_lists(self):
        original = dict(self.record["sources"])
        for changes in ({}, {"../bad.py": "0" * 64}, {"not.py": "XX" * 32},
                        {"NUL.py": "0" * 64}, {"Probe.py": "0" * 64},
                        {"abc.py:stream": "0" * 64}, {"new.txt": False}):
            self.record["sources"] = {**original, **changes} if changes else {}
            self.expected = self.store()
            with self.subTest(changes=changes), self.assertRaises(ValueError):
                self.compare()
        self.record["sources"] = original
        del original["engine.py"]
        self.expected = self.store()
        with self.assertRaises(ValueError):
            self.compare()

    def test_wrong_pin_oversize_duplicates_and_wrong_distribution_fail_closed(self):
        raw = self.build.read_bytes()
        self.store(b"{")
        with self.assertRaisesRegex(ValueError, "receipt"):
            self.compare()
        for data in (b" " * (1024**2 + 1), b'{"sources":{},' + raw[1:],
                     raw.replace(PIN.digest.encode(), b"0" * 64), b"[]"):
            self.expected = self.store(data)
            with self.subTest(length=len(data)), self.assertRaises(ValueError):
                self.compare()

    def test_preflight_failure_precedes_outputs_installer_and_platform_operator(self):
        initial = self.compare()
        with patch("probe.installed") as installed, patch("probe.platform_trust") as trust:
            for name in ("engine.py", "client.cc"):
                (self.project / name).write_bytes(b"edited")
                with self.subTest(name=name), self.assertRaises(ValueError):
                    probe.run(self.candidate, self.expected, ["window"],
                              controller_sha256=initial.controller_sha256)
            installed.assert_not_called()
            trust.assert_not_called()
        self.assertEqual(list(self.candidate.iterdir()), [self.build])

    def test_launch_failure_and_post_run_source_drift_survive_together(self):
        initial = self.compare()

        def fail(*args, sources):
            self.assertEqual(sources.pins(), initial.pins())
            (self.project / "probe.py").write_bytes(b"changed")
            raise ValueError("client failed")

        engine = MagicMock()
        engine.run_engine.side_effect = fail
        with patch.dict(sys.modules, {"engine": engine}), patch("probe.installed") as installed, \
                patch("probe.materialize", return_value=Path("runtime")), \
                patch("probe.platform_trust") as trust, patch("probe.subprocess.check_output", return_value="head"):
            installed.return_value.__enter__.return_value.digest = "archive"
            installed.return_value.__enter__.return_value.proof = self.record
            with self.assertRaises(ExceptionGroup) as errors:
                probe.run(self.candidate, self.expected, ["window", "deny"],
                          controller_sha256=initial.controller_sha256)
            self.assertEqual([str(error) for error in errors.exception.exceptions],
                             ["client failed", "unexpected Windows CEF controller digest"])
            engine.run_engine.assert_called_once()
            trust.return_value.__exit__.assert_called_once()
            installed.return_value.__exit__.assert_called_once()
        report = json.loads(next(self.candidate.glob("run-*/run.json")).read_bytes())
        self.assertFalse(report["passed"])
        self.assertFalse(report["sourcesRechecked"])

    def test_drift_at_the_operator_boundary_never_reaches_the_engine(self):
        initial = self.compare()

        @contextmanager
        def trust(*_args):
            (self.project / "win_process.py").write_bytes(b"changed")
            yield

        engine = MagicMock()
        with patch.dict(sys.modules, {"engine": engine}), patch("probe.installed") as installed, \
                patch("probe.materialize", return_value=Path("runtime")), \
                patch("probe.platform_trust", trust), patch("probe.subprocess.check_output", return_value="head"):
            installed.return_value.__enter__.return_value.digest = "archive"
            installed.return_value.__enter__.return_value.proof = self.record
            with self.assertRaises(ExceptionGroup) as errors:
                probe.run(self.candidate, self.expected, ["window"],
                          controller_sha256=initial.controller_sha256)
            self.assertEqual(len(errors.exception.exceptions), 2)
            for failure in errors.exception.exceptions:
                self.assertRegex(str(failure), "controller")
            engine.run_engine.assert_not_called()
        report = json.loads(next(self.candidate.glob("run-*/run.json")).read_bytes())
        self.assertFalse(report["passed"])
        self.assertFalse(report["sourcesRechecked"])
        self.assertEqual(report["controllerSha256"], initial.controller_sha256)
        self.assertEqual(report["runner"], initial.report()["runner"])


if __name__ == "__main__":
    unittest.main()
