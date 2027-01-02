# Taomni repository guidelines

Taomni is a Tauri 2 desktop workspace with a React 19/TypeScript frontend, a Rust core and independently released modules.

## Find the owner

- `src/` holds desktop layouts, components, Zustand stores, IPC clients in `lib/` and browser mocks in `stubs/`. `mobile-web/` builds separately. Rust core code lives in `src-tauri/src/`.
- Keep module code in `src-tauri/plugins/<slug>/`. Modules may use `taomni-plugin-api` and approved shared crates in `src-tauri/crates/`. A module must never depend on the core crate or another module.
- Core owns the registry, renderer host, lifecycle, permissions, profile leases, scoped Vault services and backup coordination. Under `<app-data>/plugins/<slug>/`, `active.json` selects a version in `versions/`. Uninstall removes versions and `runtime/`. Disable and uninstall preserve `data/` unless the user confirms permanent deletion.
- Follow the [manifest schema](src-tauri/crates/taomni-plugin-api/schema/module.schema.json). Frontend-only renderers need no native host. Use `minCoreVersion` for a minimum core release. Change `coreApiVersion` only for a breaking contract.
- Keep manifests, registry entries, permissions, migrations, backup fixtures, platform/signing matrices and browser/native coverage in sync. For core changes update compatibility contracts and core-only regression selection.

## Code and local checks

Use Node 22, pnpm 10 and Rust 1.94+. See [native prerequisites](README.md#requirements) and [development commands](README.md#development). Install with `pnpm install`.

- Use strict TypeScript, two spaces, double quotes, semicolons, PascalCase components and camelCase functions. Use Rust 2024, snake_case and rustfmt.
- Aim for 200–500 physical lines. Review boundaries above 500. Cap new or extracted files at 800, including tests and scripts. Never grow oversized files or compress code to fit. Justify [exceptions](scripts/source-file-size.mjs) and record follow-up work in the [refactoring record](docs-issue/refactor-p0-p5-implementation-20261021.md).
- Extract one responsibility with typed inputs, state, effects, cancellation and cleanup. Preserve public APIs, IPC, persistence, stale-result guards, retries and assertions. Avoid circular dependencies and reverse imports into facades.
- Before committing run `pnpm check:refactor` for contracts, dependency boundaries, size and UI lint. Keep the UI lint baseline empty. `pnpm build` also type-checks and builds mobile and desktop frontends. Build affected module renderers separately with their production Vite configs.
- From `src-tauri/`, check Rust formatting with `cargo fmt -- --check`.

## Desktop UI

Read [UI-STANDARD](docs-feature/ui-standard/UI-STANDARD.md) and [enforcement](docs-feature/ui-standard/ENFORCEMENT.md) before editing shell, module, detached window or overlay UI. Identify controls, rule IDs and §9 exceptions. Register deviations there and cite IDs in designs and PRs.

- Reuse `src/components/ui/`, theme tokens and window-local `src/lib/appDialogs.tsx`. Preserve content styling and the original target of asynchronous decisions. Packaged renderers use `src-tauri/crates/taomni-plugin-api/frontend/ui/`, translated labels and host React. Include shared code and styles in signed build source checks.
- Verify keyboard completion, IME, focus return, busy/disabled/error states, both themes, font-size endpoints and window ownership. Follow the [macOS matrix](.agents/skills/qa-ui-auto/references/macos-ui-compatibility.md) for AppKit menus, window controls and shortcuts. Preserve terminal Control signals. For shortcuts record the platform chord, focus context, menu accelerator and visible result. Check editable fields, IME and duplicate dispatch. Verify OS key delivery and native window controls separately from WebView events.

## Network and downloads

- Offer the Settings proxy by default, a separately persisted feature proxy, and direct mode. Reuse Settings UI and backend resolution. Direct mode bypasses system/environment proxies. Report proxy failures without direct fallback.
- Keep one background task per artifact across view changes. Restore progress on reopen. Show connection, download, verification and final status with actionable errors. Always show bytes received. Show total and percent when known, indeterminate progress otherwise.
- Support explicit cancellation and resume across restarts. Stop network I/O on cancellation. Keep safe partials separate, validate Range/Content-Range and report any restart. Verify available checksums before atomic replacement. Test these paths with native networking.

## Tests and qa-ui-auto

Use the [qa-ui-auto skill](.agents/skills/qa-ui-auto/SKILL.md) for case design and verification. Local validation includes unit, contract, static, formatting, dependency and build checks. For **any plugin** needing local QA, follow the [isolated plugin QA procedure](.agents/skills/qa-ui-auto/references/local-plugin-qa.md) for local builds, disposable QA signatures, matching QA Core verification and local native exercises. Keep production profiles, keys and release assets separate. Use [GitHub workflows](qa-ui-auto-tests/ci/README.md) for hosted coverage and release gates. Only the GitHub release workflows may sign and publish production plugins. Never promote, re-sign, upload or catalogue a local QA artifact as a production asset.

### Scope and focused tests

- Before editing, identify intended changes and [behaviors to preserve](.agents/skills/qa-ui-auto/references/regression-protection.md). Trace shared callers, state and IPC consumers. Check the baseline for risky paths. Reproduce defects before fixing when possible and keep a regression that exposes the failure.
- Colocate `*.test.ts` and `*.test.tsx` with frontend code using Vitest, jsdom and Testing Library. Run `pnpm exec vitest run <path>` without `--` before filters, `pnpm test` for all Vitest tests and `pnpm test:tools` for Node script contracts.
- Use Rust `#[cfg(test)]` modules and `cargo test --lib <filter>` from `src-tauri/`. Add integration scenarios to [tests/integration/](src-tauri/tests/integration/) and run `cargo test --test integration <filter>` in CI. [Live SSH tests](src-tauri/tests/README.md) require explicit opt-in and environment credentials.

### Executable cases

- In the same change, update or add [`cases/TC-<id>-<slug>.testcase.yaml`](qa-ui-auto-tests/cases/) for each changed user workflow or native boundary. Follow the [authoring guide](.agents/skills/qa-ui-auto/references/authoring.md). Specify stable `id`, `covers`, `fixtures` and `modes`.
- Register exact IDs in [policy](qa-ui-auto-tests/ci/policy.yaml) and required prerequisites in [dependencies](qa-ui-auto-tests/ci/dependencies.yaml). Sync the [feature list](qa-ui-auto-tests/feature-list.md) and regenerate [test IDs](.agents/skills/qa-ui-auto/references/testid-catalog.md) when controls change.
- Exercise real entry points and assert observable results, side effects, cancellation, failure and recovery as applicable. Never weaken assertions to pass a regression. Desktop renderer changes require a changed case mapping [`ui_standard` IDs](.agents/skills/qa-ui-auto/references/ui-standard-verification.md) to requirement steps. For internal changes needing no case edits, explain why and identify retained coverage in the PR.
- Before product review, run the [qa-ui-auto development contract check](.agents/skills/qa-ui-auto/SKILL.md#development-time-case-contract) locally on committed changes against the base branch. Inspect uncommitted changes separately. Run the catalog audit and plan CI for the affected case IDs. Use `--native-release` when a release build is required.

### Hosted runs and evidence

- Use browser cases for renderer behavior. Require native evidence for real IPC, disk, processes, dialogs, clipboard, OS input, IME, windows and WebView-specific risks. Use isolated `com.taomni.app.qa` builds and disposable data. Keep native execution serial within each test environment.
- Run affected cases before product review. Include `ui-contract` for UI changes. For new features, UI refactors and component upgrades, also run the complete [crash-regression suite](qa-ui-auto-tests/ci/crash-regressions.md) in browser and native modes with a matching QA release binary for native. Every reported crash needs a regression asserting content and lifecycle alongside `assert_no_runtime_errors`.
- [Platforms](.github/workflows/qa-ui-auto-platforms.yml) runs on `workflow_dispatch` (including explicit release QA) and `schedule` (pull-request and push QA triggers are disabled). It adds `crash-regression` and `ui-contract` to `selected`/`impacted` runs by default. On workflow versions that support `exact_cases`, a manual `selected` run with `exact_cases=true`, explicit `case_ids` and empty `features` and `tags` skips adding both tags. Run any required suites separately.
- Scheduled runs cover the signed module packages themselves; selected and all scopes build the required `signed-*` packages in-run. Native shards wait only for the signed artifacts named by their own capabilities and ignore unrelated cancelled modules.
- After each manual GitHub Actions dispatch, review your queued, pending and running workflows for this task. Cancel your obsolete or duplicate runs, confirm the outcome and record the IDs. Preserve independent coverage, other contributors’ runs and completed evidence.
- Download shards as they finish. Check `passed` and gaps in `ci-summary.json` against `selection.json` and each shard’s `summary.json` and `runner_receipt.json`. Verify source SHA, case digest, runner, build, platform and mode. Report passed, failed, skipped and unrun cases and any capability gaps.
- Plans, audits and dry runs provide no [execution evidence](.agents/skills/qa-ui-auto/references/verification.md). Preserve failures, rerun affected cases after fixes and use the latest matching results. Missing, stale, skipped or failed required checks block completion. Isolate unrelated failures only with baseline evidence.

## Changes and releases

Use focused Conventional Commits. PRs explain behavior, link issues/designs, list checks and platforms, and include UI screenshots. Resolve applicable CI failures before merge.

- From v0.6.15 every Core release requires native x86_64 and aarch64 bundles for Windows, Linux and macOS. Require all six signed updater targets from the same source before promotion. Publish stable plugins for every supported target, verify native payload architecture and preserve unaffected catalog entries. Never relabel binaries across architectures.
- [Release QA](qa-ui-auto-tests/ci/README.md#optional-release-qa) is opt-in. Default to `qa_mode=none` and `qa_blocking=false` on builds and promotions. Do not separately dispatch or wait for UI cases unless requested. Keep development checks, nightly runs, installer checks and all release verification mandatory in their existing scopes.
- Choose `smoke` for the Linux shell and native startup, `crash` for crash regressions or `full` for both modular profiles, UI contracts and RDP performance. Full QA requires a signed roster from the tested SHA. Only `qa_blocking=true` makes QA success a publication prerequisite. Public website cases need separate authorization.
- Use [version tooling](scripts/bump-version.mjs). Match each Cargo version to its own manifest (core `package.json` or plugin `module.json`) and sync `src-tauri/Cargo.lock`. Regenerate workflow choices with `node scripts/gen-workflow-choices.mjs` when module eligibility changes.
- [Release Bundle](.github/workflows/release.yml) carries forward the verified signed catalog for core-only releases. Joint releases build both asset sets in one draft. Keep module packages outside installers. Publish `latest.json` only after updater signature verification.
- Use [single](.github/workflows/release-modules.yml) or [batch](.github/workflows/release-modules-batch.yml) workflows for module-only releases. Build every declared platform, preserve unrelated entries and frozen `legacyUpgrade`, increment catalog sequence and upload `.taomni-plugin` packages, `.minisig` signatures and `SHA256SUMS` before signed `modules.json`. Update the latest core release catalog.
- Close [G1–G11](docs-feature/taomni-modular-split-design.md) (§5.0 and §13.4) only with per-gate GitHub receipts binding source SHA, runner image, package identity and raw artifacts. Verify the fixed macOS core/host identity and retain Gatekeeper results. Record Windows Authenticode and run downloaded hosts with Defender enabled. Main permits unnotarized macOS apps and unsigned Windows installers. Module, catalog and updater signatures remain mandatory.
- When explicitly evaluating G5, add `case_ids=TC-RDPS-PERF-01-performance-budget` and `modular_rdp_p95=true` to the [full profile run](qa-ui-auto-tests/ci/README.md#trigger-and-select). This raises the input-to-frame p95 limit from 65 ms to 130 ms for modular releases. Record the measured p95, limit, first graphics, frame rate, bandwidth and sample completeness.
