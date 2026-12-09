import { strict as assert } from "node:assert";
import { test } from "node:test";
import { classifyJob, formatMonitorSummary, summarizeRun } from "./release-monitor.mjs";

const run = { id: 48091001379, run_attempt: 1, status: "completed", conclusion: "failure" };

function job(overrides = {}) {
  return {
    id: 1,
    name: "build",
    status: "completed",
    conclusion: "success",
    runner_name: "runner-1",
    steps: [{ name: "step" }],
    created_at: "2026-12-08T15:00:00Z",
    started_at: "2026-12-08T15:02:00Z",
    completed_at: "2026-12-08T15:10:00Z",
    ...overrides,
  };
}

test("capacity-cancelled macOS job (no runner, no steps) is infrastructure", () => {
  const annotations = new Map([
    [
      7,
      [
        { annotation_level: "failure", title: "", message: "The job was not acquired by Runner of type hosted even after multiple attempts" },
        { annotation_level: "notice", title: "", message: "Due to capacity constraints, jobs targeting macOS arm64 runners may experience longer queue times." },
      ],
    ],
  ]);
  const jobs = [
    job({ id: 1 }),
    job({
      id: 7,
      name: "package-modules (mail) / Build unsigned mail (darwin-x86_64)",
      conclusion: "cancelled",
      runner_name: "",
      steps: [],
      created_at: "2026-12-08T15:25:00Z",
      started_at: "2026-12-08T15:25:21Z",
      completed_at: "2026-12-08T17:30:18Z",
    }),
  ];
  assert.equal(classifyJob(jobs[1], annotations.get(7)), "infrastructure");
  const summary = summarizeRun(run, jobs, annotations);
  assert.equal(summary.infraOnly, true);
  assert.equal(summary.rerun, true);
  assert.equal(summary.infrastructure.length, 1);
  assert.match(formatMonitorSummary(summary), /Infra-only failure: true; rerun --failed: true/);
});

test("a real compile failure blocks infra-only rerun", () => {
  const jobs = [
    job({ id: 1 }),
    job({ id: 2, name: "Bundle (windows-latest)", conclusion: "failure" }),
    job({ id: 3, name: "darwin", conclusion: "cancelled", runner_name: "", steps: [] }),
  ];
  const summary = summarizeRun(run, jobs, new Map([[3, [{ message: "not acquired by Runner" }]]]));
  assert.equal(summary.infraOnly, false);
  assert.equal(summary.rerun, false);
  assert.equal(summary.failure.length, 1);
});

test("timeout annotation is classified separately and blocks rerun", () => {
  const timedOut = job({ id: 9, name: "full-matrix (windows-latest, 2)", conclusion: "failure" });
  const annotations = new Map([[9, [{ message: "The job has exceeded the maximum execution time of 60 minutes" }]]]);
  assert.equal(classifyJob(timedOut, annotations.get(9)), "timeout");
  const summary = summarizeRun(run, [timedOut], annotations);
  assert.equal(summary.rerun, false);
});

test("user-cancelled job with executed steps is not infrastructure", () => {
  const cancelled = job({ id: 5, conclusion: "cancelled" });
  assert.equal(classifyJob(cancelled, []), "cancelled");
});

test("rerun stops at the attempt cap", () => {
  const summary = summarizeRun(
    { ...run, run_attempt: 3 },
    [job({ id: 7, conclusion: "cancelled", runner_name: "", steps: [] })],
    new Map(),
  );
  assert.equal(summary.infraOnly, true);
  assert.equal(summary.rerun, false);
});

test("queue waits are computed from created_at to started_at", () => {
  const summary = summarizeRun(run, [job({ created_at: "2026-12-08T15:00:00Z", started_at: "2026-12-08T15:17:30Z" })], new Map());
  assert.equal(summary.queueWaits[0].queueMinutes, 17.5);
});
