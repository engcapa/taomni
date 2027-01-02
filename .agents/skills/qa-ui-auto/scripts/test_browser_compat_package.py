"""Offline guards on comparison evidence and on the limited host interrupter."""
from __future__ import annotations

import base64
import hashlib
import json
import re
from pathlib import Path
import tempfile
import tomllib
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import yaml

from qa_ui_auto.fixtures.browser_compat import monitor, package, posix_metrics
from qa_ui_auto.steps import StepError


class PackageGuardTests(unittest.TestCase):
    def test_signed_versions_match_the_host_lock_and_every_visible_rollback_step(self):
        core = package.ROOT / "src-tauri"
        module = core / "plugins" / "tao-browser"
        manifest = json.loads((module / "module.json").read_bytes())
        cargo = tomllib.loads((module / "Cargo.toml").read_text(encoding="utf-8"))["package"]
        lock = tomllib.loads((core / "Cargo.lock").read_text(encoding="utf-8"))
        base = manifest["version"]
        self.assertEqual((cargo["name"], cargo["version"]), (package.NAME, base))
        self.assertEqual([p["version"] for p in lock["package"] if p["name"] == package.NAME], [base])
        major, minor, patch_number = map(int, base.split("."))
        upgrade = f"{major}.{minor}.{patch_number + 1}"
        self.assertEqual(package.VERSION, {"current": base, "upgrade": upgrade, "legacy": "0.1.0"})

        cases = package.ROOT / "qa-ui-auto-tests" / "cases"
        for number, expected in {
            7: [base, upgrade, base, base],
            12: [base],
            13: [base, upgrade, upgrade, upgrade, upgrade, base, base],
        }.items():
            path, = cases.glob(f"TC-BV2-COMPAT-{number:03}-*.testcase.yaml")
            steps = yaml.safe_load(path.read_bytes())["steps"]
            versions = [step["assert_text"]["contains"] for step in steps
                        if step.get("assert_text", {}).get("selector") == '[data-testid="bv2-host-version"]']
            self.assertEqual(versions, expected, number)
            selectors = [version for step in steps
                         for version in re.findall(r'data-version="([^"]+)"', str(step.get("wait_for", "")))]
            self.assertEqual(selectors, expected, number)

    def test_linux_reap_hints_cannot_replace_a_real_failed_retirement(self):
        row = dict(schema=1, platform="linux-x86_64", phase="shutdown", diagnostic=False,
                   failure="browser-missing-shutdown", exitCode=105, admitted=True, retired=True,
                   binding="a"*64, evidence=None)
        with patch.object(posix_metrics, "target", return_value="linux-x86_64"):
            for hint in ["reap-sigterm", "reap-sigpipe", "reap-sigsys", "reap-sigsegv", "reap-sigabrt", "reap-sigtrap",
                         "reap-sigkill", "reap-signal", "reap-one", "reap-nonzero", "reap-mismatch"]:
                record = dict(row, notices=["cef-fatal", hint])
                self.assertEqual(posix_metrics.project(json.dumps(record)), record)
                for change in [dict(exitCode=None), dict(exitCode=0), dict(exitCode=78),
                               dict(failure=None), dict(notices=[hint, hint]),
                               dict(notices=[hint, "reap-signal"]), dict(notices=[hint + " pid=1"]),
                               dict(notices=["reap-gpu"]), dict(notices=[{"path": "untrusted"}])]:
                    with self.assertRaises(StepError):
                        posix_metrics.project(json.dumps({**record, **change}))
        with patch.object(posix_metrics, "target", return_value="darwin-arm64"):
            with self.assertRaises(StepError):
                posix_metrics.project(json.dumps(dict(row, platform="darwin-arm64", notices=["reap-signal"])))

    def test_bootstrap_markers_are_fixed_and_only_annotate_failed_linux_starts(self):
        native = package.ROOT / "src-tauri/plugins/tao-browser/native"
        emitted = {"boot-" + name for path in ("engine.cc", "context.cc")
                   for name in re.findall(r'TAO_BOOTSTRAP_MARK\("([a-z-]+)"\)', (native / path).read_text())}
        self.assertEqual(emitted, posix_metrics.BOOT_STAGES | posix_metrics.BOOT_FAILURES)
        row = dict(schema=1, platform="linux-x86_64", phase="bootstrap", diagnostic=False,
                   failure="browser-installed-runtime", exitCode=105, admitted=False, retired=True,
                   binding="a"*64, evidence=None, notices=["boot-initialize", "boot-request-callback", "reap-one"])
        with patch.object(posix_metrics, "target", return_value="linux-x86_64"):
            for hint in emitted:
                record = dict(row, notices=sorted({"boot-initialize", hint, "reap-one"}))
                self.assertEqual(posix_metrics.project(json.dumps(record)), record)
            for change in [dict(phase="live"), dict(phase="context"), dict(admitted=True),
                           dict(diagnostic=True), dict(failure=None), dict(exitCode=0),
                           dict(notices=["boot-fail-profile-in-use"]),
                           dict(notices=["boot-initialize", "boot-initialize"]),
                           dict(notices=["boot-initialize", "boot-request-callback /private"]),
                           dict(notices=["boot-initialize", "boot-fail-unknown"]),
                           dict(notices=["boot-initialize", "boot-initialized", "boot-fail-process-notified"]),
                           dict(notices=["boot-initialize", "boot-fail-background-pref", "boot-fail-proxy-pref"])]:
                with self.subTest(change=change), self.assertRaises(StepError):
                    posix_metrics.project(json.dumps({**row, **change}))
        with patch.object(posix_metrics, "target", return_value="darwin-aarch64"), self.assertRaises(StepError):
            posix_metrics.project(json.dumps(dict(row, platform="darwin-aarch64", notices=["boot-initialize"])))

    def test_posix_receipts_reject_unbound_traffic_and_free_form_errors(self):
        evidence = dict(namespaceSdk=True, trafficOrder=posix_metrics.TRAFFIC,
                        intent=[[1, 1] for _ in range(7)], outbound=[0]*9, inbound=[0]*9)
        row = dict(schema=1, platform="linux-x86_64", phase="shutdown", diagnostic=False,
                   failure=None, notices=[], exitCode=0, admitted=True, retired=True,
                   binding="a"*64, evidence=evidence)
        with patch.object(posix_metrics, "target", return_value="linux-x86_64"):
            self.assertEqual(posix_metrics.project(json.dumps(row)),row)
            for change in [dict(binding=""), dict(notices=["raw input"]), dict(url="page"),
                           dict(exitCode=False), dict(failure="private/identity"),
                           dict(evidence=dict(evidence, outbound=[True]*9)),
                           dict(evidence=dict(evidence, trafficOrder=list(reversed(posix_metrics.TRAFFIC))))]:
                with self.assertRaises(StepError):
                    posix_metrics.project(json.dumps({**row, **change}))
        with patch.object(monitor, "WINDOWS", False), patch.object(posix_metrics, "collect") as collect:
            owner = monitor.Census(Mock(), Mock(), [], {}, {}, {}, ("a"*64,))
            collect.return_value = [row]
            self.assertEqual(owner.normal_exit(Mock()), {"nativeExit":[row]})
            for values in [[], [row,row], [dict(row, exitCode=2)], [dict(row, retired=False)],
                           [dict(row, notices=["cef-fatal"])], [dict(row,binding="b"*64)]]:
                collect.return_value = values
                with self.assertRaises(StepError):
                    owner.normal_exit(Mock())

    def test_envelope_rejects_relabelled_platform_member_and_changed_payload(self):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        key = Ed25519PrivateKey.generate()
        def enc(value):
            return base64.b64encode(value).decode("ascii")
        kid = b"key-id01"
        public = enc(b"untrusted comment: test\n" + base64.b64encode(b"Ed" + kid + key.public_key().public_bytes_raw()))
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory).resolve() / package.ARCHIVE
            path.write_bytes(b"test-only")
            content = hashlib.sha256(path.read_bytes()).hexdigest()
            signature = key.sign(hashlib.blake2b(path.read_bytes()).digest())
            comment = (f"id={package.NAME} version=0.3.0 platform={package.target()} "
                       f"coreApiVersion=1 sha256={content}")
            envelope = "\n".join(["untrusted comment: test", enc(b"ED" + kid + signature),
                                  "trusted comment: " + comment,
                                  enc(key.sign(signature + comment.encode("ascii")))])
            package.authenticate(path, envelope, public, content, "0.3.0")
            for field in ("version", "platform", "sha256", "coreApiVersion"):
                with self.assertRaises(StepError):
                    package.authenticate(path, envelope.replace(field+"=", field+"=x"), public, content, "0.3.0")
            with self.assertRaises(StepError):
                package.authenticate(path, envelope, public, content, "0.3.1")
            path.write_bytes(b"test-only!")
            with self.assertRaises(StepError):
                package.authenticate(path, envelope, public, content, "0.3.0")

    def test_a_different_or_shared_marker_never_proves_release(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            path = root / ".cef-owner"
            path.write_bytes(b"a" * 36)
            identity = monitor.identity(path)
            link = root / "copy"
            link.hardlink_to(path)
            with self.assertRaises(StepError):
                monitor.identity(path)
            link.unlink()
            path.rename(link)
            path.write_bytes(b"b" * 36)
            self.assertNotEqual(monitor.identity(path), identity)
            path.write_bytes(b"short")
            with self.assertRaises(StepError):
                monitor.identity(path)

    def test_unknown_process_roles_and_ambiguous_arguments_fail_closed(self):
        self.assertEqual(monitor.classify(["engine"]), "browser")
        self.assertEqual(monitor.classify(["engine", "--type=utility",
                                          "--utility-sub-type=network.mojom.NetworkService"]), "network")
        self.assertEqual(monitor.classify(["engine", "--type=utility"]), "unknown")
        with self.assertRaises(StepError):
            monitor.classify(["engine", "--type=renderer", "--type=zygote"])

    def test_interruption_requires_live_original_parent_and_archive_digest(self):
        host = Mock()
        instance = monitor.Census(Mock(), host, [Mock()], {}, {}, {})
        with patch.object(monitor, "discover", return_value=(Mock(), host)):
            with self.assertRaises(StepError):
                instance.interrupt(None)
        with tempfile.TemporaryDirectory() as directory, \
                patch.object(monitor, "discover", return_value=(instance.desktop, host)), \
                patch.object(monitor, "alive", return_value=True):
            path = Path(directory) / "fixture"
            path.write_bytes(b"changed")
            host.exe.return_value = str(path)
            with self.assertRaises(StepError):
                instance.interrupt(SimpleNamespace(record={"current": {"host": "a" * 64}}))
            host.kill.assert_not_called()


if __name__ == "__main__":
    unittest.main()
