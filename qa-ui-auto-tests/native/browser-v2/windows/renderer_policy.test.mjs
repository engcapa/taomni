// Test the actual fixed renderer policy without starting CEF or using a page.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { createContext, Script } from "node:vm";

const source = readFileSync(new URL(
  "../../../../src-tauri/plugins/tao-browser/native/windows_renderer.h", import.meta.url,
), "utf8");
const literal = source.match(/kTransportPolicy\[\] = R"JS\(([\s\S]+?)\)JS";/);
assert.ok(literal);
const bootstrap = new Script(literal[1]);
const names = [
  "RTCPeerConnection", "webkitRTCPeerConnection", "RTCIceTransport",
  "RTCDtlsTransport", "RTCSctpTransport", "WebTransport",
];

test("the renderer verifies immutable properties for each fresh document", () => {
  for (const origin of ["top", "nested", "replacement"]) {
    const frame = createContext({ origin });
    const before = new Set(Reflect.ownKeys(frame));
    for (const name of names) {
      Object.defineProperty(frame, name, {
        configurable: true,
        get() { throw Error("The old constructor must not be read"); },
      });
    }
    assert.equal(bootstrap.runInContext(frame), true);
    assert.equal(bootstrap.runInContext(frame), true);
    for (const name of names) {
      assert.deepEqual(Object.getOwnPropertyDescriptor(frame, name), {
        value: undefined, configurable: false, writable: false, enumerable: false,
      });
      assert.equal(Reflect.set(frame, name, () => {}), false);
      assert.equal(Reflect.deleteProperty(frame, name), false);
    }
    assert.deepEqual(new Set(Reflect.ownKeys(frame)), new Set([...before, ...names]));
    assert.equal(frame.origin, origin);
  }
});

test("an unchangeable transport constructor cannot be reported as blocked", () => {
  for (const name of names) {
    const frame = createContext();
    Object.defineProperty(frame, name, { value: "unavailable for replacement" });
    assert.equal(bootstrap.runInContext(frame), false);
  }
});

test("no renderer IPC or dynamic page source is accepted for the policy", () => {
  assert.equal((source.match(/->Eval\(/g) ?? []).length, 1);
  assert.ok(source.includes("->Eval(kTransportPolicy, {}, 1, result, exception)"));
  assert.ok(source.includes("!result->GetBoolValue()) std::_Exit(90)"));
  assert.doesNotMatch(source, /->SetValue\(|ExecuteJavaScript|CefV8Handler/);
});
