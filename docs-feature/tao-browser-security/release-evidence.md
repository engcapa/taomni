# Browser security: release evidence (TASK-P7 / AC-15)

This is a **collection contract**, not a passing release report. No browser,
native, signed module, updater, external route or performance runs were made
for this checkpoint. Local unit results, static case audits and a predicted
CI selection are not substitutes. The initial feature-branch source for the
current development batch is `aef0fe08dd64fb05bcdcf4dbc2c12f9ec8126a13`.
Pin the actual final candidate SHA separately; never use a moving branch name.

## Traceability and acceptance

See the [semantic review of the 18 pre-existing case contracts](qa-contract-review.md) for their decisive evidence, the deliberately conditional managed-download case, and the limits of browser-mode results. Static review is not execution.

[cases.json](cases.json) lists **actual registered** cases by V-01–15, superseding
the proposed numbers in the original plan. A case is a place to look, not proof
of every observation. The offline index joins these cases to each of the
[49 original observations](../tao-browser-security-design.md#audit-map);
it fails on missing/duplicate issues, V identifiers, missing or ambiguous case registrations,
or a security-mapped requirement that still lacks semantic review. Its
`traceability.caseContracts` contains the SHA-256 of each exact authored YAML
and an explicit `execution: not-assessed`. This is not a runner receipt or a
matching executed binary. Use the normal qa-ui-auto Python requirements for
this offline check; no temporary case directory or UI run is necessary.
Every row starts unassessed. For an isolated three-platform release:

1. Retain selection.json, full shard and CI summaries with runner_receipt.json,
   exact QA binary/build inputs, matched source/case/runner fingerprints and
   redacted evidence in the original artifact directory. Verify each OS/mode
   with the [existing receipt validator](../../.agents/skills/qa-ui-auto/references/verification.md).
   Use the latest matching run (including failures). A changed case, binary,
   fingerprint, runtime or skipped step keeps that part open. Never relabel a
   simulated renderer assertion as native or cross-platform.
2. For each indexed observation record platform, case/step, build fingerprint,
   expected **and observed** outcome, actual enforcement boundary and remaining
   limitation. Keep distinctions: not run / blocked / unsupported with measured
   explanation / failed / passed. A screenshot or a returned capability flag
   alone does not prove network containment. Summaries of D17 or D37 must not
   equate uncertainty with proved absence.
3. Re-run retained paths: signed Mail URL and one-use HTML handoff
   (TC-BROWSER-009/012/053/054) on a trusted signed build; audit module upgrade,
   new identities, revocation and absence of inherited scope in private/remote
   windows. Observe the real updater's check/installation route separately
   with approved disposable profiles; F4 cached native updater resources **stay
   unchanged by user decision**. Do not log URLs, accounts, secret refs or
   authentication values. Check mobile remote (TC-MOBILE-020/021) separately.
4. Verify downloads on the native final object: source risk, picker, cancellation,
   overwrite identity, exclusive alternate, OS source metadata and one-use
   response. No second GET when a complete redirect chain cannot be proven.
   Verify system proxy/direct/custom route at the selected exit, per-platform
   DNS/WebSocket/subresource and WebRTC evidence individually. Do not send a
   real request to detect limits from a machine without the authorized fixture.
5. Record true OS boundaries separately: macOS AppKit menus vs DOM, WK store
   cleanup with no active view; GTK sandbox availability vs process/site
   isolation; WebView2 tracking/reputation request vs provider verdict. In
   each runtime record authentication challenges, certificate details, script
   prompts, fullscreen exit, autoplay, file picker/drag, IME and focus return.
   Include both cancel and return/retry for applicable actions. A supported
   build is not proof that a system service is available on the operator's host.

## Comparable product measurements, not test-runner times

For each OS collect a baseline and a candidate on the **same** machine class,
architecture, OS and actual WebView build. Use the same instrument version,
build profile and feature set, display scale, storage state, fixed warmup,
input order, payload sizes/counts and concurrency. Hash the non-secret fixture
manifest and workload recipe (including process-tree RSS sampling interval,
lifecycle probe and repeat/order/warmup). Tag alternating paired trials before
starting; retain failed trials rather than rerunning until green. Report
observed variability, sample count and failure count, not an invented threshold.

| Scenario | Start → end | Additional required observation |
|---|---|---|
| first-entry | app ready, then first genuine Browser selection → first usable browser frame | cold seeded identity; fresh launch per trial |
| identity-first-frame | select other identity → its first actual frame | two seeded identities; verify target frame/owner, not IPC completion |
| parallel-downloads | admit fixed concurrent batch → all files published or terminal failure | same bytes/source/batch, destinations and verification, no OS launch |
| private-final-close | confirm last private close → contexts/jobs/temps disposed | record remaining contexts. A visible window disappearing is insufficient. |

Use OS/native or controlled application observations, monotonic durations and
measured RSS for the same process tree. Retain time-stamped raw snapshots,
final resources, failures and original receipt; calculate rawSha256 over each
unique individual trial artifact. Raw files stay under custody of the tester,
not in the repo. A scrubbed input file is **only** an index to these artifacts.
Neither the comparator nor a digest alone verifies the observation's origin.

A samples JSON file is `{"schema":1,"samples":[...]}`. Each record contains:

- `sha` (full baseline or candidate commit), globally unique non-secret
  `runId`, preassigned positive integer `trial`, timezone-qualified
  `finishedAt`, lowercase 64-hex `rawSha256`.
- `platform` (windows/macos/linux), `arch`, `osBuild`, `engineBuild`,
  `machineClass`, `buildMode` (debug/release/qa-debug/qa-release),
  `probeVersion`, `fixtureSha256`, `workloadSha256`, `scenario` (table above).
  Use controlled opaque labels, not URLs, paths, secrets or usernames.
- `outcome` (ok/failed); integer `elapsedMs`, `rssStartBytes`, `rssPeakBytes`,
  `rssEndBytes`, `remainingContexts` (null except private-final-close). Use
  null for unobserved failed measurements, not zero. For private close any
  still-live context is a failure, not a successful end time.

From repo root, run the **offline** tool. No network, platform or UI execution:

```sh
export PYTHONPATH=.agents/skills/qa-ui-auto/scripts
python3 -m qa_ui_auto.security_matrix --baseline "$BASE" --candidate "$CANDIDATE"
# When matched raw evidence actually exists:
python3 -m qa_ui_auto.security_matrix --baseline "$BASE" --candidate "$CANDIDATE" \
  --samples linux.json --samples windows.json --samples macos.json --require-pairs
```

Without samples all twelve cells are empty and the acceptance verdict stays
`not-assessed`. Mismatched trials or conditions remain unpaired. Missing,
failed or unknown samples never enter paired medians/P95 (nearest rank);
their original outcome remains visible. `--require-pairs` exits 2 for any
missing/failed/unpaired cell; malformed or duplicated evidence exits 1.
Even a complete comparison does not mark AC-15 or earlier gates as passed.

## Local format evidence (2026-12-22)

Full `cargo fmt --all -- --check` was run on the unchanged baseline and the candidate. The baseline produced differences in 48 Rust files. After formatting affected source and splitting the host admission, commit-time history and GTK error-classification responsibilities, 40 files still differ from the formatter. A per-file multiset comparison of actual added/removed formatter lines (not line numbers or absolute paths) found **no newly introduced formatting diagnostics**. The repository-wide command is still nonzero due to pre-existing differences; this is not a blanket format pass.
