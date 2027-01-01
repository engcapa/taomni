# Windows CEF archive review

This is an offline companion to [G-CEF-01](../../../../docs-feature/tao-browser-v2/g-cef-01-review.md) and [the Windows observations](../../../../docs-feature/tao-browser-v2/cef-windows-observations.md). It issues no launch authorization and makes no gate decision.

## Review one attempt

In this directory, use the Windows QA Python environment with Pillow. Supply an existing local `candidate-<16 hex>/run-<16 hex>` directory. Keep output outside the archived candidate.

```powershell
python -B review_lifecycle.py $runDirectory
python -B review_lifecycle.py $runDirectory --receipt-sha256 $reviewedBuild --controller-sha256 $reviewedController
```

The first command is diagnostic. The second requires independently reviewed pins for the original build receipt and its controller at the time of the run. The reader uses the archived runner and verifier maps. Do not substitute the current checkout for a missing historical map. The report lists the hashes of the files read and keeps separate records for each planned slot.

| Result | Interpretation | Exit |
| --- | --- | --- |
| `FAILED` | The run or an engine reported failure. Inspect the first error, further failures, refused launches and cleanup independently. | 1 |
| `INCOMPLETE` | A pin, receipt, mode, data field or cross-check is missing or inconsistent. No complete success can be established. | 1 |
| `CONSISTENT` | The recorded success agrees with the supplied pins and the checks for the modes in this one attempt. | 0 |

A consistent deny-only attempt still supplies zero normal closes. Review the planned modes and observed milestones before using a report. Do not combine separate attempts to claim repeated transitions or a comparison of both layouts. A missing engine receipt supplies no execution evidence.

## Checks and limits

- The reader checks package identity, reopen, removal, cleanup and reported platform restoration independently. A finalized package alone cannot establish any of those outcomes.
- Normal close requires the blank gate, fresh release and fixture censuses, matched heartbeats, both load signals, the fixture image, ordered shutdown and zero exit. A small host also needs a separate browser identity and child exit. Forced stop, denial before release and host crash have distinct terminal evidence.
- The controller uses one 25-second budget from Job observation through final post-exit verification and log collection. Each heartbeat has a separate 3-second deadline. Both limits are exclusive at the recorded 0.01 ms precision. Cleanup still runs after timeout. A completed command write that returns too late is retained as `lateCommand`, and the run fails. A successful engine receipt needs `controlElapsedMs` covering its events and Job history.
- Job history, process ancestry, sandbox tokens, code access, profile cleanup and residual PIDs are checked against the stored records. Different mode slots need independent runtime identities. A final Job timeline cannot reconstruct every live observation at release time.
- Network samples stay grouped by service instance. Missing samples give no information about thread startup. A marker alone cannot establish a working sandbox. Optional diagnostics cannot turn a rejection into a success.
- This reader never accesses a live Job, trust store, installer, executable, ACL or network. Stored evidence does not independently attest platform trust, signature verification, or the time and authorship of a receipt. Keep the original evidence for review.

## Local historical review on 2026-12-29

The 12 available attempt directories contained 30 run, package and engine JSON files. Their hashes were unchanged after review. Eleven attempts reported failure. One directory lacked a run receipt. The 11 plans specified 41 slots, with 8 failed engine receipts and 33 slots lacking engine receipts. The historical attempts predate the independent controller pin and recorded engine phase. No phase or source map was backfilled.

| Evidence | Recorded result |
| --- | --- |
| Four early direct attempts | Bootstrap exit, unexpected client event, missing utility sandbox and an aborted load. |
| One pre-registered denial control | An unreviewed child stopped the control before its intended terminal event. |
| Separate direct-first and host-first plans | Each stopped in its first slot. Both recorded an unverified network launch and a refused child. |
| One installation-copy comparison | The client reported `launch other-utility`. Two network instances recorded `0x80000003`. The older receipt has no service-specific or network-thread markers to diagnose them further. |

All eight engine receipts recorded zero remaining Job members after cleanup. Six recorded live members before cleanup. None recorded fixture release or a normal lifecycle. The other three failed plans have no engine receipts. The newly prepared candidate has no run in this set. The Windows gate remains blocked.
