"""The replacement and the rollback require different entry images and exact receipts."""
from __future__ import annotations

from copy import deepcopy
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from build_candidate import Candidate
from distribution import digest
from installer_binary import PREFIX
from receipt_replay import check_log
from replace_runtime import NEW_ARCHIVE, OLD_ARCHIVE, SCHEMA, changed_files, sentinel
from review_replacement import CURRENT, PRIOR, verify_sequence
from runtime_image import HOST, CLIENT
from runtime_tree import publish_active, check_tree
from signed_package import (
    NEXT, PREVIOUS, REVIEWED, VERSION, Package, archive_predecessor, write_archive,
)


def timeline():
    evidence = dict(schema=SCHEMA, stage="complete", platform="x86_64", launched=False,
                    retained=True, cleanup=True, staleRejected=True, sandboxGatePassed=False)
    rows = []
    for pos, stage in enumerate(("initial", "replacement", "rollback")):
        now = pos == 1
        sha = NEW_ARCHIVE if now else OLD_ARCHIVE
        rows.append(dict(stage=stage, activationSha256=str(pos)*64, retained=True,
                         inventory=REVIEWED if now else PREVIOUS, archive=sha,
                         entries=dict(CURRENT if now else PRIOR), version=NEXT if now else VERSION,
                         runtime="linux-" + sha[:20]))
    return dict(evidence, active=rows)


class Replacement(unittest.TestCase):
    def test_vendor_changes_one_new_entry_and_a_version_only_change_are_rejected(self):
        old = {str(i): {"sha256": "unchanged"} for i in range(232)}
        old.update({name: {"sha256": value} for name, value in PRIOR.items()})
        new = deepcopy(old)
        for name in (CLIENT, HOST):
            with self.assertRaises(ValueError):
                changed_files(old, new)
            new[name]["sha256"] = CURRENT[name]
        self.assertEqual(changed_files(old, new), sorted([CLIENT, HOST]))
        new["0"]["sha256"] = "altered"
        with self.assertRaises(ValueError):
            changed_files(old, new)
        new["different"] = new.pop("0")
        with self.assertRaises(ValueError):
            changed_files(old, new)

    def test_prior_pin_is_not_accepted_for_current_signing_or_control(self):
        item = Candidate(Path("unused"), {})
        package = Package(item.root, item, "", {}, {})
        with patch("signed_package.index_hash", return_value=PREVIOUS), self.assertRaises(ValueError):
            write_archive(item, item.root, None, NEXT)
        with patch("runtime_tree.index_hash", return_value=PREVIOUS), self.assertRaises(ValueError):
            check_tree(item.root, package)
        with patch("signed_package.index_hash", return_value=REVIEWED), self.assertRaises(ValueError):
            archive_predecessor(item, item.root, None)

    def test_stale_activation_keeps_both_the_new_pointer_and_any_running_tree(self):
        with tempfile.TemporaryDirectory() as folder:
            p = Package(Path(folder).resolve(), None, "", {}, {})
            p.module.mkdir(parents=True)
            path = p.module / "active.json"
            path.write_bytes(b"initial")
            before = digest(path)
            path.write_bytes(b"new")
            target = p.root / "current"
            old = p.root / ".staged"
            target.mkdir()
            old.mkdir()
            with self.assertRaisesRegex(ValueError, "stale active version"):
                publish_active(p, before, old, target)
            self.assertTrue(old.is_dir() and target.is_dir())
            self.assertEqual(path.read_bytes(), b"new")

    def test_recreated_data_is_not_retention_even_when_contents_match(self):
        with tempfile.TemporaryDirectory() as folder:
            p = Package(Path(folder).resolve(), None, "", {}, {})
            path = p.module / "data/sentinel"
            path.parent.mkdir(parents=True)
            path.write_bytes(b"keep")
            info = sentinel(p)
            path.rename(path.with_name("original"))
            path.write_bytes(b"keep")
            with self.assertRaisesRegex(ValueError, "replaced"):
                sentinel(p, info)

    def test_restored_pointer_includes_history_and_requires_both_previous_images(self):
        verify_sequence(timeline())
        for stage in range(3):
            for key, value in (("retained", 1), ("activationSha256", "bad"), ("archive", "a"*64),
                               ("runtime", "other"), ("entries", {}), ("stage", "unknown")):
                data = timeline()
                data["active"][stage][key] = value
                with self.subTest(stage=stage, key=key), self.assertRaises(ValueError):
                    verify_sequence(data)
        for key in ("cleanup", "staleRejected", "retained", "launched", "sandboxGatePassed"):
            data = timeline()
            data[key] = not data[key]
            with self.subTest(key=key), self.assertRaises(ValueError):
                verify_sequence(data)
        for stale in ("entries", "activationSha256"):
            data = timeline()
            data["active"][-1][stale] = data["active"][1][stale]
            with self.assertRaises(ValueError):
                verify_sequence(data)

    def test_separate_rust_processes_must_confirm_the_correct_transition(self):
        for action, fixture, marker, sha in (
            ("replace", "activate_replacement", "REPLACED", NEW_ARCHIVE),
            ("restore", "rollback_replacement", "RESTORED", PREVIOUS),
        ):
            log = (f"running 1 test\ntest {PREFIX}replacement::{fixture} ... "
                   f"TAOMNI_CEF_QA_{marker} {sha}\nok\n"
                   "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 2 filtered out\n")
            check_log(log, action, OLD_ARCHIVE, NEW_ARCHIVE)
            for bad in (log + log, log.replace(sha, OLD_ARCHIVE), log.replace(fixture, "different")):
                with self.assertRaises(ValueError):
                    check_log(bad, action, OLD_ARCHIVE, NEW_ARCHIVE)
