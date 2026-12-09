import { strict as assert } from "node:assert";
import { test } from "node:test";
import { buildReleaseRecord, parseSha256Sums } from "./release-record.mjs";

test("parses SHA256SUMS entries", () => {
  const text = [
    `${"a".repeat(64)}  Taomni_0.6.4_x64-setup.exe`,
    `${"b".repeat(64)}  modules.json`,
    "not a checksum line",
    "",
  ].join("\n");
  assert.deepEqual(parseSha256Sums(text), [
    { name: "Taomni_0.6.4_x64-setup.exe", sha256: "a".repeat(64) },
    { name: "modules.json", sha256: "b".repeat(64) },
  ]);
});

test("builds a complete release record", () => {
  const record = buildReleaseRecord({
    repo: "engcapa/taomni",
    tag: "v0.6.4",
    version: "0.6.4",
    sourceSha: "abc123",
    runId: 12345,
    runAttempt: 2,
    runnerImage: "ubuntu",
    runnerImageVersion: "22.04",
    generatedAt: "2026-12-09T00:00:00Z",
    jobs: [{ id: 9, name: "Bundle (ubuntu-22.04)", conclusion: "success", runner_name: "r1", started_at: "s", completed_at: "e" }],
    assets: [{ name: "latest.json", size: 42, sha256: "a".repeat(64) }],
  });
  assert.equal(record.schema, "taomni.release-record.v1");
  assert.equal(record.tag, "v0.6.4");
  assert.equal(record.sourceSha, "abc123");
  assert.equal(record.runId, "12345");
  assert.equal(record.jobs[0].name, "Bundle (ubuntu-22.04)");
  assert.equal(record.assets[0].sha256.length, 64);
});
