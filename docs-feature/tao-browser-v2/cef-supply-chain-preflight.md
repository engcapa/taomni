# TASK-02A preparation — CEF Windows distribution and sandbox preflight

Research dates 2026-12-27 and 2026-12-28. **Candidate inputs verified offline on Windows. The QA package reached a blank control window and failed its default network sandbox check.** See [native observations](cef-windows-observations.md) for the failure, trust scope and recovery checks. Production signing and G-CEF-01 approval remain open.

## Candidate

- Evaluate the maintained [tauri-apps/cef-rs](https://github.com/tauri-apps/cef-rs) Rust CEF bindings, not a replacement for Taomni's Tauri/Wry renderer. Its upstream repository declares Apache-2.0 and MIT licensing and lists Windows x86_64 among supported targets. Other platform support listings are not Taomni validation.
- The published [cef crate API](https://docs.rs/cef/latest/cef/) and [upstream release listing](https://github.com/tauri-apps/cef-rs/releases) show version `158.1.1+158.0.7` as a candidate pair (Rust binding and CEF build series). The local inventory below records the exact candidate archives and source revisions.
- The official [CEF automated build documentation](https://github.com/chromiumembedded/cef/blob/master/docs/automated_build_setup.md) identifies the [Spotify CEF build distribution](https://cef-builds.spotifycdn.com/index.html) as a build source. The candidate package must be materialized from a pinned distribution in a project-local isolated cache; validate actual archive checksums and all extracted license notices. Never use a surprise download during app startup or place artifacts in a real user plugin/profile directory.
- The candidate Rust bindings include render-handler abstractions. Whether they support the required OSR performance, input/IME, popup, download, isolated request-context, and process ownership behavior will be determined by 02B–02E, not API appearance.

## Windows sandbox and signing constraint

The upstream [CEF sandbox guidance](https://github.com/chromiumembedded/cef/blob/master/docs/sandbox_setup.md) changed Windows deployment from M138: prebuilt sandbox bootstrap executables load an application DLL, allowing an independently built client to use the sandbox. The cef-rs README documents the corresponding sandbox feature and DLL-bundle path. The PoC must evaluate the version-matched sandbox-enabled distribution, signed host and its exact CEF resources; no tutorial running with sandbox disabled counts as evidence. The alternative full CEF/Chromium build is not selected without evidence.

Use the plugin's existing package trust/signature boundary and an isolated test signing workflow. Actual code-signing requirements (including bootstrap and DLL compatibility), independent process ownership, atomic materialization and failure behavior still need execution. Do not use a production signing key, install into a real profile, or permit unsigned/mismatched resources to run.

## 2026-12-28 Windows x64 offline inventory

Reproduce with Python 3.11+ using `python scripts/browser-v2/verify_cef_windows.py <cache> --full`. This reads four fixed archives from one local directory, verifies compressed bytes first, then inventories each file without extraction or execution. Run the synthetic rejection tests with `python scripts/browser-v2/test_verify_cef_windows.py`. The local cache is `qa-ui-auto-report/_local/bv2-cef-preflight/`, outside product inputs.

- [CEF index](https://cef-builds.spotifycdn.com/index.json) lists stable windows64 `158.0.7+g8900448+chromium-158.0.8127.108`. Both READMEs identify CEF `89004482e7003e635a6178275ac8c294c1512103` and Chromium `5ff9b21a37fbc784561076fb23670ae4694bb605`. The signed inventory reports ABI hash `289b33a8be8a12a3`. The index provides sizes and SHA-1 only. Both matched. The SHA-256 values below were calculated locally. Independent trust and final package signatures remain required.
- The crate checksums match the crates.io sparse index. Both manifests declare Apache-2.0 OR MIT. Upstream Cargo.lock hashes are `8ed3b37a8cb0fd76befad2b259c3cb15ea3faba0bc46f87c7f6625e873b6c82d` (cef, 257 entries) and `3fee7699a9cefb421ae3f056b2f563c4cbcad01d2aaea4bf6207657961dbb931` (cef-dll-sys, 162 entries). Both include download-cef 3.0.1. The binding enables the sys sandbox feature by default. The sys build script may download when CEF_PATH is absent or invalid. An actual candidate build needs a verified local distribution, its own reviewed dependency lock, and network isolation during the build.
- Both distributions include the same BSD LICENSE.txt (`2e69c36a7eaa4fa153426eab635c607ea0356cbc7a68a70f42a49e8ab8eb8106`) and Chromium CREDITS.html (`91a11616a26abb8ad1ffc273e85661a1374c5e7fedc9821ae15af7e8f5ca907f`). Preserve them in any candidate. License review of the final transitive set is pending.

| Archive | Bytes | Files | Expanded bytes | SHA-256 |
|---|---:|---:|---:|---|
| cef-158.1.1+158.0.7.crate | 3,922,984 | 57 | 54,036,775 | `cda3f0e9aeb51f330a523b065cb3d5cf393e71a8552b3699f4f617c19de3a9b1` |
| cef-dll-sys-158.1.1+158.0.7.crate | 3,010,870 | 18 | 19,955,360 | `0d2ef22ff483efebbb5eba85d75c56a5854d0ee75e58a68a37af94afc6a05f33` |
| cef_binary_158.0.7+g8900448+chromium-158.0.8127.108_windows64_minimal.tar.bz2 | 181,219,954 | 984 | 455,116,828 | `023833365c59078555fc083642083dfdd047213bc91f2fbf54074089bfc3e9af` |
| cef_binary_158.0.7+g8900448+chromium-158.0.8127.108_windows64_signed.tar.xz | 145,473,732 | 237 | 440,785,510 | `7f60fe3af9b22a252b314aa1da1172e89120a04236aaf2b7771aa0e155a936d6` |

Windows Get-AuthenticodeSignature on individually hash-checked copies reported Valid for signed catalog.cat, Release/libcef.dll and Release/chrome_elf.dll (Spotify AB, certificate thumbprint `3906F72B1D5FA45A6334A8590495FAEB93347E5B`). The signed archive has no EXE. Minimal includes Release/bootstrap.exe and Release/bootstrapc.exe. Both, plus its libcef.dll and chrome_elf.dll, reported NotSigned. The libcef.dll digests also differ. Do not infer a signed sandbox host by combining inventories. No downloaded executable or DLL was launched. The subsequent Windows observation below verifies catalog membership. Signed bootstrap/client compatibility, Defender, installation and sandbox behavior remain unverified.

## Windows catalog membership (2026-12-28)

Run the [Windows observation](../../qa-ui-auto-tests/native/runbooks/verify_cef_catalog_windows.py) with Python 3.11+ and Windows SDK SignTool. The input is the local cache above. The command reuses the offline pin verifier, copies only the signed distribution into a new temporary tree, checks the signed catalog and the SDK tool, and runs `signtool verify /pa /c` against each payload. It checks staged bytes again before removing its tree. Neither CEF nor the bootstrap is executed.

```powershell
python qa-ui-auto-tests/native/runbooks/verify_cef_catalog_windows.py qa-ui-auto-report/_local/bv2-cef-preflight
python -m unittest discover -s qa-ui-auto-tests/native/runbooks -p test_verify_cef_catalog_windows.py
```

- The first invocation stopped at PowerShell module loading. The corrected run uses the built-in Windows PowerShell modules for Authenticode verification. Catalog SHA-256 `553ca3a9905ffee4ab0485070426baf9306a5078870d038c446cd9359f0b4129`, signer thumbprint `3906F72B1D5FA45A6334A8590495FAEB93347E5B`. The Windows SDK 10.0.22621.0 SignTool SHA-256 is `cd8015e0de5f7aff52ea1971f58c7853ad7b53380b5bed685b60de76947cd9fa`.
- All **236 of 236** payloads in the pinned signed archive returned exit 0 with this specific catalog. The catalog itself accounts for file 237. A copy of `Release/resources.pak` with extra bytes returned 1 and the unchanged original returned 0. Six synthetic tests passed. Per-file local receipt `qa-ui-auto-report/_local/bv2-catalog2.json` SHA-256 `fcb1a713344beb604949d03b7cd3cc7cd947991deba5443cdaa7507bada8cc90`.
- This measures the supplier catalog only. There are still zero EXEs in this archive. The separate minimal distribution, a Taomni host and client DLL, and any future signed package require their own checks. No production profile, signed catalog registration or package installation was involved.

### Reopening the supplier tree on Windows (2026-12-28)

The same runbook now stages the verified distribution in an empty temporary child, checks available disk space against the expanded inventory, verifies each payload against the specific signed catalog, and checks the exact tree before a same-parent rename. It refuses unlisted directories or files, hard links, reparse points, missing entries, digest or size changes and DLLs without the expected AMD64 PE32+ image headers. It only renames to a fresh sibling. Opening and verifying the resulting tree again checks the copied files independently of their earlier stream reads. The probe never writes an active plugin pointer, invokes an image loader or modifies an installed version.

On the pinned Windows input, SignTool accepted 236/236 members, rejected the changed resource and accepted the original on retry. All 237 files including the catalog were rechecked after rename. Six DLLs passed the header check (chrome_elf, d3dcompiler_47, dxcompiler, libcef, vk_swiftshader, vulkan-1). Local JSON `qa-ui-auto-report/_local/bv2-cef-vendor-tree.json` SHA-256 `d259f395ad1d20256f0f2693cf596d716cf831e9c959458a6d50fabfd859210d`.

Run `python -m unittest discover -s qa-ui-auto-tests/native/runbooks -p "test_*cef*.py"` for 16 unit checks. The wrong-architecture and damaged image inputs are synthetic. Space exhaustion and rename refusal use injected errors. A real hard link and an occupied destination are refused on the temporary filesystem. An independent prior-version sentinel is checked after each new test. Real package install, crash recovery, concurrent mutation and sandbox startup remain separate checks.

## Disposable Windows Authenticode build (2026-12-28)

The first control client uses the C++ wrapper in the pinned minimal archive. This isolates the upstream bootstrap and sandbox contract before choosing a production binding. The [pinned sandbox instructions](https://github.com/chromiumembedded/cef/blob/89004482e7003e635a6178275ac8c294c1512103/docs/sandbox_setup.md#windows) specify a single bootstrap EXE and adjacent client DLL. The [corresponding signing instructions](https://github.com/chromiumembedded/cef/blob/89004482e7003e635a6178275ac8c294c1512103/docs/code_signing.md#windows) require a matching bootstrap and chrome_elf identity. No component from the separate Spotify catalog tree is substituted.

Run in a Windows x64 Visual Studio 2022 developer shell with MSVC, Ninja, CMake, Windows SDK, PowerShell 7.4+ and Python 3.11+. Keep the printed receipt hash separately for the installation check.

```powershell
python qa-ui-auto-tests/native/browser-v2/windows/candidate.py qa-ui-auto-report/_local/bv2-cef-preflight
python -m unittest discover -s qa-ui-auto-tests/native/browser-v2/windows
```

- The build inspects the compressed input and member inventory, validates the extracted SDK, compiles a Release DLL with the official wrapper, and keeps the GUI bootstrap, runtime files, locales and both notices. The client requires API 15800, a matching version and sandbox hash and a connected parent supervisor. There is no standalone URL or sandbox opt-out. The CEF code is confined to the QA harness.
- The signing script creates a single-use 3072-bit RSA code-signing identity in memory. The key is disposed after signing and has no trust-store installation or timestamp. Verification requires the specific Windows Authenticode result `CERT_E_UNTRUSTEDROOT`, the exact certificate SHA-256, the QA subject, and a one-certificate chain for code signing in an in-process custom trust store. A generic PowerShell error cannot pass. Microsoft's d3dcompiler_47.dll retains its original bytes and Windows trust check. QA trust is valid only within the exercise. Distribution still requires a separate signing and timestamp decision.
- On this machine MSVC 19.44.35230 built 218 targets. The fresh directory and reopened sibling contained 236 files, 445,755,438 bytes, including seven QA-signed images and the Microsoft file. Unsigned client SHA-256 `6e3e16fdf4e3cc577bb59ac4d7656c1364fbde5deda92dbad882545bdfea4c16`. Initial local build receipt `bv2-cef-qa/candidate-1de3d69acd1cf1b3/build.json` SHA-256 `d925e2784e0f0be657fc5fd2ddd89ec2115a04488724e1fc5a121ad70b2680a7`. A wrong certificate pin was refused. A byte changed in a copy of the signed bootstrap produced `TRUST_E_BAD_DIGEST` (80096010). The original passed again. Four layout/PE unit tests passed. Neither successful signing nor the existence of a sandbox pointer proves live renderer isolation.

## Isolated module envelope and installer (2026-12-28)

```powershell
python qa-ui-auto-tests/native/browser-v2/windows/package_qa.py <candidate-directory> <build-receipt-sha256>
```

The Python runner requires cryptography with Ed25519 support. It checks the separately retained build receipt, all signed bytes, the pinned QA certificate and both negative controls before constructing a provisional, Windows-only, zero-grant QA manifest. This control executable has no renderer, catalog entry or production host RPC registration. It exists exclusively for the supervised test. The compressed archive includes the runtime inventory, exact SHA256SUMS and application metadata. Each invocation generates a fresh in-memory Ed25519 identity, uses streaming Minisign ED and signs the identity, version, platform, Core API and archive SHA-256.

The opt-in Windows library fixture is compiled only for tests. It checks release-key refusal, verifies the package with the single-run test public key, uses the actual Core extraction, staging, activation, proof and reopen code and runs a second signed unit upgrade fixture with a missing helper and then a changed client. Both failed stages must preserve the current pointer. A separate test process reopens the installed proof, marks the module uninstalled, deletes the code trees and checks a retained data sentinel. The Python owner removes its disposable directory under the Windows temp directory. No production trust configuration changes.

Local receipt `bv2-cef-qa/candidate-1de3d69acd1cf1b3/install-a98261e9d696ba1d/package.json`, SHA-256 `d57fb434ab94cf06774b5732f53a49b440f6e74a4aaced61f9bcc73c3a6d308a`. The first archive was 195,949,703 bytes, SHA-256 `69843583ed1d1fc1dd8b874f34736b17e15456faefd7bab3689e2bcb1f03e5a5`. Both Rust opt-in fixtures passed, with 23 related Rust unit tests and six Python layout, PE and package tests passing separately. The debug fixture durations include Cargo and unoptimized hashing. They are unsuitable for product latency budgets.

## Signed install followed by Windows runtime copy failures (2026-12-28)

Run the [fault matrix](../../qa-ui-auto-tests/native/browser-v2/windows/fault_matrix.py) with the same requirements as the installer and Windows Python 3.12+ for `Path.is_junction()`. The exercise uses an isolated Windows temporary directory. It never loads a CEF image or changes the certificate store.

```powershell
python qa-ui-auto-tests/native/browser-v2/windows/fault_matrix.py <candidate-directory> <build-receipt-sha256>
python -m unittest discover -s qa-ui-auto-tests/native/browser-v2/windows
```

The runner verified and installed a newly signed QA module from the same candidate, reopened the active version and materialized one known-good tree. Seven subsequent attempts to publish a second tree failed for the expected individual reasons.

| Input in a disposable copy | Observed rejection |
|---|---|
| Removed bootstrap | Missing staged file |
| Changed byte in the client DLL | Inventory digest mismatch |
| ARM64 PE header on the bootstrap and then on the DLL, each with a matching test inventory digest | Two distinct x64 image checks |
| Extra hard link to resources.pak | Linked file |
| Actual NTFS junction to a sibling QA locales directory | Redirected entry |
| Quota of 445,755,437 bytes, one byte below the required size | Insufficient space before copying |

The quota only lowers the actual free-space reading. No disk was filled. Each refusal left the active pointer byte-for-byte unchanged, both existing trees fully verifiable, the requested destination absent and no partial sibling. A clean retry published at that same destination. Reopening the install, uninstalling the code, retaining the data sentinel and removing the QA root passed. All 34 Python unit tests passed. These controls exercise materialization after installation. A failed signed upgrade through the complete installer is a separate check.

Local receipts under `bv2-cef-qa/candidate-1de3d69acd1cf1b3/faults-cb99446778b1048a/` bind the module SHA-256 `1ca88049278021b78c7ef41286b8192e41085940850de50db89d6218d6d1db18`. The SHA-256 of `faults.json` is `9a5a4b04e33ac83ffb8abb8f220e2a61c6c8157db2349969edfaeba9f1d5c0ae` and that of `package.json` is `24b6658ea86fb92b2a6e7d2a1864217ff2c9b797585125974b30cbb1cfcd8f01`.

## Full-size signed update controls on Windows (2026-12-28)

```powershell
python qa-ui-auto-tests/native/browser-v2/windows/update_matrix.py <candidate-directory> <build-receipt-sha256>
python -m unittest discover -s qa-ui-auto-tests/native/browser-v2/windows
```

The [update runner](../../qa-ui-auto-tests/native/browser-v2/windows/update_matrix.py) uses one fresh, in-memory module key per run. It signs the initial version `0.0.1-qa.1` and each full ZIP for `0.0.2-qa.1`. The clean update changes only the package version. The Authenticode images and the pinned CEF build remain the same. No engine process, certificate installation or production key is required for this test.

The first attempt stopped during the initial install when the terminal session was interrupted. Its log under `updates-d2f76e54fffe9e1a/` contains no success receipt. The abandoned QA roots and private staging files were checked against their original archive and inventory hashes, screened for reparse points and sent to the Windows Recycle Bin. The package runner now records the disposable directory name, public verification material and explicit incomplete state before the install and after proof verification. A completed run still requires separate operation, uninstall and cleanup results.

The fresh run under `bv2-cef-qa/candidate-1de3d69acd1cf1b3/updates-157199ca923cc099/` passed all seven rejection controls. Only the first three are generic installer decisions. The [Windows-only Rust fixture](../../src-tauri/src/plugin/verify/cef_windows_qa/updates.rs) adds the remaining checks to the verified candidate before staging.

| Signed update control | Decision observed |
|---|---|
| Missing host with an otherwise consistent file list | The declared entry was absent |
| ZIP link in place of the English locale | Archive links and special files were refused |
| Changed DLL with its previous SHA256SUMS entry | The exact package contents check failed |
| Changed DLL with a matching outer checksum | The pinned inner runtime identity differed |
| ARM64 bootstrap and then ARM64 client with matching outer checksums | Two distinct x64 PE checks failed |
| Valid package with a one-byte budget deficit | Required 1,106,610,806 logical bytes for the immutable files, retained proof and one runtime. The injected quota was 1,106,610,805 |

Each refusal required exactly the original version directory, no extra staging tree and an unchanged active pointer. With real free space the same clean package staged, reopened and activated. The production rollback operation selected the original version and left the new one available as its predecessor. The fixture rechecked the old proof and restored the original pointer bytes. The runner then independently materialized the new version and verified the Authenticode identities, both runtime trees, the active version, code removal and the retained sentinel. The final package report recorded removal and cleanup. The test does not cover a different CEF engine version, live engine data migration or a release catalog.

- Base package SHA-256 `8fed5792c97007bcc14632294af9c9dac5842fc474f1c308926611a9bdd04561`
- Clean update SHA-256 `efd01c0e8a62604ee25bddd7a0deb98deb25ef11b335420a332f70da144f1a5a`
- SHA-256 of `updates.json` is `492bdcf1aebcc51dba4d9f17f3653da26148a89e0e85113f29a8a69a422ae3b1` and of `package.json` is `3f916c03ce3a396b379fe35ac443a7645167e4ca57be8f4a2595165252d7c0bf`
- SHA-256 of `updates.log` is `a8c3ad28faf3ee3e80c0a351ca29322a229b22890252df6b971772b5cdb403a4`. All 37 Windows runner tests and 30 filtered Rust tests passed. The three ignored fixtures from that unit command were executed individually by the runner.

## Two signed Windows process layouts (2026-12-28)

The second QA payload adds an independent 157,016-byte x64 comparison host. Its Win32 entry supervises the same signed bootstrap used by the direct layout. The package manifest still identifies the bootstrap. Only the isolated supervisor selects the additional host for comparison. The CEF client now locates the exact disposable profile from the installed runtime path and a 16-character run ID. The bootstrap changes the working directory, so that directory cannot identify a profile. The native CTest passed the valid path and rejected invalid IDs, unrecognized image names and changes to the fixed path components.

The local candidate is `bv2-cef-qa/candidate-d32a838da9586b96`. SHA-256 of `build.json` is `0b7dcc0cd1bb3a82656b32b1b73a4cdcffb398201290358098bf6f1c8953befe`. The manifest lists 237 files including eight QA-signed images and the Microsoft-signed D3D compiler. The public certificate pin and all eight signers matched before execution. No private key was retained. This is a separate QA identity from the first candidate.

The signed installation, upgrade and rollback controls all ran **without platform trust for the QA leaf**. The extra host has independent missing-file and wrong-machine controls at both materialization and upgrade. The generic installer still verifies the module entry, signature and exact ZIP tree. The QA preflight rejects a missing supervisor, an unexpected machine, changed payload or insufficient quota before staging. The three ignored Windows Rust fixtures ran separately through the supervisor. The filtered Rust command passed 24 other tests. The runner compares the archived proof, old version and byte-exact restored pointer, copies the clean update after rollback, then uninstalls and checks retained data and final cleanup.

| Local receipt | Observed result | SHA-256 |
|---|---|---|
| `faults-08304d822e51d51f/faults.json` | Nine controls refused, original usable, same destination recovered | `1efd956525b228f6e9b3c4b561efb32c53a2721c0e4b0ebe3742f3c5487407ff` |
| `faults-08304d822e51d51f/package.json` | Original installation reopened, removed and cleaned | `88294a03b6ae07ff4ce7514b81801cb1ae1074fb3851a1318058f1fc8fa433d3` |
| `updates-0dce3ce91aa24972/updates.json` | Original seven update checks on the larger build passed | `2203925d871f6cd41dd10bac815d68d0b0243651d63d82f2b942d3cae924912b` |
| `updates-1aa11e4095d49efb/updates.json` | All nine controls refused, clean upgrade and rollback passed | `c0f7707c761b840dac9b02698c52e1dc66e8a9e0ba70c810c32bb19acb3cbb8f` |
| `updates-1aa11e4095d49efb/updates.log` | 340.56 s in the upgrade fixture, logical quota of 1,107,050,275 bytes refused by one byte | `bc49b0df735134a5bec05a48a5a779f1b081917ec8a0c4b4e5640b4897bff23d` |
| `updates-1aa11e4095d49efb/package.json` | Cleaned after real install, reopen and uninstall | `128c519710cca7308c4ccae05bb099eb2a79437643b1de1dd18edd2c58575d3a` |

The full update run used base archive `342e13a11c412317d8ca2be3483906bdea77361fbc9f970fb3bd4b846e9bf1b7` and clean update `732ad42cc8332af0cecefff346bd2b0f9e07b88beb9dc471abea505c25cc41d8`. The clean update changes the envelope version and preserves the CEF distribution. An actual CEF security update and the distribution signing process remain outstanding.

## Required before a pin is accepted

| Item | State |
|---|---|
| Exact Rust binding crate/lock checksums and reviewed dependency/license inventory | Upstream checksums verified, final lock and license review pending |
| Exact windows-x86_64 CEF archive, source/build identity, SHA-256 and notices | Verified in the installed disposable Windows QA payload |
| Matching signed bootstrap/client/CEF resources and independently verified sandbox | QA payload signed and reopened. Default network service failed live token checks |
| Isolated signed package install, corrupt/absent/mismatched resource and rollback cases | QA install, proof, nine materialization refusals, nine signed update refusals, activation, rollback and uninstall passed. Release path pending |
| Windows real CEF control window and OSR, input, process/route/storage observations | Blank top-level window and process census observed. Fixture release denied. OSR, input, routing and storage UNRUN |
| linux-x86_64 | [Archive, notices, C API, ELF policy and matching local builds](cef-linux-observations.md) reviewed. Gate remains blocked |
| macOS | UNRUN. Each architecture requires its own gate evidence |
| Numeric resource/latency budgets and final presentation choice | User approval and PoC evidence required |

02A still needs integration of the prototype checks with the release path, release trust review and hosted evidence. 02B–02E provide actual runtime and performance evidence. No plugin product development is claimed here.
