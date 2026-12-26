"""Exercise the real JXA input script with a modeled macOS window hierarchy."""
import json
import subprocess
import unittest
from pathlib import Path


SCRIPT = Path(__file__).parent / "qa_ui_auto" / "html_preview_macos.js"
HARNESS = r"""
const fs = require("fs"), vm = require("vm");
const cfg = JSON.parse(process.argv[1]);
const sizes = cfg.sizes;
let focused = !!cfg.initiallyFocused, pending = 0, areaReads = 0, activations = 0;
const actions = [];
const env = {
  QA_HTML_APPLICATION: "/qa/app", QA_HTML_CLIENT_X: "100", QA_HTML_CLIENT_Y: "50",
  QA_HTML_CLIENT_WIDTH: "1200", QA_HTML_CLIENT_HEIGHT: "800",
  QA_WEBVIEW_POINTER_ACTION: cfg.action || "keys", QA_WEBVIEW_KEYS: '["Enter"]'
};
const owner = {
  windows: sizes.map(size => ({
    subrole: () => "AXStandardWindow", role: () => "AXWindow",
    attributes: {byName: () => ({value: () => cfg.main !== false})},
    uiElements: [{
      role: () => "AXGroup",
      uiElements: [{
        role: () => "AXWebArea",
        size: () => {
          areaReads++;
          if (cfg.loseAtScan === areaReads || cfg.loseDuringEveryScan) focused = false;
          return size;
        },
        position: () => [cfg.moveAtScan === areaReads ? 40 : 0, 0],
        uiElements: () => { actions.push("traversed document"); return []; }
      }]
    }]
  }))
};
// Materializing a collection by calling it would resolve the window
// under the other app with the same process name.
const windows = owner.windows;
owner.windows = new Proxy(() => [], {
  get: (_, key) => windows[key],
  apply: () => { throw Error("lost PID scope"); }
});
Object.defineProperty(owner, "frontmost", {
  get: () => () => {
    if (pending > 0 && --pending === 0 && !cfg.neverActivate) focused = true;
    return focused;
  },
  set: value => {
    if (value !== true) throw Error("Unexpected deactivation");
    activations++;
    if (cfg.neverActivate) return;
    if (cfg.focusDelay) pending = cfg.focusDelay;
    else focused = true;
  }
});
const events = {
  processes: {whose: q => q.unixId === 123 ? [owner] : []},
  keyCode: code => actions.push(code)
};
const apps = {count: 1, objectAtIndex: () => ({
  executableURL: {path: env.QA_HTML_APPLICATION}, processIdentifier: 123
})};
const context = {
  ObjC: {import: () => {}, unwrap: value => value}, Application: () => events,
  $: {
    NSProcessInfo: {processInfo: {environment: {objectForKey: key => env[key]}}},
    NSWorkspace: {sharedWorkspace: {runningApplications: apps}},
    CGPointMake: (x, y) => ({x, y}),
    CGEventCreateMouseEvent: (_, kind, point) => ({kind, point}),
    CGEventPost: (_, event) => actions.push([event.kind, event.point.x, event.point.y]),
    NSThread: {sleepForTimeInterval: () => {}}
  }
};
let error;
try { vm.runInNewContext(fs.readFileSync(process.argv[2], "utf8"), context); }
catch (e) { error = e.message; }
process.stdout.write(JSON.stringify({actions, error, ...(cfg.action === "click" ? {activations} : {})}));
"""


class MacWebAreaTests(unittest.TestCase):
    def exercise(self, sizes, **options):
        output = subprocess.check_output(
            ["node", "-e", HARNESS, json.dumps(dict(sizes=sizes, **options)), str(SCRIPT)], text=True
        )
        return json.loads(output)

    def send_enter(self, sizes):
        return self.exercise(sizes)

    def test_one_matching_view_avoids_all_web_content(self):
        self.assertEqual(self.send_enter([[900, 600], [1200, 800]]), {"actions": [36]})

    def test_missing_or_ambiguous_view_never_sends_input(self):
        for sizes in ([[900, 600]], [[1200, 800], [1200, 800]]):
            with self.subTest(sizes=sizes):
                result = self.send_enter(sizes)
                self.assertIn("Cannot uniquely align", result["error"])
                self.assertEqual(result["actions"], [])

    def test_click_waits_for_asynchronous_foreground_activation(self):
        result = self.exercise([[1200, 800]], action="click", focusDelay=3)
        self.assertEqual(result, {"actions": [[1, 100, 50], [2, 100, 50]], "activations": 1})

    def test_focus_lost_during_preparation_rebinds_the_same_area_once(self):
        result = self.exercise([[1200, 800]], action="click", initiallyFocused=True, loseAtScan=1)
        self.assertEqual(result, {"actions": [[1, 100, 50], [2, 100, 50]], "activations": 1})

    def test_late_focus_loss_during_confirmation_is_a_preparation_retry(self):
        result = self.exercise([[1200, 800]], action="click", initiallyFocused=True, loseAtScan=2)
        self.assertEqual(result, {"actions": [[1, 100, 50], [2, 100, 50]], "activations": 1})

    def test_unconfirmed_focus_or_geometry_never_dispatches(self):
        for options in (dict(neverActivate=True), dict(main=False), dict(moveAtScan=2),
                        dict(initiallyFocused=True, loseDuringEveryScan=True)):
            with self.subTest(options=options):
                result = self.exercise([[1200, 800]], action="click", **options)
                self.assertIn("error", result)
                self.assertEqual(result["actions"], [])
