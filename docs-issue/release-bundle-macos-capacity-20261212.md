# Release Bundle blocked by macOS runner acquisition and monitor 502

## Evidence

- Failed release run: https://github.com/engcapa/taomni/actions/runs/48815982552
  (`Release Bundle`, `main`, `workflow_dispatch`, source
  `25a372a60cbd332e2d4f6957eda2e2524b2bb4fb`, attempt 2 of 2).
- Failed monitor run: https://github.com/engcapa/taomni/actions/runs/48847994664
  (`Release Monitor`, triggered by the attempt-2 failure above).
- Attempt 1 (98 jobs): 3 jobs were cancelled before any step ran —
  `package-modules (taoffice-excel) / Sign taoffice-excel (darwin-aarch64)`,
  `package-modules (taoffice-project) / Build unsigned taoffice-project (darwin-aarch64)`,
  `package-modules (taoffice-video) / Build unsigned taoffice-video (darwin-aarch64)`.
- Attempt 2 (101 jobs): 2 jobs were cancelled the same way —
  `package-modules (taoffice-video) / Build unsigned taoffice-video (darwin-aarch64)`,
  `package-modules (taoffice-project) / Sign taoffice-project (darwin-aarch64)`.
- Every one of those jobs carries the annotation
  `The job was not acquired by Runner of type hosted even after multiple attempts`
  plus `Due to capacity constraints, jobs targeting macOS arm64 runners may
  experience longer queue times.` Their `steps` array is empty and
  `runner_name` is `''`, so no build command ever ran and no log exists.
- No job in either attempt concluded `failure`; the run conclusion is
  `failure` because cancelled jobs fail the run.
- Sweeping the attempt timelines shows the release itself saturated the
  account's macOS budget: 5 macOS jobs were running at 2026-12-11T17:18:53Z
  (attempt 1) while 4 module instances were admitted at once
  (`package-modules.max-parallel: 4`). Modules registered up to nine macOS
  jobs per attempt, so the surplus waited out the hosted-runner acquisition
  window and was cancelled. Queue waits in that attempt reached 60.4 minutes.
- `finalize-updater-manifest` (publish) requires
  `needs.package-modules.result == 'success'`, so v0.6.5 was never published;
  the newest release is still `Taomni v0.6.4`.
- Concurrent unrelated runs (e2e, DB Live MySQL, QA UI Auto Platforms) were
  also present, which is why the account-wide macOS budget cannot be assumed
  to be exclusively owned by a release.
- The monitor that exists to rerun infrastructure-only failures (attempt 1 was
  correctly classified as `infraOnly` and produced attempt 2) died on the
  attempt-2 classification:
  `gh: Server Error (HTTP 502)` from
  `repos/engcapa/taomni/actions/runs/48815982552/jobs?per_page=100&page=1`.
  The request was reproduced six times in a row from a local client: the same
  endpoint returns HTTP 200 with `per_page=50` and HTTP 502 with `per_page=100`
  for this 101-job run. `scripts/release-monitor.mjs` had no retry, so one
  transient response aborted the monitor, `release-monitor.json` was never
  written, and no attempt 3 was requested.

## Change

- `scripts/release-monitor.mjs` now issues every GitHub API call through
  `withApiRetries`: transient errors (HTTP 429, any HTTP 5xx, `Server Error`,
  rate limiting, timeouts, `ECONNRESET`/`EAI_AGAIN`/socket hang-up) retry up to
  6 times with exponential backoff (2s, 4s, 8s, 16s, 30s cap) and log each
  retry. Non-transient errors such as HTTP 404 still fail immediately.
- Job listing pages in 50-job slices (`JOBS_PAGE_SIZE`) instead of 100, which
  is what makes the oversized-response 502 unreachable for large runs.
  Pagination stops on a short page, on `total_count`, or on an empty page, so a
  wrong or missing `total_count` cannot loop forever.
- `apiJson(args, { runner, retry })` makes the retrying request injectable, so
  the retry and pagination paths are covered by unit tests rather than a live
  GitHub call.
- `.github/workflows/release.yml` admits at most two joint-release modules at
  once (`package-modules.max-parallel: 4 -> 2`). A module contributes at most
  two macOS jobs at a time (`sign` needs the complete `build` matrix), so two
  modules plus the core `Bundle (macOS)` job register five macOS jobs, which is
  the account budget. The previous value registered nine and starved its own
  tail.
- `.github/workflows/release-monitor.yml` runs
  `node --test scripts/release-monitor.test.mjs` before classifying, so the
  monitor cannot regress silently.
- `scripts/release-workflow.test.mjs` asserts the new admission cap.

## Validation

- `node --test scripts/release-monitor.test.mjs` — 11 pass, including
  "transient GitHub API errors are recognised and retried", "permanent GitHub
  API errors are not retried", "exhausted retries rethrow the last transient
  error", "jobs are paged in 50-job slices so oversized responses cannot 502",
  "a transient jobs response is retried inside pagination instead of aborting
  the monitor".
- `node --test scripts/release-workflow.test.mjs scripts/release-modules-workflow.test.mjs`
  passes on Linux CI semantics. Locally on Windows the pre-existing
  `macOS module signing verifies the pinned host identity and records the
  assessment` test fails identically before and after this change (it shells
  out to the macOS signing helper); it is unrelated.
- `node --test scripts/resolve-release-build.test.mjs scripts/verify-release-candidate.test.mjs scripts/compose-updater-manifest.test.mjs`
  — 32 pass.
- `node scripts/source-file-size.mjs` — passes.
- Live replay of the fixed monitor against the failed run from a local client:
  it now classifies attempt 2 as `Infra-only failure: true` with the two
  cancelled macOS jobs as infrastructure and reports `rerun --failed: true`
  instead of dying on HTTP 502.

## Remaining risk

macOS arm64 capacity on the GitHub Free plan remains best-effort, and other
workflows share the same five slots. The release is now bounded to the budget
and infra-only failures are rerun again, but a sustained capacity outage can
still exhaust the monitor's three attempts. Raising the admission cap or the
attempt cap is only safe with a larger macOS budget.
