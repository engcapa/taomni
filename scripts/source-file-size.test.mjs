import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

test("generated Visio WASM cache is not application source", () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "taomni-size-check-"));
  try {
    const script = path.join(root, "scripts/source-file-size.mjs");
    fs.mkdirSync(path.dirname(script), { recursive: true });
    fs.copyFileSync(fileURLToPath(new URL("./source-file-size.mjs", import.meta.url)), script);
    const cache = path.join(root, "src-tauri/plugins/taoffice-visio/wasm/.build/cache");
    fs.mkdirSync(cache, { recursive: true });
    fs.writeFileSync(path.join(cache, "generated.js"), "// generated\n".repeat(801));
    const check = () => spawnSync(process.execPath, [script], { encoding: "utf8" });
    assert.equal(check().status, 0);

    const source = path.join(root, "src-tauri/plugins/taoffice-visio/wasm/source.js");
    fs.writeFileSync(source, "// maintained source\n".repeat(801));
    const result = check();
    assert.equal(result.status, 1);
    assert.match(result.stderr, /wasm\/source\.js: 801 lines/);
    assert.doesNotMatch(result.stderr, /generated\.js/);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});
