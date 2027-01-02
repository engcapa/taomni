// Test the actual fixed renderer policy without starting CEF or using a page.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createContext, Script } from "node:vm";

// The platform jobs run this policy directly with Node. The desktop suite
// discovers the same file under Vitest. Register all four assertions with
// the active runner so neither command drops the sandbox checks.
const { test } = process.env.VITEST
  ? await import("vitest")
  : createRequire(import.meta.url)("node:test");

const source = readFileSync(resolve(
  dirname(fileURLToPath(import.meta.url)),
  "../../../../src-tauri/plugins/tao-browser/native/windows_renderer.h",
), "utf8");
const literal = source.match(/kTransportPolicy\[\] = R"JS\(([\s\S]+?)\)JS";/);
assert.ok(literal);
const bootstrap = new Script(literal[1] + "(false)");
const childBootstrap = new Script(literal[1] + "(true)");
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

test("only a pending secure child WebTransport binding is left to the mandatory relay", () => {
  for (const policy of [bootstrap, childBootstrap]) {
    for (const secure of [false, true]) {
      for (const installed of [false, true]) {
        const frame = createContext({ isSecureContext: secure });
        if (installed) Object.defineProperty(frame, "WebTransport", {
          configurable: true,
          get() { throw Error("The constructor must never be read"); },
        });
        assert.equal(policy.runInContext(frame), true);
        for (const name of names) {
          if (name === "WebTransport" && policy === childBootstrap && secure && !installed) {
            assert.equal(Object.hasOwn(frame, name), false);
            // Model Blink's conditional installation from a strict parent.
            assert.doesNotThrow(() => Object.defineProperty(frame, name, { value: class {} }));
          } else {
            assert.deepEqual(Object.getOwnPropertyDescriptor(frame, name), {
              value: undefined, configurable: false, writable: false, enumerable: false,
            });
          }
        }
      }
    }
  }
});

test("an unchangeable transport constructor cannot be reported as blocked", () => {
  for (const name of names) {
    const frame = createContext();
    Object.defineProperty(frame, name, { value: "unavailable for replacement" });
    assert.equal(bootstrap.runInContext(frame), false);
    frame.isSecureContext = true;
    assert.equal(childBootstrap.runInContext(frame), false);
  }
});

test("no renderer IPC or dynamic page source is accepted for the policy", () => {
  assert.equal((source.match(/->Eval\(/g) ?? []).length, 1);
  assert.ok(source.includes("->Eval(policy, {}, 1, result, exception)"));
  assert.ok(source.includes("Routing::MandatoryRelay && frame && !frame->IsMain()"));
  assert.ok(source.includes("routing_ == Routing::Installed ? Routing::MandatoryRelay : routing_"));
  const check = source.indexOf('routing_ == Routing::Installed && line->HasSwitch("tao-native-transport")) return;');
  assert.ok(check > 0 && check < source.indexOf("context->Eval("));
  assert.ok(source.includes("const auto& policy = child ? relay_child : locked;"));
  assert.ok(source.includes('std::string(kTransportPolicy) + "(true)"'));
  assert.ok(source.includes('std::string(kTransportPolicy) + "(false)"'));
  assert.ok(source.includes("!result->GetBoolValue()) std::_Exit(90)"));
  assert.doesNotMatch(source, /->SetValue\(|ExecuteJavaScript|CefV8Handler/);
});
