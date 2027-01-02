"""The tab receipt must never hide a second owner during viewer migration."""
import json
import subprocess
from pathlib import Path
from unittest import TestCase

from qa_ui_auto.browser_tab_observations import TABS_JS, _check, _normalize

ROOT = Path(__file__).resolve().parents[4]
OFFLINE = """
<main data-testid="html-preview-window" data-window-id="child">
  <section data-testid="html-document-workspace">
    <div data-testid="html-document-tabs" data-window-kind="detached">
      <div data-testid="html-document-tab" data-tab-id="a" data-kind="local"
           data-phase="pending" data-active="true" data-dirty="false">
        <span data-testid="html-document-title"> report.html </span>
      </div>
    </div>
  </section>
</main>
"""
BROWSER = """
<div data-testid="browser-tab-strip" data-window-kind="main">
  <div data-testid="browser-tab" data-tab-id="a" data-kind="local"
       data-phase="ready" data-active="true">
    <span data-testid="browser-tab-title">report.html</span>
  </div>
</div>
"""


def observe(markup):
    script = """
const {JSDOM} = require("jsdom");
const document = new JSDOM(process.argv[1]).window.document;
process.stdout.write(JSON.stringify(new Function("document", "return " + process.argv[2])(document)));
"""
    result = subprocess.check_output(["node", "-e", script, markup, TABS_JS.strip()], cwd=ROOT)
    return _normalize(json.loads(result))


class BrowserTabObservationTest(TestCase):
    def test_detached_reports_keep_the_original_id_title_and_phase(self):
        before = observe(BROWSER)
        after = observe(OFFLINE)
        self.assertTrue(after["surface"]["workspace"])
        self.assertEqual(after["surface"]["windowKind"], "detached")
        self.assertEqual(after["surface"]["windowId"], "child")
        self.assertEqual(after["tabs"][0]["dataset"]["dirty"], "false")
        self.assertEqual([], _check(after, {
            "surface_detached": True, "same_ids_as": "main", "same_active_as": "main",
            "active_title_contains": "report.html", "kinds": ["local"], "phases": ["pending"],
        }, {"main": before["tabs"]}))

    def test_mixed_surfaces_cannot_hide_duplicate_active_ids(self):
        for markup, phases in [(BROWSER + OFFLINE, ["ready", "pending"]),
                               (OFFLINE + BROWSER, ["pending", "ready"])]:
            with self.subTest(phases=phases):
                result = observe(markup)
                self.assertEqual([], _check(result, {"phases": phases}, {}))
                failures = _check(result, {"unique_ids": True, "active_kind": "local", "count": 1}, {})
                self.assertEqual(3, len(failures))

    def test_workbench_reports_pinned_blank_and_mixed_legacy_owners(self):
        current = """
        <section data-testid="plugin-detached-window">
          <section data-testid="bv2-workbench">
            <div data-testid="bv2-tab-strip">
              <div data-testid="bv2-document-tab" data-tab-id="a" data-kind="web"
                 data-phase="blank" data-active="true" data-pinned="true">
                <button class="tb-tab-label"><span dir="auto">New tab</span></button>
              </div>
            </div>
          </section>
        </section>
        """
        after = observe(current)
        self.assertTrue(after["surface"]["workspace"])
        self.assertEqual(after["surface"]["windowKind"], "detached")
        self.assertTrue(after["tabs"][0]["pinned"])
        self.assertEqual([], _check(after, {
            "surface_detached": True, "active_index": 0, "count": 1,
            "active_title_contains": "New tab", "kinds": ["web"], "phases": ["blank"],
        }, {}))
        mixed = observe(BROWSER + current + OFFLINE)
        self.assertEqual(["ready", "blank", "pending"], [t["phase"] for t in mixed["tabs"]])
        self.assertTrue(_check(mixed, {"unique_ids": True}, {}))
