"""The runner independently reads, never installs, the completed-file marker."""
from __future__ import annotations

import ctypes
import hashlib
import os
from pathlib import Path
import tempfile
import unittest
from types import SimpleNamespace
from unittest.mock import patch

from qa_ui_auto import browser_observations as obs
from qa_ui_auto import macos_quarantine as darwin
from qa_ui_auto.steps import StepError


class OriginalMetadata(unittest.TestCase):
    def test_reads_only_the_same_open_darwin_file_and_fixed_attribute_twice(self):
        marker = b"0081;00112233;Taomni;fixture"
        calls = []
        with tempfile.TemporaryFile() as published:
            def read(fd, key, output, allocation, position, options):
                calls.append((fd, key, allocation, position, options))
                if output is not None:
                    ctypes.memmove(output, marker, len(marker))
                return len(marker)
            with patch.object(darwin, "_reader", return_value=read):
                self.assertTrue(darwin.has_quarantine(published.fileno()))
            self.assertEqual(calls, [(published.fileno(), b"com.apple.quarantine", 0, 0, 0),
                                     (published.fileno(), b"com.apple.quarantine", len(marker), 0, 0)])

    def test_never_accepts_missing_unreadable_oversized_changed_or_wrong_prefix_metadata(self):
        with tempfile.TemporaryFile() as file:
            for sizes, payload in [([-1], b""), ([0], b""), ([4097], b""),
                                   ([6, -1], b""), ([6, 5], b"0081;"), ([6, 6], b"0000;x")]:
                with self.subTest(sizes=sizes, payload=payload):
                    results = iter(sizes)
                    def read(_fd, _key, out, _size, _pos, _options):
                        if out is not None and payload:
                            ctypes.memmove(out, payload, len(payload))
                        return next(results)
                    with patch.object(darwin, "_reader", return_value=read):
                        self.assertFalse(darwin.has_quarantine(file.fileno()))
            with patch.object(darwin, "_reader", side_effect=AttributeError("missing system getter")):
                self.assertFalse(darwin.has_quarantine(file.fileno()))

    def test_real_native_verb_requires_digest_size_and_separate_marker_on_the_opened_file(self):
        with tempfile.TemporaryDirectory() as root:
            path = Path(root, "ordinary fixture.bin")
            body = b"completed original response"
            path.write_bytes(body)
            args = dict(path=str(path), sha256=hashlib.sha256(body).hexdigest(), size=len(body),
                        origin_marker="http://fixture.invalid", timeout_sec=0)
            ctx = SimpleNamespace(dry_run=False)
            observed = []
            def check(fd):
                observed.append(os.fstat(fd).st_ino)
                return True
            with patch.object(obs.sys, "platform", "darwin"), patch.object(darwin, "has_quarantine", side_effect=check):
                self.assertIn("disk verified", obs.native_download(ctx, args))
                self.assertEqual(observed, [path.stat().st_ino])
                with self.assertRaises(StepError):
                    obs.native_download(ctx, {**args, "sha256": "different"})
                with self.assertRaises(StepError):
                    obs.native_download(ctx, {**args, "size": len(body) + 1})
                self.assertEqual(len(observed), 1)
            with patch.object(obs.sys, "platform", "darwin"), patch.object(darwin, "has_quarantine", return_value=False):
                with self.assertRaisesRegex(StepError, "origin marker"):
                    obs.native_download(ctx, args)

    def test_destination_directory_is_not_an_absent_file_or_a_published_artifact(self):
        with tempfile.TemporaryDirectory() as folder:
            ctx = SimpleNamespace(dry_run=False)
            with self.assertRaisesRegex(StepError, "published regular file"):
                obs.native_download(ctx, dict(path=folder, sha256="unused", timeout_sec=0))
            with self.assertRaisesRegex(StepError, "object still exists"):
                obs.native_download(ctx, dict(path=folder, absent=True, timeout_sec=0))
            self.assertIn("absent", obs.native_download(ctx, dict(path=str(Path(folder, "not-created")), absent=True, timeout_sec=0)))
