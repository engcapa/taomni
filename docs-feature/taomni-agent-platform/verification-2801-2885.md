# R2801–R2885　实现与本地回归

从 [R2800](verification-2701-2800.md) 的 `bacc27a68` 到 `f96808a47`，分支沿第一父提交新增 19 次提交。下表按功能列出 17 组变更。另有逐项复核及工具检查 `3b1913973` 和翻译参数类型修复 `9f65f7b0b`。同一用例可能在多轮执行，表内次数不可累加为独立覆盖量。

| 分轮及版本 | 本地回归与限制 | 关联用例 |
|---|---|---|
| [R2801–R2805](rounds-2801-2805.md) · [`d23c12267`](https://github.com/engcapa/taomni/commit/d23c12267316d342f8e14ebfc6e6311ea18cdf3a) | 核对竞速原分支与路径交叠。隔离 Rust 12 项，桌面 67 项。未操作真实仓库 | [RACE-01](../../qa-ui-auto-tests/cases/TC-AGENT-RACE-01-select-winner.testcase.yaml) |
| [R2806–R2810](rounds-2806-2810.md) · [`bd4d418f8`](https://github.com/engcapa/taomni/commit/bd4d418f8f7da25e9793f057927efc8782467a47) | 核对 Codex 平铺和累计记录的原线程。隔离计量解析回归 92 项 | [305](../../qa-ui-auto-tests/cases/TC-AGENT-305-codex-usage-response.testcase.yaml)、[309](../../qa-ui-auto-tests/cases/TC-AGENT-309-codex-anonymous-increments.testcase.yaml) |
| [R2811–R2815](rounds-2811-2815.md) · [`3ec7df8ee`](https://github.com/engcapa/taomni/commit/3ec7df8ee952c19d0905cf45999700b274b79690) | 无原控制日志时核对编号文件。锁模块 95 项、CLI 94 项。桌面 89 项，增补断言后相关两文件复测 29 项。Windows GNU 交叉检查通过 | [UNATTRIBUTED-01](../../qa-ui-auto-tests/cases/TC-AGENT-UNATTRIBUTED-01-numbered-access.testcase.yaml) |
| [R2816–R2820](rounds-2816-2820.md) · [`a0e181663`](https://github.com/engcapa/taomni/commit/a0e181663a1bbb17534061819cc5f76fd0fe1ed6) | 直属委派再次排队。旧版复现 5 组，增加跨尝试反例后独立内存回归 6 组 | [147](../../qa-ui-auto-tests/cases/TC-AGENT-147-delegate-status.testcase.yaml) |
| [R2821–R2825](rounds-2821-2825.md) · [`5c67c954e`](https://github.com/engcapa/taomni/commit/5c67c954e8efd3f1bd7c1ea6460e7b3866ae7746) | 手机本人撤回未接手的交接。旧版 17 项失败，移动端复测 50 项通过，内存核对 11 项。移动端类型检查通过 | [272](../../qa-ui-auto-tests/cases/TC-AGENT-272-phone-invitation.testcase.yaml) |
| [R2826–R2830](rounds-2826-2830.md) · [`0538a1fef`](https://github.com/engcapa/taomni/commit/0538a1fef74da358bf3c9684989cc37d0cc4e3ef) | 诊断签收与执行结论分开。首轮 299/300，修正同毫秒样例后该文件 5 项通过，其他 14 文件 295 项未重跑。独立存储回归 6 组及索引 1 项 | [HANDOFF-OUTCOME-01](../../qa-ui-auto-tests/cases/TC-AGENT-HANDOFF-OUTCOME-01-receiving-attempt.testcase.yaml) |
| [R2831–R2835](rounds-2831-2835.md) · [`7cf067f89`](https://github.com/engcapa/taomni/commit/7cf067f8941970bb8755b8431ba1bdbdd62c5a09) | 核对胜者全文。Rust 16 项。桌面首轮 87/88，修正错误分支样例的数量并新增时限断言后复测 90 项通过 | [RACE-FILES-01](../../qa-ui-auto-tests/cases/TC-AGENT-RACE-FILES-01-winner-text.testcase.yaml) |
| [R2836–R2840](rounds-2836-2840.md) · [`251f8e55a`](https://github.com/engcapa/taomni/commit/251f8e55ad7fcc5675ce2bb71b85099586cacacb) | 读取中断时停止原调试。旧版 12 项失败，首次联合回归有文件未收集，补齐后 61 项通过 | [215](../../qa-ui-auto-tests/cases/TC-AGENT-215-debug-step.testcase.yaml)、[230](../../qa-ui-auto-tests/cases/TC-AGENT-230-debug-steps.testcase.yaml) |
| [R2841–R2845](rounds-2841-2845.md) · [`bf9e972e4`](https://github.com/engcapa/taomni/commit/bf9e972e4e410bf30e2a268ffa0326ef5a069986) | 委派再次领取后核对已确认失败。旧版新增 5 组失败，内存单测最终 13 组通过 | [147](../../qa-ui-auto-tests/cases/TC-AGENT-147-delegate-status.testcase.yaml) |
| [R2846–R2850](rounds-2846-2850.md) · [`b33a9ac3d`](https://github.com/engcapa/taomni/commit/b33a9ac3d8742bf2019e558bcaf36a95f60b8b92) | Webhook 回执按触发器核对。补齐旧快照缺件后 11 项复现，正式前端 37 项、独立 SQLite 4 项通过 | [WEBHOOK-01](../../qa-ui-auto-tests/cases/TC-AGENT-WEBHOOK-01-receipt-review.testcase.yaml) |
| [R2851–R2855](rounds-2851-2855.md) · [`cdc58f5d9`](https://github.com/engcapa/taomni/commit/cdc58f5d9b27543cdd863adc7d56509adca70456) | 预览候选提交。修正隔离依赖后 Rust 18 项。桌面首轮 93/94，原回执等待失败，同快照未改断言复测 94 项通过 | [RACE-FILES-01](../../qa-ui-auto-tests/cases/TC-AGENT-RACE-FILES-01-winner-text.testcase.yaml) |
| [R2856–R2860](rounds-2856-2860.md) · [`de008d794`](https://github.com/engcapa/taomni/commit/de008d7946f3632f96c806670048513d40a2c6c0) | Codex 延迟导入核对原签名价格窗口。旧版 3 项复现，独立回归 94 项通过。进程内网关另测 | [336](../../qa-ui-auto-tests/cases/TC-AGENT-336-codex-response-price-windows.testcase.yaml) |
| [R2861–R2865](rounds-2861-2865.md) · [`8c52bd9b6`](https://github.com/engcapa/taomni/commit/8c52bd9b637d83da1e651292c9355246960ce314) | 多份 Windows 副本。锁模块 101 项、CLI 98 项、桌面 92 项通过。Windows GNU 仅交叉检查 | [RETAINED-SET-01](../../qa-ui-auto-tests/cases/TC-AGENT-RETAINED-SET-01-offline-copies.testcase.yaml) |
| [R2866–R2870](rounds-2866-2870.md) · [`258fb1f44`](https://github.com/engcapa/taomni/commit/258fb1f44471e5de53f1f678ba78d36de1ffa6a7) | 核对目录层次。旧版 Rust 1 项和桌面 5 项失败。修复后隔离 Rust 20 项、桌面 62 项通过 | [RACE-FILES-01](../../qa-ui-auto-tests/cases/TC-AGENT-RACE-FILES-01-winner-text.testcase.yaml) |
| [R2871–R2875](rounds-2871-2875.md) · [`def2aaef6`](https://github.com/engcapa/taomni/commit/def2aaef6a149d93526a251b6be0efbd9dd47fa4) | 同批退出后最后一户替换当期付款者。旧版前端 2 项失败，正式 85 项通过，隔离审批历史 15 项通过。完整服务另测 | [352](../../qa-ui-auto-tests/cases/TC-AGENT-352-payer-replacement.testcase.yaml)、[REPLACEMENT-01](../../qa-ui-auto-tests/cases/TC-AGENT-REPLACEMENT-01-joint-departure.testcase.yaml) |
| [R2876–R2880](rounds-2876-2880.md) · [`b21e222a6`](https://github.com/engcapa/taomni/commit/b21e222a61ecb252ef86daa71539bd6d54524e67) | 跳过 Claude Code 合成计量。旧版 5 项失败，增补同号反例后 8 项内存回归通过 | [299](../../qa-ui-auto-tests/cases/TC-AGENT-299-claude-scan-profile.testcase.yaml) |
| [R2881–R2885](rounds-2881-2885.md) · [`f96808a47`](https://github.com/engcapa/taomni/commit/f96808a4720b0afe8397bd680c8821b71cd97da0) | SSH 目录树停止和撤回。旧版 8 项复现，2 项对照通过。首轮五文件 114 项通过。补充新操作独立撤回等检查，最后三文件复测 98 项通过，与首轮重叠 | [SSH-TREE-01](../../qa-ui-auto-tests/cases/TC-AGENT-SSH-TREE-01-history-only.testcase.yaml) |

## 结果归属

- [本批复核](review-2801-2885.md)按主任务拆项、验收条件、业务域和预设逐行核对。旧版检查接受与实际标记不符的摘要。新增逐行统计和错报时停止导出的检查，共 19 项工具回归通过，含 Worker 域、动作和数据库策略。它们只核对声明与证据位置。
- 各次提交分别检查重构边界、界面规范和编排契约。Rust 改动文件的格式检查通过，全仓仍有与原基线相同的 105 处差异。桌面 TypeScript 在 `9f65f7b0b` 修复翻译参数后通过。另一次检查通过的源码快照与 `bf9e972e4` 在桌面、移动端和 Core 源目录一致。后续提交的类型检查单列。
- `8c52bd9b6` 的仓库审计有 1,902 项用例，876 个必选控件未被用例覆盖，10 个用例选择器未归入功能。196 个选例仅用于计划。未据此计算执行通过率。
- 较早 Core 源码快照 `216ec83b5` 的 417 项中 10 项失败。另组 65/66 包含同一项 R2268。修正领取、预算和时间前提后，在 `7fe879c1c` 的 191 项回归中逐项命中这 10 个原始失败，191 项均通过。随后按原筛选条件在同一修正快照中复跑 422 项，全部通过。旧版 417 项全部入选，新增 5 项。两批 27 项重叠，按完整测试名去重后 586 项通过。一个命令单元会在临时目录初始化 Git 仓库，按选例清单、开测记录及最终汇总核对，避免因中间输出漏计。包含后续代码的 Core 构建另计。
- 浏览器、移动设备、真实 Git 场景、Windows 文件与权限、SSH、供应商、扣款、原生 IPC、签名、升级和崩溃回归未据本表验收。
