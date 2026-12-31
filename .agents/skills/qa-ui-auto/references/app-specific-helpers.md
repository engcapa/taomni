# App-specific helpers

[Return to the verb catalog](verb-catalog.md)

## Vault prerequisites

Use the password only for the disposable test profile.

* `vault_first_run` accepts the QA password in browser and native cases. It handles
  a visible first-run setup dialog. A ready Home screen can have an empty Vault.
  An unexpected lock screen fails the step.
* `vault_setup_from_settings` takes a QA password of at least eight characters.
  Use it once after opening Home in a browser case with `reset_db`. It opens
  Settings, searches for the Vault, sets the password, checks that the lock
  action appears and returns to Home. An initialized or locked profile fails
  this step. Avoid this helper in cases testing empty or locked states.

## Other helpers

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

`click_in_frame: {frame, selector, point?, macos_point?}` delivers one trusted pointer click
into a cross-origin local-HTML frame. Browser mode uses Playwright's frame
locator. Native uses the fixture-known frame-relative `point` because the
host cannot read an opaque frame. On macOS use `macos_point` when supplied for WebKit font metrics. For the local HTML frame, verify
its sandbox, geometry and hit target before dispatching one CoreGraphics
click in the QA application's WebArea. Other native targets use W3C input.

`assert_system_open: {url, log?, count?}` counts external system-browser
dispatches for one URL: browser reads the stub's `window.__taomniExternalOpens`,
native reads the per-case `$BROWSER` recorder `log`. Browser evidence is a stub
projection, not an OS dispatch.

`save_download_path: {action: choose|cancel, path?}` answers the Save-as step of
a browser download offer: browser fills the `text-input-dialog` prompt, native
operates the real OS save chooser through the same file-dialog helper.

`assert_browser_download: {path, sha256, size?, timeout_sec?}` or
`{path, absent: true}` checks the browser-mode download projection (stub task
state, received/total bytes and actual SHA-256) or, natively, the real host
file bytes at `path`. Browser mode never writes the host file.

`browser_site_click: {browser_selector} | {native_page, native_target}`
clicks a controlled `browser_site` target. Browser mode clicks the simulated
stub DOM control named by `browser_selector` (never OS input). Native mode
requires the active controlled page `${fixture.browser_site_origin}${native_page}`
to be ready on the native view slot and dispatches one OS pointer click
at the fixture-known CSS target center mapped
through the shell `browser-native-view-slot` rectangle and window geometry
(`browser-site-clicks.jsonl`); it never reads or queries remote WebView DOM.
Linux X11 uses `xdotool`. macOS uses CoreGraphics after checking the QA WebArea. Windows checks the foreground QA process, window
title and hit-tested `TaomniBrowserHost` child before clicking. Other platforms
fail explicitly.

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
the active window's browser chrome tab set in both modes
(`browser-tab-snapshots.jsonl`: ordered `data-tab-id`, `kind`, `phase`, active,
pinned, title and raw `data-*` attributes). `same_ids_as` requires the exact
previous ID order; `preserve_ids_from` requires an earlier snapshot's IDs to
survive in order (allowing added tabs); `same_active_as` requires the same
single active tab ID as the earlier snapshot. Use for move/link/merge/close ownership and placeholder
regressions; the snapshot is DOM chrome evidence, not native page-content,
origin-request or OS-input proof, and the preceding `switch_window` selects
which window is observed.

`assert_browser_requests: {path?|url_contains?, count|at_least|at_most,
timeout_sec?}` is cross-mode: browser reads the stub's request projection
(`window.__taomniBrowserQa.requests`), native reads controlled-origin requests.
It is a projection/count check, never proof of real identity, proxy attribution
or OS timing.

`assert_file_absent: {path, timeout_sec?}` / `assert_file_not_contains:
{path, contains, timeout_sec?}` are host-file negative assertions. Browser mode
confines `path` to the run's report root (fixture logs/markers); native reads
the real fixture path. `assert_file_not_contains` tolerates an existing file
whose body lacks the marker. Neither proves a native disk effect by itself.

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
