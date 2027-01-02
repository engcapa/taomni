# Dot Agent Platform recovery — CP-007
WIP; verified live remote refs 2027-01-02 10:39–10:40 UTC. Newer live descendants supersede this manifest. Do not merge coordination-only branch.
Repo engcapa/taomni; target feat/agent-platform-design verified 6b74c4f97d381e3c9ad44a00c0ae1e9e3e80e852, local 61262b186a9c54c833ab8f61580774a5d821c36e. Current target includes prior two-parent main merge, both regression fixture fixes, TASK20b read-only/independent recovery, Q1/Q2/Q3/Q4/Q6/Q7/D19/Q8 reviewed slices, and QA scope through da7c0901. No main/PR/release.
Updated checkpoints (remote prefix checkpoint/dot-agent-platform-20270102/):
q1q5-pricing: b67ef04a9 -> 1fc9b574d1a7b85d1e7d23d62fec30862f7e6add
q2q5-funding: c5fe8cb11 -> dd40c2db07a5a5c56af0d78aa0b503da89281d6d
q3-profile: c888f834d -> fc506b20308c15e9edc899a68fc0f7791ba3e282
q4q6-acp: f2399e000 -> 45574f7f325047312925b5e77396de8ce19e8c0d
q6-delegate: 5838e6cd -> 33a0e7e8ad48fe1e8b24d1a8fd09fcaee141dea3 integrated; next local ce814e0662df305e02e92aaafac06dd7fdf5427a closed-roster coordinator receipt/fingerprint 22/22 isolated, pending independent review and publish.
q7-clock-ui: b5d27ae63 -> 3140e3d5c4eef1887c5b746cb58a1d984d622f63, reviewed 46/46 mounted+20/20 API, no IO or scope, not integrated yet; natural browser case/pinned audit pending.
q7-domain: 30c71e874 -> 37fe597d33131f0a4a9a0f6214ce22adac3f6693 integrated D19 backend wall+Instant ratchet.
q7-history: f62ab115 -> 530ab63be01ff500a345042a1a629d45f09e7a0f WIP; subsequent f7de58558a68e390d8db02c17d07ba402509d2f9 (v40 fixture, scoped 4/4) being published; independently review before target integration.
q8-archive-ui: b6cd1c1ce -> fb17c844b516646b0fb81ad6a4fe9732e91e9d64
q8-pack: 5ff263b78 -> 8b8cdc510ee5151de07e514a920e8358450b1433 reviewed unadvertised backend; no packed capability advertisement, full Core R2916–18 pending, v2 only.
q8-packed-ui: 1c94f95f0 -> 7e5b66bc61f2b5ebb195f191a62d88c9db5054a2 integrated explicit gated synthetic UI. Actual Chromium canonical packed fixture 123/123, run-20270102-023049-905539198, no native capability/restore acceptance.
task20b-qa: da7c090183cdb7ed0ea8cdbafae5107796af1665 -> 17868bed2f762a7385cb4e1b04ee702a279bcfb9 (verify live; see ref lookup); newer local QA commits pending publication.
R2827/R2890 and TASK20b core/UI checkpoint tips remain per CP006.
Active other work: q4-acp-images sealed CLI/worker exact capture and launch/reconnect proof, local tests compiling, no provider execution. Q7 history final review, Q6 closed roster CP2 review, D19 UI natural/browser synthetic clock, QA latest canonical.
Evidence: Core baseline native full build SIGKILL before any tests, no R2827/R2890 full test execution. Pinned exact 7e63b8cf candidate cargo check --locked --tests metadata only is now checking Taomni itself, memory ~2GiB free; await actual result, avoid concurrent heavy TS. All isolated results and real Chromium fixture tests are not actual full Core/native/live provider/Windows/NTFS acceptance. TC015 actual173/173 with only Vault init and total case budget 180s, old failures retained; TC055/062 60/99 same explicit Vault setup; TC100141/141; TC33682/82; handoff82/82 corrected init; TASK20b156/80. Preserve receipts.
Core branch exclusive writer remains development blocker: Git checkout/enrollment can succeed despite prepared target and enumerated HEAD locks. No software-only fake exclusive lease or alternate clone. Managed original repo protected metadata broker needs separately approved OS-enforced authority, future actual tests. Current branch observation only.
CI Karen 18:16: no duplicates, root-only dispatch/rerun/cancel; cancel & verify obsolete same-task only, preserve independent coverage; low Windows/macOS concurrency, modest Linux. No Actions dispatch from task. User asks autonomous continuous progress, approx 10-min remote checkpoint including WIP. No main writes, PR or release. Resume live exact refs and task worktrees; report Chinese verified outcomes and limitations; 123-item crosswalk remains 43 task leaves/19 AC/19 domains/42 presets, all real acceptance open until proper evidence.
