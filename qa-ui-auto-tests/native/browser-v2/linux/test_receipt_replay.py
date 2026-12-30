"""Offline audit failures on altered installer logs and frame evidence."""
import hashlib
from pathlib import Path
import tempfile
import unittest

from control_scenarios import actions
from installer_binary import PREFIX
from receipt_replay import (
    Archive, check_control, check_disruption, check_frame, check_log, controls, parse,
)
from x11_surface import FRAME, GREEN, WHITE, png


def sha(data):
    return hashlib.sha256(data).hexdigest()


class Evidence(unittest.TestCase):
    def test_reject_duplicate_keys_constants_and_wrong_container(self):
        for bad in (b'{"stage":1,"stage":2}', b'{"nested":{"a":0,"a":1}}',
                    b'{"pongs":NaN}', b'{"controlMs":Infinity}', b'[]'):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                parse(bad)
        self.assertEqual(parse(b'{"events":["closed"]}'), {"events": ["closed"]})

    def test_only_unique_files_bound_to_independent_digest(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            data = b"verified"
            log = root / "compile.log"
            log.write_bytes(data)
            (root / "link").symlink_to(log)
            archive = Archive(root)
            for name, expected in (("link", sha(data)), ("compile.log", "0"*64),
                                   ("../other", sha(data))):
                with self.subTest(name=name), self.assertRaises(ValueError):
                    archive.read(name, expected)
            self.assertEqual(archive.read("compile.log", sha(data)), data)
            with self.assertRaises(ValueError):
                archive.read("compile.log", sha(data))
            with self.assertRaises(ValueError):
                archive.finish()
            (root / "link").unlink()
            archive.finish()

    def test_changed_image_or_unearned_script_marker_never_pass(self):
        blank = png(bytes(FRAME))
        fixture = png(WHITE * 130 + GREEN * (FRAME//3 - 130))
        for phase, image in (("blank", blank), ("fixture", fixture)):
            row = dict(marker=phase == "fixture", bytes=len(image), observed=True)
            check_frame(image, row, phase)
            for replacement in (image[:-1], image + b"X", image[:38] + b"X" + image[39:]):
                with self.assertRaises(ValueError):
                    check_frame(replacement, dict(row, bytes=len(replacement)), phase)
            with self.assertRaises(ValueError):
                check_frame(image, dict(row, marker=not row["marker"]), phase)
            with self.assertRaises(ValueError):
                check_frame(image, row, "fixture" if phase == "blank" else "blank")

    def test_installer_markers_must_match_the_exact_fixture_and_single_result(self):
        line = f"test {PREFIX}install_signed_candidate ... TAOMNI_CEF_QA_ACTIVATED {'a'*64}"
        result = "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out"
        valid = f"running 1 test\n{line}\nok\n\n{result}\n"
        check_log(valid, "install", "a"*64, "b"*64)
        for bad in (valid + line, valid + result, valid.replace("installed", "x").replace("candidate", "other"),
                    valid.replace("a"*64, "b"*64), valid.replace("1 passed", "0 passed"),
                    valid + "TAOMNI_CEF_QA_REFUSED link"):
            with self.assertRaises(ValueError):
                check_log(bad, "install", "a"*64, "b"*64)

    def test_blocked_control_cannot_hide_why_it_stopped(self):
        raw = dict(blankWindow=False, events=["accepted"], failure="channel-closed",
                   residueBeforeCleanup=[], forcedOwnerCleanup=True)
        summary = dict(blank=False, script=False, clean=False, failure="channel-closed")
        check_control(summary, raw)
        for key, value in [("failure", None), ("failure", "heartbeat-deadline"),
                           ("script", True), ("clean", True), ("blank", 0)]:
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, "control summary"):
                check_control({**summary, key: value}, raw)
        raw.pop("failure")
        raw.update(blankWindow=True, events=["blank", "script"], forcedOwnerCleanup=False)
        check_control(dict(blank=True, script=True, clean=True, failure=None), raw)
        with self.assertRaisesRegex(ValueError, "control summary"):
            check_control(dict(blank=True, script=True, clean=True), raw)

    def test_summary_cannot_claim_a_different_disruption_or_hide_its_measurements(self):
        raw = dict(action="stopped-owner-loss", topology="direct", scope="authenticated-startup",
                   stoppedEntry=5, stoppedThreads=22, failure="unconfirmed-parent-death", exitMs=67.4,
                   failureObservation={"first": [4, 5], "exits": {"4": 128, "5": -9}, "remaining": []})
        summary = dict(raw, receipt="a"*64, passed=False, timeout=None, expiryMs=None, stoppedClient=None)
        check_disruption(summary, raw, False)
        for key, value in (("action", "owner-loss"), ("stoppedClient", 6), ("stoppedEntry", 5.0), ("stoppedThreads", 1),
                           ("scope", "blank-and-heartbeat"), ("timeout", "control-deadline"),
                           ("failureObservation", None), ("exitMs", 1), ("expiryMs", 3000), ("failure", None), ("passed", True)):
            with self.subTest(key=key), self.assertRaises(ValueError):
                check_disruption({**summary, key: value}, raw, False)
        for field in summary:
            missing = dict(summary)
            del missing[field]
            if field != "receipt":
                with self.assertRaises(ValueError):
                    check_disruption(missing, raw, False)

    def test_all_disruption_cases_are_mandatory_and_unique(self):
        entries = [{"topology": layout, "action": action} for layout in ("host", "direct")
                   for action in actions(layout)]
        self.assertEqual(len(controls(entries)), 26)
        prior = [item for item in entries if "stopped-client-" not in item["action"]]
        self.assertEqual(len(prior), 22)
        with self.assertRaises(ValueError):
            controls(prior)
        original = [item for item in entries if "stopped-" not in item["action"]]
        self.assertEqual(len(original), 18)
        with self.assertRaises(ValueError):
            controls(original)
        for bad in (entries[:-1], entries + [entries[0]], [entries[1], *entries[1:]]):
            with self.assertRaises(ValueError):
                controls(bad)
