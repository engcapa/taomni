"""Exercise the real JXA input script with a modeled macOS window hierarchy."""
import json
import subprocess
import unittest
from pathlib import Path


SCRIPT = Path(__file__).parent / "qa_ui_auto" / "html_preview_macos.js"
HARNESS = r"""
const fs = require("fs"), vm = require("vm");
const sizes = JSON.parse(process.argv[1]);
const actions = [];
const env = {
  QA_HTML_APPLICATION: "/qa/app", QA_HTML_CLIENT_X: "100", QA_HTML_CLIENT_Y: "50",
  QA_HTML_CLIENT_WIDTH: "1200", QA_HTML_CLIENT_HEIGHT: "800",
  QA_WEBVIEW_POINTER_ACTION: "keys", QA_WEBVIEW_KEYS: '["Enter"]'
};
const owner = {
  windows: sizes.map(size => ({
    subrole: () => "AXStandardWindow", role: () => "AXWindow",
    uiElements: [{
      role: () => "AXGroup",
      uiElements: [{
        role: () => "AXWebArea", size: () => size, position: () => [0, 0],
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
let focused = false;
Object.defineProperty(owner, "frontmost", {
  get: () => () => focused, set: value => { focused = value; }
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
    CGPointMake: (x, y) => ({x, y}), NSThread: {sleepForTimeInterval: () => {}}
  }
};
let error;
try { vm.runInNewContext(fs.readFileSync(process.argv[2], "utf8"), context); }
catch (e) { error = e.message; }
process.stdout.write(JSON.stringify({actions, error}));
"""


class MacWebAreaTests(unittest.TestCase):
    def send_enter(self, sizes):
        output = subprocess.check_output(
            ["node", "-e", HARNESS, json.dumps(sizes), str(SCRIPT)], text=True
        )
        return json.loads(output)

    def test_one_matching_view_avoids_all_web_content(self):
        self.assertEqual(self.send_enter([[900, 600], [1200, 800]]), {"actions": [36]})

    def test_missing_or_ambiguous_view_never_sends_input(self):
        for sizes in ([[900, 600]], [[1200, 800], [1200, 800]]):
            with self.subTest(sizes=sizes):
                result = self.send_enter(sizes)
                self.assertIn("Cannot uniquely align", result["error"])
                self.assertEqual(result["actions"], [])
