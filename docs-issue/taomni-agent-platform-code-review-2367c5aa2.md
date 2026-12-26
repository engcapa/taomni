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

## 二、整改实施与增量复核

基线后的首批实现为 `9c4f6957f`（R5-01 至 03）和 `caae4eaf7`（R5-04 至 06）。增量复核继续检查事务提交失败、真实消费者、历史数据库、多回合恢复和清理失败。`b1ab25684` 单独处理 Git 竞速回滚和路径保全。其余实现整合了工作区已有的 R5-07、08 部分代码，见本轮本地提交 `601a28780` 与 `2236cc906`。文档与验收口径另行提交。

| 编号 | 已实施的变更 | 可复核的证据与边界 |
|---|---|---|
| R5-01 | `approval.rs` 仅持久化动作摘要。MCP 操作表在等待审批及允许重试期间暂存正文，提案和领取时复核授权。撤销、审批关闭、恢复扫描及备份清除相应正文 | `r5_p0_mcp_delegate_tests.rs` 经回环 HTTP 验证跨授权拒绝、磁盘失败重试和一次消费。另在原子替换后注入 SQLite 结算失败，确认不重写且备份无标记正文。`mcp_recovery.rs` 复用 `effect.reconcile` 核对目标摘要，拒绝不一致的确认 |
| R5-02 | `task.create` 与 `delegate.task` 共同校验当前派发、子树、依赖和授权。`delegated_tasks` 绑定父授权，子派发继承标签、目的地、期限上限。已失效的授权不参与新领取 | `r5_p0_mcp_delegate_tests.rs`、`dispatch_all_commands_tests.rs` 覆盖不同 Run、兄弟子树、伪造来源、子派发继承及父授权撤销。合法协调者明确授予 `delegate.task` |
| R5-03 | `domain_auth.rs` 使用派发绑定的授权和未隔离工作树，按动作、标签、目的地及有效期决策。审批 ID 与实际执行参数分开校验 | `r5_p0_domain_auth_tests.rs` 覆盖未授权动作、自报权限、范围外 SQLite、真实文件写入、篡改拒绝和重复消费 |
| R5-04 | SSH 先登记执行身份再发送。未发出 start 的探测失败允许重试，结果未知时只可按原 ID 对账。v8 迁移保留旧重复记录并阻止新重复启动 | `r5_p0_ssh_handoff_tests.rs`、`r5_regression_tests.rs`、`r4_p0_worktree_ssh_tests.rs` 覆盖并发、丢响应、重启、租约与旧库迁移 |
| R5-05 | 真实重连接管、重派与放弃触发消费换代。`mail.ack` 在同一事务绑定收件主体、投递及代次并完成交接，保留显式确认的幂等语义 | `r5_handoff_tests.rs`、`r4_p0_auth_handoff_tests.rs` 检查旧消费者拒绝、已消费证明与唯一投递 |
| R5-06 | 只沿显式依赖和 Core 写入的 `revision_origins` 取产物。匹配最近成功派发及工作树所有者，逐一核对完整性、隔离状态和 Git 引用 | `r5_p0_dag_integrity_tests.rs` 覆盖缺失、部分、不一致、隔离、引用漂移、失败派发和可执行正例。多个上游树不同则停下，需显式集成 |
| R5-07 | 分开记录供应商请求、原生回合和本地预留。恢复前订阅快速事件，按提供方、账号、会话及匹配的请求或回合归属。已确认账单可下调估算，Claude 流式累积保留各计数峰值 | `r5_p1_usage_ssh_prod_tests.rs`、`r5_regression_tests.rs`、`usage_scanner.rs` 覆盖多请求、两回合、乱序、迟到更正、跨账号及重启。云端真实账单仍缺 |
| R5-08 | `CoreState` 装配 Vault 支持的传输，UI 只提交引用及路径，启动先探测 v1。续租、停止按版本、身份、退出状态和证据判定。未结执行禁止改绑环境 | 生产初始化加回环服务验证锁定、凭据缺失、原始密钥拒绝、探测、启动、停止。远端需另行部署[兼容执行器](../docs-feature/taomni-agent-platform/ssh-executor.md) |
| R5-09 | `dispatch_cmd.rs` 在通用幂等缓存前校验 IM，消息表去重也复核当前策略 | `r4_p1_p3_domain_tests.rs` 用完全相同的请求 ID 和参数重放，撤销后拒绝 |
| R5-10 | `run.approve` 取消和人工 `worker.stop` 均覆盖 Built-in 未完成的检查阶段。`settle_terminal_run` 统一处理混合终态和未结阻塞 | `local.rs` 两线程在第二阶段持槽时取消，断言三任务状态、Run 终态和槽位释放。集成场景增加重启后已取消计划零派发断言 |
| R5-11 | 竞速共用创建与回滚逻辑，核对 Git 仓库、工作树、分支、基准提交、状态和实时树。用非强制 Git 移除与预期 OID 删除分支 | `r4_p1_usage_race_tests.rs` 注入第二选手失败。干净资源回滚，已有资源不变，新写入文件保留并锁定工作树。无法确认归属时不尝试删除 |
| R5-12 | Git 路径用 NUL 分隔，Unix 保留反斜杠。不能转换为协议字符串时拒绝处理。忽略文件只有命中固定配置且与源文件字节一致才可清理 | `r5_regression_tests.rs` 覆盖无效 UTF-8、重命名和反斜杠，`worktree_mgr_tests.rs` 覆盖复制、保全、后续改动和清理失败 |
| R5-13 | 032 使用 `platform_workspace_root`，033 和 034 使用 `git_diff_repo` 与 HEAD。同步策略、依赖、功能清单和控件目录 | `selection.json` 核对 032 覆盖三端双模式、033 覆盖三端原生、034 仅 Linux 原生。尚未运行托管用例 |

## 三、本地验证与待办

- `cargo test --offline --locked --lib orchestration`：124 passed, 0 failed, 9 ignored。`mobile::im_adapter::commands_tests` 8 passed，`runtime::bootstrap::tests` 14 passed，`taomni-cli` 5 passed。`cargo test --offline --locked --test integration --no-run` 编译通过。
- Vitest 64/64，`pnpm test:tools` 229/229（4 OS skip），`pnpm build` 通过。`pnpm check:refactor`、66 条编排协议契约、`qa_ui_auto.audit --gate` 和 9 个 `native-release` 计划通过。
- `git diff --check` 通过。改动 Rust 文件定向 rustfmt 通过。全仓格式检查仍有历史范围外 `src-tauri/src/backup`、`src-tauri/src/browser` 和 `vendor` 差异。

复核期间保留了原有失败断言。修正了旧 SSH 测试服务不理解 v1 探测、第二回合事件漏读、流式缓存计数回退、合法协调者缺少授权以及受控复制文件误判。新增委派用例同时存在四个任务，仅在该测试设置四个槽位，生产默认仍为三个。

当前缺少匹配源码的三端浏览器和原生 release、集成执行、ui-contract、完整 crash-regression 及真实外部与发布回执。解除条件和选例命令见[交付计划 §0 和 §3.2](../docs-feature/taomni-agent-platform/delivery.md)。未推送、未派发工作流、未发布，未使用真实外部凭据或向外部对象发送消息和写入。
