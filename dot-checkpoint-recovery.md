# Dot Agent Platform recovery — CP-004
Status WIP, not release/external acceptance. Verified live remote refs at 2027-01-02 10:04 UTC. On recovery, refetch exact live tips and reconcile; newer descendants supersede this snapshot. Dot alone publishes. Do not merge this coordination-only branch.

Repository engcapa/taomni, target feat/agent-platform-design.
Latest verified target: 0c6b9e1b7c21c938675e258ba364b278e8b4b9fc (local b9ad3da66438d86b379b8b19d19ace5c7df832a7).
Original feature d0aadb0f684e1afa95b2057480a8dba4cc6815c8; merge main a15826db96912f94ede35b993971f17635a536da; local merge 11374bf058fd1f1624d63548f15dd8613afff4d2 -> remote 29a9a7d6c2164c8af6004a1b5a7241052892e365.

Checkpoint branches under checkpoint/dot-agent-platform-20270102/ (local -> verified remote):
- r2827: be5b685a590844db818b9d1f5bec18378780f9f9 -> d80372ae00846a163e12b63e8dad1f69eb3eb67d.
- r2890: 1deca899fda34d47b8da475533be0c8b56ad45f2 -> 4308dd0a795802ebdcffd4c7d861787a9409cd1b. Both scopes integrated into target.
- task20b-core: ba59d37cfbc4bd70f759aa70e91e5d0b0f9b13c6 -> 58c0e6d10047f36c8289df1b1e81431f5d4c1bfe. CP3 430b0130c -> db600797c4633b44c67c534a29d1f24efea6da51 already integrated; newer CP4 ignored hosted recovery test and CP5 direct save receipt hardening pending integration.
- task20b-ui: 1fb74181091b6d54af1542c992d5ff214ef497b2 -> 3e45eeb7a5bebc7038061ade0437ed4bbb51fa55. CP3 recovery UI integrated; newer CP4 current branch result UI reviewed, pending integration.
- task20b-qa: b0050ca38b9ceaaac6c3c754f7f23536633787e6 -> 7c36846cd3a967d59d7eae69c52af9a2aafa7d02, integrated with generated catalog. New local QA CPs include 156-step race case, 80 recovery, exact receipt evidence, registered hosted fixture and pricing 65-before-revoke control; publish and verify newest ref before claiming saved.
- q1q5-pricing and q2q5-funding are new independent in-progress worktrees based on 3b484516cd733d753fa8c63326cac23f5cba602f (remote f058a0498adc86733acf76b03133ca0a9c405562). No safe commits reported yet. Q1 historical signed-price expiry witnessed recovery; Q2/Q5 bounded attestation for genuine prior payer replacement crossing rollover, no arbitrary swaps.

Validation scope:
- R2827 immutable SQLite failure reproduced; isolated Rust classifier 1/1, retained UI 19/19. R2890 signed-price-window/source SQL witness negative expected >=168 vs real 20 reproduced, corrected 2/2, pricing projections 51/51. Both independent review pass. Full native Core compile of original merged 11374bf0 ongoing; after original tests run, pinned candidate local 7e63b8cf1632b10d638c703d00aee2e45480545d tests.
- Integrated check:refactor, QA static audit --gate, 123-row review index (43 task leaves, 19 AC, 19 domains, 42 presets), local 75/75 frontend focused checks passed on earlier round. These are not product acceptance.
- TASK-20b immutable operation/owner fencing and current readback CP3 independent review passed; isolated production-source Git/SQLite and serde tests. CP5 source-linked 22 isolated regression bodies, real SHA-1/SHA-256 Git evidence. Exact real Linux Chromium on UI CP4 1fb74181 + QA 7f5956316/b005...: 156/156 race and 80/80 recovery, 2/2, no runtime errors, stable source, receipt run-20270102-015937-985715454. 139/139 focused Vitest; real browser but synthetic IPC, not native Git/Vault/WebView.
- Real exclusive branch provider remains DEVELOPMENT GAP: ordinary Git can switch or enroll worktree while native ref verify lock held; even locks on enumerated HEADs fail to fence a newly enrolled worktree. Need separately approved OS-protected original repository metadata authority + broker across all checkout transitions. No automatic merge, force, ACL change, or different clone substitution. Current branch observation never implies historic merge/author or durable exclusive lease.
- No native/hosted/external acceptance or release claimed.

Resume: fetch live target+checkpoint refs; rebuild toolchain Node22/pnpm10/Rust1.94 with verified dependencies; reconstruct each independent worktree from latest remote checkpoint and exact local→remote mapping. Continue full Core regressions, integrate validated core/UI/QA revisions sequentially, regenerate catalog, finish scoped Q1/Q2/Q5 and other eight queue tasks. Keep incomplete checkpoints ~10 minutes, report real evidence and blockers separately. No real external paid/provider/credentialed writes.
