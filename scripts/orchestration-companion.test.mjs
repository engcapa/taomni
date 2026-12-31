import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (path) => readFileSync(new URL("../" + path, import.meta.url), "utf8");
const workflow = read(".github/workflows/qa-orchestration.yml");
const script = read(".github/scripts/qa-orchestration-companion.sh");
const runs = workflow.split(/^ {8}run: \|\s*$/m);

for (const platform of ["linux", "windows", "macos"]) {
  test(platform + " measures the built CLI before the hosted file and delivery checks", () => {
    const call = "bash ../.github/scripts/qa-orchestration-companion.sh " + platform;
    const steps = runs.filter((run) => run.includes(call));
    assert.equal(steps.length, 1);
    const [step] = steps;
    assert.equal(step.split(call).length, 2);
    const [before, after] = step.split(call);
    assert.match(before, /export TAOMNI_QA_CLI=/);
    assert.ok(after.includes(platform + "-issuer-delivery.log"));
    const body = script.split("  " + platform + ")\n")[1].split("    ;;")[0];
    if (platform === "macos") return;
    const source = platform === "windows" ? "desktop" : platform;
    const file = read("src-tauri/src/orchestration/cli_" + source + "_tests.rs");
    const name = body.match(/name=(orchestration::cli_install::\S+)/)?.[1];
    assert.ok(name);
    assert.ok(file.includes("fn " + name.split("::").at(-1) + "()"));
    const suffix = platform === "linux" ? "readiness" : "file";
    assert.ok(body.includes("log=../evidence/" + platform + "-cli-" + suffix + ".log"));
  });
}

test("file test requires one exact passing receipt between digest checks", () => {
  let last = -1;
  for (const expected of [
    'companion_digest > "$receipt"',
    'bash tests/fixtures/orchestration-cli-build.sh "$platform"',
    'timeout 5m cargo test --locked --lib "$name" -- --ignored --exact --test-threads=1 2>&1 | tee "$log"',
    'grep -Fx "test $name ... ok" "$log"',
    'grep -F \'test result: ok. 1 passed; 0 failed; 0 ignored\' "$log"',
    'companion_digest | cmp - "$receipt"',
  ]) {
    const offset = script.indexOf(expected);
    assert.ok(offset > last, expected);
    last = offset;
  }
});
