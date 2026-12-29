# Windows Core integration checkpoints

These local runs follow the [development checkpoints](development-checkpoints.md). The [implementation board](implementation.md) tracks the remaining acceptance criteria. Each row identifies one execution under the ignored `qa-ui-auto-report` directory. Previous failures and baseline behavior remain separate from acceptance of later code.

## 2026-12-29 · 01E remote navigation retirement

`b9d0395fd` removes server-side browsing on mobile and IM. TC-BROWSER-033 used a real paired device and a controlled HTTP listener. The anonymous request returned 401. A paired request returned the fixed 410 response. The retired window was absent, its input returned 404, the disabled screen returned 403, and there was no site-storage capability.

In TC-MOBILE-021, opting into screen capture yielded two decodable PNGs. The legacy request still returned 410. Both cases recorded zero document requests, zero loaded or event notifications and zero total requests to the target. Input reached the original isolated QA window, including two Enter presses and two backspaces. The phone client also delivered its edit. The receipt counted 24 trusted input events. The captured screen frames were decoded in memory. The phone screenshot masks screen pixels and window titles.

TC-MOBILE-020 exercised the mobile renderer without the obsolete URL form. The adjacent suites covered pairing, host restrictions, Feishu instructions, port changes, Mail and mixed restore. No certificate, application trust or native Open or Save dialog was involved. Native sessions were serial. All ten reported successful cleanup. These runs cover the remote retirement subset of 01E. The default link choice and the remaining entry points need their own evidence.

## 2026-12-29 · 01C Explorer baseline

The last two runs used the same source before switching ordinary Explorer opens. Browser covered TC-BROWSER-070 and TC-FILE-OPEN-005/010. Native also covered TC-BROWSER-071, TC-EXPLORER-009 and TC-FILE-OPEN-009, including the former development-origin and network-grant behavior. The old positive network assertions are historical evidence for [DEC-04](../tao-browser-v2-design.md). The replacement must establish zero contact and preserve the independent document, editing, cancellation and disk checks.

| Windows run | Result | Summary SHA-256 | Receipt SHA-256 |
|---|---|---|---|
| Browser `mret-b4/run-20261229-163538-761056600` | 10 passed in 41.7 s | `108a428af7b4fb50e74339638acf0d69a9c8ffc52c3479e789be1a9325e3153c` | `b3543b264b36f0fe4cc04fd4196212dbbb216954d3809ae5dacb2306ecc69a56` |
| Native `mret-n4/run-20261229-164236-417503500` | 10 passed in 173.7 s | `f928e6439a8ccb61ce7aec0c5ca963de856777d09125ed5ed49fc571f725c70b` | `c5a4efe5e1e63c175249a63dd4719ce0e7dbb6347d61a462b82364154be1b3e5` |
| Browser `expo-b0/run-20261229-164133-918826900` | 3 passed in 29.7 s | `39f4eec05d760a32003c32b8a4c295f8a5de54cbbefaecfd6dec8f6c95e3dae9` | `9fb8cda9ec5395dd4504451d84701c2c070b3b13ec34610160615e2919fc7e2f` |
| Native `expo-n0/run-20261229-164749-341578400` | 6 passed in 186.5 s | `cb4e1ba31eaaacdabf9a5ca8ca250b0a3d3a564b3c90a725abdd87a15bb1cd25` | `c3e6ee8dfdcbffbae7fa8f2f59046a36380cac16b1f42e35b83962fa623fcc26` |

All four selections matched their Windows plans, case digests and runner identities. The Mobile and adjacent receipts had 25 Browser and 97 Native artifacts. The Explorer baseline had 15 Browser and 10,149 Native artifacts, including the large search fixture. Sizes and SHA-256 digests matched. All six additional Native sessions also cleaned up successfully.

- Product source SHA-256 `1f76e6397626e57fa014a43801fcd7eb8ca01f27ed4b7f58ac5a364d06b3788d`
- Runner SHA-256 `b71abea7705d71477322fdf33cf015e56c5f4b5bbfdcbccf22a4f40e54eb1680`
- Isolated `com.taomni.app.qa` Release SHA-256 `b06a12ebd221e11497dd8626f9e784f8e8f42bbff346dcb46d5af1f6de237fc2`

## 2026-12-29 · 01B application proxy and link storage integration

`cf0d15bff` binds application proxy edits to the main window and application profile. The remaining Browser adapter checks active consumers, including background identities. `46853daed` rejects unavailable settings or credentials across Core consumers. `6a8ba45b0` adds link preference storage. The storage checkpoint does not establish the new link UI or final profile migration.

79 Rust tests passed on the combined source. The real TC-BROWSER-006 exercised independent default, custom and direct paths, stopping old traffic and rejecting a failed proxy without a direct retry. TC-BROWSER-020 retained a direct browser after restart. TC-BROWSER-046 included a detached background view in a cancelled global review. TC-BV2-002/003 kept the original local draft and file across proxy changes and cancelled exit. These two runs preceded the switch of ordinary Explorer opens to Core.

TC-BV2-004 and TC-MODULES-019 covered application and module settings. TC-FILE-OPEN-038 checked the native Markdown image path. TC-VOICE-003 ran only in Browser. There is no native voice download claim. All eight Native sessions reported successful cleanup. Both plans, all case digests and 159 artifacts matched.

| Windows run | Result | Summary SHA-256 | Receipt SHA-256 |
|---|---|---|---|
| Browser `pro-b1/run-20261229-165658-608776500` | 6 passed in 44.7 s | `88a666b95b5fdb5b396ab4343af50cc05e0bd3b4ee01ea90a229aaaaf2706d28` | `ccefea7f29660031e5e1b883e30bfdfb17ba19ca3c5176609e42c476c7e2c8eb` |
| Native `pro-n1/run-20261229-170447-159595000` | 8 passed in 261.0 s | `27767b87f74b3c4d19a454c54eb8cca221fdefb37f29a0feaa5633ac3f1961a2` | `8e5c488616d4d6f41c31c97c4cb82a9b7f7c5d351392df94e542b696886bdecd` |

- Product source SHA-256 `01b82f112b06bda3db5a659ef655fcfeaf3d2539ff3119eecf7a7c618e69d64f`
- Runner SHA-256 `b71abea7705d71477322fdf33cf015e56c5f4b5bbfdcbccf22a4f40e54eb1680`
- Isolated `com.taomni.app.qa` Release SHA-256 `10609c0a38e98001a44214c50a976c015921402c891555c98eaf53c95650d62b`

## 2026-12-29 · 01C Explorer ownership, native return and link integration

Ordinary Explorer opens now use a single Core transaction. A committed ZIP receipt survives the archive pane losing focus. An offline child can hand the complete group back to its registered main instance. The event carries a one-use notice. Main receives ordered pending references without a live file URL. The original web group, unsaved source, read-only reason and file bytes have independent assertions. See the [step mapping](legacy-qa-retention.md).

- `exp-b1/run-20261229-171451-569876300` failed the ZIP copy check at step 19. Reproduced twice in Browser and in two focused tests. After the lifetime fix the four-case Browser check in the isolated development tree passed. The final two runs below include the ZIP case.
- Browser `joint-exp1b` failed 009, 007 and LINK-STATE-001. Cross-window request accounting, the visibility of the saved session and missing fixture fields required separate corrections. `webhist-b1` then exposed a wrapped-page identity mismatch in 043. Both 009 and 043 passed in `webhist-b2`.
- Native `joint-exp3n` failed at the recent item in 007, restart in APP-PROXY-002, the clipped Voice control in APP-PROXY-003 and a spurious preference conflict in LINK-001. The failed restart had already released its session before ordinary teardown. Its restart trace recorded DELETE 200 and no app survived. All 543 artifact hashes matched. The retry passed both proxy cases. 007 then reached the same conflict. Browser `lfix-b1` passed 007 but failed Enter in LINK-STATE-001. The final selection exercises the corrected General search, Quick Connect, editor return, 06A denials and real single-tab restart.
- During an earlier Release build the new retention scripts changed the source identity. The build wrapper refused the output and no execution receipt relies on it. The rebuilt Release and the final two runs below share a stable source. Their exact selections, runner and case digests matched the refreshed Windows plan. All 75 Browser and 441 Native artifacts matched their recorded lengths and hashes. All 20 serial Native sessions reported successful cleanup.

| Windows run | Result | Summary SHA-256 | Receipt SHA-256 |
|---|---|---|---|
| Native `xe1n/run-20261229-172319-434677600` | 14 passed in 402.2 s | `7a7494368ede540efab77909d9b897b7f7a8c2d0e03f213eed77817a76df9459` | `166a738f144176bf17d28d1423296c801dff91b14cc5cda87f327e654406dd13` |
| Native `xe2n/run-20261229-173209-448303900` | 3 passed in 122.6 s | `4b8831134fe9772f8cff3375f22057734f172ea6526ffb9f2163b83dfe1cef2c` | `8ec5f3ee4ba0a775485e0cafa6e505dd0a2972ffc34861ad5377f3f139ee1c0a` |
| Native `joint-exp3n/run-20261229-174922-408292800` | 17 passed, 4 failed in 582.2 s | `8c50d6b51f88b2922227d3e8e4bff0f859e6089c6899e5094042eae1b7ed4c98` | `cd4b1f227801f6b18e8f1374211c9d3d635adb4f24c6108894736be9d9fb2ca0` |
| Native `lfix-n1/run-20261229-180559-202343000` | 2 passed, 1 failed in 104.8 s | `9732690d6fde79c123f05acf4592190aabd9502d463f1d5c556981e077509252` | `a065886c2fc4a1ede35ee7afd13e8200010a650d6f70633b9f5db7fb6d2ea200` |
| Browser `hfix-b1/run-20261229-181135-649396200` | 4 passed in 39.1 s | `cf9ef408a064885e24a8321d59c47c132c103ac9b49557adf20ad15ec874696d` | `a52b82c10eb72aa475e871a6b8115390b3d459372de6964e4570621ad983b6fd` |
| Native `hfix-n1/run-20261229-181123-942263000` | 7 passed in 200.8 s | `219ca0b78fb7dbfa9358316f1e9d2cb03726e23cf4f270945cfcf4f873995501` | `b86567512c4980b0c410980f10a1d8ca4fe8bdb62462ef1c0284bf876cdfc2d1` |
| Browser `ret-b2/run-20261229-183249-262361400` | 9 passed in 80.6 s | `564c57c1d6f1e2d5d6a4b0d8061175c7f94188060c46c304fc602bdaed9dce21` | `c60b1f8e6e0b929542baa431876cc17e16249812e2f27dde3dc2b2b93188f74d` |
| Native `ret-n2/run-20261229-184012-640082200` | 20 passed in 493.7 s | `63776b00a9012f48b9e050ac772417f5ac04eb9cf34254b56db9ecf0502cb67f` | `4d5e1c350c92577525ba2d634d8fc597643d1b729a0125efad6e5282963235ff` |

Final integrated Explorer and return run inputs

- Source SHA-256 `f2676bc43c420acc5baa7faeb958cf4ead61c7fd0aa77296f74da46b182d12de`
- Runner SHA-256 `56ecdaabc67b0d3884148f42000bab59f671b79fe448b48ecb8f05c7d43d6d60`
- Isolated `com.taomni.app.qa` Release SHA-256 `b17be7fad2cc33831d02511271e188bfea154e1e1eca252208217b343b36a38c`

The integrated checks passed 233 Rust tests, 1,012 Vitest tests, 20 observer tests, 16 static retention tests, TypeScript, refactor gates and the catalog audit. Only the affected Rust files were clean under rustfmt. The full vendor formatting baseline still differs. The last two rows predate the explicit busy-window refusal and the extended archive round trip. They do not cover the new 009/010 file-open cases, a current signed Mail module, real system picker dialogs or live CEF.

## 2026-12-29 · 01C and 01F offline returns and General preferences

This selection includes the integrated General preference UI from `d1cbe0ac5` and a recipient-side busy check. The listener ignores duplicate notices, stale generations, a locked profile and events after disposal. An active save review can decline the exact reservation. The sender is notified immediately and retains its document without waiting for expiry. An unrelated or superseded request cannot release a later hold. Moving to another side tab before receipt prevents the asynchronous response taking over.

TC-BV2-OFFLINE-TEMP-002 now has 166 steps. The extra 54 steps follow one live read-only ZIP member from main to a child and back. Each change of owner first presents a pending reference. An explicit reopen restores split mode and the original source bytes. The child closes while the file remains registered, then the last close in main removes it. The original active close, unopened close and lock scenarios remain.

TC-BV2-008 exercises the profile choice, General search in two languages, confirmed preference change, effective script refusal, local source draft and proxy transitions. The isolated renderer covers a competing write and a failed read with recovery in TC-BV2-SETTINGS-STATE-001. TC-BROWSER-063 verifies the settings move. TC-FILE-OPEN-006 and the generated preference dialog check cover the former proxy entry. A stored script preference cannot enable execution. This selection predates the additional platform gesture and dirty-close assertions.

| Windows run | Result | Summary SHA-256 | Receipt SHA-256 |
|---|---|---|---|
| Browser `pref-b1/run-20261229-185701-818035400` | 17 passed in 218.9 s | `6e4001e52bb6ebc98319d0d2c13e6c89dec7522e5799e4d9ae5a29195c649671` | `b12aeccba8e91b631dadd124acee1783cc60dcdd887afe3b413f5fc663164cf1` |
| Native `pref-n1/run-20261229-190509-750516600` | 20 passed in 743.5 s | `dee701b40d0fc7df48e0fc2a78aeca0145cb82f63277cd393db0c50d8a6c5e16` | `958c2059233565ee62677925605458de66f48eabe21f9317f1ac24247379ba1b` |

All 153 Browser and 10,664 Native artifacts matched length and SHA-256. The plans, case hashes, runner identities and successful cleanup of all 20 serial native sessions were checked. Integrated focused checks passed 197 Rust and 486 Vitest tests, TypeScript, catalog audit, changed-file rustfmt and refactor gates. The broader Vitest run separately exposed callers still asserting the old Browser dispatch contract. Those need their own retest.

- Source SHA-256 `5a1c508308f6b6f4407b69ba7862dd4505186be6b7eff2374ace9f824103f3f1`
- Runner SHA-256 `04b9862bb683dbc84949a53a05f8bae7f5446b18efaa98d126b271382a81d99e`
- Isolated `com.taomni.app.qa` Release SHA-256 `496350b08b4f7329b30148d4a13c992372fabb71ab658e6733cf253dcc5479a0`

No system file chooser, trusted CEF run or production installation was requested. The old online runtime still participates in shutdown. Final Core-only migration and real signed-module receipts remain open.

## 2026-12-29 · 01C and 01F offline traffic and explicit catalog loading

TC-FILE-OPEN-009 now checks 155 native steps. TC-FILE-OPEN-010 covers 139 steps in each mode. The fixture first exercises the origin and both forwarding paths with five recorded HTTP requests and completions. It requires a refused port, local source bytes and an outside-directory link fixture. A separate marker is written before entering the Explorer directory. The observer rejects any listener activity after that marker, including refused CONNECT attempts. Every active native phase checks the three expected CSS and PNG color patches, each with all 121 sampled pixels matching. The two authored buttons stay inert. Real anchor clicks still produce parent-owned confirmation with the exact origin and URL. Both cancellation routes preserve the same document and produce zero external handoffs.

The first two failures at step 22 counted five rejected application startup tunnels as preview events. The next run moved the recorded start boundary ahead of file entry and failed at steps 65 and 91. The diagnostic rerun reproduced both failures. Opening unrelated General settings to inspect the Local HTML choice had initiated two GitHub catalog attempts, both blocked by the fixture. The marketplace now starts its automatic refresh on explicit selection or actual visibility outside search. A stale observer cannot start another refresh or replace a manual request. TC-MODULES-052 checks the idle state through an unrelated search, then the requested store load and Mail recovery path.

| Windows run | Result | Summary SHA-256 | Receipt SHA-256 |
|---|---|---|---|
| Native `net-n1/run-20261229-192051-512065100` | 3 passed, 2 failed in 130.2 s | `00d273633e1fc3b8de8797fbbad8089cd2ddd71eaf90c00f69c9f3a2cbe0caa5` | `e8b72f0149aadc4c8530b2f715e49902dcdde57956c917b79295f1d42f7c85ee` |
| Native `net-n2/run-20261229-192530-365171000` | 0 passed, 2 failed in 68.9 s | `31f9141a3c36647767e63a7edc9caa64ca828533e66799f59d9435666b7474ca` | `9d83d33340bfa329d03e179edff6ed18ed4aae7f0b8b96a7247e47e778a11e54` |
| Native `net-nt/run-20261229-192849-639604400` | 0 passed, 2 failed in 70.4 s | `8e7d575ed7817c43ec1e780ee08dc451c4ec2be695251aaac0f0889b4ccda3dc` | `b492f311cea9c4eefcbeab71a5ee7249f6807b322a0fc1902474964d0de4bf24` |
| Browser `mkt-b1/run-20261229-193656-851419300` | 12 passed in 163.6 s | `600299c6095e45897070f806873487fd8660f681bfdad690a5349740572618f1` | `959b0e286d267b036e6342f7ef86b0d0f01731579875b453fbf2ac2f9c4524cd` |
| Native `mkt-n1/run-20261229-194637-160998700` | 8 passed in 314.7 s | `f3bd603bfcb45878a5b0d5ea6e5caab6e4964a37e12da4cd62e4e738da5013b6` | `a53a0f931838c2bc1a30e4a1f28436d01bc413ebbfea353852c27d6f74a049b3` |
| Browser `market-e2b/run-20261229-195808-815232900` | 1 passed in 29.0 s | `719e89267c5c38b4e52532e941020d074669dcd38bbab7c697d53bd798647162` | `d5bd73affe12e5c865569c2fbafdf837f4c4227415e41322cdc1e692cef790fb` |
| Native `market-e2n/run-20261229-195820-890727100` | 1 passed in 53.7 s | `216f989fcf5cbe27605164993c2e81d6ddd9cd1e4fdbbe8623240ba07745f8c9` | `648f74115a02e5766d730812c3619b3fdef94e173021e2992570c95f558009d1` |

The first three rows are retained failures. Both offline cases in mkt-n1 recorded five startup denials and zero new events after the boundary. All 11 native phases in 009 and all nine in 010 passed. The last two rows repeat 010 after strengthening all three dialog checks to require both legacy target radios to be absent. No application or runner input changed between the successful batches. All 91 + 300 and 22 + 61 artifacts matched byte counts and digests. Case selection, requirement checkpoints and cleanup of the isolated native sessions matched the receipts.

- Source SHA-256 `89337a744a071133b5af5088b9262030ecb2155bf7710c894b74169af3f0d437`
- Runner SHA-256 `bbae2ec0912762c7c671af92e563cfd8f547a3b3645126d7ff7a97eb138470a6`
- Isolated `com.taomni.app.qa` Release SHA-256 `f971191c0f62c2a6d89637b2055ea3e7991aa831b51e30d40e6f9b5c59f573c6`

Local checks passed 9,775 Vitest tests across 1,155 files with 23 existing skips, 174 selected Rust integration tests, 33 observer tests, TypeScript, refactor gates and the catalog audit. The audit matches the zero-count selector sets separately from legacy interactive controls. Its baseline is unchanged. These receipts precede the retirement of the online runtime and do not cover trusted CEF, signed Mail approval or a system file dialog.

## 2026-12-29 · 01G final online reference

At `3d6208c85` the desktop and stub still host the online engine. The positive online interactions of TC-BROWSER-063 were exercised here before removal. They remain requirements for the future plugin. The two Core searches and absence of the old settings group require independent Core-only checks.

The first Native pass lost the renamed option at step 26. The captured DOM showed the revised label immediately after the failure. The test now waits for the original selected option to have the exact committed name in an enabled picker before switching away. It then selects by label and checks the edited name again. All six online settings groups, the two Core entries in English and Chinese, and the original report and identity checks remain in the 54 steps.

| Windows run | Result | Summary SHA-256 | Receipt SHA-256 |
|---|---|---|---|
| Browser `ol1-b/run-20261229-200338-467594200` | 5 passed in 45.8 s | `b94e09a96d5ed4e8d1b2a276b0863f5ba0e5f67787cd70a6e382590e4929d4a3` | `07c786ab5f40bb8190e63ba6dcf1a04fa51f66406fd737f619ae67674463a063` |
| Native `ol1-n/run-20261229-200339-785024100` | 3 passed, 1 failed in 118.0 s | `ea4f6c6106059a71634bdba827943ad8671a8602ceb2a5af49b489c6a8c1936c` | `76b3a97ec7da08bebb8d7646e63887e36127772dbdb2f88a485b07d381d84a6d` |
| Browser `ol2-b/run-20261229-200804-731632100` | 5 passed in 43.4 s | `730afdfb0435fe8c0232557df6fdde5ddfbf7722f8db2cbf8ce598673144c84c` | `11c2319b1b08c45938afe6336ce9fbe92cace494e4f175e64af67db5c9071daa` |
| Native `ol2-n/run-20261229-200805-899118500` | 4 passed in 125.8 s | `b4d052f6e3b9223f629cc4a429719c7aafefcbd69368f902a19e988728d0e03b` | `95fdbd612867d59793197bdc17e6a52e9931d9cb6620ebe69f2bca23ee3d93e2` |

Both reruns were matched to the selection and to the same source, runner and QA Release as the preceding marketplace checkpoint. The 29 Browser and 78 Native artifacts matched their sizes and digests. TC-BROWSER-008, TC-BV2-003 and TC-BV2-004 passed in both modes. TC-BV2-APP-PROXY-001 passed in Browser. The added retention script checks were applied after those runs and cover all 70 IDs with the original 3,567 steps and 1,550 checkpoints. The current cases contain 3,832 steps and 1,710 checkpoints. No result in this section proves the new application can run without the online engine.

## 2026-12-29 · 01G Core-only integration and real windows

The online runtime, its shell, detached kind, proxy review adapter, preview dispatcher and legacy preference writers were removed together. The app still uses WebView2. Core handles document review, file capabilities, bookmarks, web links, application proxy editing and staged policy evidence. The historical archive decoder can inspect old data. A follow-up must finish the Settings result for validation-only archives and run both upgrade fixtures.

### Changes verified on Windows

- TC-BV2-009 checks the full list of 50 retired commands at startup and after the workflow. All 48 original and two transitional names returned the same missing-command error as an unregistered control. Three live command registrations remain positive controls. Both obsolete URL shapes led back to the main Home panel. The old in-memory rail value was simulated in history. It was never a durable profile field. A saved website still reached link confirmation. Cancel produced no system dispatch or fixture visit. The absent module could be managed from Settings.
- In the final aux1-n sample, 24 package entries, 89 mapped module names and two observations of seven child processes had no CEF indicators. One WebView2 root, main and the expected hidden overlay were present. The synthetic retained file did not change. The QA Release executable had a positive Core marker and zero retired command markers. This limited observation cannot certify every process over time or a release installer.
- TC-BV2-003 checks repeated cancellations of main-window exit with a real draft. The old surface had hosted the shared review dialog even when hidden. The first integration lost that host. A failing layout test exposed the missing dialog. Main now mounts its own single dialog outside the preview. A separate cancellation test reproduced lost focus with delayed frames. The opener is restored when React enables it, provided the same document still owns the operation and the user has not selected another control.
- TC-BV2-005 exercises two independent workspace grants. Both are cancelled twice and rejected with the exact stale-owner reason before expiry. The first integrated observer still invoked the retired grant issuer. TC-BV2-008 also depended on the old request projection. Its replacement observes the actual Browser context plus the controlled HTTP listener. The first control used an incompatible Fetch redirect mode. The corrected run recorded five matching HEAD controls and no page requests. Native still checks its own origin log.
- TC-BV2-OFFLINE-001 used to reject the passive access label along with grant controls. The new assertion requires a single plain text span, its exact declared-asset scope and no online, project or network controls at three points. The original main and detached owners, byte digests, cancellation and explicit reopen still apply. TC-BV2-002 tests the controlled application proxy and an independently stored direct module route. TC-BV2-OFFLINE-MAIL-003 checks a synthetic, unchanged identity ledger. It supplies no signed Mail approval.
- The old live dialog registry is frozen with 104 steps and 36 checkpoints for later plugin coverage. Active Core contracts cover web link, reset, close and transfer decisions, the application proxy and module network forms. The first Tools escape closes a submenu. The second dismisses its parent before navigating. TC-WS-002 checks the seven ordinary rail controls and the temporary HTML position.

### Local receipts

| Windows run | Result | Summary SHA-256 | Receipt SHA-256 |
|---|---|---|---|
| Browser `ret1-b/run-20261229-203305-934712300` | 9 passed, 4 failed in 197.1 s | `deda207b51852f674d404e32b0e378621b920dc196cd45f50145695e81474450` | `fc8f5949d4347f7f8a9851963c7fd0166820587cecae70806be84a14c8b8e9be` |
| Browser `pre2-b/run-20261229-204331-538602500` | 2 passed in 20.9 s | `e8dc9b31ec272938e5725b46fddae89847e563211a00e8bcbc9d57f2363cdeb3` | `2132cf154522960f0edda42d76bb1ae09010b27431a3cb17ddc98dba7e80d169` |
| Native `pre2-n/run-20261229-204332-166951300` | 2 passed in 52.2 s | `58da51f1528198548b16888b00ed257dbca2b42562e338c4b53a71a02e9d9743` | `5ee257f93b10d13d32b8745009883861ff1281936c035af983d7d37c67005fbe` |
| Browser `ret2-b/run-20261229-205219-018659800` | 15 passed, 1 failed in 148.3 s | `8a59da570be59c733758e00849eac076e89f5929b176dc82850209e5b1d3dcf7` | `d13a9cbbf93b4d063b9df2ebda3ff589e3d37c4bf497d2007426fe59d3103465` |
| Browser `ret3-b/run-20261229-205636-273116600` | 24 passed in 205.2 s | `317ff95d5d7313fcac90d29d8a8fbfc5ffe6cbc181714dfa39525a2afbc09a76` | `b1320aec200034abf3bb46ea62530613a49732422052f69622d3411a845d29be` |
| Native `ret3-n/run-20261229-205637-250006000` | 23 passed, 1 failed in 599.9 s | `52da5434f178bc9141ff32605502ef8df25c00cc6d68664217620196ca76f171` | `67176ac0d289ca176bcfb361dcb18a09f4e3433c2eaf5cf80a6b2ba6c04b5014` |
| Browser `aux1-b/run-20261229-210907-347654600` | 5 passed in 49.2 s | `1b92e51b6dcd854c5cfd40e63de511ae8e5e408ea4763e588d4a497138d5f1da` | `f530c2a994971f96843df18e8f521930f4583135748db5511441581709c28df1` |
| Native `aux1-n/run-20261229-210908-186866600` | 6 passed in 160.4 s | `641c226015e2435beb5d09c0bf41b1f3b6b996e14c77ca38c352059a7180a7e6` | `95f8ae8b2914e44dbd44a0b403bc39b3d1796bcf5cd5c850b10152bfd9e36c80` |

The ret1 and pre2 rows use source `e4a2cc0a135ca414c2c32f9a518ef3692c3d9d18e0dc05643426633dff9a3f93` and runner `0fa23bdd0c0866e12722d160222852f8248731e82ae784295ca0433a2f5b0ad0`. The first QA Release SHA-256 was `99ed075313c201babf43b59bfba0429b119eb428862a700f68ea380fa531bd35`. Both pre2 selections passed and 60 artifacts matched. The ret2 Browser run exposed the invalid positive control. The following inputs apply to ret3 and aux1.

- Source SHA-256 `8ddb8c70a6cf2344475592099437435a79b121128631166428342b8f9d592dcd`
- Runner SHA-256 `a1f4928e88603e087935d26716d08d5894e80489570822b62ad1a81a8b401366`
- Isolated `com.taomni.app.qa` Release SHA-256 `0ca29cf2383bffcbe59eeef8c102fefc72a6cb9e5e8442b790cf925735f9d4f6`

Verified the exact selections and all 196 + 678 + 58 + 214 artifact lengths and digests. The retained failure in ret3-n was step 15 of TC-BV2-OFFLINE-001. Its corrected 144 steps passed in aux1-n. The latest results across the two selections cover 27 distinct cases per mode, with no skipped case in either selection. The restart case verified two clean exits across three sessions. Visual review included the Tools menu, the missing-settings notice, General HTML settings, transfer review, reopened split view and unsaved draft. Relevant rules include UI-DLG-04, UI-DLG-06, UI-DLG-10, UI-KEY-02, UI-FOC-03, UI-SRF-04 and UI-DST-02. Original screenshots remain under the listed run and case directories.

The integrated Rust selection passed 477 tests. All 62 changed Rust files passed rustfmt. The workspace formatting check still lists 20 vendored files. The first integrated renderer passed 9,283 tests in 1,102 files with 23 existing skips. After the dialog and focus fixes, 1,030 focused tests passed with three existing skips. The 77 runner tests, TypeScript, production build, contract checks and catalog audit passed. Tool tests in a temporary directory inside the repository first had 29 failures because extensionless test tools inherited the module type. Repeating outside the repository gave 229 passed, two skipped and the same seven failures as the Windows reference. No other platform, system picker, trusted CEF, hosted workflow or publication was part of these runs.

## 2026-12-29 · 01D migration and restore

The integration used two independently built, clean historical QA releases. TC-BV2-UPGRADE-001 used v0.6.13 at `9cc7e79f6`, executable SHA-256 `40dac2ebbb1ea4499fe4ccaf271d0ea3c18251ed8a280980dfbe83f9e273df1f`. TC-BV2-UPGRADE-002 used the pre-refactor checkout at `36fd55db9`, executable SHA-256 `d28ba1a80a09587a0e0d838febddeec15d72d74bf2143ceee67963354d0b7164`. Each writer made a real draft and controlled visit, explicitly changed the document preferences and closed. The second also opened and closed an independent private session. Both used disposable data.

| Writer | First Core start | First restart | Second restart |
|---|---|---|---|
| v0.6.13 | Evidence staged, no committed preference | Ask, revision 1 | System, revision 2 |
| Pre-refactor | Evidence staged, no committed preference | System, revision 1 | Ask, revision 2 |

Every start preserved its profile generation, original draft, legacy record digests, history, key and request ledger. No old URL was replayed and no Browser module appeared. The two settings choices at revision 2 were made through Core. Both original choices kept scripts off. The 002 ordinary identity survived, with no private directory entry left. The six distinct candidate processes each had one WebView2 root. Each first observation covered 89 mapped names and the four restarts covered 83 each. The executable, adjacent files, mapped names and descendant samples showed no known CEF indicators. An exit confirmation and driver-port release were recorded for each of the four transitions. The ordinary restart recorder does not establish the process exit code.

The real Settings backup on each first start had six members, with nonempty ZIP bytes and matching per-member checksums. SQLite held no legacy rows or pending evidence. Neither ZIP had a portable Browser member. The sync8-n archives had SHA-256 `8e3e55172ee3f9b18f61a89b082b300de9f2123548ab86d8c77292c2a28ac653` and `a8a2ef68e4379f8ccaf0c553ed30e7ad7e37453d38913db0b6d9030179d85ba4`. The original profile still contained its staged input. The database copies were checked independently of the archive creator.

TC-BV2-006 checked five phases against the same isolated profile. The initial check, the check before same-name replacement and the standalone result shared one generation. Plaintext history and damaged checksums failed. The replacement invalidated the old approval. Fresh approval verified the single historical member without publishing it or restarting. Only the confirmed mixed restore advanced the generation. The two later observations had revision 19, zero legacy rows, no staged evidence and the retained unrelated setting. The original three ZIPs and the unrelated pre-restore safety copy were checked separately. TC-BV2-RESTORE-001 checked the browser model, focus, keyboard confirmation, ordinary next archive and absence of staged metadata.

## 2026-12-29 · 01G independent document workflows

- TC-BROWSER-008 uses a bound, non-listening port while the application proxy is enabled, saved, read back and disabled. The local tab, draft, actual file contents and effective restrictions remained intact. A failing worker test exposed that Browser never called fixture teardown. Browser now releases completed setups in reverse order before closing the page. A cleanup error preserves the primary failure. Failed traces use portable relative paths.
- The first TC-BV2-LINK-MARKDOWN-001 run stopped at step 124 with the navigator collapsed. The next stopped at step 191 because a new link proposal arrived within the one-second protection interval. The case explicitly expands the navigator, waits across the interval, rules out delayed dispatch and then makes a fresh request. The n6-n first external click after return missed the confirmation at step 180. The fixture now separates the heading from the targets. The native helper verifies the frame and its hit point twice before sending a single gesture. The original miss did not record enough geometry to attribute it to one specific cause.
- Both successful Markdown modes showed six deliveries to the initial target, two to the equal-URL target and one to the external target from the offline document. Only the saved-session action changed recency. The spot checks covered the six local snapshots, one document owner, two file observations and a zero-byte controlled origin log. This conclusion applies only to the case listener. TC-BROWSER-009 still requires the signed online owner and module dispatch.
- TC-BV2-OFFLINE-CLOSE-001 produced nine owner observations per mode, including cancel, save, retry and unchanged discarded files. TC-BV2-OFFLINE-RETURN-001 recorded 26 snapshots across three detached windows and eleven grant transitions. The unsolicited reopen checks, explicit reverse-order opens, owner IDs and final file contents passed. The online parts of the historical mixed work remain open.
- TC-WS-092 initially waited for an obsolete synthetic code tab in an empty workspace at step 7. The updated case opens the real seeded TypeScript file. The two distinct terminal streams survived return, file close, workspace changes and Home. TC-WS-070 recorded 384 frames across eleven native file interactions. The largest observed gap was 78.3 ms under its existing 165 ms threshold. TC-SHOT-N30 recorded generations 1, 2 and 3 of the same resident window. All three cycles purged the artifact, restored main and released the lease. TC-EXPLORER-013, TC-MODULES-019, TC-BV2-OFFLINE-SFTP-001 and TC-SHOT-001 checked their separate entry points.

### Windows integration receipts

| Windows run | Result | Summary SHA-256 | Receipt SHA-256 |
|---|---|---|---|
| Browser `mig4-b/run-20261229-212819-649078500` | 8 passed, 1 failed in 160.5 s | `9d776c1fa90205ab9a93f8035c9ecafe5c4277c1a7b2da1da19a004c80881408` | `2c63a3821512a20a997ce7c9db693e8ad94c09c99f3de4f4d706517bb51bc228` |
| Browser `mk5-b/run-20261229-213436-037417400` | 0 passed, 1 failed in 48.2 s | `e8643d08620f7ea7dce430c221ac3c779fb0a3fe952a8441a930179993585fa1` | `2c0820c7772da1ad03ca54a72967d22f5130a516b277293f207ca0a5767a16d1` |
| Browser `mk6-b/run-20261229-213712-627812000` | 12 passed in 155.4 s | `390afc1fc1ef40c624426cf74b5a09a1f57f1162f30112a3680b8ae61bac901c` | `b2343c0515c819e7a7213756453e468fa1a9fa223ed8d43c3e2d3b64548167e2` |
| Native `up5-n/run-20261229-213606-712237900` | 5 passed in 281.6 s | `4bf20e4249eb2d3d1caae121c11369b70a945e920a2261f4ec6429dc67ff659c` | `4e79e8806ff8695ef93640df050bd039566052b4f467e430b3ed05c54386aacc` |
| Native `n6-n/run-20261229-214142-062922000` | 4 passed, 2 failed in 236.3 s | `3b92ec19c43033454015dd37a00a91897a5393cd34e4bee7e602a505db9e9232` | `a35f2d9273071f4f8a2fd7afb5484e84b019b1d54c65c2711534c607eeb83884` |
| Browser `m7-b/run-20261229-215027-905950300` | 7 passed in 131.2 s | `77ed55b9b7933e2e452c8d9ad5e6a5f6210e42ae34c152779d9e91076cfa3438` | `3304f7ce4cbdb52fdb5a42dcce61d480caa325d1e824a9b2ed259a7a16f64439` |
| Native `m7-n/run-20261229-215029-229356100` | 8 passed in 330.3 s | `1c5d354ec6b7a7954636b63ddb63d5274da50590899579940d57038cd59f1d00` | `3cb04a5dbf78944b19f52a69b3cb0b40ada1540913465bb63497455fb80d7f07` |
| Browser `sync8-b/run-20261229-220000-928648900` | 16 passed in 222.1 s | `4d1a2a98f102d3bb74a5f65220789879471f594892ca3e79b0b3d911624a0db8` | `b6aaa18a7c7a3d35cc5e6e8a82b3db55e7137feb60460cfd29d626fa59b9f203` |
| Native `sync8-n/run-20261229-220914-585311700` | 23 passed, 1 failed in 899.1 s | `524d1681031e88a3d479a810499fc35b97099e0b41e74afde9049bc740236906` | `08df6ec4281c569a3d89d7ffb2a867eb84718b5fc1699a58347afb49b0666fb2` |
| Native `near8-n/run-20261229-222616-991059300` | 4 passed in 131.0 s | `849ed16c832513c9a415b75c16b8a4e7ff52376c2f9eee65109beb824543c4ee` | `0aa3f26b48c19d68a98a79f0c39c9360167599384a9e33586949c3c8dc62ac2a` |

The first seven rows used source `41de8aa037cd39f1b81e419b21ef9d63d47193c68880c9cc41a415d22c8dca7c` and isolated QA Release `0605cfa303f09465648c133c14c8908f601e59f174a522cad0215d453085451f` where applicable. Runner digests were `0dcfeb3ad89dbbf75c0772bd0770e5527433c8910af433a673cc1732b495a5c2` for mig4, `425b58e42ba8b01a3ac62f6d1c947b52898c537fe6ec464524c3cb89e02acc1b` for mk5, mk6, up5 and n6, and `f945641c453a5574265b777a22cfe11b623d485578a619eef3dbdcdaaf69cd56` for m7. The remaining rows used the following content identities.

- Source SHA-256 `c18a70600b5c189a0ba0e29abf62b2e59b06181452c396a426b8175e4d7b01ff`
- Runner SHA-256 `80038f47297cd6bfbf0c706a1ef91b36ac3697303873a20f74aa23ccfd679135`
- Isolated `com.taomni.app.qa` Release SHA-256 `bd2aec886c6560db64f9659e322cec13857dc955fa9b53e5a40454b1cb4233de`

The sync8-n failure was an EdgeDriver session creation error before step 1 of TC-BV2-005. Its unchanged rerun passed in near8-n. Individual artifact sizes and hashes were checked against the runner receipts, including 145, 718 and 139 artifacts for the last three rows. The latest successful selections cover 16 Browser and 26 Native cases. No other platform was executed. The screenshot review covered `standalone-review.png`, `standalone-verified.png`, `mixed-archive-warning.png`, `markdown-ask.png`, `markdown-local-review.png`, `second-document-review.png` and `pending-pair-main.png` under the listed case directories. Rules include UI-DLG-04/06/07, UI-KEY-02, UI-FOC-02/03, UI-DST-01/02 and UI-TAB-03. The first screenshot review detected the old restore placeholder on the verification path and an English singular count, both tracked by new checks. No hosted, installer or signed Mail approval evidence is implied.

### Verified result and Mail handoff corrections

The first combined verification identified inconsistent review text and an ambiguous Browser-only preview model. The updated form uses a neutral credential placeholder and the singular file count. It rejects legacy member aliases, case-colliding members and unknown members in the historical Browser directory before offering an action. The Windows review checked both the displayed one-file inventory and the final no-change state. A repeated click does not authorize a second operation. The archive name, passwords and delayed callbacks belong to the current window and Vault epoch.

The two attachment return regressions reproduced `mail-transfer-required` when the receiving main window tried to reopen an approved pending document. The native command and owner now accept either authenticated receiver after a completed transfer, rechecking the document generation, temporary file and module activation. The tests cover an unread card and a child that already opened the attachment. A locking Vault, revocation, a different file, a stopped module and a stale lease must still close or reject access. The normal Mail Native case downloaded a local IMAP fixture through the Notepad association and verified final cleanup and an empty permission on refresh. It never exercised a real preview grant. The [attended procedure](../../qa-ui-auto-tests/native/browser-v2/mail/return-attachment.md) remains unrun.

| Windows run | Result | Summary SHA-256 | Receipt SHA-256 |
|---|---|---|---|
| Browser `mail9-b/run-20261229-223209-450761100` | 9 passed in 92.8 s | `4c9fc068086cd8d69fa4e8e70d15f19e17806c894c4e7719676d95418b5cbd19` | `dd20071bd5454465c5b4db40bdfe6672aea47d998b1046fb96e4cb548b5f6640` |
| Native `mail9-n/run-20261229-224141-486441600` | 12 passed in 441.9 s | `18429a693057286a48b05f1c563416fce332b5241c5a3e4d149ce4548ab06197` | `2ba61fe20a4c2362ea8cec8c724b450be9adc9b7387c1595cefa1d02cb2cb952` |

- Source SHA-256 `47e463c2e749236adc08816b8f4613c73687f751b7b1702300a9d37eaa3fea93`
- Runner SHA-256 `ab4081014e9d58d3332d1aa9744afc3054fd7f2560c00c236e08c0978f7ca06a`
- Isolated QA Release SHA-256 `c58e6ad01396762319a8e703547cdf32900fa9b4083ab372f5e0a79810304cc2`

Both runs passed without a skip. All 67 Browser and 329 Native artifacts matched the recorded lengths and digests. The two sets of three upgrade launches, their settings and independent backup evidence, the five restore phases and nine link deliveries per mode passed separate checks. Local tests covered 432 Rust cases, 560 focused Vitest tests, 199 runner tests and six Mail-specific checks. TypeScript, the changed Rust files, static mappings, catalog and refactor gates passed. Workspace rustfmt still reports the same 20 vendor files. Windows tool tests had 229 passes, two skips and seven failures. Their seven names matched all three prior baselines, covering Keychain cleanup, Apple module signing and Homebrew library relocation.

The subsequent full Vitest run passed 9,314 tests in 1,103 files with 23 skips. The production build passed TypeScript, the refactor checks and both frontend builds. The test ID catalog was up to date.
