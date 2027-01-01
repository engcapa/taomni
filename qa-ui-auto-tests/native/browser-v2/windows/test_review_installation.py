"""Offline archive contracts. No signing, installation, launch or system trust."""
from base64 import b64encode
from dataclasses import replace
from hashlib import sha256
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from cryptography.exceptions import InvalidSignature

from candidate import HOST, NEEDED, NOTICES, PIN, QA_IMAGES, ROOT, VENDOR, VERSION
from installation_checks import (
    BASE, NEXT, UPDATE_MANIFEST, check_comment, fixture_markers, logical_bytes,
)
from installation_history import ATTEMPTS, BUILDS, CONTROL_SOURCES, ORIGINAL, SUPERVISED, Reference, expected_controls
from review_installation import review


def digest(data):
    return sha256(data).hexdigest()


def encode(data):
    return b64encode(data).decode("ascii")


def save(path, value):
    path.write_bytes(json.dumps(value, sort_keys=True, indent=2).encode("utf8"))
    return digest(path.read_bytes())


def canonical(item):
    return (json.dumps(item, sort_keys=True, separators=(",", ":")) + "\n").encode("utf8")


def archive(name, version):
    # Shape-only values exercise the parser. The signature call is mocked
    # for synthetic archives. No key pair, test signer or package is made.
    sha = digest(name.encode())
    packet = encode(b"ED" + b"k" * 8 + b"s" * 64)
    outer = encode(b"o" * 64)
    sidecar = (f"untrusted comment: local QA only\n{packet}\n"
               f"trusted comment: id=taomni-plugin-tao-browser version={version} "
               f"platform=windows-x86_64 coreApiVersion=1 sha256={sha}\n{outer}\n")
    return {"sha256": sha, "bytes": 3000, "sidecar": sidecar}


def fixture(name, markers):
    return ("compiler diagnostic\nrunning 1 test\n"
            f"test plugin::verify::cef_windows_qa::{name} ... " + "\n".join(markers) +
            "\nok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 100 filtered out; "
            "finished in 1.03s\n")


class InstallationTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        self.public = encode(("untrusted comment: disposable QA key\n" +
                              encode(b"Ed" + b"k" * 8 + b"p" * 32) + "\n").encode())
        self.verifier = self.enterContext(patch("installation_checks.Ed25519PublicKey"))
        self.enterContext(patch.dict(ATTEMPTS))
        self.enterContext(patch.dict(BUILDS))

    def attempt(self, kind, *, supervised=True, host=True, legacy=False):
        candidate = SUPERVISED if supervised else ORIGINAL
        self.path = self.root / candidate / (kind + "-" + "1" * 16)
        self.path.mkdir(parents=True)
        images = QA_IMAGES if supervised else QA_IMAGES - {HOST}
        names = images | NEEDED | {VENDOR, "v8_context_snapshot.bin", "vk_swiftshader_icd.json"}
        inventory = {"runtime/" + name: {"bytes": 11, "sha256": NOTICES.get(name, "a" * 64)} for name in names}
        self.build = {
            "cef": VERSION, "platform": "windows-x86_64", "distributionSha256": PIN.digest,
            "signing": {"certificateSha256": "C" * 64, "qaImages": sorted(images), "microsoftImage": VENDOR},
            "inventory": inventory,
        }
        build_pin = BUILDS[candidate] = save(self.path.parent / "build.json", self.build)
        base = archive("original", BASE)
        self.package = {
            "candidate": build_pin, "platform": "windows-x86_64", "qaOnly": True,
            "negativeControls": {"damagedImage": "80096010", "differentIdentity": "Unexpected QA code-signing identity"},
            "archive": {"sha256": base["sha256"], "bytes": base["bytes"]},
            "signingPublicKey": self.public, "sidecar": base["sidecar"],
            "reopened": True, "removed": True, "cleaned": True,
        }
        if not legacy:
            self.package.update(temporaryName="TaomniCefQA-" + "f" * 32, phase="finalized")
        package_pin = save(self.path / "package.json", self.package)
        (self.path / "install.log").write_text(
            fixture("install_signed_candidate", ["TAOMNI_CEF_QA_ACTIVATED " + base["sha256"]]), "utf8")
        (self.path / "uninstall.log").write_text(
            fixture("uninstall_signed_candidate", ["TAOMNI_CEF_QA_REMOVED " + BASE]), "utf8")
        plan = Reference(candidate, package_pin, host_controls=host, legacy_package=legacy)
        if kind == "install":
            ATTEMPTS[self.path.name] = plan
            return

        self.controls = expected_controls(kind, host)
        self.matrix_path = self.path / (kind + ".json")
        self.matrix = {
            "buildReceiptSha256": build_pin, "passed": True, "recovered": True,
            "runner": {name: "2" * 64 for name in ("candidate.py", "package_qa.py", "runtime_tree.py",
                                                   "fault_matrix.py", "update_matrix.py")},
        }
        if kind == "faults":
            self.matrix.update(
                archiveSha256=base["sha256"], previous=f"{BASE}-{base['sha256'][:16]}-" + "e" * 16,
                failedTarget="fault-" + "f" * 16, injectedAvailableBytes=11 * len(inventory) - 1,
                controls={name: {"reason": reason, "previousIntact": True, "pointerIntact": True,
                                 "unpublished": True} for name, reason in self.controls.items()},
            )
        else:
            packages = {key: archive(key, NEXT) for key in self.controls.keys() - {"space"} | {"clean"}}
            clean = packages["clean"]
            logical = logical_bytes(self.build, len(inventory) * 11, clean)
            rows, markers = {}, ["TAOMNI_CEF_QA_BASE " + BASE]
            for name, reason in self.controls.items():
                sha = packages[name if name != "space" else "clean"]["sha256"]
                rows[name] = {"reason": reason, "archiveSha256": sha}
                markers.append(f"TAOMNI_CEF_QA_REFUSED {name} {sha} {reason}")
            markers.extend([f"TAOMNI_CEF_QA_BYTES {logical} {logical - 1}",
                            "TAOMNI_CEF_QA_ROLLED_BACK " + clean["sha256"]])
            self.matrix.update(
                baseArchiveSha256=base["sha256"], archives=packages, controls=rows,
                fixture={"cef_windows_qa.rs": "1" * 64, "updates.rs": "2" * 64},
                requiredBytes=logical, quotaBytes=logical - 1,
            )
            log = self.path / "updates.log"
            log.write_text(fixture("updates::verify_signed_upgrades", markers), "utf8")
            plan = replace(plan, update_log=digest(log.read_bytes()))
        for name, pin in CONTROL_SOURCES[kind, host][1].items():
            self.matrix["runner" if name.endswith(".py") else "fixture"][name] = pin
        ATTEMPTS[self.path.name] = replace(plan, matrix=save(self.matrix_path, self.matrix))

    def check(self, status="INCOMPLETE"):
        record = review(self.path)
        self.assertEqual(record["status"], status, record)
        self.assertFalse(record["gateEvaluated"])
        self.assertNotIn("signingPublicKey", json.dumps(record))
        self.assertNotIn("TaomniCefQA-", json.dumps(record))
        return record

    def change_matrix(self, path, value):
        edited = json.loads(json.dumps(self.matrix))
        entry = edited
        for key in path[:-1]:
            entry = entry[key]
        entry[path[-1]] = value
        # Re-pin the synthetic copy to exercise independent semantics.
        ATTEMPTS[self.path.name] = replace(ATTEMPTS[self.path.name], matrix=save(self.matrix_path, edited))
        return self.check()

    def test_every_reference_is_a_published_digest_or_an_explicit_gap(self):
        doc = (ROOT / "docs-feature/tao-browser-v2/cef-supply-chain-preflight.md").read_text("utf8")
        for name, expected in ATTEMPTS.items():
            self.assertIn(name, doc)
            for pin in expected.pins(name.split("-", 1)[0]).values():
                if pin:
                    self.assertIn(pin, doc)
                else:
                    self.assertIn(name, {"updates-d2f76e54fffe9e1a", "updates-0dce3ce91aa24972"})

    def test_standalone_legacy_install_does_not_invent_an_observed_phase(self):
        self.attempt("install", supervised=False, host=False, legacy=True)
        result = self.check("CONSISTENT")
        self.assertIn("legacyPackageHasNoPhaseOrTemporaryName", result["limitations"])
        self.assertNotIn("controls", result)
        self.assertNotIn("phase", result["recordedPackage"])
        self.assertTrue(result["logs"]["install.log"]["markersMatch"])

    def test_two_independent_trees_and_pointer_claims_are_required_but_not_attested(self):
        self.attempt("faults")
        result = self.check("CONSISTENT")
        self.assertEqual(result["recordedControlCount"], 9)
        self.assertIn("noPerRefusalTreeOrPointerHashes", result["limitations"])
        for field in ("previousIntact", "pointerIntact", "unpublished"):
            item = self.change_matrix(["controls", "missingHost", field], 1)
            self.assertEqual(item["controls"]["missingHost"], "mismatch")
            self.assertEqual(item["recordedControlCount"], 8)
        for field, value in [("failedTarget", "other"), ("previous", "wrong"), ("injectedAvailableBytes", 1)]:
            self.assertIn("copyTargetOrBudget", self.change_matrix([field], value)["issues"])

    def test_original_fault_matrix_keeps_the_seven_documented_controls(self):
        self.attempt("faults", supervised=False, host=False, legacy=True)
        report = self.check("CONSISTENT")
        self.assertEqual(report["recordedControlCount"], 7)
        self.assertNotIn("missingHost", report["controls"])
        controls = self.matrix["controls"].copy()
        del controls["junction"]
        controls["unrecognized"] = {"reason": "other"}
        changed = self.change_matrix(["controls"], controls)
        self.assertEqual(changed["controls"]["junction"], "missing")
        self.assertEqual(changed["unexpectedControlCount"], 1)

    def test_nine_update_controls_bind_every_package_and_keep_the_originals_read_only(self):
        self.attempt("updates")
        before = {path: path.read_bytes() for path in self.path.parent.rglob("*") if path.is_file()}
        result = self.check("CONSISTENT")
        self.assertEqual(result["recordedControlCount"], 9)
        self.assertEqual(result["genericInstallerControls"], ["missing", "linked", "digest"])
        self.assertEqual(len(result["qaFixtureControls"]), 6)
        self.assertEqual(result["expectedRequiredBytes"], self.matrix["requiredBytes"])
        self.assertEqual(result["expectedQuotaBytes"], self.matrix["quotaBytes"])
        self.assertTrue(all(value == "matched" for value in result["documentPins"].values()))
        self.assertTrue(all(value["markersMatch"] for value in result["logs"].values()))
        self.assertEqual(before, {path: path.read_bytes() for path in self.path.parent.rglob("*") if path.is_file()})
        self.assertEqual(self.verifier.from_public_bytes.return_value.verify.call_count, 10)

    def test_the_same_supervised_build_can_have_only_seven_early_update_controls(self):
        self.attempt("updates", supervised=True, host=False)
        plan = ATTEMPTS[self.path.name]
        ATTEMPTS[self.path.name] = replace(plan, package=None, update_log=None)
        result = self.check()
        self.assertEqual(result["recordedControlCount"], 7)
        self.assertEqual(result["notExercised"], ["missing-host", "host-arm64"])
        self.assertEqual(result["documentPins"]["updates.json"], "matched")
        self.assertEqual(result["documentPins"]["package.json"], "notDocumented")
        self.assertEqual(result["documentPins"]["updates.log"], "notDocumented")
        self.assertTrue(result["logs"]["updates.log"]["markersMatch"])
        ATTEMPTS[self.path.name] = replace(plan, host_controls=True)
        self.assertEqual(self.check()["controls"]["host-arm64"], "missing")

    def test_only_the_documented_installation_interruption_is_retained(self):
        self.path = self.root / ORIGINAL / "updates-d2f76e54fffe9e1a"
        self.path.mkdir(parents=True)
        (self.path / "install.log").write_text("running 1 test\n", "utf8")
        result = self.check()
        self.assertIn("documentedInterruption", result["issues"])
        self.assertIn("updates.json:missing", result["issues"])
        self.assertEqual(result["recordedControlCount"], 0)
        self.assertEqual(set(result["sha256"]), {"install.log"})
        self.assertFalse(result["logs"]["install.log"]["fixtureComplete"])
        self.assertIsNone(result["recordedPassed"])

    def test_log_markers_must_belong_to_one_rust_fixture_and_follow_the_observed_order(self):
        self.attempt("updates")
        file = self.path / "updates.log"
        lines = file.read_text("utf8").splitlines()
        first = next(i for i, line in enumerate(lines) if line.startswith("TAOMNI_CEF_QA_REFUSED"))
        base = ATTEMPTS[self.path.name]
        for mutation in ("duplicate", "swap", "other", "missing", "after", "wrong-rollback", "bad-quota"):
            edited = lines[:]
            if mutation == "duplicate":
                edited.insert(first, edited[first])
            elif mutation == "swap":
                edited[first], edited[first + 1] = edited[first + 1], edited[first]
            elif mutation == "other":
                edited[first] += " unexpected"
            elif mutation == "missing":
                del edited[first]
            elif mutation == "after":
                edited.append(edited[first])
            elif mutation == "wrong-rollback":
                edited = [row.replace("TAOMNI_CEF_QA_ROLLED_BACK ", "TAOMNI_CEF_QA_ROLLED_BACK a") for row in edited]
            else:
                edited = [row.replace("TAOMNI_CEF_QA_BYTES ", "TAOMNI_CEF_QA_BYTES 1") for row in edited]
            with self.subTest(mutation=mutation):
                file.write_text("\n".join(edited), "utf8")
                ATTEMPTS[self.path.name] = replace(base, update_log=digest(file.read_bytes()))
                self.assertFalse(self.check()["logs"]["updates.log"]["markersMatch"])

    def test_cargo_summary_and_installation_identity_are_both_required(self):
        self.attempt("updates")
        file = self.path / "install.log"
        log = file.read_text("utf8")
        for old, new in [
            ("1 passed", "11 passed"), ("running 1 test", "running 2 tests"), ("ok\n\n", "FAILED\n\n"),
            ("install_signed_candidate", "another_fixture"), ("TAOMNI_CEF_QA_ACTIVATED ", "TAOMNI_CEF_QA_ACTIVATED 0"),
        ]:
            with self.subTest(change=old):
                file.write_text(log.replace(old, new), "utf8")
                self.assertFalse(self.check()["logs"]["install.log"]["markersMatch"])
        with self.assertRaises(ValueError):
            fixture_markers(log + log, "install_signed_candidate")

    def test_a_different_control_source_cannot_stand_in_for_the_documented_version(self):
        self.attempt("updates")
        source = self.check("CONSISTENT")["sourceComparison"]
        self.assertEqual(source["matchingFiles"], ["cef_windows_qa.rs", "update_matrix.py", "updates.rs"])
        for name, sha in CONTROL_SOURCES["updates", False][1].items():
            with self.subTest(name=name):
                changed = self.change_matrix(["runner" if name.endswith(".py") else "fixture", name], sha)
                self.assertIsNone(changed["sourceComparison"])
                self.assertIn("matrixSource", changed["issues"])

    def test_package_and_log_corruption_do_not_erase_the_other_controls(self):
        self.attempt("updates")
        package = self.path / "package.json"
        for corrupt in [b'{"removed":true,"removed":false}', b'{"archive":null}', b'{}']:
            package.write_bytes(corrupt)
            report = self.check()
            self.assertEqual(report["recordedControlCount"], 9)
            self.assertIn("packageIdentity", report["issues"])
            self.assertTrue(report["logs"]["updates.log"]["markersMatch"])
        save(package, self.package)
        (self.path / "package.partial").write_bytes(b"not published")
        self.assertIn("package.partial", self.check()["issues"])
        (self.path / "updates.log").unlink()
        self.assertEqual(self.check()["documentPins"]["updates.log"], "missing")

    def test_a_finalized_package_does_not_prove_install_reopen_uninstall_or_cleanup(self):
        self.attempt("install")
        for key in ("reopened", "removed", "cleaned", "qaOnly", "negativeControls", "phase", "temporaryName"):
            with self.subTest(key=key):
                sha = save(self.path / "package.json", {**self.package, key: False})
                ATTEMPTS[self.path.name] = replace(ATTEMPTS[self.path.name], package=sha)
                self.assertIn("packageIdentity", self.check()["issues"])

    def test_logical_quota_is_recomputed_even_if_the_stored_deficit_is_exactly_one_byte(self):
        self.attempt("updates")
        inventory = self.build["inventory"]
        checksums = "".join("a" * 64 + "  " + name + "\n" for name in [*inventory, "module.json", "qa-inventory.json"])
        self.assertEqual(len(canonical(UPDATE_MANIFEST)), 409)
        expected = 2 * len(inventory) * 11 + len(canonical(self.build)) + 409 + len(checksums.encode()) + 3000 + 401
        self.assertEqual(self.matrix["requiredBytes"], expected)
        self.matrix["requiredBytes"] += 1
        self.assertIn("updateArchiveSetOrBudget", self.change_matrix(["quotaBytes"], expected)["issues"])

    def test_the_clean_update_supplies_both_the_space_control_and_restored_rollback_marker(self):
        self.attempt("updates")
        other = self.matrix["archives"]["missing"]["sha256"]
        self.assertEqual(self.change_matrix(["controls", "space", "archiveSha256"], other)["controls"]["space"],
                         "mismatch")
        changed = self.change_matrix(["archives", "clean", "sha256"], other)
        self.assertIn("updateArchiveSetOrBudget", changed["issues"])
        self.assertIn("metadata:clean", changed["issues"])
        self.assertFalse(changed["logs"]["updates.log"]["markersMatch"])
        self.assertIn("wrongMatrixBuild", self.change_matrix(["buildReceiptSha256"], "f" * 64)["issues"])
        self.assertIn("matrixSource", self.change_matrix(["fixture"], {})["issues"])
        self.assertIn("recoveryUnconfirmed", self.change_matrix(["recovered"], False)["issues"])

    def test_public_metadata_checks_version_identity_and_the_exact_stored_signature(self):
        meta = archive("clean", NEXT)
        check_comment(self.public, meta, NEXT)
        self.verifier.from_public_bytes.assert_called_once_with(b"p" * 32)
        message = (b"id=taomni-plugin-tao-browser version=0.0.2-qa.1 platform=windows-x86_64 "
                   b"coreApiVersion=1 sha256=" + meta["sha256"].encode("ascii"))
        verify = self.verifier.from_public_bytes.return_value.verify
        verify.assert_called_once_with(b"o" * 64, b"s" * 64 + message)
        for changed in [
            {**meta, "sha256": "e" * 64}, {**meta, "bytes": True},
            {**meta, "sidecar": meta["sidecar"].replace(NEXT, BASE)},
            {**meta, "sidecar": meta["sidecar"].replace(encode(b"ED" + b"k" * 8 + b"s" * 64),
                                                       encode(b"ED" + b"d" * 8 + b"s" * 64))},
        ]:
            with self.assertRaises(ValueError):
                check_comment(self.public, changed, NEXT)
        verify.side_effect = InvalidSignature
        with self.assertRaisesRegex(ValueError, "unverified public comment"):
            check_comment(self.public, meta, NEXT)

    def test_no_attempt_is_verified_from_a_self_reported_build_hash_or_unknown_directory(self):
        self.attempt("updates")
        self.assertEqual(review(self.path.parent / "updates-deadbeefdeadbeef")["issues"], ["unknownAttempt"])
        self.assertEqual(review(self.root / ORIGINAL / self.path.name)["issues"], ["unknownAttempt"])
        digest_now = save(self.path.parent / "build.json", {**self.build, "additional": "unknown"})
        self.matrix["buildReceiptSha256"] = digest_now
        result = self.change_matrix(["buildReceiptSha256"], digest_now)
        self.assertEqual(result["documentPins"]["build.json"], "mismatch")
        self.assertIn("wrongMatrixBuild", result["issues"])


if __name__ == "__main__":
    unittest.main()
