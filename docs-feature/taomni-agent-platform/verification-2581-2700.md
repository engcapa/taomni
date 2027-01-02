# R2581–R2700　实现与本地回归

从 [R2580](verification-2491-2580.md) 的 `216ec83b5` 到 `1cf9e3499`，第一父链增加 26 次提交。其中 24 次实现、一次[上一批复核](review-2491-2580.md)和一次主线合并。本页记录每次改动实际执行的范围。[本批复核](review-2581-2700.md)按任务和验收条件区分产品缺口与外部验收。

| 分轮与提交 | 本地结果与限制 | 关联用例 |
|---|---|---|
| [R2581–R2585](rounds-2581-2585.md) · [`cc419654d`](https://github.com/engcapa/taomni/commit/cc419654d771845d5d9c2549ff8ce1fe38f54174) | 原竞速选择可接受错误登记。隔离 Rust 最终 6 项通过 | [035](../../qa-ui-auto-tests/cases/TC-AGENT-035-run-tools-three-model-validation.testcase.yaml) |
| [R2586–R2590](rounds-2586-2590.md) · [`bffa9b5e9`](https://github.com/engcapa/taomni/commit/bffa9b5e9d70334c09349c23dc6449abe9769815) | 本人确认与唯一结果。前端 60 项通过，最终定向 28 项通过，两轮有重合 | [RACE-01](../../qa-ui-auto-tests/cases/TC-AGENT-RACE-01-select-winner.testcase.yaml) |
| [R2591–R2595](rounds-2591-2595.md) · [`b7d6e10c1`](https://github.com/engcapa/taomni/commit/b7d6e10c1fa11e4c032b51b8922977567d31d03e) | 旧库退出时间复查。隔离 40 项及 5 项定向通过 | [038](../../qa-ui-auto-tests/cases/TC-AGENT-038-held-period.testcase.yaml) |
| [R2596–R2600](rounds-2596-2600.md) · [`74076aa62`](https://github.com/engcapa/taomni/commit/74076aa62dd6d641e9d16b4046977cfb5a15fc07) | 任务直接依赖与暂停计数。隔离 Rust 4 项和查询 12 项通过 | [003](../../qa-ui-auto-tests/cases/TC-AGENT-003-search-and-tabs.testcase.yaml) |
| [R2601–R2605](rounds-2601-2605.md) · [`2d5ed06b1`](https://github.com/engcapa/taomni/commit/2d5ed06b1781e16012843481765424f4c2032b89) | 任务上下游与可用操作。前端分批共 99 个不同测试通过 | [FLOW-01](../../qa-ui-auto-tests/cases/TC-AGENT-FLOW-01-task-flow.testcase.yaml) |
| [R2606–R2610](rounds-2606-2610.md) · [`68b1a4715`](https://github.com/engcapa/taomni/commit/68b1a4715f1098f4cc4ec94c58373deb7d4c2ddd) | 首次派发前暂停。隔离 Rust 5 项与就绪查询 1 项通过 | [006](../../qa-ui-auto-tests/cases/TC-AGENT-006-answer-question.testcase.yaml) |
| [R2611–R2615](rounds-2611-2615.md) · [`0fb5421f1`](https://github.com/engcapa/taomni/commit/0fb5421f1f21e9ae6947e752219ed228e31a6f72) | 主窗口暂停与放行。前端 58 项通过 | [GATE-01](../../qa-ui-auto-tests/cases/TC-AGENT-GATE-01-pause-dispatch.testcase.yaml) |
| [R2616–R2620](rounds-2616-2620.md) · [`ee967cc6c`](https://github.com/engcapa/taomni/commit/ee967cc6c7c4ee2d8c93eccb60deaa49e9bc989d) | 隔离 Rust 11 项通过，核实参赛名单和授权。服务调用另列 | [GATE-01](../../qa-ui-auto-tests/cases/TC-AGENT-GATE-01-pause-dispatch.testcase.yaml)、[RACE-01](../../qa-ui-auto-tests/cases/TC-AGENT-RACE-01-select-winner.testcase.yaml) |
| [R2621–R2625](rounds-2621-2625.md) · [`36152fa26`](https://github.com/engcapa/taomni/commit/36152fa26c37a0d7f2ea4f5d85de31b1944e6caf) | 订阅发布复核和早到通知。隔离 Rust 5 项通过 | [019](../../qa-ui-auto-tests/cases/TC-AGENT-019-native-settings-cancel.testcase.yaml) |
| [R2626–R2630](rounds-2626-2630.md) · [`c85a1b3ea`](https://github.com/engcapa/taomni/commit/c85a1b3ea33df4e8f2c5bcd510bc7b123eba2765) | 单批省略条数。隔离 16 项和 2 项补充核验通过 | [266](../../qa-ui-auto-tests/cases/TC-AGENT-266-task-handoff.testcase.yaml) |
| [R2631–R2635](rounds-2631-2635.md) · [`042645fa6`](https://github.com/engcapa/taomni/commit/042645fa6068cb40c2a107a2426fc4bddad5491d) | 交接界面首次 204/205，未改代码单独复跑超时项通过，未把首次计作全绿 | [OMITTED-01](../../qa-ui-auto-tests/cases/TC-AGENT-OMITTED-01-omitted-handoff.testcase.yaml) |
| [R2636–R2640](rounds-2636-2640.md) · [`315434334`](https://github.com/engcapa/taomni/commit/31543433495531f5177dcd4e4e10e60c69f1418c) | 先到事件不清除待核决定。前端 129 项通过 | [GATE-01](../../qa-ui-auto-tests/cases/TC-AGENT-GATE-01-pause-dispatch.testcase.yaml)、[RACE-01](../../qa-ui-auto-tests/cases/TC-AGENT-RACE-01-select-winner.testcase.yaml) |
| [R2641–R2645](rounds-2641-2645.md) · [`8b82dc3cd`](https://github.com/engcapa/taomni/commit/8b82dc3cd4bf12591679f5f63031bc60c6a6ba98) | 增量权限隔离 Rust 4 项，通知契约 3 项，界面 38 项通过。完整服务查询另列 | [019](../../qa-ui-auto-tests/cases/TC-AGENT-019-native-settings-cancel.testcase.yaml) |
| [R2646–R2650](rounds-2646-2650.md) · [`f7f13ce51`](https://github.com/engcapa/taomni/commit/f7f13ce5174624e727f3f2f91d8683af3442ad3c) | 拒绝错误计量时间。隔离 Rust 64 项通过 | [057](../../qa-ui-auto-tests/cases/TC-AGENT-057-usage-import-resume.testcase.yaml) |
| [R2651–R2655](rounds-2651-2655.md) · [`0ef2d3d7b`](https://github.com/engcapa/taomni/commit/0ef2d3d7bf6402b1d36c29d55260391c9999cfc3) | 多缺件离线核对。前端 50 项通过 | [RETAINED-MEMBER-01](../../qa-ui-auto-tests/cases/TC-AGENT-RETAINED-MEMBER-01-independent-digest.testcase.yaml) |
| [R2656–R2660](rounds-2656-2660.md) · [`57a4b916a`](https://github.com/engcapa/taomni/commit/57a4b916a563a81303982ddcf9c20fe9813f4e5f) | 刷新补读 42 项通过，关联组首次 28/29，强化时序后重跑受影响文件 15 项通过 | [019](../../qa-ui-auto-tests/cases/TC-AGENT-019-native-settings-cancel.testcase.yaml) |
| [R2661–R2665](rounds-2661-2665.md) · [`baac235fa`](https://github.com/engcapa/taomni/commit/baac235fa57c9d74da1f8c7e84b989d7220403e8) | 刷新恢复原选择。隔离 Rust 16 项通过 | [RACE-01](../../qa-ui-auto-tests/cases/TC-AGENT-RACE-01-select-winner.testcase.yaml) |
| [R2666–R2670](rounds-2666-2670.md) · [`468c08dee`](https://github.com/engcapa/taomni/commit/468c08dee703f12d977aaab0c7f03f970b906a4f) | 选定后重开运行工具。前端 53 项通过 | [RACE-01](../../qa-ui-auto-tests/cases/TC-AGENT-RACE-01-select-winner.testcase.yaml) |
| [R2671–R2675](rounds-2671-2675.md) · [`66201ac94`](https://github.com/engcapa/taomni/commit/66201ac944ff8216d02396aaaf739e092ea05ad4) | 计数与模型报价分离。隔离 Rust 71 项通过 | [307](../../qa-ui-auto-tests/cases/TC-AGENT-307-codex-counter-evidence.testcase.yaml) |
| [R2676–R2680](rounds-2676-2680.md) · [`4da120196`](https://github.com/engcapa/taomni/commit/4da120196c6644e161de0f1509dfa7e8a4ffb0d5) | 竞速创建绑定来源。隔离 21 项含原有 16 项，真实服务入口不在本组 | [035](../../qa-ui-auto-tests/cases/TC-AGENT-035-run-tools-three-model-validation.testcase.yaml) |
| [R2681–R2685](rounds-2681-2685.md) · [`52d6feaa4`](https://github.com/engcapa/taomni/commit/52d6feaa468e963ef03ff87b3f2c6694ce0b777c) | 单项限额、总额和登记顺序。前端 29 项通过，另有 15 项未选 | [035](../../qa-ui-auto-tests/cases/TC-AGENT-035-run-tools-three-model-validation.testcase.yaml)、[RACE-START-01](../../qa-ui-auto-tests/cases/TC-AGENT-RACE-START-01-confirm-models.testcase.yaml) |
| [R2686–R2690](rounds-2686-2690.md) · [`5ce2a8244`](https://github.com/engcapa/taomni/commit/5ce2a82444f38ad5bde7c17338235b9e4b27ce26) | 终端逐处检索。原先 6 项失败，修复后 44 项通过，再跑最终文件 8 项，合计 46 项不同测试 | [PTY-MATCH-01](../../qa-ui-auto-tests/cases/TC-AGENT-PTY-MATCH-01-terminal-match.testcase.yaml) |
| [R2691–R2695](rounds-2691-2695.md) · [`5a777a80f`](https://github.com/engcapa/taomni/commit/5a777a80faefd9ef99dcda07663f7e1b7506273b) | 同窗文件复核。旧实现 8 项失败，修复后前端 55 项通过 | [169](../../qa-ui-auto-tests/cases/TC-AGENT-169-owner-workbook.testcase.yaml)、[218](../../qa-ui-auto-tests/cases/TC-AGENT-218-private-word-table.testcase.yaml)、[316](../../qa-ui-auto-tests/cases/TC-AGENT-316-private-csv-range.testcase.yaml)、[330](../../qa-ui-auto-tests/cases/TC-AGENT-330-private-file-comparison.testcase.yaml) |
| [R2696–R2700](rounds-2696-2700.md) · [`1cf9e3499`](https://github.com/engcapa/taomni/commit/1cf9e3499b06f3a1da3787887d958bd1958f4ac1) | 分批退出后的最后一户。旧实现 3 项失败，前端 124 项和隔离 Rust 6 项通过。完整账本另列 | [STAGGERED-01](../../qa-ui-auto-tests/cases/TC-AGENT-STAGGERED-01-staggered-last-return.testcase.yaml) |

## 结果归属

- **主线合并**　`e82b65554` 接入 `605bc9d0f`，保留双方用例、动作和模式。Windows 前台判断与存储恢复相关的 Python 工具单元 15 项通过，未执行真实桌面操作。
- **固定版本**　各提交的暂存内容分别执行重构边界与证据索引检查。文件复核的首次清单把 4 个双模式用例标为仅浏览器，检查失败，修正为双模式后重验通过。R2700 有 421 份 Agent 用例定义，397 份仅浏览器、6 份双模式、18 份仅原生。
- **前端与 Core**　R2670 的 `468c08dee` 完整桌面类型检查通过。R2700 前端候选首次重跑在 Rust 编译占用较高时主动终止，未据此判定类型正确。表中“隔离”只指本地选出的模块、内存数据和查询，不等同于完整 Core 或宿主环境执行。多轮数目不能相加统计独立通过数。
- **格式**　涉及的 Rust 文件定向检查通过。全仓 `cargo fmt -- --check` 仍有既存差异，105 处与基线逐字相同。
- **用例范围**　`1cf9e3499` 的开发契约、目录审计及界面动作契约通过。选择 180 个用例定义，包含上游 MFA 和存储恢复。三平台浏览器各 168，Linux 与 Windows 原生各 15，macOS 原生 14。同一用例可跨模式重复出现，未运行浏览器或原生验收。
- **复核索引**　针对缺件处理未单列开发任务的回归先失败。补齐 23 项分类后，索引工具的 15 个单元测试通过。真实提供方、系统权限、独立连接、真实账单、签名和跨平台安装仍需单独取证。
