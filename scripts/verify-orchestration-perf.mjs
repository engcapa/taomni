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

// This is a closed serde_json wire format. Neither its field names nor
// any accepted value needs a JSON escape. Count members before parsing so
// duplicate members cannot silently overwrite earlier failed observations.
function payload(line, prefix) {
  assert.ok(line?.startsWith(prefix), `missing ${prefix} in benchmark stdout`);
  const text = line.slice(prefix.length);
  assert.ok(!text.includes("\\"), "unexpected JSON escape");
  let fields = 0;
  const result = JSON.parse(text, function (key, value) {
    if (key && !Array.isArray(this)) ++fields;
    return value;
  });
  assert.equal(fields, (text.match(/"\s*:/g) ?? []).length, "ambiguous measurement fields");
  return result;
}

const benchmark = "orchestration::orchestration_perf::orchestration_perf_benchmark_1_3_5_workers";
const required = [
  benchmark,
  "orchestration::orchestration_windowless_end_to_end_p0_p1_p2_flows",
  "orchestration::orchestration_production_entry_full_lifecycle_e2e",
  "orchestration::orchestration_provider_guard::orchestration_provider_isolation_and_budget_recovery",
  "orchestration::orchestration_fleet_entry::orchestration_fleet_product_entry_plan_approve_cancel_revision_race_and_restart",
  "orchestration::orchestration_fleet_entry::orchestration_r4_long_objective_dag_artifacts_builtin_isolation_and_recovery",
];

function integrationOutput(lines) {
  // Hosted Linux runs one serial libtest harness with --show-output.
  // Count every result, including future integration tests selected by the filter.
  const starts = lines.filter((line) => /^running \d+ tests?$/.test(line));
  const results = lines.filter((line) => line.startsWith("test result:"));
  assert.equal(starts.length, 1, "expected one integration run");
  assert.equal(results.length, 1, "expected one integration summary");
  const count = Number(starts[0].split(" ")[1]);
  const summary = /^test result: ok\. (\d+) passed; 0 failed; 0 ignored; 0 measured; \d+ filtered out; finished in \d+(?:\.\d+)?s$/.exec(results[0]);
  assert.equal(Number(summary?.[1]), count, "inconsistent integration summary");
  const start = lines.indexOf(starts[0]);
  const end = lines.indexOf(results[0]);
  const stdout = "---- " + benchmark + " stdout ----";
  assert.equal(lines.filter((line) => line === stdout).length, 1, "missing or duplicate benchmark stdout");
  const header = lines.indexOf(stdout);
  assert.ok(start < header && header + 2 < end, "misplaced benchmark output");
  const passed = new Set();
  const outputs = [];
  for (const [i, line] of lines.entries()) {
    if (/^\s*ORCH_PERF_/.test(line)) outputs.push(i);
    if (!line.startsWith("test ") || line.startsWith("test result:")) continue;
    const name = /^test ([\w:]+) \.\.\. ok$/.exec(line)?.[1];
    assert.ok(name && start < i && i < header && !passed.has(name), "invalid or duplicate integration outcome");
    passed.add(name);
  }
  assert.equal(passed.size, count, "missing integration outcomes");
  for (const name of required) assert.ok(passed.has(name), "missing " + name);
  assert.equal(outputs.length, 2, "ambiguous benchmark output");
  const [identity, measurements] = outputs;
  assert.ok(header < identity && measurements < end
    && !lines.slice(header + 1, measurements).some((line) => /^(---- |successes:|failures:)/.test(line)),
  "misplaced benchmark stdout");
  return {
    context: payload(lines[identity], "ORCH_PERF_CONTEXT="),
    metrics: payload(lines[measurements], "ORCH_PERF_METRICS="),
  };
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

function verifyDisk(samples, workers) {
  const phases = ["baseline", "blocked", "settled", "reopened"];
  assert.ok(Array.isArray(samples) && samples.length === phases.length, "disk phases");
  let baseline;
  for (const [index, sample] of samples.entries()) {
    exact(sample, [
      "phase", "workers", "walkUs", "checkouts", "repository", "profile", "worktrees", "logicalDeltaBytes", "allocatedDeltaBytes",
    ]);
    assert.equal(sample.phase, phases[index]);
    assert.equal(sample.workers, workers);
    integer(sample.walkUs, "disk observation duration");
    assert.ok(Number.isSafeInteger(sample.checkouts) && sample.checkouts >= 0 && sample.checkouts <= workers);
    if (sample.phase !== "settled") assert.equal(sample.checkouts, sample.phase === "blocked" ? workers : 0);
    const total = { logicalBytes: 0, allocatedBytes: 0 };
    let entries = 0;
    for (const area of ["repository", "profile", "worktrees"]) {
      const tree = sample[area];
      exact(tree, ["inodes", "regularFiles", "duplicateLinks", "symlinks", "logicalBytes", "allocatedBytes"]);
      for (const [key, value] of Object.entries(tree)) {
        assert.ok(Number.isSafeInteger(value) && value >= 0, area + "." + key);
      }
      entries += tree.inodes + tree.duplicateLinks;
      assert.ok(entries <= 200000, "disk traversal exceeds entry limit");
      assert.equal(tree.allocatedBytes % 512, 0, "Linux st_blocks units");
      if (tree.inodes === 0) {
        assert.ok(Object.values(tree).every((value) => value === 0), "absent root is not empty");
      } else {
        assert.ok(tree.regularFiles + tree.symlinks < tree.inodes, "missing root directory");
      }
      if (tree.regularFiles === 0) assert.equal(tree.logicalBytes, 0);
      if (area !== "worktrees") integer(tree.logicalBytes, area);
      if (area === "worktrees" && sample.checkouts > 0) {
        assert.ok(tree.inodes >= 2 + tree.regularFiles + tree.symlinks + sample.checkouts, "missing dispatch directories");
      }
      if (area === "worktrees" && sample.phase === "blocked") {
        assert.ok(tree.regularFiles >= workers, "missing active worktrees");
      }
      for (const field of Object.keys(total)) {
        total[field] += tree[field];
        assert.ok(Number.isSafeInteger(total[field]), "unsafe disk total");
      }
    }
    baseline ??= total;
    assert.equal(sample.logicalDeltaBytes, total.logicalBytes - baseline.logicalBytes);
    assert.equal(sample.allocatedDeltaBytes, total.allocatedBytes - baseline.allocatedBytes);
  }
}

function verifyRssSample(sample) {
  for (const key of ["attempts", "coreRssKb", "totalRssKb"]) integer(sample[key], key);
  assert.ok(sample.attempts <= 3);
  const count = sample.descendants;
  const rss = sample.descendantRssKb;
  assert.ok(Number.isSafeInteger(count) && count >= 0 && count < 256);
  assert.ok(Number.isSafeInteger(rss) && rss >= count && (count === 0) === (rss === 0));
  assert.equal(sample.totalRssKb, sample.coreRssKb + rss);
}

const nonnegative = (value, label) => assert.ok(Number.isSafeInteger(value) && value >= 0, label);

function verifyInterval(interval, endpoints, endpointPeak, timing) {
  exact(interval, [
    "platform", "source", "clock", "uncertainty", "pollDelayUs", "maxObservations",
    "startUs", "endUs", "endpointOffsets", "observations", "successful", "missed",
    "truncated", "intervalPeakRssKb", "combinedSampledPeakRssKb",
  ]);
  assert.equal(interval.platform, "Linux");
  assert.equal(interval.source, "proc_vmrss_stable_tree");
  assert.equal(interval.clock, "monotonic_elapsed_us");
  assert.equal(interval.uncertainty, "sampled_nonatomic_shared_rss");
  assert.equal(interval.pollDelayUs, 100000);
  assert.equal(interval.maxObservations, 2048);
  nonnegative(interval.startUs, "interval start");
  nonnegative(interval.endUs, "interval end");
  assert.ok(interval.endUs >= interval.startUs);
  const offsets = interval.endpointOffsets;
  assert.ok(Array.isArray(offsets) && offsets.length === endpoints.length, "endpoint offsets");
  let last = 0;
  for (const [index, point] of offsets.entries()) {
    exact(point, ["phase", "startUs", "endUs"]);
    assert.equal(point.phase, endpoints[index].phase);
    nonnegative(point.startUs, "endpoint start");
    integer(point.endUs, "endpoint end");
    assert.ok(point.startUs >= last && point.endUs > point.startUs, "endpoint order");
    // Duration and elapsed-clock subtraction can differ by one microsecond
    // through integer rounding. The original synchronous sample is retained.
    assert.ok(Math.abs(point.endUs - point.startUs - endpoints[index].walkUs) <= 1, "endpoint duration");
    last = point.endUs;
  }
  assert.ok(offsets[0].endUs <= interval.startUs && interval.startUs <= offsets[1].startUs
    && offsets[2].endUs <= interval.endUs && interval.endUs <= offsets[3].startUs,
    "interval does not cover the named benchmark phases");
  // The interval starts before t_total and the settled endpoint starts
  // after its measurement. totalWallMs is rounded to 0.1ms, so allow
  // 50us plus 2us for the relative monotonic offset quantization.
  assert.ok(offsets[2].startUs - interval.startUs + 52 >= timing.totalWallMs * 1000,
    "interval does not cover the measured supervisor phase");
  // These measured durations are sequential after the settled endpoint
  // and before interval stop, including all three actual reopen samples.
  // They are unrounded milliseconds; only allow the 2us clock granularity.
  const tailMs = timing.cancelToCleanupMs + timing.questionCohort.wallMs + timing.shutdownMs
    + timing.questionCohort.reopenSnapshot.samplesMs.reduce((sum, ms) => sum + ms, 0);
  assert.ok(interval.endUs - offsets[2].endUs + 2 >= tailMs * 1000,
    "interval does not cover measured cancellation, questions, shutdown and reopen");
  const values = interval.observations;
  assert.ok(Array.isArray(values) && values.length <= interval.maxObservations, "observation limit");
  assert.equal(interval.truncated, values.length === interval.maxObservations, "observation truncation");
  let peak = null;
  let successful = 0;
  last = interval.startUs;
  for (const sample of values) {
    const sampled = sample.status === "sampled";
    assert.ok(sampled || sample.status === "unavailable", "unknown observation");
    exact(sample, ["startUs", "endUs", "status", ...(sampled
      ? ["attempts", "descendants", "coreRssKb", "descendantRssKb", "totalRssKb"] : [])]);
    nonnegative(sample.startUs, "observation start");
    integer(sample.endUs, "observation end");
    // A delay is requested between completed walks; scheduling and census
    // work may take longer. Never assert a continuous or atomic observation.
    assert.ok(sample.startUs >= last + interval.pollDelayUs - 1
      && sample.endUs > sample.startUs && sample.endUs <= interval.endUs, "observation order");
    last = sample.endUs;
    if (sampled) {
      verifyRssSample(sample);
      successful++;
      peak = Math.max(peak ?? 0, sample.totalRssKb);
    }
  }
  assert.equal(interval.successful, successful);
  assert.equal(interval.missed, values.length - successful);
  assert.equal(interval.intervalPeakRssKb, peak, "inconsistent interval peak");
  assert.equal(interval.combinedSampledPeakRssKb, Math.max(peak ?? 0, endpointPeak), "inconsistent combined peak");
}

function verifyProcessTree(tree, timing, serialMs, withInterval) {
  const workers = timing.workers;
  const wallMs = timing.totalWallMs;
  exact(tree, ["samples", "sampledPeakRssKb", ...(withInterval ? ["interval"] : [])]);
  const phases = ["baseline", "blocked", "settled", "reopened"];
  assert.ok(Array.isArray(tree.samples) && tree.samples.length === phases.length, "process phases");
  let peak = 0;
  for (const [i, sample] of tree.samples.entries()) {
    exact(sample, ["phase", "workers", "descendants", "coreRssKb", "descendantRssKb", "totalRssKb", "walkUs", "attempts"]);
    assert.equal(sample.phase, phases[i]);
    assert.equal(sample.workers, workers);
    integer(sample.walkUs, "walkUs");
    verifyRssSample(sample);
    if (sample.phase === "blocked") {
      assert.ok(sample.descendants >= workers, "incomplete process tree at the approval barrier");
      assert.ok(serialMs + sample.walkUs / 1000 <= wallMs + 0.05, "process probe exceeds supervisor phase");
    }
    peak = Math.max(peak, sample.totalRssKb);
  }
  assert.equal(tree.sampledPeakRssKb, peak, "inconsistent process peak");
  if (withInterval) verifyInterval(tree.interval, tree.samples, peak, timing);
}

function verifyIdentity(context, source) {
  assert.ok([3, 4, 5, 6, 7, 8].includes(context.version), "unsupported measurement version");
  const paired = [4, 6, 8].includes(context.version);
  exact(context, [
    "version", "source", "run", "attempt", "job", "platform", "architecture", "cliSha256", "workerSha256", "suiteSha256",
    ...(paired ? ["pairing"] : []),
  ]);
  if (paired) {
    const pair = context.pairing;
    exact(pair, ["id", "bootTag", "tree", "protocolSha256", "startUs", "endUs"]);
    assert.match(pair.id, /^(?!0{32}$)[0-9a-f]{32}$/);
    assert.match(pair.bootTag, /^[0-9a-f]{64}$/);
    assert.match(pair.protocolSha256, /^[0-9a-f]{64}$/);
    assert.match(pair.tree, /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/);
    integer(pair.startUs, "sample start");
    integer(pair.endUs, "sample end");
    assert.ok(pair.endUs > pair.startUs, "nonpositive observation interval");
  }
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
  const { context, metrics } = integrationOutput(lines);
  verifyIdentity(context, source);
  assert.deepEqual(metrics.map((row) => row.workers), [1, 3, 5]);
  for (const row of metrics) {
    exact(row, [
      "workers", "driver", "provider", "peakSlots", "totalWallMs", "snapshotSamples", "cancelToCleanupMs",
      "shutdownMs", "leftoverWorktrees", "walPeakBytes", "rssKb", "baselineCoreRssKb", "sampledPeakCoreRssKb",
      "questionCohort", "disk", ...(context.version >= 5 ? ["processTree"] : []),
      ...distributions.flatMap((name) => [name + "Ms", name + "P50Ms", name + "P95Ms"]),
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
    // These two probes run sequentially inside the measured loop. Worker
    // lifetimes overlap, so only compare their individual maxima to the wall.
    const serialMs = [...row.dbSlotQueryMs, ...row.snapshotMs].reduce((sum, ms) => sum + ms, 0);
    assert.ok(serialMs <= row.totalWallMs, "probe time exceeds supervisor phase");
    assert.ok(row.startupToApprovalMs.at(-1) <= row.totalWallMs
      && row.approvalToSettleMs.at(-1) <= row.totalWallMs, "worker time exceeds supervisor phase");
    verifyQuestionCohort(row.questionCohort, row.workers);
    verifyDisk(row.disk, row.workers);
    if (context.version >= 5) verifyProcessTree(row.processTree, row, serialMs, context.version >= 7);
  }
  if (context.pairing) {
    // These phases run sequentially. Include a rounding allowance for totalWallMs.
    const elapsedMs = (context.pairing.endUs - context.pairing.startUs) / 1000;
    const floor = metrics.reduce((sum, row) => sum + row.totalWallMs - 0.05
      + row.cancelToCleanupMs + row.shutdownMs + row.questionCohort.wallMs
      + (row.processTree?.samples.reduce((ms, s) => ms + (s.phase === "blocked" ? 0 : s.walkUs / 1000), 0) ?? 0), 0);
    assert.ok(elapsedMs >= floor, "measurements exceed the paired interval");
    if (context.version >= 7) {
      const intervalsMs = metrics.reduce((sum, row) => sum +
        (row.processTree.interval.endUs - row.processTree.interval.startUs) / 1000, 0);
      assert.ok(elapsedMs >= intervalsMs, "interval samples exceed the paired interval");
      // The three complete baseline-to-reopened observation windows
      // are also sequential within the paired benchmark. Account for
      // every endpoint walk and gap, not just the interval thread lifetime.
      // Each relative window can overstate by <2us due to quantization,
      // and the paired clock may understate by <1us. Allow 8us across three.
      let windowsUs = 0;
      for (const row of metrics) {
        const offsets = row.processTree.interval.endpointOffsets;
        windowsUs += offsets.at(-1).endUs - offsets[0].startUs;
        assert.ok(Number.isSafeInteger(windowsUs), "unsafe complete observation windows");
      }
      assert.ok(windowsUs - (context.pairing.endUs - context.pairing.startUs) <= 8,
        "complete process observation windows exceed the paired interval");
    }
  }
  return { source, context, metrics };
}

export function verifyRunner(context, env, worker) {
  verifyIdentity(context, env.GITHUB_SHA);
  assert.equal(env.TAOMNI_PERF_PROCESS_TREE, context.version >= 5 ? "1" : undefined, "process probe differs from runner");
  assert.equal(env.TAOMNI_PERF_PROCESS_TREE_INTERVAL, context.version >= 7 ? "1" : undefined, "interval probe differs from runner");
  assert.equal(context.pairing?.id, env.TAOMNI_PERF_PAIR_ID, "pairing mode differs from the runner");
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
