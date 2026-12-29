# Windows CEF historical installation review

[TASK-02A](../../../../docs-feature/tao-browser-v2/implementation.md#task-02a) separates an isolated QA installation, failed runtime copies, failed upgrades and recovery. The [published Windows preflight record](../../../../docs-feature/tao-browser-v2/cef-supply-chain-preflight.md) identifies the archived attempts. This review reads one attempt at a time. The [engine lifecycle review](lifecycle-review.md) covers separate launch attempts.

## Use

In the Windows QA Python environment, specify an existing `candidate-<id>/install-<id>`, `faults-<id>` or `updates-<id>` directory. Keep redirected output outside the candidate.

```powershell
python -B review_installation.py $attempt
python -B -m unittest test_review_installation test_review_lifecycle
```

The reviewer has no build, signing, installation, launch or cleanup operation. It reads the build receipt in the parent and only fixed receipt and log names in the selected directory. Registry entries in [installation_history.py](installation_history.py) contain the historical names, expected controls, independent document pins and reference source hashes. Do not fill a missing pin with a digest read from the same attempt.

| Status | Meaning | Exit |
| --- | --- | --- |
| `CONSISTENT` | The documented scope matches its independent pins and available observations. Consult the limitations for facts the archive cannot establish. | 0 |
| `FAILED` | The original matrix explicitly reported failure. | 1 |
| `INCOMPLETE` | The attempt was interrupted, lacks an independent pin, is unknown or has inconsistent evidence. Readable sibling evidence is retained. | 1 |

These results are local archival checks. They cannot authorize another run, establish a production install or decide G-CEF-01.

## What is checked

- Compare the recorded payload with the pinned CEF version, minimal distribution, expected image roles, resources and original notice hashes. The ordered control list belongs to an individual attempt. One supervised candidate ran both the seven- and nine-control update fixtures.
- Bind the base archive digest to the activation marker and package identity. Verify the public outer signature on each archived signature packet and its versioned metadata comment using the disposable public key. The original ZIP bytes are unavailable, so their detached signatures cannot be checked again. These signatures confer no platform or release trust.
- Require exact Rust fixture names, one successful test each, and the expected number, order, targets and reasons of update markers. The generic installer rejected the missing entry, linked member and outer digest. The recorded CEF-specific preflight checked the inner identity, machine types, host presence when applicable, and space before staging.
- Recompute runtime-copy space from the inventory. Upgrade space includes two runtime trees, the canonical metadata, checksum list, clean ZIP and retained sidecar. Check the one-byte deficit against that computed total. The clean archive must be the same one used for the space refusal and successful rollback marker.
- Keep reopen, code removal and cleanup as separate observations. Two older package receipts have no phase or temporary name. The uninstall log names only the version. The preflight document did not publish hashes of the individual install and uninstall logs. The report records their current hashes and checks their contents, with those limits retained.

## Local review on 2026-12-29

The 29 distinct JSON and log files had identical SHA-256 values before and after review. The two materialization matrices recorded 16 refusals. The three completed update matrices recorded 23 refusals. One of those three has only partial independent provenance.

| Attempt | Recorded controls | Cross-check |
| --- | --- | --- |
| `install-a98261e9d696ba1d` | Standalone installation | Consistent with the original package format |
| `faults-cb99446778b1048a` | 7 copy refusals | Consistent, quota 445,755,437 bytes |
| `updates-d2f76e54fffe9e1a` | None established | Incomplete, interrupted installation with no success receipt |
| `updates-157199ca923cc099` | 7 update refusals | Consistent, required 1,106,610,806 bytes |
| `faults-08304d822e51d51f` | 9 copy refusals | Consistent, quota 445,930,373 bytes |
| `updates-0dce3ce91aa24972` | 7 update refusals | Incomplete, no published package or update log digest, no extra host controls |
| `updates-1aa11e4095d49efb` | 9 update refusals | Consistent, required 1,107,050,276 bytes |

## What remains unverified

The recorded copy runners match the repository versions at `12438f50f` and `e2c6ec4e3`. The two update runners and their two Rust fixture files match the corresponding blobs at `d92e16dd9` and `e2c6ec4e3`. The eight source comparisons identify the matching checks in those files. They do not identify the complete source tree used by an earlier run.

The copy runner checked the old pointer bytes, both trees, the absence of the failed destination and partial siblings, then retried. The captured rows contain three boolean assertions and the rejection reason. The upgrade fixture checked pointer bytes and the version set after each refusal and reopened the original after rollback. Its log contains markers rather than the bytes it compared. The disposable roots, version trees, original pointer, ZIPs and retained-data sentinel are gone. Their preservation cannot be independently remeasured from these files.

For a future authorized run, retain per-control before and after hashes of the active pointer and version inventory, staged-target and partial-directory counts, the same-name retry result, and the final retained-data digest. Bind each to the candidate, archive, control, source and attempt. Keep private paths out of the receipt. This review did not change those producing fixtures or run them again.
