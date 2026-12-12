import { strict as assert } from "node:assert";
import { test } from "node:test";
import {
  classifyJob,
  collectRunSummary,
  fetchAllJobs,
  formatMonitorSummary,
  apiJson,
  isTransientApiError,
  JOBS_PAGE_SIZE,
  summarizeRun,
  withApiRetries,
} from "./release-monitor.mjs";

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

function apiError(message, body = "Not Found") {
  const error = new Error(`Command failed: gh api\n${message}`);
  error.stderr = `${message}\n`;
  error.stdout = `{\n  "message": "${body}"\n}\n`;
  return error;
}

function noWait() {
  const delays = [];
  return { delays, wait: (ms) => delays.push(ms) };
}

test("transient GitHub API errors are recognised and retried", () => {
  assert.equal(isTransientApiError(apiError("gh: Server Error (HTTP 502)", "Server Error")), true);
  assert.equal(isTransientApiError(apiError("gh: Bad Gateway (HTTP 502)", "Server Error")), true);
  assert.equal(isTransientApiError(apiError("gh: API rate limit exceeded (HTTP 403)", "rate limit")), true);
  assert.equal(isTransientApiError(apiError("gh: Not Found (HTTP 404)")), false);

  const { delays, wait } = noWait();
  let calls = 0;
  const result = withApiRetries(
    () => {
      calls += 1;
      if (calls < 3) throw apiError("gh: Server Error (HTTP 502)", "Server Error");
      return "ok";
    },
    { wait, baseDelayMs: 10, warn: () => {} },
  );
  assert.equal(result, "ok");
  assert.equal(calls, 3);
  assert.deepEqual(delays, [10, 20]);
});

test("permanent GitHub API errors are not retried", () => {
  const { delays, wait } = noWait();
  let calls = 0;
  assert.throws(
    () =>
      withApiRetries(
        () => {
          calls += 1;
          throw apiError("gh: Not Found (HTTP 404)");
        },
        { wait, baseDelayMs: 10, warn: () => {} },
      ),
    /HTTP 404/,
  );
  assert.equal(calls, 1);
  assert.deepEqual(delays, []);
});

test("exhausted retries rethrow the last transient error", () => {
  const { delays, wait } = noWait();
  let calls = 0;
  assert.throws(
    () =>
      withApiRetries(
        () => {
          calls += 1;
          throw apiError("gh: Server Error (HTTP 502)", "Server Error");
        },
        { wait, baseDelayMs: 10, attempts: 4, warn: () => {} },
      ),
    /HTTP 502/,
  );
  assert.equal(calls, 4);
  assert.equal(delays.length, 3);
});

test("jobs are paged in 50-job slices so oversized responses cannot 502", () => {
  const requests = [];
  const jobs = Array.from({ length: 100 }, (_, index) => job({ id: index + 1, name: `job-${index + 1}` }));
  const api = (args) => {
    const url = args[1];
    requests.push(url);
    const page = Number(new URL(url, "https://api.github.com").searchParams.get("page"));
    return { total_count: jobs.length, jobs: jobs.slice((page - 1) * JOBS_PAGE_SIZE, page * JOBS_PAGE_SIZE) };
  };
  const collected = fetchAllJobs("engcapa/taomni", 48815982552, api);
  assert.equal(collected.length, 100);
  assert.equal(requests.length, 2);
  for (const url of requests) assert.match(url, new RegExp(`per_page=${JOBS_PAGE_SIZE}\\b`));
});

test("a transient jobs response is retried inside pagination instead of aborting the monitor", () => {
  const jobs = [job({ id: 7, name: "darwin", conclusion: "cancelled", runner_name: "", steps: [] })];
  const { delays, wait } = noWait();
  let attempts = 0;
  const runner = (args) => {
    const url = args[1];
    if (url.endsWith("/jobs?per_page=50&page=1")) {
      attempts += 1;
      if (attempts === 1) throw apiError("gh: Server Error (HTTP 502)", "Server Error");
      return JSON.stringify({ total_count: jobs.length, jobs });
    }
    if (url.includes("/check-runs/")) return JSON.stringify([{ message: "not acquired by Runner" }]);
    return JSON.stringify({ id: 48815982552, run_attempt: 2, status: "completed", conclusion: "failure" });
  };
  const request = (args) => apiJson(args, { runner, retry: { wait, baseDelayMs: 10, warn: () => {} } });
  const summary = collectRunSummary("engcapa/taomni", 48815982552, request);
  assert.equal(attempts, 2);
  assert.deepEqual(delays, [10]);
  assert.equal(summary.infrastructure.length, 1);
  assert.equal(summary.rerun, true);
});
