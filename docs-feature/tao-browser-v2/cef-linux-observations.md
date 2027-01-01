# Linux CEF QA observations

2026-12-29 · [Tasks 02A and 02B](implementation.md#task-02a) · [G-CEF-01 review](g-cef-01-review.md) · [Windows record](cef-windows-observations.md)

**BLOCKED** for linux-x86_64. This is a local, disposable experiment on Debian 13, glibc 2.41 and Linux 6.18.64. It grants no platform eligibility or release trust. Core, the plugin catalog and the production signing path do not consume this candidate.

## Distribution identity

The [CEF distribution index](https://cef-builds.spotifycdn.com/index.json) lists `cef_binary_158.0.7+g8900448+chromium-158.0.8127.108_linux64_minimal.tar.bz2`, 339,832,832 bytes, SHA-1 `8254a68ce46a6eff19c76ad964dcab5f5d50b02d`. The locally pinned SHA-256 is `c3000d1c405d083ecc8607908a1c211a1ea069c208a129de32d1fdf462381085`. The index checksum is an additional consistency check. Independent supplier verification and release license review remain open.

- CEF commit `89004482e7003e635a6178275ac8c294c1512103`, Chromium commit `5ff9b21a37fbc784561076fb23670ae4694bb605`. Linux C API 15800, hash `8897ebe542a667ae7611766e9f5be0d6d3d4d471`. This SDK has an empty `CEF_SANDBOX_COMPAT_HASH`. No inference about Linux runtime confinement follows from that field.
- The offline reader checks size and both digests before opening the tar stream. It rejects unsafe paths, nonregular payloads and links. Files have fresh local permissions. The canonical map of 971 SDK files (1,612,952,405 bytes) hashes to `552592c6f32bb3664b0b5efdb38e8b99052cb7fc7c19e30db6f637ae4f68dfc4`. The build rechecks every member, including headers.
- The payload includes three libraries, the snapshot and Vulkan manifest, four top-level resources, all 220 locale files, `LICENSE.txt`, `README.txt` and Chromium's `CREDITS.html`. The [pin](../../qa-ui-auto-tests/native/browser-v2/linux/distribution.py) includes the exact license and credit digests. The SDK's `chrome-sandbox` is excluded. No privileged helper was installed and no system policy was changed.

## Reproducible local build

Use an unprivileged x86-64 account, a new owner-only directory on an executable mount outside the checkout, the exact archive above in that directory and Python 3.12. The commands have no fetch step. The first command admits the archive once. The second stages fresh output on every run and validates any existing candidate at the computed destination.

```sh
cd qa-ui-auto-tests/native/browser-v2/linux
python3 distribution.py "$cache"
python3 build_candidate.py "$cache"
python3 -m unittest test_distribution test_runtime_image
```

The build uses the distribution's C API and g++ 14.2.0 in C++20 mode. It records source, tool and output hashes, compiler options, environment, ELF requirements and SDK identity. The client supports direct supervision and small-host supervision. Only the client links CEF. The host and client communicate through inherited Unix sequenced-packet sockets with kernel credentials, independent challenges and ordered counters. There is no general URL or script command. The client starts with an isolated profile and a blank control. A separate explicit command gates a single compiled-in offline fixture. Neither presentation nor role confinement can be credited from a build.

Two clean staging runs on this host produced identical summaries in `qa-ui-auto-report/_local/linux-cef-build{1,2}.log`. The canonical inventory SHA-256 is `1e116bb2f0b49196e00779b0e3b0a1e60f7fa2dbc5bcc7afead77efba2eb99e5`. The 234 files occupy 1,607,021,633 logical bytes. These are raw staged sizes. No disk or latency limit has been proposed.

| ELF file | Highest required GLIBC tag | SHA-256 |
|---|---|---|
| taomni_cef_host_qa | 2.34 | `af96f06212b51777dd32a9c82ac33b8411a311a49f2b2e3cc0d127d7836c3676` |
| taomni_cef_qa | 2.34 | `7971118639b8d23842318b59c446eb251142bf842566d0ec26d385b021b3dd94` |
| libcef.so | 2.25 | `bb53fd6cb222177012dd6ef41186ccb6abe6f19d2beabea22a2c8606bec353a3` |
| libvk_swiftshader.so | 2.17 | `988f57a051c7f29f45ffc232d2bb16525cd072fbedd6b7c98c23070fa63f3148` |
| libvulkan.so.1 | 2.16 | `c080723b680c19e7756d985257a50c260c52823bd7dc9f8802df8b023c6a2672` |

`readelf` checked class, machine, interpreter, dependencies, GLIBC requirements, stack flags, RELRO and library search paths without loading these files. The two executables also require PIE and immediate binding. Only the client and libcef have a RUNPATH, exactly `$ORIGIN`. System dependencies must resolve to root-owned files under the system library directory with group and other writes denied. Actual loaded paths and multi-distribution compatibility require runtime evidence.

All ten archive and image policy tests passed. A private temporary directory on the real `noexec` mount at `/run/lock` was refused and removed. Filesystem injection tests are separate from physical low-disk and multi-filesystem testing. The V-04 exercises here supplement the proposed signed-runtime and engine-launch cases. They do not count as registered YAML results, hosted receipts or user budget approval.

## Linux storage and interruption controls

`python3 storage_controls.py` runs only the isolated Linux publication code. It creates private 2 MiB and 8 MiB tmpfs mounts with bubblewrap. The mounts must be new, distinct and exactly the declared sizes. Neither the SDK nor a plugin installation is mounted. The small local test files carry no application data. A failed mount or an unexpected error is a failure of the control.

- Two local runs (`_local/linux-disk-controls1.log` and `_local/linux-disk-controls2.log`) observed 2,088,960 bytes available initially and 1,040,384 after allocating a further MiB. The 1,572,864-byte incoming file fit the initial preflight. The subsequent preflight refused it. An actual write after the loss of space returned ENOSPC (errno 28), and reclaiming the unpublished copy restored the initial capacity.
- The test terminated the isolated writer after file sync and before rename. The existing version retained its directory identity, marker and activation digest. The next attempt rejected replacement of an existing destination and published a new private tree without consuming the abandoned one. Both mount namespaces went away on exit.
- Repeated after requiring private directory descriptors and checking source owner, mode, identity and change time. The observer verifies the newly synced file and the directory after Linux `renameat2(RENAME_NOREPLACE)`. The local distribution, ELF and publication tests passed 15/15. Additional controls cover hard links, changed content, redirected parents and dangling destinations.
- These are real kernel errors on disposable volumes with synthetic files. Full signed package staging, reboot recovery and physical power failure require separate evidence. No production limits were set by these controls.

The first attempt at the full signed lifecycle timed out waiting for a Cargo artifact lock (`_local/cef-lifecycle1/install.log`). The first isolated Rust test checkout also omitted nine compile-time test inputs. The disposable package directory was removed. The receipt says `installationPassed=false` and `cleanup=true`. The missing inputs were restored and verified against Git object IDs at 07290fc0a before the next build.

<a id="linux-signed-x11"></a>
## Signed packages and the first X11 control on 2026-12-29

The second lifecycle run finished at 20:12 UTC. Its overall exit code was **1**. The installation and cleanup checks passed. Neither layout met the conditions for releasing the compiled-in fixture. The `linux-cef-qa-v1` evidence remains blocked even if the classifier later changes.

The isolated checkout used the Core verifier at `07290fc0a` with the [test-only Linux adapter](../../src-tauri/src/plugin/verify/cef_linux_qa.rs), the local QA sources and the restored pinned build inputs. The adapter exists only in Linux x86-64 Rust unit tests. It has no IPC, launch or production trust path. An in-memory QA signer signed both complete ZIP files. The adapter checked that the embedded **release** key rejected them before accepting the run-specific public key. No certificates or catalog entries were added. The two versions deliberately use identical engine bytes to isolate the activation and rollback path.

| Item | SHA-256 |
|---|---|
| `0.0.1-qa.1`, 1,607,106,343 bytes | `472e90b91a7ae4b6701eae2d51c7c4de8ca8a088f9ececb0b3c59a7bc02fc9fd` |
| `0.0.2-qa.1`, 1,607,106,343 bytes | `525521ec04274774b884ed1273610fcc4f8f7f833915c4eb47933da13e6efda6` |
| Rust test executable | `f21859c7126f262004793811cb67d924b44aa7764e262a78f045f09abf7260af` |
| `qa-ui-auto-report/_local/cef-lifecycle2/receipt.json` | `3a305144da0c51fb15b0ec1ee3cc646df3fce55dcaabf07fe94bd899e23274df` |

All 180 recorded input digests were checked again against the original experiment. The four log files and seven process receipts were checked against the recorded hashes. The receipt covers verifier, manifest, lock, plugin and runner inputs. It does not attest the entire build environment. No report, archive, engine or private key belongs in source control.

### Installation checks

1. Install and reopen the verified files in an empty `com.taomni.app.qa` directory. Check the active pointer, retained archive, ELF headers, library search paths and the reviewed inventory. Materialize only from the installed version and mount the resulting runtime read-only for each offline launch.
2. Refuse 11 runtime faults. These covered either missing executable, wrong machine for either executable or libcef, changed libcef, redirected ICU data, hard-linked resources, missing credits, one byte below the size requirement and an existing rename destination. The original active pointer stayed intact.
3. Reopen the original after the two controls. The real installer also refused a missing, changed or linked host in the second verified tree. Each failure left the second version unpublished and the first active. Stage the intact upgrade, activate it, roll back, then rebuild the runtime from the restored version.
4. Record uninstall, remove code and runtime trees, retain the four-byte data sentinel and remove the entire disposable root. Rust reported 1,994.60 s, 2,671.72 s and 526.04 s for the three test invocations. These include debug verification on a shared build machine and are unsuitable as release performance budgets.

### Control observations

Both topologies ran inside isolated mount, PID and network namespaces under an unprivileged Xvfb session. Only loopback was present. No user profile, SDK or checkout supplied the CEF libraries. These controls deliberately stop before fixture release unless the process, window, heartbeat and sandbox observations agree.

| Topology | Authenticated sequence before close | Observations | Overall control | Exit |
|---|---|---|---:|---|
| Small host | accepted, engine, initialized, blank | 55 snapshots, 3 samples of 11 processes | 5,010.601 ms | 0, no residue |
| Direct | accepted, initialized, blank | 49 snapshots, 3 samples of 10 processes | 6,315.581 ms | 0, no residue |

Three heartbeats per layout were recorded. Neither blank event had independently verified window pixels. The first observer classified too many processes as browser and could not establish the renderer, GPU or network service identities. Redacted role summaries cannot recover the original argument boundaries. A reported blank event is insufficient to infer delivery of a page, JavaScript, a visible frame or a working sandbox. Both controllers withheld the fixture, requested close and observed stop and exit. `standalonePassed=false`, `sandboxGatePassed=false`.

Five additional authenticated startup interruptions left no owned processes and the unrelated sentinel survived. Observed termination times for owner, entry and engine loss under the small host were 24.2, 6.0 and 14.1 ms. Direct owner and entry loss took 22.2 and 26.0 ms. These results cover failure during startup only. The controller was an isolated stand-in for Core. They do not prove recovery after page load, a real Core crash or G-CEF-01 check 6.

### Repeating the experiment

Use a clean version-matched source checkout with all Rust test fixtures, cached locked Cargo dependencies, `cryptography`, desktop build prerequisites, bubblewrap with unprivileged user namespaces, Xvfb and xauth. Supply the reviewed cache from the build above and a fresh output path inside a private directory. The scratch volume needs executable mounts and at least twelve times the runtime size plus one GiB, apart from compilation. Run with a dedicated display and no external network.

```sh
cd qa-ui-auto-tests/native/browser-v2/linux
python3 -m unittest discover -s . -p 'test_*.py'
xvfb-run -a -s '-screen 0 1440x900x24 -nolisten tcp' python3 probe.py "$cache" "$output" --matrix --x11 --loss
```

The v1 sources passed 42 Python unit tests. Treat a missing report, altered input, control failure or incomplete cleanup as a failed experiment. This is supplemental V-04 evidence for 02A/02B. TC-BV2-010 and TC-BV2-011 remain proposed case IDs. This run provides no hosted signature, platform eligibility, embedding or performance approval.

<a id="linux-control-matrix"></a>
## Linux control matrix and receipt review

Keep the [original failure at 13785e5c1](#linux-signed-x11). The v2 observer can separate a single bounded, space-delimited Chromium process title from the NUL-separated argv form. It records the classification, never the full title. Even a recognized role must independently pass executable, mapping, channel, privilege, namespace and seccomp checks. Conflicting roles, unknown utilities, missing history, unsafe flags or service policies still block release. A final clean sample cannot erase an earlier failure.

- Run the small host and direct entry under Xvfb, XWayland and a Wayland-only socket in separate namespaces. The additional compositors require Weston, a software renderer and XWayland. Check socket peer credentials, PID namespace ownership, executable identity, display selection and cleanup. No X11 endpoint is mounted for the native Wayland client. A Wayland round trip alone cannot verify the client surface, presentation or input.
- In 18 separate X11 scenarios, compare authenticated startup loss with loss after the blank event, hold the entry at startup and during a heartbeat, and repeat ordinary shutdown twice per topology. Require the expected event order, bounded clock behavior, owned tree cleanup and survival of an unrelated process. The deadline checks stay at 25 seconds overall and 3 seconds per heartbeat. No disruption control can release the test page.
- Pin the v2 runner, verifier, lock, fixture list and executable. The test build records package-specific optimization for `minisign-verify` and `sha2@0.11.0`. All verification and real installation steps remain enabled. Do not share an active Cargo target or edit the checkout during the run.

Use the same prerequisites as the first run. `BV2_QA_USR`, if needed, selects an additional trusted system tree for the disposable display servers. The engine has its own read-only runtime. The output directory must be absent. Save the root receipt digest separately at collection time. Replay against that digest from the same source revision, even on a blocked run.

```sh
xvfb-run -a -s '-screen 0 1440x900x24 -nolisten tcp' python3 probe.py "$cache" "$output" --matrix --x11 --loss --nested
python3 receipt_replay.py "$output" "$independently_recorded_sha256"
```

Replay requires the full matrix, exact files and digests, both archive identities and the active pointer, signed installer log markers, denial controls, timing and independently derived outcomes. A successful replay can confirm a failed experiment. It always leaves `sandboxGatePassed=false`. The v1 schema is ineligible. The local harness checks passed 56/56, with separate X11 pixel and Wayland connection self-checks. These tests do not exercise a live CEF instance.

<a id="linux-notice-inventory"></a>
## Offline notice review · 2026-12-29

The [review tool](../../qa-ui-auto-tests/native/browser-v2/linux/notices/inventory.py) reads the 971-file SDK and the 234-file QA candidate with inventory SHA-256 `1e116bb2f0b49196e00779b0e3b0a1e60f7fa2dbc5bcc7afead77efba2eb99e5`. It repeats the existing file, compiler and ELF checks. The [signed installation above](#linux-signed-x11) used this candidate. The notice comparison did not start CEF or re-open an installed profile.

| File in both roots | Bytes | SHA-256 |
|---|---:|---|
| LICENSE.txt | 1,662 | `058c3827ffb827ff3edda471ae7e1bb1d1aa5931985f0126043ccd33409e792f` |
| CREDITS.html | 5,517,269 | `dfb7dd8d2377ba0c1eb35690fa60019a6c4b2cf2d732a6ffe64191b3b427d3d0` |
| README.txt | 4,316 | `1c09f6e3633b41566686073915ccf7d12ecfa58f55d69635d5d1bb0eb3d86422` |

Run as the same unprivileged account with the system library owner IDs visible. Use an output file outside the SDK and checkout.

```sh
cd qa-ui-auto-tests/native/browser-v2/linux
python -m unittest discover -p 'test_*.py'
python -m notices.inventory "$QA_CACHE" > "$QA_OUTPUT/notices.json"
sha256sum "$QA_OUTPUT/notices.json"
```

Both trees matched byte for byte (5,523,247 bytes). Only after that comparison did the reader parse inert text, without running scripts, rendering untrusted HTML or following any link. All 488 license blocks had a title and nonempty text. Keep all 480 distinct titles in their original sequence, including every occurrence of BoringSSL, d3, FreeType, Highway, Lit, mitt and Polymer. The ordered record digest was `4d1700e14f486d781bc4e86b5e02958bbfaec1c6e25ce7e3f1a0a2308d0539fa`. Two separate runs emitted identical 81,459-byte reports with SHA-256 `a61063d417a67a7b6315ba96d6a8342f3f9f16eee22e30bc3d80a3c789cac0d2`. In two earlier environments root was mapped to the overflow UID. The original system dependency check refused both. No owner check was relaxed. All 65 local tests passed, including nine new controls for ordering, escaping, duplicate names, invalid blocks, changed bytes, inventories and links.

**Open review for check 8**

- The CEF license requires retention of its copyright, conditions and disclaimer, reproduction in binary distribution materials and observance of the endorsement restriction. Keep the full original notices available offline to recipients. Verify their visibility and accessibility in the future distribution. The report contains hashes and cannot replace those files.
- A case-insensitive literal scan found 33 blocks mentioning GNU General Public License, 13 mentioning GNU Lesser General Public License, 24 mentioning Mozilla Public License and 252 mentioning patent license. Counts overlap. Mixed licenses, examples and exceptions require source-level review. A mention proves neither linkage nor the applicable terms.
- Inspect the actual build configuration, upstream sources and modifications for FFmpeg (entry 107, LGPL 2.1+ and conditional terms), OpenH264 (292), AOM (9) and dav1d (80). Determine enabled codecs, source and relinking obligations, attribution and patent coverage before redistribution. Include ANGLE (16), SwiftShader (386), Chromium (411), V8 (438) and the Vulkan loader (442) in the dependency review. A credits page alone cannot establish an enabled feature list.
- Release authorization, the update owner, response deadlines and a signed security-upgrade path remain open. This review applies only to this Linux archive. It grants no platform or release approval.

<a id="linux-runtime-bom"></a>
## Linux QA file SBOM · 2026-12-29

[Generate](../../qa-ui-auto-tests/native/browser-v2/linux/notices/bom.py) a CycloneDX 1.6 document with the same source checkout, private SDK cache and user as the notice review. The tool rechecks the SDK, candidate and all license files. It joins every copied file to the exact SDK source path and hash. The two local entries carry their translation unit names. The assembly records the pinned archive, API, CEF and Chromium revisions, source and tool hashes, and ordered credits digest. No private signing key or absolute checkout path enters the document.

| Observation on this candidate | Result |
|---|---|
| Runtime partition | 232 SDK files and 2 locally compiled executables, 1,607,021,633 bytes |
| ELF import graph | 5 images, 50 direct imports, 34 distinct names |
| Bundled import | Only the client imports `libcef.so`. The small host imports libc, libgcc_s and libstdc++ |
| External ABI requirements | 33 distinct names, separate from the 234 shipped files. No inferred OS package version or hash |
| CycloneDX | 267 components, 6 dependency rows, 100,692 bytes, SHA-256 `092409330c490fbfc5b27547eb1ea6d4e94c714943d26a10e49ad1ad28f5c09b` |

The assembly is explicitly marked incomplete. This file-level inventory cannot identify static or optional linkage inside libcef, describe the dependency closure of the recipient system, or classify enabled codecs and their licensing. Credit names are never treated as proof of inclusion. No release artifact, production package metadata or trusted signing input changed.

For a separate [offline check](../../qa-ui-auto-tests/native/browser-v2/linux/notices/check_bom.py), provide the uninstalled `cyclonedx_python_lib-9.1.0-py3-none-any.whl` with SHA-256 `55693fca8edaecc3363b24af14e82cc6e659eb1e8353e58b587c42652ce0fb52` and the normal QA Python dependencies. The reader verifies the wheel before reading only the pinned 1.6 JSON schema member (SHA-256 `cb88c8121ae6be6ec0d2f01909b4458e12852f260b372f18d20e3dc2ef90ea15`). The schema validator uses an empty offline registry. Run from the Linux prototype directory.

```sh
python -m notices.bom "$QA_CACHE" > "$QA_OUTPUT/linux.cdx.json"
python -m notices.check_bom "$QA_CACHE" "$SCHEMA_WHEEL" "$QA_OUTPUT/linux.cdx.json"
```

The verifier rebuilt the document from disk, matched every byte and validated the schema. A separate comparison found 234 matching runtime hashes and the same per-image import lists as the reviewed ELF tables. All 75 local Linux prototype tests passed, including ten new controls for component identity, import ownership, missing or substituted inputs, schema and report validation. G-CEF-01 check 8 remains open.

<a id="linux-matrix-default"></a>
## Linux signed matrix with the vendor defaults · 2026-12-29

**BLOCKED.** All six combinations withheld the fixture. Four showed independent blank window pixels. The two native Wayland runs failed during shutdown. Neither the blank event nor a successful containment test counts as fixture execution.

The local root record is `qa-ui-auto-report/_local/cef-lifecycle3/receipt.json`, SHA-256 `8d50acd2430a410d082ac0fcb28127537c240d539ea0adf8b91fdb9cf17ce9e9`. Use the [v2 replay procedure](#linux-control-matrix) with source `2f95ed678`. Reconciliation verified all 33 files and all 188 tracked input digests. The Rust test executable SHA-256 was `d4122aba825b26470a236204390780d4a14568931fffbd92459209e51e9d0dab`. The original inventory and both package hashes match the [first signed run](#linux-signed-x11).

An empty profile accepted the verified package. All 11 materialization faults were refused. The real installer also rejected the missing, changed and linked host during the signed upgrade. Rollback, proof reopening, removal of versions and runtime, data retention and removal of the disposable profile all passed. The installer tests took 159.29, 158.81 and 42.33 seconds. The probe exited 1 for the blocked control even though receipt replay succeeded.

| Display | Entry | Control ms | Pongs | Blank pixels | Close receipt | Exit |
| --- | --- | ---: | ---: | --- | --- | ---: |
| Xvfb | host | 5,118.88 | 3 | verified | stopped | 0 |
| Xvfb | direct | 5,600.83 | 3 | verified | stopped | 0 |
| XWayland | host | 5,494.84 | 3 | verified | stopped | 0 |
| XWayland | direct | 4,420.77 | 3 | verified | stopped | 0 |
| Wayland | host | 12,201.63 | 3 | unverified | bad-packet after close-sent | 120 |
| Wayland | direct | 13,420.40 | 3 | unverified | bad-packet after close-sent | 119 |

Control time includes startup, verification and the shutdown attempt. It cannot establish time to first interactive content. The four PNGs are `host-blank.png`, `direct-blank.png` and the corresponding `xwayland-` files. Native Wayland exposed no X11 socket. In all six runs, no owned descendants remained after cleanup.

Each run sampled three times. All 18 network service observations showed policy `none`, no new PID, user or network namespace relative to the launcher, and no additional seccomp filter. The same namespace and filter deficits occurred in all 18 GPU samples. A Chromium zygote with the unsafe `--no-zygote-sandbox` option was observed. The QA launcher did not request it. The other zygote rows had separate namespaces but no extra filter. All 54 renderer and 18 storage rows had separate namespaces and one more filter. This is sampled evidence only. Unknown startup roles and the early exit on the Wayland host remain in the receipts.

Ten host and eight direct supervision scenarios passed. These include loss during authenticated startup, loss after the blank event, startup and heartbeat stalls, and two ordinary closes per topology. The observed startup expiries were 25,028.26 and 25,026.36 ms. Heartbeat expiries were 3,003.35 and 3,004.38 ms. The limits remain 25 s and 3 s. Each case kept its unrelated process alive and left no residue. No case sent a fixture. These controls cover the isolated supervisor and executable. A production Core process, embedded surface and release signing still require their own evidence.

<a id="linux-network-request"></a>
## Linux network service policy request · 2026-12-29

The [vendor-default comparison](#linux-matrix-default) observed the network service with sandbox type `none`. In the [pinned Chromium source](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/sandbox/policy/features.cc#17), Linux leaves `NetworkServiceSandbox` off by default. The syscall filter and file allowlist depend on that policy. [Service selection](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/chrome/browser/net/system_network_context_manager.cc#273) also checks launch failures and Kerberos settings.

The browser's CEF callback requests all three protections before initialization, preserves unrelated features and rejects conflicts, ambiguous trials, duplicate requests and in-process networking. It also requests no first-run tasks, background networking or component updates. CEF supplies its own subprocess arguments. The observer independently rejects an explicit override even if another sample later reports a network sandbox. No service name, parameter, inherited filter or outer namespace alone establishes protection. The controller still requires the complete role history and all three snapshots before it may release the fixed fixture.

| Input or check | Local x86-64 evidence |
| --- | --- |
| Two clean offline builds | 234 files, 1,607,030,961 bytes, identical inventory `1fa0ef1076cb5d7ee7215e6f26e48209e24d7eea0bbb65cce4adb66e4e581438` |
| Changed runtime file | Only `taomni_cef_qa`, SHA-256 `54cac10c8434c6dedcd141796b752925025d52a7d40399c7ecba6dc507b69f64` |
| Base and update ZIPs | 1,607,115,757 bytes each, SHA-256 `2a65ac94528a7c451a6adaf69e81aacc33541ebb88e5618f2ab784e786ec9eed` and `992f22890a6f22cfe64a581557272ac003c47edbb0d0fb4ccf49fffc3e5bb21e` |
| CycloneDX and notices | 267 components, 6 dependency records, 488 entries, 480 titles. SHA-256 `eedc149c07b531b8133d13bf3feb891c5c22ad8bcc7494cba3868f5ba0730686` and `a57be5161130a45df003c30a9a963330a84fc1c09ff71a9069b3ac318525fee9` |

The first build stopped because the isolated development shell mapped the system library owners to an untrusted UID. Both repeats used the host's actual library ownership and the unchanged ownership check. Local `unittest` discovery passed 79/79 twice, including the C++ policy tests. The detached QA envelopes, archive hashes and inventories were checked again before discarding the temporary signing inputs. The QA signer cannot authorize a distribution.

**BLOCKED after the change.** Each network service row now reports `network` and two filters, compared with one inherited filter. All 18 still share the launcher's PID, user and network namespaces. In each sample a second, unclassified process shares those namespaces and has two filters. No historical row was reclassified from a parent, a title or a filter count. All 18 GPU rows share those namespaces with no additional filter. The 18 unsandboxed zygote rows and 36 other zygote rows retain the deficits in the default comparison. The 54 renderer and 18 storage observations show separate namespaces and an extra filter. Three renderer rows additionally signalled a potential protected-feature override. The observer retains the refusal without copying command lines or values to reports.

| Linux path | Control ms | Heartbeats | Blank pixels | Fixture | Exit |
| --- | ---: | ---: | --- | --- | ---: |
| X11 host | 4300.58 | 3 | verified | withheld | 0 |
| X11 direct | 4283.39 | 3 | verified | withheld | 0 |
| XWayland host | 4148.55 | 3 | verified | withheld | 0 |
| XWayland direct | 4782.87 | 3 | verified | withheld | 0 |
| Wayland host | 13636.32 | 3 | unverified | withheld | 120 |
| Wayland direct | 12461.78 | 3 | unverified | withheld | 119 |

Both Wayland runs ended with `bad-packet` following `close-sent`. All six left no owned process after cleanup. Control duration includes shutdown and cannot serve as a performance baseline. The next isolated control will use CEF Views for the native Wayland top-level window.

The independent [v2 replay](#linux-control-matrix) checked 191 inputs and 33 files for `cef-lifecycle4/receipt.json`, SHA-256 `364596610ce0d0b87d816d7d4990e944f22615047597479ef4518e015293f105`. The Rust installer is identical to the default comparison. The empty-profile install, 11 materialization refusals, signed update, three rejected rollbacks, verified rollback, removal and retention passed. Ten host and eight direct supervision controls passed. The startup and heartbeat expiries were 25,024.41 / 3,001.93 ms for the host and 25,022.06 / 3,001.27 ms for direct. The probe exited 1 at the X11 admission check after cleanup. Neither topology is approved.

<a id="linux-wayland-views"></a>
## Linux Wayland close control · 2026-12-29

The [previous control](#linux-network-request) twice lost its shutdown acknowledgement on native Wayland. The locked CEF [native Linux delegate](https://github.com/chromiumembedded/cef/blob/89004482e7003e635a6178275ac8c294c1512103/libcef/browser/native/browser_platform_delegate_native_linux.cc#L113) closes an X11 window. The [Views delegate](https://github.com/chromiumembedded/cef/blob/89004482e7003e635a6178275ac8c294c1512103/libcef/browser/views/browser_platform_delegate_views.cc#L95) can close its widget. Keep the X11 control unchanged and use a single Alloy BrowserView only in a Wayland-only namespace. The signed client rejects mixed backends or a supplied socket descriptor. It requires an authenticated close, browser shutdown and the ordered window callbacks before reporting a clean exit. A compositor-initiated close cannot produce that receipt.

| Input or check | Local x86-64 evidence |
| --- | --- |
| Two clean offline builds | 234 files, 1,607,033,985 bytes, identical inventory `c93b3aaf4867bee0ae6fd0976f8ce27e2b87c468c0953d70fce03dcb94368200` |
| Changed runtime file | Only `taomni_cef_qa`, glibc 2.34, SHA-256 `1c79ab8e7e1961d6b0cff79beed05c56172e3b693c535bb0109773a8e21352f1` |
| Base and update ZIPs | 1,607,119,037 bytes each, SHA-256 `b48dad8fb5f55fb4b3d261ade66436dfecaab6adfb07e7ab3ea0d80d119764ed` and `36892651a83a319ed8a5f77b35576089d154bc6d2721e33e9fabbbd9eb46cf58` |
| CycloneDX and notices | 267 components, 6 dependency records, 488 entries, 480 titles. SHA-256 `2e43446f31de1229cd8fa150ca553f98a5ab9e0abb0742e81d5914c8380874a9` and `3dc3f6893e24ecc9d2b6778ae45b38697e0b659ce1315347d16489fa4dc0f261` |
| QA controls | Initial three failing checks retained locally. Both runs of 80 unit checks passed including the C++ lifetime and display cases. |

| Path | Control ms | Pongs | Blank ownership and pixels | Fixture | Process exit |
| --- | ---: | ---: | --- | --- | ---: |
| X11 host | 5028.21 | 3 | verified | withheld | 0 |
| X11 direct | 5445.61 | 3 | unverified | withheld | 0 |
| XWayland host | 5952.37 | 3 | verified | withheld | 0 |
| XWayland direct | 8150.80 | 3 | verified | withheld | 0 |
| Wayland host | 5392.39 | 3 | unverified | withheld | 0 |
| Wayland direct | 4136.54 | 3 | unverified | withheld | 0 |

All six acknowledged shutdown and exited with no owned residue before cleanup. Keep the X11 direct owner's incomplete startup and failed blank check. Wayland surface ownership stays unverified on both paths. A normal close proves neither ownership nor sandbox admission. Control duration includes shutdown.

All 18 network samples reported type `network` with the outer PID, user and network namespaces. One early Wayland direct sample had only the inherited filter. The other 17 had two. All 18 GPU samples shared the outer namespaces and inherited filter. One zygote per sample was explicitly unsandboxed. The history also contained unclassified children and a rejected renderer option. No fixed page, script or external request was authorized.

The independent [v2 replay](#linux-control-matrix) checked 195 inputs and 32 output files against `cef-lifecycle5/receipt.json`, SHA-256 `1b8701f9b69841a2fb7a165ac76c165f994ed4ab2162786f22a25ce24c7efe21`. The empty-profile install, 11 refusal controls, signed update, three rollback refusals, exact rollback, uninstall and retention passed. The installer SHA-256 was `d4122aba825b26470a236204390780d4a14568931fffbd92459209e51e9d0dab`.

**Supervision failed in this run.** Ten host controls and seven of eight direct controls passed. The host startup and heartbeat expiries were 25,041.89 and 3,013.53 ms. Direct recorded 25,039.24 and 3,003.79 ms. In `direct-blank-owner-loss`, the observer confirmed the controller was killed after authenticated startup, blank and pong. The entry exited 119. The required kernel parent-death signal was unconfirmed. No owned child survived at 151.79 ms and the unrelated process survived. These cleanup results cannot substitute for the missing signal. The probe exited 1 after uninstall. Keep this failure even if the next control passes.

<a id="linux-gpu-early"></a>
## Linux early GPU sandbox request · 2026-12-30

The previous Wayland control observed only the outer filter on all GPU processes. The pinned [Chromium preference](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/content/public/browser/gpu_utils.cc#82) can [start GPU isolation before GL initialization](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/gpu/ipc/service/gpu_init.cc#549). Request `--gpu-sandbox-start-early` and `--gpu-sandbox-failures-fatal=yes` for both QA entries. [The fatal setting](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/sandbox/policy/linux/sandbox_linux.cc#386) governs a thread check. Neither setting demonstrates effective isolation. Reject conflicting or duplicate overrides and retain the network policy from the previous control.

The [syscall broker title](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/sandbox/policy/linux/sandbox_linux.cc#137) can change after fork. Save only a bounded, fixed hint for an exact two-field match on the expected executable. Such rows remain unknown and deny admission. No arguments or environment values are exported.

| Input or check | Local x86-64 evidence |
| --- | --- |
| Two offline builds | 234 files, 1,607,034,017 bytes, identical inventory `8ecbedfdabd1e296e8e1155a297293cf527a5962b61affa5a39fd20625bc9f2d` |
| Changed runtime file | Only `taomni_cef_qa`, glibc 2.34, SHA-256 `0b0f6f083300d9618d8a0b1b0aab9da64d2fdc9e7c7b502ebb3ff338afaad90b` |
| Base and update ZIPs | 1,607,119,069 bytes each, SHA-256 `61e92c3332b6dfb4f1a8338bd9b62e8e7c364d6faf9acb6f6039096cc921892d` and `7f215287f3ae8f1849c4be99ff0dc9aed89adf861f8678fe17563280f3427fe0` |
| CycloneDX and notices | 267 components, 6 dependency records, 488 entries, 480 titles. SHA-256 `f9bc8b4acc7749da922fce4091081a0ef77297ac9101ed8c14f1ba31d3a6ccbc` and `34b642cf631f5e0db6e0c69fc4db1c2c9c43ecebfaf22bf872c2c69e99412125` |
| QA controls | The new tests failed before implementation. Both subsequent runs passed 84/84. |

| Path | Control ms | Pongs | Blank ownership and pixels | Fixture | Process exit |
| --- | ---: | ---: | --- | --- | ---: |
| X11 host | 4438.82 | 3 | verified | withheld | 0 |
| X11 direct | 3542.41 | 3 | verified | withheld | 0 |
| XWayland host | 2786.06 | 3 | verified | withheld | 0 |
| XWayland direct | 3132.46 | 3 | verified | withheld | 0 |
| Wayland host | 2714.72 | 3 | unverified | withheld | 0 |
| Wayland direct | 2662.42 | 3 | unverified | withheld | 0 |

All six acknowledged close and left no owned process before cleanup. Each of the 17 observed GPU rows and 18 network rows had two filters, one more than the outer observer. They all shared the outer PID, user and network namespaces. The XWayland host had one snapshot without verified GPU evidence. Across the matrix 53 process observations were incomplete, 32 unknown rows carried only the broker hint and 18 zygote rows carried an explicit sandbox exclusion. Three storage utility samples also had a rejected feature option. All six paths withheld the fixed page. No script, traffic or product isolation claim follows.

[Independent replay](#linux-control-matrix) checked 196 source inputs and 33 files against the separately recorded digest of `cef-lifecycle6/receipt.json`, SHA-256 `46de330dbded6ec5c6759c0fa3b237ae9a90ef2db5fb7af895207e2ca440edec`. The installer SHA-256 remained `d4122aba825b26470a236204390780d4a14568931fffbd92459209e51e9d0dab`. Empty-profile install, 11 materialization refusals, signed update, three rollback refusals, exact rollback, uninstall and data retention passed.

All 18 supervision controls passed in this run. The host startup and heartbeat deadlines fired at 25,026.35 and 3,010.73 ms. Direct recorded 25,037.45 and 3,015.63 ms. Preserve the earlier [unconfirmed direct parent-death signal](#linux-wayland-views). The probe exited 1 after cleanup. G-CEF-01 remains blocked.

<a id="linux-weston-witness"></a>
## Native Wayland buffer ownership · 2026-12-30

The [Views control](#linux-wayland-views) acknowledged close without proof of its buffer contents. The optional observer now runs in a dedicated Weston 14.0.2 compositor outside the CEF namespace. Set `BV2_QA_WESTON_HEADERS` to the trusted `usr/include/libweston-14` directory. Here the headers came from Debian `libweston-14-dev 14.0.2-1` (package SHA-256 `c543a6784fedee000a4b6f4edf0cf8d38611574cc1cd4e3610eac0fb6374a45a`). Keep the QA sysroot and compiler prerequisites from the earlier [nested runs](#linux-control-matrix).

The observer checks the compositor's credentials on a local packet socket, the client socket's pidfd, the owner's executable, start time and namespace PID, and a sealed 1,600,000-byte buffer. Each record includes the sequence number, geometry, surface multiplicity and digest. No CEF path receives the monitoring endpoint. The three browser samples have to agree with the local PID and start time. These are samples of the mapped client buffer. Final desktop composition and input delivery are separate checks. Even a matching digest leaves `wayland-surface-unverified` in effect.

- The early second calibration lost evidence while shutting down. A regression reproduced an owner disappearing before the last read. The recorder now finishes before the synthetic client receives the stop command. The nine consecutive paired calibrations in `linux-weston-series-b` and all 92 local contract tests passed.
- In `cef-lifecycle7`, the compositor module `dcf8c74d8351bd0149d6ca5e83386aef877cb7b72ecbd2c09833cdcdd977eef8` observed five solid-white frames and five one-pixel controls from `1d88e050647bf2d609c6bc346a8f06dcc6e2603990f869be26681004a5f978fb`. The two SHA-256 values were `f4898dae4a8147cb639ed7f53f0ba6a130d9283f51b7899123cc1e8f82a2bdd8` and `2a23969df5a1f684df911c1681d370ca5820ef8e699004cf2779d165b66e269d`.
- With the unchanged [signed candidate](#linux-gpu-early), each Wayland entry had one mapped main surface, one output, and a stable client identity consistent with all three samples. Host recorded seven frames (28–34), all `48e70632a6dc2f7f2a93e9f3a867c469b2ff5e9ca4b326b2d5b3a298e1d5ff5e`. Direct recorded `7fc6d747fe8322fe1a127810fb23d30f2fbf48c1050357216c257a0fd4cb9c0c` at 26 followed by four frames matching the host. Neither sequence matched the expected white buffer. Both failed the pixel comparison. No changed reference or admission exception.

| Display | Host ms | Direct ms | Three pongs each | White checks | Fixed page |
| --- | ---: | ---: | --- | --- | --- |
| X11 | 3431.20 | 4663.16 | yes | 2/2 | withheld |
| XWayland | 2976.98 | 3086.79 | yes | 2/2 | withheld |
| Wayland | 3287.58 | 2822.53 | yes | 0/2 | withheld |

All six reported a normal stop and exit code 0 without pre-cleanup residue. Of 18 snapshots, 15 included a GPU row with an extra filter. One Wayland direct network observation had only the initial filter. The other 17 network observations recorded two. All GPU and network rows shared the outer PID, user and network namespaces. The 31 unknown roles, 18 explicit zygote exclusions, 12 renderer rows with a refused feature switch and incomplete histories still prevent fixture admission.

The Wayland monitor never supplies the regular blank-frame authorization record. The independent check still reports `blank-owner` and `wayland-surface-unverified` where applicable. Distinguish a verified buffer owner from verified page contents.

The independent replay of `774e5e31ed155a878e25922af1aaf187681ceec807ef591fc3dfabd711160eba` matched all 202 source inputs and 33 files. The QA signature and installation checks, update, rollback, retained data, uninstall and cleanup passed with installer `d4122aba825b26470a236204390780d4a14568931fffbd92459209e51e9d0dab`. All 18 supervision controls passed. For host and direct respectively, heartbeat stalls expired after 3,000.89 and 3,003.26 ms, startup stalls after 25,008.94 and 25,025.27 ms. The two live post-blank controller losses drained after 72.01 and 60.12 ms. This does not explain the previous [unconfirmed owner signal](#linux-wayland-views). Probe exit 1 is retained. G-CEF-01 remains blocked.

<a id="linux-debian-receiver"></a>
## Debian receiver dependency review · 2026-12-30

[The receiver audit](../../qa-ui-auto-tests/native/browser-v2/linux/notices/receiver.py) is a local 02A supplement for a trusted Debian amd64 installation. Start in `qa-ui-auto-tests/native/browser-v2/linux` as the unprivileged owner of the [candidate cache](#linux-gpu-early). Use the original cache and the same compiler and Python environment as the CycloneDX check. Keep the output outside the cache.

```sh
python -B -m unittest discover -s notices
python -B -m notices.receiver "$CACHE" > "$OUT/receiver.json"
sha256sum "$OUT/receiver.json"
```

Regenerate the pinned file inventory, tie the five image links to the exact ABI references and traverse the dynamic tables using `readelf`. Only the default `/usr/lib/x86_64-linux-gnu` tree with the expected interpreter is in scope. Every canonical library must match the architecture, expected SONAME and one installed Debian owner. Record the binary package and source package separately. Check every target twice and hash the package's local copyright file. Ambiguous paths, conflicting dependencies and alternate loader policies stop the audit. The audit never starts a candidate.

| Check | Local result |
| --- | --- |
| Input CycloneDX SHA-256 | `f9bc8b4acc7749da922fce4091081a0ef77297ac9101ed8c14f1ba31d3a6ccbc` |
| Static system closure | 33 direct and 48 additional libraries, 223 system-to-system dependencies and 35,839,312 bytes |
| Installed packages | 68 binaries, 55 sources, 55 distinct copyright file hashes |
| Receiver output | Two identical 34,799-byte records, SHA-256 `0e51bb3ed7bfc06ff90decb3c0cbf0936e5952577fa97eb7bc45de32220b0bcb` |

All 24 notice contracts passed. A separate read checked the original five image links and their digests, traversed all 81 nodes, then matched all library and copyright files again. These libraries belong to this receiving system. The result cannot attest to what was mapped at runtime, optional providers, statically linked components, a different distribution, or legal clearance. Both `actualLoadsVerified` and `completeSbom` remain false. No package contents, trust settings or release metadata changed.

<a id="linux-stopped-owner"></a>
## Separating owner loss from a voluntary exit · 2026-12-30

[An earlier direct run](#linux-wayland-views) drained the process tree but reported exit 119. Retain both live owner-loss controls. Add a separate stopped-entry control before and after the blank acknowledgement in each topology. Pin the entry with a pidfd. Require two consistent censuses of its stopped threads before killing the controller. Only the controller receives the explicit kill. Both wait statuses must show SIGKILL, the unrelated sibling must survive, and the owned tree must drain without forced cleanup. The original 18 checks and these four controls are independently required.

For each Wayland observation, retain a digest, the number of bytes different from white, the fourth-byte count, the count within a 16-pixel inset and the half-open bounds of the differing pixels. No raw frame is written. The two calibration images have exact expected counts. Inconsistent geometry, counts or digest fail replay. The summary is diagnostic and cannot authorize the page.

Local checks before the combined run covered the stopped process and both pixel controls, including four successive paired calibrations. The older standalone suite had 100 passing checks. The complete signed matrix is pending review. Its isolated installer copy predates subsequent Core changes outside the original input list. Preserve it for comparison and use a fresh complete checkout for the next run.

<a id="linux-compiled-inputs"></a>
## Binding the installer and startup decision · 2026-12-30

The first probe tracked the plugin verifier, installer, API and control files. A comparison with the dedicated copy used through `cef-lifecycle8` found 17 changed Core Rust files, one new Rust file and a changed updater capability outside that set. The old dependency file also refers to three fixtures in its original checkout by absolute path. Keep those observations scoped to that binary.

[Capture](../../qa-ui-auto-tests/native/browser-v2/linux/installer_inputs.py) now includes the Core source tree, local crates and vendor sources, capability files, configuration, embedded resources and fixtures, and the complete Linux harness. Keep the generated mobile assets together with the source archive when present. Record them before compiling and repeat the check before signing and after removal. Reject a dependency on another checkout, a missing installer entry, an untracked embedded file or a redirected input. The compiler's two dependency targets must agree. Store only relative project names and digests for the generated inputs. Replay checks the bound source set and the generated record. It cannot rebuild the binary or inspect the original Cargo cache.

[Admission](../../qa-ui-auto-tests/native/browser-v2/linux/control_review.py) now checks the process history, authenticated ancestry, three current observations, frame owner, event order and clocks before sending the fixed command. Reconcile the same evidence against the actual send time in replay. A local subreaper can report the exit code or signal of an already exited child through a verified pidfd without consuming its wait status. Other exits remain unresolved. An exit or an incomplete earlier observation still blocks the page.

Before deferring integrated verification, three focused input tests and four inventory tests passed. The old dependency file was accepted only relative to its original checkout, with 1,645 distinct local dependencies and three generated inputs. The separate startup harness had 114 passing tests. The combined version still needs a fresh signed run and independent replay. No previous receipt gains release authority.

<a id="linux-task-observer"></a>
## Checking loaded files and worker threads · 2026-12-30

[System image inventory](../../qa-ui-auto-tests/native/browser-v2/linux/mapped_system.py) matches file-backed executable mappings to the mounted Debian tree. It checks the device, inode, permissions, dynamic ELF header, size and digest. The loader and libc are mandatory anchors. Record other executable files as a count without copying arbitrary paths. Missing or inconsistent evidence blocks the control. The previous static dependency review still cannot prove actual loading.

In the same unprivileged Debian environment as the signed run, from the Linux harness directory, use `python -B -m notices.loaded CACHE DIRECTORY RECEIPT_SHA256 RECEIVER_SHA256`. Check both externally recorded hashes and retain the generated JSON alongside the receiver document. It compares the observed sets for each process with the expected library closure and resolves observed files to packages. Additional libraries and unobserved dependencies remain explicit. A changed host, an old receipt without the corresponding new observations or an incomplete matrix cannot be substituted.

[Worker census](../../qa-ui-auto-tests/native/browser-v2/linux/thread_evidence.py) takes two membership snapshots per process and checks the privileges, PID, network and user namespaces and filter population of each observed task against the leader. A single weaker worker, missing thread, changed identity or incomplete census blocks the fixture. The receipt includes counts and histograms. Neither a filter count nor a process title identifies an effective sandbox policy. Discrete samples cannot establish continuous coverage.

The independent mapping checks observed the two expected system libraries in a synthetic control. A second control observed both live threads of an isolated Python process and rejected a missing observation. The combined development copy passed 131 unit checks before the installer input expansion. The final signed run, dynamic package report and integrated verification are pending. No platform decision changes.

<a id="linux-views-order"></a>
## Fixed control order and full-size Wayland content · 2026-12-30

The preceding `cef-lifecycle8` capture recorded seven buffers per Wayland entry. Six in each series differed from the white reference in 305,012 bytes, including 142,708 inside the 16-pixel inset and 55,304 in the fourth channel. The other frame differed in 305,018 bytes. All extents were [0,0,800,500). This rules out a discrepancy confined to a thin border. The cause is unresolved.

The next [Views delegate](../../qa-ui-auto-tests/native/browser-v2/linux/wayland_window.h) requests a frameless window and checks the full 800×500 DIP widget and browser bounds on the fixed scale-1 compositor. It keeps the owner, entire buffer, exact white reference and independent close criteria. The Wayland entry still refuses the fixed page. A QA control window is never a workbench surface.

Both C++ entries now enforce [the same order](../../qa-ui-auto-tests/native/browser-v2/linux/control_order.h) after the authenticated handshake. Initialization and the blank acknowledgement precede any heartbeat. Each request requires a single response. The fixed document is eligible only after exactly three complete pairs and the separate controller decision. A script acknowledgement and final heartbeat precede close on that path. Empty controls can still close without a page. Invalid messages end the session. No URL or script argument is accepted.

| Build output | Identity |
| --- | --- |
| Runtime inventory | 234 files, 1,607,038,497 bytes, SHA-256 `ffbe56073bc6634e994de371433b843f977588e92ab6996d27fac3c28983150c` |
| Supervisor | `68bf8b7f956b24259ea93e0fcb14274738f0f23c3d0f2a96cceb1c85d39aedde` |
| CEF client | `a37523247c80cec515b8dc00deabb2db74a334309079fb2ef1166be084b3211e` |
| Base ZIP | 1,607,123,634 bytes, SHA-256 `2e91353b08ffe8f79096cb29f7edc4d57205bc91af8f531ae24f381415bef5fb` |
| Update ZIP | 1,607,123,634 bytes, SHA-256 `d010ee3f959761746b680e5ca853358c2e9ff8d67974c065d8a8b525e57be359` |

The first build refused a remapped system-library owner. The ordinary local user with the original UID view built the candidate and both disposable QA archives with unchanged system ownership checks. The three vendor images match the [previous candidate](#linux-gpu-early). Runtime, reproducibility, notices, admission and supervision need fresh evidence for this pin. No public signing or distribution took place.

<a id="linux-distinct-channels"></a>
## Distinct control descriptors · 2026-12-30

The previous host check combined the two host sockets and the client socket in one set. A host retaining just its primary connection could satisfy both intersection tests after its internal connection closed. Duplicate descriptors were collapsed. The old receipt cannot distinguish those cases.

[Endpoint accounting](../../qa-ui-auto-tests/native/browser-v2/linux/control_channels.py) identifies the entry and controller sockets at launch. Only the two new endpoints count towards the host's second connection. The host must hold its entry and host endpoints, the client only its own. In the direct layout the browser holds the entry. All other observed roles must have zero copies. Each sample counts descriptors separately, checks the kernel socket inode and close-on-exec flag, and retains only role labels and totals. The authenticated messages and process identity checks are still required. These samples cannot prove what happened between observations.

A failed procfs read records the step that failed without a path or raw error. It still counts as an incomplete observation. Added Linux controls for aliasing, switched ends, loss of the second endpoint, duplicate descriptors, exec inheritance and read failures. These are QA-only process checks under V-04. No user entry or production protocol changed. Integrated verification is deferred.

<a id="linux-startup-refusals"></a>
## Startup and shutdown fault reporting · 2026-12-30

The prior signed controls recorded the string `GPU process` on six launches. The host on Xvfb had four distinct process hints for this role, including one seen on just one poll. Neither fact identifies a crash or exit code.

The [controller](../../qa-ui-auto-tests/native/browser-v2/linux/control_diagnostics.py) now takes separate, bounded snapshots of the temporary stderr file and the optional CEF error log immediately before the fixture decision and after teardown. It uses positional reads to preserve the writer's offset. Count only fixed indicators. Keep launch and exit status buckets 0–255 and `other` per source. The same message can reach both files. Never add these counts together as distinct processes. No raw lines are exported. Chromium's [launch and exit messages](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/content/browser/gpu/gpu_process_host.cc#1036) and [network service restart](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/content/browser/network_service_instance_impl.cc#656) can veto the session even if a transient child escaped the process sample. The final review cannot discard an earlier fault.

Successful isolation still requires the independent role evidence. Absence of a log is inconclusive. A redirected or truncated file, unreadable stderr or malformed observation blocks the control. Added V-04 cases for alias rejection, redaction, bounded reads, early and late faults. Consolidated Linux verification pending.

<a id="linux-different-runtime"></a>
## Upgrading both entry images · 2026-12-30

The existing same-payload update exercises the installer with two versions of one reviewed runtime. It cannot show whether a newer supervisor and CEF client replace their predecessors on disk. Keep that control and all its failure cases.

The additional [Linux replacement exercise](../../qa-ui-auto-tests/native/browser-v2/linux/replace_runtime.py) uses two already pinned QA builds, one disposable signing key and an empty owner-only profile. The [original](#linux-gpu-early) uses version `0.0.1-qa.1` and the [replacement](#linux-launch-intents) uses `0.0.2-qa.1`. The host and client must **both** change. The remaining 232 runtime entries, SDK, ELF requirements, compiler and build commands must agree. The predecessor is accepted exclusively as historical installation input. The launch check still requires the current inventory.

- Build both candidates with their respective checked-in sources. The earlier source set is available at `9f4279ec7`, the later set includes `launch_counts.h` and is pinned below. Use the same offline SDK cache and toolchain. Recheck the exact inventory and ZIP digests before installation. No release signature or production profile is involved.
- In a separate copy with the same prerequisites as the signed controls, run `python -B replace_runtime.py CACHE FRESH_REPORT`. [Linux-only test entries](../../src-tauri/src/plugin/verify/cef_linux_qa/replacement.rs) use the real verifier, version staging, activation and rollback. The data sentinel now exists before the first update. Track its contents and file identity until uninstall. Verify both active and previous pointers, signed archives and the 234 materialized files at initial installation, replacement and restoration.
- Leave one fully staged copy pending while changing the pointer. The publication check must reject that stale copy and leave the new pointer intact. This is a controlled ordering. It cannot establish concurrent safety between every system call.
- Review the externally recorded receipt digest with `python -B review_replacement.py FRESH_REPORT SHA256`. The review requires distinct entry hashes, all four Rust fixture logs, the original build inputs, the three activation records, rejection of the stale publication, retention and cleanup.

This V-04 exercise starts neither browser. Runtime admission, user-facing updates, data migrations and supported releases remain separate. Both new QA entries and the expanded installer evidence await the consolidated Linux run.

<a id="linux-launch-intents"></a>
### 02B · Compare launch requests with observed processes

The [CEF observer](../../qa-ui-auto-tests/native/browser-v2/linux/client.cc) counts child launch requests before a short-lived process can disappear from the samples. The callback inspects the child type, service, sandbox label and a fixed list of prohibited switches on the CEF UI or IO thread. It neither changes the command nor retains command text, URLs or PIDs.

Each authenticated QA2 heartbeat returns `pong/` followed by 18 lowercase hex digits. Each pair carries a cumulative count for renderer, GPU, network, storage, audio, decoder, zygote, other and unsafe, in that order. An unsafe switch can increment both a role and the unsafe bucket. The host and client reject missing, malformed or decreasing reports. An unknown or unsafe request or a saturated counter vetoes the fixture. [Admission and replay](../../qa-ui-auto-tests/native/browser-v2/linux/launch_evidence.py) require three reports before release. Compare each with its process sample. Renderer and GPU coverage must match and be nonzero. More requests than observed children of any role prevent release. If a fixture does run, the fourth heartbeat must preserve the counters. Failed launches, forked brokers and actual sandbox policy still require independent diagnostics and kernel evidence.

| Local build input | SHA-256 |
|---|---|
| Inventory, 234 files, 1,607,048,465 bytes | `fa8836221727218f63d0e79355bf75cca1f2a9fe752bc257baf66ef0d8c93b07` |
| Host | `14d589874ed3323825a9928ce51ff448afc074a1a735d37a59049e0a5a9b38d6` |
| Client | `b25b3ddfbd8ba48513f361fe7ec07abba3778a55f3917338a4740d08805de01d` |
| QA 0.0.1-qa.1 ZIP, 1,607,133,687 bytes | `b410b7ae33223a9ab46c2ecc04bf47a1f5679eb477ca842c7927c388f764d193` |
| QA 0.0.2-qa.1 ZIP, 1,607,133,687 bytes | `603649ae5f33350387e871cffc7cf64c3f8c61dbacc3f4223e8b3d803ef6bc4b` |

The earlier `ffbe5607` build above was superseded before execution. Use these pins for the signed controls and the new ZIP for the distinct runtime upgrade. Discard the local QA key after packaging. These digests record build output only. [The independent rebuild](#linux-counter-rebuild) is recorded separately. Installation, supervision, isolation and cleanup require their own signed run. G-CEF-01 stays blocked.

<a id="linux-loss-recheck"></a>
### 02A / 02B · Owner exit and frame replay for the prior GPU build

The last run of the [early GPU build](#linux-gpu-early) used the [stopped-entry controls](#linux-stopped-owner). It began at 02:02:07 UTC and finished at 03:09:30 on 2026-12-30. This predates the child counters, full-size window, compiled-input binding, thread and system-library evidence. Keep its historical replay separate.

| Local evidence | Value |
|---|---|
| Receipt | `05d785da0ec545d42e9d530d40e599f9abd0d6c3286ffb7625382e7fd624060b` |
| Rust test image | `d4122aba825b26470a236204390780d4a14568931fffbd92459209e51e9d0dab` |
| Original controller replay | 205 source inputs and 35 files. Six ordinary sessions and 22 supervision cases |
| Installation | Empty profile, 11 materialization rejections, three rejected updates, upgrade to the second version, rollback, uninstall and cleanup. Both versions carry the same program images |
| Admission | Blocked in all six sessions before sending any fixture. Three heartbeats per entry and all six stopped and exited. No remaining child before cleanup |
| Supervision | 21/22. The live direct entry returned 119 after losing its controller following the blank heartbeat. The stopped direct entry at the same point returned −9. All four stopped entries returned −9. The live-control signal remains unconfirmed |

Only direct X11 and direct XWayland matched the blank control. The hosted X11 and XWayland rows include missing process data and could not establish the required ownership. For each native Wayland entry, six of seven buffer samples differed from white by 305,012 bytes and the other by 305,018 bytes. Inner regions accounted for 142,708 and 142,714 bytes respectively.

The 18 process samples include 18 network rows and 14 GPU rows with the second filter and shared PID, user and network namespaces. There are also 32 unclassified rows, 18 zygotes with the explicit exclusion, 36 other zygote rows without the second filter and three renderer warnings about feature settings. These are repeated observations. Their counts cannot identify distinct processes. The older controller did not save per-role system-library hashes. A later verifier cannot reconstruct them from this archive.

<a id="linux-counter-rebuild"></a>
### 02A · Rebuild and dependency verification for the launch observer

At `11abb1bc0`, two separate compilations of the [observer](#linux-launch-intents) reported the same 234 files, both executable hashes and the same inventory. The 159 Linux harness tests passed, including the native message ordering checks and the controller and replay denial cases. Running `storage_controls.py` reached real ENOSPC on the disposable 2 MiB mount and preserved the prior version through an interruption, refusal to replace and successful retry. An owner-only directory on the kernel's noexec mount accepted a storage check and refused a runtime check. The directory was removed.

| Checked local artifact | SHA-256 |
|---|---|
| Notices, 488 credit entries and 480 distinct titles | `4cc994b30ecde3fe098cb795c15663b10a384358449cda8339751ca7e259af18` |
| Schema-checked CycloneDX, 267 components and six dependency groups | `c1f10cee168e685668f0374eb05de465ddd6c60f9a74f1732c51878fb784feec` |
| Debian amd64 receiver, 81 libraries and 68 packages | `4184bcbaa06fbcb4bc8b1b2469f43f94899c98d23c84dc56fbb583a995a024a6` |

The receiver is a static inventory of this host. The separate per-process review requires matching samples. Codec availability, redistribution rights and supported operating systems still need their own evidence.

<a id="linux-stopped-client"></a>
### 02B · Verify both links in the small host process tree

The original 22 controls still require their own exit evidence. In the small-host layout they cannot tell whether an unresponsive CEF client could outlive the host, since a responsive client can also discover a closed socket.

Four additional X11 controls exercise the installed client before and after the blank heartbeat. After checking the parent, start time and actual executable, the observer stops only the client. Two matching snapshots must show every client thread stopped. The observer then terminates either the small host or the controller using its verified PID handle. It never sends a fatal signal to the stopped client.

In both cases the subreaper must collect that client's own signal 9 status. After controller loss it must also collect the host's signal 9. After direct host loss the controller must collect and report the host status and exit normally. Empty process lists alone cannot pass. Replay requires all 26 controls, each with a distinct action and topology, attributable stops, no fixture release, no survivors before cleanup and an intact unrelated sibling. The four new controls await a signed run. This does not alter the packaged executables or admit the fixed page.

<a id="linux-signed-refusals"></a>
### 02A · Reject correctly signed but inadmissible Linux updates

The three existing staging faults modify an already extracted host. The 11 materialization controls operate later still. A separate installer run now covers ten faults in the submitted archive or its signed metadata. Each full-size ZIP has one known change. Local construction from inventory `fa8836221727218f63d0e79355bf75cca1f2a9fe752bc257baf66ef0d8c93b07` produced ten different ZIP digests. The [first signed run](cef-linux-signed-runs.md#linux-faults-1) used a later inventory and verified all ten refusals.

| Verifier | Fault and required refusal |
|---|---|
| Ordinary package verification | Missing declared host, a client symlink, signed comment naming the wrong digest |
| Linux QA admission before staging | Missing client, missing notices, non-executable client, foreign ELF architecture for either the client or libcef, altered resources, an unreviewed inventory digest |

The controller recomputes SHA256SUMS over the actual ZIP contents and pins the size and digest before the installer runs. The same in-memory QA signer signs the initial, faulty and healthy packages. The release key must refuse them. A bad signature, read error, failed assertion or generic crash cannot stand in for the required refusal. For each case a separate Rust test process reopens the installed signed tree. Both reviewers require the original active pointer, absent new version and retained sentinel. The retry must still activate the healthy update of the same version, roll it back, verify both trees, materialize the restored code and uninstall.

Run `fault_updates.py CACHE NEW_REPORT` in the isolated Linux QA checkout, then run `fault_records.py NEW_REPORT RECEIPT_SHA256` with the independently retained digest. This test does not execute the images or change Core's release key. It extends V-04 alongside TC-MODULES-006 and TC-MODULES-007. It cannot certify product update UX or production signing.

<a id="linux-mounts"></a>
## 02A · Staging on executable and writable mounts · 2026-12-30

The [publication path](../../qa-ui-auto-tests/native/browser-v2/linux/publication.py) now checks the destination's write flag during preflight. It checks both execution and write flags again on the opened directory descriptor immediately before a copy or a no-replace rename. The runtime may still be **read-only during execution**. These checks apply to destinations during staging.

The [mount control](../../qa-ui-auto-tests/native/browser-v2/linux/mount_controls.py) uses a private directory inside a sticky, non-executable `/run/lock` tmpfs, a separate read-only bind of another private directory and a fresh 2 MiB tmpfs in a disposable namespace. Run `python3 -B mount_controls.py` on a Linux QA host with these facilities. Unavailable mount flags fail the control. No executable is supplied.

| Linux local run | Observed result |
|---|---|
| `linux-mounts1.log` | Budget, copy and publication on each unsuitable mount refused for the specific flag. Both original markers and empty staging directories survived. The writable retry published the expected bytes. Both private directories were removed. |
| `linux-storage-57.log` | The existing 2 MiB control again refused 1,572,864 bytes with only 1,040,384 available. The write returned ENOSPC (28). Interruption before rename, refusal to replace a version and retry all preserved the original. |

Both logs are local to `qa-ui-auto-report/_local/`. These are real filesystem controls on synthetic data. The signed installer, final image admission and application release remain separate decisions.

<a id="linux-launch-before-exec"></a>
## 02B · Protecting the first executable through loader startup · 2026-12-30

The original direct and small-host entries armed their parent-death signal inside the program. This left a gap before the dynamic loader reached that code. [The isolated controller](../../qa-ui-auto-tests/native/browser-v2/linux/control_spawn.py) now checks that its calling thread is the process leader and only kernel task before spawning either entry. The child checks the original owner PID before and after registering SIGKILL, then checks the kernel's recorded signal before exec. The host checks its own PID on both sides of registration when forking CEF. Both executables require the inherited signal on startup before re-arming. Permission, image, ABI and both ends of the control socket are still checked independently.

The inert [owner-loss exercise](../../qa-ui-auto-tests/native/browser-v2/linux/control_spawn_check.py) runs in a dedicated PID and network namespace without a mounted CEF runtime. In `linux-guard-self1.log` the observer kept a pipe open, terminated only the verified parent by pidfd and collected SIGKILL for each blocked child before and after exec. The unrelated sibling survived. This does not resolve the earlier voluntary client exit or replace any of the 26 signed controls.

The first build stopped at a system library owner mapped to UID 65534. Both subsequent unprivileged builds saw the original system owner. Their inventories, toolchain, API and ELF metadata matched. Compared with the previous accepted **QA input** `fa8836221727218f63d0e79355bf75cca1f2a9fe752bc257baf66ef0d8c93b07`, only the two entry images changed in the 234-file payload.

| New Linux QA input | SHA-256 |
|---|---|
| Inventory (1,607,048,465 bytes of runtime files) | `6e95f2fcf6a96cce1e0ccdd8b28f15b2691ce0e97b3080bae4403dcac794a787` |
| Host | `663a6955068e705e5be1694c8527ad9044462e4f6c642862dfe381807259f852` |
| Client | `6d04174123b8abde5f435c5f5ff0c25ffa8d5c45ac8e46be49e7ffb7b573da03` |
| QA base archive (1,607,133,687 bytes) | `14a753e3df3c6e070311fed1f664681fba3a3ba334a3846630686f7c44c668e1` |
| QA update archive (1,607,133,687 bytes) | `1057f773453515b56707dd0d0b64a1213bca0fb467cac235a1ae9badfec60de2` |

Local inputs are in `linux-guard-build2.log`, `linux-guard-build3.log` and `linux-guard-digests1.log` under `qa-ui-auto-report/_local/`. The two QA archives were signed with one disposable key. The ten different negative archives were regenerated to pin their new exact sizes and digests before signing in the rejection run. The predecessor remains installation-only. Full lifetime, replacement and signed negative results are pending on the new pair. No production trust, security approval or user installation changed.

<a id="linux-wayland-output"></a>
## 02B · Comparing mapped buffers with the private Weston desktop · 2026-12-30

The first [Weston observer](#linux-weston-witness) saw client buffers only. The [output reader](../../qa-ui-auto-tests/native/browser-v2/linux/weston_output.h) now pairs them with the same 800 × 500 region on the dedicated Xvfb desktop beneath Weston. CEF still only has the native Wayland socket. Neither the output connection nor a monitor FD enters its namespace. This does not establish physical display, hardware acceleration, real user input or fixture authorization.

The compositor reports readiness over its authenticated observer connection once the background is mapped and the startup fade layer is empty. It parks the **private seat's** pointer over the top panel before the client launches. It never hides a pixel or moves input during a sample. Readback requires a single, visible 1440 × 900 output window, its X-Resource client PID matching Weston on both sides of the read, the expected X server peer and a fully visible, unscaled integer rectangle. The observer independently validates the two sealed file descriptors. It keeps hashes and difference counts, without screenshots of the rest of the desktop.

- `linux-weston-out1.log` and `linux-weston-out2.log` found white buffers behind an entirely black startup layer. The extended run observed white at about 3.26 seconds. The first series without a readiness notice failed one round. With readiness, `linux-weston-out5.log` found 1,137 different channel bytes in a 20 × 29 region at the original cursor position. This remained a failure.
- After positioning the private pointer before launch, `linux-weston-repeats2.log` recorded 3 rounds of 3 separate clients. All 43 paired frames matched, including every first frame. The controls were white, one black pixel and one asymmetric RGB pixel. The last control distinguishes swapped red and blue. An interrupted sequence, an incorrect color or another mismatch after the first calibration match fails the control. Earlier calibration transitions remain in the log.
- For the **actual signed client**, a positive `outputBlank` requires every observation from the first sample, a consistent mapped buffer, the same output and position, the same attributed owner in all three process snapshots and exact white pixels. Earlier frames cannot be dropped. `wayland-surface-unverified` stays in force. No compositor observation can send a fixture command.

Reproduce with the existing Weston 14.0.2 preparation and `BV2_QA_XCB_HEADERS` pointing at the extracted `usr/include` of Debian `libxcb-res0-dev 1.17.0-2+b1` for amd64 (package SHA-256 `b3d1b9fbeec5fcadff55e197413bd4c37623d262c0f160c0dedd0573d2d0e57b`). The [builder](../../qa-ui-auto-tests/native/browser-v2/linux/weston_build.py) checks the header and both XCB runtime libraries. These are isolated QA dependencies. Run `python -B weston_build.py` for calibration or supply the same inputs to the signed matrix.

<a id="linux-reaped-children"></a>
## 02B · Children reaped between Linux samples · 2026-12-30

A process can start and exit between two polls. A later healthy process list does not explain what ran. The [startup census](../../qa-ui-auto-tests/native/browser-v2/linux/control_history.py) now records fields 11, 13, 16 and 17 from each live process's own Linux procfs stat record. These count minor and major faults and user and system CPU ticks attributed to waited-for children. Each process is born for the isolated control, so a nonzero first reading matters too. Read the PID, parent, phase and start time from the same record. Retain no process titles or command values.

A positive reading or a regression blocks document admission. A second census after mapping and thread checks must still include every inspected identity. Live and offline reviewers require all four integer counters and the last census index even when the stored failure list is empty. Unreadable observations, replacements, deaths, unknown roles and unmatched launch counts retain their existing refusals.

The [controls](../../qa-ui-auto-tests/native/browser-v2/linux/test_waited_children.py) include a fresh parent which waits for a child that touches private pages before the first sample. Separate cases vary the stat record and the archived facts. Zero ticks and faults cannot prove that every short-lived process was observed. This is supplemental refusal evidence. It neither identifies the missed role nor provides continuous observation. Replay earlier controls with their original observer. The first local run passed the new controls but exposed one network policy test that supplied the previous process reader. With that fixture updated, all 174 Linux observer tests passed in 35.108 seconds. The new observer still requires a signed run.

<a id="linux-native-cases"></a>
## 02A / 02B · Native cases for the signed experiments · 2026-12-30

[TC-BV2-010](../../qa-ui-auto-tests/cases/TC-BV2-010-signed-runtime.testcase.yaml) and [TC-BV2-011](../../qa-ui-auto-tests/cases/TC-BV2-011-engine-launch.testcase.yaml) are now registered for Linux x86_64. The isolated prototype remains a separate trusted entry. Run the experiments first. A build or a matrix can exceed the Native case time limit. Do not extend that limit, replace the observations with a summary, or make the application execute an operator-supplied file.

1. Use the same installer inputs and observer revision for `probe.py --matrix --x11 --loss --nested`, `replace_runtime.py` and `fault_updates.py`. Record the SHA-256 of each original `receipt.json` independently. Preserve every referenced log, JSON and PNG in the corresponding directory. A refused matrix can still supply the specific installation observations. Keep its original nonzero result.
2. Provide unmodified, separate report directories under `qa-ui-auto-report/_local/` of the matching Native checkout. Set `TAOMNI_QA_CEF_LINUX` to `matrix=cef-matrix@<sha256>,replacement=cef-replacement@<sha256>,faults=cef-faults@<sha256>` using the actual directory names and recorded digests. Only simple names starting with `cef-` are accepted. Missing provisioning is a declared capability gap. A malformed selection, changed source or partial evidence fails the case.
3. Run those exact cases on the isolated Native QA release with X11, an empty profile, WebKitGTK, Bubblewrap, private mounts and a sticky noexec `/run/lock`. Keep the raw experiment directories and their digests with the Native results. The retained-file and mapped-image checks from TC-BV2-009 apply to both real Core starts. They require a different process on restart, the same approved image, no CEF loading, no Browser plugin directory and an intact legacy marker.
4. The [reader](../../qa-ui-auto-tests/native/browser-v2/linux/native_receipts.py) verifies the experiment inputs and the full raw evidence. The package case compares the three installer identities, independent QA signers, actual installed browser and host mappings on X11, signed replacement, rollback, failed updates and retained data. It also runs the private storage and mount controls anew. The engine case requires every launch and supervision result. A consistent refusal still fails that case. Neither case reissues the original engine commands or awards G-CEF-01.

The original TC-MODULES-006, TC-MODULES-007, TC-MODULES-053 and TC-BROWSER-077 assertions retain their own scope. These cases add isolated Linux evidence. They cannot prove production distribution, other platforms, a complete process history or embedded input.

<a id="linux-control-cause"></a>
### 02B · 控制通道退出的归因

此前小宿主在 XWayland 回传 `accepted`、`engine` 后中断。旧控制端把截断、空消息、凭据条数异常和连接关闭一律记为 `bad-packet`，无法从这个字段认定宿主空闲超时。保留原回执与结论。

Linux 控制端只在空载荷、无附属记录且内核确认挂断时记录 `channel-closed`。带凭据的空消息、载荷或附属记录截断、意外句柄、发送者不匹配、非 ASCII 数据各自拒绝。及时关闭内核已安装的意外描述符，诊断不回显外来字节。启动期间 50 ms 的短轮询仍按原时限重试，总时限 25 秒、心跳 3 秒、宿主空闲 10 秒和逐条凭据校验均不变。

离线复核同时校对失败原因、空白窗口、脚本事件和强制清理前的残留。失败的组合也必须与原始观测一致。私有套接字用例覆盖半关闭前的剩余消息、发送空消息后关闭、超长与读取超时，以及附属数据截断后管道写端是否全部释放。下一轮使用同步后的控制端和安装器独立核对。

<a id="linux-control-loss-9"></a>
## 02A / 02B · Linux 签名安装、进程观测与失败收据 · 2026-12-30

`cef-lifecycle9` 在本机 03:50:46 至 06:43:31 UTC 执行。候选清单 `fa8836221727218f63d0e79355bf75cca1f2a9fe752bc257baf66ef0d8c93b07`，Rust 安装器 `8d9c5da09e4bf071d46bfd731c24fe64b6763fa7140cdcc0073a9424dcf201e8`，3,207 项输入。回执 SHA-256 为 `d9a120453c704adc74711632fd345a95e5a5c1380665f97743b120efad9f23a4`。按该次源码复核 36 份文件。此次没有使用后续版本的可执行入口、通道诊断或补充观测，结论不能移给其他包。

- 安装通过。检查 11 种物化拒绝，实际升级拒绝缺失、改动和链接，回退后重新物化，完成卸载、保留检查和本轮目录清理。这一对包尚不能证明更换两个入口程序后的回退。
- 两种入口在三个后端均未获准发送测试页，整轮进程监管返回失败。控制端时长为诊断数据，同机有原生编译，未用于预算签收。

| 后端 / 入口 | 毫秒 | 心跳应答 | 末次观测 | 退出码 |
|---|---:|---:|---|---:|
| X11 小宿主 | 6827 | 3 | 空白画面及停机 | 0 |
| X11 直接 | 6928 | 3 | 空白画面及停机 | 0 |
| XWayland 小宿主 | 10577 | 0 | engine 后 bad-packet | 120 |
| XWayland 直接 | 18711 | 3 | 空白画面及停机 | 0 |
| Wayland 小宿主 | 11376 | 0 | initialized 后 bad-packet | 120 |
| Wayland 直接 | 25034 | 2 | blank 后超过总时限 | 119 |

Wayland 直接入口有 27 次合成器观测，未能把完整画面归属到有效入口。两种入口的启动停顿均触发原 25 秒限制，心跳停顿均触发 3 秒限制。

11 个网络角色样本和 10 个 GPU 样本均有两层过滤，但 PID、用户与网络命名空间和基线相同。另有 20 个未分类样本，11 个 zygote 样本声明无沙箱。已有 GPU 退出和启动计数不一致。不能把外层隔离当作 CEF 的角色保护。没有载入受控网站，也没有通过脚本或交互验收。

监管场景 19/22 通过。`host-blank-owner-loss`、`host-blank-engine-loss` 和 `host-blank-close-2` 均在确认就绪前失败，观察器记录的剩余进程数分别为 4、10、4，无关进程存活。原控制器异常退出只返回状态 128，观察端解析不到 JSON。原样保留这三项失败，不能据此推断已经执行了计划中的中断，也无法区分退出中和持续存活的进程。

后续观察端与子控制器在独立本机消息对上核对逐条发送者凭据和长度。子控制器拒绝时只允许固定阶段和原因，无响应、传输超时和错误消息分别记录。保留第一次清单，再用最多 4 秒回收自然退出的子进程，分别记录退出码和仍在场的进程。该段只在失败后运行，不重新提交指令，不延长成功路径。复核拒绝用回收结果改写原失败。

<a id="linux-image-refusals"></a>
### 02B · 旧候选的额外可执行映射

独立复核 `cef-lifecycle9` 的已加载文件时，`notices.loaded` 以 `unexpected-executable-files` 停止，没有可签收的动态依赖清单。在两个 X11 入口、直接 XWayland 和直接 Wayland 共 10 个已采集的 browser 角色样本中，每个都记录 1 个额外可执行映射。相同数量不证明来自同一个文件。所有样本合并后 98 个已识别的系统库名称不能解释被拒绝的文件。

后续仅对已拒绝条目记录固定类别的计数。分类基于内核报告的文本，不打开对应文件，也不输出未知文件名、路径、命令行或映射地址。存在文件 inode 却无名称的可执行映射也拒绝。命中常见的系统扩展目录、内存文件或已删除文件标签均不说明其身份或权限。即使把总数改成 0，角色只要保留拒绝分类也不得通过。实测要使用新的输入摘要，不能补写上一轮的缺失数据。

<a id="linux-replacement-1"></a>
## 02A · 两份不同 Linux 签名包的升级、拒绝旧暂存副本与回退

2026-12-30 06:44:03～07:23:28 UTC，Linux x86_64。使用旧候选对应的独立安装器（SHA-256 `8d9c5da09e4bf071d46bfd731c24fe64b6763fa7140cdcc0073a9424dcf201e8`），记录了 3,207 个输入。本轮只在临时目录使用一次性 QA 签名密钥，不签发产品模块。

| 原子激活顺序 | 版本 | 解包后清单 SHA-256 |
| --- | --- | --- |
| 首装 | `0.0.1-qa.1` | `8ecbedfdabd1e296e8e1155a297293cf527a5962b61affa5a39fd20625bc9f2d` |
| 替换 | `0.0.2-qa.1` | `fa8836221727218f63d0e79355bf75cca1f2a9fe752bc257baf66ef0d8c93b07` |
| 新进程重新验签后回退 | `0.0.1-qa.1` | `8ecbedfdabd1e296e8e1155a297293cf527a5962b61affa5a39fd20625bc9f2d` |

两个归档的 SHA-256 分别为 `61e92c3332b6dfb4f1a8338bd9b62e8e7c364d6faf9acb6f6039096cc921892d` 与 `603649ae5f33350387e871cffc7cf64c3f8c61dbacc3f4223e8b3d803ef6bc4b`。仅 `taomni_cef_host_qa` 和 `taomni_cef_qa` 的内容不同。替换后拒绝已准备好的旧副本，保持新激活指针。回退后恢复原入口，卸载移除版本与运行时，数据标记保留。原型临时目录已清理。

本地 `cef-replace1/receipt.json` SHA-256 为 `ba962d203b1f492f147c4b59b049d83c66ff66923c671c17538dd6ffef1a4d47`。[独立复核](../../qa-ui-auto-tests/native/browser-v2/linux/review_replacement.py)检查四次 Rust 操作的日志、包与运行时摘要、三次激活次序以及拒绝和保留结果，退出码 0。两个浏览器均未启动。此处不认领沙箱、当前安装器的同源 Native 组合、托管或发行验收。

<a id="linux-protected-launch"></a>
## 02B · 固定只读运行树的子进程隔离对照 · 2026-12-30

上轮在一次空白启动里收到两个 zygote 启动请求，其中一个携带明确的沙箱排除项。网络服务和 GPU 与观察器共享三种命名空间。检查同一版本 Chromium `5ff9b21a37fbc784561076fb23670ae4694bb605` 后，分别处理两个入口。

- [浏览器主循环](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/content/app/content_main_runner_impl.cc#358)在启用沙箱时保留通用 zygote。[额外的无保护 zygote](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/content/common/zygote/zygote_handle_linux.cc#42)可由 `no-unsandboxed-zygote` 单独抑制。没有使用 `no-zygote`、关闭任何沙箱、改写子进程参数或省略角色。[上游限制](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/content/public/common/content_switches.cc#532)尤其涉及运行中二进制更换。只在本轮 QA 包专属、运行期间不更新的只读挂载上比较，不能移植为产品默认值。
- [GPU](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/content/browser/gpu/gpu_process_host.cc#466)会取得空的额外 zygote 句柄。[网络服务](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/content/browser/service_host/utility_sandbox_delegate.cc#139)本来就走[直接执行路径](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/content/browser/child_process_launcher_helper_linux.cc#89)。两者预期由 browser 直接启动。通用 zygote 的 namespace init 与派生进程仍须分别取证，renderer 和 storage 由后者派生。

[签名入口](../../qa-ui-auto-tests/native/browser-v2/linux/role_policy.h)对照安装文件、当前执行文件、只读挂载、属主、单链接与精确模式。外部控制器独立核对实际包和整树。只读挂载不能替代外层的版本独占和启动前后复核。两种[直启服务](../../qa-ui-auto-tests/native/browser-v2/linux/direct_service.h)进入 CEF 前检查单线程、父进程、无额外权限和 NoNewPrivs。随后分别创建用户与网络命名空间，只映射原非零 UID/GID，禁止 setgroups，清空能力并复核。未挂载设备或新增路由。这里限定断网的受控空白页对照，不能提供产品网络出口。

每次心跳必须只有一次通用 zygote 启动和一次网络服务启动。三次进程清单分别检查父子关系与角色计数。[观察器](../../qa-ui-auto-tests/native/browser-v2/linux/role_namespaces.py)按同轮、本类型的命名空间记录相等关系，0 表示仍与控制器共用。缺项、别名、期间变更、计数不符和任何原有拒绝项都阻止测试页。服务在原进程中建立用户和网络命名空间无法改变自身 PID 命名空间。[上游 zygote](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/sandbox/policy/linux/sandbox_linux.cc#646)为创建子 PID 命名空间会保留局部能力，仍按现有标准拒绝非空能力。不能从显示名称放行 broker，也不以外层 QA 容器替代 CEF 的限制。

两次独立构建的 234 个文件共 1,607,062,129 字节，清单 SHA-256 `ab656fe77c782bc4ea52f7ddfe81a6d9525129c0a2e95a2e940121d99a5f26a2`。两版 QA 归档均为 1,607,147,520 字节，摘要分别为 `c4812923867b094414cd60fa09dd49b008cb46eb403af4e1d5884dfa2fe1cf45` 和 `1c22d411ca22410be173fe87e57eb8b836bf49b455bf25caa1324fc329817dbd`。替换对照另用前一版清单 `6e95f2fcf6a96cce1e0ccdd8b28f15b2691ce0e97b3080bae4403dcac794a787` 作起点。仅更新测试安装器和原型，未加入 Core 或正式插件。此次构建未证明安装、内核隔离、脚本、画面、停机或平台资格。

<a id="linux-traffic-proof"></a>
### 02B · 离线运行的内核流量观测

仅检查网络命名空间只有 lo 接口不能判断有无传输。[流量观测器](../../qa-ui-auto-tests/native/browser-v2/linux/offline_traffic.py)在不挂载引擎的独立 bwrap 命名空间中要求初始为零，向同一进程自己的 127.0.0.1 UDP 端点发送一个字节并收回。接收和发送均须恰好一个包，字节数非零且相等，其余计数为零。该命名空间在运行签名包前销毁。校准结果随主收据保存，独立复核也要检查。

六条签名启动通路分别核对启动前、决定放行前、清理后的控制端命名空间，并在每个角色的三次进程采样中读取其自身的 `net/dev`。另 26 个启动、超时与中断对照要求独立的控制端首尾计数。多出接口、不可读、格式改变、任意非零计数均拒绝。没有记录地址、端口、应用请求内容或数据包。已收发的数据与发起后未送达内核接口的尝试仍须区分。不能据此证明应用层从未发起请求、未观测的短命进程无收发、真实出口或代理路由。实测留待统一验证。

[Linux 子进程创建路径](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/content/browser/child_process_launcher_helper_linux.cc#52)在 Chromium 内部决定直接创建进程时的 LaunchOptions。固定版 `cef_browser_process_handler_t.on_before_child_process_launch` 仅接收命令行，不提供创建 PID 命名空间的接口。通过已启动角色的 `unshare(CLONE_NEWPID)` 只能改变后代归属。未注入加载器、替换内核检查、伪装中间进程或更改预期进程树。若实测仍共享 PID 命名空间，需要评审支持进程创建时隔离的上游方案。

<a id="linux-request-guard"></a>
### 02B · Alloy 请求上下文和控制通道 · 2026-12-30

锁定 SDK 的 `cef_browser_process_handler_t.get_default_request_context_handler` 只适用于 Chrome UI 新建的 Chrome 风格窗口。本次原型使用 Alloy。[两个入口](../../qa-ui-auto-tests/native/browser-v2/linux/client.cc)将显式创建的上下文交给普通窗与 Wayland Views。它仅共享本次临时 QA profile 的存储。创建后从实际 browser host 取回上下文，复核缓存路径、上下文身份、处理器对象和初始化回调。

[请求处理器](../../qa-ui-auto-tests/native/browser-v2/linux/offline_requests.h)仅允许主框架的无正文 GET 导航，地址须等于当前阶段的固定文档。启动时为 about:blank。仅在授权后由 UI 线程一次性公布程序内置的 data URL，控制端无权提供地址。禁止重定向、弹窗、独立资源、下载、认证和无归属请求。拒绝后关闭该请求的默认处理，再由资源处理器返回取消。拒绝位保持到进程结束，日志只写一次固定原因，不记录地址、凭据、来源或正文。该控制只覆盖进入 CEF 回调的请求，无法替代内核计数或原生服务的独立隔离。

`pong/` 后保留九个单字节计数的十八个小写十六进制字符，末位 `g` 表示已初始化、已绑定且尚无拒绝，`x` 表示条件不全。载荷长度 24，不扩大通道。小宿主、客户端、外层观察器和回放均拒绝缺位、未知值和任何一次未就绪。旧的最后一次正常心跳不能覆盖此前失败。关闭和回收命令仍可执行。额外的 `gpu_init=1` 日志级别只针对固定 GPU 初始化单元，归档只接收固定类别计数。进程使用内存设置后端，仍逐一核对库映射。未打开远程调试。

隔离构建两次得到相同 234 文件清单 `44282bc730de84e7f488cd30ae2c39d2439752a707004c4de4031b9982c6caaf`，运行内容共 1,607,074,409 字节。两份版本归档分别为 `391fce30117a1dd0cabdc22fc7926c2558364ded141b2a1762c561d7cbecc811` 和 `09c6473b9a399653328e288071349a0054ce4eec21d9a57022387da1c9b26c76`，各 1,607,160,063 字节。入口替换对照起点为上一份 `ab656fe77c782bc4ea52` 清单，保留十项异常更新摘要。以上为构建记录，未签收真实启动或 02B。

<a id="linux-heartbeat-phases"></a>
### 02B · 区分导航许可与最终回执 · 2026-12-30

- `linux-harness12.log` 的独立进程没有挂载 CEF。发送一个只含 1 字节的本机 UDP 包，接收和发送计数各增 1，字节各增 29，其余为 0。已复核父进程退出前后回收、过期 PID 和无关进程存活。此对照不证明 CEF 本身已隔离。
- `linux-cef-units78.log` 首次 199 项中 1 项失败。回放将导航之后丢失的计数字段错误地用于导航前的请求授权判断。现在两组记录分别核对。发出导航命令前必须正好有三次完整应答，回放只用这三次判断当时的许可。已导航的最终记录必须有四次完整应答。缺失任一字段均拒绝最终结果，不能用前三次代替。
- `linux-cef-units79.log` 的 Linux 观察器与离线许可审核单测分别 200/200 和 28/28 通过。两种拓扑都覆盖了少一条、多一条、字段不一致、布尔类型错误和双字段同时缺失。仍需真实签名包运行及回执复核。

<a id="linux-sealed-profile"></a>
### 02B · 离线控制环境的名称解析和桌面扩展 · 2026-12-30

`172af26aa` 的签名实测 `cef-lifecycle12` 中，两个 X11 入口在启动时计数为 0，关闭后分别为收、发各 44 包 3,316 字节。第一次心跳前仅打开空白页。新控制器在放行前拒绝。两个入口都见到 `gio-settings` 拒绝分类。分类本身不能证明文件归属。进程共享网络命名空间时计数不能归给其中一个进程，也不能据此认定访问了外部网络。

在未挂载安装包的独立环境里，通过标准系统调用依次查询 localhost、临时容器名和保留域 qa.invalid，再初始化 GLib 的内存设置后端。无本地解析配置时每次增加 8 个回环包，总计 24 包 1,672 字节，GLib 下有一个外部设置模块的可执行映射。只使用本地表并以空目录覆盖可选 GIO 扩展目录的对照中，两次本机查询返回回环地址，保留域明确不存在，收发均为零，未见该映射。这只复现了两个可能的来源。

[独立启动配置](../../qa-ui-auto-tests/native/browser-v2/linux/offline_profile.py)在每次新建的挂载命名空间内使用私有只读文件。保留本轮显示授权所用的主机名，拒绝不明确的别名。只允许本地文件解析，遮蔽可选桌面扩展目录。系统文件、帐户、已安装模块和签名包不变，不设置动态库搜索路径。限制仅适用于离线空白窗，不能沿用为在线插件的网络配置或声称真实桌面扩展兼容。

- `linux-harness80b.log` 两项本机和一项负向解析均无流量，独立的 UDP 对照仍实测收发各 1 包 29 字节。`linux-nested80.log` XWayland 和 Wayland 的独立连接通过。
- `linux-cef-units80b.log` 观察器 204/204、许可检查 28/28。真实启动和故障控制在入口验证属主、类型、只读挂载、配置内容、单链接及扩展目录为空。清理时重查，离线回放逐一核对。缺项或布尔值冒充数字均拒绝。未改变未知映射、进程权限、流量、沙箱和页面放行条件。待新一轮签名实测。

<a id="linux-signed-alloy-12"></a>
### 02A、02B · 第十二轮 Linux 签名实测 · 2026-12-30

`172af26aa` 对应的 `cef-lifecycle12` 从 11:23:57 至 11:37:26 UTC 在 Linux x86_64、glibc 2.41、Python 3.12.14 上运行。安装程序 `ba830c7c0ad1f35349ff463a7cb6351b4fc82d7639bc0185fb47c537f16dec0a`，3,235 项输入。QA 回执 `4e7d72c8a23c1f5cd2c12cb092917d0ce2ff0ccd4751b8c6dea17d20706deb1d`，复核 40 份文件。安装、11 项异常物化拒绝、同内容新版本升级、回退、卸载、数据保留和临时目录清理通过。命令因监督矩阵未通过而返回 1。此项不覆盖两份不同二进制之间的替换。

| 显示 | 入口 | 控制总耗时 ms | 空白画面核验 | GPU 启动请求 | 关闭时回环发包 |
| --- | --- | ---: | --- | ---: | ---: |
| X11 | 小宿主 | 6711 | 通过 | 4 | 44 |
| X11 | 直接 | 3280 | 通过 | 4 | 44 |
| XWayland | 小宿主 | 3013 | 未确认 | 4 | 40 |
| XWayland | 直接 | 3398 | 通过 | 4 | 52 |
| Wayland | 小宿主 | 3699 | 未确认 | 3 | 48 |
| Wayland | 直接 | 2342 | 未确认 | 4 | 48 |

六组均有三次请求守卫就绪、一次 zygote 和一次网络服务启动请求，均拒绝测试页。均正常关闭、返回 0、无残留。这些是控制总时长，不能作为首帧预算。26 项故障控制中，所有无关进程存活，清理前后均无所属残留，未下发夹具。16 项的结束流量非零，完整通过 10 项。

- 18 个网络服务样本和 12 个 GPU 样本的用户、网络命名空间均与控制器分离，有两个过滤器，未见有效能力，PID 命名空间仍相同。29 个有 broker 提示的样本仍未获授权，不能仅靠显示名认定归属或豁免共享检查。
- 每次观测有两个 zygote 进程，不再见额外的无沙箱启动项。18 个进程样本无能力，另 18 个有能力，两组均只有继承的一个过滤器。没有修改权限和过滤器标准。
- 17 个完整 browser 样本均记录一次额外的设置扩展映射。离线加载清单以 `unexpected-executable-files` 拒绝。CycloneDX 1.6 报告 `57792f428e5197ebd766214cdf7381e540234f513f5e9bc7405524851b0e1842` 含 267 个组件，声明报告 `ab1cb37fb82df39bb7c6763040790c9d1408234ca4a2d9f89357f7fe78033c1b` 共 488 条。静态接收端清单 `3e701e71bab6ca8fb6c140518a00139d87299592d07c17c5b96bf4ccec355f74` 不能替代运行时核对。
- X11 与 XWayland 的两种入口各有三次 GPU 退出码 5。Wayland 的小宿主和直接入口分别有两次、三次 `InitializeGLNoExtensionsOneOff` 失败及进程初始化错误。在后续无引擎的 `linux-egl80.log` 中，相同的三种隔离显示后端均可通过系统 Mesa EGL 1.5 初始化、枚举 RGB8 窗口 GLES2 配置（50、50、40 个）、释放且零流量。这只说明系统库的基本能力，没有复现 CEF 内部的 GPU 权限、驱动选择或真实画面。
- 依据锁定的 [Chromium 显示类型](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/ui/gl/gl_display.cc#593)和 [ANGLE](https://chromium.googlesource.com/angle/angle/+/5325970247c108762b103c803fda46d81ce23c67/src/libANGLE/renderer/gl/egl/FunctionsEGL.cpp)补充固定错误计数。GPU 子进程明确因初始化失败而退出时，不能因缺少父进程退出码就放行。不记录任意错误文本、路径或显示名称。后续 205 项 Linux 单测、28 项许可检查通过。新配置、新诊断均须另跑。

<a id="linux-signed-13"></a>
### 02A / 02B · 签名复测与图形依赖 · 2026-12-30

在 `9a376b9e9` 用同一 `44282bc7…` 安装清单重跑 `cef-lifecycle13`。收据
`d279b33ac8495466701d9112d4971d6393acb29e81477a733e0a89ff8ccc5ed3`，
3,237 个输入、39 份文件复核通过。安装、同载荷升级、恢复和清理通过。26 个故障场景均通过，六组窗口仍拒绝导航，返回码 1。

- 只读本地名称解析配置和空扩展目录生效，六组从进入到退出均未观测到回环收发。离线接收端核对
  `f451e0c1b32f10f0b6d0da445451c997cf248b4581e6aa42202a014bda14161f`，
  98 个系统文件、84 个包。其中 17 个文件在静态依赖之外。完整样本未缺少静态依赖。仍有 50 次进程身份或描述符观测缺口。
- 六组各收到三次有效守卫应答。X11、XWayland 两个小宿主入口各取到一张带归属的空白帧。四组 X 路径各有三次 GPU 退出码 5。原生 Wayland 小宿主、直接入口分别有 16、24 条 ANGLE 无法打开本机 EGL 的诊断，尝试过 OpenGL 和 OpenGL ES。两组均无可用于放行的窗口证据。
- 12 个 GPU、18 个网络服务、30 个未确认的代理进程样本均与启动方共享 PID 命名空间。通用 zygote 的权限与过滤器缺口未变。没有放行标记或执行站点脚本，G-CEF-01 仍未通过。

后续 QA 候选只在客户端声明 `libEGL.so.1` 和 `libGL.so.1` 两个系统 ELF 依赖。系统目标、架构、权限、大小和摘要纳入构建输入，样本逐进程核对。小宿主不允许映射两者。没有预初始化显卡、修改沙箱选项或分发系统库。先保留相同图形依赖的旧入口，再让两个新入口用只读目录相对打开三个文件，检查挂载、文件模式、链接数、设备和当前执行文件身份。签名树仍由控制器独立复核。

| 用途 | 234 文件清单 SHA-256 | 文件总字节 |
| --- | --- | ---: |
| 替换基线，沿用 `9a376b9e9` 的两个入口源码 | `fbb04827769ec6bb256b951a57e865070d08b3690aa7d37e693fc494dd3ae3a4` | 1,607,074,409 |
| 当前候选 | `fad6e6bfba027453d52f20aff83fd424c417dad422f3cb475547df9e4ef253c6` | 1,607,079,145 |

每版隔离构建两次，清单分别一致。两版仅两个入口字节不同。TC-BV2-010 用无引擎副本实测两个入口、十项应拒绝的挂载及文件变体、修复后重试。挂载对照通过，207 项 Linux 单测及 28 项清单检查通过。新候选仍须重做签名矩阵、跨版本替换及故障包对照。

<a id="linux-kernel-scope"></a>
### 02B · 核对进程隔离与退出原因 · 2026-12-30

`TC-BV2-011` 对每个进程同时读取启动时刻、父进程、命名空间归属、进程组长的 `NSpid` 和 `NStgid`。在本轮控制器的私有 procfs 中，后两者必须相同，首项必须等于观测到的 PID。内层 PID 命名空间须有更多层级，同组深度必须相同，每组至多一个 PID 1。三次采样之间不允许层级或 init 身份改变。只保留相对深度、是否为 init 和能力分类。即使仅出现 [上游 zygote 为创建子命名空间保留的 CAP_SYS_ADMIN](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/sandbox/policy/linux/sandbox_linux.cc#645)，仍拒绝。

[GPU 启动失败](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/content/gpu/gpu_main.cc#526)有专用[返回值](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/content/public/common/result_codes.h#49)。不能仅凭父进程日志中的数字 5 推断来源。对已判退出且尚未回收的本轮进程，复核身份后只记录内核 wait 状态的固定分类，不导出命令行或原始数值。零值、错位、进程已消失或不可读都没有诊断结论。此前的退出和启动覆盖缺口仍拒绝放行。该观察不接管 CEF 子进程回收。212 项 Linux 单测与 28 项清单检查通过，包括真实子进程的退出值与信号对照。

<a id="linux-mapping-controls"></a>
### 02B · 图形依赖校准 · 2026-12-30

`f2c67d359` 的 `cef-lifecycle14` 在安装前停止。部分收据
`6fadd80b1c7e2ac7e6afc0706b21a01fe00631f5c73221cc2463951d7c74b47e`。
原先用 `cat` 验证系统映射，没有给校准样本指定角色，因而无法验证图形依赖策略。没有启动 CEF 或取得安装证据。另一次用 Python 加载图形库的独立对照引入了额外的解释器扩展，映射检查如期拒绝。

在单独的离线自检命名空间内用两个进程校准。一个是系统的 `cat`，另一个是只响应固定管道内容、直接依赖两个图形库的无引擎程序。两者都要求相同的进程身份、真实映射和退出检查。逐一合成两种角色，要求仅正确分配时通过，无标签和对调均拒绝。没有为解释器扩展、辅助进程或实际引擎放宽系统库目录。两次自检均核实 10 个系统映射及两种相反的图形策略。校准程序不会出现在 CEF 挂载中。

<a id="linux-signed-15"></a>
### 02A / 02B · 只读入口和系统图形映射实测 · 2026-12-30

Linux x86_64，`ee73da7e2`，234 项清单 `fad6e6bfba027453d52f20aff83fd424c417dad422f3cb475547df9e4ef253c6`。安装器测试程序 `2a392948e4bcaf3bfef5678d640c1ee386db82cfd92155c00cc3db407977142d`。与工作树逐项核对 3,242 份输入。以下摘要均为 SHA-256。

- `cef-lifecycle15`（12:08:38 至 12:21:10 UTC）`a40e42fe7634150b2487ee646575c759ef8b315fdec22ecc9d6fb4b327b673c6`。独立复核 41 个文件。安装、拒绝变体、同内容更新、回滚、卸载、保留数据及 26 项中断对照通过。六组均未放行，整轮返回 1。
- `cef-replace2` `773621dc61af32ec2f603ef8825af375434a99db5b6f7aec850e2f08f9f5d446`。上一版和本版仅两个可执行文件不同。实际激活新包后拒绝旧的暂存副本，新进程重验两个安装证明并回退，卸载后保留数据。此组未启动引擎。
- 系统库基线 `c514227f1d10ea6d9f00c07692f595388010723248d2d58506402f87cb817193`。动态记录 `102482c8519647c9442e5f90ee23ab55a3b7eea184c2aa33569cdb07d4e9c7bb`。194 条可核对样本均满足映射集合，102 个系统库来自 88 个包，其中 17 个库超出静态依赖。另有 56 处观测缺口，不能外推到全部进程寿命。

| 显示通路 | 小宿主和直接入口的观测 |
| --- | --- |
| X11、XWayland | 四组各有独立空白帧，均记录三次 GPU 退出码 5。另有两个 GPU 退出时内核可读，记录为 SIGTRAP，其他退出原因不作推断。 |
| 原生 Wayland | 无法打开本机 EGL 的日志消失。仍无可放行窗口。小宿主、直接入口分别记录 16、56 条 EGL 屏幕错误和 2、7 条 GPU 初始化失败。 |

两种入口在三条通路上各有三次带请求守卫的认证应答，观测流量为零。所有 GPU、网络服务均拥有独立用户及网络空间，但 PID 深度仍为 1。30 个名称包含 broker 的未确认进程样本与对应的 GPU 或网络服务共享全部被测命名空间，不能凭名称认可角色。18 个通用 zygote 工作进程样本深度为 2，有 CAP_SYS_ADMIN 和一层过滤器。同层的 18 个 init 样本也只有一层过滤器。53 个 renderer、18 个存储服务样本深度为 3，有两层过滤器。权限、过滤器和进程树要求不变。

<a id="linux-cpu-renderer"></a>
### 02B · 无显卡环境的离线图形对照 · 2026-12-30

按[固定 Chromium 版本的说明](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/docs/gpu/swiftshader.md)选择 ANGLE 的 SwiftShader 驱动，仅供隔离环境中的两个固定 QA 文档。该驱动会在 GPU 进程中产生 JIT 代码，不能据此为产品或非可信网页选择驱动。保留独立 GPU 进程、提前沙箱和初始化失败即拒绝，禁用 WebGL、WebGL2 和 WebGPU 服务，拒绝不安全的回退、强制开启或冲突配置。每个 GPU 样本都要核对唯一驱动参数、已签名的 Vulkan 加载器和 CPU 驱动映射。缺少证据仍不能请求夹具。

两个入口启动前从同一个只读目录核对执行文件、libcef、Vulkan 加载器、驱动和描述文件。TC-BV2-010 对两种入口分别移去三个 Vulkan 文件，连同原有对照共实测 16 种拒绝及有效恢复。两次构建得到同一个 234 项清单 `838ce7ccbb64f125b832e4fbe25318e80d904de2d91c5350968b4cba0bba3d04`，共 1,607,087,881 字节。与前版仅两个入口不同。重新固定 QA 签名和故障包，见[实测及未通过的启动检查](cef-linux-signed-runs.md#linux-signed-16)。

<a id="linux-user-map"></a>
### 02B · 校验子进程的用户与组映射 · 2026-12-30

调用者看到的 `/proc/PID/status` 中四个 UID 和 GID 一致，不能证明子命名空间内仍为普通用户。TC-BV2-011 对三次采样中的每个独立用户命名空间再读取 `uid_map`、`gid_map` 和 `setgroups`。前两项各限一行，内外两列须与本次调用者对应的非零 ID 相同，区间长度为 1，且必须禁止更改补充组。只导出分类。任何不符、不可读或字段缺失均拒绝。沿用控制器空间的进程显式标记，原有角色分离要求仍独立生效。保留 CAP_SYS_ADMIN 仍会拒绝。

在两个独立的离线 bubblewrap 进程中，从外部核对真实内核映射、用户和网络空间、进程身份及退出。两者均仅映射当前用户和组。另验证内部为 root、外部为 root、范围扩大、多行、允许更改组、缺失及中间一次采样失败。217 项 Linux 单测和 28 项清单检查通过。旧收据不补填新字段。
