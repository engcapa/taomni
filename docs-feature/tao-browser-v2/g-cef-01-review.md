# G-CEF-01 · Isolated prototype review

2026-12-28–29 · [Decision rules](../tao-browser-v2-design.md#41-gate-g-cef-01进入完整产品开发前) · [Implementation](implementation.md#task-02e)

**BLOCKED.** This is a working review of the isolated QA prototype. TASK-03A and dependent product work remain closed. No release, platform declaration, performance limit or final presentation choice has been approved.

## Evidence scope

Linux x86-64 has a [separate local QA record](cef-linux-observations.md) for the pinned distribution and both standalone entries. Linux results cannot close any Windows check.

Windows 11 Pro x64 build 26300, Ryzen 9 7950X, 16 cores and 32 logical processors. The OS lists an AMD Radeon adapter with driver 32.0.21045.35002 at 1920 × 1080 and a Microsoft Remote Display Adapter with driver 10.0.26100.10068 at 1870 × 982. The active compositor, input path and physical outputs still need per-run identification. The local machine record is `qa-ui-auto-report/_local/bv2-cef-qa/f13c-machine.json`, SHA-256 `76943900009a04c8db24dff89dbd9cdf0f99548fb5ec7177b1048481a7971ee0`.

The [supply-chain record](cef-supply-chain-preflight.md) identifies CEF 158.0.7, Chromium 158.0.8127.108, the x64 bootstrap distribution, licenses, signed QA packages and installation controls. [Window observations](cef-windows-observations.md) bind individual runs to their actual build, profile, launch conditions and cleanup. Both the first failed launch and the default unsandboxed NetworkService remain in the history.

## Platform decisions

| Target | Decision | Required evidence |
|---|---|---|
| windows-x86_64 | BLOCKED, mandatory | Close all eight checks, review the hosted build and approve measured budgets |
| linux-x86_64 | BLOCKED, [signed QA installation, rollback, retention and startup loss](cef-linux-observations.md#linux-signed-x11) checked locally. [Ordered notices](cef-linux-observations.md#linux-notice-inventory) and [file SBOM](cef-linux-observations.md#linux-runtime-bom) reproduced locally. Codec, redistribution and update responsibility remain open | [Six signed controls](cef-linux-observations.md#linux-matrix-default) withheld the fixture. X11 and XWayland showed blank pixels. Native Wayland lacked surface and stop proof. All 18 supervision cases passed. Network, GPU and zygote isolation still block admission |
| darwin-aarch64 | BLOCKED, UNRUN | Signed native runtime, input and presentation evidence required separately |
| darwin-x86_64 | BLOCKED, UNRUN | Intel requires its own build and results |

| Windows check | Current observation | Remaining condition |
|---|---|---|
| 1. Effective role sandboxes | The default network service ran at medium integrity without an AppContainer. Even after profile correction the requested sandbox failed and a replacement used none. The supervisor withheld the fixture. | Confirm every supported child role in the running candidate with the expected token and no fallback. |
| 2. Offline installation and start | Empty-profile installer, proof, exact runtime tree, interrupted copy, invalid upgrade, activation and rollback verified. | Demonstrate the supported signed configuration from an isolated installation without SDK or development dependencies. |
| 3. Workbench presentation | C is a standalone control window. | Verify B1 first. Evaluate B2 or A if B1 misses the product requirements. A standalone product window needs explicit approval. |
| 4. System input | UNRUN | Verify focus, composition, shortcuts, coordinates, DPI changes and overlays against OS evidence. |
| 5. Egress | The fixed control fixture uses a data URL. DNS and background restrictions do not establish a route. | Verify direct and proxy traffic with independent recorders, including failure, authentication, QUIC and WebRTC. |
| 6. Lifecycle | Failed launches left no Job members. [Twelve Windows Job controls](cef-windows-observations.md#windows-job-lifetime-controls-2026-12-29) verified supervisor and owner loss with inert descendants and an independent same-image process. | Repeat normal close, loss of Core, host crash and repeated transitions with the real CEF process tree and unrelated processes intact. |
| 7. Independent Core | Local QA Release `8493911d7ad4d2e0da25041f31a495375faefa9f80546c7e27292501281f42d4` has no direct CEF imports or adjacent CEF runtime files. Import listing SHA-256 `48e082713263bc24d31091121a834dd37781cb2d1f59388262602d1a16bb9652`. The [two profile upgrades](development-checkpoints.md#cp-00a--workspace-draft-and-core-process-ownership-2026-12-28) observed four distinct candidate processes. Each had one WebView2 root, 86 mapped names and two samples of seven descendants with no observed CEF. The [Core-only integration](windows-core-checkpoints.md#2026-12-29--01g-core-only-integration-and-real-windows) also checked the Windows QA Release with all online handlers removed, a normal WebView2 root and no observed CEF. | Inspect the complete final Core-only bundle and repeat startup and non-browser module tests. |
| 8. Maintenance | Archive hashes, CREDITS and license file checked in QA. | Confirm redistribution obligations, release signing, security-update owner and upgrade response time. |

The [corrected direct launch](cef-windows-observations.md#corrected-profile-and-network-fallback) observed eight loader failures before release. [Eight independent loader controls](cef-windows-observations.md#windows-loader-controls) distinguished an inaccessible directory from a denied sibling DLL under two AppContainer policies. They validate the diagnostic method only. No CEF role has been cleared on that basis.

The [host-first installation](cef-windows-observations.md#host-first-attempt-without-a-trust-transition) was uninstalled after the Windows trust prompt remained unanswered. The certificate set did not change. All seven execution modes in that attempt remain UNRUN. Comparing the two launchers still requires a trusted test environment and a successful independent trust receipt before starting either launcher.

The [early child checks](cef-windows-observations.md#early-child-checks-and-thread-observations) now reconcile Job history and live process identities at three points. Eight standalone loader controls verified sampling before exit. An actual CEF process still needs to demonstrate that its loader thread has access to the signed code and that the live sandbox checks hold through the fixture.

The [subsequent signed small-host run](cef-windows-observations.md#small-host-and-early-loader-failures) verified a separate host and browser. The live NetworkService again used no sandbox. Twelve distinct children returned STATUS_DLL_NOT_FOUND, including GPU, storage and renderer processes. The supervisor stopped before any fixture command and all owned processes exited. Both process layouts have now failed the same network isolation requirement. Neither has earned a presentation or startup budget decision. Initial thread observations did not establish effective loader access.

The [signed pre-registered comparison](cef-windows-observations.md#signed-pre-registered-run-on-windows-2026-12-28) observed two network service PIDs with the expected SID, LPAC and low integrity. The first crashed. Nine other children returned `0xC0000135`. Three later thread samples showed denied access to the runtime directory and the checked images. The run ended at an unreviewed child launch before the blank document. The control is diagnostic only. A stable, supported startup with complete role evidence remains required.

The [installation capability comparison](cef-windows-observations.md#windows-installation-capability-comparison-2026-12-29) distinguished a low-integrity reader from the two LPAC controls. A package-specific grant denied the low reader. The Chromium installation capability allowed that reader and only the LPAC control carrying the capability. This result is limited to two inert files. Applying a shared installation capability to a disposable signed copy requires a scope decision. Check 1 remains open.

The [single signed installation comparison](cef-windows-observations.md#signed-installation-copy-on-windows-2026-12-29) checked all 237 public files and observed GPU and storage startup access. All three network services had the expected isolation and capability at observation time. Two crashed with `0x80000003`. The supervisor refused a utility before the first blank document. Check 1 remains blocked and no presentation conclusion can be drawn. The next useful evidence is the failing service stage and an independently classifiable child history. The trial grants no permission to repeat a trust transition.

The [per-process failure snapshot](cef-windows-observations.md#preserving-failed-launch-evidence-on-windows-2026-12-29) and [network startup markers](cef-windows-observations.md#network-startup-markers-on-windows-2026-12-29) now survive partial observations without turning them into a release decision. Both markers were exercised in an inert Windows Job. A signed run still has to identify the rejected service and establish NetworkService startup progress. Neither an observed marker nor an absent one can approve the network sandbox.

## Historical lifecycle audit on 2026-12-29

The [offline review](../../qa-ui-auto-tests/native/browser-v2/windows/lifecycle-review.md) read all 12 Windows run directories. Eleven recorded a failure, and one lacked a run receipt. The eleven available plans contain 41 slots. Eight contain a failed engine record and 33 have no engine record. None released the test document. Six recorded live Job members before cleanup. All eight recorded zero after cleanup. The 30 run, package and engine JSON hashes were unchanged on recheck. The historical records lack the newer controller pin and process-stage data. The two observed NetworkService exits remain unexplained.

The integrated checkout passed 75 offline tests, including 17 for archive review. The candidate `fd4d5d63fc5055d8` still has build receipt SHA-256 `aeaf7d90bd3b095618ca7f639a449f93b474ea84f933d82b0536089b2652fdc4`. There were no build-input changes and 13 controller differences. The controller digest at this checkpoint is `6d238eb265238344d2b295efedb347747c693763268a627fa80e2b00027c757d`. The local review output `qa-ui-auto-report/_local/bv2-offline-archive-review.json` has SHA-256 `51216e05ae6bf7824f3c4b2185b2d80f7f9e517f4399a2da1b39d73861a4be9c`. It records a read-only review. No live CEF process, trust change, installation, new signature or permission change was involved. A future live run needs fresh scope approval and a verified environment. Checks 1 and 6 remain blocked.

## Offline control and installation review on 2026-12-29

The Windows controller previously consumed an overdue heartbeat before checking its age. A monotonic test clock reproduced a fixture command after 3.000 and 3.001 seconds, and after a slow process census exhausted the 25-second control budget. The corrected controller checks the heartbeat before clearing the pending request and checks the overall deadline before and after writes and blocking observations. A completed command that crossed a limit is recorded as `lateCommand` and fails the control. Its effect cannot be recalled. Cleanup still runs. These are protocol tests with no engine execution.

The [installation review](../../qa-ui-auto-tests/native/browser-v2/windows/installation-review.md) compared seven archived attempts with the preflight record. Five were consistent with their documented scope. One installation stopped partway through. A seven-case upgrade run lacked independent package and update-log digests and did not cover the two host checks. The logs preserve 16 rejected copies and 23 rejected upgrades in total. They do not preserve the actual historical trees and pointer files. No previous installation can be certified again from those markers alone.

The combined 104 offline tests passed. Re-reading the 29 installation records and logs and 30 launch records left their hashes unchanged. The two review outputs under `qa-ui-auto-report/_local/` are `bv2-cef9-install-archive.json` (SHA-256 `2f43ffe51c7eb958402945d77855ea9d3054a65dc3a6f9187d755a2fc898fcc0`) and `bv2-cef9-launch-archive.json` (SHA-256 `11105f7397e866a32e25be89c6622e9904738674a758b11fb3afd3c3ae186770`). The updated controller digest is `4e832742ae2e749a7e2a447a731bf73f0a8df2a3a2ecb1fb3d15b12768b16ce1`, with 50 runner inputs, 19 controller differences and zero build-input differences against the staged candidate. This digest is only an identifier. No new installation, trust change or signed launch occurred. Checks 1, 2 and 6 remain open.

## Process and surface contracts under test

The launch comparison uses the same pinned bootstrap and client. Direct mode gives the supervisor one authenticated local pipe. Small-host mode puts the browser in a second kill-on-close Job and adds a separately authenticated pipe. Both start the child suspended, reject unknown commands, restrict the environment and compare the peer PID with the owned process. The controller checks active images, the HWND, cache directory, child tokens and heartbeat before it lets the client load a fixed document. Closing the window requires an ordered close and shutdown receipt plus process exit. The small host also reports browser exit. The production Plugin API, WebView window lease and permission protocol remain outside this experiment.

For B1 each callback must copy pixels into a bounded, instance-owned buffer. Identify the window, document, geometry revision and frame sequence. Input must reference the visible geometry. Drop stale input during transfer, hide and modal transitions. Retire buffers only after acknowledgement or teardown. Coalesce replaceable frames and recover missing state from a full frame. Keep control decisions and close receipts reliable. Reject oversized or inconsistent regions before allocating, copying or drawing. No pixel data belongs in JSON or the ordinary plugin RPC frame.

## Measurement plan

Keep installation, initial signature checks, cold and warm startup, first interactive paint, OS input to visible change, hidden activity, teardown, package size and disk peak separate. Preserve failed attempts and all raw samples. Record the owner process and browser tree, CPU, working set, private bytes, GPU and frame backlog. Use the workloads and sample counts in design §4.2, separating local and remote displays. Compare the same fixture and cache conditions for each candidate. Report p50 and p95 only when the matching sample set exists.

The 196,030,095-byte base QA archive and the 1,107,050,276-byte logical staging requirement are single packaging observations. Neither establishes a product budget. Thresholds need measured distributions and user approval followed by independent validation.
