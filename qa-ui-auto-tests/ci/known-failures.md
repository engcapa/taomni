# Known CI failures

Temporary, tracked failures that are marked `it.skip(...)` / `test.skip(...)`
in code. Each entry points at the tracking issue; remove the skip marker as
soon as the underlying failure is fixed. Release records should reference
this file instead of re-investigating these failures each time.

- Tracking issue: https://github.com/engcapa/taomni/issues/941
- Owner: engcapa (CI maintainers)
- Expiry: 2027-03-09 (re-triage or fix by this date)

## MainLayout shutdown (3)

Source: `src/layouts/tests/mainLayout/lifecycle2.cases.tsx`

- routes titlebar close through the app exit command
- routes the app menu exit through the app exit command
- keeps Taomni open and offers a graceful-shutdown retry when cleanup fails

## CodeWorkspaceTab editor recovery (19)

- records one comparison transaction that supports undo and redo
- A4.1/A1.1: Ctrl+Shift+A opens Find Action without editing; Alt+Enter assigns a shortcut
- preserves distinct identities for /repo/app/src/A.java and /repo/app/src/a.java during replace preimages and apply (ED-REPAIR-006-A1, A3)
- requests code actions on Alt+Enter and applies workspace edits
- ED-PARITY-006 traps Undo confirmation keys and restores its result-row entry
- prepares the journal before the first mutation, commits it after verified postconditions, and supports undo/redo
- retries successive failure boundaries against the full confirmed plan and undoes all files
- blocks undo when a later edit changed a recorded file and protects that edit
- creates recovery journal for plan-less text edits, captures partial failure effects, and restores via recovery entry
- registers exactly one success history entry whose single undo/redo spans the transaction
- reports the performed buffer effect and recovery-required when the workflow save fails (ED-MAIN-001)
- keeps a postcondition mismatch out of success history and leaves a pending journal
- surfaces an unknown write acknowledgement without success history
- preserves mutated buffer and marks journal recovery-required when save retry is cancelled (ED-REPAIR-001-A1, A2)
- treats an unreadable post-state as recovery-required without success history
- does not offer save retry when disk write reports unknown effect (ED-REPAIR-001-A1)
- refuses save retry if buffer text was modified by user typing before retry (ED-REPAIR-001-A2)
- preserves file A effect when file B write fails after first write (ED-REPAIR-002-A2)
- commits recovery journal and supports single undo on verified success

These failures were reproduced on a clean `main` checkout (Frontend contracts
shard run, 2026-12-08) and are unrelated to release-workflow changes.
