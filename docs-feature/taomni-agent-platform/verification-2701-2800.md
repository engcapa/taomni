# R2701–R2800　实现与本地回归

从 [R2700](verification-2581-2700.md) 的 `1cf9e3499` 至 `bacc27a68`，沿第一父提交新增 22 次提交。下表列出 20 组实现，另有前次复核 `ded9342d9` 和语音测试类型修正 `fb6fc354f`。各次重跑范围可能重叠，不能把次数相加当作独立覆盖量。

| 分轮及版本 | 已执行的本地检查和限制 | 关联用例 |
|---|---|---|
| [R2701–R2705](rounds-2701-2705.md) · [`158ab96ae`](https://github.com/engcapa/taomni/commit/158ab96ae3619334ecec089c96c8c763b65cf405) | Codex 线程及轮次检查。隔离回归含 12 项新增和 6 项既有用例 | [141](../../qa-ui-auto-tests/cases/TC-AGENT-141-codex-decision-delivery.testcase.yaml) |
| [R2706–R2710](rounds-2706-2710.md) · [`7ff99c6be`](https://github.com/engcapa/taomni/commit/7ff99c6beb4ac385962d5dddbfe1a0fc713039b3) | 胜者回执重查。隔离 Rust 25 项通过，含新加的 4 项 | [RACE-01](../../qa-ui-auto-tests/cases/TC-AGENT-RACE-01-select-winner.testcase.yaml) |
| [R2711–R2715](rounds-2711-2715.md) · [`39b2e7831`](https://github.com/engcapa/taomni/commit/39b2e783148927c277a56b930d0c18d4dd2948fd) | 分类留存。旧版新断言失败，前端复测 78 项通过 | [015](../../qa-ui-auto-tests/cases/TC-AGENT-015-stop-and-retry.testcase.yaml) |
| [R2716–R2720](rounds-2716-2720.md) · [`88a32afeb`](https://github.com/engcapa/taomni/commit/88a32afeb6ffe0dda1f08234bdcd8d7c3283ec0f) | 原 PNG 订阅。前端 35 项和内存授权 5 项通过，旧版另有一项超时 | [096](../../qa-ui-auto-tests/cases/TC-AGENT-096-private-ocr.testcase.yaml) |
| [R2721–R2725](rounds-2721-2725.md) · [`9427522a6`](https://github.com/engcapa/taomni/commit/9427522a641dcf4c3d8e7afbaaa16f4d651acf14) | 保全竞速工作树。隔离 Rust 7 项通过，未读取真实仓库 | [RACE-01](../../qa-ui-auto-tests/cases/TC-AGENT-RACE-01-select-winner.testcase.yaml) |
| [R2726–R2730](rounds-2726-2730.md) · [`19449b0a4`](https://github.com/engcapa/taomni/commit/19449b0a4757d2a83c23986ea51c0e5c122b3401) | 保留默认模型。独立 Rust 回归 30 项通过 | [RACE-START-01](../../qa-ui-auto-tests/cases/TC-AGENT-RACE-START-01-confirm-models.testcase.yaml) |
| [R2731–R2735](rounds-2731-2735.md) · [`421903b07`](https://github.com/engcapa/taomni/commit/421903b07502aad24e1917c1ac3aaa9b98a99427) | 回归名单容量。旧版新增 3 项失败，隔离 9 项通过。原完整 Core 的 R2268 另列 | [320](../../qa-ui-auto-tests/cases/TC-AGENT-320-repeated-returns.testcase.yaml)、[328](../../qa-ui-auto-tests/cases/TC-AGENT-328-absent-returns.testcase.yaml)、[352](../../qa-ui-auto-tests/cases/TC-AGENT-352-payer-replacement.testcase.yaml) |
| [R2736–R2740](rounds-2736-2740.md) · [`0c5e49c98`](https://github.com/engcapa/taomni/commit/0c5e49c9814113dca7be493302f47b8ce8a0a77e) | 语音原订阅。前端 42 项通过。类型修正后 42 项复跑通过 | [165](../../qa-ui-auto-tests/cases/TC-AGENT-165-owner-voice.testcase.yaml)、[172](../../qa-ui-auto-tests/cases/TC-AGENT-172-private-voice-model.testcase.yaml) |
| [R2741–R2745](rounds-2741-2745.md) · [`8ddbff53c`](https://github.com/engcapa/taomni/commit/8ddbff53c3f450652c1a9f5848343805f9449fd8) | 制品登记。首轮前端 70/75，调整后定向 25 项通过。内存登记 4 项通过 | [RACE-01](../../qa-ui-auto-tests/cases/TC-AGENT-RACE-01-select-winner.testcase.yaml) |
| [R2746–R2750](rounds-2746-2750.md) · [`3c902dfc7`](https://github.com/engcapa/taomni/commit/3c902dfc78c2b25e474826d991c0f0b22ca23a66) | 单份副本。离线 Rust 88 项和 92 项、前端 59 项通过。Windows 交叉检查未运行程序 | [RETAINED-COPY-01](../../qa-ui-auto-tests/cases/TC-AGENT-RETAINED-COPY-01-offline-bytes.testcase.yaml) |
| [R2751–R2755](rounds-2751-2755.md) · [`769c457eb`](https://github.com/engcapa/taomni/commit/769c457ebc0445de6b53490c3c0af51bd397a884) | 任务邮箱。隔离 11 项通过。纠正 9 项早期 Core 用例的领取或账户前提 | [266](../../qa-ui-auto-tests/cases/TC-AGENT-266-task-handoff.testcase.yaml)、[338](../../qa-ui-auto-tests/cases/TC-AGENT-338-codex-unlogged-estimate.testcase.yaml) |
| [R2756–R2760](rounds-2756-2760.md) · [`a48140234`](https://github.com/engcapa/taomni/commit/a481402344040b4633e527105361a7a4e611305a) | Codex 同号更正。隔离计量 15 项与通知 75 项通过 | [141](../../qa-ui-auto-tests/cases/TC-AGENT-141-codex-decision-delivery.testcase.yaml)、[307](../../qa-ui-auto-tests/cases/TC-AGENT-307-codex-counter-evidence.testcase.yaml) |
| [R2761–R2765](rounds-2761-2765.md) · [`a76b3fa36`](https://github.com/engcapa/taomni/commit/a76b3fa360e29c470b6a7389f84171c980bc61e0) | 竞速创建重试。内存 SQL 和原始回执核对 39 项通过 | [RACE-START-01](../../qa-ui-auto-tests/cases/TC-AGENT-RACE-START-01-confirm-models.testcase.yaml) |
| [R2766–R2770](rounds-2766-2770.md) · [`40e02a16f`](https://github.com/engcapa/taomni/commit/40e02a16fe7cad1613df8ae9a896a745aca5e034) | SSH 首次回执。旧版 6 项复现，首轮 99 项通过，补充严格到期边界后定向 40 项通过 | [SSH-TREE-01](../../qa-ui-auto-tests/cases/TC-AGENT-SSH-TREE-01-history-only.testcase.yaml) |
| [R2771–R2775](rounds-2771-2775.md) · [`a4f38da4c`](https://github.com/engcapa/taomni/commit/a4f38da4c63fb65e88643f3ba88b3903407deedc) | 终端退出凭据。首次 63/64，修正解锁中断言后本文件 6 项通过，其他文件 59 项通过 | [145](../../qa-ui-auto-tests/cases/TC-AGENT-145-pty-interrupted-exit.testcase.yaml) |
| [R2776–R2780](rounds-2776-2780.md) · [`9e2ab2f21`](https://github.com/engcapa/taomni/commit/9e2ab2f2130ab109137057dd9cfb8eeaed5a42ec) | 清理期限。原实现 2 项复现，内存与受控时钟 14 项通过 | [015](../../qa-ui-auto-tests/cases/TC-AGENT-015-stop-and-retry.testcase.yaml) |
| [R2781–R2785](rounds-2781-2785.md) · [`42e345812`](https://github.com/engcapa/taomni/commit/42e34581202eab9f39e5d8975b5b391318a35b13) | 胜者比较。隔离 Rust 9 项。首次前端 53 项通过，增测发现非主窗口残留能力，固定版本 55 项通过 | [RACE-01](../../qa-ui-auto-tests/cases/TC-AGENT-RACE-01-select-winner.testcase.yaml) |
| [R2786–R2790](rounds-2786-2790.md) · [`1758a8a8d`](https://github.com/engcapa/taomni/commit/1758a8a8d011e909240c009d685dfeb42d2ba2fd) | 多次回归后最后一户。前端 105 项、独立账本 12 项通过。4 项完整账本测试另验 | [320](../../qa-ui-auto-tests/cases/TC-AGENT-320-repeated-returns.testcase.yaml) |
| [R2791–R2795](rounds-2791-2795.md) · [`31a18a961`](https://github.com/engcapa/taomni/commit/31a18a96153453146c5ec4cfdcf1862b65d308b9) | 会话重开。旧版两处复现。最终隔离 10 项通过，含 8 项新增 | [141](../../qa-ui-auto-tests/cases/TC-AGENT-141-codex-decision-delivery.testcase.yaml)、[143](../../qa-ui-auto-tests/cases/TC-AGENT-143-claude-decision-delivery.testcase.yaml) |
| [R2796–R2800](rounds-2796-2800.md) · [`bacc27a68`](https://github.com/engcapa/taomni/commit/bacc27a6851113b8fadf14f159cc83b61244a201) | 离线 ACP 审批。旧版 22 项失败、6 项通过。修复后前端 8 文件 184 项通过 | [065](../../qa-ui-auto-tests/cases/TC-AGENT-065-windows-acp-text.testcase.yaml) |

## 结果归属

- [逐项复核](review-2701-2800.md)列出全部任务、验收条件、业务域和预设。工具新增分域核对。旧版调换 SSH 与 SFTP 动作仍通过，导出也缺分域字段。修正后 17 项工具回归通过。首次提取快照漏带工作流文件的失败未计入复现。
- 各组提交分别检查重构边界与编排契约。Rust 改动文件检查通过，全仓格式仍有与原基线相同的 105 处差异。完整 TypeScript 在 `fb6fc354f` 与 `42e345812` 各通过一次。不同提交的结果独立记录。
- `42e345812` 的开发契约和目录审计通过。全仓 1,897 条用例声明中仍有 876 个必选控件未覆盖，10 个选择器尚未归入功能。183 项仅用于三平台选例计划。没有派发工作流。
- 较早完整 Core 的 `216ec83b5` 快照抽跑 417 项，其中 407 项通过，10 项失败。单独抽跑的 65/66 含同一处 R2268 失败。修订后复验使用 R2745 及后续两组前提修正的独立源码树 `7fe879c1c`。其结果单独跟踪，不包含后面增加的生产实现。
- 本页未取得浏览器、桌面宿主、移动设备、实机 Windows、真实 Git 场景、SSH、提供方、扣款、签名或升级结果。隔离单元、编译、静态检查和场景设计均不可计作这些验收。
