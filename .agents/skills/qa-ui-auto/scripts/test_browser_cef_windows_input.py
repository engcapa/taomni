"""Offline checks for the signed notebook observer. No OS input or WebView."""
import json
import subprocess
from unittest import TestCase

from qa_ui_auto.browser_cef_windows_input import WATCH


class NotebookInput(TestCase):
    def test_only_correlated_trusted_text_can_prove_an_exact_commit(self):
        driver = r"""
const assert = require("node:assert/strict");
const inspect = new Function("window", "document", "innerWidth", "innerHeight", SOURCE);
function sample(overrides = {}) {
  const events = new Map();
  const window = {addEventListener: (name, fn, options) => {
    assert.equal(options.capture, true);
    events.set(name, fn);
  }};
  const canvas = {getContext: () => ({getImageData: () => ({data:[109,228,171,255]})})};
  const field = {getBoundingClientRect: () => ({left:0, top:0, width:800, height:500}),
                 parentElement: {querySelector: () => canvas}};
  const document = {
    activeElement: field, hasFocus: () => true, elementFromPoint: () => field,
    querySelector: key => key.includes("tab") ? {id:"cef-tab-1"} :
                          key.includes("address") ? {value:"taomni.qa/notes"} : field,
  };
  inspect(window, document, 800, 500);
  const exact = "\u4f60\u597d";
  const send = (type, opts) => events.get(type)({type, target:field, data:exact, isTrusted:true, ...opts});
  send("compositionstart", overrides.start);
  send("compositionupdate", overrides.update);
  field.value = overrides.value ?? exact;
  send("input", {inputType:"insertCompositionText", isComposing:true, ...overrides.input});
  send("compositionend", {isTrusted:false, ...overrides.end});
  if (overrides.repeated) send("compositionend");
  return inspect(window, document, 800, 500);
}
const correct = sample();
assert.equal(correct.endTrusted, false);
assert.equal(correct.ends, 1);
assert.equal(correct.committed, 1);
assert.equal(sample({end:{isTrusted:true}}).committed, 1);
for (const example of [
  {start:{isTrusted:false}}, {update:{isTrusted:false}}, {update:{data:"wrong"}},
  {input:{isTrusted:false}}, {input:{isComposing:false}}, {input:{inputType:"insertText"}},
  {input:{data:"wrong"}}, {input:{target:{}}}, {end:{data:"wrong"}}, {value:"wrong"},
]) assert.equal(sample(example).committed, 0);
assert.equal(sample({repeated:true}).ends, 2);
"""
        subprocess.run(["node", "-e", driver.replace("SOURCE", json.dumps(WATCH))],
                       check=True, timeout=15, capture_output=False)
