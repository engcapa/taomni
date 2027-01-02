# Dot Agent Platform recovery — CP-008
WIP; verified live refs 2027-01-02 10:52 UTC. Fetch current refs on recovery (newer descendants supersede). Coordination-only branch; never merge this file into product. Only Dot writes GitHub.
Repository engcapa/taomni, feat/agent-platform-design target verified 5fb13e2d82df8a41e652cde1f836a0869a904b12 local 7f4cabc621557548ae2af3ebe99e42a446eb8323. Original feature d0aadb0f6 and main a15826db9 ancestors preserved. User asked current progress at 18:48 local; reported verified state and then actual TS diagnostic.
Local integration newest 1df1e7eb08e31ab813d138195e0058e5ece2f3e8 (type-only checkout fixture discriminant fix local 57f03f4dcbb6029672fac28c28e70c485bdd88b8; source checkpoint/target publish pending). Full exact integrated TSC b933697c5e1a62ced83ee1846e1286ee9b55f0df actual 4GiB Node22 tsc -b exit1, NOT OOM, 5 TS2339 at orchestrationCheckouts.ts 409,424-427 combined literal union. Fix split type only, no runtime/capability change. Agent started one exact integrated recheck on 1df1e7eb after TC104 serial renderer completed, no duplicate heavy processes.
Core full 11374bf0 cargo test and exact candidate 7e63b8cf cargo check --tests both rustc SIGKILL exit101 (9.7GiB/no swap). No full Core test invocation or completed Core typecheck; no repeat futile build. Native/provider/hardware/Windows/live acceptance remains open.
Latest checkpoints remote under checkpoint/dot-agent-platform-20270102/:
r2827 d80372ae00846a163e12b63e8dad1f69eb3eb67d
r2890 4308dd0a795802ebdcffd4c7d861787a9409cd1b
task20b-core 58c0e6d10047f36c8289df1b1e81431f5d4c1bfe
task20b-ui 3e45eeb7a5bebc7038061ade0437ed4bbb51fa55
task20b-qa 6895e9c8cfc1ea93deb997be24d091f566445b98 local d7f87cb5; extra QA docs/checklists and TC104 local newer, publish next, preserve canonical and catalog.
q1q5-pricing 1fc9b574d1a7b85d1e7d23d62fec30862f7e6add
q1-singular-archive 38d59329db76538147c93ffd94374bca67fec375 local e08feb83, exact authenticated named unseen archive before current publication, independent review pass source17/17, integrated.
q2q5-funding dd40c2db07a5a5c56af0d78aa0b503da89281d6d
q3-profile fc506b20308c15e9edc899a68fc0f7791ba3e282
q4q6-acp 45574f7f325047312925b5e77396de8ce19e8c0d
q4-acp-images 22ab4118c6f3b603ff04b99865a8ce6151713a32 local d238d04e, sealed CLI/worker, inert raw detach denial, independent review source4/4, integrated. No provider qualification.
q6-delegate 12f07ece96f6d34c159ee0a9f7767672745ac42e local a52e4179 integrated; ready-path CP4 83cf0b0c and ff54c638 orphan-event correction still independently under review; schema-compatible performance index followup pending.
q7-clock-ui 3140e3d5c4eef1887c5b746cb58a1d984d622f63 local b5d27ae63 integrated, 66/66 mounted/API, real synthetic page clock both, natural canonical64/64.
q7-domain 37fe597d33131f0a4a9a0f6214ce22adac3f6693 local30c71e874 integrated backend.
q7-history 8254ad091e3ab2b36aa30a72e4243333aa4ef824 local f7de5855, independent review source v40 4/4, integrated.
q8-archive-ui fb17c844b516646b0fb81ad6a4fe9732e91e9d64
q8-pack 8b8cdc510ee5151de07e514a920e8358450b1433 direct-only original pack scope unadvertised.
q8-packed-ui 7e5b66bc61f2b5ebb195f191a62d88c9db5054a2 local1c94f95, integrated gated synthetic renderer canonical123/123, native r2916–18 not executed, no real capability.
New local ready checkpoints awaiting publish/review: q7-storage-history 07532d318ebc8956f16efc27cffd0f07bc55a662 (D13 v40 source7/7, baseline5/7, R2956–58, no endpoint or grant change), q7-localchat-ui ed2b02e41970a6640046f7dc1e5be43bc70450be (independent pass, 63/63 mounted, 17 red, TC104 canonical130/130 actual Chromium fixture passed), q8-type-fix 57f03f4dcbb6029672fac28c28e70c485bdd88b8, q5-codex-context 93e76fa6c0d3dc027a321a08d3a04eb3161dc447 (19/19 scoped, reviewer suspects copied/invalid context counter interruption; correct before integration). q7-notes-ui new task only: preserve allowed no-Vault public worker Notes semantics, retire stale consent/no body or preview leakage, exact late-ticket dismiss, no actual notes share. 
QA: renderer evidence actual Chromium on exact fixture only TASK20b156/80, packed123, TC100141, TC015173 TC05560 TC06299 corrected explicit Vault prerequisites (+TC015 total case budget180 only after observed timeout), TC33682, handoff82 corrected init, D19 natural64. Retain failed traces and prior assertions. Latest static integrated QA audit/index passed 430 declared cases at 4d927; new natural case and docs later, 123 crosswalk 43/19/19/42; real external all open. Full exclusive branch write still disabled: actual Git native ref and HEAD locks cannot fence concurrent checkout enrollment; requires true original repo protected authority, cannot fake CAS or alternate clone.
CI Karen instruction: do not duplicate Actions, root alone remote writes or dispatch/cancel; cancel/verify obsolete same-task only if replacing; preserve independent coverage; keep Windows/macOS concurrency low, modest Linux. No Actions dispatched. Current all agents active at 10:46 failover check; don't duplicate. Resume verified remote tips and continue ~10 minute checkpoints, no main/PR/release, no live provider/paid/credentialed data. 
