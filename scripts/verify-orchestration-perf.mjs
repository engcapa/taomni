// Validate completeness, not a performance threshold. Compare matching builds separately.
import { readFileSync, writeFileSync } from "node:fs";
import { pathToFileURL } from "node:url";
import assert from "node:assert/strict";

export function extractMeasurements(log, source) {
  const prefix = "ORCH_PERF_METRICS=";
  const lines = log.split(/\r?\n/).filter((line) => line.startsWith(prefix));
  assert.equal(lines.length, 1, "expected one set of orchestration measurements");
  assert.match(source, /^[0-9a-f]{40}$/);
  const metrics = JSON.parse(lines[0].slice(prefix.length));
  assert.deepEqual(metrics.map((row) => row.workers), [1, 3, 5]);
  for (const row of metrics) {
    assert.equal(row.driver, "production_supervisor");
    assert.equal(row.provider, "isolated_fixture");
    assert.equal(row.workers, row.peakSlots);
    assert.equal(row.leftoverWorktrees, 0);
    for (const key of ["totalWallMs", "dbSlotQueryP95Ms", "snapshotP95Ms", "cancelToCleanupMs", "shutdownMs",
      "walPeakBytes", "rssKb", "baselineCoreRssKb", "sampledPeakCoreRssKb", "snapshotSamples"]) {
      assert.ok(Number.isFinite(row[key]) && row[key] > 0, key);
    }
    assert.ok(Number.isSafeInteger(row.snapshotSamples));
    assert.ok(row.sampledPeakCoreRssKb >= row.baselineCoreRssKb);
    for (const [sample, p95] of [["startupToApprovalMs", "startupToApprovalP95Ms"], ["approvalToSettleMs", "approvalToSettleP95Ms"]]) {
      const values = row[sample];
      assert.ok(Array.isArray(values) && values.length === row.workers, sample);
      assert.ok(values.every((n) => Number.isFinite(n) && n > 0), sample);
      assert.ok(Math.abs(row[p95] - Math.max(...values)) <= 0.051, p95);
    }
  }
  return { source, metrics };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const report = extractMeasurements(readFileSync(process.argv[2], "utf8"), process.env.GITHUB_SHA);
  writeFileSync(process.argv[3], JSON.stringify(report, null, 2) + "\n", { flag: "wx" });
}
