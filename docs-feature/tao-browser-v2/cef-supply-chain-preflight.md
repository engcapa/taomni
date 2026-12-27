# TASK-02A preparation — CEF Windows distribution and sandbox preflight

Research date: 2026-12-27. Status: **candidate only / UNRUN**. This is a supply-chain preflight while Phase 0 QA runs, not a selection approval, downloaded artifact, signed package, or G-CEF-01 receipt.

## Candidate

- Evaluate the maintained [tauri-apps/cef-rs](https://github.com/tauri-apps/cef-rs) Rust CEF bindings, not a replacement for Taomni's Tauri/Wry renderer. Its upstream repository declares Apache-2.0 and MIT licensing and lists Windows x86_64 among supported targets. Other platform support listings are not Taomni validation.
- The published [cef crate API](https://docs.rs/cef/latest/cef/) and [upstream release listing](https://github.com/tauri-apps/cef-rs/releases) show version `158.1.1+158.0.7` as a candidate pair (Rust binding and CEF build series). This is not an assertion that the exact CEF binary archive is a stable-channel release, matches the final Chromium patch or is already verified. Freeze the exact crate registry checksums, CEF archive filename, upstream source revision and archive SHA-256 before building.
- The official [CEF automated build documentation](https://github.com/chromiumembedded/cef/blob/master/docs/automated_build_setup.md) identifies the [Spotify CEF build distribution](https://cef-builds.spotifycdn.com/index.html) as a build source. The candidate package must be materialized from a pinned distribution in a project-local isolated cache; validate actual archive checksums and all extracted license notices. Never use a surprise download during app startup or place artifacts in a real user plugin/profile directory.
- The candidate Rust bindings include render-handler abstractions. Whether they support the required OSR performance, input/IME, popup, download, isolated request-context, and process ownership behavior will be determined by 02B–02E, not API appearance.

## Windows sandbox and signing constraint

The upstream [CEF sandbox guidance](https://github.com/chromiumembedded/cef/blob/master/docs/sandbox_setup.md) changed Windows deployment from M138: prebuilt sandbox bootstrap executables load an application DLL, allowing an independently built client to use the sandbox. The cef-rs README documents the corresponding sandbox feature and DLL-bundle path. The PoC must evaluate the version-matched sandbox-enabled distribution, signed host and its exact CEF resources; no tutorial running with sandbox disabled counts as evidence. The alternative full CEF/Chromium build is not selected without evidence.

Use the plugin's existing package trust/signature boundary and an isolated test signing workflow. Actual code-signing requirements (including bootstrap and DLL compatibility), independent process ownership, atomic materialization and failure behavior still need execution. Do not use a production signing key, install into a real profile, or permit unsigned/mismatched resources to run.

## Required before a pin is accepted

| Item | State |
|---|---|
| Exact Rust binding crate/lock checksums and reviewed dependency/license inventory | UNRUN |
| Exact windows-x86_64 CEF archive, source/build identity, SHA-256 and notices | UNRUN |
| Matching signed bootstrap/client/CEF resources and independently verified sandbox | UNRUN |
| Isolated signed package install, corrupt/absent/mismatched resource and rollback cases | UNRUN |
| Windows real CEF control window and OSR, input, process/route/storage observations | UNRUN |
| macOS/Linux | UNRUN by development scope; individual gate evidence required later |
| Numeric resource/latency budgets and final presentation choice | User approval and PoC evidence required |

Next: 02A must record the above exact inputs and create the isolated signed candidate; 02B–02E provide actual runtime and performance evidence. No plugin product development is claimed here.
