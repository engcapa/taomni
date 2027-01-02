import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import test from "node:test";
import { extractMeasurements, verifyRunner } from "./verify-orchestration-perf.mjs";

const sha = "a".repeat(40);
const worker = Buffer.from("test-only worker bytes");
const context = {
  version: 3, source: sha, run: "55100", attempt: "2", job: "orchestration",
  platform: "Linux", architecture: "X64", cliSha256: "b".repeat(64), suiteSha256: "c".repeat(64),
  workerSha256: createHash("sha256").update(worker).digest("hex"),
};
const env = {
  GITHUB_SHA: sha, GITHUB_RUN_ID: context.run, GITHUB_RUN_ATTEMPT: context.attempt,
  GITHUB_JOB: context.job, RUNNER_OS: context.platform, RUNNER_ARCH: context.architecture,
};

function cohort(workers) {
  const observations = Array.from({ length: workers }, (_, i) => ({
    workerStartMs: 2 + i, initialStatusMs: 6 + i, firstActiveSnapshotMs: 10 - i,
    approvalToExecutionMs: 10 + i, questionVisibleMs: 20 + i,
  }));
  const latency = Object.fromEntries(Object.keys(observations[0]).map((key) => {
    const samplesMs = observations.map((entry) => entry[key]).sort((a, b) => a - b);
    return [key, { samplesMs, p50Ms: samplesMs[(workers - 1) / 2], p95Ms: samplesMs.at(-1) }];
  }));
  return {
    workers, peakSlots: workers, questionsAnswered: workers, clock: "linux_monotonic", provider: "isolated_fixture",
    wallMs: 100, processCpuMs: 120, processCpuPercent: 120, sqlitePeakBytes: 1024, walPeakBytes: 512,
    sampledPeakCoreRssKb: 900, footprintSamples: 8, pollDelayMs: 25, observations, latency,
    reopenSnapshot: { samplesMs: [10, 12, 30], p50Ms: 12, p95Ms: 30 },
  };
}

function disk(workers) {
  const area = (files) => ({
    inodes: files + 1, regularFiles: files, duplicateLinks: 0, symlinks: 0,
    logicalBytes: 40 * files, allocatedBytes: 4096 * (files + 1),
  });
  return ["baseline", "blocked", "settled", "reopened"].map((phase) => {
    const active = phase === "blocked" ? workers : 0;
    const removed = phase === "reopened" ? 1 : 0;
    return {
      phase, workers, walkUs: 85, checkouts: active,
      repository: area(10), profile: area(3 - removed), worktrees: { ...area(active), inodes: active ? 2 * active + 2 : 1 },
      logicalDeltaBytes: 40 * (active - removed), allocatedDeltaBytes: 4096 * (active - removed),
    };
  });
}

const fixture = () => [1, 3, 5].map((workers) => ({
  workers, peakSlots: workers, driver: "production_supervisor", provider: "isolated_fixture",
  totalWallMs: 320, snapshotP95Ms: 19, snapshotP50Ms: 11, snapshotSamples: 20,
  snapshotMs: Array.from({ length: 20 }, (_, i) => i + 1),
  dbSlotQueryMs: Array(20).fill(0.5), dbSlotQueryP50Ms: 0.5, dbSlotQueryP95Ms: 0.5,
  cancelToCleanupMs: 20, shutdownMs: 2, leftoverWorktrees: 0, walPeakBytes: 128,
  rssKb: 900, baselineCoreRssKb: 870, sampledPeakCoreRssKb: 940,
  startupToApprovalMs: Array(workers).fill(10), startupToApprovalP50Ms: 10, startupToApprovalP95Ms: 10,
  approvalToSettleMs: Array(workers).fill(15.048), approvalToSettleP50Ms: 15, approvalToSettleP95Ms: 15,
  questionCohort: cohort(workers), disk: disk(workers),
}));

function log(rows, identity = context) {
  return [
    "running 6 tests",
    "test orchestration::orchestration_windowless_end_to_end_p0_p1_p2_flows ... ok",
    "test orchestration::orchestration_production_entry_full_lifecycle_e2e ... ok",
    "test orchestration::orchestration_provider_guard::orchestration_provider_isolation_and_budget_recovery ... ok",
    "test orchestration::orchestration_fleet_entry::orchestration_fleet_product_entry_plan_approve_cancel_revision_race_and_restart ... ok",
    "test orchestration::orchestration_fleet_entry::orchestration_r4_long_objective_dag_artifacts_builtin_isolation_and_recovery ... ok",
    "test orchestration::orchestration_perf::orchestration_perf_benchmark_1_3_5_workers ... ok",
    "successes:",
    "---- orchestration::orchestration_perf::orchestration_perf_benchmark_1_3_5_workers stdout ----",
    "ORCH_PERF_CONTEXT=" + JSON.stringify(identity),
    "ORCH_PERF_METRICS=" + JSON.stringify(rows),
    "test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 20 filtered out; finished in 40.10s",
    "",
  ].join("\n");
}

test("benchmark receipt retains each production supervisor cohort, raw observations and the source SHA", () => {
  for (const eol of ["\n", "\r\n"]) {
    const rows = fixture();
    assert.deepEqual(extractMeasurements(log(rows).replaceAll("\n", eol), sha), { source: sha, context, metrics: rows });
    const nested = log(rows).replace("ORCH_PERF_CONTEXT=", "worker started\nORCH_PERF_CONTEXT=");
    assert.deepEqual(extractMeasurements(nested, sha), { source: sha, context, metrics: rows });
  }
  verifyRunner(context, env, worker);
});

test("missing, serial, incomplete or contradictory measurements cannot count as a cohort", () => {
  for (const change of [{ peakSlots: 1 }, { approvalToSettleMs: [15] }, { startupToApprovalP95Ms: 1 },
    { cancelToCleanupMs: 0 }, { walPeakBytes: 0 }, { leftoverWorktrees: 1 }, { snapshotSamples: 0 },
    { snapshotSamples: 20.5 }, { provider: "real" }, { dbSlotQueryP50Ms: "0.5" },
    { startupToApprovalP50Ms: 11 }, { snapshotP95Ms: 20 }, { snapshotP50Ms: 10 },
    { approvalToSettleP95Ms: 15.1 }, { dbSlotQueryMs: [] }, { sampledPeakCoreRssKb: 99 }]) {
    const rows = fixture();
    Object.assign(rows[2], change);
    assert.throws(() => extractMeasurements(log(rows), sha));
  }
  assert.throws(() => extractMeasurements(log(fixture().slice(1)), sha));
  assert.throws(() => extractMeasurements(log(fixture()).repeat(2), sha));
  assert.throws(() => extractMeasurements(log(fixture()), "unversioned"));
});

test("a failure after the benchmark, omitted samples or duplicate output blocks publication", () => {
  const text = log(fixture());
  for (const input of [
    text.replace(" ... ok", " ... ignored"), text.replace("0 failed", "1 failed"),
    text.replace("0 ignored", "1 ignored"), text.replace("result: ok", "result: FAILED"),
    text.replace("ORCH_PERF_CONTEXT=", "OLD_CONTEXT="), text.replace("METRICS=", "METRICS=bad"),
    ...[0, 1, 2, 8, 9, 10].map((index) => text + text.split("\n")[index]),
    text.split("\n").slice(1).join("\n"), text.split("\n").slice(0, 3).join("\n"),
  ]) assert.throws(() => extractMeasurements(input, sha));
});

test("the worker bytes, Linux runner and job must belong to the same source and attempt", () => {
  for (const change of [
    { version: 1 }, { version: 2 }, { source: "e".repeat(40) }, { job: "" }, { platform: "macOS" }, { attempt: "0" },
    { architecture: "unknown" }, { run: 22 }, { workerSha256: context.suiteSha256 }, { cliSha256: "?" },
  ]) assert.throws(() => extractMeasurements(log(fixture(), { ...context, ...change }), sha));
  for (const key of Object.keys(env)) assert.throws(() => verifyRunner(context, { ...env, [key]: "other" }, worker));
  assert.throws(() => verifyRunner(context, env, Buffer.concat([worker, Buffer.from("\n")])));
});

test("startup, actual execution and question delivery are independent from the earlier approval samples", () => {
  for (const change of [
    (p) => p.observations.pop(),
    (p) => { p.peakSlots = 1; },
    (p) => { p.questionsAnswered = 4; },
    (p) => { p.observations[4].workerStartMs = 10; },
    (p) => { p.observations[1].questionVisibleMs = 22; },
    (p) => { p.observations[0].firstActiveSnapshotMs = 0; },
    (p) => { p.latency.approvalToExecutionMs.p95Ms = 15; },
    (p) => { p.latency.initialStatusMs.p50Ms = 6; },
    (p) => { p.latency.questionVisibleMs.samplesMs[1] = 20; },
    (p) => { p.observations[2].body = "private"; },
    (p) => { delete p.latency.questionVisibleMs; },
    (p) => { p.clock = "wall"; },
    (p) => { p.wallMs = 30; p.processCpuPercent = 400; },
    (p) => { p.reopenSnapshot.p50Ms = 30; },
    (p) => { p.reopenSnapshot.samplesMs = [10, 30]; },
    (p) => { p.reopenSnapshot.samplesMs = [11, 12, 10]; },
  ]) {
    const rows = fixture();
    change(rows[2].questionCohort);
    assert.throws(() => extractMeasurements(log(rows), sha));
  }
});

test("CPU, WAL, SQLite and footprint reports reject missing readings and impossible totals", () => {
  for (const change of [
    { processCpuMs: 0 }, { processCpuPercent: 100 }, { walPeakBytes: 0 }, { sampledPeakCoreRssKb: -1 },
    { sqlitePeakBytes: 512 }, { footprintSamples: 2 }, { pollDelayMs: 0 }, { processCpuMs: null },
  ]) {
    const rows = fixture();
    Object.assign(rows[0].questionCohort, change);
    assert.throws(() => extractMeasurements(log(rows), sha));
  }
});

test("disk observations bind four complete phases to the same cohort and recompute signed deltas", () => {
  for (const change of [
    (d) => d.pop(),
    (d) => d.reverse(),
    (d) => { d[1].workers = 1; },
    (d) => { d[1].checkouts = 1; },
    (d) => { d[3].checkouts = 1; },
    (d) => { d[2].checkouts = -1; },
    (d) => { d[1].worktrees.inodes -= 1; },
    (d) => { d[2].phase = "blocked"; },
    (d) => { delete d[1].worktrees; },
    (d) => { d[1].worktrees.inodes = 0; },
    (d) => { d[1].worktrees.regularFiles = 0; },
    (d) => { d[1].profile.duplicateLinks = -1; },
    (d) => { d[1].repository.symlinks = 900; },
    (d) => { d[1].repository.path = "hidden"; },
    (d) => { d[3].allocatedDeltaBytes = 0; },
    (d) => { d[1].logicalDeltaBytes *= -1; },
    (d) => { d[2].walkUs = -1; },
    (d) => { d[1].profile.allocatedBytes += 1; d[1].allocatedDeltaBytes += 1; },
    (d) => { d[3].profile.logicalBytes = Number.MAX_SAFE_INTEGER; },
    (d) => { d[0].profile.inodes = 200001; },
  ]) {
    const rows = fixture();
    change(rows[1].disk);
    assert.throws(() => extractMeasurements(log(rows), sha));
  }
  const rows = fixture();
  // An absent worktree root before launch counts as zero. Directory
  // metadata after cleanup can keep blocks even without regular files.
  Object.assign(rows[0].disk[0].worktrees, { inodes: 0, allocatedBytes: 0 });
  for (const sample of rows[0].disk.slice(1)) sample.allocatedDeltaBytes += 4096;
  assert.deepEqual(extractMeasurements(log(rows), sha).metrics, rows);
});

test("unrecognized receipt fields cannot smuggle additional private data into the report", () => {
  for (const select of [
    (rows, identity) => identity,
    (rows) => rows[0],
    (rows) => rows[1].questionCohort,
    (rows) => rows[1].questionCohort.latency.workerStartMs,
    (rows) => rows[2].questionCohort.reopenSnapshot,
  ]) {
    const rows = fixture();
    const identity = { ...context };
    select(rows, identity).privateNote = "unapproved";
    assert.throws(() => extractMeasurements(log(rows, identity), sha));
  }
});

test("a benchmark cannot cover missing or failed integration outcomes or a competing summary", () => {
  const original = log(fixture());
  const lines = original.split("\n");
  for (const input of [
    original.replace("running 6 tests", "running 5 tests"),
    original.replace("6 passed", "7 passed"),
    original.replace(" ... ok", " ... FAILED"),
    original.replace(lines[1], lines[2]),
    original.replace(lines[1], ""),
    original.replace(lines[4], "test orchestration::another_test ... ok"),
    original.replace("40.10s", "40.10s FAILED"),
    original.replace("0 measured", "1 measured"),
    original.replace(lines[8], "---- unrelated stdout ----"),
    original.replace(lines[8], lines[8] + "\n---- unrelated stdout ----"),
    original.replace(lines[9] + "\n" + lines[10], lines[10] + "\n" + lines[9]),
    original + "test unrelated ... FAILED\n",
    original + "  ORCH_PERF_METRICS=[]\n",
    original + "running 0 tests\n",
  ]) assert.throws(() => extractMeasurements(input, sha));
});

test("a later property cannot mask a duplicate run, failed cleanup or corrupted raw observation", () => {
  const original = log(fixture());
  for (const [key, conflict] of [
    ["run", '"11"'], ["workers", "0"], ["leftoverWorktrees", "1"], ["questionVisibleMs", "-1"],
    ["observations", "[]"], ["p95Ms", "0"], ["samplesMs", "[]"],
  ]) {
    const prefix = '"' + key + '":';
    const input = original.replace(prefix, prefix + conflict + "," + prefix);
    assert.notEqual(input, original);
    assert.throws(() => extractMeasurements(input, sha));
  }
  assert.throws(() => extractMeasurements(original.replace('"run":', '"r\\u0075n":"11","run":'), sha));
});

test("the serial database and snapshot observations fit into each measured supervisor phase", () => {
  const rows = fixture();
  rows[1].totalWallMs = 219;
  assert.throws(() => extractMeasurements(log(rows), sha));
  const cohort = fixture();
  cohort[0].startupToApprovalMs = [350];
  cohort[0].startupToApprovalP50Ms = 350;
  cohort[0].startupToApprovalP95Ms = 350;
  assert.throws(() => extractMeasurements(log(cohort), sha));
});

const pairId = "babe".repeat(8);
const pairedIdentity = {
  ...context, version: 4,
  pairing: {
    id: pairId, bootTag: "4".repeat(64), tree: "5".repeat(40), protocolSha256: "6".repeat(64),
    startUs: 812345678, endUs: 912345678,
  },
};
const nextIdentity = {
  ...pairedIdentity, source: "e".repeat(40), run: "55101", suiteSha256: "7".repeat(64),
  pairing: { ...pairedIdentity.pairing, startUs: 912345679, endUs: 1023456789 },
};
const pairedRun = (identity, data = fixture()) => ({ source: identity.source, log: log(data, identity) });

test("paired sampling preserves the runner checks and refuses a missing challenge or downgraded log", () => {
  const result = extractMeasurements(log(fixture(), pairedIdentity), sha);
  assert.equal(result.context.pairing.tree, pairedIdentity.pairing.tree);
  const set = { ...env, TAOMNI_PERF_PAIR_ID: pairId };
  verifyRunner(pairedIdentity, set, worker);
  assert.throws(() => verifyRunner(pairedIdentity, env, worker));
  assert.throws(() => verifyRunner(pairedIdentity, { ...set, TAOMNI_PERF_PAIR_ID: "d".repeat(32) }, worker));
  assert.throws(() => verifyRunner(context, set, worker));
  for (const bad of [
    { version: 3 }, { pairing: null }, { pairing: { ...pairedIdentity.pairing, rawBootId: "never" } },
    ...[{ id: "" }, { id: "0".repeat(32) }, { bootTag: "fake" }, { tree: "wrong" },
      { protocolSha256: "bad" }, { startUs: 0 }, { startUs: 1.2 }, { endUs: 1 }, { endUs: 2 ** 53 },
    ].map((change) => ({ pairing: { ...pairedIdentity.pairing, ...change } })),
  ]) assert.throws(() => extractMeasurements(log(fixture(), { ...pairedIdentity, ...bad }), sha));
});

test("compute signed candidate minus baseline on each matching cohort from independent original logs", async () => {
  const { compareMeasurements } = await import("./compare-orchestration-perf.mjs");
  const before = pairedRun(pairedIdentity);
  const samples = fixture();
  samples[1].shutdownMs = 1;
  samples[2].questionCohort.reopenSnapshot = { samplesMs: [8, 18, 40], p50Ms: 18, p95Ms: 40 };
  samples[2].disk[3].profile.logicalBytes -= 10;
  samples[2].disk[3].logicalDeltaBytes -= 10;
  const after = pairedRun(nextIdentity, samples);
  const report = compareMeasurements(pairId, before, after);
  assert.equal(report.baseline.logSha256, createHash("sha256").update(before.log).digest("hex"));
  assert.equal(report.candidate.context.source, nextIdentity.source);
  assert.deepEqual(report.cohorts.map((row) => row.workers), [1, 3, 5]);
  const [one, three, five] = report.cohorts;
  assert.deepEqual(three.supervisor.shutdownMs, { baseline: 2, candidate: 1, delta: -1 });
  assert.equal(one.supervisor.shutdownMs.delta, 0);
  assert.equal(five.questions.reopenSnapshot.p50Ms.delta, 6);
  assert.equal(five.questions.reopenSnapshot.p95Ms.delta, 10);
  assert.equal(five.disk.reopened.logicalDeltaBytes.delta, -10);
  assert.ok(!("pass" in report));
  assert.ok(!JSON.stringify(report).includes("ORCH_PERF_CONTEXT="));
});

test("a label, runner OS or identical timestamps cannot bind two unrelated performance runs", async () => {
  const { compareMeasurements } = await import("./compare-orchestration-perf.mjs");
  const before = pairedRun(pairedIdentity);
  for (const fields of [
    { source: sha }, { run: context.run }, { architecture: "ARM64" }, { workerSha256: "8".repeat(64) },
    ...[{ id: "9".repeat(32) }, { bootTag: "9".repeat(64) }, { tree: "a".repeat(40) },
      { protocolSha256: "a".repeat(64) }, { startUs: pairedIdentity.pairing.endUs },
    ].map((change) => ({ pairing: { ...nextIdentity.pairing, ...change } })),
  ]) assert.throws(() => compareMeasurements(pairId, before, pairedRun({ ...nextIdentity, ...fields })));
  const after = pairedRun(nextIdentity);
  assert.throws(() => compareMeasurements(pairId, after, before));
  assert.throws(() => compareMeasurements("0".repeat(32), before, after));
  assert.throws(() => compareMeasurements(pairId, pairedRun(context), after));
  assert.throws(() => compareMeasurements(pairId, before, { ...after, source: sha }));
  assert.throws(() => compareMeasurements(pairId, before, { ...after, log: after.log.replace("0 failed", "1 failed") }));
});

test("paired intervals must cover all serial probes and report a stable measurement protocol", async () => {
  const { compareMeasurements } = await import("./compare-orchestration-perf.mjs");
  const intervals = { ...pairedIdentity.pairing, endUs: pairedIdentity.pairing.startUs + 500_000 };
  assert.throws(() => extractMeasurements(log(fixture(), { ...pairedIdentity, pairing: intervals }), sha),
    /exceed the paired interval/);
  const before = pairedRun(pairedIdentity);
  const after = pairedRun(nextIdentity);
  const crlf = { ...before, log: before.log.replaceAll("\n", "\r\n") };
  const result = compareMeasurements(pairId, crlf, after);
  assert.notEqual(result.baseline.logSha256, digestOf(before.log));
  assert.equal(result.baseline.logSha256, digestOf(crlf.log));
  const repeated = before.log.replace('"startUs":', '"startUs":14,"startUs":');
  assert.throws(() => compareMeasurements(pairId, { ...before, log: repeated }, after));
  function digestOf(text) { return createHash("sha256").update(text).digest("hex"); }
});

test("the comparison command writes a fresh artifact and refuses a partial or unrelated pair", async (t) => {
  const { mkdtempSync, writeFileSync, readFileSync, rmSync, existsSync } = await import("node:fs");
  const { join } = await import("node:path");
  const { tmpdir } = await import("node:os");
  const { fileURLToPath } = await import("node:url");
  const { spawnSync } = await import("node:child_process");
  const root = mkdtempSync(join(tmpdir(), "perf-compare-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const script = fileURLToPath(new URL("./compare-orchestration-perf.mjs", import.meta.url));
  const [a, b, out] = ["before.log", "after.log", "report.json"].map((file) => join(root, file));
  const run = () => spawnSync(process.execPath, [script, pairId, sha, a, nextIdentity.source, b, out]);
  writeFileSync(a, log(fixture(), pairedIdentity));
  writeFileSync(b, log(fixture(), nextIdentity).split("test result:")[0]);
  assert.notEqual(run().status, 0);
  assert.equal(existsSync(out), false);
  writeFileSync(b, log(fixture(), nextIdentity));
  assert.equal(run().status, 0);
  const report = JSON.parse(readFileSync(out, "utf8"));
  assert.equal(report.cohorts.length, 3);
  writeFileSync(out, "protected");
  assert.notEqual(run().status, 0);
  assert.equal(readFileSync(out, "utf8"), "protected");
});

function treeFixture() {
  return fixture().map((row) => {
    const samples = ["baseline", "blocked", "settled", "reopened"].map((phase, i) => {
      const descendants = i === 1 ? row.workers : 0;
      const coreRssKb = 900 + i;
      const descendantRssKb = 40 * descendants;
      return { phase, workers: row.workers, descendants, coreRssKb, descendantRssKb,
        totalRssKb: coreRssKb + descendantRssKb, walkUs: 87, attempts: 1 };
    });
    return { ...row, processTree: { samples, sampledPeakRssKb: samples[1].totalRssKb } };
  });
}

test("opt-in process tree samples are mandatory for both the standalone and paired runner", () => {
  for (const identity of [{ ...context, version: 5 }, { ...pairedIdentity, version: 6 }]) {
    const runner = { ...env, ...(identity.pairing && { TAOMNI_PERF_PAIR_ID: pairId }) };
    const measured = extractMeasurements(log(treeFixture(), identity), sha);
    verifyRunner(measured.context, { ...runner, TAOMNI_PERF_PROCESS_TREE: "1" }, worker);
    assert.throws(() => verifyRunner(measured.context, runner, worker));
    assert.throws(() => extractMeasurements(log(fixture(), identity), sha));
    assert.equal(measured.metrics[2].processTree.sampledPeakRssKb, 1101);
  }
  for (const mode of ["1", "", "false"]) {
    assert.throws(() => verifyRunner(context, { ...env, TAOMNI_PERF_PROCESS_TREE: mode }, worker));
  }
  assert.throws(() => extractMeasurements(log(treeFixture(), context), sha));
  assert.throws(() => extractMeasurements(log(treeFixture(), { ...context, version: 6 }), sha));
});

test("refuse unsafe process totals, hidden retries, partial cohorts and leaked identifiers", () => {
  const identity = { ...context, version: 5 };
  const accepted = treeFixture();
  accepted[2].processTree.samples[1].attempts = 3;
  extractMeasurements(log(accepted, identity), sha);
  for (const change of [
    { workers: 1 }, { phase: "baseline" }, { coreRssKb: 0 }, { descendantRssKb: -1 }, { totalRssKb: 1102 },
    { walkUs: 0 }, { walkUs: 500000 }, { descendants: 4 }, { descendants: 256 }, { attempts: 0 }, { attempts: 4 },
    { pid: 514 }, { group: "private" }, { coreRssKb: Number.MAX_SAFE_INTEGER, totalRssKb: 2 ** 53 },
  ]) {
    const rows = treeFixture();
    Object.assign(rows[2].processTree.samples[1], change);
    assert.throws(() => extractMeasurements(log(rows, identity), sha), JSON.stringify(change));
  }
  for (const mutate of [
    (tree) => tree.samples.pop(), (tree) => tree.samples.reverse(), (tree) => tree.sampledPeakRssKb++,
    (tree) => tree.samples[0].descendants++,
    (tree) => Object.assign(tree.samples[0], { descendantRssKb: 1, totalRssKb: 901 }),
    (tree) => tree.samples[0].task = 1, (tree) => tree.extra = 1,
  ]) {
    const rows = treeFixture();
    mutate(rows[2].processTree);
    assert.throws(() => extractMeasurements(log(rows, identity), sha));
  }
});

test("compare process peaks and stage samples only with an equivalent complete probe", async () => {
  const { compareMeasurements } = await import("./compare-orchestration-perf.mjs");
  const before = pairedRun({ ...pairedIdentity, version: 6 }, treeFixture());
  const rows = treeFixture();
  const tree = rows[1].processTree;
  tree.samples[1].descendantRssKb -= 10;
  tree.samples[1].totalRssKb -= 10;
  tree.sampledPeakRssKb -= 10;
  const after = pairedRun({ ...nextIdentity, version: 6 }, rows);
  const report = compareMeasurements(pairId, before, after);
  assert.equal(report.schema, "taomni.orchestration.perf-comparison.v2");
  const three = report.cohorts[1].processTree;
  assert.equal(three.sampledPeakRssKb.delta, -10);
  assert.equal(three.phases.blocked.descendantRssKb.delta, -10);
  assert.equal(three.phases.settled.descendants.delta, 0);
  assert.throws(() => compareMeasurements(pairId, pairedRun(pairedIdentity), after));
  assert.throws(() => compareMeasurements(pairId, before, pairedRun(nextIdentity)));
});

function intervalFixture() {
  return treeFixture().map((row) => {
    const endpointOffsets = row.processTree.samples.map((sample, i) => ({
      phase: sample.phase, startUs: [0, 120000, 330000, 520000][i],
      endUs: [0, 120000, 330000, 520000][i] + sample.walkUs,
    }));
    const observations = [
      { startUs: 100100, endUs: 100500, status: "sampled", attempts: 2,
        descendants: row.workers, coreRssKb: 925, descendantRssKb: 200 * row.workers,
        totalRssKb: 925 + 200 * row.workers },
      { startUs: 220000, endUs: 220087, status: "sampled", attempts: 1,
        descendants: 0, coreRssKb: 910, descendantRssKb: 0, totalRssKb: 910 },
    ];
    row.processTree.interval = {
      platform: "Linux", source: "proc_vmrss_stable_tree", clock: "monotonic_elapsed_us",
      uncertainty: "sampled_nonatomic_shared_rss", pollDelayUs: 100000, maxObservations: 2048,
      startUs: 100, endUs: 510000, endpointOffsets, observations, successful: 2, missed: 0,
      truncated: false, intervalPeakRssKb: observations[0].totalRssKb,
      combinedSampledPeakRssKb: observations[0].totalRssKb,
    };
    return row;
  });
}

test("R3039 v7/v8 distinguish interval peaks and retain exact old endpoint protocols", () => {
  for (const identity of [{ ...context, version: 7 }, { ...pairedIdentity, version: 8 }]) {
    const data = intervalFixture();
    const runner = { ...env, TAOMNI_PERF_PROCESS_TREE: "1", TAOMNI_PERF_PROCESS_TREE_INTERVAL: "1",
      ...(identity.pairing && { TAOMNI_PERF_PAIR_ID: pairId }) };
    const result = extractMeasurements(log(data, identity), sha);
    verifyRunner(result.context, runner, worker);
    for (const row of result.metrics) {
      assert.ok(row.processTree.interval.intervalPeakRssKb > row.processTree.sampledPeakRssKb);
    }
    for (const mode of [undefined, "", "false"]) {
      assert.throws(() => verifyRunner(result.context, { ...runner, TAOMNI_PERF_PROCESS_TREE_INTERVAL: mode }, worker));
    }
    assert.throws(() => verifyRunner(result.context, { ...runner, TAOMNI_PERF_PROCESS_TREE: undefined }, worker));
    assert.throws(() => extractMeasurements(log(treeFixture(), identity), sha));
    assert.throws(() => extractMeasurements(log(data, { ...identity, version: identity.version - 2 }), sha));
  }
  assert.throws(() => verifyRunner({ ...context, version: 5 },
    { ...env, TAOMNI_PERF_PROCESS_TREE: "1", TAOMNI_PERF_PROCESS_TREE_INTERVAL: "1" }, worker));
});

test("R3039 reject inconsistent interval source, bounds, timestamps, RSS totals and claimed completeness", () => {
  const identity = { ...context, version: 7 };
  for (const mutate of [
    (v) => v.source = "ps", (v) => v.platform = "Windows", (v) => v.uncertainty = "continuous",
    (v) => v.clock = "wall", (v) => v.pollDelayUs = 1, (v) => v.maxObservations++,
    (v) => v.endUs = 299000, (v) => v.startUs = 0, (v) => v.startUs = 120001,
    (v) => v.endpointOffsets.reverse(), (v) => v.endpointOffsets[1].endUs += 2,
    (v) => v.endpointOffsets[1].phase = "reopened", (v) => v.observations.reverse(),
    (v) => v.observations[0].startUs -= 20, (v) => v.observations[0].endUs = 600000,
    (v) => v.observations[0].totalRssKb++, (v) => v.observations[0].attempts = 4,
    (v) => v.observations[0].pid = 12, (v) => v.observations[0].status = "unavailable",
    (v) => v.observations[0].descendants = 256, (v) => v.intervalPeakRssKb++,
    (v) => v.combinedSampledPeakRssKb--, (v) => v.successful--, (v) => v.missed++,
    (v) => v.truncated = true,
  ]) {
    const rows = intervalFixture();
    mutate(rows[2].processTree.interval);
    assert.throws(() => extractMeasurements(log(rows, identity), sha), mutate.toString());
  }
  const partial = intervalFixture();
  const v = partial[0].processTree.interval;
  v.observations = v.observations.map(({ startUs, endUs }) => ({ startUs, endUs, status: "unavailable" }));
  v.intervalPeakRssKb = null;
  v.combinedSampledPeakRssKb = partial[0].processTree.sampledPeakRssKb;
  v.successful = 0;
  v.missed = 2;
  assert.deepEqual(extractMeasurements(log(partial, identity), sha).metrics[0].processTree.interval, v);
  v.observations = Array.from({ length: 2048 }, (_, index) => ({
    startUs: 100100 + index * 100100, endUs: 100200 + index * 100100, status: "unavailable",
  }));
  v.endUs = v.observations.at(-1).endUs + 100;
  v.endpointOffsets[3].startUs = v.endUs + 100;
  v.endpointOffsets[3].endUs = v.endpointOffsets[3].startUs + 87;
  v.missed = 2048;
  v.truncated = true;
  assert.equal(extractMeasurements(log(partial, identity), sha).metrics[0].processTree.interval.truncated, true);
  v.observations.push({ ...v.observations.at(-1) });
  assert.throws(() => extractMeasurements(log(partial, identity), sha));
});

test("R3040 only compare equivalent nontruncated successful interval observations", async () => {
  const { compareMeasurements } = await import("./compare-orchestration-perf.mjs");
  const before = pairedRun({ ...pairedIdentity, version: 8 }, intervalFixture());
  const rows = intervalFixture();
  const tree = rows[2].processTree;
  tree.interval.observations[0].coreRssKb += 20;
  tree.interval.observations[0].totalRssKb += 20;
  tree.interval.intervalPeakRssKb += 20;
  tree.interval.combinedSampledPeakRssKb += 20;
  const after = pairedRun({ ...nextIdentity, version: 8 }, rows);
  const report = compareMeasurements(pairId, before, after);
  assert.equal(report.schema, "taomni.orchestration.perf-comparison.v3");
  assert.equal(report.cohorts[2].processTree.sampledPeakRssKb.delta, 0);
  assert.equal(report.cohorts[2].processTree.interval.intervalPeakRssKb.delta, 20);
  assert.equal(report.cohorts[2].processTree.interval.uncertainty, "sampled_nonatomic_shared_rss");
  assert.throws(() => compareMeasurements(pairId, pairedRun({ ...pairedIdentity, version: 6 }, treeFixture()), after));
  const { startUs, endUs } = tree.interval.observations[1];
  tree.interval.observations[1] = { startUs, endUs, status: "unavailable" };
  tree.interval.successful--;
  tree.interval.missed++;
  assert.throws(() => compareMeasurements(pairId, before, pairedRun({ ...nextIdentity, version: 8 }, rows)), /incomplete interval/);
});


test("R3039 interval timestamps must contain the measured supervisor and sequential tail durations", () => {
  const identity = { ...context, version: 7 };
  const atBoundary = (preUs, tailUs) => {
    const rows = intervalFixture();
    const interval = rows[0].processTree.interval;
    const settled = interval.endpointOffsets[2];
    const reopened = interval.endpointOffsets[3];
    settled.startUs = interval.startUs + preUs;
    settled.endUs = settled.startUs + rows[0].processTree.samples[2].walkUs;
    interval.endUs = settled.endUs + tailUs;
    reopened.startUs = interval.endUs + 100;
    reopened.endUs = reopened.startUs + rows[0].processTree.samples[3].walkUs;
    return rows;
  };
  // Original totalWallMs is rounded to 0.1ms; the remainder is unrounded.
  // Allow only the actual quantization and keep the independent calls separate.
  extractMeasurements(log(atBoundary(319949, 173999), identity), sha);
  assert.throws(() => extractMeasurements(log(atBoundary(319947, 180000), identity), sha),
    /measured supervisor phase/);
  assert.throws(() => extractMeasurements(log(atBoundary(330000, 173997), identity), sha),
    /cancellation, questions, shutdown and reopen/);
  // The previously accepted (physically impossible) fixture fits all
  // endpoint ordering rules but not the measured duration.
  assert.throws(() => extractMeasurements(log(atBoundary(299900, 180000), identity), sha),
    /measured supervisor phase/);
  assert.throws(() => extractMeasurements(log(atBoundary(330000, 169913), identity), sha),
    /cancellation, questions, shutdown and reopen/);
  for (const change of [
    (row) => row.cancelToCleanupMs += 10,
    (row) => {
      row.questionCohort.wallMs += 10;
      row.questionCohort.processCpuPercent =
        row.questionCohort.processCpuMs * 100 / row.questionCohort.wallMs;
    },
    (row) => row.shutdownMs += 10,
    (row) => {
      row.questionCohort.reopenSnapshot.samplesMs[2] += 10;
      row.questionCohort.reopenSnapshot.p95Ms += 10;
    },
  ]) {
    const rows = atBoundary(330000, 174000);
    change(rows[0]);
    assert.throws(() => extractMeasurements(log(rows, identity), sha),
      /cancellation, questions, shutdown and reopen/, change.toString());
  }
});

test("R3040 paired elapsed clock must contain all three complete observation windows", () => {
  const rows = intervalFixture();
  const durationUs = rows.reduce((sum, row) => {
    const offsets = row.processTree.interval.endpointOffsets;
    return sum + offsets.at(-1).endUs - offsets[0].startUs;
  }, 0);
  const identity = (elapsedUs) => ({ ...pairedIdentity, version: 8,
    pairing: { ...pairedIdentity.pairing, endUs: pairedIdentity.pairing.startUs + elapsedUs } });
  // The prior floor and thread-only intervals both fit 1.54s. Complete
  // four-endpoint windows take 1.560261s, so that log cannot be genuine.
  assert.throws(() => extractMeasurements(log(rows, identity(1540000)), sha),
    /complete process observation windows/);
  extractMeasurements(log(rows, identity(durationUs - 7)), sha);
  assert.throws(() => extractMeasurements(log(rows, identity(durationUs - 9)), sha),
    /complete process observation windows/);
});
