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

## Repeating the control safely

Run the Python 3.11+ tests from the repository root with the QA environment, Pillow with Win32 window capture, psutil and cryptography available. The Windows runner requires x64 MSVC, an offline Cargo cache and PowerShell 7.4+. Use the [offline build and installation procedure](cef-supply-chain-preflight.md) to obtain a new isolated QA build and independently retained receipt digest. Keep the QA certificate, temporary profiles, binaries and runtime observations outside version control.

```powershell
$windows = 'qa-ui-auto-tests/native/browser-v2/windows'
python -m unittest discover -s $windows -p 'test_*.py'
python "$windows/probe.py" --external-trust $candidate $receiptSha256 window stop deny
```

This live command requires a separately authorized, isolated test environment with an external trust operator. The operator must agree on the exact image identity and pin before the exercise. No authorization for subsequent images can be inferred from earlier local receipts.

1. The runner verifies the initial untrusted Authenticode status and certificate pin, signs the module, runs the actual isolated Core installer, checks the active pointer and materializes an exclusive tree for each mode. No CEF process has started at this point.
2. At `CHECK-TRUST <pin>` the independent operator provides `READY <pin>` on stdin only after establishing the approved Windows trust condition. Every tree has to pass a new inventory and Windows signature check. A signal cannot substitute for WinVerifyTrust. The repository contains no code to import, remove or suppress a platform trust prompt.
3. The `window` mode requires visible fixture pixels, JS and load receipts, the actual token checks on both documents, a normal close and an empty Job. The `stop` mode forces the Job to end after the fixture becomes visible. The `deny` mode withholds the load command and ends the Job on the blank document. Synthetic controls cover bad or missing bootstrap, early fixture release, missing shutdown, inaccurate role or SID, unexpected utilities, incomplete restoration and simultaneous launch and cleanup failure. Only actual runs establish native behavior.
4. At `CHECK-RESTORATION <pin>` the operator independently restores and verifies the prior trust state, even on failure, then supplies `RESTORED <pin>`. The runner verifies the original untrusted status and intact signed version, uninstalls, checks code removal and retained data, and removes the private tree. Report any missing operator acknowledgement as failure. The operator is responsible for restoration on controller failure as well.
5. Check `run.json`, `package.json`, the mode-specific `engine.json` files, the two Cargo logs, and each captured window image. Keep failed observations. The 31 Windows Python checks passed locally with the updated supervisor. The live tests above used their own recorded script revisions. A new live observation with the requested network sandbox, matching SID, fixture and clean shutdown is still required.

These controls do not prove a signed small host, workbench embedding, system input, real proxy routing, storage isolation, full lifecycle or a performance budget. The G-CEF-01 decision remains open.
