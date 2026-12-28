import assert from "node:assert/strict";
import test from "node:test";
import { extractMeasurements } from "./verify-orchestration-perf.mjs";

const sha = "a".repeat(40);
const fixture = () => [1, 3, 5].map((workers) => ({
  workers, peakSlots: workers, driver: "production_supervisor", provider: "isolated_fixture",
  totalWallMs: 200, snapshotP95Ms: 1, snapshotSamples: 20, dbSlotQueryP95Ms: 0.5,
  cancelToCleanupMs: 20, shutdownMs: 2, leftoverWorktrees: 0, walPeakBytes: 128,
  rssKb: 900, baselineCoreRssKb: 870, sampledPeakCoreRssKb: 940,
  startupToApprovalMs: Array(workers).fill(10), startupToApprovalP95Ms: 10,
  approvalToSettleMs: Array(workers).fill(15), approvalToSettleP95Ms: 15,
}));
const log = (rows) => "ORCH_PERF_METRICS=" + JSON.stringify(rows) + "\n";

test("benchmark receipt retains each production supervisor cohort and the source SHA", () => {
  assert.deepEqual(extractMeasurements(log(fixture()), sha), { source: sha, metrics: fixture() });
});

test("missing, serial, incomplete or contradictory measurements cannot count as a cohort", () => {
  for (const change of [{ peakSlots: 1 }, { approvalToSettleMs: [15] }, { startupToApprovalP95Ms: 1 },
    { cancelToCleanupMs: 0 }, { walPeakBytes: 0 }, { leftoverWorktrees: 1 }, { snapshotSamples: 0 }]) {
    const rows = fixture();
    Object.assign(rows[2], change);
    assert.throws(() => extractMeasurements(log(rows), sha));
  }
  assert.throws(() => extractMeasurements(log(fixture().slice(1)), sha));
  assert.throws(() => extractMeasurements(log(fixture()).repeat(2), sha));
  assert.throws(() => extractMeasurements(log(fixture()), "unversioned"));
});
