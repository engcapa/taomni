"""Cold switches must preserve the original, specifically observed Core data."""
from __future__ import annotations

import json
import os
from pathlib import Path
import tempfile
import unittest

import run_sdk
from cold_profile import Shared, STAGES

GENERATION = "3fcaa0d7-287f-455f-b35a-144454cf94b5"


class SharedGeneration(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory(prefix="sdk-upgrade-")
        self.addCleanup(work.cleanup)
        root = Path(work.name).resolve()
        self.shared = Shared(root)
        self.target = root / "taomni"
        self.path = self.shared.profile / ".profile-state.json"
        self.bytes = json.dumps(dict(formatVersion=1, generation=GENERATION)).encode("ascii")

    def initialize(self):
        self.assertEqual(self.shared.prepare("original", self.target), self.shared.data)
        self.shared.profile.mkdir(mode=0o700)
        self.path.write_bytes(self.bytes)
        self.path.chmod(0o600)
        stamp = self.shared.verify(first=True)
        self.shared.finish("original", stamp)
        return stamp

    def test_one_generation_only(self):
        original = self.initialize()
        for stage in STAGES[1:]:
            with self.assertRaises(ValueError):
                self.shared.final()
            self.shared.prepare(stage, self.target)
            self.assertEqual(original, self.shared.verify())
            self.shared.finish(stage, original)
        self.assertEqual(self.shared.final(), original)
        with self.assertRaises(ValueError):
            self.shared.prepare("original", self.target)

    def test_profile_replacement_even_with_identical_contents(self):
        self.initialize()
        self.path.rename(self.path.with_name("old"))
        self.path.write_bytes(self.bytes)
        self.path.chmod(0o600)
        with self.assertRaises(ValueError):
            self.shared.prepare("upgraded", self.target)

    def test_edited_state_hard_links_and_non_qa_profiles(self):
        self.initialize()
        other = self.path.with_name("copy")
        os.link(self.path, other)
        with self.assertRaises(ValueError):
            self.shared.verify()
        other.unlink()
        self.path.write_bytes(self.bytes.replace(b"3fca", b"dfca"))
        with self.assertRaises(ValueError):
            self.shared.verify()

    def test_no_other_profile_or_mixed_initial_scope(self):
        (self.shared.data / "com.taomni.app").mkdir(mode=0o700)
        with self.assertRaises(ValueError):
            self.shared.prepare("original", self.target)

    def test_no_reused_marker_or_out_of_sequence_open(self):
        self.initialize()
        with self.assertRaises(ValueError):
            self.shared.verify(first=True)
        with self.assertRaises(ValueError):
            self.shared.prepare("restored", self.target)
        with self.assertRaises(ValueError):
            self.shared.prepare("upgraded", self.target.with_name("another"))
        with self.assertRaises(ValueError):
            self.shared.finish("upgraded", "d" * 64)
