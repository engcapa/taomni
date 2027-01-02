"""The disposable macOS TLS lab owns identities, never the user's trust store."""
from __future__ import annotations

import asyncio
import base64
from contextlib import ExitStack
import json
import os
from pathlib import Path
import shutil
import ssl
import subprocess
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch
from uuid import uuid4

from qa_ui_auto.fixtures import browser_compat
from qa_ui_auto.fixtures.browser_compat import lab_access, macos_trust as mac, posix_metrics, runner_trust
from qa_ui_auto.steps import StepError


class MacTrust(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.name = "a4" * 8 + ".bv3.example.org"
        self.cert, _, _, _ = lab_access.certificates(self.root, self.name)
        self.anchor = mac.policy(self.cert, self.name)

    def test_anchor_contains_one_case_ca_and_only_exact_lab_hosts(self):
        row, = self.anchor
        self.assertEqual(base64.b64decode(row["certificate"], validate=True),
                         ssl.PEM_cert_to_DER_cert(self.cert.read_text()))
        self.assertEqual(row["constraints"], {
            "permitted_dns_names": [self.name, "wrong.invalid"],
            "permitted_cidrs": [lab_access.IP + "/32", lab_access.V6 + "/128"]})
        for host in ["*.bv3.example.org", "example.org", "localhost", "a4.invalid", "private-" + self.name]:
            with self.assertRaises(StepError):
                mac.policy(self.cert, host)

    def test_mac_security_checks_authority_mismatch_and_correct_negative_control_san(self):
        def verify(*args):
            self.assertEqual(args[:5], ("/usr/bin/security", "verify-cert", "-L", "-p", "ssl"))
            self.assertEqual(args[5:8:2], ("-s", "-c"))
            if "-r" not in args or args[6] == self.name and args[8].name == "cert-0.pem":
                raise subprocess.CalledProcessError(1, "verify-cert")
            self.assertEqual(args[9:], ("-r", self.cert))
        with patch.object(runner_trust, "SYSTEM_NAME", "Darwin"), patch.object(
                runner_trust, "command", side_effect=verify) as commands:
            runner_trust.verify(self.root, self.name)
        self.assertEqual([(call.args[6], call.args[8].name, "-r" in call.args) for call in commands.call_args_list],
                         [(self.name, "cert-1.pem", False), (self.name, "cert-1.pem", True),
                          (self.name, "cert-0.pem", True), ("wrong.invalid", "cert-0.pem", True)])
        for accept in ("outside", "wrong"):
            def compromised(*args):
                if accept == "wrong" and "-r" not in args:
                    raise subprocess.CalledProcessError(1, "verify-cert")
            with self.subTest(accept=accept), patch.object(runner_trust, "SYSTEM_NAME", "Darwin"), patch.object(
                    runner_trust, "command", side_effect=compromised), self.assertRaises(StepError):
                runner_trust.verify(self.root, self.name)

    def test_preparation_readback_and_removal_refuse_substitution(self):
        directory = self.root / "owned"
        with patch.object(runner_trust, "SYSTEM_NAME", "Darwin"), patch.object(
                runner_trust, "location", return_value=(directory, (19,))), patch.object(
                runner_trust, "command", return_value=""), patch.object(runner_trust, "verify"):
            runner_trust.prepare()
            folder, _ = runner_trust.read(19)
            recipe = folder / mac.FILE
            original = recipe.read_bytes()
            recipe.write_bytes(b"[]")
            with self.assertRaises(StepError):
                runner_trust.read(19)
            with self.assertRaises(RuntimeError):
                runner_trust.cleanup()
            self.assertTrue(recipe.is_file())
            for leaf in ("key-1.pem", "key-0.pem"):
                self.assertFalse((folder / leaf).exists())
            recipe.write_bytes(original)
            runner_trust.cleanup()
            self.assertFalse(directory.exists())


@unittest.skipUnless(os.name == "posix", "Exercise the POSIX profile lease and ownership checks")
class ProfileTrust(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        cert, _, _, _ = lab_access.certificates(self.root, "a4" * 8 + ".bv3.example.org")
        self.anchor = mac.policy(cert, "a4" * 8 + ".bv3.example.org")
        self.data = self.root / "com.taomni.app.qa/plugins/tao-browser/data"
        self.data.mkdir(mode=0o700, parents=True)
        self.observer = mac.Enrollments(self.data, self.anchor)
        self.generation = str(uuid4())
        self.profile_state = self.data.parents[2] / ".profile-state.json"
        self.profile_state.write_text(json.dumps({"generation": self.generation}))
        self.leases = {}

    def create(self, kind):
        identity = str(uuid4())
        owner = self.data if kind == "primary" else self.data / kind / identity
        if kind != "primary":
            # The product uses mode 0700 on both levels regardless of umask.
            owner.parent.mkdir(mode=0o700, exist_ok=True)
            owner.mkdir(mode=0o700)
        cache = owner / "cef"
        cache.mkdir(mode=0o700)
        if kind == "volatile":
            proof = dict(schema=1, launch=identity, generation=self.generation, directory=list(mac.directory(owner)))
            (owner / ".temporary-owner.json").write_text(json.dumps(proof))
            profile = cache / "Default"
        else:
            profile = cache / identity
            profile.mkdir(mode=0o700)
            if kind == "primary":
                (owner / ".cef-primary.json").write_text(json.dumps(identity))
        marker = owner / ".cef-owner"
        marker.write_text(str(uuid4()))
        marker.chmod(0o600)
        import fcntl
        stream = self.leases[marker] = self.enterContext(marker.open("r+b"))
        fcntl.flock(stream, fcntl.LOCK_EX | fcntl.LOCK_NB)
        return marker, profile

    def test_persistent_secondary_and_two_private_launches_have_distinct_owned_profiles(self):
        persistent = self.create("primary"), self.create("engines")
        temporary = self.create("volatile"), self.create("volatile")
        for _ in range(2):
            self.observer.scan()
        self.assertEqual(len(self.observer.profiles), 4)
        for marker, profile in persistent + temporary:
            settings = json.loads(mac.inspect(profile / "Preferences", self.anchor))
            self.assertEqual(settings, {"certificates": {mac.KEY: self.anchor}})
            if profile.name == "Default":
                marker.unlink()
        for marker, profile in temporary:
            shutil.rmtree(marker.parent)
        for marker, profile in persistent:
            self.assertFalse((profile.parent / "Default").exists())
            path = profile / "Preferences"
            settings = json.loads(path.read_bytes())
            settings["certificates"]["unrelated"] = [1, 3]
            settings["other"] = 77
            path.write_text(json.dumps(settings))
            marker.write_text(str(uuid4()))
            self.observer.scan()
            marker.unlink()
        self.observer.retire()
        for _, profile in persistent:
            self.assertEqual(json.loads((profile / "Preferences").read_bytes()),
                             {"certificates": {"unrelated": [1, 3]}, "other": 77})

    def test_early_or_unknown_profile_and_foreign_lease_are_never_overwritten(self):
        marker, profile = self.create("primary")
        marker.write_text("")
        self.observer.scan()
        self.assertFalse(list(profile.iterdir()))
        marker.write_text(str(uuid4()))
        target = profile / "Preferences"
        target.write_text("original")
        with self.assertRaises(StepError):
            self.observer.scan()
        self.assertEqual(target.read_text(), "original")
        target.unlink()
        marker.unlink()
        outside = self.root / "other"
        outside.write_text(str(uuid4()))
        marker.symlink_to(outside)
        with self.assertRaises(StepError):
            self.observer.scan()
        self.assertFalse(target.exists())
        self.assertTrue(marker.is_symlink())

    def test_an_unlocked_uuid_or_superseded_generation_cannot_get_trust(self):
        marker, profile = self.create("primary")
        self.leases[marker].close()
        with self.assertRaises(StepError):
            self.observer.scan()
        self.assertFalse(list(profile.iterdir()))
        marker.unlink()
        _, private = self.create("volatile")
        self.profile_state.write_text(json.dumps({"generation": str(uuid4())}))
        with self.assertRaises(StepError):
            self.observer.scan()
        self.assertFalse(private.exists())

    def test_failed_host_does_not_lose_its_verdict_when_an_enrolled_lease_is_quarantined(self):
        loop = asyncio.new_event_loop()
        self.addCleanup(loop.close)
        records = []
        lab = SimpleNamespace(perform=loop.run_until_complete, errors=[])
        package = SimpleNamespace(home=self.data.parent, profile=self.data.parents[2])
        case = SimpleNamespace(lab=lab, package=package, stack=ExitStack(),
                               record=lambda key, row: records.append((key, row)))
        with patch.object(mac, "seed", return_value=self.anchor):
            mac.follow(case)
        self.addCleanup(case.stack.close)
        marker, profile = self.create("primary")
        lab.perform(asyncio.sleep(.080))
        mac.inspect(profile / "Preferences", self.anchor)
        self.assertFalse(lab.errors)
        self.leases[marker].close()
        lab.perform(asyncio.sleep(.080))
        self.assertEqual(lab.errors, ["macOS profile-scoped trust setup failed"])
        verdict = [{"phase": "census", "admitted": False, "retired": False}]
        with patch.object(posix_metrics, "collect", return_value=verdict) as collect, \
                self.assertRaisesRegex(RuntimeError, "Failed to retire"):
            browser_compat.teardown(SimpleNamespace(browser_comparison=case))
        collect.assert_called_once_with(package.home)
        self.assertEqual(records, [
            ("macos-https-rejected", dict(operation="watch", reason="unlocked", profiles=1, claims=1)),
            ("macos-https-rejected", dict(operation="retire", reason="leased", profiles=1, claims=1)),
            ("retirements", verdict),
        ])
        self.assertTrue(marker.is_file())
        mac.inspect(profile / "Preferences", self.anchor)

    def test_failure_categories_cannot_include_an_arbitrary_path_or_exception(self):
        for error, outcome in ((StepError(str(self.root)), "rejected"),
                               (PermissionError(str(self.root)), "io"),
                               (ValueError(str(self.root)), "unexpected"),
                               (FileNotFoundError(str(self.root)), "missing")):
            self.assertEqual(mac.rejection(error), outcome)

    def test_no_profile_write_with_stale_inode_proof_or_borrowed_cache(self):
        marker, profile = self.create("volatile")
        proof = marker.parent / ".temporary-owner.json"
        content = json.loads(proof.read_bytes())
        content["directory"][1] += 1
        proof.write_text(json.dumps(content))
        with self.assertRaises(StepError):
            self.observer.scan()
        self.assertFalse(profile.exists())
        marker.unlink()
        marker, profile = self.create("engines")
        (marker.parent / ".v2-cache").write_text(marker.parent.name)
        with self.assertRaises(StepError):
            self.observer.scan()
        self.assertFalse((profile / "Preferences").exists())

    def test_no_retirement_of_active_replaced_or_unexpectedly_surviving_private_profiles(self):
        marker, profile = self.create("primary")
        private_marker, private = self.create("volatile")
        self.observer.scan()
        path = profile / "Preferences"
        with self.assertRaises(RuntimeError):
            self.observer.retire()
        self.assertTrue(path.exists())
        marker.unlink()
        private_marker.unlink()
        path.write_text('{"certificates": {"ca_certificates_with_constraints": ["other"]}}')
        with self.assertRaises(RuntimeError):
            self.observer.retire()
        self.assertEqual(json.loads(path.read_bytes())["certificates"][mac.KEY], ["other"])
        self.assertTrue((private / "Preferences").exists())

    def test_runner_cleanup_cannot_remove_key_files_from_a_substituted_folder(self):
        tls = self.root / "runner"
        tls.mkdir()
        folder = tls / "19"
        other = self.root / "other"
        other.mkdir()
        for file in ("key-0.pem", "key-1.pem", "identity.json"):
            (other / file).write_bytes(b"{}")
        folder.symlink_to(other, target_is_directory=True)
        with patch.object(runner_trust, "location", return_value=(tls, (19,))), self.assertRaises(RuntimeError):
            runner_trust.cleanup()
        self.assertTrue(folder.is_symlink())
        self.assertEqual({f.name for f in other.iterdir()}, {"key-0.pem", "key-1.pem", "identity.json"})

    def test_reference_receives_an_independent_profile_and_must_be_gone_at_teardown(self):
        for leak in (True, False):
            with self.subTest(leak=leak), tempfile.TemporaryDirectory(prefix="bv3-chrome-") as scratch:
                stack = ExitStack()
                case = SimpleNamespace(stack=stack, number=35, lab=SimpleNamespace(access=None))
                with patch.object(mac, "seed", return_value=self.anchor):
                    mac.reference(case, Path(scratch).resolve())
                mac.inspect(Path(scratch).resolve() / "profile/Default/Preferences", self.anchor)
                if leak:
                    with self.assertRaises(StepError):
                        stack.close()
            stack.close()
