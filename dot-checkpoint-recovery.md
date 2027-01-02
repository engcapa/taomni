# Dot Agent Platform development recovery — CP-003
Status: WIP, not a release or external acceptance.
Updated 2027-01-02 09:50 UTC.

Repository: engcapa/taomni
Integration target: feat/agent-platform-design
Latest verified target: 7ebeb3a689d82dc6c72b33917acc612c366af1a3 (local dae411391fec9f6705ea06c96269bae41a19ca50, both reviewed Core regression fixtures)
Original feature: d0aadb0f684e1afa95b2057480a8dba4cc6815c8
Merged main: a15826db96912f94ede35b993971f17635a536da

Verified local → remote commit mapping:
- Merge: 11374bf058fd1f1624d63548f15dd8613afff4d2 → 29a9a7d6c2164c8af6004a1b5a7241052892e365 (both parents preserved)
- R2827 fixture repair: be5b685a590844db818b9d1f5bec18378780f9f9 → d80372ae00846a163e12b63e8dad1f69eb3eb67d (target and checkpoint/r2827 verified)
- R2890: 1544a74f0c105f6df7541a0b75aedd656e54887c → 853820769f6dcc1edd08001783a8b7e8dd107346, checkpoint/dot-agent-platform-20270102/r2890; native Core pending.
- TASK-20b UI CP1: 67e80f5d3f66e8993de0f3e050d69c2cee6446c8 → d0d9a3f37ac4b1ba7219307ef32c44c1b3e08f3f, checkpoint/dot-agent-platform-20270102/task20b-ui; 121/121 focused tests, real Linux Chromium case 138 steps passed (temporary QA extension; no native Git/provider proof).
- TASK-20b core CP1: 6409f829c4c16fb4893f68457351e050125225d4 → 5df08cfedd3f6e7d020cea9f026e76d5a4637e17, checkpoint/dot-agent-platform-20270102/task20b-core; WIP, not safe for integration. Independent review found subscription revoke-before-SQLite-COMMIT gap and cross-slot receipt witness mismatch. Fix gates through commit and durable scope witness/tombstone before integrating. Recovery currently proves present absence only, not historical non-execution.
- QA CP1: 7fafacc17ce1a79e1847f9ef7f4472bbf0657f3c → 3b5e1bfb430a91070b545149af0863a6a3bf9366 checkpoint/dot-agent-platform-20270102/task20b-qa; 142-step case execution pending. QA agent owns case synchronization and upstream Browser V2 metadata step-index repair. No external acceptance claimed.

Tests:
- Merge: Python ABI 2/2; Node release-contract 73 pass, 1 pre-existing Jammy fixture discrepancy, 2 Windows-only skips; pnpm check:refactor passed with Node22/pnpm10.
- Baseline audit index: 43 task leaves, 19 AC, 19 domains, 42 presets; 19 Python validator tests passed; evidence is static only.
- R2827: isolated actual SQLite classifier 1/1, immutable trigger and rollback verified, independent code review passed. Full Core test and external handoff still pending.
- R2890: isolate first-import 65-window no debit vs a real prior 64-window debit+65th-window/revoke; keep every existing assertion. Full Core pending; pristine full native build underway with locally provisioned, verified rootless sysroot.
- TASK-20b: readback UI independent of moved branch; stale private-save receipt recovery requires distinct owner review + single-use confirmation and proof of absence, not replay; integration/branch exclusivity and external acceptance not yet proven.

Recovery:
1. Fetch exact target and checkpoint branch refs and compare the recorded SHAs.
2. Recreate worktrees per component; Dot alone performs remote writes. Reconstruct local-equivalent commit mapping if needed from verified trees.
3. Provision Node22/pnpm10, Rust1.94 and appropriate native sysroot using trusted sources; no account credentials, no real external provider writes.
4. Complete two Core regressions, focused local validations, QA/documentation synchronization, then TASK-20b slices; continue 10-minute checkpoints and eight-queue audit, classify external acceptance separately.
