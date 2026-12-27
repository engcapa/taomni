const {test} = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs'), path = require('node:path'), vm = require('node:vm');
const state = vm.runInNewContext(fs.readFileSync(path.join(__dirname, 'qa_ui_auto/native_element_state.js'), 'utf8'),
  {getComputedStyle: el => ({visibility: el.visibility || 'visible'})});
function node(localName, parentElement) {
  const n = {localName, parentElement, children: [], open: false, width: 16,
    getBoundingClientRect() { return {width: this.width, height: 16}; },
    contains(el) { for (;el;el=el.parentElement) if (el===this) return true; return false; }};
  if (parentElement) parentElement.children.push(n);
  return n;
}
test('retained geometry in a closed details is not rendered except inside its first direct summary', () => {
  const d = node('details'), first = node('summary', d), label = node('span', first),
    second = node('summary', d), fact = node('dd', node('dl', d));
  assert.equal(state(d).visible, true);
  assert.equal(state(label).visible, true);
  assert.equal(state(second).visible, false);
  assert.equal(state(fact).found, true);
  assert.equal(state(fact).visible, false);
  d.open = true;
  assert.equal(state(fact).visible, true);
});
test('an open nested disclosure does not escape a closed outer disclosure', () => {
  const outer = node('details'), inner = node('details',outer), text=node('span',node('summary',inner));
  inner.open=true;
  assert.equal(state(text).visible, false);
  outer.open=true;
  assert.equal(state(text).visible, true);
});
test('presence, CSS visibility and geometry remain distinct', () => {
  const el=node('div');
  assert.equal(state(null).found,false);
  el.width=0;
  assert.equal(state(el).found,true);
  assert.equal(state(el).visible,false);
  el.width=16; el.visibility='hidden';
  assert.equal(state(el).visible,false);
});
