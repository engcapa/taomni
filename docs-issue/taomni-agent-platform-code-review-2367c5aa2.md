# Taomni 多 Agent 平台第五轮代码复审与整改台账 · 2367c5aa2

**审核基线**：分支 `feat/agent-platform-design`，提交 `2367c5aa2b50addad1bf5b056f8289962394db5a`（`2367c5aa2`）。

**基线 Git 推送记录核实（本地可观测事实）**：
- `refs/heads/feat/agent-platform-design`（整改前）与 `refs/remotes/origin/feat/agent-platform-design` 均指向 `2367c5aa2b50addad1bf5b056f8289962394db5a`。
- 本地 reflog（`refs/remotes/origin/feat/agent-platform-design`）记录该远端跟踪分支在 `aa0f33eb6` 之后先后于 `c064837f0`、`6c3ed31a3`、`289c3ae44`、`2367c5aa2` 发生过 `update by push`。本台账仅如实记录 Git 引用与 reflog 状态，不对未经核实的推送操作归因于具体人员。
- 本轮（R5-01～R5-13）所有新增整改提交仅保留在本地分支 `feat/agent-platform-design`，未经明确授权不推送远端、不触发 GitHub 工作流、不发布、不使用真实外部凭据或向真实外部对象发送消息及写入。

依据 [AGENTS.md](../AGENTS.md)、[总体设计](../docs-feature/taomni-agent-platform-design.md)、[实现详细设计](../docs-feature/taomni-agent-platform-detailed-design.md)、[上游对照](../docs-feature/taomni-agent-platform/upstream.md)、[交付计划](../docs-feature/taomni-agent-platform/delivery.md)、[第四轮复审台账](taomni-agent-platform-code-review-6c3ed31a3.md)、[UI-STANDARD](../docs-feature/ui-standard/UI-STANDARD.md)、[ENFORCEMENT](../docs-feature/ui-standard/ENFORCEMENT.md)、[qa-ui-auto](../.agents/skills/qa-ui-auto/SKILL.md) 及 [CI 手册](../qa-ui-auto-tests/ci/README.md)。

---

## 一、原始复审发现与验收要求（基线 `2367c5aa2` · 原文保留）

### P0 必须优先整改

| 编号 | 复审发现与验收要求 |
|---|---|
| **R5-01 外部 MCP 审批写入** | 修复 `p3_external_mcp_rpc.rs` 查询 `approvals` 表不存在的 `command`、`canonical_args_json` 字段问题。建立完整、可恢复的审批操作记录，实现审批绑定、重新鉴权、原子写入及失败恢复。必须验证实际写入成功、重复消费拒绝和写入失败恢复。 |
| **R5-02 跨 Run 委派** | 统一 `task.create` 与 `domain.execute → delegate.task` 的事务级权限校验，修复 `delegate_mcp.rs` 直接调用 `create_task` 绕开主体归属校验的问题。覆盖跨 Run、跨子树、父任务归属及权限衰减。 |
| **R5-03 域执行权限** | 统一 `domain_dispatch.rs` 所有 action 的权限、资源、目标、有效期及授权范围校验。禁止依赖调用方自报授权。覆盖 SQLite、备份、基础设施、个人数据、媒体及委派等全部入口，增加授权存在但缺少对应 action 的负例。 |
| **R5-04 SSH 幂等与恢复** | 远端执行前持久化稳定执行身份及状态，阻止已有有效执行的重复启动。响应丢失、断线或结果未知时保留执行记录，禁止盲目重试。覆盖并发启动、响应丢失、重启恢复、租约过期及可信停止证明。 |
| **R5-05 交接消费代次** | 将 `bump_mailbox_generation` 接入真实消费者接管及重连生命周期。通过生产入口验证旧消费者失效、真实消费确认、断线重连与唯一投递，禁止仅在测试中手动提升代次。 |
| **R5-06 DAG 产物完整性** | 修复 `supervisor_context.rs` 上游产物选择逻辑，严格绑定成功派发、完整性、隔离状态、`artifact_ref` 和 tree OID。缺失、`partial`、`inconsistent` 或失效产物必须阻止下游验证，避免错误成功。 |

### P1 必须整改

| 编号 | 复审发现与验收要求 |
|---|---|
| **R5-07 用量对账** | 区分真实 provider request ID、native turn ID 与本地回合 ID，覆盖 ID 不同、多请求、多轮、乱序、迟到更正和重启对账，确保账本与预算一致。 |
| **R5-08 SSH 生产接入** | 补齐受信密钥配置、Vault 凭据解析、生产传输装配及远端执行器部署契约，消除仅测试注入密钥的缺口。 |
| **R5-09 IM 重放** | 确保通用幂等缓存返回前重新校验当前 IM 策略，使用完全相同的 `requestId` 和参数验证撤销后拒绝。 |
| **R5-10 Built-in 取消** | 统一检查运行期间取消与 Run 终态收敛，解决 `completed + cancelled` 后 Run 永久 `active`，增加真实并发竞争回归。 |
| **R5-11 竞速回滚** | 删除前验证工作树所有权、内容及分支状态，禁止 Git 删除失败后直接 `remove_dir_all`，无法证明安全时隔离保留。 |
| **R5-12 路径保全** | 消除 Git 路径处理中有损 UTF-8 转换及无条件反斜杠替换，保持平台原始路径语义，无法可靠捕获时禁止强制清理。 |
| **R5-13 三端 QA** | 修复 `TC-AGENT-033` 的相对路径及平台能力错误，使用真实 Git fixture，Linux Built-in 专属验证与三端通用批准取消验证分离。同时核查 `TC-AGENT-032` 的跨平台路径兼容性。 |

### 实施与验收总要求

1. 每项先追踪生产调用链、建立失败复现或回归测试，再实施修复并验证通过。禁止通过放宽断言、伪造数据、仅修改 mock 或测试专用注入掩盖问题。
2. 保留既有功能及历史回归覆盖，遵守模块边界、文件行数、UI 标准、权限隔离及兼容性要求。
3. 同步更新受影响的 Vitest、Rust 单测、integration 场景、qa-ui-auto 用例、`policy`、`dependencies`、`feature-list` 和 `testid-catalog`。
4. 分阶段本地提交，使用 Conventional Commits，每阶段记录对应 R5 编号及验证结果。
5. 完成本地允许范围内的 Rust 单测、集成编译、前端测试、工具测试、协议契约、`check:refactor`、`build`、格式及 diff 检查。
6. 执行 `dev_contract`、`audit --gate` 及三端 `native-release` CI plan。`case-ids` 必须使用展开后的完整编号，禁止使用 `TC-AGENT-001..033` 缩写。
7. 全面更正 `delivery.md` 的完成状态、能力矩阵、AC 验收表和 BLOCKED 清单。严格区分源码完成、本地验证通过、托管验证通过、外部条件阻塞。
8. 核实已有 Git 推送记录，如实记录当前分支状态，不得将未经核实的操作归因于具体人员。
9. 未经明确授权禁止推送、触发 GitHub 工作流、发布、使用真实外部凭据或向真实外部对象发送消息及写入。浏览器、原生、跨进程和实机验证遵循 `AGENTS.md` 的托管执行要求。

---

## 二、整改实施台账（进行中，按阶段追加解决方案、提交 SHA、测试证据及剩余阻塞）

> 待各阶段修复与本地验证完成后逐项回填。
