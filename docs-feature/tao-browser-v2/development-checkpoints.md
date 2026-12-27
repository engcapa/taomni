# Browser V2 — implementation checkpoints and evidence

## 2026-12-27 · Windows development baseline (TASK-00A / TASK-00B)

- Integration branch: `feat/browser-v2`. Product baseline: `be592bd48b9ac424d44b39ad0b4d41ca26e7854e`; task claim: `e4fdfd0e284f7985e11e1ff86ed6c7c2d6e5b8a4` (documentation-only). Worktree clean at the beginning of the baseline run.
- The user authorized isolated local Windows browser/native checks for this development iteration. macOS and Linux are deliberately UNRUN. No hosted acceptance, release, distribution, or merge to main is implied. Final task status still follows the design's evidence gates; G-CEF-01 and later product cards remain unopened.
- QA execution used the repository's existing isolated Windows runner, Node 22.24.0, pnpm 10.30.1, the existing Playwright environment and the case fixtures (not a production profile). No external credentials were supplied.

| Check | Result |
|---|---|
| Windows browser baseline, 52 existing automated selected cases (including adjacent file-open, Explorer, mobile, dialog and browser flows) | **51 PASS, 0 FAIL, 1 SKIP**, 84.3 s. `--require-pass` exited 1 because of the skip. |
| `pnpm check:refactor` | PASS: 921 native commands, 274 facade exports, 29 literal events, source size/dependency/UI checks passed. |
| `pnpm build` | PASS: TypeScript, contract checks, mobile and desktop production builds. Vite reports existing bundle-size/dynamic-import warnings. |
| `cargo fmt -- --check` | Baseline exit 1 in vendored IronRDP sources; preserve the vendor tree and separately check touched product files. |
| Windows release-native build identity | STALE: `native_build.py --release --check` reports changed environment, Node, recipe and source inputs. The earlier release QA binary is not a qualifying current-source binary. |
| Windows native execution | UNRUN for this baseline (previous historical run encountered driver cleanup failure before producing a receipt; do not credit its result). |

### Actual browser receipt

- Run: `qa-ui-auto-report/tao-browser-windows/browser/run-20261227-184630-534277100/`
- `summary.json`: SHA-256 `8ac00e6e32973e59d54bda7a079219a4db78fdae158a862e8dc3d5809f1fb7ab`; source fingerprint `56803b91c955bd2e3772b110548b5affcbde68867aea5fec55e257a531554eeb`; `identity_stable=true`; browser runner fingerprint `4d9f078558093c8cf63bec2680ecce66ce0c4b2b7325149a96bda6b1ca79d5f3`.
- `runner_receipt.json`: `receipt-run-20261227-184630-534277100`; actual browser runner, exit 1 due to required-pass skip, matching summary digest recorded in the receipt.
- Required adjacent case `TC-FILE-OPEN-008` skipped: the disposable POSIX SSH fixture is not configured locally. Do not remove its requirement or assert a pass. The remaining selected cases have genuine renderer execution evidence, not native, OS or CEF evidence.
- Existing `TC-BROWSER-008` (local HTML migration, dirty draft, cancellation, confirm external link and bytes) and `TC-FILE-OPEN-005` (sandbox preview) passed. The existing browser per-identity and application proxy behavior remains a baseline, not the final V2 default or route policy.

### Pending acceptance

No current-source native receipt, real upgrade/recovery, installed CEF package, sandbox process evidence or hosted platform receipt has been produced. Prepare a matching isolated QA release before native validation. Establish the legacy command and old-case retention inventories before deleting old entries, and preserve all user data and adjacent consumers. Native execution must remain serial and isolated.

## 2026-12-27 · Preparatory Core extraction and retained-flow QA

- Static inventories: [48 exact legacy IPCs and compatibility entry points](legacy-compatibility-inventory.md), [70 case IDs / 153 authored requirements / 3567 original steps](legacy-qa-retention.md). The legacy cases remain registered and unchanged. These are migration indices, not completed per-step acceptance.
- `26b6ddb48f0d09717d2edda04689f7dbda1fb3cf`: Core owns the application origin and exact main-shell admission logic in `src-tauri/src/windowing/origin.rs`. Browser, proxy editor, app proxy commands and updater reuse it. Existing admission and error boundaries remain unchanged. Legacy feature-specific control-window classifier, proxy transition and exit transactions still need migration. Add tests for denied file/about/credential origins and non-main labels.
- `485b9e00393198432a9c9db148c2f6c151666e28`: add B+N `TC-BV2-002`, 75 steps, global application proxy on/configure/off while a local HTML draft is dirty; assert document identity, draft, source bytes, policy display, persisted global setting and independent direct identity. No native egress claim. CI policy, dependencies and feature list synchronized.

| Validation | Local result |
|---|---|
| Windows actual browser candidate: TC-BV2-002, TC-BROWSER-008/011/019/061 and TC-FILE-OPEN-005 | **6 PASS, 0 FAIL, 0 SKIP**, 36.0 s, source stable, runner receipt emitted. |
| CI plan selected TC-BV2-002 | B and N both selected, no native selection gap. |
| Native dry-run TC-BV2-002 | Schema/action traceability checked, **UNRUN** as native execution. |
| `qa_ui_auto audit --gate` | PASS; F-BROWSER-1 still 264/295 required controls; existing uncovered controls remain. |
| Changed-file Rust formatting, `git diff --check`, `pnpm check:refactor` | PASS; full-tree fmt baseline has 104 vendored IronRDP hunks, zero non-vendor hunks. |
| `cargo test --lib windowing::origin::tests --locked` | **2 PASS, 0 FAIL**, 2634 filtered out; existing compiler warnings. |
| Isolated Windows QA release | PASS: built com.taomni.app.qa; `native_build.py --release --check` returned `reusable: true`, `reason: inputs match`, no changed inputs (631.9 s). |
| Actual Windows Native TC-BV2-002 | **1 PASS, 0 FAIL, 0 SKIP**, 32.7 s, source stable, actual execution receipt. |

Candidate B report: `qa-ui-auto-report/browser-v2/windows-browser/run-20261227-185607-835048500/`; `summary.md` SHA-256 `1af3a549cb76836993231c0ac582d8e101bc1566089091092d33738faa22376c`, `summary.json` SHA-256 `bd5135e584f802a75d3fdd036c6e2d27bd7805864ca467c28113514d3189944c`; checked against `receipt-run-20261227-185607-835048500` (exit 0). Native dry-run has no execution receipt. Source and test changes were present before the candidate browser run; the two checkpoint commits do not retrospectively turn it into a matching hosted release receipt.

Actual N report: `qa-ui-auto-report/browser-v2/windows-native/run-20261227-190443-034712900/`; `summary.json` SHA-256 `b2c77e71bad9f07e97c6c56823bdb0e8773d72bca86d9c328d23a2f02346fb7c`, `summary.md` SHA-256 `b7860f91414202edfd2e9904f438002e4237d1effc7889f09f89b469480eebb0`; both match `receipt-run-20261227-190443-034712900` (native runner exit 0). QA binary SHA-256 `3c68dd795e364268173e91f50ba0006b215605adea31dd0b2309ab0bf09810da`, source fingerprint `63c70558922e2baea92f56c4c6712370d8147cc168a75a4b91c50dc9b856caa0`. The owned native driver returned normal cleanup and the actual local draft/proxy setting assertions passed. This case does not independently measure site egress. The follow-up unchanged-source native regression batch completed below.

### Actual Windows Native retained regression batch (before TASK-01H)

- **9 PASS, 0 FAIL, 0 SKIP**, 341.6 s, actual native execution, exit 0; source identity stable. Cases: TC-BROWSER-005, 006, 008, 020, 046, 061, 073, 074 and TC-FILE-OPEN-005. These cover restart/recovery, explicit and application proxy routes, fail-closed error/retry, local document retention, independent direct routes, background identity review, redacted credentials, accepted/refused upstream authentication, and local HTML resource isolation.
- Report: `qa-ui-auto-report/browser-v2/windows-native/run-20261227-190543-155072400/`. `summary.json` SHA-256 `3606cac3e078df8bf226aa49c08deb7b9c1fdb20d91ae62048bbb5f9c627c5d3`; `summary.md` SHA-256 `70e46eee4617943f713e9b10e41370545b0bb3439451b22b1a16541dca7fe949`. Both match actual runner receipt `receipt-run-20261227-190543-155072400`.
- QA release SHA-256 `3c68dd795e364268173e91f50ba0006b215605adea31dd0b2309ab0bf09810da`; source fingerprint `63c70558922e2baea92f56c4c6712370d8147cc168a75a4b91c50dc9b856caa0`. This is the pre-extraction baseline, not post-extraction or other-platform evidence. No production profile or system host configuration was changed.

The 00A real upgrade and historical signature/catalog evidence remain missing. The user confirmed that no historical signed fixture or old QA directory is available and instructed us to retain the gap and continue independently implementable work. 00A is BLOCKED until suitable historical artifacts and the final Core-only upgrade verification are available; this is not a waiver of acceptance, dependency or authorization gates. G-CEF-01 still requires signed isolated PoC, secured platform evidence and approved numeric performance thresholds; do not start full plugin product delivery before that gate.

## 2026-12-27 · TASK-01H preparatory egress library extraction

- Implemented `src-tauri/crates/taomni-egress-forwarder/` as a workspace library with explicit borrowed direct/proxy routes and a fixed redacted error identifier; Core continues to own route resolution and maps failures to the existing retryable browser error envelope. The legacy Windows/native and Linux call sites use this adapter. Reserved-address validation is shared with browser admission. No transport, authorization, lifetime, failure/fallback or forwarding behavior is intentionally changed.
- Compared the moved sources: upstream and limit implementations are unchanged; HTTP forwarding only rebinds the shared reserved-address check; prior unit assertions are migrated with route/error type changes, and a reserved-address parity test plus Core error-envelope test are added. New library depends only on the existing shared routing/HTTP crates and already pinned ordinary dependencies. Lockfile adds only the new local package and changes the Core dependency; no third-party version changed.
- Windows `cargo test -p taomni-egress-forwarder --offline`: **12 PASS, 0 FAIL** (11 migrated tests plus reserved-address parity). `node scripts/modular-boundaries.mjs`, `pnpm check:refactor`, changed Rust file format and `git diff --check` PASS. Whole-workspace `cargo fmt -- --check` still exits 1 with 104 vendored IronRDP hunks and zero non-vendor hunks, unchanged from baseline.
- The previous matching release's verified binary is preserved under ignored local QA staging `qa-ui-auto-report/_local/bv2-legacy-qa/taomni.exe` with the recorded pre-extraction SHA-256. The new build had already invalidated the old adjacent QA identity record; this snapshot is **only** an archived binary matched by the earlier actual receipts, not a reusable QA launch identity or a historical signed upgrade fixture.
- Core platform integration `cargo test --lib browser::platform:: --locked --offline`: **87 PASS, 0 FAIL**, 2539 filtered; includes the adapter error-envelope assertion. Repeated locked/offline shared-library tests: **12 PASS**. Transitive `cargo tree` (181 entries) contains no Tauri, Wry, Core or plugin dependency.
- The first candidate release build was rejected by `native_build.py` because tracked deletions were committed during compilation, changing build-input provenance. It was rebuilt on the stable committed extraction `18d86c345ab7882054fb12b8ba6a013a2500ea04` (351.1 s) and the isolated QA release identity check returned `reusable: true`, `reason: inputs match`, no changed inputs. Do not count the rejected build as evidence.
- Post-extraction actual Windows Native TC-BROWSER-006, TC-BROWSER-073 and TC-BROWSER-074: **3 PASS, 0 FAIL, 0 SKIP**, 144.7 s. Report: `qa-ui-auto-report/browser-v2/windows-native-egress/run-20261227-192533-606186900/`. `summary.json` SHA-256 `bf23a6e81290cf13b889bf44306bd8d7c24e980271d018950500c0b3204d1ad2`; `summary.md` SHA-256 `6f51f891799dc55edcb998ba16bc78651eb20dd69aea81038e929b343dd7491f`; match `receipt-run-20261227-192533-606186900` (exit 0). Source stable, fingerprint `9a8f5d1e0c7641681e57df33bbe0ea9c2a478ff76fc63ce9922e4c50c73fd2fa`, QA binary SHA-256 `c2e151b2885d6065bd106326a979e035c1bf96d416dcd64ce2c6f07be651ca34`.
- No new YAML is needed for the internal extraction; macOS-only 075/076, Linux and hosted validation remain UNRUN. Local extraction is IN_REVIEW, not DONE.
