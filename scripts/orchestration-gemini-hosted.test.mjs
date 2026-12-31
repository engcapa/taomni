import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (path) => readFileSync(new URL("../" + path, import.meta.url), "utf8");
const source = read("src-tauri/src/orchestration/model_gateway/hosted.rs");
const shell = read(".github/scripts/qa-orchestration-gemini.sh");

test("every hosted Gemini and DeepSeek denial keeps a distinct test and receipt", () => {
  const workflow = read(".github/workflows/qa-orchestration.yml");
  const entry = "bash ../.github/scripts/qa-orchestration-gemini.sh";
  assert.equal(workflow.split(entry).length, 2);
  const pairs = Array.from(shell.matchAll(/^verify_denial (\w+) ([a-z-]+)$/gm), ([, name, log]) => [name, log]);
  const names = pairs.map(([name]) => name);
  const logs = pairs.map(([, log]) => log);
  assert.deepEqual(logs, [
    "gemini-denial",
    "gemini-stream-denial",
    "gemini-context-denial",
    "gemini-withdrawn-dialog-denial",
    "deepseek-denial",
    "deepseek-stream-denial",
  ]);
  const functions = Array.from(source.matchAll(/^fn (orchestration_native_\w*(?:gemini|deepseek)\w*_denial)\(\)/gm), (m) => m[1]);
  assert.deepEqual([...names].sort(), functions.sort());
  assert.equal(new Set(names).size, logs.length);
  for (const [name, log] of pairs) {
    const kind = log.replace("-denial", "").replaceAll("-", "_");
    if (kind.startsWith("deepseek")) {
      assert.equal(name, `orchestration_native_reviewed_${kind}_denial`);
    }
  }
});

test("an unmatched filter, ignored test or extra passing test cannot count as a denial", () => {
  assert.ok(shell.includes("set -euo pipefail"));
  assert.ok(shell.includes('name="orchestration::model_gateway::tests::hosted::$1"'));
  assert.ok(shell.includes('log="../evidence/$2.log"'));
  assert.ok(shell.includes('timeout 5m cargo test --locked --lib "$name" -- --ignored --exact --test-threads=1 2>&1 | tee "$log"'));
  assert.ok(shell.includes('grep -Fx "test $name ... ok" "$log"'));
  assert.ok(shell.includes('grep -F \'test result: ok. 1 passed; 0 failed; 0 ignored\' "$log"'));
});
