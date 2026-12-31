// Require complete hosted samples. A valid receipt does not establish a latency budget.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

const durations = ["workerStartMs", "initialStatusMs", "firstActiveSnapshotMs", "approvalToExecutionMs", "questionVisibleMs"];
const integer = (value, label) => assert.ok(Number.isSafeInteger(value) && value > 0, label);
const positive = (value, label) => assert.ok(Number.isFinite(value) && value > 0, label);

const distributions = ["dbSlotQuery", "snapshot", "startupToApproval", "approvalToSettle"];
const stats = ["samplesMs", "p50Ms", "p95Ms"];

function exact(row, keys) {
  assert.deepEqual(Object.keys(row).sort(), [...keys].sort(), "measurement fields changed");
}

function one(lines, prefix) {
  const values = lines.filter((line) => line.startsWith(prefix));
  assert.equal(values.length, 1, `expected one ${prefix} line`);
  return JSON.parse(values[0].slice(prefix.length));
}

function verifySamples(values, size, median, tail, name, rounding = 0) {
  assert.ok(Array.isArray(values), name);
  assert.equal(values.length, size, name);
  values.forEach((n, i) => {
    positive(n, name);
    if (i) assert.ok(values[i - 1] <= n, `${name} is not sorted`);
  });
  for (const [fraction, result] of [[0.50, median], [0.95, tail]]) {
    positive(result, name);
    const expected = values[Math.round((size - 1) * fraction)];
    assert.ok(Math.abs(expected - result) <= rounding, `${name} p${fraction * 100}`);
  }
}

function verifyQuestionCohort(probe, workers) {
  exact(probe, [
    "clock", "provider", "workers", "peakSlots", "questionsAnswered", "pollDelayMs", "wallMs",
    "processCpuMs", "processCpuPercent", "sqlitePeakBytes", "walPeakBytes", "sampledPeakCoreRssKb",
    "footprintSamples", "observations", "latency", "reopenSnapshot",
  ]);
  assert.equal(probe.clock, "linux_monotonic");
  assert.equal(probe.provider, "isolated_fixture");
  assert.equal(probe.workers, workers);
  assert.equal(probe.peakSlots, workers);
  assert.equal(probe.questionsAnswered, workers);
  assert.equal(probe.pollDelayMs, 25);
  for (const key of ["wallMs", "processCpuMs", "processCpuPercent"]) positive(probe[key], key);
  // A multithreaded process may use more than one core.
  const calculated = 100 * probe.processCpuMs / probe.wallMs;
  assert.ok(Math.abs(calculated - probe.processCpuPercent) < 0.000001, "inconsistent CPU sample");
  for (const key of ["sqlitePeakBytes", "walPeakBytes", "sampledPeakCoreRssKb", "footprintSamples"]) {
    integer(probe[key], key);
  }
  assert.ok(probe.sqlitePeakBytes > probe.walPeakBytes);
  assert.ok(probe.footprintSamples >= 3);
  assert.ok(Array.isArray(probe.observations) && probe.observations.length === workers);
  assert.deepEqual(Object.keys(probe.latency).sort(), [...durations].sort());
  for (const entry of probe.observations) {
    assert.deepEqual(Object.keys(entry).sort(), [...durations].sort());
    for (const key of durations) positive(entry[key], key);
    assert.ok(entry.initialStatusMs > entry.workerStartMs);
    assert.ok(Math.max(entry.firstActiveSnapshotMs, entry.initialStatusMs)
      + entry.approvalToExecutionMs + entry.questionVisibleMs < probe.wallMs);
  }
  for (const key of durations) {
    exact(probe.latency[key], stats);
    const { samplesMs, p50Ms, p95Ms } = probe.latency[key];
    verifySamples(samplesMs, workers, p50Ms, p95Ms, key);
    assert.deepEqual(samplesMs, probe.observations.map((entry) => entry[key]).sort((a, b) => a - b), key);
  }
  exact(probe.reopenSnapshot, stats);
  const { samplesMs, p50Ms, p95Ms } = probe.reopenSnapshot;
  verifySamples(samplesMs, 3, p50Ms, p95Ms, "profile reopen");
}

function verifyIdentity(context, source) {
  exact(context, [
    "version", "source", "run", "attempt", "job", "platform", "architecture", "cliSha256", "workerSha256", "suiteSha256",
  ]);
  assert.equal(context.version, 2);
  assert.match(source, /^[0-9a-f]{40}$/);
  assert.equal(context.source, source);
  assert.equal(context.platform, "Linux");
  assert.match(context.architecture, /^(X64|ARM64)$/);
  assert.match(context.job, /^[a-zA-Z_][a-zA-Z_0-9-]*$/);
  for (const part of ["run", "attempt"]) assert.match(context[part], /^[1-9][0-9]*$/);
  const digests = [context.cliSha256, context.workerSha256, context.suiteSha256];
  for (const digest of digests) assert.match(digest, /^[0-9a-f]{64}$/);
  assert.equal(new Set(digests).size, 3);
}

export function extractMeasurements(log, source) {
  const lines = log.split(/\r?\n/);
  const test = "orchestration_perf_benchmark_1_3_5_workers";
  const outcomes = lines.filter((line) => line.startsWith("test ") && line.includes(test + " ... "));
  assert.equal(outcomes.length, 1, "expected exactly one supervisor benchmark result");
  assert.match(outcomes[0], /^test (?:\w+::)*orchestration_perf_benchmark_1_3_5_workers \.\.\. ok$/);
  const results = lines.filter((line) => line.startsWith("test result:"));
  assert.equal(results.length, 1, "expected a single integration run");
  assert.match(results[0], /^test result: ok\. [1-9]\d* passed; 0 failed; 0 ignored;/);

  const context = one(lines, "ORCH_PERF_CONTEXT=");
  verifyIdentity(context, source);
  const metrics = one(lines, "ORCH_PERF_METRICS=");
  assert.deepEqual(metrics.map((row) => row.workers), [1, 3, 5]);
  for (const row of metrics) {
    exact(row, [
      "workers", "driver", "provider", "peakSlots", "totalWallMs", "snapshotSamples", "cancelToCleanupMs",
      "shutdownMs", "leftoverWorktrees", "walPeakBytes", "rssKb", "baselineCoreRssKb", "sampledPeakCoreRssKb",
      "questionCohort", ...distributions.flatMap((name) => [name + "Ms", name + "P50Ms", name + "P95Ms"]),
    ]);
    assert.equal(row.driver, "production_supervisor");
    assert.equal(row.provider, "isolated_fixture");
    assert.equal(row.workers, row.peakSlots);
    assert.equal(row.leftoverWorktrees, 0);
    for (const key of ["totalWallMs", "cancelToCleanupMs", "shutdownMs"]) positive(row[key], key);
    for (const key of ["walPeakBytes", "rssKb", "baselineCoreRssKb", "sampledPeakCoreRssKb", "snapshotSamples"]) {
      integer(row[key], key);
    }
    assert.ok(row.sampledPeakCoreRssKb >= row.baselineCoreRssKb);
    for (const key of distributions) {
      const query = key === "dbSlotQuery" || key === "snapshot";
      const rounding = key === "approvalToSettle" ? 0.050000001 : 0;
      verifySamples(row[key + "Ms"], query ? row.snapshotSamples : row.workers,
        row[key + "P50Ms"], row[key + "P95Ms"], key, rounding);
    }
    verifyQuestionCohort(row.questionCohort, row.workers);
  }
  return { source, context, metrics };
}

export function verifyRunner(context, env, worker) {
  for (const [key, variable] of [
    ["source", "GITHUB_SHA"], ["run", "GITHUB_RUN_ID"], ["attempt", "GITHUB_RUN_ATTEMPT"],
    ["job", "GITHUB_JOB"], ["platform", "RUNNER_OS"], ["architecture", "RUNNER_ARCH"],
  ]) {
    assert.equal(context[key], env[variable], variable);
  }
  assert.equal(context.workerSha256, createHash("sha256").update(worker).digest("hex"));
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const report = extractMeasurements(readFileSync(process.argv[2], "utf8"), process.env.GITHUB_SHA);
  verifyRunner(report.context, process.env,
    readFileSync(new URL("../src-tauri/tests/fixtures/orchestration-perf-worker.py", import.meta.url)));
  writeFileSync(process.argv[3], JSON.stringify(report, null, 2) + "\n", { flag: "wx" });
}
