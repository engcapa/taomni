// Compare the two original serial libtest logs. Do not accept a summary in
// place of either run or treat any measured difference as a release verdict.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { pathToFileURL } from "node:url";
import { extractMeasurements } from "./verify-orchestration-perf.mjs";

const digest = (log) => createHash("sha256").update(log).digest("hex");

function differences(left, right, fields) {
  return Object.fromEntries(fields.map((name) => {
    const baseline = left[name];
    const candidate = right[name];
    const delta = candidate - baseline;
    assert.ok(Number.isFinite(delta) && Math.abs(delta) <= Number.MAX_SAFE_INTEGER, name);
    return [name, { baseline, candidate, delta }];
  }));
}

function cohort(left, right) {
  assert.equal(left.workers, right.workers);
  const a = left.questionCohort;
  const b = right.questionCohort;
  const questions = differences(a, b, [
    "wallMs", "processCpuMs", "processCpuPercent", "sampledPeakCoreRssKb",
    "sqlitePeakBytes", "walPeakBytes", "footprintSamples",
  ]);
  for (const key of Object.keys(a.latency)) {
    questions[key] = differences(a.latency[key], b.latency[key], ["p50Ms", "p95Ms"]);
  }
  questions.reopenSnapshot = differences(a.reopenSnapshot, b.reopenSnapshot, ["p50Ms", "p95Ms"]);
  const supervisor = differences(left, right, [
    "totalWallMs", "snapshotSamples", "cancelToCleanupMs", "shutdownMs", "walPeakBytes",
    "baselineCoreRssKb", "sampledPeakCoreRssKb", "rssKb", "leftoverWorktrees",
    ...["dbSlotQuery", "snapshot", "startupToApproval", "approvalToSettle"]
      .flatMap((name) => [name + "P50Ms", name + "P95Ms"]),
  ]);
  const disk = Object.fromEntries(left.disk.map((sample, index) => {
    assert.equal(sample.phase, right.disk[index].phase);
    return [sample.phase, differences(sample, right.disk[index],
      ["checkouts", "walkUs", "logicalDeltaBytes", "allocatedDeltaBytes"])];
  }));
  const result = { workers: left.workers, supervisor, questions, disk };
  if (left.processTree) {
    const tree = left.processTree;
    result.processTree = {
      ...differences(tree, right.processTree, ["sampledPeakRssKb"]),
      phases: Object.fromEntries(tree.samples.map((sample, index) => [
        sample.phase, differences(sample, right.processTree.samples[index],
          ["coreRssKb", "descendantRssKb", "totalRssKb", "descendants", "walkUs", "attempts"]),
      ])),
    };
    if (tree.interval) {
      const a = tree.interval;
      const b = right.processTree.interval;
      for (const interval of [a, b]) {
        assert.ok(!interval.truncated && interval.missed === 0 && interval.successful > 0,
          "incomplete interval observations cannot form a paired comparison");
      }
      result.processTree.interval = {
        uncertainty: a.uncertainty,
        ...differences(a, b, ["successful", "intervalPeakRssKb", "combinedSampledPeakRssKb"]),
      };
    }
  }
  return result;
}

export function compareMeasurements(pairId, baseline, candidate) {
  const before = extractMeasurements(baseline.log, baseline.source);
  const after = extractMeasurements(candidate.log, candidate.source);
  const a = before.context;
  const b = after.context;
  assert.ok(a.pairing && b.pairing, "missing paired measurements");
  assert.equal(a.version, b.version, "different probe versions");
  assert.equal(a.pairing.id, pairId, "unexpected pairing ID");
  assert.notEqual(a.source, b.source, "two revisions required");
  assert.notEqual(a.run, b.run, "two independent workflow runs required");
  for (const field of ["platform", "architecture", "workerSha256"]) {
    assert.equal(a[field], b[field], "different " + field);
  }
  for (const field of ["id", "bootTag", "tree", "protocolSha256"]) {
    assert.equal(a.pairing[field], b.pairing[field], "different " + field);
  }
  assert.ok(a.pairing.endUs < b.pairing.startUs, "overlapping or reversed measurements");
  return {
    schema: a.version === 8 ? "taomni.orchestration.perf-comparison.v3"
      : a.version === 6 ? "taomni.orchestration.perf-comparison.v2" : "taomni.orchestration.perf-comparison.v1",
    baseline: { context: a, logSha256: digest(baseline.log) },
    candidate: { context: b, logSha256: digest(candidate.log) },
    cohorts: before.metrics.map((entry, index) => cohort(entry, after.metrics[index])),
  };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const args = process.argv.slice(2);
  assert.equal(args.length, 6, "expected pairId baselineSha baselineLog candidateSha candidateLog output");
  const [id, base, baseLog, head, headLog, output] = args;
  const read = (source, path) => {
    const log = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(readFileSync(path));
    return { source, log };
  };
  const result = compareMeasurements(id, read(base, baseLog), read(head, headLog));
  writeFileSync(output, JSON.stringify(result, null, 2) + "\n", { flag: "wx" });
}
