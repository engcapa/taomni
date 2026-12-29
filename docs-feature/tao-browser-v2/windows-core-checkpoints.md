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
