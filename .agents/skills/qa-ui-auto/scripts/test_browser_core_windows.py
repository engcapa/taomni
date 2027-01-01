"""Test the owned application scope without reading a real desktop process."""
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import MagicMock, patch

from qa_ui_auto import browser_core_windows as core
from qa_ui_auto.steps import StepError


class CoreTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.binary = Path(temp.name).resolve() / "taomni.exe"
        self.binary.write_bytes(b"owned candidate")
        self.digest = core.digest_file(self.binary)
        self.app = SimpleNamespace(pid=110, role="application", image=self.binary, created=12345,
                                   exit_code=MagicMock(return_value=None))
        self.view = SimpleNamespace(pid=120, role="WebView2 browser root", exit_code=MagicMock(return_value=None))
        self.owner = SimpleNamespace(held=[self.app, self.view], close=MagicMock())
        self.session = SimpleNamespace(transport="tauri-driver", application=self.binary,
                                       capture_windows_owner=MagicMock(return_value=self.owner))
        self.rows = [(110, 101, "taomni.exe"), (120, 110, "msedgewebview2.exe"),
                     (130, 120, "msedgewebview2.exe"), (140, 10, "taomni_cef_qa.exe")]

    def invoke(self, *, before=None, after=None, images=None):
        maps = {"taomni.exe", "webview2loader.dll"} if images is None else images
        with patch.object(core, "process_table", side_effect=[before or self.rows, after or self.rows]), \
                patch.object(core, "mapped_names", return_value=maps) as mapped:
            try:
                result = core.observe_core(self.session, self.digest)
                mapped.assert_called_once_with(self.app.pid)
                return result
            finally:
                self.owner.close.assert_called()

    def test_observation_retains_no_app_paths_and_ignores_an_unrelated_engine(self):
        result = self.invoke()
        self.assertEqual(result["webview2Roots"], 1)
        self.assertEqual(result["childrenBefore"], 2)
        self.assertEqual(result["childrenAfter"], 2)
        self.assertFalse(result["mappedCef"] or result["cefChild"] or result["adjacentCef"])
        self.assertNotIn(str(self.binary.parent), json.dumps(result))

    def test_wrong_or_changed_candidate_never_authorizes_inspection(self):
        with patch.object(core, "mapped_names") as mapped:
            for key in ("path", "bytes"):
                self.app.image = self.binary.with_name("other.exe") if key == "path" else self.binary
                if key == "bytes":
                    self.binary.write_bytes(b"changed")
                with self.assertRaisesRegex(StepError, "binary"):
                    core.observe_core(self.session, self.digest)
            mapped.assert_not_called()
            self.assertEqual(self.owner.close.call_count, 2)

    def test_no_driver_or_webview_root_and_missing_application_image_are_not_empty_passes(self):
        with self.assertRaisesRegex(StepError, "ownership"):
            core.observe_core(object(), self.digest)
        with self.assertRaisesRegex(StepError, "WebView2"):
            self.invoke(before=[self.rows[0]])
        with self.assertRaisesRegex(StepError, "executable"):
            self.invoke(images=set())
        self.owner.held.pop()
        with self.assertRaisesRegex(StepError, "WebView2"):
            self.invoke()

    def test_detects_direct_and_nested_children_even_if_only_one_sample_sees_them(self):
        for parent in (110, 130):
            for sample in ("before", "after"):
                with self.subTest(parent=parent, sample=sample), self.assertRaisesRegex(StepError, "CEF process"):
                    self.invoke(**{sample: [*self.rows, (150, parent, "Taomni_CEF_Host_QA.EXE")]})

    def test_rejects_mapped_or_adjacent_engine_and_disappearing_root(self):
        with self.assertRaisesRegex(StepError, "mapped"):
            self.invoke(images={"taomni.exe", "libcef.dll"})
        self.view.exit_code.side_effect = [None, 0]
        with self.assertRaisesRegex(StepError, "changed"):
            self.invoke()
        self.view.exit_code.side_effect = None
        self.binary.with_name("LIBCEF.DLL").touch()
        with self.assertRaisesRegex(StepError, "adjacent"):
            self.invoke()


if __name__ == "__main__":
    unittest.main()
