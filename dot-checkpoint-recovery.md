# Dot Agent Platform recovery — CP-011
WIP, 2027-01-02 11:26 UTC. Coordination-only branch, never merge into product. Fetch newest remote descendants on recovery. Only Dot remote writes.
Verified target local d9ecfc08cd419a72c38a26068da6aec8a2dd9357 = remote c0c26163ad83d1e1aaa4f9be2abca471273f27ac tree fa0e31705d37e2523dbe871affb354459e8d0e94, 50 first-parent new commits relative d0aadb0f6. Prior target faad104c / local7a420448. R2827 and R2890 original assertions retained, TASK20b exact recovery/owner review/read-only result verification integrated, Q1–Q8 reviewed slices. See previous coordination manifests for individual exact evidence and checkpoint map.
PG source local e371bda4121c8d86a16dafe7ba6e2f34f004150e -> remote5744c02e795597c46ab038982a8183067db15346, initial55f6044 + correction same-store live authority and exact original receipt (scoped source1/8 red→8/8,8/9→9/9). Independent review PASS; integrated local cfe0e0e3f72781dbc36915eccfeba25bb5ca47e9 -> 063c058d0487c45d70154104ca44990c8a8ef620. No native/TLS accepted.
Disclosure UI local196d4f3f64b0d1c0cf9fa04474536883415021f1 ->49cb3c77176c36c6142dbf05de6a91ac85b78190 then 5e6390f67bb3ca451172121cadfe71f36e1e83c9 ->ad532db7740cb6fdfb1a8c0aa022be75bd418a19. Exact current UI observer retires stale consent on actual Automation dialog open/close; independently red0/2→2/2 and 96 scoped tests pass. Integrated target c0c26163. Canonical actual Linux Chromium serial run in progress TC-AGENT-DIRECTORY-02 180 steps (old141 preserved) and TC-AGENT-GRAPH-01 205 steps (old159 preserved); synthetic IPC, not native filesystem or command acceptance.
OFS CP3 local09eecbfe77b7af0d81018c12634a2bd584762749 ->c2cf741420b39716aff6d2f2b8079a84fbf24f64 (WIP, NOT TARGET). Source59/59 and actual SQLite commit_hook, but independent red discovered same live process old expired ticket can revive after wall rollback (toolchain/q8-ofs-owner-independent-review/expiry-revival-red.log). Core worker correcting OFS-only original monotonic exact pending ticket and irreversible observed retirement across SQL rollback; preserve old mode/dismiss semantics; no capability/Keep/restore. Do not integrate/advertise before independent re-review.
Quota WIP local5c9ca7c08fa83e32ad57d46da6a131b4d7840454 base7a420448, branch q4-quota-permit; remote publish in progress at manifest capture; bounded exact monotonic guard, no real charge, R3016-20 source written; real SQLite harness/independent review pending. MySQL independent worktree base7a420448/q7-mysql-receipt, scoped original receipt and explicit owner cancel-only live admission analysis; no commit at manifest capture, no real database/provider, preserve independent Maria selection and existing cleanup paths.
QA local96a8656cd3799eec49e5ac01ab7d7fa1c6a147c3 ->947d74027e4f9dbf2bd45a47dcd562c6c8eb4829; next a534a5b9d68d76a71f404d9968e8d5b2ea683b11 PG receipt QA pending publish, case original69/77 preserved +6 source native filters. DAP original-master history/preview loopback/workspace/OFS original provenance and disclosure docs through previous QA tip not yet target-merged. Await actual disclosure canonical receipt then record and merge verified QA with catalog audit. Latest exact integration refactor gates passed (974 commands,274 facade,29 events,1127 modules,10057 source files,74 wire commands). Prior QA gate and 123 crosswalk all passed; not actual acceptance.
Full Native build and metadata-only Core SIGKILL at 9.7GiB RAM/no swap; no completed full Core compile or execution. Do not repeat same futile configuration. Prior integrated local1df1e7eb08e31ab813d138195e0058e5ece2f3e8 ->05d95e51b7c75cacddb7a3b814686f35fc2f4cfe exact TSC 305.125s exit0 diagnostics0 raw SHA ea820f24d54e8669cfaaf5f20f0f15458af5265d0ad2f75940b6489cef987375; later TS changes need one new stable TSC after browser released. True exclusive original checkout/FF remains unimplemented until trustworthy protected metadata/checkout broker, no generic mutex or separate clone as substitute. 43 tasks/19 AC/19 domains/42 presets review index covers 123 entries, overlapping D/H/X63/33/55, not completion. Distinguish dev, controlled QA and external native/OS/provider.
User instructions: dot sole remote writes; native separate worktrees and detailed local commits; approx10m WIP checkpoints and resume from verified remote. No duplicate GitHub Actions, only root manages, preserve independent runs, low Windows/macOS concurrency/moderate Linux, no unauthorized dispatch. No Actions dispatched/canceled. Feature-only QA workflow runner not registered default branch/no Linux-only selector; do not change main or submit PR/release. User received 19:22 progress; ongoing task, automation verified active root and scheduled recovery check 11:40 UTC (silent if active).
Live refs captured ~11:25 UTC (newer tips supersede):
cab573826737fadf43642f480a216648943af14f	refs/heads/checkpoint/dot-agent-platform-20270102/coordination
38d59329db76538147c93ffd94374bca67fec375	refs/heads/checkpoint/dot-agent-platform-20270102/q1-singular-archive
1fc9b574d1a7b85d1e7d23d62fec30862f7e6add	refs/heads/checkpoint/dot-agent-platform-20270102/q1q5-pricing
dd40c2db07a5a5c56af0d78aa0b503da89281d6d	refs/heads/checkpoint/dot-agent-platform-20270102/q2q5-funding
fc506b20308c15e9edc899a68fc0f7791ba3e282	refs/heads/checkpoint/dot-agent-platform-20270102/q3-profile
22ab4118c6f3b603ff04b99865a8ce6151713a32	refs/heads/checkpoint/dot-agent-platform-20270102/q4-acp-images
45574f7f325047312925b5e77396de8ce19e8c0d	refs/heads/checkpoint/dot-agent-platform-20270102/q4q6-acp
3597480ef94ca30d4551245df3b3e3138fd97e36	refs/heads/checkpoint/dot-agent-platform-20270102/q5-codex-context
0cd3df8dc8c094408ae7012ffbd62c8d9dd38798	refs/heads/checkpoint/dot-agent-platform-20270102/q6-delegate
3140e3d5c4eef1887c5b746cb58a1d984d622f63	refs/heads/checkpoint/dot-agent-platform-20270102/q7-clock-ui
f8c6a0486e516bd3012d2b0278d70899615be16e	refs/heads/checkpoint/dot-agent-platform-20270102/q7-dap-history
ad532db7740cb6fdfb1a8c0aa022be75bd418a19	refs/heads/checkpoint/dot-agent-platform-20270102/q7-disclosure-ui
37fe597d33131f0a4a9a0f6214ce22adac3f6693	refs/heads/checkpoint/dot-agent-platform-20270102/q7-domain
8254ad091e3ab2b36aa30a72e4243333aa4ef824	refs/heads/checkpoint/dot-agent-platform-20270102/q7-history
7ee1bcf9c741e62f36b23fc9f485ac461008ef44	refs/heads/checkpoint/dot-agent-platform-20270102/q7-localchat-ui
e23421d484fb588cd8f80353acf808d328de017e	refs/heads/checkpoint/dot-agent-platform-20270102/q7-lsp-history
5c874ca854f7a8c52940c3e83fc1d6f3c6794fc1	refs/heads/checkpoint/dot-agent-platform-20270102/q7-notes-ui
5744c02e795597c46ab038982a8183067db15346	refs/heads/checkpoint/dot-agent-platform-20270102/q7-pg-receipt
a6e65e3a496749d7e2e1e2bbd0d3ece16b940acf	refs/heads/checkpoint/dot-agent-platform-20270102/q7-preview-fence
ef4c5b8cb685bd80a69f069a3ecc2debbec63af7	refs/heads/checkpoint/dot-agent-platform-20270102/q7-storage-history
c93a330c89171371cbd90afacfb6d05537c5cbca	refs/heads/checkpoint/dot-agent-platform-20270102/q7-workspace-ui
fb17c844b516646b0fb81ad6a4fe9732e91e9d64	refs/heads/checkpoint/dot-agent-platform-20270102/q8-archive-ui
c2cf741420b39716aff6d2f2b8079a84fbf24f64	refs/heads/checkpoint/dot-agent-platform-20270102/q8-ofs-pack
8b8cdc510ee5151de07e514a920e8358450b1433	refs/heads/checkpoint/dot-agent-platform-20270102/q8-pack
7e5b66bc61f2b5ebb195f191a62d88c9db5054a2	refs/heads/checkpoint/dot-agent-platform-20270102/q8-packed-ui
1f31fb8d9ec04a9487f3f33ed223c40a9d138ff6	refs/heads/checkpoint/dot-agent-platform-20270102/q8-type-fix
d80372ae00846a163e12b63e8dad1f69eb3eb67d	refs/heads/checkpoint/dot-agent-platform-20270102/r2827
4308dd0a795802ebdcffd4c7d861787a9409cd1b	refs/heads/checkpoint/dot-agent-platform-20270102/r2890
58c0e6d10047f36c8289df1b1e81431f5d4c1bfe	refs/heads/checkpoint/dot-agent-platform-20270102/task20b-core
947d74027e4f9dbf2bd45a47dcd562c6c8eb4829	refs/heads/checkpoint/dot-agent-platform-20270102/task20b-qa
3e45eeb7a5bebc7038061ade0437ed4bbb51fa55	refs/heads/checkpoint/dot-agent-platform-20270102/task20b-ui
c0c26163ad83d1e1aaa4f9be2abca471273f27ac	refs/heads/feat/agent-platform-design
