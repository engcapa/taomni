# Hosted QA UI automation

`.github/workflows/qa-ui-auto-platforms.yml` is independent of the existing E2E,
native and release workflows. It runs on `workflow_dispatch` (manual or opt-in release QA) and the
scheduled nightly (`schedule`); pull-request and push triggers are disabled so
product PRs no longer execute hosted QA. Manual `scope=selected` runs include the
[crash regression suite](crash-regressions.md) and the ui-contract tag unless
`exact_cases=true` selects explicit IDs without features or tags, or the crash tag alone on the default profile. The workflow
requires complete execution evidence (`report_ok`). Case failures and recorded
skips remain in the strict result (`passed`). Default runners are Ubuntu 24.04 x64, Windows 2025 x64
and macOS 15 ARM64. Each can run browser and native cases. Linux native supports
the optional desktop profiles below; release builds and packaging are unchanged.

macOS audio provisioning installs the BlackHole HAL loopback device without a
controller application. Background Music's system microphone consent sheet
survived controller shutdown in run 37528790204 and covered screenshot fixtures.
The audio playback case verifies the real loopback with the same installed device.

## Local plugin QA

Use the [local plugin procedure](../../.agents/skills/qa-ui-auto/references/local-plugin-qa.md)
for any module. It covers unsigned staging, local-only signatures, paired QA
Core builds and verification through the real offline installer. Keep all
outputs outside production inputs and signed workflow artifact discovery.
Production signing and publishing are exclusive to the GitHub release workflows.

## Optional release QA

**Release Bundle** has two independent controls. Leave `qa_mode=none` and `qa_blocking=false` for a normal release without UI case execution. Tag pushes also use these defaults. Candidate signature, installer, architecture and catalog checks still run. Development and nightly coverage are unchanged.

| Mode | Hosted execution |
|---|---|
| `none` | No QA UI Auto dispatch |
| `smoke` | Linux browser shell (`TC-001`) and native release startup with WebAssembly and PTY output (`TC-NATIVE-CORE-001`). The wider Platforms `scope=smoke` remains available independently. |
| `crash` | Crash regressions and dependencies on Linux, Windows and macOS, browser and native. Uses the default profile and exact crash tag. |
| `full` | Two runs on the same source, `core-only` and `full`, with crash regressions and UI contracts. The full profile adds the RDP performance budget at 130 ms. |

Choose QA on the dispatch where you need it. For a release gate, choose it on **promotion**. A previous build's settings do not carry over. QA checks out `candidate_source` when supplied and otherwise the Release Bundle commit. For full QA, `first_release_run` may identify a separate same-source Release Bundle with a signed legacy roster. Otherwise the candidate run or the current untagged roster-producing build supplies it. For a direct tagged build, supply a previous roster run.

By default the release job records links and proceeds without waiting for the selected cases. With `qa_blocking=true`, choose a mode other than `none`. Publication then requires successful workflow runs, matching source and attempt, complete reports and passing selected cases. Missing results, skipped cases, timeouts and unexpected capability gaps block publication. The two public website cases remain outside release QA and require separate explicit authorization. Check each run's summary and original receipts when reviewing failures.

## Trigger and select

After **each** new manual dispatch, inspect the queued, pending and running
workflows you started for the current task. Record the new run ID and compare
the ref, source, build profile, runner, case IDs and authorization group against
the previous runs. Cancel your obsolete and duplicate runs with
`gh run cancel RUN_ID`, then recheck the queue until each cancellation is
confirmed. Retain completed evidence, independent coverage and other people's
runs. A single workflow can own several matrix jobs. Check the entire matrix
before cancelling it. Record run IDs and the reason for each cancellation in
the QA handoff.

For the first modular upgrade, run Release Bundle without a tag, with all
platforms and the modules in `src-tauri/plugins/legacy-upgrade.json`. It uploads
the verified packages and `modular-candidate-roster-<run-id>`. Run QA UI Auto
Platforms at the same commit with `scope=selected`, `case_ids=TC-MODULES-040`,
`native_release=true` and `first_release_run=<run-id>`. The native shard
starts the pinned monolith, opens its profile with the candidate, installs all
compatible business packages and checks the installed versions after removing
Mail and restarting. The shard saves the catalog digest, package provenance,
HTTP requests, active pointers and retained sessions. The regular focused run
uses the signed Hello/MFA fixture.

For the modular release crash regressions, select `scope=selected`,
`tags=crash-regression`, `modes=browser,native` and `native_release=true`.
Run the same source with `module_profile=core-only` and
`module_profile=full`. Supply `first_release_run` for the full native profile.
Both native profiles use the release QA build without legacy module features.
The selection lists the cases that require a plugin in the core-only profile.
The browser cases use the matching preview registry. Each full native shard
installs the signed release packages with the product verifier, restores that
fresh registry after the per-case reset, and checks the enabled versions before
the case starts. Summary and runner receipts bind the observed versions and the
package digests to the case results. These paths share the signed-Mail QA build
recipe. Use the installed package workflow for the actual release-binary inventory.
For the signed RDP Server performance check, add
`case_ids=TC-RDPS-PERF-01-performance-budget` and `modular_rdp_p95=true` to
the full profile run. The native receipt records the runner image, candidate
RDP Server package digest and its active version with the case results.

The modular refactor also uses `qa-modular-upgrade.yml` with an exact `head`.
It runs the shared capture library checks for the four release targets, real
X11 capture source tests, and the production host adapter against a real hello
process on Linux, Windows and macOS. The host tests include cancellation,
heartbeat/restart and killing the disposable core with live descendants.
Artifacts named `modular-host-*` and `modular-capture-*` retain these logs.
These contracts do not establish an actual installed 0.5.x upgrade, operating
system signing/TCC trust, performance or profile/backup coordination. Those
remain separate acceptance evidence. Browser/native UI scenarios still run in
the platforms workflow, including the mandatory crash suite; download each
completed shard while other shards and builds are running.

Each shard writes counts and non-passing IDs to its own job summary. The
aggregate downloads the raw archives once. There is no hosted polling job subject
to a six-hour timeout. To also download reports locally as they finish, start
the monitor while planning or execution is still running. It uses the authenticated `gh` CLI,
including older versions without `api --slurp`, and inherits proxy variables:

```sh
python .agents/skills/qa-ui-auto/scripts/background_job.py start \
  --name qa-live-RUN_ID --log /tmp/qa-live-RUN_ID.log \
  --env HTTPS_PROXY=http://10.1.0.80:3228 \
  --env HTTP_PROXY=http://10.1.0.80:3228 \
  --env ALL_PROXY=http://10.1.0.80:3228 \
  -- python .agents/skills/qa-ui-auto/scripts/ci_live_monitor.py \
  --repository engcapa/taomni --run-id RUN_ID
```

Replace `RUN_ID` with the actual numeric run ID. Selection discovery is automatic;
if a rerun has multiple selection artifacts, specify the intended `--artifact-key`.
Artifacts go to `qa-ui-auto-report/github/RUN_ID/live-shards/`, without waiting
for the summary job. Existing report evidence is never overwritten: when
starting another monitor for that run, choose a new `--destination` directory.
Once the run is terminal the monitor polls for late artifacts before marking
even unexpanded shards missing. A failed transfer of an available artifact is
still retried. The index records missing/blocked shards and timeout. Raw failed
cases stay failed; downloading every artifact is not a passing test result.
Review the original receipts, source/build identity and exact selected cases
before claiming coverage.

For a first modular release candidate, dispatch `qa-modular-gates.yml` with
`suite=release`, `first_release=true`, and the candidate's `package_run` and
`package_version`. Set `source_ref` and `head` to the producer branch and its SHA.
The dispatcher checks that the producer has uploaded the signed module roster.
The installed checks use the signed roster and packages from that run to verify
the upgrade from 0.5.12, removal of a module, restart with the remaining modules,
and rollback. The Linux recovery run also checks relocation and RDP performance.

For real release-package samples, dispatch that registered workflow with
`package_run=<Release Bundle run ID>`, `package_source=<exact 40-character
producer SHA>`, and `package_version=<artifact-only test version>`. `head` selects
the inspection tooling; its SHA is recorded separately from the package source.
For a Windows installed-upgrade retry, run Release Bundle with
`platforms=windows` and an empty `tag` to build the MSI without publishing. Pass
`package_targets=windows-x86_64` and `package_upgrade_desktop=true` to the
upgrade workflow for that artifact. `runner.json` records the hosted image and
attempt alongside the producer identity and installed-app receipts.
This exclusive route calls `qa-modular-bundles.yml` on Linux x64, Windows x64,
macOS ARM64 and macOS Intel. It checks the producer repository/workflow/SHA and
immutable artifact ID before downloading, then records every actual package's
size and SHA-256. An uploaded target can be inspected while other builders are
still running. A missing, expired, duplicate or mismatched artifact fails.
Set `package_targets=linux-x86_64` (or a comma-separated subset of the four
release targets) to inspect completed uploads without waiting for other builds;
the default is `all`. Each target selection has its own concurrency group.
Set `package_macos_arm_runner=macos-26` to use macOS 26 for an ARM64 DMG
inspection or installed upgrade. Both runner choices consume the pinned Darwin
ARM64 artifact and record the actual host OS and architecture.
For the hardened ARM64 DMG check, set `macos_static_krb5=true` on an artifact-only
Release Bundle build that includes ARM64. A four-target build uses static Kerberos
on ARM64 and the bundled Intel libraries on x86_64. Select the
resulting package with `package_upgrade_desktop=true` and
`package_macos_hardened_mfa=true`. The run binds the core and module leaf
certificates, records Gatekeeper, observes the signed host after install and
scans an external AppKit test window using the installed core and MFA host.

The same jobs read Debian/RPM metadata, administratively extract the actual MSI,
or mount the actual DMG read-only and inspect its copied app and any updater app.
macOS preserves the real signature, checks architecture/version and records
quarantine plus the raw Gatekeeper assessment. Windows records Authenticode
status. OS rejection is retained as a trust gap, even if inspection succeeds.
The `modular-bundle-<target>-<producer run>` artifacts contain raw observations
and `bundle-baseline.json`; collect them as each job finishes. This is a package
baseline and payload/signature probe, not installed 0.5.x migration, application
startup/memory, TCC or G1–G11 completion. No new product flow or YAML case is
introduced; existing modules/MFA and crash-regression cases retain UI coverage.

After the workflow is on the default branch, use **Actions → QA UI Auto Platforms
→ Run workflow**, or:

```sh
gh workflow run qa-ui-auto-platforms.yml --ref YOUR_BRANCH -f scope=smoke
gh workflow run qa-ui-auto-platforms.yml --ref YOUR_BRANCH \
  -f scope=selected -f platforms=linux,windows,macos -f modes=browser,native \
  -f case_ids=TC-012,TC-027
gh workflow run qa-ui-auto-platforms.yml --ref YOUR_BRANCH \
  -f scope=impacted -f base=BASE_SHA -f head=HEAD_SHA
gh workflow run qa-ui-auto-platforms.yml --ref YOUR_BRANCH \
  -f scope=smoke -f platforms=linux -f modes=native \
  -f linux_profiles=ubuntu-24.04-xvfb,ubuntu-22.04-x11,ubuntu-22.04-vnc,ubuntu-26.04-wayland
```

For a targeted native rerun after a full release-profile run, add
`-f native_release=true`. This keeps the QA build profile and cache consistent
without selecting unrelated performance cases. The default is `false`: cases
that require release still use it, and other native selections retain their
existing debug profile. Browser selection and production release workflows are
unchanged. The planner records the choice and the native `release` capability,
so execution and cache keys cannot disagree about the profile.
The reusable runtime key includes the platform, architecture, runner baseline,
profile and source/recipe digests. Documentation, case and independent frontend
unit-test changes can reuse a verified runtime across commits. The producer
binds the verified files to this invocation before the shards execute.

`run_rdp_unit_contracts` defaults to `true`. For a focused native reproduction,
`-f run_rdp_unit_contracts=false` can reuse a recorded successful unit-contract
run when the RDP Rust sources, dependency lockfile, toolchain and release
configuration match. Record that prior run in the investigation; this option
does not omit any selected native case. RDP source changes need fresh unit
contracts. Scheduled runs always run them.

GitHub only registers `workflow_dispatch` on the default branch. Publishing the
new file on a feature branch alone is insufficient. Branch validation can use a
temporary branch-specific caller; do not merge that temporary push trigger.

### Nightly coverage policy

Scheduled runs (17:00 UTC on Thu/Fri/Sat, i.e. 01:00 Beijing on Fri/Sat/Sun;
GitHub cron is UTC) apply the tier-B
coverage policy to native entries. Each platform keeps the crash-regression
suite and every case that cannot run on the other native platforms; the fully
shared remainder is split into five deterministic windows by case ID and only
one window (20%) runs per night; the windows rotate across scheduled nights,
so every shared case still executes on a regular rotation. Browser entries
stay complete. The policy is recorded in
`selection.json` under `nightly` (night label, weekday, window, selected and
deferred IDs), so a night can be reproduced locally with
`QA_NIGHTLY_POLICY=true QA_NIGHT_LABEL=YYYY-MM-DD python -m qa_ui_auto.ci plan`.

Windows runs on every scheduled run, which starts at 01:00 Beijing on Friday,
Saturday and Sunday. The night label is the UTC date of the nominal trigger, so
those runs carry the Thursday, Friday and Saturday labels
(`DEFAULT_WINDOWS_NIGHTS`). Other night labels (manual `nightly_policy`
simulations) plan `linux,macos` only: no Windows browser, native shards or
producer are scheduled. Override the gate with `QA_WINDOWS_NIGHTS`
(comma-separated night-label weekday names) or simulate a run on a manual
dispatch with `nightly_policy=true` plus `night_label=YYYY-MM-DD`.

Cases that need an opt-in commercial provider (`tao_real_provider`) follow the
`policy.yaml` opt-in mapping: without a configured credential they become
declared capability gaps at planning time, so no native runner is provisioned
for a case that can only skip. See "Opt-in credentials" below.

### Shards and reusable native builds

`macos_runner=macos-15-intel` explicitly selects the macOS 15 Intel hosted
runner when ARM64 capacity is unavailable. The default remains `macos-15`
(ARM64). The selection, native build ID, runtime provenance and package platform
all retain the chosen architecture; an Intel pass does not count as an ARM64
pass. For example, append `-f macos_runner=macos-15-intel` to a platforms run.
The allowed labels are fixed; arbitrary or self-hosted runners are rejected.

Broad native sweeps keep prerequisite components together and partition them
by invocation-signed inputs before balancing historical cost. A mixed four-way
sweep reserves two shards per class when both represent at least 20% of work.
Explicit serial selections, focused selected cases and modular release plans
retain their existing selection and runtime identities. Weights for passing
native cases from run 52103847374 were refreshed with refresh_qa_durations.py.

Each module/target pair has separate build and signature evidence. A missing
target cannot stall another platform's signature. The early matrix starts on runtime
availability with up to four Linux and two Windows slots for broad signed runs.
For long four-desktop Linux runs the second matrix can reuse four frontend
slots as described below. Other extra matrices open up to four Linux and two
Windows slots once their shared package producers finish. Neither path waits
for the early matrix to finish. Consumers still check their own exact signed
artifacts, including after a producer fails. If there is no intersection, the
original bounded matrix runs without an unrelated barrier. Failures stay in
the strict infrastructure gate. Native execution is serial inside each VM.

On same-commit ARM64 `all` runs one unprivileged producer checks the runtime
helpers and builds unsigned hosts in separate Cargo targets. Each standalone
action uploads current, previous and roster variants. On pinned manual full
runs the producer then runs native tests from a clean checkout. Bounded
Linux checks release consumers on verified exports before those tests finish.
When all four Apple hosts share this plan, one isolated signer checks every
candidate and UI receipt before importing the fixed certificate. Each module
keeps separate signed packages and Apple evidence. All exports, signatures and
uploads must succeed. Lifecycle hosts are distinct. Handshakes use the current host.
Pinned full runs without a release roster can share one keyless ARM64 VM for the
two signed pairs (three-hour estimate). With a matching runtime and a five-hour
budget including build time, the producer runs the legacy pair. On macOS 15 or 26
with all four Linux profiles the image-specific runtime releases two consumers. They run
independent previews before native services, and the first-upgrade consumer
waits for its own signed inputs. Other eligible layouts use one consumer.
All 15 host uploads still gate signing. Each shard keeps its checkout, inputs, execution
and receipt. Frontend checkouts retain history and retry stalls.

When GitHub confirms an ARM64 allocation failure, the summary can include
`macos-capacity.json`. Each `inputs_by_shard` record is an exact manual dispatch
input for one missing shard on the alternate ARM64 image. Verify the source
branch still points at the recorded head and use each relevant input once.
A paired recovery does not generate more retries. Recovery retains its own
run, platform and receipts and cannot turn the original failed run green.
Intel, modular release profiles and previously reported cases are excluded.

For a manual QA package build, `qa-modular-packages.yml` accepts an optional
`package_target` such as `windows-x86_64` or `darwin-aarch64`. The default
`all` builds every target. This choice only affects manual packaging.
Platform runs use their planned native build matrix.

The platforms workflow forwards the macOS runner choice to the signed-module package
builders. `qa-modular-packages.yml` also accepts `macos_runner` directly, with
`macos-15` as its standalone default. The source job validates the hosted
label before scheduling either Darwin package build; each build retains its
explicit ARM64 or Intel Rust target. This allows the available Intel or macOS 26
image to build the module packages needed by a focused native run.

The platforms caller also supplies its planned native build matrix. Module
packages are built and signed only for selected platform/architecture pairs
that require `signed-module`; duplicate desktop profiles share one package.
A Linux/Windows run therefore does not wait for a macOS package builder. The
standalone package workflow and callers that omit `native_builds` still build
all four release targets. Both paths retain the same candidate restrictions,
trusted signing checkout and package provenance checks.

Linux package installation refreshes indexes and retries the exact requested
package set once after apt exit 100 (for example, a removed package version
referenced by a stale mirror index). A failed refresh or second installation
failure still blocks execution; tests are not skipped.

`shards=auto` keeps dependencies together in their original order. Parallel
browser shards target 900 seconds per worker. Linux, Windows and macOS allow
3/3/2 parallel shards for selected runs and 4/5/3 for other scopes, plus one
serial shard for shared fixtures and dependency chains regardless of its cost.
Native groups target 180 seconds for selected runs and 900 seconds otherwise,
capped at four shards per group (two for selected macOS).
Missing costs use the selected group's median with a floor of 15 seconds for
browser and 30 for native. Refresh scheduling hints with
`python .agents/skills/qa-ui-auto/scripts/refresh_qa_durations.py --reports DIR`
using collected shard folders or original ZIP names to preserve group IDs.
Only passed, non-dry-run samples update the baseline. Weights are never evidence.

Native cases stay serial inside each runner. Independent `selected` native
cases also fan out, up to four runners; a single case or dependency chain stays
on one runner. Browser cases with shared SSH/VNC/ARD fixtures or dependency
chains use serial shards; independent cases use two browser workers by default.
Use `browser_workers=1..4` to tune this. Small independent browser selections
can run concurrently on one runner. `shards=1` disables runner fan-out;
`shards=2..8` requests an explicit per-combination cap, bounded by independent
case groups. No empty shards are created.

The reusable `qa-ui-auto-entry.yml` provisions both producer and execution jobs.
Browser execution starts alongside native producers. Each OS/architecture builds
once, with one app-cache writer, then exports the app, sidecars, resources and
original QA identity. Linux builds on Ubuntu 22.04, following `release.yml`'s
glibc baseline; all four Linux desktops execute the same binary. If any native
case needs release, all consumers on that OS/architecture share release.
Execution verifies this invocation's file hashes, source identity, producer
runner, architecture and profile. Linux imports explicitly allow the 22.04
producer on 22.04/24.04/26.04 consumers; the actual execution desktop is still
verified independently. Imports preserve original identity and executable modes
and never compile the app. Local build-cache verification remains unchanged.

Each platform releases its consumers as soon as its own producer completes.
Each native shard checks its own signed packages in one batch with a shared
three-hour deadline. The batched ARM64 plan admits two early native jobs and
three shared package calls. With four eligible browser and four native shards,
each native VM runs one browser shard after uploading its native report. The
two signed native jobs can then run concurrently after both signing waves.
A browser with SSH/VNC fixtures follows a native shard without shared services.
Each browser gets a separate checkout, original selection, Chromium, previews,
services, supervisor, receipt and archive. If the core export is unavailable,
the four browser shards still run in two browser-only allocations.
Other signed runs keep their separate builders and bounded admission.

On full four-desktop Linux runs with two long unsigned shards and two
shorter signed shards per desktop, the first matrix starts four long
shards at build completion. A second matrix can start four more once
the four frontend contract jobs have finished. When at least three non-Mac
browser shards each have less than half the estimated wall time of the
shortest long shard, their completion frees three slots for the longest
signed shards after shared signing. With five Linux and six Windows browser
shards using the same six previews, three Linux slots run the longest estimates
first and two Windows slots continue independently. Linux native can expand to
11 as soon as Linux browsers finish. Both browser matrices must succeed.
The remaining signed shards and four small dual-display jobs follow the long
shards. Each runner verifies its inputs. Other layouts keep the original queues.

The ARM64 export observer starts with the producer. Linux and Windows package
matrices start after tool contracts finish or are skipped, regardless of outcome.
Scheduled plans wait up to 20 minutes for earlier runs of this workflow (fail-open).
Native matrices list longer estimated shards first. Rust RDP/dual-display
contracts run once in a separate Ubuntu 22.04 job; the root Rust test binary
uses the union of selected filters in one invocation. Tool contracts also run
outside planning. Both contract jobs remain required by the final workflow
result, including when all UI cases passed.

### Reproduce the 50-case native timing run

The [fixed sample](native-benchmark-50.txt) contains the 50 largest mean
per-case durations in the three-way measured intersection of Linux Xvfb,
Windows and macOS native at `f9e18baa8` (152 measured IDs). It includes
backup, Java, RDP, audio, SSH/SFTP, MySQL and capture. No signed package
fixtures are in this sample. Use the full run to measure those producers.

```sh
gh workflow run qa-ui-auto-platforms.yml --ref "$(git branch --show-current)" \
  -f head="$(git rev-parse HEAD)" -f scope=selected -f exact_cases=true \
  -f case_ids="$(paste -sd, qa-ui-auto-tests/ci/native-benchmark-50.txt)" \
  -f platforms=linux,windows,macos -f modes=native -f native_release=true \
  -f macos_runner=macos-26 -f linux_profiles=ubuntu-24.04-xvfb -f shards=auto \
  -f run_rdp_unit_contracts=true -f publish_issues=false
```

Check that the branch still names this commit, all three groups contain the
same 50 IDs and each has 50 terminal results. Measure from workflow creation
to completion, including queues, build checks and aggregation. Report warm
runtime hits separately from cold builds. Add `-f vendor_cache=rebuild-runtime`
to reuse Cargo dependencies and force fresh app builds without reading or
writing reusable app archives. This sample does not replace mandatory suites
or establish a bound for arbitrary sets of 50 cases.

For an exact manual Release selection pinned to the workflow commit, auto
sharding keeps eligible ARM64 groups up to 20 estimated minutes on the build
VM. For 20–30 minutes, a matching dispatch-branch runtime for the selected
image, source and build recipe keeps the group on one Mac. This lookup only
informs scheduling. The producer still verifies the archive or rebuilds it.
On a miss with Linux native and two independent groups, a second Mac starts
after the Linux build ends and waits for this run and attempt's export.
Each consumer has a separate ID, clean checkout, original selection, verified
runtime, serial execution and independent report. Explicit shard counts,
unsupported capabilities and larger groups retain their existing schedules.

When a dispatch branch has no retained artifact, build and contract producers
also read the matching Cargo dependency archive published by the trusted
default branch (completed `schedule`, `workflow_dispatch` or `push` runs only).
A reusable archive saves a cold dependency compile even on a brand-new branch;
the v2 key covers external lockfile packages, Cargo configuration, toolchain,
runner label, profile and compile environment. Workspace versions and runner
image revisions do not invalidate this dependency archive. Restores check the
archive checksum and Cargo checks unit fingerprints. Retention is seven days.

The vendored Cargo dependency cache experiment is enabled by default: the
archive key adds a digest of `src-tauri/vendor`, vendored path dependencies are
no longer excluded from the archive, and their source mtimes are normalized
before compiling so restored fingerprints stay fresh. The first run after the
switch republishes a new-key archive; later runs reuse it. Pass
`vendor_cache=false` to run the previous behavior for a matched A/B; see
`docs-feature/qa-ui-auto-platform-nightly-coverage-and-cache-design.md`.

When the runtime misses, Cargo can still restore matching compiled dependencies.
Linux contracts read the producer's Rust cache. The Windows helper contracts
have their own cache. Direct manual runs against the selected branch's head
retain the verified runtime for three days and Cargo dependencies for seven days
as workflow artifacts. Restore uses the same repository, branch and workflow.
A dispatch can also restore compatible Actions caches from its workflow ref or
the default branch. Each platform provisions a fresh build after a miss.
Use the `Native runtime cache miss` and `Rust dependency cache miss` steps to
identify a cold path before it starts compiling during cache measurements.

Ubuntu 22.04 PipeWire, Sherpa native libraries, execution adapters and mobile
Chromium have separate caches. Builds and contracts install their compilation
dependencies. Native shards also provision the selected desktop and services.

`selection.json` records logical groups, exact shard membership, worker counts,
estimates and build IDs. Collection rejects missing/duplicate cases and verifies
the original receipts; shards sharing a build must report the same binary hash.
`ci-summary.json` includes shard details and logical group totals. Failure issue
keys use logical groups so changing the shard count does not duplicate issues.
Hosted runner quotas, setup, artifact transfer and contract compilation still
bound wall time, even with independent platform pipelines.
More shards can reduce elapsed time while increasing billed runner minutes.

For workspace startup diagnosis, `workspace_stage_trace=true` records forwarding
task/layout timings in native file-open and SDK cases. It defaults off, is bound
to the report's configuration digest, and marks each trace `diagnosticOnly`.
Original performance failures remain failures; a successful traced probe also
ends its case with an explicit diagnostic-only failure. Use a run with tracing
off for performance acceptance.

### Development case contract

Pull requests that touch product code receive a lightweight **Development case
contract** check before any hosted matrix is requested. It reports the changed
product paths, QA case paths and focused unit tests. A product change without a
changed executable case is an advisory warning that must be addressed or
explained in the PR/design. A mismatch between discovered case IDs and the CI
policy is an error and blocks planning.

When implementing a user-visible or native-boundary change, update or add the
case in the same change, then register its exact YAML `id` in
`qa-ui-auto-tests/ci/policy.yaml`. Add a dependency in
`qa-ui-auto-tests/ci/dependencies.yaml` only when an earlier case is required.
Keep `covers`, `feature-list.md`, controls and the testid catalog synchronized.
The check is advisory for deciding whether a case is needed; the catalog
equality check remains strict because an unregistered case makes selection
non-deterministic.

Local check from PowerShell:

```powershell
$env:PYTHONPATH = ".agents/skills/qa-ui-auto/scripts"
python .agents/skills/qa-ui-auto/scripts/qa_ui_auto/dev_contract.py `
  --base origin/main --head HEAD
python -m qa_ui_auto.audit --gate
python -m qa_ui_auto.ci plan --scope selected --case-ids TC-<id>
```

For documentation-only changes, record why no executable case is appropriate
and name the retained case or static check that protects the existing behavior.

Selectors are exact YAML `id` values, **not filenames**. `selected` unions case
IDs, features and tags; `impacted` unions the conservative diff scope with these
selectors. `all`/`smoke` reject extra selectors. The rename-restore database case
automatically includes its predecessor in the same native invocation. Unknown
IDs, missing diff refs, unsupported explicit scope, changed inputs or selected
skips fail. Pure documentation changes can yield an explicit zero-execution
report. No empty execution is presented as six-platform success.

### Opt-in credentials

Cases whose fixture needs a credential a hosted runner intentionally does not
hold (`tao_real_provider`, the real commercial provider probes) are opt-in.
`policy.yaml` maps such a fixture to the variables that satisfy it, with optional
per-case overrides for a case that pins one provider. When none of the variables
is set at plan time the case becomes a **declared capability gap** instead of a
runnable case: no shard is provisioned for it, the summary reports it under
"Declared capability gaps", and the strict gate does not treat the resulting
runtime skip as a failure. Export the variables to plan and run those cases
locally or in a dedicated job. Explicitly selecting an unmet opt-in case still
fails planning, so a requested case can never silently turn into a gap.
When the workflow adds the general `crash-regression` tag, a missing opt-in
fixture remains a visible per-platform gap. Other regressions still run.
Literal case IDs, feature selections and the `public-network` tag remain
strict. The public [browser cases](../../docs-feature/tao-browser-v2/public-workbench.md)
need explicit permission and a matching installation. The opt-in settings in
planner unit tests never grant permission to an execution job.

Reusable caller example (opt in from a separate business flow):

```yaml
jobs:
  qa:
    permissions:
      contents: read
      actions: read
      issues: write
    uses: ./.github/workflows/qa-ui-auto-platforms.yml
    with:
      scope: impacted
      base: YOUR_BASE_SHA
      head: YOUR_HEAD_SHA
      publish_issues: false
```

GitHub checks the maximum permissions of reusable workflows even when an
optional job is skipped. The caller therefore allows `issues: write`; the QA
workflow reduces plan/test/report tokens to `contents: read`. Only the optional
issue publisher receives write permission and it never checks out tested code.
Nightly runs use `all` at 17:00 UTC on Thu/Fri/Sat (01:00 Beijing Fri/Sat/Sun).
Issue sync defaults off; enable its dispatch
input or repository variable `QA_UI_AUTO_PUBLISH_ISSUES=true` for nightly runs.

### Linux native desktop profiles

`linux_profiles` is a comma-separated multi-selection in both dispatch and
reusable calls; the CLI equivalent is `--linux-profiles` (or
`QA_LINUX_PROFILES`). Omitted/empty input selects `ubuntu-24.04-xvfb`, preserving
the default runner, `linux-native` job/artifact name, smoke scope and nightly
behavior. Supplying other profiles replaces that selection: include the default
explicitly to run it as well. Duplicate names are collapsed; unknown names fail
planning. The field only expands Linux native jobs. Browser still runs once on
Ubuntu 24.04, and Windows/macOS are unaffected.

| Profile | Runner / session | Desktop | Purpose |
|---|---|---|---|
| `ubuntu-24.04-xvfb` (default) | Ubuntu 24.04 / X11 Xvfb | Openbox + xcompmgr | Existing CI baseline |
| `ubuntu-22.04-x11` | Ubuntu 22.04 / X11 Xvfb | LXQt + Openbox + xcompmgr | Older library/desktop compatibility with transparent-window compositing |
| `ubuntu-22.04-vnc` | Ubuntu 22.04 / X11 Xtigervnc | LXQt + Openbox + xcompmgr | The app runs inside a real VNC-served desktop with transparent-window compositing |
| `ubuntu-26.04-wayland` | Ubuntu 26.04 LTS / native Wayland | Ubuntu GNOME Shell/Mutter, virtual 1920×1080 monitor, software rendering | Current LTS Wayland startup, WebKitGTK and app workflows |

The minimal Ubuntu 24.04 Openbox desktop also starts a real, job-owned PCManFM-Qt
file-manager daemon and verifies its D-Bus process owner before running cases.
A private `inode/directory` association survives each app's isolated XDG config;
HTTP(S) associations and personal settings are unchanged. This lets Git/SFTP
“open containing folder” actions reach a real file-manager window instead of
waiting indefinitely for a cold GUI process. The desktop owns daemon cleanup
and restores its XDG fallback. LXQt/GNOME retain their existing file managers.

Versioned runner labels fix the Ubuntu release family, not an immutable image:
GitHub updates runner images and apt packages. Reports retain `VERSION_ID`,
`PRETTY_NAME`, runner image version and desktop readiness. Upgrading the latest
Desktop target requires a new explicit profile, not silently changing an
existing name. These are hosted virtual desktops. Cases requiring `dual-display`
provision two OS-enumerated virtual outputs: on `ubuntu-24.04-xvfb`, a job-owned
Xorg dummy server replaces Xvfb with two 1920×1080 RandR outputs; on
`ubuntu-26.04-wayland`, Mutter supplies 1920×1080 at 100% and 2560×1440 at 200%.
The fixture checks actual GDK output enumeration, mapped external GTK window
geometry and scale before application compilation. `TC-SHOT-N23` checks full
capture, display switching, persistent region capture and native drag/clipboard
pixels against independently generated originals. Desktop reports retain
`multi-display-fixture.json` and those originals. Missing outputs or incorrect
scaling fail preparation; they are not skipped. Physical GPU, actual monitor
hardware, hotplug and reproduction of a real-machine Xorg driver remain separate
acceptance targets.

Ubuntu 22.04 QA installs a checksum-pinned PipeWire 1.0.9 development/runtime
overlay because pipewire-rs needs headers newer than stock Jammy. That overlay
is part of the test environment, not evidence for stock Jammy PipeWire. The
release workflow's existing independent recipe is not changed.
Audio cases use Jammy's `pipewire-audio-client-libraries` package for the ALSA
plugin and enable its shipped default ALSA route to the fixture's PipeWire null
sink; later Ubuntu profiles use the separate `pipewire-alsa` package.
For X11 audio cases, desktop preflight starts a job-owned PipeWire/WirePlumber/
Pulse server in a private runtime directory before the native driver starts.
The driver, application and host-tone probe inherit that same environment;
daemon logs and readiness are retained under the desktop report. The case
fixture owns the null sink, and desktop teardown stops the session daemons.

The VNC desktop binds loopback, uses a disposable VNCAuth password outside
uploaded reports, and authenticates an actual RFB handshake before launch.
Dual-display selections use a job-owned Xorg dummy server with two RandR
outputs and the foreground `X0tigervnc` binary serving that same desktop; the authenticated RFB
probe must observe the full 3840×1080 framebuffer. Single-display selections
continue to use Xtigervnc. Ubuntu 22.04 dual-display profiles install a
checksum-pinned dummy 0.4.1 driver built against Jammy's Xorg ABI, because its
stock 0.3.8 driver exposes only the legacy `default` output. This overlay is QA
environment evidence, not evidence for the stock Jammy dummy driver.
It does not expose a public VNC endpoint. It is independent of `vnc_required`:
that service fixture is the programmable RFB server the Taomni VNC client
connects to. The profile currently establishes hosted-desktop operation; remote
viewer reconnect/input/clipboard integration needs additional focused cases.

Wayland preparation starts GNOME/Mutter, PipeWire/WirePlumber and real GNOME
desktop portals on the job's private DBus session. It verifies compositor
protocols, a GTK `GdkWaylandDisplay` and Screenshot/ScreenCast/RemoteDesktop
portal interfaces. `GDK_BACKEND=wayland` prevents a product WebView X11 fallback.
The Wayland profile selects the same native case IDs as the default Linux
desktop. AT-SPI operates real consent controls only in the private runtime's
GNOME portal process and its GNOME Shell screenshot access dialog, retaining
`desktop/portal-consent.jsonl`. The product
still opens its own approved session and receives real PipeWire frames.
Portal interface readiness alone does not prove authorization or screen capture.
Before compilation, desktop preflight requests an actual Screenshot PNG and,
for RDP cases, a RemoteDesktop session granting a monitor, keyboard and pointer.
Those responses are retained in `desktop-preflight/portal-preflight.json`.
AT-SPI is explicitly enabled on the private session bus. A missing consent
action fails this preflight instead of blocking the remaining WebViews behind
a Shell modal dialog. No portal permission database is seeded.
For dialogs with multiple exclusive display previews, consent keeps an already
selected display and activates Share instead of repeatedly selecting the other
unchecked preview. Each action refreshes the accessibility snapshot.
On a cold native build, application desktop-entry validation records
`awaiting-build`: GLib requires the entry's Exec binary to exist. The entry is
registered after compilation, then execution requires a real `GDesktopAppInfo`
matching the isolated QA identifier, executable, desktop file and window class
before any cases start. GLib parses quoted executable paths, including spaces.
The Tk RDP workload uses Mutter's own XWayland display inside the GNOME
compositor; this does not change the product's verified GTK backend.
Headless Mutter initially exposes a `wl_seat` without input devices. A
job-owned Mutter RemoteDesktop session keeps a virtual keyboard and pointer
attached; readiness requires both capabilities in `desktop/wayland-info.txt`.
This session also injects native keysyms and pointer gestures; selected IME
cases still pass through real fcitx5 and GTK. Text, HTML, image and file
clipboard oracles use `wl-copy`/`wl-paste` on Wayland and retain `xclip` for X11.
Clipboard quiet assertions count Mutter ownership notifications, including
repeated writes of identical contents. Physical input remains unverified.
Before case steps, the harness activates an unfocused app through the owned
desktop's window manager and switches to its WebDriver window. The private
GNOME compositor exposes Shell Eval for OS window inspection/activation. The
helper matches the executable and private runtime against `/proc`, leaves
Overview and activates only that QA window. `desktop/window-activation.jsonl`
retains the observed OS focus before and after. The harness still requires
`document.hasFocus()`; changing `activeElement` alone is insufficient for
native CSS focus assertions.
CI installs the Ubuntu GNOME session, theme and portal components explicitly
with `--no-install-recommends`; provisioning runs noninteractively with a
35-minute dependency timeout. Desktop application metapackages are unnecessary
for the virtual monitor and add substantial downloads.

Selection entries and execution artifact directories identify the desktop profile;
the shared Linux build cache identifies the Ubuntu 22.04 build baseline.
The runner receipt binds `desktop_identity` in the native summary; aggregation
rejects a different OS release/session/profile even when the binary matches.
Inspect `desktop/desktop-readiness.json` and `desktop/desktop-failure.json`
alongside the native report. The native smoke `TC-NATIVE-CORE-001` proves app
startup and a real local PTY roundtrip; it does not claim all Wayland features.

## Runner-local dependencies

Only selected capabilities are provisioned. Linux owns uniquely named local
Docker SSH/MySQL containers pinned by image digest in `services.yaml`; macOS uses Homebrew OpenSSH and an isolated MySQL
data directory; Windows uses OpenSSH and an isolated MySQL ZIP installation.
Accounts, passwords, keys, ports and databases are disposable within the job VM.
The supervisor runs actual SSH login/PTY/exec, SFTP byte roundtrip and SQL DML
probes before the cases. Secrets are masked and referenced by environment name
in config artifacts. No external server, repository secret or private network
is required. Account/package mutations are limited to CI.

The xrdp reference desktop uses a unique disposable account and an empty,
fixture-owned home skeleton. Hosted `/etc/skel` can contain entire toolchains;
copying those into the reference user's home can exceed setup's 90-second budget.
The fixture supplies `.xsession` explicitly, supervises privileged commands and
their children with a bounded timeout, and removes partially created accounts.

`vnc_required` selects the `vnc` capability: on every platform the job starts
the skill's scriptable RFB server (`vnc-realvnc-task/scripts/vnc_fixture_server.py`,
VNCAuth with a disposable `QA_VNC_PASSWORD`, ExtendedClipboard text+HTML) on
free loopback ports, and authenticates a real VNCAuth handshake before the
cases. Its pinned NumPy/Pillow wheels are installed only for that capability.
Each case resets the fixture and gets its own event log and command file (see
`qa_ui_auto/fixtures/vnc_required.py`); VNC jobs run cases serially. Browser
mode reaches it through the dev-server VNC bridge (`vite-plugins/vncProxy.ts`:
None/VNCAuth, Raw, DesktopSize, clipboard), which proves the panel workflow but
not the native relay, encodings, OS input or the system clipboard.

The Windows SSH fixture uses Git Bash paths (`/c/...`), while OpenSSH SFTP
reports `/C:/...`. Manual Sync verifies the translated path. The hosted Windows
OpenSSH fixture acknowledges `chmod 600` without applying POSIX bits; `TC-010`
requires an explicit unsupported-mode warning and unchanged `644` readback
there, while Linux/macOS require the actual `600` readback.

`TC-145` tests the portable attached-SFTP open/close lifecycle against an
explicit `ssh_posix_required` endpoint (`ssh_posix` config section,
`QA_POSIX_SSH_PASSWORD`). It never falls back to the `ssh` endpoint. On Windows
CI owns a second Cygwin OpenSSH server and temporary account; Win32 OpenSSH/Git
Bash remains selected by TC-010/012 for its path/permission contracts. Independent
Paramiko controls reproduced command first-byte loss on the Win32 combination
without Taomni, while the Cygwin control passed all 24 resize/focus/timing cells
in run 40526074910. No product input delay, extra key, or replay is added. Both
services retain authenticated exec/PTY/SFTP readiness, server banner and cleanup
evidence in their leases. Linux/macOS reuse their existing POSIX lease if present;
otherwise the supervisor creates one. Shared SSH cases stay serial and both
passwords are redacted from reports and traces.

Java downloads are pinned by version and SHA256 in `toolchains.yaml`. JDTLS
performs real LSP initialize and checks debug/test command registration when
bundles are selected. Java Test 0.43.1 matches the ASM 9.8 family in JDTLS 1.50;
upgrading these pins requires a new joint probe. The native session seeds both
the application's run-owned SDK registry and its tooling-JDK setting from the
prepared `JAVA_HOME`, since a hosted image may contain an older build JDK or a
newer, incompatible JDTLS JDK. Java 25 projects
build online then offline. JDK 21 remains the default for existing provider
fixtures; jobs selecting Java 25 also install that runtime and select it only
for cases declaring `java25_projects`. Selecting both kinds must not alter
the JDK 21 completion/import candidate contract. The
whole debug/test extension server directories are retained. Product semantics
and debugging still require the actual native cases; preparation alone is not
product coverage.

Maven repository transfers are retried instead of failing the shard. Hosted
runners share Maven Central egress and can receive HTTP 408/429/5xx or stalled
connections while Java warmup downloads plugins and dependencies. Both the
warmup wrapper (`ci_maven_warmup.py`) and the Java 25 online builds retry only
transient transfer failures, with exponential backoff and a bounded budget;
retries pass `-U` so a cached failed resolution is re-attempted, and Maven
commands carry Wagon/Resolver retry-handler options. Java jobs also export
`MAVEN_OPTS` with the same retry policy. Compile errors, permanent repository
errors (401/404) and failures after the budget remain fatal on the first or
last attempt. A cached `~/.m2/repository` would remove the remaining burst
exposure but is not enabled because the Actions cache quota is already at its
10 GB limit; keep the retry path quota-free unless cache capacity changes.

Default Linux native uses Xvfb, Openbox, DBus and, when required, fcitx5/wbpy.
IME preparation waits for the job-owned daemon to acquire its DBus name before
opening a GTK input context. Preparation and native key injection observe the
current engine through the DBus controller API, which also works with Jammy's
fcitx5 5.0.14 (its `fcitx5-remote` has no `-n` option).
X11 profiles probe Python/Tk and XTEST in their session; additional Linux
profiles are described above. Windows requires a nonzero interactive
session and an input desktop. macOS requires an Aqua session and uses
WKWebView's own snapshot, without asking for Screen Recording. These images are
WebView captures; they do not establish full desktop capture or OS permission
handling. macOS bridge DOM events do not prove system keyboard/IME interaction.
Unsupported platform/verb combinations appear as gaps in selection/report.

`TC-IDE-C6-06-java-definition-realproject-native` uses the public
[Apache Commons Lang](https://github.com/apache/commons-lang) 3.17.0 Maven project.
Only native entries selecting that case request `java-real-project`: the execution
process downloads the commit and SHA256 pinned in `toolchains.yaml`, compiles the
unmodified upstream sources with the prepared Maven/JDK, and exports the absolute
`QA_JAVA_PROJECT_ROOT` before launching the runner. `java-real-project/project.json`
records the repository, revision, archive checksum and path; per-case
`java-project-inputs.json` records the input file hashes. Download, checksum,
compilation and missing hosted-path errors fail setup; they are not policy gaps.
The case verifies field, cross-file source and JDK definition navigation, history
back, runtime errors and unchanged Java/POM bytes on Linux, Windows and macOS.

For local native execution, set `QA_JAVA_PROJECT_ROOT` to an absolute Commons Lang
3.17.0 checkout (revision `29ccc7665f3bc5d84155a3092ab2209a053324e6`). With no path,
the fixture reports an explicit skip before resetting app data. A configured bad
path fails instead of skipping. As with other cases, `--require-pass` rejects a
skip; omit that flag when an intentional local omission is acceptable. The
original clickhousecrud checkout is no longer required. Earlier receipts and
external-project gaps retain their original meaning and are not retroactive passes.

## Evidence and maintenance

Read the run's **qa-ui-auto-platforms-result** summary and download
`qa-summary-<invocation UUID>` and `qa-<platform>-<mode>-<invocation UUID>` artifacts.
The UUID keeps multiple reusable calls within one caller isolated. The plan
summary lists exact selected IDs, reasons and changed paths before execution. `selection.json` binds the selected commit, source,
runner and case hashes. The collector verifies the original ZIP digest and
streams every file listed in the runner receipt to verify its size and SHA-256.
The aggregate checks the runner label, architecture, workers, build
profile and binary identity against the selection. It compares the runner
exit code with the receipt and the completed supervisor record. A process
interruption after writing a summary still fails the workflow. Original
summaries and receipts remain unchanged.

- `ci-summary.json.report_ok` must be `true` for the workflow to succeed. The
  planned shards must complete with valid evidence; missing results or receipts,
  native identity mismatch, failed setup, or a failed supporting job still
  makes the workflow fail.
- `ci-summary.json.passed` is the strict all-cases result. A failed or recorded
  skipped planned case remains non-passing and appears in the original reports,
  counts and failure list, but does not alone fail a completed workflow. A
  green Actions run does not certify QA acceptance or release readiness; those
  decisions still require passing evidence and review of coverage gaps.

Both statuses are shown in the final Actions job summary. `build.log`,
`runner.log`, `ci-outcome.json`, service/desktop readiness and screenshot
metadata identify the failing phase. Each Actions run retains its original
failures.

The four frontend Vitest shards retain the original log plus the global selection,
each shard's queued module IDs, terminal case results, raw exit codes and run
identity. The aggregate requires disjoint shard selections whose union matches
the global selection and reports planned, reported and unrun module counts. Verified
product assertion failures and recorded skips make the strict `passed` result
false without failing execution. An interrupted run, missing or overlapping
shard, collection or suite-setup error, unhandled error, non-assertion error,
or mismatched exit/result still fails the infrastructure gate. Other supporting
build and QA-tool contracts remain strict; local `pnpm test` is unchanged.

The Screenshot frontend packaging repair excludes unrelated Core `public/`
assets from the signed module bundle. It does not change a product control,
IPC or workflow, so no executable case definition changes are needed. The
existing signed Screenshot OCR, recording, and update/rollback cases
(`TC-MODULES-061`, `TC-MODULES-062`, `TC-MODULES-109`) retain their assertions;
the artifact recovery contracts separately verify the build/cache boundary.

Issue sync deduplicates
by combination/case and updates the run link; it does not close issues from a
partial passing scope.

New cases must be registered in `policy.yaml`; feature/covers stay in their
existing catalogs. Keep dependency edges in `dependencies.yaml`. Never add a
policy exclusion merely because a case failed. Local CLI and opt-in Docker
fixtures keep their existing behavior.

```sh
export PYTHONPATH=.agents/skills/qa-ui-auto/scripts
python -m unittest test_ci_selection test_ci_report test_ci_execute test_ci_desktop test_ci_provenance test_ci_services test_dev_contract
python -m qa_ui_auto.audit --gate
python -m qa_ui_auto.ci plan --scope selected --case-ids TC-012,TC-027
```

## Tao Browser comparisons

On disposable GitHub-hosted macOS runners, verify the temporary issuer with
`security verify-cert -L -r`. The valid hostname must fail without that issuer.
The wrong-host leaf must fail for the target and succeed for its own SAN.
Leave the system and login keychains untouched. Seed Chromium's constrained
CA list only in the fresh Chrome reference profile and the current case's
leased CEF profiles. Limit it to the generated hostname, the negative-control
SAN and the two exact lab IP addresses. Each private launch uses its own
temporary root. After shutdown verify removal of the exact authority and
all private and reference profiles. The Windows runner uses the current user
store. Public and diagnostic groups never add these roots. Local Linux uses
an isolated NSS profile.

Use the manually dispatched [Native QA Smoke](../../.github/workflows/qa-native.yml) workflow on the comparison branch. Choose one `browser_compat_group` and a single matching image. For Linux select `ubuntu-22.04` explicitly. Other groups accept `windows-2025`, `macos-15` or `macos-15-intel` where supported. Use `all` only when all supported desktop targets are needed. Its jobs run serially. Check active comparisons for the branch before dispatching. The [comparison workflow](../../.github/workflows/qa-tao-browser-compat.yml) records its actual runner and architecture. The ordinary Platforms selector still covers Browser cases, crash regressions and UI contracts.

```sh
gh workflow run qa-native.yml --ref feat/browser-v3 \
  -f browser_compat_group=controlled -f browser_compat_target=windows-2025
```

| Group | Selection and scope |
| --- | --- |
| linux-stock | Select `ubuntu-22.04` explicitly. [Run 010 and 033–035](../native/browser-v2/compat/linux_stock.py) on a disposable X11 desktop with a matching QA Release Core and installed vendor SDK. Require private NSS, local fixture routing, a verified sandbox and a Chrome comparison. This group has no GPU claim and does not count 020. |
| linux-controlled | Select `ubuntu-22.04` explicitly. Run 002–004, 008, 009 and 011 serially in a separate X11 lab. The paired comparison package includes controlled failure probes and the restricted transport control. Its trust pins, receipts and case selection remain separate from linux-stock. No public or unsandboxed diagnostic access. |
| linux-synthetic | Select `ubuntu-22.04` explicitly. Run 005, 018, 026 and 027 serially on a private X11 desktop. Pin the synthetic input package to its own QA Release Core. Require real consent callbacks and all recording, display, direct meeting and TURN checks. This group provides no physical device evidence and cannot use the stock or failure-probe package. |
| linux-contracts | Select `ubuntu-22.04` explicitly. Run the Core restart trust, browser unit, EGL worker isolation and private TAP first-route checks. Also exercise the stock Linux host with pinned static libslirp and require the kernel child list for both renderer retirement tests. No desktop case is credited |
| trusted-h3 | Select `ubuntu-22.04` explicitly with public authorization. The pinned, sandboxed Chrome reference fetches three fixed PUBLIC-001 homepages without a temporary CA. Require a verified HTTP/3 GET with status 200 and a nonempty DATA frame on the same session and stream. Retain only the reduced evidence. A WebTransport CONNECT or fallback cannot qualify |
| controlled | DRAFT-002, COMPAT-002–004, 008–009, 011, 014–017, 021–025 and 030. Windows and macOS also run 010. Private origins, protocol peers, installed QA package with controlled fault probes, no external websites |
| migration | COMPAT-001. Package pair and backup restore. Windows adds the independent 09d56900f input |
| media | COMPAT-005, 018, 026 and 027. Require synthetic acquisition, recording, replay and concurrent screen sharing. Compare direct browser-to-browser media in 026 and a TURN relay with separate credentials for each peer in 027. Windows uses the desktop AppContainer QA package with synthetic devices. Report physical capture separately |
| stock | COMPAT-020 and 033–035. Linux also runs 010 against the vendor CEF build to verify real HTTP cache reuse. Use the ordinary vendor SDK without a namespace kit or an enrolled UDP peer list. Check WebGL readback and compare Chrome and CEF under direct, HTTP and SOCKS5 routes. Record a separate gap if ordinary HTTPS never upgrades to HTTP/3 |
| relay | COMPAT-019. Exercise the signed Linux or macOS relay control, without diagnostic probes or synthetic devices. This does not qualify direct UDP, QUIC, WebRTC or HTTP/3 |
| diagnostic | COMPAT-006–007. Requires explicit approval for each campaign and Core confirmation on each unsandboxed launch. Private origins only |
| public | PUBLIC-001–003 and COMPAT-012. Requires separate approval for the public matrix. Sandboxed release configuration only |
| rollback | COMPAT-013. Two verified release configuration packages and rollback negative controls |
| dock | COMPAT-009. Independent right-docked Views prototype build |
| restricted | WIN-004–007. Existing fixed relay, recovery, IME and TLS controls on Windows only |

[Campaign inputs](../native/browser-v2/compat/campaign.py) bind the package to the source revision, platform, CEF inventory, module version and temporary public key. Keep the default `none` for unrelated runs. A preflight, a skipped case and a restricted transport result each leave the positive compatibility requirement open. Record every missing capability with the corresponding [qualification row](../../docs-feature/tao-browser-v2/chrome-compat-qualification.md).

On an explicitly authorized isolated Linux desktop, use [local_regression.py](../native/browser-v2/compat/local_regression.py) for the related Core cases. Use a private POSIX checkout for upgrade cases. Each historical writer requires a clean independent QA Release at its pinned revision. The signed CEF prototypes need the [existing independent proof inputs](../native/browser-v2/linux/README-noble.md).

For a Linux comparison, run [campaign.py](../native/browser-v2/compat/campaign.py) with `--local`, a new private `--output`, an SDK `--cache` and a separate Cargo `--target`. The namespace build additionally checks `--namespace-kit` and the separate `--kit-sha256` produced by [linux_sdk.py](../native/browser-v2/compat/linux_sdk.py). Use a verified Chrome for Testing binary for `--reference`. Compare X11, XWayland and Wayland in separate runs on the same verified package. Use `--ime ibus` with ibus-libpinyin to repeat a composition check on a private IBus socket and in-memory configuration. The default is a disposable Fcitx 5 Pinyin profile. Install gnome-keyring and gdbus for the Linux comparison. The runner starts an ephemeral Secret Service on its own D-Bus session and verifies its process identity before starting Chromium. Only selected controlled groups support an alternate display or IME. Record each session's window system, scale, input method and GPU. Never substitute an existing desktop, private browser profile or real credential. Confirm public and diagnostic groups individually.

On hosted Windows and macOS runners the controlled, stock, migration, relay and media groups prepare the private HTTPS origins before compiling Core. Each origin has a short-lived issuer, a valid leaf and a deliberate hostname mismatch. The runner verifies both outcomes and removes the test roots and leaf keys in an always step. Public and diagnostic jobs never use this trust. Linux uses a fresh per-profile NSS store inside the isolated comparison session.

Inspect `selection.json`, every shard's `summary.json` and `runner_receipt.json`, plus `ci-summary.json` for hosted execution. Local results have a session record, case digests, Native identity and runner receipt and cannot stand in for hosted shards. Keep build and case failures for comparison with reruns. Do not publish transient keys, credential records, raw page content, private profiles or pairing data.
