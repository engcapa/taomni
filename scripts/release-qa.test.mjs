import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { checkEvidence, qaRequests, runQA } from "./release-qa.mjs";

const head = "a".repeat(40);
const options = { head, ref: "release-test", repo: "org/repo", roster: "123", mode: "smoke" };
const path = ".github/workflows/qa-ui-auto-platforms.yml";
const run = { id: 15, status: "completed", conclusion: "success", run_attempt: 1, path, event: "workflow_dispatch" };
const [smoke] = qaRequests(options);

function evidence(id, request) {
  const identity = { head, run_id: String(id), attempt: "1" };
  const entries = request.platforms.split(",").flatMap(platform_key => ["browser", "native"].map(mode => ({
    id: platform_key + "-" + mode, platform_key, mode,
    selected_ids: [mode === "browser" ? "TC-001" : request.modular_rdp_p95 ? request.case_ids : "TC-NATIVE-CORE-001"],
  })));
  const plan = { ...identity, scope: "selected", native_release: true, gaps: [], entries,
    modular_rdp_p95: request.modular_rdp_p95 || false, module_profile: request.module_profile && {
      name: request.module_profile, release_run: request.first_release_run || "",
    } };
  const summary = { ...identity, passed: true, report_ok: true, failures: [], infrastructure_errors: [],
    entries: entries.map(({ id }) => ({ id, selected: 1, counts: { passed: 1 }, errors: [] })) };
  return [plan, summary];
}

test("tag pushes and default builds make no QA calls", async () => {
  await runQA({}, {});
  await runQA({ mode: "none" }, {});
  assert.throws(() => qaRequests({ mode: "none", blocking: true }), /qa_mode/);
  assert.throws(() => qaRequests({ ...options, mode: "other" }), /Unknown/);
  assert.throws(() => qaRequests({ ...options, head: "main" }), /SHA/);
});

test("smoke limits the run to core browser and native checks", () => {
  assert.deepEqual(smoke, { head, scope: "selected", platforms: "linux", modes: "browser,native",
    native_release: true, exact_cases: true, case_ids: "TC-001,TC-NATIVE-CORE-001" });
});

test("crash requests only crash-tagged cases and never authorizes public cases", () => {
  const [crash] = qaRequests({ ...options, mode: "crash" });
  assert.equal(crash.tags, "crash-regression");
  assert.equal(crash.exact_cases, true);
  assert.equal(crash.case_ids, undefined);
  assert.equal(crash.platforms, "linux,windows,macos");
  assert.equal(crash.modes, "browser,native");
});

test("full QA binds the roster, profile and performance to one source", () => {
  const full = { ...options, mode: "full" };
  for (const roster of ["", "0", null, "123,456"]) {
    assert.throws(() => qaRequests({ ...full, roster }), /roster/);
  }
  const [core, all] = qaRequests(full);
  assert.equal(core.module_profile, "core-only");
  assert.equal(core.first_release_run, undefined);
  assert.equal(core.case_ids, undefined);
  assert.equal(all.module_profile, "full");
  assert.equal(all.first_release_run, "123");
  assert.equal(all.case_ids, "TC-RDPS-PERF-01-performance-budget");
  assert.equal(all.modular_rdp_p95, true);
  for (const request of [core, all]) {
    assert.equal(request.head, head);
    assert.equal(request.exact_cases, undefined);
    assert.equal(request.tags, "crash-regression");
    assert.equal(request.native_release, true);
  }
});

test("non-blocking dispatch returns without reading status or artifacts", async () => {
  const calls = [];
  await runQA({ ...options, mode: "full" }, {
    dispatch(ref, inputs) { calls.push([ref, inputs]); return calls.length; },
  }, undefined, () => {});
  assert.deepEqual(calls, qaRequests({ ...options, mode: "full" }).map(request => [options.ref, request]));
});

test("blocking dispatch tracks both actual IDs through completion", async () => {
  const requests = new Map();
  const reads = [];
  let waits = 0;
  await runQA({ ...options, mode: "full", blocking: true }, {
    dispatch(ref, inputs) {
      const id = 15 + requests.size;
      requests.set(id, inputs);
      return id;
    },
    read(id) {
      assert.equal(requests.size, 2);
      reads.push(id);
      return { ...run, id, status: reads.length === 1 ? "queued" : "completed" };
    },
    evidence(id) { return evidence(id, requests.get(id)); },
  }, async () => { waits++; }, () => {});
  assert.deepEqual(reads, [15, 15, 16]);
  assert.equal(waits, 1);
});

test("cancelled runs and mismatched producers block publication", async () => {
  for (const override of [{ conclusion: "cancelled" }, { id: 16 }, { path: "wrong" }]) {
    await assert.rejects(runQA({ ...options, blocking: true }, {
      dispatch: () => run.id, read: () => ({ ...run, ...override }),
    }, undefined, () => {}), /cancelled|Unexpected/);
  }
});

test("a green workflow cannot substitute for successful matching case evidence", () => {
  for (const mutate of [
    (p, s) => { s.passed = false; }, (p, s) => { s.report_ok = false; },
    p => { p.head = "b".repeat(40); }, (p, s) => { s.run_id = "99"; },
    p => { p.attempt = "2"; }, p => { p.native_release = false; },
    p => { p.gaps.push({ case: "TC-001" }); }, (p, s) => { s.entries.pop(); },
    (p, s) => { s.entries[0].counts.skipped = 1; }, p => { p.entries[1].selected_ids = ["TC-OTHER"]; },
    (p, s) => { s.entries[0].errors.push("invalid runner receipt"); },
  ]) {
    const pair = evidence(run.id, smoke);
    mutate(...pair);
    assert.throws(() => checkEvidence(smoke, run, ...pair));
  }
  const [, full] = qaRequests({ ...options, mode: "full" });
  const pair = evidence(run.id, full);
  pair[0].module_profile.release_run = "456";
  assert.throws(() => checkEvidence(full, run, ...pair), /profile/);
});

test("defaults skip QA and the optional gate applies to fresh builds and promotions", () => {
  const yaml = readFileSync(new URL("../.github/workflows/release.yml", import.meta.url), "utf8");
  assert.match(yaml, /qa_mode:[^]*?options: \[none, smoke, crash, full\]\s+default: none/);
  assert.match(yaml, /qa_blocking:[^]*?type: boolean\s+default: false/);
  const [before, finalizer] = yaml.split("  finalize-updater-manifest:\n");
  assert.match(before, /github.event_name == 'workflow_dispatch'\s+&& inputs.qa_mode != 'none'/);
  assert.match(before, /QA_SOURCE: .*inputs.candidate_source \|\| github.sha/);
  assert.match(before, /QA_ROSTER: .*inputs.first_release_run \|\| inputs.candidate_run .*verify-candidate-roster/);
  assert.match(finalizer, /\(!inputs.qa_blocking \|\| needs.release-qa.result == 'success'\) &&\s+\(needs.plan.outputs.candidate_run != '' \|\|/);
  const selection = readFileSync(new URL("../.github/workflows/qa-ui-auto-platforms.yml", import.meta.url), "utf8");
  assert.match(selection, /inputs.case_ids == '' && inputs.tags == 'crash-regression' && inputs.module_profile == 'default'/);
});
