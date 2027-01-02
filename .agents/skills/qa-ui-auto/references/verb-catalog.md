# qa-ui-auto verb catalog

Step verbs available in `*.testcase.yaml`. Browser implementations live in `scripts/qa_ui_auto/steps/`; native dispatch lives in `native_steps.py`. Schema acceptance does not imply native support. Before a new native build, run the selected case with `--mode native --dry-run` to check supported verbs. Dry-run does not prove execution or every argument's semantics.

> Read this when authoring or modifying testcases. Verbs not listed here are not allowed; the schema validator will reject them.

Format reminder: every step is a **single-key map**. Two valid forms:

```yaml
- click: '[data-testid="qc-submit"]'                  # short form when only the selector matters
- click:                                              # rich form
    selector: '[data-testid="qc-submit"]'
    modifiers: [Control]
```

Placeholders: `${cfg.x.y}` resolves from `qa-ui-auto.config.yaml`; `${env.X}` from environment.

`click_craft_canvas_text: {contains: Post, name: pdf-post-note}` uses native
input on the unique matching label in a Craft canvas screenshot. It accepts the
same language and optional region as `assert_craft_canvas_text`. The case
directory retains the screenshot, crop and OCR data. Verify the result of the
action in a following step.

`craft_canvas_paste: text` verifies the isolated runner's OS clipboard and
sends one Paste shortcut to the focused Craft iframe. The fixture stays on the
clipboard for the WebView's asynchronous read. The case verifies the resulting
canvas text or saved document.

## Navigation & timing

`tao_real_provider_expanded: {scenario: images}` is native-only and requires
`tao_real_provider` plus `observe_tao_provider`. It drives actual Windows file
selection (cancel and choose), uploads synthetic PNG/JPEG/WebP, then requires the
real provider to read unpredictable digits and colors absent from the prompt.
At most three chat requests; upload errors other than explicit expired/401/403
credentials fail. Inputs, completion metadata, sanitized stages and screenshots
remain under the run root. Only the local Windows chooser title is supported.

The same verb accepts `code` (4 requests; safe independent Python oracle,
TypeScript/SQL, actual OS Copy, Mermaid, Chinese code), `options` (5; model/mode,
thinking, usage, actual web and read-url sources), `actions` (3; explicit local
citation, reject/approve, exact disk bytes and undo), `lifecycle` (4; edit branch,
Stop/Continue with raw copied prefix), `persistence-prepare` and
`persistence-verify` (1 each, around YAML's normal native restart/unlock),
`attachments` (1; chooser/reuse/remove/delete/invalid-file recovery),
`document-files` (2; real code/PDF-only random content), `archive` (1; native
Markdown/ZIP bytes, import and ancillary panel lifecycle), and `concurrency` (2;
actual background stream plus independent draft). Each preserves failure traces,
usage by request and sanitized stages. Cancelled/failed usage may be unknown.
No model code is executed: Python arithmetic uses a restricted AST interpreter.
All scenarios require the real native fixture/observer, enforce their request
limit and allow early success only for explicit invalid credentials. Windows
chooser scenarios declare their platform boundary in YAML.

`observe_tao_provider: null` and `assert_tao_provider_outcome: {timeout_sec: 120}`
(optionally `require_success: true` rejects credential-invalid; required for the Agnes regression)
are native-only real-provider checks. Install before clicking Send. The observer
forwards the real Tauri transport and callbacks unchanged and does not read
request bodies, keys or response bodies. The assertion waits for invoke
completion and stopped generation; a nonempty rendered assistant reply without
errors passes. Only HTTP 401/403 or explicit key expiration plus a visible enabled
retry passes as `credential-invalid`; other errors fail. The outcome artifact
retains only counts, booleans, fixed categories and completion status.

`tao_real_provider_scenarios: null` drives real native UI after
`observe_tao_provider`: two turns recall a fresh synthetic token, locale changes
retain an unsent draft, regeneration retains the transcript, a new chat starts
empty, and Stop retains a partial commercial response without automatic retry.
It makes at most four paid requests, writes sanitized stage snapshots and native
screenshots, and ends early with an explicit `credential-invalid` result only
for the same 401/403/expired-key rule. Other failures remain failures. It observes
send/regenerate/continue/stop callback metadata without reading transport bodies
or replacing callbacks' arguments. Client Stop completion does not independently
prove server socket closure; loopback native cases own that assertion.

`tao_real_provider_documents: null` drives three real native requests after
`observe_tao_provider`. It checks an actual heading/table/fenced-code reply,
waits for the real native branch-clone callback and verifies context recall in
that branch, then checks independent original/branch history and drafts after
creating a separate conversation. The observer records clone command/status
metadata only. The same explicit credential-invalid rule applies; model-output,
clone, network and UI failures fail. History restoration here stays in the same
process; TC-TAO-HOME-004 owns restart persistence.

`reveal_project_tree_row: '[data-testid="code-workspace-tree-dir"][data-path="folder"]'` scrolls the real tree viewport until a lazy row is visible, without selection or activation, and saves raw offsets. File-open probes do the same preparation before the first measured pointer event.

`measure_workspace_file_open: {selector, expected, event: click|dblclick, label, require_highlight?: boolean, require_editor_reuse?: boolean}`
drives one real browser/WebDriver activation and passively records exact canonical
document publication, visible syntax highlighting and every animation-frame gap.
Content and highlighting each retain a 1500ms budget; every frame gap must stay
within 150ms through one second after highlighting. It never sets document text,
dispatches synthetic input, retries activation or discards initial slow frames.
`file-open-<label>.json` retains all frames and separate driver action time on
success and failure. Browser proves renderer/VFS behavior; native additionally
exercises the packaged WebView and real filesystem.
`require_highlight` defaults to `true`. Plain txt/log/csv cases explicitly set it
to `false` because those documents have no syntax tokens: exact visible canonical
content still has the same 1500ms budget, and every frame retains its 150ms limit
through one second after content appears. Existing JSON assertions remain strict.
For an outer workspace tab, preparation uses its real left/right scroll arrows
until the target is fully visible and hit-testable, without changing the active
document. This happens before the activation observer/CPU sample starts; raw
preparation geometry is retained separately in `tabPreparation`. The subsequent
activation is still sent exactly once and all original frame budgets apply.

| Verb | Args | Notes |
|------|------|-------|
| `open` | string URL **or** `{url}` | Navigates and waits for `domcontentloaded`. Auto-runs at step 0 if first step isn't `open`/`goto`. |
| `goto` | same as `open` | Alias. |
| `reload_window` | `null` or `{ready_selector}` | Browser/native: reload the current document and retain application storage. Supply the owning route’s selector for a detached window. Use this for store recovery; native `open` only acknowledges the already-launched app. This does not restart the OS process. |
| `module_execution_probe` | `{phase: block\|rejected\|restore\|recovered}` | GitHub Linux native only, with `module_signed_archive,module_execution`. `block`/`restore` apply/remove an owned noexec bind mount on exactly the installed hello version; teardown removes any remaining fixture mount. Observations require the actual kernel flag, stable permission-denied IPC/advice, unchanged signed bytes/active version/data, and successful real-host reads/writes plus writer lease after recovery. YAML selects no paths or commands. It does not establish deb/rpm/AppImage installed-location compatibility. |
| `assert_html_sftp_reads` | `1`, `2` | Native TC-BV2-OFFLINE-SFTP-001 only. Check the exact number of opens and complete read ranges reported by the case's in-memory SFTP endpoint. No external SSH host is needed. |
| `assert_html_local_assets` | `open`, `return`, `workspace`, `before-save`, `after-save`, `detached`, `explorer`, `refreshed`, `cancelled`, `reopened` | TC-BV2-OFFLINE-NAV-001, TC-BV2-005, TC-BV2-TRANSFER-001, TC-BROWSER-070/071 and TC-FILE-OPEN-005 only. Verify opaque frame geometry and actual CSS, PNG and SVG pixels in the owning WebView. The workspace and Explorer reports require one live loopback control and zero preview requests. Saving or refreshing advances the same owner. Cancellation keeps its generation. Reopening after close requires a new owner and later generation. Never read the opaque document or log a capability URL. |
| `assert_html_offline_policy` | null | TC-BROWSER-071 Native only. Verify that the selected, unmodified report rejects four retired grant fields through real Core IPC. Check the same tab, generation, path and preview remain current. Only verdicts leave the WebView. |
| `assert_cancelled_local_grant` | null | TC-BV2-005 only. Issue two distinct Core workspace grants for the fixture report, cancel each twice and check the exact stale-owner rejection before expiry. The retired issuer and open commands are independently rejected by TC-BV2-009. No supplied commands, paths or tokens. Both modes verify Core offline cancellation, denied extra authority, wrong instance/request, replay, stable reuse, reload rotation, stale close rejection, revocation of grants predating reload or close, fresh reopening and final cleanup. Native uses the actual main window IPC and token root. Browser also drives the typed owner and checks the VFS report, embedded CSS and PNG, offline CSP, replacement and cleanup. The WebView returns only boolean outcomes. |
| `assert_browser_profile_upgrade` | `startup` or `restart` | Windows and Linux X11 Native TC-BV2-UPGRADE-001/002 only. Linux needs an isolated loopback-only network, bwrap and WebKitWebDriver. A private PID namespace contains each writer. The two pre-V2 pages must prove independent writable local storage on their shared origin. Require an independent clean QA Release from TAOMNI_QA_BROWSER_V0613 or TAOMNI_QA_BROWSER_PRE_V2. The writer saves document choices, edits a draft and visits the controlled origin. The latter also opens and releases a real private session. On first candidate startup require staged evidence only and inspect the new ZIP, manifest and SQLite hot copy for excluded legacy rows, staged evidence and the portable member. The first restart must commit revision 1. The second must preserve the explicit Core change at revision 2. Check distinct driver-owned processes, ordinary identity and private cleanup, history, key, requests, plugin absence, WebView2 or WebKitGTK processes, mapped images and descendant samples. The three candidate records are `upgrade-startup.json`, `upgrade-restart.json` and `upgrade-restart-2.json`. No caller supplies a path, URL or script. |
| `prepare_browser_core_route` | `hash`, `query`, then `clean` | TC-BV2-009 with `reset_db`, `browser_core_only` and `browser_site` in that order. Stage one fixed retired detached URL in the current QA main window before `reload_window`. The old activeSideTab was transient, so the case models it as stale history metadata. Only Browser carries an inert previous preview group. The case cannot choose a URL, window ID, script or data directory. |
| `assert_browser_core_only` | `startup`, `after-hash`, `after-query`, `after-clean`, `finished` | TC-BV2-009, Browser and Windows/Linux Native. Check a fresh Home document, no online surface and a silent loopback receiver. Require the reviewed 48 handlers and two handoff handlers to be absent from registration before fixed empty IPC attempts can run. At startup and finish require exact command-not-found responses for a control and all 50 names. Native additionally checks the QA source and binary identity, isolated marker, application resources, owned windows, mapped images and process tree at observation times. Receipts in `core-only-*.json` cannot rule out transient child processes. |
| `assert_cef_surface` | Native `pair`, `notes`, `input`, `reading`, `second`, `restored` | TC-BV2-012 only. Consume a one-time pairing code from the isolated runner. Check the active tab, committed alias and actual canvas pixels including typed text. |
| `assert_windows_cef_prototype` | Windows x64 Native `startup`, `restart`, `osr` | TC-BV2-WIN-001 uses `reset_db`, `browser_cef_windows` and `TAOMNI_QA_CEF_WINDOWS`. Check the Core owner and retained marker across restart. Reconcile one externally authorized signed OSR launch, three independent pixel buffers, CEF input and teardown. |
| `assert_linux_cef_prototype` | Linux x86_64 Native `startup`, `restart`, then `package` (TC-BV2-010) or `engine` (TC-BV2-011). | Requires `reset_db`, `browser_cef_linux` and `TAOMNI_QA_CEF_LINUX`. Binds the actual isolated app, mapped WebKitGTK images and retained marker across a real restart. Reconciles the independently recorded signed Linux experiments against the current installer and observer sources. Package runs fresh volume controls. Engine requires separate matrix and desktop pins, the current QA binary, both reopenings and complete private service checks. Missing X11 mappings fail either case. TC-BV2-SDK-001 instead uses `reset_db`, `browser_cef_sdk`, `TAOMNI_QA_CEF_SDK` and final phase `sdk` to verify an explicit same-window open after normal closure, both isolated SDK recoveries and a separate signed cold switch against this release. Blank sessions never replace admission, display or supervision evidence. No program or URL comes from the case. |
| `assert_browser_residue` | `startup` or `restart` for Native TC-BV2-001. Windows and Linux Native TC-BV2-AGENT-OFF-001 accepts only `before-agent` and `after-agent`. | The two Agent phases also bind the isolated executable, compare its TCP listeners and check for unexpected windows, mapped CEF images or owned CEF children. The snapshots cannot exclude a transient process. The browser_residue fixture creates inert files in an empty, isolated QA module directory. A fixed read-only plugin_list call must return a disabled, entry-free placeholder for tao-browser. Check the original three file digests and the exact directory tree. Save residue-before.json and one redacted receipt per phase. This case does not install a legacy release. |
| `assert_vnc_key_helper` | `running` or `disabled` | GitHub Windows native, `TC-MODULES-055` with `module_signed_vnc_archive`. Match the installed host and helper to the signed package and check the core, host and helper ancestry in the Win32 process table. After disable, require both children to exit and the original core to stay alive. Save process identities and hashes in `vnc-key-helper-*.json`. |
| `assert_signed_mfa_lifecycle` | Phase from the schema | Native `TC-MODULES-103`. Observe the installed signed version, process lineage and replacement, writer lease, and the original account and counter in the module SQLite store. Writes `signed-mfa-lifecycle.jsonl`. |
| `assert_signed_module_lifecycle` | `{slug, phase}` | Native `TC-MODULES-107`–`115`. Observe signed module versions, desktop and host process identities, writer leases, and retained data across updates, handshake recovery, rollback, and uninstall. The remote desktop cases also record VNC connections, RDP certificate pins, or server listener and daemon state. Writes `signed-<slug>-lifecycle.jsonl`. |
| `replace_reviewed_backup` | `null` | Native TC-BV2-006. Verify the dialog shows the case-owned mixed copy and the exact filename has been entered. Check both source digests, then atomically replace only that disposable copy with an identity-only ZIP. No path, SQL or script argument is accepted. |
| `assert_document_policy_restore` | `before`, `cancelled`, `restored`, `previewed` | Native TC-BV2-006. Compare the profile generation, staged evidence, SQLite policy, unrelated sentinel and original archive digests. `replace_reviewed_backup` records `before-replace` internally. Standalone verification must preserve the current profile and session without staging. Only mixed restore may advance the generation. Reject any Browser import or raw bookmark. Record the five observations in `core-document-restore.jsonl`. No caller-supplied paths or SQL. |
| `assert_signed_mfa_backup` | Phase from the schema (`initial`, `archive`, `ready`, `restored`, `reopened`) | Native `TC-MODULES-104/105/106`. Verify signed MFA package hashes, writer lease, live host ownership, v2 ZIP pairing (`databases/vault.db` + `plugins/mfa/data/mfa.db` without legacy `mfa.db`), automatic relaunch process replacement, retained locator/bytes, and restored HOTP continuity. Writes `signed-mfa-backup.jsonl`. |
| `assert_signed_mail_host` | `idle`, `folder-tree`, `folder-changes`, `running`, `imap-search`, `imap-flags`, `imap-source`, `imap-delivery`, `pop3-delivery`, `pop3-sync`, `pop3-saved`, `pop3-reopened`, `pop3-retained`, `archive-published`, `archive-cleaned`, `cache-cleared`, `outbox-queued`, `outbox-retained`, `outbox-sent`, `responses`, `contact-saved`, `contact-retained`, `contact-deleted`, `attachment-saved`, `attachment-reopened`, `disabled`, or `{phase: imap-prefetch, subject_prefix, count}` | GitHub native, Mail cases with `module_signed_mail_archive`. Match the installed host to its signed package and record the Mail writer lease. The POP3 phases verify UIDLs and original bytes in the module database during sync and after disable. The archive phases verify the signed commands for scan state, publication, cleanup and cache clearing. The `imap-account-created` and `imap-account-synced` phases verify the receipt and module database for a newly saved account, and verify sync leaves a single live copy. The Outbox checks the same SQLite draft through module disable and delivery. Address-book phases trace the same contact UID in the module database through disable, reopen and deletion. The attachment phases verify module-owned bytes and the IMAP fetch count across two viewer opens. The responses phase matches the two SMTP envelopes and message bodies to the selected invitation and IMAP receipt request. The prefetch assertion adds the matching fixture requests over one IMAP connection to `signed-mail-*.json`. |
| `assert_signed_redirector_bridge` | `pending` or `disabled` | Hosted macOS native. Observe the installed signed host and bridge, upstream launcher, both private sockets, journal and writer lease while the original desktop stays open. |
| `redirector_installer_fixture` | `change` or `restore` | In TC-MODULES-082, change or restore one byte of the isolated module installer. Record its hash, signed package identity and absence of the system app. |
| `assert_signed_sockscap_host` | `idle`, `running` or `disabled` | Native only. Record the SocksCap writer lease and signed-package identity after installing, importing a link or disabling the host. |
| `sockscap_resource_fixture` | `alter` or `restore` | In TC-MODULES-084/085, change an isolated module resource or restore its original signed bytes. |
| `assert_signed_windows_capture` | `unstaged`, `running`, `disabled` or `uninstalled` | In TC-MODULES-085, record integrity and signed helper ownership. On disable, verify process exit, relay closure and cleanup of the recovery journal. After uninstall, verify version and runtime removal with the original configuration digest. |
| `show_sockscap_section` | `upstream` or `test` | Browser and native. Click the requested toggle if it starts collapsed. On macOS, close the setup guide through its button if the guide appears. |
| `module_marketplace_probe` | `{phase: source\|no-download\|downloaded\|installed\|rejected}` plus lifecycle phases from the schema | Native only. Source sets the fixture's signed catalog URL. Other phases inspect HTTP requests, SHA-256, the verified cache and the active version pointer. New-module phases verify persisted notice and dismissal state before any package transfer. |
| `module_upgrade_probe` | `{phase: preflight\|pending\|repeat\|after-first-install\|vnc-retained\|rdp-pins-retained\|rdp-sessions-retained\|rdp-legacy-restore-applied\|legacy-restore-applied}` | Native only. Checks legacy SQLite rows, retained files, module directories and journal entries. TC-MODULES-027 checks the VNC session journal on the installed 0.5.10 profile. TC-MODULES-056 checks the RDP import receipt, saved live certificate, retained RDP sessions and pending VNC records. TC-MODULES-058 checks a legacy backup applied to retained RDP data. Records `module-upgrade-observations.jsonl`. |
| `module_download_probe` | `{phase: start\|advance-background\|cancelled\|recovered\|proxy-failed\|finish\|completed\|forgotten}` | Native only; requires `module_download`. Starts only a fixed case-owned loopback transfer through production IPC. Settings owns cancel/resume/removal. Observes exact partial/completed bytes, SHA-256, HTTP disconnect, Range, passive recovery and proxy failure without fallback; retains `module-download-observations.jsonl` and origin requests. YAML cannot choose URLs, paths, bytes or commands. `start`/`finish` are fixture actions, not result checks. |
| `module_signed_probe` | `{phase: installed\|enabled\|disabled\|invalid\|uninstalled\|tamper-frontend\|restore-frontend\|seed-data\|retained\|installed-data\|deleted}` | Native only; requires `module_signed_archive`. Observes fixed production `plugin_list` and `hello/ping`, actual version/active pointer and the retained signed original. The two fault phases edit only the exact installed frontend in the verified disposable QA profile, retaining/restoring its original signed bytes. `seed-data` creates one fixed opaque business-data fixture only after trusted inactive installation; it never writes registry state, pointers, keys or code. The three data observations assert original bytes, exact data-only locator and actual native retention/deletion status. YAML cannot choose commands, keys, identities, paths or scripts. Installation and lifecycle changes use the real Settings UI; missing/mismatched official artifacts fail. Retains `official-module-observations.jsonl`. This does not establish plugin snapshot/restore, OS signing, Gatekeeper, TCC or noexec. |
| `module_backup_probe` | `{phase: seed\|disabled-archive\|retained-archive\|unchanged}` | Native only; requires `module_signed_archive` and `module_backup_data`. `seed` creates fixed inactive hello business input, including an open committed WAL. Other phases read native registry and the exact current manual job, independently verify v2 ZIP inventory, all hashes, schema/job/generation, standalone SQLite rows and unchanged source DB/WAL/file bytes. Cannot choose commands, paths or contents. Uses the real Settings UI for lifecycle and backup; does not establish applied restore or live-host snapshot protocol. |
| `module_live_backup_probe` | `{phase: write-first\|first-archive\|write-second\|second-archive\|after-restart}` | Native only; requires `module_signed_archive`. Fixed declared `hello/write` commands create real host business input. Checks independently read both distinct UI-started archives, hashes, standalone SQLite rows, source main/WAL preservation, profile generation and actual writer OS locks; restart reads the real store. YAML cannot choose commands, values, paths or state. Covers running prepare/snapshot/release; does not establish encrypted MFA migration or applied restore. |
| `module_restore_probe` | `{phase: write-original\|running-archive\|disabled-archive\|retained-archive\|write-mutated\|reject-password\|stage\|staged\|restored\|restart-persisted\|ui-ready\|ui-restored}` | Native only; requires `module_signed_archive`. Fixed real hello business input; independent exact manual ZIP/hash/SQLite and paired Vault/MFA observations. Original stage phases use fixed production `backup_stage_restore` with known credentials and a separate `native_restart_app`. `ui-ready` checks original archive, mutated live data, current generation and password rejection without staging; `ui-restored` also requires the actual `native_confirm_restore_relaunch` observation. Rejects changed archives, early apply, wrong generation and activation changes. No YAML-selected commands, paths, credentials or bytes. Does not establish an independently hosted MFA plugin. |
| `native_confirm_restore_relaunch` | `null` | Linux, Windows and macOS native with the directly owned QA WebView bridge. Clicks the visible enabled restore confirmation once, observes staged success and disabled duplicate confirmation, and records the original process exit code. Inspects the successor's listener owner, PID, creation time, executable and exact QA paths before attaching to its existing WebView. Retains the result in `native-restore-relaunch.jsonl`. Teardown uses the recorded process identity. LLDB-owned launches are outside this probe's scope. |
| `assert_headless_profile_blocked` | `null` | Native `TC-MODULES-009`. Launches the active QA application's headless entry on the isolated profile. Requires the profile-in-use error, exit status 1, no listening endpoint, and a responsive desktop. The MFA upgrade entry must reject a different executable while the original desktop remains responsive. Records `desktop-mode-lease.json` and the contender's log. |
| `browser_download_barrier` | ready, hold, release | Native TC-BROWSER-052. Hold and release a real download across an independent host write. |
| `assert_download_barrier` | held, published | Native TC-BROWSER-052. Pause/resume through the UI for managed GET. Windows holds the original response at the fixture, verifies a single active engine task without pause and checks for replay after publication. |
| `browser_confirm_generic_leave` | `switch` or `close` | Windows and macOS require a single generic warning for this browser_site loopback origin and the declared intent. Linux probes beforeunload directly. |
| `browser_complete_route` | `custom` or `app` | Native only. For the two registered TC-BROWSER-006 edits, WebView2 requires its controlled rebuild review. macOS WKWebView must show one source-bound rebuild review for the original live view and requested mode; act only on that exact app presentation. WebKitGTK applies a complete live route without a destructive warning. A missing required review, unexpected warning, stale dialog, or unsettled preference fails. Subsequent original fixture traffic is a separate requirement. |
| `native_restart_app` | `null`, `{macos_browser_exit_count: N}` for exactly N controlled origins on macOS, `{expect_exit_confirmation: {title, message, confirm_label}}`, `{preserve_dirty_drafts: true}`, `{expect_generic_browser_leave: true}` for controlled Windows/macOS browser_site exit warnings, or `{verify_mode_lease: true}` | Native only. Uses the production window close path, waits for normal application/storage shutdown and released driver ports, then restarts the run-owned QA application with the same isolated profile. Does not reset fixtures/reseed storage, delete tabs, reload or use kill as successful shutdown. `null` preserves existing behavior: any confirmation fails. `expect_exit_confirmation` requires one newly opened visible dialog matching the exact title, message and confirm-button label, with one visible enabled confirm button, then calls `session.click` once on `[data-testid="confirm-dialog"] [data-testid="confirm-dialog-confirm"]`. `preserve_dirty_drafts` explicitly approves one visible `[data-testid="viewer-close-dialog"]` by clicking its `[data-testid="viewer-close-keep-draft"]` action, preserving recovery drafts without writing disk bytes. Missing, pre-existing, mismatched, intercepted or additional prompts fail; uncertain input is never replayed or replaced by a synthetic click. `native-application-restarts.jsonl` retains expected/observed dialog, click attempt/request/error, verified closure, normal shutdown and before/after session ids (macOS has a constant protocol id and requires a different owned process PID instead). `verify_mode_lease` is used by TC-MODULES-009. Between desktop sessions it starts the headless entry on the run-owned profile, verifies that a competing desktop exits with the mode lease error, and retains `headless-mode-lease.json`. The original case deadline remains active; WebView input is not physical OS pointer proof. |
| `assert_offline_lifecycle_authority` | `main` or `detached` | TC-BV2-OFFLINE-RESTART-001 only on Windows, Linux X11 or a private GNOME Wayland Native desktop. Require a real dirty report. On Linux the initial main document can have the exact URL `tauri://localhost` without a trailing slash. Still require the top window, the expected label and the same active dirty tab before each IPC. Send a fixed invalid operation to exit, restart and MFA restart. Require stale approval in main. Also pass an unissued download ID to the exit installer and require resource refusal. The detached editor must receive owner denial for all four calls. Verify the same draft, owner and source digest and save only the outcomes. |
| `native_restart_app` with `discard_offline_report` | `{discard_offline_report: main\|detached, expect_exit_confirmation: {title, message, confirm_label}}` | TC-BV2-OFFLINE-RESTART-001 only on Windows, Linux X11 or a private GNOME Wayland Native desktop. Check the unique dirty fixture report, expected original window, tab ID and draft marker. Require a new single-document exit dialog and click its enabled Discard changes action once. Verify retained recovery data at the final application confirmation, normal app and WebView2 root exits on Windows and the new session. X11 requires two unique matches between the main client bounds and the verified application. On Wayland require the job-owned Mutter desktop without X11, the same profile, stable native window identities, process identities, main title, client size, focus and hit-tested close control twice before clicking the main titlebar once. On both Linux paths wait for the app and its WebKit storage processes before relaunch. No free-form path or action is accepted. |
| `wait` | seconds (number or `"3s"`) | Hard sleep; use sparingly. |
| `switch_window` | `{selector, timeout_sec?, close_with?, activate_wayland?}` | Browser/native. Enumerates real app-created pages/WebViews and selects the one containing the CSS selector. On native Wayland only, optional `activate_wayland: true` brings the selected window to the foreground through the private Mutter broker and rechecks its handle and selector. Use only for a deliberate user switch. Never use it to prove automatic focus. Optional `close_with` clicks a control once in the source window and requires that window to disappear before selecting the target; a native `no such window` response is accepted only with this observed closure. Never creates a synthetic window or replays an uncertain click. |
| `wait_for` | selector string **or** `{selector, timeout_sec?, state?}` | `state` ∈ `attached/detached/visible/hidden`, default `visible`. |

`wait_for.timeout_sec` supports 0.5–300 seconds for observable long-running work (for example PDF performance baselines); it never resets or extends the case wall-clock budget.
| `screenshot` | filename string **or** `{path, selector?, full_page?}` | Saved under `qa-ui-auto-report/<run>/<TC-id>/`. |

## Mouse

| Verb | Args | Notes |
|------|------|-------|
| `click` | selector string, `{selector, modifiers?, position?, force?}` or `{selector, activate_windows}` | Browser/native modifiers include `Alt/Control/Meta/Shift/Mod`. `Mod` chooses Meta on macOS and Control elsewhere. Native sends synchronized W3C keys and pointer input. A native position uses a hit-tested CSS-pixel offset from the padding edge and supports an unmodified click. Force is browser-only. In native Windows cases, `activate_windows: true` brings the unique QA window matching the current title and executable to the foreground before clicking. Use it before opening a focus-sensitive dialog. |
| `dblclick` | same as click | |
| `middle_click` | selector string | Browser/native: real middle-button input; verifies tab auxiliary-click routing when paired with a close result assertion. |
| `right_click` | same as click | Native supports selector only; rich click options are browser-only and fail explicitly. Windows/macOS use W3C right-button input. Linux X11 uses one balanced OS click on the executable/profile/title-verified QA window to avoid WebKitGTK's W3C non-left release bug; stable hit-testing still applies, no click is replayed, and `native-pointer-clicks.jsonl` records session/selector/transport/outcome. This Linux path explicitly rejects unsupported Wayland rather than falling back to leaking button state. Use before `assert_menu_items`; `click_menu` supports an exact visible label in native mode. |
| `hover` | selector or `{selector, macos_system_pointer?}` | Set `macos_system_pointer` for CSS hover and native tooltip checks. The macOS runner locates the QA executable’s WebArea and moves the CoreGraphics cursor to its hit-tested control. |
| `mouse_wheel` | `{selector, deltaY?, deltaX?}` | Browser/native: moves to the element's hit-tested point and sends real wheel input (`deltaX`/`deltaY` nonzero integers within ±1200). Native uses a W3C WebView wheel action; case assertions own the observed scroll or protocol result. |
| `mouse_path` | `{points:[{selector, dx?, dy?, steps?, pause_ms?}, ...]}` | Browser/native pointer moves relative to each element's centre. Pair with `mouse_button` to inspect an active drag. |
| `mouse_button` | `down` or `up` | Browser and Linux/Windows native: hold/release the left mouse button across steps, using the same native `mouse` input source as `mouse_path`. Native down requires a preceding `mouse_path`, resolves its position in the same input request and retains observed DOM input in `native-mouse-input.json`. Native release/failure clears input sources. macOS bridge does not retain pointer state across requests; restrict such native cases to Linux/Windows. Case teardown closes the isolated browser/session after an assertion failure. |
| `drag_to` | `{from, to, from_position?, to_position?, modifiers?, macos_modifiers?, macos_appkit?}` or `{from, by:{dx, dy?, steps?}, modifiers?, macos_modifiers?, macos_appkit?}` | Target-based drag preserves optional `{x,y}` element offsets (Playwright `source_position`/`target_position`, browser-only). Offset mode moves from the source element's center by CSS pixels without scrolling a target into view; `to` and `by` are mutually exclusive. Modifiers accept Control/Alt/Meta/Shift/Mod; macOS may override through `macos_modifiers`. Browser holds keys during actual pointer movement; native scrolls endpoints into view, hit-tests them and releases W3C input sources on completion. For default gestures such as text selection, `macos_appkit: true` sends an unmodified drag to the run-owned macOS AppKit window and requires trusted WKWebView mouse-down/up. Cases assert the selection or other result independently. The AppKit transport exercises WebKit's default action within the QA window. Physical pointer delivery requires separate evidence. |
| `drag_path` | `{selector, points:[{x,y}, ...]}` | Browser-only multipoint pointer drag; 2–256 finite element-relative points, within its bounding box. Sends real mouse down/moves/up, releasing on failure. Use for freehand drawing/selection; assertions own geometry/content results. |
| `assert_explorer_files` | `{state}` | Browser/native read-only full-tree SHA256 and empty-directory oracle for the disposable `explorer_files` fixture. Registered states: seeded/trash-seeded/copied/moved/renamed/trashed/restored/permanent/external/recursive/drag-folder/drag-breadcrumb/drag-tree/partial. Requires an unchanged 500ms observation interval. Linux native trashed additionally reads freedesktop trashinfo and hashes its payload independently; browser observes only IndexedDB VFS. Retains `explorer-files-observations.jsonl`; no operation is performed by this assertion. |
| `os_file_drag` | `{selector?, phase: enter\|over\|drop\|leave, paths?: string[]}` | Browser/native on all three platforms. **Synthetic event entry, not a real OS/file-manager gesture.** Enter/drop require nonempty absolute paths; over/leave may omit them. Browser dispatches bubbling HTML5 `DragEvent` + `DataTransfer` `text/uri-list` with percent-encoded file URIs. Native settles `window.__TAURI__.event.emitTo({kind:'Webview', label: window.__TAURI__.webview.getCurrentWebview().label}, 'tauri://drag-' + phase, payload)` by starting once through `/execute/sync` and polling a private Promise result slot (WKWebView has no `/execute/async` route), reaching App.tsx's production `onDragDropEvent` forwarding. Non-leave payload is `{paths,position:{x,y}}`, where physical position = actual hit-tested CSS point × devicePixelRatio; native leave payload is exactly null. No mock handler, direct import IPC or product QA hook. Omitted selector uses the body hit point; native leave needs no DOM target. Selecting `code-workspace-tree` requires a genuinely blank hit outside every `data-tree-kind` row; absent/ambiguous/hidden/offscreen/occluded targets fail instead of silently dropping elsewhere. Appends transport, paths, geometry, DOM status samples and synthetic provenance to `os-file-drag.jsonl`, including transport failures; no retry after uncertain delivery. Case assertions own the import/highlight result. |
| `terminal_drag_selection` | `{selector, direction?: forward\|reverse, modifiers?}` | Browser/native, three platforms. The selector identifies the terminal pane; its active search highlight locates a first-column output marker. Drags between 4 CSS px before the highlight's left edge and 2 px inside its right edge; optional Control+Shift exercises block selection. Native W3C input uses the interactive xterm root as element origin, since the highlight ignores pointer events. macOS dispatches packaged WebView events and does not prove OS mouse input. Records geometry in `terminal-selection-drags.json` and releases input sources on failure. Pair with exact selected-text assertions; the action itself does not establish selection correctness. |
| `native_click` | `{selector}` | Native Linux/X11 only. Activates the exact test executable window and sends W3C pointer actions through its packaged WebKitGTK session; testcase assertions own the postcondition. |
| `native_window_drag` | `{selector, dx, dy, y_fraction?}` | Native Linux/X11 only. Identifies the exact QA executable window, normalizes its geometry away from screen edges, sends physical X11 pointer down/moves/up at a fraction of the target's height, and independently reads window displacement and unchanged dimensions. Restores geometry and releases the pointer on failure; appends raw before/after observations to `native-window-drags.jsonl`. |
| `native_pointer_drag` | `{selector, from:{line,column}, to:{line,column}, modifiers?}` | Native Linux/X11 only. Resolves CodeMirror line/column positions through read-only DOM geometry, then sends a real modifier-aware W3C pointer drag to the packaged WebKitGTK session. The verb records geometry/transport only; testcase assertions own selection and edit postconditions. |
| `native_save_reader_lock` | `{path, selector, equals, max_ui_ms}` | Native Windows only, report-root scoped. Holds a real reader without DELETE sharing, presses Ctrl+S, requires a pending atomic write, navigates Home/Workspaces within the explicit UI budget while the lock remains held, then releases and verifies exact saved bytes. Always releases the handle and retains timing/failure evidence. |
| `native_set_writable` | `{path, writable}` | Native Linux only. Toggles owner-write permission for a path inside the current retained report root and records mode metadata; used for deterministic real-write failure/recovery evidence. |
| `host_write_file` | `{path, text}` or `{path, copy_from}` | Writes UTF-8 text or copies exact binary bytes to simulate an external edit. Both paths stay inside the current report root, and the destination directory must already exist. Records before and after SHA-256 values for the destination. |
| `host_open_files_in_running_app` | `{paths, timeout_sec?}` | Native only. Spawns the verified QA executable with report-root-scoped file paths under the active isolated profile environment and requires the secondary process to hand off and exit `0` within `timeout_sec` (default 20s). Appends process exit and timing evidence to `native-open-files-handoff.json`; case assertions own the UI/document postconditions. |
| `native_clipboard_owner` | `{action, text?}` | Native Linux/X11 only. Drives an out-of-process X11 CLIPBOARD selection owner. `grant` takes the selection with `text` (postcondition verified by an external read); `deny` replaces it with an owner that advertises standard text targets but rejects their conversion, causing an immediate real OS read failure; `suspend` retains the timeout-based unresponsive-owner fault; `resume` restores the last granted text; `release` terminates it. Teardown always kills the owner and records that the host selection was replaced - it is deliberately not republished, because an X11 selection needs a live owner and faking a restore would leak a process. |

## Native screenshot boundaries

| Verb | Args | Notes |
|------|------|-------|
| `native_screenshot_scenario` | `{scenario, format?, secs?}` | Isolated debug QA app only, Linux/Windows/macOS. `scenario`: `capture`, `capture-fidelity`, `scroll`, `scroll-manual`, `colors`, `pin-tools`, `pin-arrangement`, `overlay-copy`, `record`, `recorder`, `recorder-cancel`, `pin`, `freehand`, `hotkey`, `ocr-redact`, `controls`, `full-recorder`, `escape-entry`, `x11-compositor-bypass`. `escape-entry` opens the overlay through the production entry with no pointer interaction, requires the overlay to own keyboard focus on open (X11 `_NET_ACTIVE_WINDOW` plus toolkit state and renderer `document.hasFocus()`), sends exactly one real OS Escape, and requires the overlay to close with the main window visible again and no leftover capture windows; the same result carries three display samples (before open, after open, before the key) that must be identical, so a refused activation is distinguishable from a display reconfiguration. A missing pre-key focus is a failure; the scenario never retries after a click. `x11-compositor-bypass` is X11 Linux only (an Xvfb CI desktop qualifies; Wayland is unavailable): it asserts the live `_NET_WM_BYPASS_COMPOSITOR == 2` atom read with xprop while the overlay is fullscreen, requires the X screen size and every display scale to stay identical across four samples (before, after open, during repaint, after close), records `fractionalScaling` from the real compositor DisplayConfig scales and per-display scale factors (`false` marks the fractional-scaling path as not exercised rather than failing), and both scenarios read the same display sampler. `full-recorder` verifies whole-display capture hides controls when no safe position exists, finishes through the production hotkey route, decodes the GIF preview and cleans up; OS key delivery belongs to `hotkey`. `current-window` verifies the menu and real Alt+A from a focused session-modal input on Windows: both start unselected, DOM dragging selects the requested region, native window visibility and captured pixels preserve the modal, and Escape resets then exits. `controls` drives the current-window menu and real scroll start/finish/cancel, checks native boundary/control geometry and compares the stopped output with the retained original page. `record`, `recorder` and `recorder-cancel` require `format: gif\|mp4`. `recorder-cancel` clicks Cancel during a real recording and checks that the app releases capture and cleans up the temporary output; only `record` accepts `secs` (1–8, default 3). Settles Rust IPC asynchronously on every WebView. `pin-arrangement` opens two real pins from known PNG files, saves a note through the pin UI, verifies tiling/native geometry or the Wayland combined board, checks independent original-file ownership and closes the windows; it needs no screen-capture portal or OS input injection. `capture-fidelity` checks native row fixture pixels; `ocr-redact` requires real Tesseract language data and verifies OCR/redaction undo/redo plus clipboard export. Opens real child windows and verifies real captures, OS clipboard pixels, decoded clip frames against retained original scene pixels (per-run nonce/frame id and ordered timing), full stitched-page pixels against the retained original including text/shapes/seams, pin cleanup or OS hotkey. Timing is anchored to each original state's actual visibility interval, not just its draw instant; a real held source is separated from unexplained missing motion, with both raw/unexplained gaps reported. Media frame count/change alone cannot pass; originals, expected/actual/difference PNGs and per-frame comparison JSON use process-unique names to survive app restarts between cases. Saves the full result even on failure. Child-window DOM input is renderer automation, not physical pointer evidence; scroll/hotkey use OS injection. `freehand` draws a fixed concave contour with real OS pointer input, drives public Pin and Copy, compares original interior RGB and exact interior/exterior alpha (only a 2px contour-edge band is excluded), and verifies actual native pin displacement/topmost/survival/cleanup. Linux topmost requires a successful read of the actual X11 `_NET_WM_STATE_ABOVE` atom; the potentially stale GTK/Tao cache is retained as diagnostic data, not substituted for window-manager evidence. Permission/capability failures stay failures. |

## Terminal rendering fixture

| Verb | Args | Notes |
|------|------|-------|
| `terminal_rendering_probe` | `null` | Browser/native QA only. Requires three visible real terminals with identical WebGL config. Enters an alternate-screen fixture without backend input, retains two static ASCII/CJK/box-drawing header PNGs, clears/repopulates the shared atlas through the third real addon, and provokes page merges using bounded test-only page sizes. Repaints only the siblings' last row so a full redraw cannot conceal stale glyph vertices. Compares original/actual header pixels (4x4-block maximum channel difference ≤14), exact buffer text, unchanged geometry and session/terminal identities; requires actual page-removal events. Saves raw PNGs/differences and `terminal-rendering.json` on failure. Restores atlas limits and alternate-screen state in cleanup. This controlled library failure is not a claim to reproduce a particular physical GPU/lock-screen fault. Production bundles have no renderer-reference seam. |

## Keyboard

| Verb | Args | Notes |
|------|------|-------|
| `fill` | `{selector, value, method?: paste}` | Replaces field content. Explicit `method: paste` requires nonempty text and selects all, writes and independently reads back the clipboard, then pastes once: Chromium clipboard + keyboard in browser mode; real OS clipboard + OS Ctrl+V/Command+V in native mode. Use it for complete source that would trigger per-character editor auto-completion. It fails on clipboard/input errors, never falls back to DOM/store/file writes, and retains the fixture on the isolated runner clipboard to avoid racing asynchronous paste; `fill-paste.jsonl` records native delivery, while case assertions verify actual editor/disk results. Omit the method to retain normal fill or clear an input. Native Linux password fields require exact value retention. If WebDriver string input changes shifted characters, the driver pastes through the OS clipboard, verifies the field and restores the prior clipboard text. |
| `type` | string or `{text, selector?, delay_ms?}` | Types into the current focus or focuses `selector` before typing. Browser cases can set the interval between keys with `delay_ms`. Prefer `fill` for ordinary inputs. |
| `send_keys` | string or `{text, selector?}` | Types into the current focus or the given selector. |
| `terminal_input` | `{selector, text, submit?}` | Dispatches standards-based text input to xterm's helper textarea, then optionally submits with a separate Enter key. A text-free Shift key cycle first resets xterm’s stale keypress suppression state. This exercises xterm `onData`, the product input path, and the real PTY while avoiding hidden-textarea key synthesis differences in Windows Chromium/WebView2. It is renderer/WebView automation, not physical OS keyboard evidence. Wait for `data-terminal-ready="true"` first. `verify` (`{selector, regex, timeout_sec?=10, attempts?=2}`) polls that selector's text / `data-terminal-text` after each dispatch and re-sends the whole input while it does not match — Windows OpenSSH/ConPTY intermittently drops part of a pty write, a retry interrupts the failed probe with Control+C and clears the unfinished shell line with Control+U before re-sending it. Recovery applies only between verified attempts; it does not change a first attempt or an unverified draft. The testcase's own assertion still owns the outcome. |
| `native_terminal_burst` | `{sessions: 24, repeats: 3, timeout_sec: 180}` | Linux/macOS native QA release only: opens 24 real local PTYs through Sessions controls, switches all tabs in both directions, verifies anchored echo output at one and 24 sessions, then runs three 2MiB producers. Passively observes the existing Tauri callbacks without replacing message content, replaying or swallowing errors. Requires continuous unique IPC indices and the exact POSIX payload SHA-256 between unique markers, a visible end line and ten subsequent commands after every burst, then closes all tabs. Retains raw callback streams, console errors, registry tails and independent producer receipts on failure. No retries or reduced workloads. This is a functional native IPC regression, not a matched performance comparison; Windows ConPTY screen-update semantics need a separate oracle. |
| `compose_text` | `{selector, text, during_key?}` | Browser-only composition lifecycle; optionally dispatches one composing key before committing text. Never substitutes for native IME evidence. |
| `assert_labelledby_text` | `{selector, equals}` | Browser/native. Resolve the control’s aria-labelledby references in its document and compare their combined text. |
| `set_viewport` | `{width, height}` | Browser-only: resize the current Playwright viewport to inspect responsive UI and popup clipping. |
| `assert_linux_browser_sandbox_launch` | `null` | Linux/native only. Corroborates an isolated, fixed offline renderer launch, the live ordinary window and the independent fixture server log. Unknown host qualification fails instead of passing. |
| `native_linux_html_origin` | `default`, `custom`, `none`, `invalid` or `slow` | Only TC-FILE-OPEN-009 on Linux, macOS or Windows (legacy verb name). Linux requires a private X11 display/session bus; macOS requires authorized Accessibility and the run-owned isolated process. Opens the active document's scope control, enters only the fixture's own loopback origin and confirms the exact GTK, AppKit or owned Windows TaskDialog prompt. Checks the scope before and after. Other platforms retain their existing steps. |
| `native_keep_linux_sandbox_blocked` | `null` | Linux native only. Requires owned QA PID and its exact GTK sandbox alert. Verifies focus on Keep blocked and cancels via accessibility. Cannot approve or address another process. |
| `native_keys` | `{selector, keys, transport?, focus_target?, focus_prechecked?, ready_selector?, ready_timeout_sec?, ready_stable_sec?, require_keydown_prevented?}` | Requires the selector to own focus. `focus_target: true` first focuses it through WebDriver and then verifies ownership; use this when a platform click does not reliably transfer DOM focus. Default `transport: x11` injects XTest keys through Linux/X11 and identifies the Taomni window. `transport: webdriver` uses W3C actions in the platform WebView (Windows/Linux), not OS-level input. `ready_selector` is polled after input setup and immediately before delivery; `ready_stable_sec` additionally requires the same element and markup to remain stable. `require_keydown_prevented` observes each keydown after event dispatch and proves it was consumed. `focus_prechecked: true` is limited to a testcase that asserted focus immediately before a driver fault; it omits WebDriver probes/event collection and records that limitation. `focus_target` and `focus_prechecked` are mutually exclusive. Testcase assertions own the postcondition. |
| `native_ime_keys` | `{selector, expected_engine, keys}` | Native Linux/X11 only. Injects physical XTest keys through the named configured fcitx5 engine and records an observation artifact; testcase assertions must verify the committed result. |
| `native_editor_performance` | `{selector, keys, max_p95_ms, capture_text?, label?}` | Native packaged app only. Injects at least five ASCII keys through W3C WebDriver actions and records keydown-to-CodeMirror-DOM-mutation latency. `keys` accepts a single-char array or a plain string typed character-by-character. `capture_text` (default true) also records per-key rendered text; set it false for multi-megabyte documents so the O(N) textContent probe does not inflate the measured latency. `label` names the per-invocation artifact `native-editor-performance-<label>.json` so repeated measurement groups accumulate instead of overwriting. The artifact also records the next animation frame as a diagnostic, but does not gate on it because a frame requested from CodeMirror's mutation observer is one frame later than the paint containing that mutation. Fails when p95 exceeds the supplied guardrail. |
| `blur` | selector | Removes focus from a control by calling `HTMLElement.blur()`, dispatching the real blur/focusout events. Use it to commit a blur-committed field (clamped number inputs, rename/name fields) because a synthesized Tab does not move focus on the macOS in-process bridge (and WebKit keeps focus when a non-focusable preview is clicked). Assert the committed value afterwards. |
| `press` | key string **or** `{key, macos_key?, selector?}` | E.g. `Enter`, `Control+Shift+F`. `Mod+X` maps to `Meta+X` on macOS and `Control+X` elsewhere for intentional Cmd/Ctrl equivalents. `macos_key` overrides `key` on the Mac host; explicit `Meta` is Command, `Alt` is Option, and `Control` remains Control (including terminal signals). Match current platform keymaps and macOS conventions; see [shortcut contract](macos-ui-compatibility.md#shortcut-test-contract). A selector sets DOM focus without clicking/activating. Native uses WebView key actions (macOS: synthetic events), not physical OS shortcut evidence. Use a separate action and postcondition for menu accelerators, OS Edit and focus traversal. |
| `select_option` | `{selector, label?, value?}` | At least one of label/value. Opens an application combobox and clicks the matching visible option. Native HTML selects use the existing value and change-event transport. |
| `upload_file` | `{selector, path}` | Hooks into a file input. |

## Assertions

| Verb | Args | Notes |
|------|------|-------|
| `assert_visible` | selector | Browser/native. Waits for a nonzero layout box and visible CSS visibility; attachment alone is insufficient. |
| `assert_file_open_bytes` | `{path?\|selector?, remember?, same_path_as?, equals?\|sha256?\|absent?, timeout_sec?}` | Browser/native. Requires `file_open_files`; exact UTF-8/SHA256/absence read-only oracle confined to its root or a DOM-observed controlled viewer temp. `remember` retains that observed path for post-close absence. `same_path_as` requires a fresh selector observation matching an earlier label before comparing live bytes. Browser reads IndexedDB VFS; native independently reads host bytes, never viewer IPC. Retains file-open-byte-observations.jsonl. |
| `replace_preview_file_fixture` | `{file, copy_from}` | Browser only. Replaces an existing file with the exact bytes of another file seeded by `file_open_files` in the same VFS fixture. Models a separate write while an editor holds the original revision. |
| `assert_craft_ribbon` | `wordcraft\|gridcraft\|deckcraft` | Browser only. Clicks live ribbon tabs, opens File via the compact menu and checks the default New and Open requests at the sandbox boundary. |
| `assert_wordcraft_view` | `editor\|file\|view-tab\|layout-tab\|home-tab\|review-tab\|reading\|landscape` | Browser only. Reads the active sandboxed WordCraft view and page geometry after input. |
| `assert_wordcraft_layout` | `{page_count?, caret_page?, paper_pt?, blank_pages?, page_numbers?, zoom?}` | Browser only. Checks the active WordCraft canvas page count, caret page, paper sizes in points, blank parity pages, section page numbers or zoom factor. |
| `assert_wordcraft_state` | `{story_kind?, selection_text?, dialog?, find_replacement?, comments_count?, comment_texts?, comment_absent?, track_changes?, revisions_count?, revision_texts?, part_texts?, block_texts?, table_cells?, dirty?}` | Browser only. Reads WordCraft document and UI state, including the text entered in the Find and Replace dialog. `part_texts`/`block_texts` are substring checks over header/footer/textbox parts and body blocks respectively. |
| `click_wordcraft_page` | `{page, x_pt, y_pt, action?} \| {balloon}` | Browser only. Uses the visible WordCraft page rectangle or comment balloon rectangle to send a Playwright click or double-click. |
| `assert_pdfcraft_state` | `{name?, page_count?, dirty?, page?, selected_pages?, target_pages?, organize?, composer_open?, palette_open?, quick_tool?, zoom_percent?, fit?, layout?, dialog?, dialog_open?}` | Browser only. Reads the active PdfCraft document and checks canvas state after an input step. Page numbers start at one. |
| `click_pdfcraft_page` | `{page, x, y, action?}` | Browser only. Uses the actual visible page rectangle to send a Playwright click at the requested fractional position (`action: double` double-clicks, e.g. to select a word). Page numbers start at one. Both fractions are between zero and one. |
| `drag_pdfcraft_page` | `{page, from: {x, y}, to: {x, y}}` | Browser only. Drags between two fractional positions on one visible PdfCraft page with real Playwright mouse events (text selection, redact marks, hand-tool panning). |
| `assert_wordcraft_paragraph` | `{index, text?, left_indent_pt?, line_multiple?, style?, align?, run?}` | Browser only. Reads the indexed body block from the active WordCraft document. Checks exact paragraph text, style, alignment, indent, line-spacing multiple or run character formatting. |
| `assert_gridcraft_editor` | `{cell, text}` | Browser only. Waits for the active GridCraft cell editor to hold the exact address and in-progress text. |
| `assert_gridcraft_state` | `{active_sheet?, sheet_count?, active_cell?, selection?, autofilter?, charts_count?, chart_kinds?, tables_count?, table_names?, pivots_count?, pivot_ranges?, dialog?, dialog_tab?, find_what?, find_with?, message_text?, dirty?}` | Browser only. Reads GridCraft workbook and UI state (`docInspect`, `uiInspect`, and `pivot.list`) without mutating the workbook. `message_text` is the modal message dialog text (for example the macro warning) or null. |
| `assert_gridcraft_cell` | `{cell, sheet?, text?, value?, formula?, style?, merge?, picture?}` | Browser only. Reads a single GridCraft cell via read-only `cell.get` and asserts its formatted text, value, formula, style fields (`style` maps dotted paths such as `align.h` or `font.bold` to expected scalars), merge range, or embedded picture subset (`{mime, alt, bytes}`). |
| `click_gridcraft_pivot_field` | `{field}` | Browser only. Clicks the named field checkbox inside GridCraft's right-hand PivotTable Fields pane and confirms its assignment toggled. |
| `activate_gridcraft_sheet` | `{sheet}` | Browser only. Activates the named worksheet via `sheet.activate` (the sheet-tab click, including mid-edit pointing at another sheet). |
| `click_gridcraft_cell` | `{cell, control?, button?}` | Browser only. Clicks the centre of a cell on the active sheet with a real pointer event (also how formula pointing picks a reference). With `control: true` the click carries the platform command modifier, appending a new formula argument instead of replacing the pointed reference. `button: right` sends a context-menu click. |
| `drag_gridcraft_cells` | `{from, to}` | Browser only. Drags between two cell centres on the active sheet with real Playwright mouse events. |
| `assert_deckcraft_file_view` | Boolean | Browser only. Waits for File to open or close in the active DeckCraft canvas. |
| `assert_deckcraft_slide` | `{count?, selected?, layout?, notes?, texts?, editing?}` | Browser only. Reads the active sandboxed DeckCraft presentation after input. Slide positions are one-based. Each item in `texts` must occur in a drawing on the selected slide. |
| `assert_deckcraft_state` | `{tab?, transition?, animations_count?, animation_effects?, shapes_count?, has_connector?, has_picture?, selected_shapes?, selected_box?, showing?, show_slide?, show_step?, master_view?, dialog_open?, media_count?, dirty?, format?}` | Browser only. Reads DeckCraft slide, animation, transition, shape geometry, Slide Show, Master View, and text-format state without mutating the presentation. |
| `select_deckcraft_tab` | `{tab}` | Browser only. Opens the compact DeckCraft tab menu and clicks the named ribbon tab. |
| `click_deckcraft_gallery` | `{kind: transition\|animation\|layout\|shape, target}` | Browser only. Clicks a visible DeckCraft ribbon gallery item (transition, animation, slide layout, or shape tool) and confirms the UI state changed. |
| `drag_deckcraft_slide` | `{from_x_pt, from_y_pt, to_x_pt, to_y_pt}` | Browser only. Drags across the active DeckCraft slide in slide points using Playwright mouse events. |
| `choose_deckcraft_file` | `{path}` | Browser only. Presses Enter on the active DeckCraft file-pick command and supplies the local file to Playwright's browser file chooser. |
| `choose_session_export` | `{trigger, step}` | Browser only. Click a session import menu entry and give the real chooser the verified CSV or Taomni JSON download from the specified earlier `assert_download` step in the same case. Reject missing or changed bytes. |
| `assert_download` | `{trigger, filename, contains?: string[], artifact?: export kind, office?: {xml?, attributes?, slide_count?, slides?}}` | Browser only. Clicks the real export control once, waits for an actual Playwright download, retains the file, asserts filename/nonempty/required bytes and records SHA256. `office` applies the XML and slide checks from `assert_office_package` to the downloaded bytes. Optional `artifact` checks include PDF/Word media quality, the edited Visio PDF page and editable diagrams.net geometry. |
| `storage_fixture` | `provider`, `connection`, `offline`, `online` | TC-STORAGE-015 uses the browser-only second provider. For TC-STORAGE-017, connect a browser preview account or validate the loopback account, then inject/clear an isolated outage. Never contacts a live service. |
| `assert_storage_quiet` | `null` | TC-STORAGE-017. Compare consecutive animation frames, adjacent status geometry, labels, focus and live mutations. Native samples 600 s and checks both projects against actual loopback activity. Browser samples short and long fixture probes then exercises injected conflict, authorization and cancellable transfer states. Emits only aggregate counters and booleans. |
| `assert_storage_scopes` | `baseline`, `restarted`, `first-space`, `second-space`, `reopened` | TC-STORAGE-016 native only. Compare non-secret binding IDs, parent, protection and auto flags against the original in-memory snapshot across cold starts. Only counts and booleans are recorded. |
| `assert_no_runtime_errors` | `null` | Browser/native, all platforms. Fails on uncaught exceptions, unhandled promise rejections, the production React root error diagnostic or `[data-testid="app-crash"]`. Ordinary console warnings and handled service errors remain diagnostic. Browser observations span the case including reloads; native observes the current document, so place a checkpoint before and after reload/navigation. Missing monitoring fails. Saves raw observations in `runtime-errors.jsonl` before asserting, including failures. Does not establish OS process survival by itself; retain functional postconditions and native lifecycle assertions. |
| `assert_not_visible` | selector | Browser/native. Waits until hidden or absent, including mounted nodes with `display:none` or `visibility:hidden`. Use `wait_for` with `state: detached` when DOM removal is required. |
| `assert_text` | `{selector, contains, timeout_sec?}` | Polls `text_content` and `data-terminal-text` (xterm canvas fallback). |
| `assert_text_equals` | `{selector, equals, timeout_sec?}` | Browser/native: requires exactly one DOM match and exact `textContent`, preserving whitespace. No substring or terminal-buffer fallback. |
| `assert_items` | `{selector, equals: [string, ...], attribute?, timeout_sec?}` | Browser/native: exact ordered list of all matching DOM textContent values (or named attributes). Checks missing, extra, duplicate, reordered and changed items. For editor contents select `.cm-line` and include empty trailing lines; for virtualized documents use disk assertions for full content. |
| `assert_pattern` | `{selector, regex, timeout_sec?}` | Browser and native; polls Python regex against element text (terminal buffer fallback for `terminal-pane`). Use anchored output assertions to distinguish shell output from command echo, and await shell readiness before typing. |
| `assert_count` | `{selector, min?/max?/equal?}` | Browser/native. Pick at least one bound; checks current count, including hidden matches. Wait for readiness separately. |
| `assert_solid_text_contrast` | `{selector, minimum}` | Browser/native. Measures WCAG contrast on solid CSS surfaces. Set optional `composite_ancestors: true` to include translucent backgrounds and ancestor opacity through the opaque backing layer. Visible gradients and blend/filter effects require pixel evidence. Raw observations are saved in `contrast.jsonl`. |
| `assert_element_geometry` | `{selector, min_width, min_height, hit_height?, min_count?, same_width?, icon_size?, tolerance?, viewport_margin?}` | Browser/native, all platforms. Reads every matched element's actual rectangle and first SVG icon; checks minimum dimensions, optional equal widths and icon size (default tolerance 1 CSS px, maximum 2). Hidden matches fail minimum dimensions. Optional `hit_height` measures the number of viewport CSS pixels that hit the element along its vertical centerline at the current zoom. Optional `viewport_margin` requires every rectangle edge to remain inside the viewport by that many CSS pixels. Retains raw values in `element-geometries.jsonl`, including failures. Wait for readiness separately. |
| `assert_url` | URL substring | |
| `screenshot_reference` | `{selector}` | Browser-only: retains the decoded original PNG from one loaded image before export/unmount. Reads only image metadata/bytes into QA state and saves `screenshot-mask-original.png`; never injects pixels into the app. Requires Pillow. |
| `assert_screenshot_mask` | `{selector, crop:{x,y,width,height}, polygon:[{x,y},...], watermarked?:boolean}` | Browser-only: decodes the exported PNG and independently masks the retained original with the testcase's fixed crop-local physical polygon. Exact nonboundary interior/exterior alpha and fixed lossless RGB tile thresholds; 2px edge-only tolerance. Optional `watermarked:true` instead requires at least 20 changed interior pixels and at least 75% unchanged interior background, retaining the exact alpha checks. Retains original/expected/actual/difference/metrics on failure too. Does not prove OS capture, clipboard or native window effects. |
| `assert_menu_items` | `[label, label, ...]` | Browser/native. After `right_click`; checks each label visible inside `[data-testid="context-menu"]` using substring matching. |

## App-specific helpers (use these instead of inlining selector chains)

`native_folder_dialog: {action: choose|cancel, path?, trigger?}` operates a
system folder chooser in native mode. `trigger` clicks that selector through the
real driver while the OS helper waits for and operates the owned dialog, then
joins the click response before returning. This also supports modal dialogs that
hold the WebView response until they close. Without it, the chooser must already
be open. `choose` requires an existing directory
inside the current QA report. It verifies that the chooser belongs to the QA
executable and uses OS input/accessibility on Linux X11, Windows and macOS;
records ownership, action and failures in `native-folder-dialogs.jsonl`.
The testcase must separately assert the returned path and mounted directory.

`show_explorer_preview: null` is browser/native and idempotent: it reads the real
visible active Explorer preview, clicks that Explorer's `explorer-cmd-preview`
toolbar once only when hidden, then requires it visible. Preserves narrow overlay
behavior; never sets preferences/store or forces a wide viewport. Failed/uncertain
input is not replayed. Retains before/after visibility and click count in
explorer-preview-visibility.jsonl.

`native_file_dialog: {kind: save|open|folder, action: choose|cancel, path?, trigger?, title?}`
uses the same owned OS chooser transports for real plugin-dialog file saves,
file opens and export-directory choices. Default titles are `Save as`,
`Select file to open` and `Select save directory`. Save requires a fresh absolute
file path with an existing parent inside this run; open/folder require an existing
file/directory. Arbitrary paths, symlink escape and overwrite acceptance are
refused. Cancel may optionally type a fresh run-owned filename before cancelling,
so the case can prove that exact destination was not published; it never accepts
an overwrite. It never stubs IPC or assigns a dialog result. Optional `trigger` is
clicked once while the helper operates a modal sheet; records native-file-dialogs.jsonl.

`native_paste: {selector}` requires the exact editor to already own focus and
sends one actual OS Ctrl+V (Linux/Windows) or Cmd+V (macOS) to the exact QA
executable. Uses X11/Mutter/Win32 input/System Events; permissions/ambiguous
ownership fail, with no synthetic ClipboardEvent fallback. Seed the real OS
clipboard with `host_clipboard` first and assert content/disk afterwards.
On X11 when the window manager explicitly lacks `_NET_CLIENT_LIST_STACKING`,
only an already active managed window is eligible. Check its XID, PID and
exact QA executable again after keyboard focus. A missing or ambiguous
foreground window, malformed list or change of owner aborts input.

`native_copy: {selector}` uses the same focused window and delivers Ctrl+C
or Cmd+C. Pair it with `native_paste` to verify a system clipboard round trip.
The transport is recorded in native-copy.jsonl.

`assert_markdown_artifact: {kind: source|pasted-image|html|png|docx|markdown|absent, path, source, timeout_sec?}`
is native-only, run-root confined and independent of viewer IPC. Checks saved
source hashes; pasted PNG pixels; HTML embedded image pixels; nonblank PNG;
DOCX ZIP/XML/media; Markdown relative asset resolution; or cancellation absence.
Requires `markdown_native` fixture; retains markdown-artifacts.jsonl.

`viewer_raster: {action: wheel, deltaY: nonzero integer -1200..1200}` moves to
the actual image-stage center and sends browser mouse.wheel/native W3C scroll.
`viewer_raster: {action: clipboard, kind: image|path}` independently reads the
fixed raster fixture's clipboard payload: browser ClipboardItem bytes or native
host clipboard/Pillow exact RGB pixels/path. No arbitrary paths, no synthetic
wheel events and no native-to-browser evidence fallback; requires file_open_raster.

`terminal_file_link: {selector}` uses the real terminal's active Find highlight
only to locate output, then sends one trusted Ctrl/Cmd-click at that hit-tested
point. It never calls openFile or terminal provider callbacks; testcase asserts
local viewer or SSH download-first guidance. Native uses packaged WebView W3C
pointer/key actions, not physical OS pointer evidence.

`html_preview_click: {target: next|external|spoof-invalid|spoof-valid|slow|security}`
requires `html_network_test`, computes a known fixture target relative to the
actual opaque iframe viewport and delivers one trusted pointer action. On macOS,
the in-process bridge cannot traverse opaque frames, so an exact-executable-owned
AXWebArea/CoreGraphics OS click is used; accessibility/screen permissions and
ambiguous ownership fail with no synthetic fallback. Other native platforms use
W3C input; browser uses Playwright mouse. No parent handler or state mutation.

`click_in_frame: {frame, selector, point?, macos_point?, windows_point?}` delivers one trusted pointer click
into a cross-origin local-HTML frame. Browser mode uses Playwright's frame
locator. Native uses the fixture-known frame-relative `point` because the
host cannot read an opaque frame. On macOS use `macos_point` when supplied for WebKit font metrics. For the local HTML frame, verify
its sandbox, geometry and hit target before dispatching one CoreGraphics
click in the QA application's WebArea. Windows uses `windows_point` when supplied,
checks the same sandbox, source and visible hit point twice, and sends one W3C
viewport gesture. The receipt omits the private source URL. Other native targets
use W3C input. In every mode require an observable postcondition after the click.

`assert_regular_store_continuity: record|compare` (TC-BROWSER-010, native) samples
only the application's one reset regular identity directory before and after normal
restart. Linux and Windows also compare the physical engine data directory. On macOS
only the application partition is measured, not a WK website store. The independent
origin must still verify the expected session/persistent-cookie pair. No cookie data
or engine files are read; reports contain no paths or IDs. On Windows the case additionally captures the prior offset of its application-owned SDK receipt and requires one normal release for the original site environment before the replacement regular binding. A shell exit, a stale mark or a cookie-file read cannot qualify.

`assert_html_system_handoff: cancelled|confirmed` is restricted to TC-BROWSER-008 with
`html_system_handoff`. Browser preview requires an actual zero/one original URL projection.
Native requires a live isolated app trace, zero attempts on Cancel and exactly one successful
non-intercepted platform handoff of the original URL on confirmation. Linux additionally
requires receipt by its run-local, network-free registered HTTPS recipient. Windows/macOS
verify OS API acceptance, not subsequent browser rendering. No global association is changed. The Linux check uses the same original read-only record and case directory created at setup, including when the CLI uses a relative report root; missing, replaced, oversized or differently owned evidence cannot pass.

`assert_system_open: {url, log?, count?}` counts external system-browser
dispatches for one URL: browser reads the stub's `window.__taomniExternalOpens`,
native reads the per-case `$BROWSER` recorder `log`. Browser evidence is a stub
projection, not an OS dispatch.

`save_download_path: {action: choose|cancel, path?, offer_media?}` answers the
original browser download offer. Browser mode uses the visible Save-as prompt.
Native cases must declare `offer_media: binary` (the registered original binary
response) or `html-utf8` (the Linux fixture's HTML attachment including its
charset). The expected English provenance caption comes from this same case's
live, owned loopback origin. Authors cannot supply a title, URL, or alternate
window. The existing OS owner, permitted destination and macOS AppKit sheet
checks still apply. Finding a chooser is not evidence that a request, file,
OS marker, or digest check succeeded; declare those original result steps.

`assert_browser_download: {path, sha256, size?, origin_marker?, timeout_sec?}` or
`{path, absent: true}` checks the browser-mode download projection (stub task
state, received/total bytes and actual SHA-256) or, natively, the real host
file bytes at `path`. Browser mode never writes the host file. Native-only `origin_marker:
${fixture.browser_site_origin}` additionally requires the published file's Windows
Zone.Identifier (Internet), Linux origin and SHA-256 xattrs, or macOS quarantine
flag read via Darwin `fgetxattr` on the same regular file descriptor used for
hashing. Missing or unreadable metadata is not a pass. The observer never sets
markers, opens browser profiles or treats a simulated browser task as OS proof.

`browser_site_click: {browser_selector} | {native_page, native_target, linux_shift?}`

On X11 a read-only AT-SPI helper has a dedicated, bounded single-object reply. Launch errors, exit/signal, timeout, malformed/duplicate fields or output noise are observation failures, not alternate ways to select a target. Only finite failure classes are recorded; raw provider output is never evidence. This does not add an input mechanism.
clicks a controlled `browser_site` target. Browser mode clicks the simulated
stub DOM control named by `browser_selector` (never OS input). Native mode
requires the active controlled page `${fixture.browser_site_origin}${native_page}`
to be ready on the native view slot and dispatches one OS pointer click
at the fixture-known CSS target center mapped
through the shell `browser-native-view-slot` rectangle and window geometry
(`browser-site-clicks.jsonl`); it never reads or queries remote WebView DOM.
Linux X11 uses `xdotool`. With `linux_shift: true` it holds Shift only for the single OS click and releases it even on failure. Other native platforms keep their ordinary click. macOS uses CoreGraphics after checking the QA WebArea. Windows checks the foreground QA process and hit-tested `TaomniBrowserHost`
child. For owned fixture links it looks up the original anchor's public fixture
ID in that child's read-only OS accessibility tree. It uses a unique, visible,
hit-tested native center when available; the original controlled CSS point is
explicitly marked unconfirmed when the provider exposes no such element.
Ambiguous, stale, or occluded identified anchors abort; UIA never invokes them.
One Win32 input pair must actually be accepted. This is a submission receipt,
not a navigation, permission, download, or application assertion. Other
platforms fail explicitly.

`browser_site_type: {native_page, native_target?, keys, click?, settle_ms?,
timeout_sec?}` is native Linux/X11 only. It optionally clicks a
fixture-known target on the active native browser page, then activates and
focuses the owned X11 window and injects real XTest key chords into the
focused page control (`browser-site-input.jsonl`). Use `click: false` after
cancelling a prompt to prove keyboard focus returned to the page; page-side
content/focus evidence must come from controlled-origin reports
(`assert_site_requests`), never remote WebView DOM. Browser mode rejects it.

`assert_site_requests: {path?, query_contains?, tag?, method?, route?, role?,
identity?, auth?, persist?, session?, cookie?, stale_auth?, authorization?,
status?, range_contains?, if_range_contains?, count|at_least|at_most, timeout_sec?}`
is native-only and counts independent `browser_site` origin/proxy `request`
records. `role` defaults to `origin` and `route` matches `via` (`direct`, `app`,
`custom`, `system`); `role: proxy` counts what a proxy listener received.
Cookie/auth filters are server-observed booleans, never claimed from UI text or
stub state. `count` fits exact counts (zero holds for the timeout or 1.5 s
default); `at_least`/`at_most` bound a range. Browser mode rejects this verb.

`assert_site_events: {event, path?, tag?, method?, route?, role?, status?,
count|at_least|at_most, timeout_sec?}` is native-only and counts named fixture
events such as `range-served`, `range-rejected`, `download-cancelled`,
`validator-changed`, `one-time-served`, `one-time-repeat`, `post-export-served`,
`login-redirect`, `auth-required-redirect`, `stream-open`, `stream-closed`,
`ws-open`, `ws-tick`, `ws-close`, `cookie-set`, `cookie-check`, `cookie-clear`.

`assert_site_quiescent: {path?, tag?, event?, route?, role?, idle_ms?,
settle_ms?, timeout_sec?}` is native-only and proves that no new matching
origin/proxy log record arrives for `idle_ms` after the boundary (route change,
proxy failure, vault lock, cancellation). Use it for old-egress silence and
periodic/stream/WebSocket stop checks. Browser mode rejects this verb.

`record_browser_tabs: {label, note?}` and `assert_browser_tabs:
{label?, count?, kinds?, phases?, phase_counts?, kind_counts?, active_index?,
active_kind?, active_title_contains?, unique_ids?, same_ids_as?,
preserve_ids_from?, same_active_as?, surface_detached?, timeout_sec?}` observe
the active window's combined browser and offline HTML document tabs in both modes.
The observer includes every `browser-tab` and `html-document-tab` in DOM order,
so simultaneous owners remain visible during migration. It records both surfaces
(`browser-tab-snapshots.jsonl`: ordered `data-tab-id`, `kind`, `phase`, active,
pinned, title and raw `data-*` attributes). `same_ids_as` requires the exact
previous ID order; `preserve_ids_from` requires an earlier snapshot's IDs to
survive in order (allowing added tabs); `same_active_as` requires the same
single active tab ID as the earlier snapshot. Use for move/link/merge/close ownership and placeholder
regressions; the snapshot is DOM chrome evidence, not native page-content,
origin-request or OS-input proof, and the preceding `switch_window` selects
which window is observed.

`assert_browser_requests: {path?|url_contains?, count|at_least|at_most,
timeout_sec?}` reads controlled-origin requests in Native. TC-BV2-008
in Browser compares actual request attempts from its Playwright context
against the loopback listener. A fixed HEAD control must reach both before
the file workflow and after every observation. Any document traffic, lost
context, missing control or changed listener evidence fails. Historical
online cases retain the old `window.__taomniBrowserQa.requests` projection
on the reference build. These checks do not verify a native identity,
proxy attribution or OS timing.

`assert_file_absent: {path, timeout_sec?}` / `assert_file_not_contains:
{path, contains, timeout_sec?}` are host-file negative assertions. Browser mode
confines `path` to the run's report root (fixture logs/markers); native reads
the real fixture path. `assert_file_not_contains` tolerates an existing file
whose body lacks the marker. Neither proves a native disk effect by itself.

`assert_html_network: {state: offline-<phase>}` requires the current
`html_network_test` and the registered phase order. Both cases use ready
before the Explorer directory is opened. The runner records the five control
GETs and any earlier app-proxy CONNECT refusals on port 443. Any event after
that marker fails the observation, including a refused tunnel. TC-FILE-OPEN-009 uses
default, next, back, forward, custom, none, invalid, security, slow, closed
and reopened. TC-FILE-OPEN-010 uses default, first-button, second-button,
cancelled, escaped, scripts, preference, scripts-cancel and closed. Each
observation verifies the isolated listener controls, file digests, author
script inactivity, local document generation, external dispatch counters
and zero preview requests for at least 1100 ms. Native runs also sample
three rendered blocks in a WebView-only screenshot and require a real
file boundary. No test grants the retired network permission. The saved
`html-offline-<phase>.json` excludes preview URLs and bearer tokens.

`assert_html_network: {state: blocked|app|custom|none|invalid|slow-started|cancelled|external-cancelled|scripts-off}`
reads independent loopback origin/proxy logs and passively observed transport/
console outcomes. Browser cannot certify proxy routing; native checks actual
resource destinations, cancellation and stable request absence. Requires the
matching fixture and retains html-preview-observations.jsonl. Passive observers
forward all requests unchanged and fail when unavailable rather than inventing
zero-request success.

| Verb | Args | Notes |
|------|------|-------|
| `quick_connect` | `{url}` (must match `(ssh\|sftp)://user@host[:port]`) | Fills + submits the QuickConnect bar. |
| `auth` | password string **or** `{password}` | Waits for `[data-testid="auth-prompt"]` then submits. Empty password → step error. |
| `attach_sftp` | (none / `{}`) | Toggles attached SFTP from current SSH terminal. |
| `set_remote_path` | path string | Sets the SFTP remote path input + presses Enter. |
| `seed_clipboard` | text string | Writes text to OS clipboard via the page (controlled write — not eval_readonly). |
| `seed_dialog` | `{prompt: str|[str], confirm: bool}` | Pre-arms `window.prompt` and `window.confirm` responses. Used before SFTP "new file/folder/rename" flows. `prompt` may be a list to feed sequential calls. |
| `open_session` | `{name, double_click?}` | Clicks/dblclicks `[data-testid="session-tree-item"][data-session-name="<name>"]`. |
| `click_menu` | label string **or** `{label}` | Click context-menu item by visible text. |
| `set_check` | `{selector, checked}` | Idempotently set a checkbox (only clicks if state mismatches). |
| `send_text_via_label` | `{label_contains, checked}` | Set a label-wrapped checkbox by the label's text content. |
| `reload` | (none) | Reloads the page (`domcontentloaded` wait). |

## State assertions

| Verb | Args | Notes |
|------|------|-------|
| `assert_localstorage` | `{key, exists?/contains?/equals?}` | Read & assert localStorage[key]. Pass at least one of exists/contains/equals. |
| `assert_attribute` | `{selector, name, equals}` | Read element attribute and assert exact match. E.g. `type=password`. |
| `assert_disabled` | selector | Pass when element is disabled. |
| `assert_enabled` | selector | Pass when element is enabled. |

## Native filesystem assertions

| Verb | Args | Notes |
|------|------|-------|
| `assert_file_contains` | `{path, contains, timeout_sec?}` | Native-only host re-read asserting decoded UTF-8 text contains a marker. |
| `assert_file_exists` | path string **or** `{path, timeout_sec?}` | Native-only host filesystem existence check. |
| `assert_file_receipt` | `{path, selector, encoding, bom, eol, expected_text, require_history?, timeout_sec?}` | Native-only: independently reads and hashes host bytes, validates encoding/BOM/EOL, then reconciles the result with the production receipt observation. |
| `assert_file_sha256` | `{path, equals, timeout_sec?}` | Native-only: independently reads host bytes and requires an exact lowercase SHA-256 digest. |
| `assert_native_process_delta` | `{pattern, baseline, max_delta, timeout_sec?}` | Native Linux only. Counts `/proc/*/cmdline` entries containing `pattern`, writes `native-process-observation.json`, and requires the count increase from `baseline` to remain within `0..max_delta`. |
| `assert_system_clipboard` | `{equals \| contains \| readable, timeout_sec?}` | Native Linux/X11 only: reads the real CLIPBOARD selection from a separate process, never from the app's DOM or in-process state. The only step that can prove a copy actually crossed the OS boundary. An unresponsive owner is reported as unreadable, never as an empty string. Exactly one assertion key. |

## Workspace external-drop byte oracle

`assert_workspace_drop_import: {state: seeded|directory|recovered|root|cut}` is a
read-only assertion for the isolated `workspace_drop_import` fixture used by
TC-WS-087 (browser) and TC-WS-088 (native). It independently compares the entire
external source plus root1/root2 file SHA256 maps and directory sets, including
empty directories, against the retained fixture manifest for the named phase.
Every assertion requires 500ms of unchanged matching snapshots; it fails on the
first mismatch rather than polling through it. This catches a delayed invalid
drop and preserves no-overwrite/copy-not-move evidence beyond DOM absence or
substring assertions. Browser reads actual VFS bytes only; native reads real
host bytes below the retained report root with no product IPC. The assertion
never mutates VFS/host bytes, app state or event handlers. Saves every sample and
failure to `workspace-drop-import-observations.jsonl`; the independent fixture
inputs/expected hashes live in `workspace-drop-import-fixture.json`. No physical
OS drag or cross-platform execution is established by these receipts alone.

The fixture exposes `${fixture.workspace_drop_root1}`, `workspace_drop_root2`,
`workspace_drop_source`, `workspace_drop_workspace` (JSON for `seed_storage`),
`workspace_drop_manifest` and `workspace_drop_sha_*` digests. Roots share an
`incoming` path; the source is outside both roots and contains Unicode/spaces,
nested binary/text, an empty directory, distinct collision bytes and new retry
files. Native retains all trees; browser owns a unique context-local VFS tree.

## Workspace system file clipboard

| Verb | Args | Evidence boundary |
|---|---|---|
| `file_clipboard` | `{action: seed\|assert, paths: string[]}` | Run-owned paths only. Browser uses `/src/stubs/fileClipboard.ts` memory list with VFS paths, never OS clipboard. Native seeds via Windows CF_HDROP, eager AppKit file-url items or a long-lived GTK owner offering BOTH `text/uri-list` and `x-special/gnome-copied-files`; assertion independently reads CF_HDROP/NSURL or actual Linux MIME bytes, never product `clipboard_read_files`. Exact paths plus every host file/directory hash are retained in `file-clipboard-observations.jsonl`; Linux owner is killed during native teardown. Empty list is a no-file negative. No text fallback or personal clipboard restoration/config mutation. This replaces the isolated QA desktop clipboard. |
| `system_file_paste` | `{directory, paths: string[]}` | Native only. Requires the independent native file list to match `paths` and the target to be empty under the report root. Performs ONE real PCManFM-Qt X11 CtrlV (private DBus/XDG and owned PID/window/focus), Windows Shell FolderItem `InvokeVerb('paste')`, or Finder System Events Edit/Paste Item; then independently requires every copied SHA256 and empty directory. Never `shutil.copy`, `Copy-Item`, Finder duplicate or product import IPC. OS permission/tool/Paste-action failures remain failures in `system-file-paste.jsonl`. Closes only its owned file-manager window/process. Linux Wayland real file-manager Paste is an explicit manual gap and fails instead of silently using X11. |

`workspace_file_clipboard` extends `workspace_drop_import` without changing
TC-WS-087/088. TC-WS-089/090 use the same exact source/root hash oracle, plus
latest-B and internal Cut phases (`root` means root2/latest B.txt; `cut` moves
only root1/cut-retained.txt into root1/incoming). Native external destinations
`${fixture.workspace_clipboard_external_file}` and
`${fixture.workspace_clipboard_external_directory}` are empty, run-owned and
outside the source/roots. Tree Copy/Paste/Cut still use production controls and
CtrlC/V (Windows/Linux), CmdC/V (macOS) only with the tree focused. WebView keys
do not establish OS shortcut delivery, AppKit menu-bar responder or IME behavior;
those gaps stay explicit. All new UI cases are unrun until matching hosted receipts.

## ED-PARITY-005 controlled browser provider

These verbs operate only on the isolated `/preview/parity005` browser fixture.
They control mock response timing or failure at the Tauri browser bridge; the
case still uses actual editor input and completion actions. They cannot prove
real JDT LS, Rust IPC or disk effects.

| Verb | Args | Notes |
|------|------|-------|
| `parity005_set_mode` | `normal \| empty \| empty-placeholder \| fetch-hold \| resolve-hold \| resolve-null \| resolve-error \| resolve-timeout \| resolve-overlap \| resolve-invalid` | Selects the next controlled response. `empty-placeholder` uses `StringBuilder(${1:})$0`; `normal` restores success. |
| `parity005_set_facts` | `ready \| loading \| degraded \| failed \| stale` | Browser fixture only: changes the isolated workspace facts generation/status; completion is still invoked through the editor. |
| `parity005_wait_pending` | `fetch \| resolve` | Waits for a real pending request from the renderer. |
| `parity005_release` | `fetch \| resolve` | Releases held responses; fails if none is pending. |
| `parity005_trace` | `{fetch?, resolve?, pending?}` | Asserts exact request counts and saves the read-only event trace in the case report. |

## macOS application menus

Native macOS QA bridge only; no updater fixture is required. These verbs operate
installed AppKit objects; actual menu-bar tracking, physical shortcuts and native
Edit/window actions need the [macOS OS checks](macos-ui-compatibility.md).

| Verb | Arguments | Behavior |
|---|---|---|
| `activate_app_menu` | `{submenu, item, macos_action}` | Click the main menu, hover the submenu and click its visible item in the renderer. Native macOS uses the installed AppKit action, verifies it is enabled and activates it once. |
| `native_about` | `null` | macOS QA bridge activates the installed AppKit NSMenu About item; requires enabled real menu and runs its native event/frontend callback. Does not synthesize app state or a command. |
| `native_menu` | `{path: [zero-based indices] \| action: id, enabled?, checked?, activate?}` | macOS QA only. An action id locates its path in the current installed menu specification; the actual flags and activation always use AppKit NSMenu. Saves every native observation. Requires enabled or checked; activation additionally requires enabled=true and an actual enabled leaf. Sends one native activation, with no retry of uncertain delivery. Does not enumerate Tauri resource wrappers or synthesize renderer state. |

## macOS updater release regression

Native macOS only, with `macos_updater`. Downloads SHA256-pinned, authentically signed
v0.4.29 ARM/Intel assets, runs the production release manifest generator, and serves
loopback HTTP to the real updater. Only the disposable report-owned app is replaced.

| Verb | Arguments | Behavior |
|---|---|---|
| `updater_fixture_mode` | `broken \| correct \| slow` | Switches the fixture manifest, not application state. `broken` pairs ARM signature with Intel URL; `correct` retains generated per-arch URLs; `slow` holds first/second streams at 20%/60%. |
| `updater_release` | `1 \| 2` | Releases one held real HTTP download; does not synthesize IPC progress. |
| `assert_updater_installed` | `aarch64 \| x86_64` | Independently reads installed executable SHA256, `lipo` architecture and Info.plist version against the authentic archive; retains installed-*.json. |
| `assert_updater_unchanged` | `null` | Requires the disposable executable to retain its pre-case bytes after rejection/cancellation. |
| `assert_updater_progress` | `{min, max, seconds?, old_transfer_done?}` | Samples native dialog phase/aria progress, requires monotonic percentages within the bounds, retains raw samples. When `old_transfer_done`, the cancelled HTTP stream must have finished and the app must be unchanged. |

These cases do not establish production relaunch, Rosetta execution or Gatekeeper.
Cancellation discards late plugin bytes; it does not claim unsupported transport abortion.

## ED-PARITY-008 / ED-PARITY-009 controlled browser fixtures

Browser-only. `parity008_git` serves two fixture repositories through the stub
`invoke`; `parity009_ssr` enables a Lezer-AST Structural Search backend over the
VFS. They control timing/mode and read a trace; actions still use the product
UI. They prove neither real Git bytes, Tauri IPC nor the tree-sitter backend.

| Verb | Args | Notes |
|------|------|-------|
| `parity008_hold` | repo root string \| `null` | Holds later `git_blob_pair` reads for that repository (`null` clears). |
| `parity008_release` | `null` | Releases held diff reads; fails when none is pending. |
| `parity008_trace` | `{writes?, pending?, pending_min?, last_pair_repo?}` | Asserts refused Git write count, exact/minimum held reads (dev StrictMode may issue a guarded duplicate read) and the last diff read's repo; saves the trace. |
| `parity009_set_mode` | `normal \| hold \| unavailable \| error` | Next Structural Search response mode; `unavailable` also flips the capability probe. |
| `parity009_release` | `null` | Releases a held search; fails when none is held. |
| `parity009_trace` | `{active?, runs?, last_status?, last_count?}` | Asserts active requests, completed runs and the last typed status/count; saves the trace. |

## ED-PARITY-007 controlled browser provider

These verbs drive only the isolated `/preview/parity007` Java fixture. The
Extract Method transaction, candidate session, Rename chain, workspace edit and
history stay on the production paths; the verbs change provider timing/failure
and read a trace. They cannot prove JDT LS, host disk or WebView behaviour.

| Verb | Args | Notes |
|------|------|-------|
| `parity007_set_mode` | `normal \| multi-candidate \| none \| empty-supported \| disabled \| command-only \| malformed \| timeout \| changed \| error \| resolve-error \| symbols-error \| symbols-ambiguous \| rename-error \| multi-file \| write-failure` | Selects the next controlled response/fault. |
| `parity007_hold` | `request \| resolve \| symbols-before \| symbols-after \| prepare-rename \| rename` | Holds the next matching provider response once. |
| `parity007_wait_pending` | same phases | Waits for a real pending held response. |
| `parity007_release` | same phases | Releases one pending response; fails when none is pending. |
| `parity007_trace` | `{requests?, resolves?, symbols?, prepares?, renames?, pending?}` | Asserts exact IPC counts and saves the read-only event trace in the case report. |

## ED-PARITY-007 isolated native program oracle

| Verb | Args | Notes |
|------|------|-------|
| `parity007_java_oracle` | `{scenario: e1 \| e3, expected, source, label?, artifact?}` | Compiles the current real host source (plus the fixed E1 `ExtractOracle`) with the configured JDK into a fresh report-root classes directory, runs it, normalises line endings and requires exact stdout with exit 0. It records the commands, JDK versions, source hash, exit codes and raw output, and never edits the document. |

## ED-PARITY-005 isolated native provider boundary

| Verb | Args | Notes |
|------|------|-------|
| `parity005_native_trace` | `{phase: fetch \| resolve, label_contains?, detail_contains?, kind?, require_import?, require_snippet?, expect_raw_range?: {line, start, insert_end, replace_end}, artifact?, timeout_sec?}` | Requires a new matching QA observation since the previous call for the same phase/label/detail, checks original insert/replace ranges when requested, and saves the raw item/result. It does not issue requests or edit the document. |
| `parity005_native_fault` | `normal \| null \| error` | Isolated QA app only: after a real provider resolve request, replaces its Rust transport result with a controlled null or error. The production app rejects the control command. |

## Save-race time-point gate (isolated QA build only)

These verbs control `window.__taomniQaSaveGate`, installed only by the isolated
QA bundle (`pnpm build --mode qa`, used by the `com.taomni.app.qa` binary; the
normal build compiles the install branch away). They never fabricate acks or
hashes: the production byte writer, its real ack and the real watched-files
notify all run; only an explicit delivery point is held while the runner types
into the live editor. Against a production binary the gate is absent and the
verbs fail loudly.

| Verb | Args | Notes |
|------|------|-------|
| `save_race_arm` | `{stage, filePath?, workspaceId?, fileKey?, transactionId?, timeoutMs?}` | One-shot arm for the next matching save transaction. `stage` ∈ `prepare` (after the history await, before the byte writer), `ack` (the real writer was invoked; its real ack is withheld), `watcher` (real ack delivered and the real watched-files notify invoked; merge not yet run), `fault` (withhold one REAL successful write response as a recorded QA transport fault so the production unknown-effect read-back path runs). Optional identity fields narrow the match; omitted fields match any value. |
| `save_race_wait_entered` | `{stage, timeout_sec?}` | Blocks until the armed stage is genuinely entered (enter time and live revision are recorded in-page). Fails on timeout with the last gate status. |
| `save_race_release` | `{reason?}` or null | Releases the held delivery point; the production transaction continues. Fails when nothing is held. |
| `save_race_trace` | `{artifact?, expect_contains?, expect_events?, require_ack_hashes?, require_settled_kind?}` | Fetches the in-page timeline and writes it under the case directory (default `save-race-trace.json`). `expect_contains` checks an ordered subsequence, `expect_events` an exact sequence; `require_ack_hashes` proves `ack-delivered` carries the real native `writtenHash`; `require_settled_kind` asserts the last `commit-settled` production result kind. |

## RDP server / client (docs-feature/rdp-server-parity-design.md)

Native verbs live in `scripts/qa_ui_auto/rdp_steps.py`. Connection defaults come from the `rdp_server_required` fixture (`QA_RDP_PORT`, `QA_RDP_USER`, `QA_RDP_PASSWORD`, `QA_RDP_BAD_PASSWORD`, `QA_VAULT_PASSWORD`). `rdp-probe` is the QA-only client binary produced next to the QA app by `native_build.py`; it never receives a password on its command line.

| Verb | Args | Notes |
|------|------|-------|
| `open_route` | route string **or** `{route}` (starts with `?`, `/` or `#`) | Browser: navigates to `app.base_url` + route. Native: same-origin navigation of the packaged main WebView (e.g. `?servers=main` renders the Local servers component tree in the main window) and re-installs the console hook. |
| `host_helper` | `{action: start\|stop, name?, mode?: flip\|animate\|photo, pattern?: boolean, geometry?: WxH+X+Y, state?, timeout_sec?}` | Native only. Starts/stops the borderless host Tk target at exact desktop pixels. `flip` inverts black/white and records input; `animate` scrolls bars; `photo` uses deterministic noisy gradients. `pattern` adds known magenta/cyan markers. Waits for readiness; owned processes stop at teardown. |
| `rdp_probe` | `{scenario, args?, artifact?, expect?, expect_exit?=0, background?, timeout_sec?}` | Native only. Runs `rdp-probe <scenario>` against `127.0.0.1:$QA_RDP_PORT` with `--password-env QA_RDP_PASSWORD` (override any option through `args`; `true` becomes a bare flag). Saves `<artifact>.json` (+ `.log`) in the case dir, requires the exit code and checks `expect`: dotted JSON paths → literal (equals) or `{equals\|min\|max\|exists\|contains\|excludes\|length_min}` (`excludes`: the value's text, JSON for non-strings, does not contain it; absent passes). `background: name` returns immediately; collect with `rdp_probe_wait`. |
| `rdp_probe_wait` | `{name, expect?, expect_exit?, timeout_sec?}` | Waits for a background probe and applies the same report checks. |
| `host_clipboard` | `{action: set\|assert\|clear\|quiet, kind: text\|html\|image\|files, ...}` | Native only, three platforms. Independent OS oracle (PowerShell/.NET on Windows, AppKit via JXA on macOS, xclip on Linux/X11) — never the product's arboard. `set` takes `text`, `html` (+`text` fallback), `png` or `paths` (inside the report root); `assert` takes `equals`/`contains` (text/html), `png_equals` (RGB pixel digest via `rdp-probe image-digest`) or `names` (file list). `quiet` watches the clipboard for `seconds` (default 5) and fails above `max_changes` (default 0) changes — Windows sequence number, macOS change count, X11 XFixes owner changes — to catch echo loops. Records `host-clipboard-observations.json`. | `kind: files` also accepts `same_tree_as: <report-root tree>`: the clipboard entry with that name must contain identical relative paths and bytes.
| `host_make_tree` | `{root, files: {relative path: text}}` | Native only. Creates a new sample tree (UTF-8 files, nested directories, Unicode names) inside the case directory and writes `<root>-tree.json` with the SHA-256 of every entry. Used as the source and oracle of clipboard file transfers. |
| `platform_choice` | `{platforms: [Linux\|Windows\|macOS], dialog, click, timeout_sec?=30, absent_sec?=3}` | On listed native platforms the `dialog` must appear and `click` answers it. Browser mode and other native platforms require absence throughout `absent_sec`. |
| `assert_json_file` | `{path, expect, timeout_sec?}` | Native only. Polls a JSON file inside the report root (e.g. the helper state) with the `rdp_probe` expectation syntax. |
| `save_text` | `{selector, path}` | Native only, diagnostics. Writes the element's text (e.g. `server-log`) to a file inside the report root so passing runs keep it too; asserts nothing. |
| `rdp_canvas_click` | `{x, y, selector?='[data-testid="rdp-canvas"]'}` | Native only. Maps a remote desktop coordinate to the Taomni RDP client canvas (CSS scale from its bounding box and intrinsic size) and clicks with W3C pointer actions; used by joint client↔server cases. |
| `assert_signed_rdp_latency` | `null` | Native TC-MODULES-056. Sample 40 real RDP clicks against the existing color-flip target and match each recorded input to the signed WebView canvas. Require at least 36 decoded frames and p95 ≤ 130 ms. Store timings and package identity in `signed-rdp-viewer-latency.json`. |
| `rdp_canvas_assert` | `{points: [{x,y,rgb,tolerance?=24}], selector?, artifact?, timeout_sec?, match_viewport?, resized_from?}` | Native only. Polls actual decoded canvas pixels at remote desktop coordinates. `match_viewport: true` also requires canvas dimensions to match the parent viewport's normalized RDP resize size; `resized_from` names a prior pixel JSON inside the report and requires dimensions to change. Saves pixels, canvas/viewport dimensions and the observed full-screen quality level to JSON, then saves a PNG of the actual client WebView. Maximum color tolerance is 24. |
| `host_copy_file` | `{from_env_dir, name, to, expect?, timeout_sec?}` | Native only. Copies a single fixture file from a set `QA_RDP_*` directory into the report root; rejects traversal and polls independent JSON expectations when provided. Used for reference-session state files. |
| `host_rdp_logoff` | `{user_env: QA_RDP_BASELINE_USER1\|QA_RDP_BASELINE_USER2}` | Windows GitHub native only. Logs off only the selected account created by the active TermService fixture, waits for its session slot to be released and retains reference-logoff.json. Rejects inherited accounts and never logs off the runner's interactive account. |
| `host_mstsc` | `{action: start\|capture\|stop, port?, user?, password_env?, width?, height?, snapshot?, expect_pattern?}` | Windows native only. Starts one owned mstsc process on the interactive desktop with disposable loopback credentials. On GitHub runners it temporarily restores the classic resource dialog and preauthorizes only 127.0.0.1, preserving/restoring all affected registry values and types. Diagnostic captures use PrintWindow; pattern assertions place the owned window to the right of the independent host targets and capture its visible compositor pixels, clipped to the desktop and window bounds. Both remote magenta/cyan markers must have at least 200 pixels. Stops the process, removes credentials and restores launch settings on failure as well; retains owned-PID crash events and available minidumps. Authentication/certificate prompts remain failed evidence. Passwords never enter the retained .rdp file. |

`rdp_probe throughput` accepts `compression: none|k8|k64|rdp6|rdp61` and
`baseline-report` (resolved inside the report root). Reports include bulk wire
and decoded byte counts; `vs_baseline.kbps_ratio` and `fps_ratio` compare with
the retained reference measurement. `xrdp_server_required` is restricted to
Linux GitHub hosted native cases; CI installs packages, and the fixture owns
and restores its user, loopback listener and service configuration (DEC-07).

## MFA authenticator fixtures

Images live in `qa-ui-auto-tests/synthetic-fixtures/mfa/` (regenerate with its
`generate.mjs`; `manifest.json` lists each QR payload and expected codes).
Relative paths resolve from the repository root.

| Verb | Args | Notes |
|------|------|-------|
| `seed_clipboard_image` | `{path}` or `{selector}` | Browser-only. Writes a PNG fixture, or a screenshot of one rendered element (saved as `clipboard-image-step<N>.png`), to Chromium's clipboard as `image/png` and reads it back. Lets a case scan an exported QR with the app's own import path. Not the OS clipboard. |
| `browser_fake_camera` | `{mode: qr \| none \| denied, image?}` | Browser-only. Replaces `navigator.mediaDevices` before the camera pane opens: `qr` streams `image` from a canvas, `none` reports no camera, `denied` rejects with `NotAllowedError`. `window.__taomniQaCamera.{created,live}` lets `eval_readonly` prove the tracks were stopped. Not camera hardware or permission evidence. |
| `assert_totp_code` | `{selector, secret, period?=30, digits?=6, algorithm?=SHA1, attribute?=data-code, timeout_sec?=10}` | Browser/native. Exactly one match; polls until its attribute equals an independent Python RFC 6238 code for the current step (or the previous step within 5 s of a rollover). |
| `native_clipboard_image` | `{path}` | Native Linux/X11 only. An external `xclip` process owns CLIPBOARD as `image/png`; a separate TARGETS read confirms it. The app must read it through arboard. The host selection is replaced and the owner is killed after the case. |
| `native_show_image_window` | `{path, x?, y?}` or `{action: close}` | Native Linux, Windows and macOS. Shows the PNG in an external window for real screen capture. Records geometry in `native-image-window.json` and closes the window after the case. |

## Last-resort escape hatch

### SDK and language startup observation

`native_sdk_startup_probe: {events, gate, language?: typescript|java}` requires
`workspace_slow_sdk` and the forwarding observer below. The native input driver
opens and edits `src/index.ts` (default) or `src/Main.java`,
visits Home, restores the workspace and opens `Documents/notes.txt`. File opening,
selection/clearing and navigation keep a fixed 1500ms dispatch-to-result budget.
Typing retains every character and the driver's original 20ms pacing, measures
each batch of at most eight keys against 1500ms and every keydown-to-frame
against 150ms. Frames check the canonical document/caret against every key
observed by that frame, plus exact final DOM/text; no keys or slow frames are
discarded when several keys share a frame. IPC/heartbeat reads occur after each
batch to avoid spending the held SDK's lifetime on observation round trips.
Full typing wall time and all raw key/input/frame samples are retained separately
in `sdk-typing-responsiveness.json`; whole-string typing time is not UI latency.
The same independently compiled
SDK child must emit fresh waiting heartbeats and the real SDK/LSP IPC must remain
pending after each action, before the unchanged five-second production timeout.
The verb releases its case-owned gate in `finally`, retaining all action timings,
heartbeat events and invoke observations in `sdk-startup-responsiveness.json` on
both success and failure. A timed-out child cannot establish responsiveness.
`sdk-action-trace.json` separately retains original WebDriver request timings,
actual pointer-event times, next frames and canonical/DOM publication. It never
logs request payloads or replays input. Native language observations also retain
file-read callback times in `fileReads`, separate from SDK/LSP invocation counts;
file contents are excluded. These passive diagnostics do not change any budget.

`linux_workspace_html_read: hold|pending|release|settled` is Linux Native only, with
`workspace_html_lease` and the existing forwarding observer. It accepts no file name.
A private helper takes a temporary kernel lease on the single report-owned
`Documents/page.html`. After a real open attempt, `pending` requires both a
kernel notification and a pending Tauri read. `release` requires that the next
read succeeded while the first was still held. `settled` requires both original
callbacks, no duplicate read and the unchanged original file. Teardown closes
the helper on failure. Missing leases or transport evidence fail the case.

`observe_language_startup: null` installs a forwarding-only observer. Browser
observation wraps the stub registry's invoke method. Native observation keeps
Tauri's read-only invoke unchanged, forwards the original custom-protocol fetch
with its receiver/arguments/options, and observes actual callback Map completion.
It first verifies a real `plugin:app|name` control response. Missing observation,
read-only fetch or protocol fallback fails explicitly; zero counts then cannot
pass. Only command timing/state is recorded natively; browser also records
workspace/root/file identities. Request bodies, headers/invoke keys, source text
and result bodies are excluded. SDK/LSP responses and errors are never replaced.

`assert_language_startup: {commands: {sdk_resolve_workspace: {equal: 0}}, quiet_ms: 500}`
checks per-command `min`, `max`, `equal`, `pending`, `fulfilled`, or `rejected`
counts. `quiet_ms` (0..2000) requires a stable interval before accepting a count,
so zero calls cannot pass from one premature read. Each assertion retains an
independent `language-startup-observation-NN.json`, including on failure. Browser
observes the existing stub registry; native forwards real Tauri IPC and therefore
establishes which SDK/process requests the packaged app actually made.

| Verb | Args | Notes |
|------|------|-------|
| `eval_readonly` | `{expression, expect_truthy?, contains?, timeout_sec?}` | Evaluates a read-only JS expression once by default; optional `timeout_sec` polls the same condition until it passes or the bounded timeout expires. Browser/native share the assertion and polling rules. Schema **rejects** assignments, function declarations, `await`, `new`, `.click(`, `.setAttribute(`, `.dispatchEvent(`, `.innerHTML=`, `document.write`. Use for things like reading `localStorage` to verify persistence. Max 400 chars. |
| `media_playback_trace` | `{phase: metadata\|seeked\|playing\|paused}` | Browser/native. Saves the active media surface's bounded event history, actual MIME, decoder state, errors, seekable ranges and source changes to `media-playback-<phase>.json`. Passive diagnostics; use real keys and separate timeline/frame assertions to establish playback. |

## What you should NOT do

- ❌ Inline JS (`page.locator(...).click()`-style strings) — there is no `eval` verb.
- ❌ Multi-key step entries (`{click: ..., screenshot: ...}` is invalid).
- ❌ Selectors based on Tailwind classes like `.text-\\[11px\\]` — they break on a font tweak. Add a `data-testid` to the source instead.
- ❌ Hard-coded passwords. Use `${env.QA_SSH_PASSWORD}` (set externally).
- ❌ Skipping `fixtures: [reset_db]` for any case that mutates persistent state.

`scroll-horizontal` moves a wide canvas by controlled scroll offsets, captures native screen pixels and compares the whole output with the original. `scroll-manual` exercises real wheel input with pauses and manual Finish/Cancel. Windows-only `scroll-exit` checks exact current-window/full-screen selection with the start hotkey disabled, pointer escape/pause, real Esc/right-click stopping, and retained original body pixels in automatic and manual captures. `colors` checks fixed native clipboard stroke pixels for expanded presets and HEX. `pin-tools` checks native drag/topmost, zoom geometry, compositor transparency, thumbnail collapse/restore, original Copy/Save through the native file dialog, and persistent favorite reopen after temporary files are deleted.


`mail_storage_assert` (native only, Linux/Windows/macOS) accepts `{root, expected, kind?: storage|backup|incremental|worker, full?: {folder: count}, headers?: {folder: count}, partial_files?, paused?, empty_live?, include_mail?, objects?, active?, timeout_sec?}`. Reads only paths inside the retained QA report. Storage mode compares SQLite mappings, gzip originals and MIME attachment SHA-256 to the independent `mail_storage` fixture, verifies summary counts and physical object cleanup. With `partial_files`, it checks how many files remain in the archive's partial directory. With `paused`, it checks the single mailbox's persisted pause preference. With `empty_live`, it requires empty folder and message indexes while still checking the archived originals. Backup mode checks the newest unencrypted ZIP manifest, mail inclusion, stored MIME object bytes and no second compression. Worker mode uses `active` to check whether the mailbox's existing archive lock is held. Browser dispatch fails explicitly. No app command is invoked and no product data is written.

`kind: incremental` uses the native `mail_archive_batches` fixture (350 messages, more than one header page). It requires a nonempty, incomplete INBOX index and at least one persisted complete original, then independently verifies its gzip bytes against fixture hashes. This distinguishes incremental publication from waiting for the whole history. Use normal storage mode after resume to verify all 350 originals and attachments.

`mail_performance_probe` accepts `{kind: terminal|read|send|concurrency, label, samples?:5, max_p95_ms?:2000, require_background?:false}`. Drives normal UI controls and retains every dispatch-to-observed-result sample (includes automation overhead), p50/p95 and failure JSON. Terminal requires a real ready PTY and an exact nonce output line; read opens distinct Stress messages; send requires composer dismissal and acceptance feedback, plus exactly one SMTP receipt per native sample. Native concurrency checks 33,913 messages, two mail tabs, overlapping FETCH requests on at least four connections/worker threads, and Linux QA process thread/RSS samples. `require_background` also requires FETCH progress during probes. This is an absolute responsiveness guardrail, not a baseline speedup claim or OS-to-screen measurement. Browser covers renderer read/send only.

`mail_multi_instance_probe` (native only, Linux/Windows/macOS) accepts `{data_root, storage_root, expected}` under the run report. Requires the `mail_storage` fixture and its saved QA mail session. Snapshots only the disposable main/vault databases into a second QA profile and launches a second verified QA binary/driver on free ports. Both instances share one mail directory; UI actions assert one full-storage owner, peer pause with a byte-exact resumable prefix, five peer PTY latency samples, relocation with a live cached connection, archive read and physical cleanup without resurrection on rescan. Records both profile/build identities, chunk events and retained results; closes only its own peer. Concurrent native sessions are intentional in this case. No IPC shortcut or personal profile is used.

### `mail_server_mutation_fault`

Configure the disposable mail service with `supports_move`, `uidplus`, `max_count`,
`fail_after`, `reject_store_once`, or `drop_copy_response_once`. Null clears a count
limit/failure threshold. Native changes the actual loopback IMAP server; browser
injects equivalent receipt outcomes and only proves renderer handling.

### `mail_server_assert_mutations`

Native-only protocol oracle. Optional `no_move`, `count_rejected`, and `copied`
assert capability routing, a real provider count rejection, and unique COPY count.
Always rejects duplicate source copies or mailbox-wide EXPUNGE.

`assert_signed_mail_host: imap-cached-body` checks the signed cached-body command
and compares the fixture's newest INBOX body-fetch count before and after opening
the persisted body in TC-MODULES-068 or TC-MODULES-070.

In TC-MODULES-070, `assert_signed_mail_host: imap-archive-export` checks
`mail/read-imap-archive` and confirms the same IMAP body-fetch count after
viewing the original and saving both the EML and an attachment.

`TC-MAIL-BULK-03` also uses `assert_signed_mail_host: imap-mutations` to record the
installed package identity, writer lease, COPY attempts, STORE commands and
targeted expunges in the signed Mail report.

`TC-MODULES-095` uses `assert_signed_mail_host: imap-mbox` to record the
verified package, imported contents and Seen flags, batched IMAP FETCH and
the exported file digest.

### `mail_server_deliver`

Deliver `{count, folder?: INBOX, prefix?: QA, body?: string}` to the disposable
fixture. Set `body` to separate the content from the generated subject when
testing body filters. Browser uses the stub's body preview and native delivers
the text in the IMAP message.

### `mail_server_delay_next_read`

`{milliseconds: 1..25000}` delays one read-flag response on the disposable mail fixture. Browser delays the next explicit folder read; native delays the next `UID STORE +FLAGS` containing `\Seen`, after applying flags and outside the server lock. Use checkboxes/modifier selection to avoid consuming it with auto-read. Assert the read action remains busy when testing concurrent availability; the finite delay is fault injection, not a relaxed latency budget. Supports browser and native on Linux, Windows and macOS.

### `mail_server_archive_fault`

Native only (Linux/Windows/macOS): `{folder?: INBOX, size_delta?: 0, empty_newest?: false}` changes only the disposable IMAP fixture. All existing messages in the folder advertise their actual byte length plus `size_delta` (integer within +/-1,000,000, clamped at zero). `empty_newest` makes the newest message return empty BODY[] chunks despite its nonempty original; false restores its body. No messages or bytes are removed. Used to prove exact MIME preservation despite inaccurate size estimates, continued progress past unavailable content, and recovery through the real Retry button. Browser stubs cannot validate this wire protocol and do not support the verb.

- `mail_server_sparse_sync: {configure_only: true}` disables CONDSTORE before connecting; `mail_server_sparse_sync: null` (native-only, Linux/Windows/macOS): deliver 1,100 sparse ten-digit INBOX UIDs and disconnect the next synchronization FLAGS FETCH; fake IMAP enforces a 4 KiB command limit.
- `mail_server_assert_sync_transport: null` (native-only): require exactly one injected FLAGS disconnect, a large explicit UID flag batch and zero rejected oversized commands, independently of UI counts.

### `mobile_service_probe` (native)

`mobile_service_probe: desktop-browser-retired` (TC-BROWSER-033) uses the isolated
listener with screen capture still off. An anonymous request must return 401.
The paired POST returns the exact HTTP 410 error without a window or storage
capability. A stale input ID returns 404, the screen stays blocked, and the
controlled target must see zero requests throughout the observation.

`mobile_service_probe: desktop-remote` (TC-MOBILE-021) also checks the retired
endpoint after opt-in. Before opt-in it verifies OS text, Enter and Backspace
in the isolated Settings draft without saving. After opt-in it decodes two
PNGs in memory and drives the embedded Mobile Web phone view. A passive
listener checks trusted input events and exact edits at the same destination.
The receipt stores counts only. Phone screenshots mask desktop contents,
pairing data and window names.

`mobile_service_probe: terminal-query` (TC-MOBILE-018, Linux/Windows/macOS)
starts a harmless raw Node TUI through normal desktop terminal input. Its resize
handler issues a cursor query, as Codex TUI does. The real embedded phone bundle
must retain control and the PTY's independent disk receipt must show one answer
per query at the phone geometry. Later phone input also queries successfully;
real desktop typing must reclaim, and desktop queries must still receive replies.
This requires Node on the native host and a matching isolated QA binary; no
Codex process/account or cloud request is used.

`mobile_browser_probe: desktop-enable-screen` (TC-MOBILE-020, browser) enables
`screen_allowed` in the deterministic `mobile_web` fixture state after verifying
the blocked opt-in state and before exercising live screen capture, display
switching and auto-refresh controls.

`mobile_browser_probe: terminal-tools` (TC-MOBILE-017, browser)
operates the real phone bundle on the `mobile_web` fixture. It checks six-second
hint dismissal without terminal reflow, info-button reopen/close, complete
scrollback and selected-range copy through the browser clipboard, landscape
overflow and focus return. The peer receipt must remain unchanged while readonly
tools are used. It grants browser clipboard permissions, never alters product
state, and does not claim physical phone selection or OS permission UI evidence.

Arguments: `desktop` or `headless`. `desktop` requires a real local PTY and the
mobile listener/pairing code opened through Settings. It uses two external
HTTP/WS devices, operates settings revoke controls, verifies real PTY output
and desktop input reclamation, then stops the listener. `headless` launches the
matching QA executable with DISPLAY/WAYLAND_DISPLAY removed in a disposable
profile, verifies health/pair/events/profile exclusion and clean shutdown.
Receipts contain assertions and no pairing secrets. See TC-MOBILE-002/003.

The additive `host-policy` argument (TC-MOBILE-015, Linux/Windows/macOS native)
requires a real Settings listener on ephemeral loopback port 0 and an unused
visible pairing code. It changes only the Host allowlist/allow-all controls using
normal Settings input and Save. Independent loopback HTTP verifies default
arbitrary-Host denial, exact hostname/port matching, allow-all and restored live
restriction for health, embedded shell and authenticated APIs. Pairing codes,
Origin and Bearer checks must remain enforced in each mode; the same existing
paired `/events` WebSocket must respond after every save without a listener
address change. No DNS, environment proxy, external server or direct config/IPC
writer is used. The sanitized `mobile-host-policy-receipt.json` omits credentials;
`mobile_service` binds `${fixture.mobile_host_policy_receipt}`. The probe ends in
restricted mode with its explicit list preserved. TC-MOBILE-014 separately covers
browser/native Settings persistence, reloads and EN/ZH security warnings.

The additive `open-session` argument (TC-MOBILE-005) requires Settings with a
running listener, an unused pairing code, the open-sessions checkbox off, and
no terminal tabs. With the `mobile_service` fixture it pairs two external devices,
proves disabled local/saved requests return `open_sessions_disabled`, then clicks
the real checkbox. Local and saved LocalShell requests must return pending then
opened with different `term:` ids; another device cannot poll them. It correlates
each id with one new local desktop tab, a readable mirrored session-list title,
and WS take-control/input, asserting a separate stdout line and exact independent
host marker bytes. The saved request also verifies its distinct shell arguments.
It never invokes app IPC/registry writers and leaves both tabs and the listener
running for YAML assertions/cleanup. Failures retain the phase and network/desktop
observations in `mobile-open-session-receipt.json`, without tokens or pairing codes.

`connection-auth` (TC-MOBILE-007, Linux/Windows/macOS) uses the production phone
bundle against the actual desktop listener and disposable loopback SSH peer.
Enable the open-sessions checkbox and generate a pairing code first. The probe
uses public phone controls for one-shot account/password, SSH OTP, encrypted-key
passphrase, cancellation, failure recovery and new local PTY stdout. It checks
another device cannot answer and compares the saved row plus independent SSH
input/output receipts. Credentials remain disposable and are omitted from reports.
The deterministic SSH peer is not an external shell; physical phone IME is unverified.
The older `desktop`, `headless` and `open-session` probes remain Linux-only.

`mobile_browser_probe: touch-scroll` (browser only) dispatches standard Touch DOM
input to the rendered xterm screen, observes its accessible first-row position
move backwards without moving the page, then clicks “最新” and verifies the
original latest-output position is restored. It writes `mobile-touch-scroll.json`.
This proves browser event integration, not physical iOS/Android touch hardware.

`mobile_browser_probe: recovery` (browser only, paired instance session list)
closes both phone WebSockets through Playwright network interception, fails
five ticket requests per stream, verifies paused retries with output retained, and clicks
manual reconnect with `after_seq`. It then makes task files/changes fail while
task details succeed, checks independent timestamps and stale content, and
recovers through visible refresh controls. Its final manual task-status retry
phase temporarily holds only `task_status` frames in the network interceptor,
so automatic push recovery cannot remove the retry button before it is clicked;
normal event-driven freshness remains verified in the preceding phase. It writes `mobile-recovery.json` and
binds `${fixture.mobile_recovery_receipt}`. This is renderer/network evidence;
TC-MOBILE-003 separately proves cached shell offline/online on a real listener.

`mobile_browser_probe: cookie-gateway` (TC-MOBILE-012, browser) requires the
`mobile_web` fixture. It reuses the runner's existing Browser with an isolated
phone context, immutable production bundle and deterministic HTTP/WS peer behind
a loopback authenticated gateway. It verifies same-origin HttpOnly cookies on
pairing, REST and WebSocket ticket/upgrade requests; Taomni still requires its own
Bearer token. HTML/incomplete JSON cannot save a broken instance or blank the
session view; expired gateway login retains pairing and recovers after login.
Cross-origin pairing must receive neither ambient cookies nor an existing Bearer.
It asserts no phone page errors and writes sanitized
`mobile-cookie-gateway-receipt.json` plus a diagnostic screenshot. The fixture
binds `${fixture.mobile_cookie_receipt}`; no real PTY/native claim is made.

`mobile_service_probe: cookie-gateway` (TC-MOBILE-013, Linux/Windows/macOS native)
performs the same public phone workflow against the actual Settings-started
listener and its embedded production bundle, with no assets override or browser
stub. Enable open-sessions and generate an unused pairing code first. The phone
opens a local desktop terminal, takes control and sends a shell command over the
authenticated gateway WebSocket. Exact host marker bytes prove real PTY execution.
YAML additionally checks a native terminal tab/pane, the marker, service shutdown
and a surviving desktop pane without runtime errors. `mobile_service` binds
`${fixture.mobile_cookie_receipt}` and `${fixture.mobile_cookie_marker}` only for
this case. The external Chromium phone is not a physical device or desktop WebView
fidelity claim; the listener, embedded assets, IPC and PTY are real native effects.

The `mobile_web` browser fixture serves the production mobile bundle with a
deterministic HTTP/WS peer; it does not establish Rust/native service behavior.
The `mobile_service` fixture seeds only isolated saved-session rows for native
projection checks and assigns receipt paths.

`mobile_service_probe: openssh-cancel` (TC-MOBILE-008, Linux native) uses the
`mobile_openssh` fixture to place a deterministic blocking ssh executable on the
isolated QA app's PATH. It observes real child PIDs, cancels/revokes/stops through
HTTP or desktop Settings, then releases late probe success and asserts no PTY
launch or broker registration. This tests process ownership, not Kerberos ticket
interoperability. The fixture restores PATH and never alters a user executable.
TC-MOBILE-007 also authenticates through real SSH direct-tcpip jump channels (OTP
and encrypted key), and HTTP/SOCKS5/application/independent proxies after locking
the vault through desktop Settings; the peer independently records routing.

| `assert_export_quality` | `{path, kind}` | Native only. Parses the saved artifact according to the testcase schema. `craft-document-pdf` checks for a readable PDF with page content. `deckcraft-edited-pdf` also requires three slides and first-page content. `drawio-png` checks PNG dimensions, node fill and label pixels. `testing-*` checks Markdown export including solid flowchart lines. `visio-review-pdf` applies the same page and shape inspection as the browser download. |
| `assert_office_package` | `{file, xml?: [{part, xpath, values}], slide_count?, slides?: [{index, hidden?, notes?, object_order?, xml?, node_counts?}], attributes?, preserve_parts?, preserve_xml?}` | Reads the saved fixture ZIP from the native filesystem or browser VFS. Compares exact XML results, relationship-ordered slides, selected XML subtrees and SHA-256 of preserved parts. |
| `assert_illustrated_picture` | `null`, `metafiles`, `groups` | Browser/native. Verify the inline picture or slide ink, the five mixed-format POI illustrations, or rotated group positions. |
| `assert_ppt_list_preview` | `null` | Browser/native. Reads the sandbox PNG for the numbered paragraph in the PowerPoint review fixture. Compares dark text pixels in right and left regions and records both counts. |
| `assert_drawio_preview` | `live\|split` | Captures the rendered drawing in the browser or native WebView. Compares shapes, outlines, arrows and text pixels against the draw.io Desktop reference. Retains the original, actual, difference and comparison metrics. Uses the `markdown_drawio_roundtrip` fixture. |
| `assert_drawio_roundtrip` | `download\|save` | Parses the browser download or native saved file independently and compares the editable sheet, cell geometry, style, label and edge endpoints with the original. Uses the `markdown_drawio_roundtrip` fixture. |
| `control_wheel` | `{selector, direction: up\|down}` | Moves to the target and sends Control+wheel via Chromium input or a Linux X11 wheel event in the isolated native session. |

`assert_held_navigation: pending|stopped` is restricted to TC-BROWSER-002.
In native mode, the case-owned HTTP fixture must still hold exactly one original
GET with no response. Only the observation after the real Stop and Reload can
release it; teardown, duplication or expiry cannot pass. This is not evidence
of a TCP abort. Browser mode verifies the explicitly held preview navigation
and its actual toolbar/tab state only. No website or product permission changes.
