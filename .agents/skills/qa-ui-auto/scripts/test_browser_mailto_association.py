"""A size-only, local observation: never install or open an external mail handler."""
import ctypes
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from qa_ui_auto.fixtures import mailto_association as obs


class MailtoAssociation(unittest.TestCase):
    def test_no_output_buffer_or_user_data_is_ever_requested(self):
        calls = []

        def query(flags, kind, scheme, extra, output_buffer, length):
            calls.append((flags, kind, scheme, extra, output_buffer))
            ctypes.cast(length, ctypes.POINTER(ctypes.c_uint32))[0] = 24
            return obs.S_FALSE

        self.assertEqual(obs.observe(query), {
            "schema": "qa.windows-mailto-association.v1",
            "defaultProgramId": "available", "displayName": "available"})
        flags = obs.ASSOCF_IS_PROTOCOL | obs.ASSOCF_NOFIXUPS | obs.ASSOCF_INIT_IGNOREUNKNOWN
        self.assertEqual(calls, [(flags, obs.ASSOCSTR_PROGID, "mailto", None, None),
                                 (flags, obs.ASSOCSTR_FRIENDLYAPPNAME, "mailto", None, None)])

    def test_missing_and_unknown_are_distinct_neither_counts_as_a_case_pass(self):
        query = Mock(side_effect=[ctypes.c_int32(obs.NO_ASSOCIATION).value, -2147024891])
        self.assertEqual(obs.observe(query), {
            "schema": "qa.windows-mailto-association.v1",
            "defaultProgramId": "noAssociationReported", "displayName": "unknown"})
        for hr in (obs.S_FALSE, 0, -1):
            self.assertEqual(obs._read_size(Mock(return_value=hr), obs.ASSOCSTR_PROGID), "unknown")

    def test_unavailable_api_has_a_nonidentifying_receipt_and_does_not_skip_the_case(self):
        with tempfile.TemporaryDirectory() as td, patch.object(obs.platform, "system", return_value="Windows"), \
                patch.object(obs.ctypes, "WinDLL", create=True, side_effect=OSError("private path")):
            ctx = SimpleNamespace(case_id="TC-BROWSER-062", cfg={"app": {"mode": "native"}}, case_dir=Path(td))
            obs.setup(ctx)
            self.assertEqual(json.loads((ctx.case_dir / "windows-mailto-association.json").read_text()),
                             {"schema": "qa.windows-mailto-association.v1", "defaultProgramId": "unknown",
                              "displayName": "unknown"})
            with self.assertRaises(ValueError):
                obs.setup(SimpleNamespace(case_id="other", cfg=ctx.cfg, case_dir=ctx.case_dir))
