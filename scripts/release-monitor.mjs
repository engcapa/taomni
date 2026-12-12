import { execFileSync } from "node:child_process";
import { appendFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";

export const INFRA_PATTERNS = [
  /not acquired by Runner/i,
  /lost communication/i,
  /shutdown signal/i,
  /runner.*(shutdown|offline|disconnected)/i,
  /capacity constraints/i,
];

export const TIMEOUT_PATTERNS = [
  /exceeded the maximum execution time/i,
  /job timed out/i,
  /process.*timeout/i,
];

// GitHub returns 5xx/429 for transient conditions (and 502 for very large job
// payloads, which is why the run below is paged in 50-job slices). A single
// transient response used to abort the monitor before it reran an
// infrastructure-only failure, so every request is retried.
export const TRANSIENT_API_PATTERNS = [
  /HTTP (?:429|5\d\d)\b/i,
  /Server Error/i,
  /rate limit/i,
  /timed out/i,
  /\b(?:ETIMEDOUT|ECONNRESET|ECONNREFUSED|EAI_AGAIN|EPIPE|ENOTFOUND)\b/,
  /socket hang up/i,
  /Bad Gateway|Service Unavailable|Gateway Timeout/i,
];

export const JOBS_PAGE_SIZE = 50;
export const MAX_API_ATTEMPTS = 6;
const BASE_RETRY_DELAY_MS = 2_000;
const MAX_RETRY_DELAY_MS = 30_000;

function annotationText(annotations) {
  return annotations.map((a) => `${a.title ?? ""} ${a.message ?? ""}`).join("\n");
}

export function classifyJob(job, annotations = []) {
  const conclusion = job.conclusion ?? null;
  if (job.status !== "completed" && conclusion === null) return "pending";
  if (conclusion === "success") return "success";
  if (conclusion === "skipped") return "skipped";
  if (conclusion === "neutral") return "skipped";

  const text = annotationText(annotations);
  if (TIMEOUT_PATTERNS.some((pattern) => pattern.test(text))) return "timeout";
  if (INFRA_PATTERNS.some((pattern) => pattern.test(text))) return "infrastructure";

  const stepCount = Array.isArray(job.steps) ? job.steps.length : 0;
  if (conclusion === "cancelled" && (!job.runner_name || stepCount === 0)) {
    // Never acquired a hosted runner: no steps ran, no logs exist.
    return "infrastructure";
  }
  if (conclusion === "cancelled") return "cancelled";
  return "failure";
}

function queueMinutes(job) {
  if (!job.created_at || !job.started_at) return null;
  const waitMs = new Date(job.started_at).getTime() - new Date(job.created_at).getTime();
  if (!Number.isFinite(waitMs) || waitMs < 0) return null;
  return Math.round((waitMs / 60000) * 10) / 10;
}

export function summarizeRun(run, jobs, annotationsByJobId = new Map()) {
  const buckets = { success: [], skipped: [], infrastructure: [], timeout: [], cancelled: [], failure: [], pending: [] };
  const queueWaits = [];
  for (const job of jobs) {
    const category = classifyJob(job, annotationsByJobId.get(job.id) ?? []);
    buckets[category].push({ id: job.id, name: job.name, conclusion: job.conclusion ?? null, runner: job.runner_name ?? null });
    const wait = queueMinutes(job);
    if (wait !== null) queueWaits.push({ name: job.name, queueMinutes: wait });
  }
  const nonOk = [...buckets.infrastructure, ...buckets.timeout, ...buckets.cancelled, ...buckets.failure];
  const attempt = run.run_attempt ?? 1;
  const maxAttempts = 3;
  const summary = {
    runId: run.id,
    attempt,
    maxAttempts,
    status: run.status,
    conclusion: run.conclusion ?? null,
    total: jobs.length,
    success: buckets.success.length,
    skipped: buckets.skipped.length,
    pending: buckets.pending.length,
    infrastructure: buckets.infrastructure,
    timeout: buckets.timeout,
    cancelled: buckets.cancelled,
    failure: buckets.failure,
    queueWaits: queueWaits.sort((a, b) => b.queueMinutes - a.queueMinutes),
    infraOnly: nonOk.length > 0 && buckets.infrastructure.length === nonOk.length,
    rerun: false,
  };
  summary.rerun = summary.infraOnly && attempt < maxAttempts;
  return summary;
}

export function formatMonitorSummary(summary) {
  const names = (list) => (list.length ? list.map((j) => `\`${j.name}\``).join(", ") : "none");
  const lines = [
    `## Release run monitor — run ${summary.runId} (attempt ${summary.attempt})`,
    "",
    `- Status: ${summary.status} / ${summary.conclusion ?? "in progress"}`,
    `- Jobs: ${summary.total} total, ${summary.success} success, ${summary.skipped} skipped, ${summary.pending} pending`,
    `- Infrastructure failures (${summary.infrastructure.length}): ${names(summary.infrastructure)}`,
    `- Timeouts (${summary.timeout.length}): ${names(summary.timeout)}`,
    `- Cancelled (${summary.cancelled.length}): ${names(summary.cancelled)}`,
    `- Real failures (${summary.failure.length}): ${names(summary.failure)}`,
    `- Longest queue waits: ${summary.queueWaits.slice(0, 5).map((q) => `\`${q.name}\` ${q.queueMinutes}m`).join(", ") || "n/a"}`,
    `- Infra-only failure: ${summary.infraOnly}; rerun --failed: ${summary.rerun}`,
    "",
  ];
  return lines.join("\n");
}

function sleepSync(milliseconds) {
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, milliseconds);
}

function errorText(error) {
  if (!error) return "";
  const parts = [error.message];
  for (const field of ["stderr", "stdout"]) {
    const value = error[field];
    if (typeof value === "string") parts.push(value);
    else if (Buffer.isBuffer(value)) parts.push(value.toString("utf8"));
    else if (value) parts.push(String(value));
  }
  return parts.filter(Boolean).join("\n");
}

export function isTransientApiError(error) {
  const text = errorText(error);
  return TRANSIENT_API_PATTERNS.some((pattern) => pattern.test(text));
}

export function withApiRetries(operation, options = {}) {
  const attempts = options.attempts ?? MAX_API_ATTEMPTS;
  const baseDelayMs = options.baseDelayMs ?? BASE_RETRY_DELAY_MS;
  const maxDelayMs = options.maxDelayMs ?? MAX_RETRY_DELAY_MS;
  const wait = options.wait ?? sleepSync;
  const warn = options.warn ?? ((message) => console.error(message));
  for (let attempt = 1; ; attempt += 1) {
    try {
      return operation(attempt);
    } catch (error) {
      if (!isTransientApiError(error) || attempt >= attempts) throw error;
      const delayMs = Math.min(baseDelayMs * 2 ** (attempt - 1), maxDelayMs);
      const firstLine = errorText(error).split("\n").find((line) => line.trim()) ?? "";
      warn(`GitHub API attempt ${attempt}/${attempts} failed (${firstLine.trim()}); retrying in ${delayMs}ms.`);
      wait(delayMs);
    }
  }
}

export function gh(args) {
  return withApiRetries(() =>
    execFileSync("gh", args, { encoding: "utf8", maxBuffer: 64 * 1024 * 1024, stdio: ["ignore", "pipe", "pipe"] }),
  );
}

/**
 * One retrying JSON API request. `runner` and `retry` are injectable so the
 * retry path itself is covered by unit tests instead of a live GitHub call.
 */
export function apiJson(args, { runner = (argv) => gh(argv), retry = {} } = {}) {
  return withApiRetries(() => JSON.parse(runner(args)), retry);
}

export const ghJson = (args) => apiJson(args);

export function fetchAllJobs(repo, runId, api = ghJson) {
  const jobs = [];
  let page = 1;
  for (;;) {
    const raw = api(["api", `repos/${repo}/actions/runs/${runId}/jobs?per_page=${JOBS_PAGE_SIZE}&page=${page}`]);
    const list = Array.isArray(raw?.jobs) ? raw.jobs : [];
    if (!list.length) break;
    jobs.push(...list);
    const total = Number(raw?.total_count);
    if (list.length < JOBS_PAGE_SIZE) break;
    if (Number.isFinite(total) && total > 0 && jobs.length >= total) break;
    page += 1;
  }
  return jobs;
}

export function fetchAnnotations(repo, checkRunId, api = ghJson) {
  const annotations = [];
  let page = 1;
  for (;;) {
    const raw = api(["api", `repos/${repo}/check-runs/${checkRunId}/annotations?per_page=100&page=${page}`]);
    const list = Array.isArray(raw) ? raw : [];
    annotations.push(...list);
    if (list.length < 100) break;
    page += 1;
  }
  return annotations;
}

export function collectRunSummary(repo, runId, api = ghJson) {
  const run = api(["api", `repos/${repo}/actions/runs/${runId}`]);
  const jobs = fetchAllJobs(repo, runId, api);
  const annotationsByJobId = new Map();
  for (const job of jobs) {
    if (job.conclusion === "success" || job.conclusion === "skipped" || job.conclusion === "neutral") continue;
    try {
      annotationsByJobId.set(job.id, fetchAnnotations(repo, job.id, api));
    } catch {
      annotationsByJobId.set(job.id, []);
    }
  }
  return summarizeRun(run, jobs, annotationsByJobId);
}

function parseCliArgs(argv) {
  const opts = { runId: "", repo: "", rerun: false, jsonOut: "" };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--run-id") opts.runId = argv[++i] ?? "";
    else if (arg === "--repo") opts.repo = argv[++i] ?? "";
    else if (arg === "--rerun-if-infra") opts.rerun = true;
    else if (arg === "--json-out") opts.jsonOut = argv[++i] ?? "";
    else throw new Error(`Unknown argument: ${arg}`);
  }
  return opts;
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  const opts = parseCliArgs(process.argv.slice(2));
  const runId = opts.runId || process.env.RUN_ID || "";
  if (!runId) throw new Error("--run-id (or RUN_ID env) is required");
  const repo =
    opts.repo ||
    process.env.GH_REPO ||
    process.env.GITHUB_REPOSITORY ||
    gh(["repo", "view", "--json", "nameWithOwner", "--jq", ".nameWithOwner"]).trim();
  const summary = collectRunSummary(repo, runId);
  const markdown = formatMonitorSummary(summary);
  console.log(markdown);
  if (opts.jsonOut) writeFileSync(opts.jsonOut, `${JSON.stringify(summary, null, 2)}\n`, "utf8");
  if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, `${markdown}\n`, "utf8");
  if (process.env.GITHUB_OUTPUT) {
    appendFileSync(
      process.env.GITHUB_OUTPUT,
      `infra_only=${summary.infraOnly}\nrerun=${summary.rerun}\nattempt=${summary.attempt}\n`,
      "utf8",
    );
  }
  if (opts.rerun && summary.rerun) {
    console.log(`All failures are infrastructure-classified; rerunning failed jobs of run ${runId} (attempt ${summary.attempt}).`);
    gh(["run", "rerun", String(runId), "--failed"]);
  }
}
