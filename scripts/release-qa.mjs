import { execFileSync } from "node:child_process";
import { appendFileSync, mkdtempSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { pathToFileURL } from "node:url";

const workflow = "qa-ui-auto-platforms.yml";
const smoke = ["TC-001", "TC-NATIVE-CORE-001"];
const performanceCase = "TC-RDPS-PERF-01-performance-budget";

export function qaRequests({ mode = "none", head, roster, blocking = false }) {
  if (mode === "none") {
    if (blocking) throw new Error("Choose a qa_mode before enabling qa_blocking");
    return [];
  }
  if (!/^[0-9a-f]{40}$/.test(head)) throw new Error("Release QA requires a frozen source SHA");
  const common = { scope: "selected", head, modes: "browser,native", native_release: true };
  if (mode === "smoke") {
    return [{ ...common, platforms: "linux", exact_cases: true, case_ids: smoke.join(",") }];
  }
  const regression = { ...common, platforms: "linux,windows,macos", tags: "crash-regression" };
  if (mode === "crash") return [{ ...regression, exact_cases: true }];
  if (mode !== "full") throw new Error("Unknown release qa_mode");
  if (!/^[1-9][0-9]*$/.test(roster ?? "")) {
    throw new Error("Full QA needs a same-source signed roster. Supply first_release_run or a candidate with the legacy roster.");
  }
  return [
    { ...regression, module_profile: "core-only" },
    { ...regression, module_profile: "full", first_release_run: roster,
      case_ids: performanceCase, modular_rdp_p95: true },
  ];
}

export function checkEvidence(request, run, plan, summary) {
  for (const record of [plan, summary]) {
    if (record.head !== request.head || record.run_id !== String(run.id) ||
        record.attempt !== String(run.run_attempt)) throw new Error("QA evidence source, run or attempt differs");
  }
  if (summary.report_ok !== true || summary.passed !== true || summary.failures.length ||
      summary.infrastructure_errors.length) throw new Error("Incomplete QA evidence or failed cases");
  if (!plan.native_release || plan.scope !== request.scope ||
      (plan.module_profile?.name ?? "") !== (request.module_profile ?? "") ||
      (plan.module_profile?.release_run ?? "") !== (request.first_release_run ?? "") ||
      Boolean(plan.modular_rdp_p95) !== Boolean(request.modular_rdp_p95)) {
    throw new Error("QA profile differs from the release request");
  }
  // Public website cases require a separate, explicit manual authorization.
  if (plan.gaps.some(gap => !["TC-BV2-PUBLIC-002", "TC-BV2-PUBLIC-003"].includes(gap.case))) {
    throw new Error("Unexpected QA capability gap");
  }
  const byId = new Map(summary.entries.map(entry => [entry.id, entry]));
  if (!plan.entries.length || plan.entries.length !== byId.size) throw new Error("Missing QA shards");
  for (const entry of plan.entries) {
    const result = byId.get(entry.id);
    if (!result || result.errors.length || result.selected !== entry.selected_ids.length ||
        result.counts.passed !== result.selected || result.counts.failed || result.counts.skipped) {
      throw new Error("Missing or unsuccessful QA shard " + entry.id);
    }
  }
  for (const platform of request.platforms.split(",")) {
    for (const mode of request.modes.split(",")) {
      const ids = plan.entries.filter(e => e.platform_key === platform && e.mode === mode).flatMap(e => e.selected_ids);
      if (!ids.length || (request.case_ids === smoke.join(",") && !ids.includes(smoke[mode === "browser" ? 0 : 1])) ||
          (request.modular_rdp_p95 && mode === "native" && !ids.includes(performanceCase))) {
        throw new Error("Missing requested coverage for " + platform + "/" + mode);
      }
    }
  }
}

function gh(args, input) {
  return execFileSync("gh", args, { encoding: "utf8", input, timeout: 90000, stdio: ["pipe", "pipe", "inherit"] });
}

function github(repo) {
  const api = path => "repos/" + repo + "/actions/" + path;
  return {
    dispatch(ref, inputs) {
      // Bind the response directly. A concurrent dispatch on the same ref can have the same SHA.
      const body = JSON.stringify({ ref, inputs, return_run_details: true });
      const result = JSON.parse(gh(["api", api("workflows/" + workflow + "/dispatches"), "--input", "-"], body));
      if (!Number.isSafeInteger(result.workflow_run_id) || result.workflow_run_id < 1) {
        throw new Error("GitHub did not return the dispatched QA run ID");
      }
      return result.workflow_run_id;
    },
    read(id) {
      return JSON.parse(gh(["api", api("runs/" + id)]));
    },
    evidence(id) {
      const dir = mkdtempSync(join(tmpdir(), "release-qa-"));
      try {
        gh(["run", "download", String(id), "--repo", repo, "--pattern", "qa-summary-*", "--dir", dir]);
        const files = readdirSync(dir, { recursive: true });
        const load = name => {
          const matches = files.filter(file => file.split("/").at(-1) === name);
          if (matches.length !== 1) throw new Error("Expected one " + name);
          return JSON.parse(readFileSync(join(dir, matches[0]), "utf8"));
        };
        return [load("selection.json"), load("ci-summary.json")];
      } finally {
        rmSync(dir, { recursive: true, force: true });
      }
    },
  };
}

export async function runQA(options, client = github(options.repo), wait = delay, log = console.log) {
  const runs = qaRequests(options).map(request => {
    const id = client.dispatch(options.ref, request);
    log("QA " + (request.module_profile || options.mode) + " https://github.com/" + options.repo + "/actions/runs/" + id);
    return { id, request };
  });
  if (!options.blocking) return;
  // Both profiles are already running. Poll serially so a failed gate leaves no timer behind.
  for (const { id, request } of runs) {
    for (;;) {
      const run = client.read(id);
      if (run.id !== id || run.path !== ".github/workflows/" + workflow || run.event !== "workflow_dispatch") {
        throw new Error("Unexpected QA workflow run");
      }
      if (run.status === "completed") {
        if (run.conclusion !== "success") throw new Error("QA run " + id + " ended with " + run.conclusion);
        checkEvidence(request, run, ...client.evidence(id));
        log("QA run " + id + " passed with complete execution evidence.");
        break;
      }
      await wait(30000);
    }
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  const env = process.env;
  const options = { repo: env.GITHUB_REPOSITORY, ref: env.GITHUB_REF_NAME, mode: env.QA_MODE,
    blocking: env.QA_BLOCKING === "true", head: env.QA_SOURCE || env.GITHUB_SHA, roster: env.QA_ROSTER };
  await runQA(options, undefined, undefined, line => {
    console.log(line);
    if (env.GITHUB_STEP_SUMMARY) appendFileSync(env.GITHUB_STEP_SUMMARY, line + "\n\n");
  });
}
