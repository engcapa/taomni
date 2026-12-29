# Windows x64 CEF control window observations

2026-12-28 · TASK-02A/02B · [Implementation](implementation.md) · [Pinned inputs and QA package](cef-supply-chain-preflight.md)

These are focused local observations on Windows 11 AMD64 build 26300. The harness installs a freshly signed, zero-grant QA module into an independent temporary profile. It is not a Taomni production host or a hosted QA result. No measured interval below is an approved threshold.

## Assembly and failure controls

All early runs use the same signed application images in local candidate `bv2-cef-qa/candidate-1de3d69acd1cf1b3`. A unique module signing key and envelope are generated for each install. The first attempt used the official bootstrap beside the client in the verified **version** directory. Windows stopped before the client entry point. The diagnostic at `bootstrap_win.cc:944` reported WinVerifyTrust `CERT_E_UNTRUSTEDROOT` (0x800B0109), then the application exited with 0x80000003. There were no client events or remaining owned processes. The new bootstrap debug log changed the installed file set. Core correctly refused to reopen the changed version during the uninstall check. The QA runner removed its private directory. Receipt `run-379bdd0c53ac8a3d/00-window/engine.json` SHA-256 `acbcf7791cce1cf01364029240ab9150a90bed5c15d2fce198b17037e41eecb5`.

Each subsequent launch materializes the signed runtime into a private, new sibling under the module's runtime directory, binding the name to version, archive digest and instance. It rechecks the exact inventory before launch and checks the original version on uninstall. No log exception was added to the Core trust rules.

For this local exercise the user explicitly approved temporary CurrentUser Root trust for the single, already signed, non-CA code-signing leaf with SHA-256 `93BA9D29218C50D0694BA697D59D4DC7EC66841FAB85F5A65CC8AD01CDC97442`. The key was disposed at build time. This authorization is limited to this local exercise. The repository runner neither adds trust nor modifies platform policy. No machine-wide certificate, publisher authorization or release authority is involved.

## Effective sandbox check before content

The supervisor starts the verified GUI bootstrap suspended with no inherited handles, first assigns a Windows kill-on-close Job, checks ownership and resumes the main thread. A local pipe checks both process IDs. The client requires the bootstrap sandbox pointer, exact CEF and Chromium versions, commit, ABI and API hash. The supervisor checks the actual mapped locations of the three key DLLs, the visible HWND owner and the effective Windows tokens of children. Only an explicit supervisor command after these checks can load the fixed fixture.

The default run `run-98cc70bd45bbea78/00-window/engine.json` SHA-256 `f03b1f902599692e0f8c5565f2117dc72a8ecd89030df5187b7c70daa36df8d8` reached the bootstrap at 236.73 ms, a top-level window at 387.96 ms and a blank page at 432.32 ms, 96 DPI. Both renderers and the storage service had restricted tokens at mandatory label RID 0. GPU was restricted at 4096. The network service had sandbox type **none**, RID 8192, no restricted token and no AppContainer. The supervisor denied fixture loading and terminated the Job. Seven processes were in the final census before cleanup and zero afterwards. Original proof revalidation and uninstall passed. The approved leaf was removed and the initial set of 74 CurrentUser root entries was restored.

Chromium [feature defaults](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/sandbox/policy/features.cc) disable NetworkServiceSandbox. [SystemNetworkContextManager](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/chrome/browser/net/system_network_context_manager.cc) checks previous launch failures, platform support and the network sandbox preference. A failed sandbox launch can cause subsequent unsandboxed launches. The positive control sets `net.network_service_sandbox` only in a new disposable Local State. The [utility delegate](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/content/browser/service_host/utility_sandbox_delegate_win.cc) and [Windows sandbox policy](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/sandbox/policy/win/sandbox_win.cc) derive the AppContainer name from the executable path and require read and execute access. The scoped test grants only that SID read and execute on the disposable code tree. No profile, version or user-data ACL is changed. A requested preference alone cannot pass the effective token check.

## Failure before the blank document

An interrupted setup produced no launch observation. The next verified installation `run-4d608db95f3a0157` used package SHA-256 `8ba26ec91dc9901e3a7b7deca713e89bb55199fc244622d08f0470f46cbedd9d`. The fresh network preference was true and the disposable code directory was granted RX for its derived package SID. The client reported bootstrap at 269.21 ms, a control HWND at 455.71 ms, then `load-error -3` (ERR_ABORTED) at 477.79 ms. No blank-page receipt arrived. The supervisor never sent the fixture command and did not attempt the other two modes. The original observer reported an unexpected event and had not yet sampled tokens. A missing failed-launch preference does not establish that a service launched successfully. The cause of this callback cannot be inferred from that trace.

The Job went from five live members to zero on cleanup. The original version reopened, the QA installation was removed and the temporary directory was cleaned. The operator removed the approved leaf. All 74 initial CurrentUser Root entries matched and the leaf was absent from Root, TrustedPublisher and My under both CurrentUser and LocalMachine. None of the three derived AppContainer names was registered or had a profile directory before or after the run.

| File in the local run | SHA-256 |
|---|---|
| `00-window/engine.json` | `0e1ea4b4cd6af215098362f4e300b3e6352cfae2e8202d4d495286e7745a23b4` |
| `package.json` | `22b121616e07c340e57fcdd33a46226311eb23948df5ff68f814b911cc0433d2` |
| `run.json` | `73a4fc714254e06d4e47365f7c2a42b821895fd4baace5227dc99007b65a0e06` |
| `container-before.json` and `container-after.json` | `32ffcee6e675e29fb22166bbf01de1387d51a48ca9b0ff531edd648358a14bbb` |

The revised observer associates a completion port before Job assignment and pins each accessible process handle after checking its membership. The bounded timeline retains only reviewed classifications, sampled token attributes, exit status and time. Live observations remain mandatory at the blank page and at the visible fixture. Creation, initialization, renderer and load failures are recorded separately. A client-initiated failure gets a short interval to exit before final Job cleanup. The runner reads back the specific inherited RX entry on all eight images and three data files before launch.

[Chromium 158](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/sandbox/policy/features.cc#L63-L66) has a separate feature for low-privilege AppContainer (LPAC), disabled by default. An AppContainer token alone cannot prove LPAC. The observer reports the separate Windows token field where available. The [pinned bootstrap](https://github.com/chromiumembedded/cef/blob/89004482e7003e635a6178275ac8c294c1512103/libcef_dll/bootstrap/bootstrap_win.cc#L921-L927) delegates trust checks to the main process before children run. The timeline cannot substitute for Windows signature checks or prove that all short-lived children were observed.

## First timeline and profile correction

The next launch, `run-afb417456847928b`, used package SHA-256 `0cc5cd414692b1172987dc77bb08b4580cd63246370c47e042c77fec8644ff9c`. The inherited RX checks passed on all 11 named files. The bootstrap reported at 319.24 ms, the HWND at 546.45 ms and ERR_ABORTED at 569.98 ms before a blank-page receipt. The client closed on its own with code 83. Neither the fixture nor the two subsequent modes ran.

The Job timeline recorded 18 process starts. Fifteen children exited with `0xC0000135` (STATUS_DLL_NOT_FOUND). One child ended before a query handle could be acquired. The only classifiable utility was NetworkService with sandbox `none`, RID 8192, neither restricted nor in an AppContainer. It exited with code 0. A separate client log identifies five failed GPU launches with the same loader status and six errors creating persistent cache files. It does not identify the unavailable dependency or the other short-lived roles. The live failure census raced a child exit. Both Job counts at cleanup were zero. The installation reopened and uninstalled, the temporary tree was removed and the initial trust and container records were restored.

A read-only comparison before uninstall found **two different profiles**. The intended per-run directory had only the 42-byte seed. The profile beside the bootstrap held a 2,664-byte Local State with no network sandbox preference, the default preferences and the client log. The [pinned bootstrap](https://github.com/chromiumembedded/cef/blob/89004482e7003e635a6178275ac8c294c1512103/libcef_dll/bootstrap/bootstrap_win.cc#L825) changes the browser working directory to its own executable directory. The original client then used that directory to derive both paths. The observed `requested` field in both early-failure runs therefore describes the supervisor seed only. No effective network sandbox or successful GPU startup can be credited. The client needs an explicit run identity independent of the current directory and a check for accidental state beside the signed images.

| File in the local run | SHA-256 |
|---|---|
| `00-window/engine.json` | `db0553d7d9f19ee9d471e657e098be7aa96ec66cbc057a31472cc0ce1ded1572` |
| `package.json` | `1f462477c2c4dfe9a74d1c6843b139de26801ee22e96ba4ff730d2fe60824584` |
| `run.json` | `f20e8347c3b67e619afb358512d07eb35b6ea8a87deb561b788af4a553f78127` |
| `container-before.json` and `container-after.json` | `c0d690aa035bcba9086c3d08d7a0680846b706a75297fcd9109ae62d21fc607e` |
| `profile-location-observation.json` | `d212e0a0f89d5fdd55b75490a0a8f70131024dd6916a5eb12f4661002768ea5b` |
| `observed-cef.log` (redacted) | `1d565d7724889504c3476030a2bf091988fc42d2650ffefe8c252e09c8d038f7` |

## Corrected profile and network fallback

The [second Windows candidate](cef-supply-chain-preflight.md#two-signed-windows-process-layouts-2026-12-28) includes a separately signed small host. The local build receipt in `candidate-d32a838da9586b96` has SHA-256 `0b7dcc0cd1bb3a82656b32b1b73a4cdcffb398201290358098bf6f1c8953befe`. The operator had explicit authorization for the public non-CA code-signing leaf with SHA-256 `F13CA6470687E06792B20EEBA7B152ABD186E5CD22B49E16689BC536BFA2F251`. Its private key had already been destroyed. Only CurrentUser Root was changed temporarily.

On `e2c6ec4e3`, run `run-dfd1785c9d284b3b` installed archive `88d985dc1077d7df5fa6e04a98e62294675cee1aaed7eb9668d4094ef3c5f7ae`. All twelve code and data checks found the intended network SID RX and user access. Direct mode reached the bootstrap at 257.11 ms, confirmed the requested preference in the running client at 399.06 ms and reported an HWND at 454.65 ms. The intended profile contained Default and the network preference. There was no adjacent browser state. These intervals cover a failed launch.

The first network launch requested sandbox type network. A later launch reported an unverified network mode. The live replacement used **none**, integrity RID 8192, no AppContainer and no restricted token. Eight of the ten recorded processes exited with `0xC0000135`. The client log identifies two GPU failures and a network restart. It does not assign the other exits to individual roles. An unknown child launch at 455.00 ms was rejected before the blank document. The fixture and six remaining modes were unrun. The Job had two members before cleanup and zero afterwards.

The installed version was rechecked and uninstalled, its temporary tree removed and all seven AppContainer snapshots restored. The CurrentUser root set returned to 74 entries with the same sorted fingerprint digest `0FC2368044EB8062072EC9E743C4AFE199D8E5E52E5A62FB013FB3FAE5C07042`. Neither QA leaf remained in Root, My or TrustedPublisher under CurrentUser or LocalMachine.

| File in this run | SHA-256 |
|---|---|
| `00-window/engine.json` | `2427be79551601ca8f946bd884fe36847c2410a8b86c45e676d8913c181472a9` |
| `00-window/cef.log` | `5e8edf101df37997d69ea36a722e3fa2a73dec97d751cd477a7fe78be0663912` |
| `package.json` | `076fd27c98c9ca599f918d72c4aaa3245402e5f9dd1559d65db45c4b0f13f5de` |
| `run.json` | `f6951fadd4776f25b2b9e7ee11c3f3d754f13168af7065c260818df23d5b26c0` |
| `container-before.json` and `container-after.json` | `404efad7384b00db34a6677fcf2c83eba632c428248a707ed2b09887d7d869d7` |
| Operator log `f13c-live-1.log` | `5d0c5867ef84270b80c3b1e27ffe0e86fac24f84aa6c316ae342fc953c596328` |

## Host-first attempt without a trust transition

The operator prepared the same eight signed images in host-first order on `abd497523`, run `run-cd67a2e75b1ad114`. The temporary module archive SHA-256 was `57b63d2b51677d4a041bbbe89f653fc30e67a73953928431b0e8490c8cdd666f`. The real installer activated and reopened the package. Windows required interactive confirmation before adding the leaf. After more than 30 minutes with the prompt still pending, the supervisor withdrew the import by terminating only the verified, waiting operator before starting unrelated Native UI cases. No trust transition or engine launch occurred. All seven modes are UNRUN.

The run failed as expected without the independent operator acknowledgement. The raw fields `trusted=false` and `restored=false` are preserved. Separate checks immediately before and after withdrawal and after uninstall verified 74 CurrentUser roots, the same original set digest above, and no QA leaf in either user's or machine's Root, My or TrustedPublisher stores. The seven container records were identical. Uninstall passed, the temporary directory was absent, and no QA host or CEF process remained.

| Local artifact | SHA-256 |
|---|---|
| `run.json` | `1393fedc982b8a2e3622e6f147aaf33c2dc6558699681e4a477898e4b91a125b` |
| `package.json` | `a892e9e8b393de38cc058ba9f4a1ab5fda478e31613e57e3d05ddef7d9aa56c0` |
| `withdrawn.log` | `928dcf593346383b9dbf4c8e984df7747a9fec8d53686289e7c51fbed8b32557` |
| Both container records | `5130fa3273da888f0118ba513494edc0e54ada4790a6581a1f19c8f0adb661ef` |

## Windows loader controls

The independent [control](../../qa-ui-auto-tests/native/browser-v2/windows/loader/control.cc) loads one fixed DLL as a regular import and starts a second copy of itself. It uses neither CEF nor certificate trust. Both processes run in an owned kill-on-close Job. Every row uses a fresh registered package SID and copies of the same two pinned files under the disposable runtime layout. The ordinary AppContainer requests no capabilities. LPAC requests only the [registryRead capability](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/sandbox/policy/win/sandbox_win.cc#L393-L395). Neither receives network capabilities.

Windows returned error 87 for the token LPAC query on this machine. The observer checks read access on in-memory descriptors with an identification-only token, following the [pinned package group controls](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/sandbox/win/src/app_container_unittest.cc#L393-L417). Everyone alone must fail and the actual package SID must succeed. LPAC must reject All Application Packages and accept All Restricted Application Packages. A conflicting or inconclusive result cannot pass. The child independently checks the package identity and group opt-out when its entry point runs.

The first matrix expected CreateProcess to reject a missing tree grant. Windows created the process and its loader returned a status instead (`loader-e877454a7885d4a6.json`, failed). With the directory grant retained, subtracting only the DLL grant returned access denied (`loader-c3e5e07c9d97eacf.json`, failed prediction). The revised GUI subsystem control avoids auxiliary console hosts. It requires the owner and child to report identical exit status, verifies the primary token's RX access against each actual descriptor and checks both file digests again after the Job is empty.

| Directory RX | EXE RX | DLL RX | AppContainer | LPAC |
|---|---|---|---|---|
| Yes | Yes | Yes | 0 | 0 |
| Yes | Yes | No | 0xC0000022 | 0xC0000022 |
| Yes | No | No | 0xC0000022 | 0xC0000022 |
| No | No | No | 0xC0000135 | 0xC0000135 |

All eight conditions passed on Windows build 26300. Each had the expected package identity and integrity RID 4096, zero remaining Job members, a removed test registration and folder, and a deleted private tree. The local receipt `qa-ui-auto-report/_local/bv2-cef-qa/loader-c48c71b58d4f1e31.json` has SHA-256 `c1d482d843ed56191b884ea68f6a1de1c500678056e8416d4273cf205ff8937b`. It binds both images and the probe sources. The experiment shows that an existing DLL can produce STATUS_DLL_NOT_FOUND when its directory is inaccessible. Establishing the cause of a CEF exit still requires evidence from that process. The primary token can also differ from a thread's startup identity.

From an x64 MSVC developer shell with the QA Python environment, use the local build directory and verify the fresh image hashes before running the control.

```powershell
$windows = 'qa-ui-auto-tests/native/browser-v2/windows'
$build = 'qa-ui-auto-report/_local/bv2-cef-qa/loader-build'
cmake -S "$windows/loader" -B $build -G Ninja -DCMAKE_BUILD_TYPE=Release -DCMAKE_CXX_COMPILER=cl
if ($LASTEXITCODE) { throw 'Loader configure failed' }
cmake --build $build --config Release
if ($LASTEXITCODE) { throw 'Loader build failed' }
$exe = (Get-FileHash "$build/taomni_loader_control.exe").Hash.ToLowerInvariant()
$dll = (Get-FileHash "$build/taomni_loader_marker.dll").Hash.ToLowerInvariant()
python "$windows/loader_check.py" $exe $dll
```

## Early child checks and thread observations

Before the additional checks, synthetic histories containing a retired unrestricted renderer, GPU or storage process could reach the fixture command after a replacement passed the live checks. The same happened with a missing timeline member or a PID change between heartbeat and release. The failing `history-negative.log` records both commands. Those were synthetic observations. No CEF process was started for these counterexamples.

The supervisor now compares every live PID and role, including the small host when present, against the Job history at the blank page, immediately before release and on the visible fixture. Missing or reused PIDs, an already exited live member and an unaccounted disappearance fail the run. Renderer, GPU and storage primary tokens must already be restricted and at most low integrity in the early sample. The live checks continue to require untrusted integrity for renderer and storage, at most low for GPU and independently verified LPAC and package identity for the network service. The host and direct controls retain separate principal PIDs.

The pinned [Chromium broker](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/sandbox/win/src/broker_services.cc#L284-L309) starts a suspended process before assigning a separate initial thread token. A primary-token access check alone cannot establish loader access. The new observer checks the pinned process, Job membership and exact image in the disposable runtime, then uses `PSS_CAPTURE_THREADS` with no context or memory capture. Only a single live thread with matching ownership is eligible. The observer requests query rights and evaluates the fixed runtime directory and code descriptors in memory. It does not assign a token, borrow the thread's identity, change permissions or infer access when the observation is unavailable. This diagnostic never authorizes release.

The first eight-process control (`loader-030fc1b24e25fb8a.json`) missed every child using the slower enumeration. With the existing limited-query handle (`loader-7619485204c5867b.json`) all eight thread observations returned access denied. Using a separate, revalidated query-only process handle yielded eight single-thread samples (`loader-61525ba99fbaf36f.json`). The final control explicitly checks that these inert children, which have no per-thread token, were sampled before exit. All eight passed with the same loader status matrix, zero remaining Job members and restored container state. The receipt `loader-a5ab9de05b4b4c61.json` has SHA-256 `1e13f6b37b36fe17059dec99b514502a41e8fd179573d41f57ac589702a13060`. All 80 local Windows tests passed. The QA leaf remained absent and all 74 CurrentUser roots matched the original set. The CEF child observations and launcher comparison remain outstanding.

## Small host and early loader failures

The first installer attempt `run-4d466646739e198e` stopped during compilation of an unfinished, unrelated Core change. It did not reach the trust request or start CEF. Its temporary tree was removed. The working files were isolated before the retry. A separate trust census found two new Windows AuthRoot entries, Hellenic Academic and Research Institutions RootCA 2015 and SSL.com TLS RSA Root CA 2022. Neither was an explicit user root. Omitting just those two from the comparison produced the original 74-entry digest. Both were retained.

With Core and probe at `f248fe2ce`, `candidate-d32a838da9586b96/run-f8bf5e59c86bdd3c` installed and reopened archive `c23079c7062af378862f9d6882b96eca01dabd0cb8d341cbb2ca1168a5dd9dc7` using the eight previously authorized images and the same F13C leaf. Windows confirmed the temporary user trust change. The signed small host reported a separate, verified browser child after 308.43 ms. The bootstrap arrived at 363.65 ms, the requested profile at 468.66 ms and an HWND at 501.76 ms. The supervisor rejected an unreviewed process launch at 534.87 ms, before a blank page, heartbeat or fixture release. The six following modes did not run. These timings describe a failed launch.

The first network request specified a sandbox. The next did not establish one. The live NetworkService ran with sandbox `none`, integrity RID 8192, no AppContainer and no restricted token. The expected profile contained Default and the network preference. No state was created beside the images. An absent persistent failure marker did not exclude a live fallback.

There were 18 timeline records for 16 distinct PIDs, two unmatched exit notices and three failed handle acquisitions. The records are incomplete. Twelve distinct children returned `0xC0000135`, including three GPU, three storage and two renderer processes, an unidentified utility and three without a confirmed role. All twelve had restricted primary tokens at RID 4096. Their primary token checks denied RX on the directory and the four checked code files. The nine identifiable children had no separate thread token when first sampled, one other sample was unavailable and two were already gone. The [broker](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/sandbox/win/src/broker_services.cc#L284-L309) can assign a different token after the initial Job notification. Neither the actual loader identity nor a missing DLL can be inferred from those primary-token samples.

The remaining three Job processes were terminated and zero survived. CurrentUser Root returned to all 76 pre-import entries with sorted fingerprint digest `D570A0C05C97EFC0A47FD60EF932FF97A114CFC259941651716B480D082788B2`. Both QA leaves were absent from Root, My and TrustedPublisher in both scopes. All seven AppContainer observations matched before and after. The active version was revalidated, uninstalled and its temporary tree removed. The receipt matches all 30 runner inputs at that revision.

| Local artifact | SHA-256 |
|---|---|
| `00-host-window/engine.json` | `0e260ffb4b93a3b3d73e29f6480d4d8a57587c01944d8e31d7142e58caa2cbcf` |
| `00-host-window/cef.log` | `4583c7e4822056d45a70b6b10449d14d25f3c80c9d2d35f51b27e44cfd83e44f` |
| `package.json` | `7af9b0cb8948a8f4a7b529f3c9460a4c4b8a7390f00b08e4d75a32e72e2aa9c1` |
| `run.json` | `eca8544c0d16b8304a0dd294b4acc4aca8b64c1fa7bbb469ece09b7377588329` |
| Both container records | `b8325da5374bbf9d6d34c632df95b9898eb1585d83ba89b243a0eb8c9e3bc347` |
| Operator log `_local/bv2-f13c-host-verified2.log` | `8032d5f0c1b534fa52bdcdc4778767c4d13e12fadd7b5c3ccd462f00f9c8174c` |

The observer now preserves the first sample and can make up to four additional query-only checks during the next 32 ms. Only a still-running, restricted, identified child of the owned Job is eligible. No directory, file, identity or process rights are changed. A later sole thread may differ from the initial thread. Sampling stops on ambiguity or failure. The release gate is unchanged. All 84 Windows checks and eight independent loader controls passed. Receipt `loader-9fd8918b46dde881.json` has SHA-256 `5b060de3971985b50618c326b548ff8b7dbebd51782817c81aadd9d0a666c3f6`. The controls have no broker and do not exercise delayed token assignment.

## Pre-registered network profile control

The expected network package was absent after the failed host launch. A separate `registered-deny` mode tests whether provisioning the profile ahead of the broker changes that outcome. Windows creates the new path-derived package with zero capabilities. The runner checks both the returned SID and the new, private directory before the process starts. It refuses a pre-existing profile, never deletes a competing registration on a failed creation and requires an empty Job before removal. The probe accepts this mode only on its own. It cannot send a fixture command even if the blank document passes all live and historical checks. Ordinary modes continue to exercise the browser's own profile creation.

The shared creation and cleanup path passed eight inert network-free loader controls, including readback before launch. Receipt `loader-a5731732d56320c6.json` has SHA-256 `85961cea11de49bd0b3ad18081794dd60db3232ac7dd49bb0fa6d70f74f64dcb`. All 89 local Windows Python tests passed. This diagnostic cannot establish production readiness.

The initial attempt on `66ec49024`, `run-c1387fffa818c9f6`, was withdrawn after 30 minutes without manual confirmation. It reached the active installation and never reached a trust transition, profile creation or engine start. The untrusted runner reports both `trusted=false` and `restored=false` because withdrawal also closed the operator channel. Independent comparisons before and after withdrawal and after uninstall verified the same 76-entry set, neither QA leaf in the six stores, an unchanged package SID census and removal of the temporary tree. The failed run receipt SHA-256 is `766e2314c57c81f3d6340081170f7dc6856b23f5b46685065295073c180dfe78`, package receipt `829baf51fe633f956176e21e3bbd8bb06a7368abe7cff3c5c036745122933d25` and separate withdrawal receipt `edc1fc11f909bcdefe30f3b41964c3d8026c9fc8ee1a9bfea04e072bb83ba55e`.

### Signed pre-registered run on Windows (2026-12-28)

With the same eight approved QA images on `66ec49024`, the operator confirmed the installation and removal of the F13C public certificate for `run-acacb7d32b85c379`. The isolated installer activated and reopened archive `2712f29153c5213e5935c97a5812a242885abc906190139a57a4b0d5a4a387fb`. Windows created the new empty profile before process launch. Both observed NetworkService processes used sandbox type `network`, the expected package SID, LPAC and low integrity (RID 4096). The first exited with `0x80000003`. Its replacement was still running when the supervisor stopped. This observation establishes early network isolation only. It does not show stable startup, successful routing or that pre-registration alone caused the change.

Nine other children exited with `0xC0000135`. They comprised three GPU, three storage, two renderer and one unclassified process. Later single-thread observations in both renderers and one storage process denied read and execute access on the runtime directory, bootstrap, chrome_elf, client and libcef. The samples cannot identify the failed import. The failure census lost a process during enumeration. The supervisor rejected an unreviewed launch at 399.61 ms before a blank page or any fixture command. **02B failed and G-CEF-01 remains blocked.**

Cleanup left zero Job members, removed the temporary AppContainer and restored its original registration and folder state. All 76 CurrentUser Root fingerprints matched the pre-import digest above. Both QA certificates were absent in all six checked stores. Windows returned to the untrusted state, the installed version passed revalidation and uninstall, and the temporary tree was absent. All 30 recorded runner files matched.

| Local artifact | SHA-256 |
|---|---|
| `00-registered-deny/engine.json` | `4a350d89d344b302f83c7fb974a80590ba0e384c868cc59fdbe8b325d56cc35b` |
| `00-registered-deny/cef.log` | `9c7ed4765948c536ecf5b553535a630e0b6e02985557ee6272a9ea231041a528` |
| `package.json` | `4cb8a6846012a5e9acf4524ee0185f655199877b1751224859ac645f162e5763` |
| `run.json` | `166ac9e7718ebec951c67f3ddd276a9a520c98ada656d546ef75eeb342ed64df` |
| Both container records | `2583a20527d2ad4e3b2c2c1d5095317712249b8c638fad32471dd4c45560eecc` |
| Operator log `_local/bv2-f13c-registered-deny2.log` | `59d6f17caebfe3893349102ca0136db7c62f76b1008f8da46f272ace551aca56` |

## Windows installation capability comparison (2026-12-29)

The [pinned Chromium launch policy](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/sandbox/policy/win/sandbox_win.cc#L393-L395) requests [lpacChromeInstallFiles](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/sandbox/policy/win/lpac_capability.h) and registryRead for its LPAC utility processes. Windows distinguishes a package SID from a named capability. In the signed run above the exact network package had access, yet the renderer and storage startup thread checks failed. To separate those observations, the new `loader_check.py --compare-install <control_sha256> <marker_sha256>` uses six disposable copies of a two-file inert program. Each copy uses the same protected staging layout as the engine. It never starts CEF or changes trust.

Each row used a separate AppContainer and one kill-on-close Job. Both LPAC variants request registryRead. Only the second requests the named installation capability. Neither requests networking. The observer checks actual package membership, LPAC group behavior, effective installation access, the directory and file descriptors, load status, the startup thread and both process exits. Two additional AccessCheck observations use identification-only copies of the launcher's token at medium and low integrity. Neither copy is assigned to a thread or process. The low reader is a controlled comparison and does not reproduce the full Chromium token.

| User RX plus additional grant | Medium reader RX | Low reader RX | LPAC without installation capability | LPAC with installation capability |
|---|---|---|---|---|
| None | yes | yes | `0xC0000135` | `0xC0000135` |
| Exact AppContainer package SID | yes | no | loaded marker | loaded marker |
| lpacChromeInstallFiles | yes | yes | `0xC0000135` | loaded marker |

The reader results agreed for all three objects in each row. Changing only the type of grant in the comparison distinguished the low reader from the package loader. The missing dependency returned the same status as the signed child failures. These observations do not identify a particular failed CEF import, explain the network service breakpoint or establish a first frame.

The six comparisons and the original eight controls all passed. All 14 Jobs drained, the profiles and temporary trees were removed, and the two image hashes and 14 recorded source hashes were rechecked. 92 local Windows Python tests passed. Receipts are under `qa-ui-auto-report/_local/bv2-cef-qa/`. The source named `CMakeLists.txt` in both loader receipts is `loader/CMakeLists.txt`.

| Artifact | SHA-256 |
|---|---|
| `taomni_loader_control.exe` | `12cd20aacf9ed9e5b26a02d9f333a6f8247a818a4a7b822291746011d6395385` |
| `taomni_loader_marker.dll` | `713b7df39acc475c5e4bcc22d91323560bb1adef601e2da60e637a1ca2698f19` |
| Six-row `loader-1e7943727e7a1fc0.json` | `709625361e31aa7e5e5d05a4c3b09e5a667efd47f067dcbb811283c60260dedc` |
| Eight-row `loader-9dbcebe37d3c5b95.json` | `647668c42231497542be75c3695e6998d69a45ca766d96b3c7bbe90e6a4acbda` |

The named capability is shared across eligible processes. Using it on a real candidate would allow additional same-user holders of that capability to read and execute public runtime files. The inert experiment changes neither the signed launcher's ACL selection nor the data, profile, cache or installed version permissions. A signed comparison needs a separate scope decision. The previous signing leaf expired at 05:15:33 on 29 December in Shanghai. Any new leaf requires independent approval and manual trust confirmation.

### Single installation copy (2026-12-29)

The operator approved read and execute permission for lpacChromeInstallFiles on the public files of one temporary QA copy. The new `install-window` mode runs alone. Its separate external trust acknowledgement is `READY-INSTALL <pin>`, after `CHECK-INSTALL-TRUST <pin>`. The operator must separately approve the exact public certificate. The standard trust signal, mixing modes and launching a second copy do not qualify.

The supervisor pins the names of all 237 public files, verifies the signed tree and Windows trust before changing its ACL and rechecks the inherited masks on every file. The temporary tree contains the public code, CEF resources and license notices. Mutable state stays in the sibling disposable profile. NetworkService must have the expected package SID, LPAC, low integrity and the actual installation capability in the Job history and the three live samples. The heartbeat and blank-page checks still precede any load command. Diagnostic service names from a fixed list identify additional refused process types. Every unreviewed role stops the run.

The signed QA build `candidate-e6411cc1d96e4352` has build receipt SHA-256 `8896c5021509dffb82cf0a5635874116bf1494762dc8a77496d63a943304de3e`. The 39 build source digests, complete public inventory, eight pinned QA signatures and Microsoft image were checked. The profile CTest, 99 Windows Python tests, both signature refusal controls and the repeated six- and eight-row independent loader checks passed. An actual signed run is still required.

### Signed installation copy on Windows (2026-12-29)

The operator separately confirmed the two Windows prompts for the eight images of candidate `e6411cc1d96e4352` and certificate SHA-256 `9CF7008C068BCAEA57896E9F64EB113449B59264335D386491D559D692646E79`. Only the current user's Root store was used. The runner at `0c4e1c249` installed and reopened the 196,031,208-byte QA archive `8fcdd0e763094f3c99e93551bb6a2033063181b26b771ad2a8e61d7a52663daf`. The single `install-window` observation was made under `candidate-e6411cc1d96e4352/run-f3886ed4c002b826`.

All 237 file checks passed. Both control readers and the sampled GPU, storage and additional utility startup threads could read and execute the directory and all four checked images. The two renderer observations did not capture a thread token. No observed child exited with `0xC0000135` before the stop. The signed run changed both build and access inputs and had a limited observation interval. It cannot establish that all loader failures are resolved.

The three observed NetworkService PIDs all had the expected package SID, LPAC, integrity RID 4096, network sandbox and effective installation capability. Two returned `0x80000003` and the CEF log records two network service restarts. The third was still present at teardown. A separate short-lived PID returned zero before classification. The client reported `launch other-utility` at 413.11 ms. Its observed utility service name was outside the diagnostic list. The supervisor rejected it and never reached the blank page, heartbeat or fixture command. The live failure census lost a process during enumeration. **02B failed.** Neither a Chromium fault location nor a stable role inventory is established.

The Job went from seven members to zero. The disposable AppContainer was removed, both registration observations matched, and the original set of 76 user roots was restored with digest `D570A0C05C97EFC0A47FD60EF932FF97A114CFC259941651716B480D082788B2`. No QA leaf remained in Root, My or TrustedPublisher for the current user or local machine. Windows rejected the original leaf again. The isolated Core installer and uninstaller each passed their exact fixture. The temporary directory was gone and all 33 runner file digests matched. The single-copy permission and trust approval have been consumed.

| Local artifact | SHA-256 |
|---|---|
| `run.json` | `3f103cd490fe79c5806ddaa07f018f9c4008500bc1d0b3f61b8545e5bbc6d100` |
| `package.json` | `304eb2deae5a16fa302a73be1da504a5e10af38ded88dcdd8fa948ead432d350` |
| `00-install-window/engine.json` | `129fc0e2d3e54b203f83e4db0c596a1e7572963bf7f91c45c93b3d2ca5d88e81` |
| `00-install-window/cef.log` | `515f2026eb7dd05d379563b40b1c28ae7d24748c64c2ac02a977e8cf9df7ba38` |
| Both AppContainer observations | `9252f8e473fbb93b7c51364315aa6be0c2475d27daf08f9e133b5fa1e5bf03b0` |
| `_local/bv2-9cf7-install-window.log` | `cec412838f125fb89f6b3093be3310b4027501b3eff10a809f0ff53a8c8f2774` |

## Preserving failed launch evidence on Windows (2026-12-29)

The failure at 413.13 ms in `run-f3886ed4c002b826` lost the whole census when one of seven members exited. The first sample of PID 27980 reached the observer at 439.32 ms and the primary token was available at 450.90 ms. It had already exited by the time the reader attempted classification. The later PID 38988 had a service sandbox and an unrecognized utility name. There is no evidence these PIDs had the same role. Two NetworkService processes returned `0x80000003`. The exit code alone does not establish which check failed.

The Job reader now tries to classify a live process immediately after the primary token, before reading file permissions. On failure the supervisor pins each member separately for a bounded role snapshot, recording an exit code or sanitized error if needed. The complete live census still requires a stable Job. It verifies membership and liveness before inspecting each image, checks liveness again after the sample and fails on any missing member. The diagnostic rows never authorize content.

The pinned Chromium [network service implementation](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/content/browser/network_service_instance_impl.cc#L933-L950) runs its certificate verifier factory in process. A matching string in the binary cannot identify an observed launch. The [content service registry](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/content/utility/services.cc#L398-L465) and [Chrome services](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/chrome/utility/services.cc) informed a closed set of 26 denied utility names. The compiled client emits only 25 fixed diagnostic labels, including one shared proxy label. Any further name maps to the generic denied label. All are refused even with a restricted token or a clean exit.

MSVC built the unsigned QA client and the independent host passed its import check. Both CTest controls and 104 Windows Python checks passed. The short-lived inert process was observed in its own Job and exited with code 23. Rechecked 15 source digests per loader receipt, including the new service vocabulary, and all 28 process rows. No CEF package, certificate or trust change was involved.

| Inert control | Windows result | Receipt SHA-256 |
|---|---|---|
| `loader-ed0752a6c317d142.json` | 8/8 expected | `8bea2ec54b0f1598b8ae952262c4901d6bea61f3a603520e2d7e1e78ea429a69` |
| `loader-aac9672ec44266ba.json` | 6/6 expected | `5d567cd5ae8836905de24128234e6f24fb673c6b6e964ae0540f41bb6c86817d` |

The additional labels have no effect on historical receipts. A new signed launch requires independent approval. The identity of the utility, the NetworkService fault location and the complete launch remain unresolved. 02B and G-CEF-01 remain blocked.

## Network startup markers on Windows (2026-12-29)

Chromium 158 names its utility thread after creating the main task executor in [UtilityMain](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/content/utility/utility_main.cc#L227-L281). For NetworkService that name is `network.CrUtilityMain`. The Windows implementation [uses SetThreadDescription](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/base/threading/platform_thread_win.cc#L267-L278) without needing a debugger. On the sandboxed network path [LowerToken precedes ChildProcess](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/content/utility/utility_main.cc#L492-L518). The [child IO thread](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/content/child/child_process.cc#L50-L54) has a separate fixed name. An observed match helps locate startup progress. A missing sample cannot establish that a stage never ran.

The supervisor samples only a recognized NetworkService with network sandbox, expected container SID, LPAC and integrity RID at most 4096. It rechecks image and Job membership on both process handles and verifies each opened thread's owner. Up to 11 samples start within 200 ms of first observation. Each reads at most 32 names and keeps only the two match flags, counts, sampling state and timing. Thread enumeration uses the existing Windows process snapshot API with thread IDs only. No debugger, memory dump, injected handle or access to process data directories is required. The diagnostic result cannot participate in content release or substitute for a live token check.

The first inert test incorrectly required a zero HRESULT when setting its own thread names. Windows returned the successful value `0x10000000`. After correcting the test to reject negative HRESULTs, 110 Python checks passed and the real Job control passed three additional times. The child set both markers plus a third unreviewed name, then exited normally. The parent observed both flags and retained none of the names. These controls use a separate inert process. There has been no signed run with these markers at this checkpoint.

The original eight loader rows and the six installation rows matched their expected outcomes. Verified 16 source digests per receipt and 28 process rows. `loader-47ca7cb8c3c53a74.json` SHA-256 `b0bf91b5a8f4121a71fa9f0012a46a6f82ebca2380073609b6866ee037b73f2a`. `loader-761b1799ee001495.json` SHA-256 `62a5bb3903eeeddc39fca3196b2bb5c4d0edd11ad9a52d034744f3bf2bde38c1`. 02B and G-CEF-01 remain blocked.

### Offline candidate with startup markers (2026-12-29)

Built `candidate-fd4d5d63fc5055d8` from the local Windows x64 distribution after adding the 26 utility labels and the two bounded NetworkService startup observations. The two CTest checks passed. The candidate retained Microsoft's signature on `d3dcompiler_47.dll`. The other eight images matched the QA code-signing leaf. Windows rejected the wrong identity and a damaged image on disposable copies. The signing key was destroyed. The leaf remained untrusted.

After integration at `aa7cabd64`, rechecked the build receipt SHA-256 `aeaf7d90bd3b095618ca7f639a449f93b474ea84f933d82b0536089b2652fdc4`, all 237 payload files, the eight-image signing inventory and all 44 source digests. The recorded QA certificate SHA-256 is `797583EDFF1191B984E00543A060578A521C2DA1C62E8784C9B8ED139E3419D5`. This is build evidence only. There was no trust transition, installation-copy permission change, signed launch, service observation or fixture release for this candidate. Live trust-dependent runs are on hold. The previous launch failure and the 02B and G-CEF-01 blocks remain in effect.

### Windows Job lifetime controls (2026-12-29)

The isolated controller now waits for both an empty Windows Job and the original owner's process handle to signal. In all three forced stops in `bv2-job-life2.log`, Windows had already removed the last process from the Job while the inner controller still observed no exit code. The independent observer later received 92 from the same process object. Two focused tests also reproduced the premature return. The new check uses the original deadline. An unstarted Job still needs only an empty census.

The first attempt used the console interpreter, which created an extra `conhost.exe` per process. The exact roster check rejected it. All helpers exited and the twelve empty scratch directories were removed. The final control uses the GUI interpreter in isolated mode with no window. It verifies membership and image on pinned process handles, holds an outer Job open until the exit assertions finish, and runs a fourth copy of the same interpreter in a separate Job. No signed candidate, network access, installation permissions or trust change is involved.

| Transition | Supervisor, owner, leaf exit codes | Milliseconds from release to all exits |
|---|---|---|
| Orderly close | 0, 0, 0 | 69, 94, 93 |
| Stop the owned Job | 0, 92, 92 | 44, 38, 41 |
| Lose owner while the leaf is still live | 0, 71, 92 | 33, 42, 46 |
| Lose supervisor without running its cleanup | 73, 0, 0 | 18, 9, 7 |

All 12 rosters emptied before the observer's fallback cleanup. The independent process survived each transition, failed the cross-Job membership check and exited normally on its own signal. With supervisor loss the owner and leaf did not receive an orderly-exit signal. Their observed zero codes alone would be misleading. These times measure inert helper shutdown only.

Run `python -m unittest discover -s qa-ui-auto-tests/native/browser-v2/lifecycle -p test_job_lifetime.py` in the Windows QA environment. The original 110 controller tests and the three lifetime tests passed. Local JSON receipt `bv2-job-life4.json` SHA-256 `21b7bf4ef18f8a517125bc80f82a9224f53c0fef690e968ff4170951838d0685` includes the five input digests and four process identities per run. Rechecked all 48 identities and cleanup. Against the historical candidate above, only `win_process.py` differs among its 44 recorded inputs. The old receipt is unchanged. Capture the new controller identity in future engine evidence. A real sandboxed host and CEF descendant tree still have to satisfy G-CEF-01.

### Comparing historical builds with current controllers (2026-12-29)

The stored `build.json` includes hashes of the build inputs and the Python controller at compilation time. The controller can change between compilation and a later run. Compare the receipt with local sources before preparing a launch. This offline command only reads the pinned receipt and source files.

```powershell
$windows = 'qa-ui-auto-tests/native/browser-v2/windows'
python "$windows/source_evidence.py" $candidate $receiptSha256
```

A different builder, signing implementation, CMake file, C++ source or header blocks reuse of the candidate. The report lists added, removed and changed Python controller files separately. Review the differences and retain the resulting `controllerSha256` independently. This digest binds the original `buildReceiptSha256`, the full `runner` map and the current two repository `verifiers` imported from outside the prototype. Historical builds did not record those two verifiers. The digest uses SHA-256 over sorted compact ASCII JSON of these three fields.

The probe compares the reviewed digest before installation, before requesting the trust transition, before each engine run and immediately before starting its Job observation. A final comparison follows restoration and uninstall, including failed runs. An input mismatch fails the run without suppressing a separate launch or cleanup error. `run.json` includes the file hashes, changes and final `sourcesRechecked` status. Each `engine.json` carries both digests alongside the archive hash. These are point-in-time source observations. They cannot establish the integrity of the Python interpreter or prove a Windows signature, trust transition or sandbox state.

At the initial source comparison checkpoint candidate `fd4d5d63fc5055d8` retained the original receipt digest above. All 11 build inputs matched. Of the 33 historical Python controller and test files, `engine.py`, `probe.py`, `test_probe.py` and `win_process.py` changed. `source_evidence.py` and `test_source_evidence.py` were added. The resulting 38 runner files and two verifiers gave controller SHA-256 `04279f5662b2d8334979632a984518db3e0fb38195bf58195c08d58741bb9617`. Recompute this value after any source change. All 23 offline source, probe and candidate tests passed with simulated platform calls. No signed launch occurred. The prior failure, pause and G-CEF-01 block remain in effect.

### Preserving failed controller phases (2026-12-29)

Previously, access, runtime verification and profile seed failures could precede creation of `engine.json`. A later snapshot or log read could also hide the initial error. Eight synthetic regressions reproduced missing reports, lost errors and missing phases. The supervisor now opens the observation scope before access setup and atomically publishes the final JSON from `engine.partial`. A partial file is never a completed observation.

`phase` identifies the controller operation in progress. A failure in `launch` is distinct from a rejection after process creation. The existing protocol states are `starting` before the blank page checks finish, `checking` through the pre-release heartbeat and census, `loading` after the fixture command, and `closing` after the close command. Cleanup and post-run verification have separate phases. Only a completed sequence can report success. The original `error` is retained alongside an ordered `failures` list for secondary snapshot, Job stop, profile observation or log failures. System errors use their category and available Windows error number. A receipt write failure preserves the primary exception for the caller.

Rechecked the three historical JSON digests from the [signed installation copy](#signed-installation-copy-on-windows-2026-12-29). All three name the same archive. The run and engine failed. The package record confirms removal and cleanup. The engine receipt contains no controller phase or network startup samples. The last event remains `launch other-utility` at 413.11 ms. Neither that label nor the two `0x80000003` exits identifies a service or Chromium failure location.

All 73 selected offline tests passed, including 11 failure receipt tests. The same rejected utility was exercised across all four protocol states using mock pipes and Jobs. No real CEF, permission, signing or trust operation was performed. For candidate `fd4d5d63fc5055d8` the original 11 build inputs still match. With the added receipt code and tests the local controller digest was `63d85b390891d3bc5e8e61686fc4671171844bddcd8e5f1f1ba04c92610fbb23` over the original receipt, 40 runner entries and two verifiers. This supersedes the earlier controller digest for these sources only. No new launch is approved or implied.

## Repeating the control safely

Run the Python 3.11+ tests from the repository root with the QA environment, Pillow with Win32 window capture, psutil and cryptography available. The Windows runner requires x64 MSVC, an offline Cargo cache and PowerShell 7.4+. Use the [offline build and installation procedure](cef-supply-chain-preflight.md) to obtain a new isolated QA build and independently retained receipt digest. Keep the QA certificate, temporary profiles, binaries and runtime observations outside version control.

```powershell
$windows = 'qa-ui-auto-tests/native/browser-v2/windows'
python -m unittest discover -s $windows -p 'test_*.py'
python "$windows/probe.py" --external-trust --controller-sha256 $controllerSha256 $candidate $receiptSha256 window stop deny
```

This live command requires a separately authorized, isolated test environment with an external trust operator. Review and retain the [separate controller digest](#comparing-historical-builds-with-current-controllers-2026-12-29) as `$controllerSha256`. The operator must agree on the exact image identity and pin before the exercise. No authorization for subsequent images can be inferred from earlier local receipts.

1. The runner verifies the initial untrusted Authenticode status and certificate pin, signs the module, runs the actual isolated Core installer, checks the active pointer and materializes an exclusive tree for each mode. No CEF process has started at this point.
2. At `CHECK-TRUST <pin>` the independent operator provides `READY <pin>` on stdin only after establishing the approved Windows trust condition. Every tree has to pass a new inventory and Windows signature check. A signal cannot substitute for WinVerifyTrust. The repository contains no code to import, remove or suppress a platform trust prompt.
3. The `window` mode requires visible fixture pixels, JS and load receipts, the actual token checks on both documents, a normal close and an empty Job. The `stop` mode forces the Job to end after the fixture becomes visible. The `deny` mode withholds the load command and ends the Job on the blank document. Synthetic controls cover bad or missing bootstrap, early fixture release, missing shutdown, inaccurate role or SID, unexpected utilities, incomplete restoration and simultaneous launch and cleanup failure. Only actual runs establish native behavior.
4. At `CHECK-RESTORATION <pin>` the operator independently restores and verifies the prior trust state, even on failure, then supplies `RESTORED <pin>`. The runner verifies the original untrusted status and intact signed version, uninstalls, checks code removal and retained data, and removes the private tree. Report any missing operator acknowledgement as failure. The operator is responsible for restoration on controller failure as well.
5. Check `run.json`, `package.json`, the mode-specific `engine.json` files, the two Cargo logs, and each captured window image. Keep failed observations. The 68 Windows Python checks passed locally, including a short-lived child returning 23, readback of permissions, early token evidence, LPAC classification and loader matrix refusal rules. The live tests above used their own recorded script revisions. A new live observation with the requested network sandbox, matching SID, fixture and clean shutdown is still required.

These controls do not prove a signed small host, workbench embedding, system input, real proxy routing, storage isolation, full lifecycle or a performance budget. The G-CEF-01 decision remains open.
