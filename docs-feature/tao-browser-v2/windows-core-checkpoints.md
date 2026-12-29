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
