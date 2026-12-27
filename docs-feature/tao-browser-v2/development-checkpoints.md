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
