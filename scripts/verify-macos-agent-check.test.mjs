import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { checkSignedApp, verifyCheck } from "./verify-macos-agent-check.mjs";

const evidence = { kind: "macos.app-sandbox.v1", ok: true, helperOnly: true,
  processGroup: true, sandbox: true, allowedRead: true, deniedRead: true,
  deniedWrite: true, deniedLoopback: true, cleaned: true };
const env = { GITHUB_ACTIONS: "true", GITHUB_SHA: "a".repeat(40), MACOS_SIGNING_MODE: "developer-id",
  HOME: "/fixture", RUNNER_TEMP: "/disposable", APPLE_CERTIFICATE_PASSWORD: "never-forward" };
const runtime = { platform: "darwin", arch: "x64" };

test("macOS check rejects missing controls, stale kinds and arbitrary data", () => {
  for (const key of Object.keys(evidence)) {
    for (const value of [undefined, false, 1]) {
      assert.throws(() => verifyCheck(JSON.stringify({ ...evidence, [key]: value })));
    }
  }
  assert.throws(() => verifyCheck(JSON.stringify({ ...evidence, body: "untrusted" })));
  assert.deepEqual(verifyCheck(JSON.stringify(evidence)), evidence);
  const workflow = readFileSync(new URL("../.github/workflows/release.yml", import.meta.url), "utf8");
  assert.equal(workflow.match(/TAOMNI_AGENT_SIGNED_CHECK: "1"/g)?.length, 2);
});

test("cross-build is explicitly unrun and cannot generate execution evidence", () => {
  const forbidden = () => assert.fail("unexpected execution");
  assert.equal(checkSignedApp("", "arm64", env, runtime, forbidden).executed, false);
  for (const changes of [{ GITHUB_ACTIONS: "false" }, { GITHUB_SHA: "local" }, { MACOS_SIGNING_MODE: "adhoc" }]) {
    assert.throws(() => checkSignedApp("", "x86_64", { ...env, ...changes }, runtime, forbidden));
  }
});

test("the signed verification contract binds both files without forwarding runner credentials", {
  skip: process.platform === "win32",
}, (t) => {
  const app = mkdtempSync(join(tmpdir(), "agent-helper-test-"));
  t.after(() => rmSync(app, { recursive: true, force: true }));
  for (const sub of ["Contents/MacOS", "Contents/Helpers"]) mkdirSync(join(app, sub), { recursive: true });
  const helper = join(app, "Contents/Helpers/taomni-agent-check");
  writeFileSync(helper, "fixture", { mode: 0o755 });
  writeFileSync(join(app, "Contents/MacOS/taomni-cli"), "cli", { mode: 0o755 });
  let calls = 0;
  const inspect = (path, args, options) => {
    assert.ok(path.endsWith("/Contents/MacOS/taomni-cli"));
    assert.deepEqual(args, ["orchestration", "isolation-check", "--json"]);
    assert.deepEqual(Object.keys(options.env).sort(), ["HOME", "LANG", "PATH", "TMPDIR"]);
    calls++;
    return JSON.stringify(evidence);
  };
  assert.equal(checkSignedApp(app, "x86_64", env, runtime, inspect).results.length, 2);
  assert.equal(calls, 2);
  assert.throws(() => checkSignedApp(app, "x86_64", env, runtime, (...args) => {
    writeFileSync(helper, "changed");
    return inspect(...args);
  }), /changed/);
});
