import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

function fixture(t) {
  const directory = mkdtempSync(join(tmpdir(), "taomni image signing "));
  t.after(() => rmSync(directory, { recursive: true, force: true }));
  const bundle = join(directory, "bundle with spaces");
  mkdirSync(join(bundle, "appimage"), { recursive: true });
  const image = join(bundle, "appimage", "Taomni.AppImage");
  writeFileSync(image, "inert pipeline fixture; real SquashFS is tested separately");
  const trace = join(directory, "calls.jsonl");
  const logger = join(directory, "record.cjs");
  writeFileSync(logger, `
const fs = require("node:fs");
const [phase, ...args] = process.argv.slice(2);
fs.appendFileSync(process.env.TEST_COMPACT_TRACE, JSON.stringify({ phase, args }) + "\\n");
if (phase === "repack" && process.env.TEST_REPACK_FAILURE) process.exit(23);
`);
  return {
    run: (extra = {}) => spawnSync("bash", ["-c", `
python3() { "$TEST_COMPACT_NODE" "$TEST_COMPACT_LOGGER" repack "$@"; }
pnpm() { "$TEST_COMPACT_NODE" "$TEST_COMPACT_LOGGER" sign "$@"; }
node() {
  if [[ "$1" == scripts/verify-updater-signatures.mjs ]]; then
    "$TEST_COMPACT_NODE" "$TEST_COMPACT_LOGGER" verify "$@"
  else
    "$TEST_COMPACT_NODE" "$@"
  fi
}
export -f python3 pnpm node
bash "$TEST_COMPACT_SCRIPT" "$TEST_COMPACT_BUNDLE" "$TEST_COMPACT_RECEIPT"
`], {
      encoding: "utf8", timeout: 30000,
      env: { ...process.env, TAURI_SIGNING_PRIVATE_KEY: "inert signing fixture", TAURI_RELEASE_CONFIG: "{}",
        GITHUB_SHA: "a".repeat(40), TEST_COMPACT_NODE: process.execPath,
        TEST_COMPACT_LOGGER: logger, TEST_COMPACT_TRACE: trace,
        TEST_COMPACT_SCRIPT: join(process.cwd(), "scripts/compact-linux-release.sh"),
        TEST_COMPACT_BUNDLE: bundle, TEST_COMPACT_RECEIPT: join(directory, "receipt.json"), ...extra },
    }),
    calls: () => {
      try { return readFileSync(trace, "utf8").trim().split("\n").filter(Boolean).map(JSON.parse); }
      catch (error) { if (error.code === "ENOENT") return []; throw error; }
    },
  };
}

for (const override of ["", "1.2.3-rc.1"]) {
  test(`re-signs the compacted AppImage with the effective version (${override || "package.json"})`, (t) => {
    const f = fixture(t);
    const result = f.run({ TAURI_RELEASE_CONFIG: JSON.stringify(override ? { version: override } : {}) });
    assert.ifError(result.error);
    assert.equal(result.status, 0, result.stdout + result.stderr);
    const calls = f.calls();
    assert.deepEqual(calls.map(c => c.phase), ["repack", "sign", "verify"]);
    const args = calls[1].args;
    const expected = override || JSON.parse(readFileSync("package.json", "utf8")).version;
    assert.equal(args[args.indexOf("--app-version") + 1], expected);
    assert(!args.includes("inert signing fixture"), "keep the signing key out of command arguments");
    assert.equal(calls[0].args.at(-1), "a".repeat(40));
  });
}

test("a failed payload or size check prevents signing and signature acceptance", (t) => {
  const f = fixture(t), result = f.run({ TEST_REPACK_FAILURE: "1" });
  assert.equal(result.status, 23, result.stdout + result.stderr);
  assert.deepEqual(f.calls().map(c => c.phase), ["repack"]);
});

test("an absent updater key fails before touching the image", (t) => {
  const f = fixture(t), result = f.run({ TAURI_SIGNING_PRIVATE_KEY: "" });
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /signing key is required/);
  assert.deepEqual(f.calls(), []);
});
