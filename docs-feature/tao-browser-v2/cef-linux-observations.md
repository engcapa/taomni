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
