# Taomni 多 Agent 平台第三轮代码复审 · 0b80b6b0f

**Request Changes，暂不合并。** 审查范围为 `feat/agent-platform-design` 上 `775c4bb48..0b80b6b0f`，共 3 个提交、62 个文件。下文 R3 表示第三轮复审，与产品阶段 P3 分开编号。**本轮起用户已授权开发 P3**，上一轮的排除范围仅描述历史。

依据为[上轮 CR-01～20](taomni-agent-platform-code-review-775c4bb48.md)、[首次审查](taomni-agent-platform-review-20261225.md)、[总体设计](../docs-feature/taomni-agent-platform-design.md)、[详细设计](../docs-feature/taomni-agent-platform-detailed-design.md)、[交付矩阵](../docs-feature/taomni-agent-platform/delivery.md)和[上游对照](../docs-feature/taomni-agent-platform/upstream.md)。下表中文件名默认相对 `src-tauri/src/orchestration/`，其他路径相对仓库根。行号固定在本轮 HEAD。

## 已核实的进展

应用启动已挂接监督与自动化循环，移动克隆改用临时目录，普通只读 IPC 不再无条件发送事件。迁移已改读实际聊天表并加入启动流程，扫描计数已统一为 recordsUpserted，竞速命令已有分发分支。保留这些修复和回归用例。交付文档第 10、130 行的全量完成声明仍需更正。

## 优先修复的阻断项

| 编号及原问题 | 代码证据与影响 | 通过条件 |
|---|---|---|
| R3-01 · CR-02/20 | `src/stores/orchestrationStore.ts:259–277` 根据 `gates.rs:208` 走 run.plan。`plans.rs:92` 全部写 planOnly，`dispatch.rs:76–82` 普通领取排除这些任务，未找到确认后解除标记的路径。竞速及后续修订也在 `checkpoints.rs:633`、`diff_review.rs:434` 被标为计划。`checkpoints.rs:736–765` 只验参赛身份就记录胜者。 | 保留预览与显式授权，确认后原子转为可领取，绑定真实项目、完整目标和授权。由 Fleet 原生入口验证批准前零启动、批准后只启动一次、取消及重启。修订能继续执行，竞速实际运行并仅从有效结果选胜。 |
| R3-02 · CR-06 | `checkpoints.rs:136–165,257–261` 跳过超限文件、链接等并返回 Partial。`worktree_mgr.rs:296–306,353–373,471–510` 不验证完整性，只查成果记录是否存在便强制清理，Git 失败还会递归删除。`supervisor.rs:670–718` 仅以 is_ok 判断保存成功。 | 未保存的修改、捕获后新修改、不可读文件、状态查询失败均阻止自动删除并保留可恢复目录。覆盖超限文件、暂存删除、二进制和清理失败，逐文件验证可恢复内容。 |
| R3-03 · CR-04 | `checkpoints.rs:385–460,486–494` 原地恢复目标可独立指定，非 Git 目录被当成无修改，git status 报错也按空处理，随后强制写文件。新建模式只导出目录。预览哈希未绑定目标当前版本。 | 核验受管工作树和仓库身份，预览绑定当前 HEAD 与文件版本。拒绝未知、漂移、非受管及有冲突目标。默认还原到全新工作树并核对新增、删除与修改。 |
| R3-04 · CR-01 | `src-tauri/src/mobile/orchestration_routes.rs:167–201,522–545` 仅限定 git add 的参数，随后提交整个原有索引。已有暂存文件也会被提交，回执却只列请求文件。远端源只校验协议格式，克隆代理取自请求。 | 隔离提交范围，逐项校验字面文件路径和实际提交差异，保留其他暂存内容。覆盖已有暂存、HEAD 漂移、失败回滚、主机授权来源和代理。 |
| R3-05 · CR-07/14 | `src-tauri/src/mobile/orchestration_routes.rs:29–55,204–280` 依赖请求头或地址段判断传输可信，快照、事件及答复没有同等保护。`src-tauri/src/mobile/settings.rs:148–163` 仅凭设备 ID 写入本人核验时间。 | 由宿主验证真实加密链路和明确本人确认。明文拒绝敏感读写，撤销立即生效，重连重新核对目标、generation 和 revision。 |
| R3-06 · CR-07/10/16 | `src-tauri/src/agent/cc_bridge/mcp_http/tools.rs:321–390` 将桥接会话直接映射为 Coordinator，Run/父任务取自参数，权限取 requested_scope。`domain_dispatch.rs:34–87,150–206,408–443` 人类身份即视为已批准，根、会话和部分授权来自请求。未见生产调用 authorize_from_live_registry。 | Core 从当前会话、dispatch、epoch 和真实授予记录解析权限，审批绑定目标、动作和参数并单次消费。锁库、跨 Run、过期、插件停用均验证无副作用。P3 三个入口复用该授权边界，保持身份隔离。 |
| R3-07 · CR-05 | `supervisor.rs:114–205,362–429` 先将回答记 delivered 再实际投递，工作树、目录和租约创建失败仍可直接返回。`supervisor_events.rs:131–138` 对 active 异常断开不做状态处理。`supervisor_loop.rs:180–195` 忽略处理结果，事件任务持有 Actor，不能只等通道关闭。 | 区分待投递、已确认、结果未知，失败可核对且不重复。测试无效基线、写租约失败、Actor 异常退出、审批期间断线、重复停止、进程树及事件任务退出。 |
| R3-08 · CR-11 | `budget_store.rs:416–436` 每次拒绝都追加 budget.blocked，任务仍 ready。`service.rs:527–537` 广播后，`supervisor_loop.rs:92–100` 收到任意事件便再次领取。持续超限时可能形成写库反馈循环。 | 仅在阻塞状态变化时发事件，预算变化后再唤醒。长时间阻塞时事件数、WAL 和 CPU 有界，其他 Run 仍能推进。 |

## 尚未完成的功能与验证

| 编号及原问题 | 证据与整改验收 |
|---|---|
| R3-09 · CR-08 | `domain_dispatch.rs:278–343` 使用请求指纹查资格，实际另用 dbPath 打开文件。固定操作与自由查询共享传入 SQL 的执行分支。必须从实际连接派生身份，固定操作使用后端固定语句。`db_qualification_probes.rs:164–183,323–330,428–435` 的任务中止或客户端超时不足以证明服务端操作停止。补驱动取消与服务端确认，证据不足保持关闭。 |
| R3-10 · CR-10 | `domain_exec.rs:150–168,219–223` 的 SSH/SFTP 仅生成预览和游标，LSP 只回显工作区。`domain_p2.rs:111–190` 部分动作仍只返回状态 JSON，`domain_dispatch.rs:339–343` 部分数据库动作只返回资格。逐项对照 §5.2 接入真实服务，断言目标端结果、拒绝与取消，未实现返回 ToolUnavailable。 |
| R3-11 · CR-11/17 | `budget_store.rs:370–416,468–493` 只取首个预算，缺估算时可只预留 1 nano。多轮将整笔计量记给第一个预留，其余再记预估值。`usage_ledger.rs:198–292,375–410` 跨源匹配缺账号和 provider 维度，删除旧记录时可能丢 dispatch 关联。按账户与 Run 同时约束，逐轮核销，覆盖同名会话、乱序和多轮重启。 |
| R3-12 · CR-12 | `automation_rt.rs:253–273,358–372` 的 Cron 和 Webhook 只创建 Run，`scheduler.rs:147–185` 未创建 Task。空 active Run 还会阻止后续触发。`automation_loop.rs:51–68,235–282,363–389` 把未锁库视为凭据可用，轮询依赖自定义差量字段，`dispatch_ext.rs:252–257` 还接受调用端 poll。验证触发到结算、重放、重叠、真实 GitHub checks/reviews 格式及退避。 |
| R3-13 · CR-13/14 | `src/stores/orchestrationStore.ts:374–410` 依赖 task.handoff，`gates.rs:255` 的原生任务投影未提供它。`handoff_rt.rs:301–355` 把邮箱入队记为 injected。桌面未找到两个移动授权命令的 UI 调用，`mobile-web/src/OrchestrationPanel.tsx:100` 固定传 /workspace，默认授权根为 profile 下的 mobile-workspaces。补真实授权、目标选择、预览、收件端确认、离线恢复与交接结果。 |
| R3-14 · CR-15 | `listener_win.rs:139–169,188–195` 仅 connect 有超时，连接后半帧读写可无限等待，停止时同步 join。加入可取消 I/O 和有界退出，在 Windows 验证半帧、重连和停机。 |
| R3-15 · CR-19 | `src-tauri/src/commands/orchestration.rs:17–22` 吞掉 Settings 代理解析失败。`src/components/agents/FleetUsageView.tsx:142,164` 无参刷新，`dispatch_cmd.rs:569–605` 无端点时重新保存内置价格。统一读取已保存配置，代理错误立即报告，重试保持路由与最后可信价表。 |
| R3-16 · CR-20/验收 | `dispatch_all_commands_tests.rs:70–82` 用 Human 和空参数，只排除 unknownCommand，coord 未执行。为各命令验证合法主体、拒绝主体、参数、响应和可观察结果。数据库测试 `db_qualification_tests.rs:116,195,286` 缺依赖直接 return，改为显式未执行并核对 CI 能力。 |

## 本轮独立验证及证据边界

- 直接抽取 `dispatch.rs` 的 ready 查询，在内存 SQLite 用相同 active Run 和 ready Claude Code Task 对照。普通领取传入空 Run 过滤条件，带 planOnly 的候选数为 0，普通任务为 1。此实验只验证选择规则。
- `src-tauri/tests/integration/orchestration.rs:305–337,384–478` 使用 Python 测试 Worker、显式配置的客户端及 run.create + task.create。可用于验证监督者和子进程协议，未经过 Fleet 的 run.plan 或真实云端模型。压测也使用脚本 Worker。保留此层，再补产品入口测试。
- Node 22.22.0 下两次运行 `pnpm exec vitest run src/components/agents/__tests__ mobile-web/src/OrchestrationPanel.test.tsx mobile-web/src/InstanceView.test.tsx`，均为 **58/58**，桌面 6+35+6，移动 1+10。与 delivery.md 第 14 行的 59 项相差 1，需核对计数来源。契约脚本和 git diff --check 通过。
- 本批只修改 TC-AGENT-030 一条 YAML。未独立重跑 Rust、全量构建、浏览器、原生、跨进程或远端工作流。旧 QA 原始产物已清理，无法独立核验已报告的回执。按 AGENTS.md 设计真实入口回归，保留原始证据，区分本地验证、托管待运行和缺外部条件。

## 新范围与交接

1. 逐项回填 R3-01～16 与原 CR-01～20 的关联、提交、回归、证据及剩余风险。保留历史结论，更新 delivery.md §0、TASK-24、AC-16、V-16 和末尾旧指令中对当前范围的描述。
2. 现在可以并行开发 P3。按总体设计 §14.4、详细设计 §10.2、交付矩阵 TASK-24a/b/c、AC-04/16、V-16、TC-ORCH-015 实施三个独立开关。SSH 环境验证身份、远端租约、停止证明及失联对账。Bots/IM 分离派活与审批资格、白名单和去重。外部 MCP 独立监听、身份和资源范围，默认只读，最长七天，可撤销，监督操作由本人端审批。对外启用前验证 R3-05/06 的共享授权边界。
3. 延续 TASK-25/26、三端原生和窗口/IME、真实登录模型双回合、其余七类数据库、签名安装升级和 G1–G11。按仓库规则准备托管验证，缺权限或外部条件时注明 BLOCKED 及解除条件，继续其他工作。开发授权不包含推送、远端工作流、发布或向真实外部收件人发送消息。

---

## 整改台账与本机验证证据（R3-01～R3-16 及 P3 TASK-24a/b/c）

> **整改分支**：`feat/agent-platform-design`（仅本机提交，未推送 GitHub，未触发远端工作流/发布，未向真实外部收件人发送消息）
> **分段提交**：`d6ba551d4`（R3-01～R3-16 后端阻断与回归）→ `de9f35686`（P3 TASK-24a/b/c 完整实现与 62 命令契约同步）→ `899243cba`（R3/P3 桌面与移动 UI、真实 Fleet 入口 E2E、`TC-AGENT-031/032/033`、Resident Turn-2 与 `WriterLease::drop` 修复）→ `776d1728c`（R3-11 乱序 confirmed→provisional 跨源对账修复）→ 本文档收尾提交。

### 1. R3-01～R3-16 逐项整改台账

| 编号及关联 CR | 修复提交 | 生产实现与调用链变更 | 暴露原缺陷的回归测试 | 当前状态（已实现 / 已接入 / 已本机验证 / 待验证） |
|---|---|---|---|---|
| **R3-01** · CR-02/20 | `d6ba551d4`, `899243cba` | 新增 `run.approve` 原子解除 `planOnly` 并校验绑定 `projectId`/`baseRef`/scope 与防重复批准（`plans.rs`）；桌面 `FleetTaskDetail` 与 `orchestrationStore` 接入预览批准/取消卡片；修订任务（`diff_review.rs`）与竞速参赛任务（`races.rs`）设为 `planOnly=false` 且 `race.select` 强制校验真实完结结果；修复 `supervisor_loop.rs` 驻留 Actor Turn-1 空闲不提前结束事件泵 | `orchestration_fleet_entry::orchestration_fleet_product_entry_plan_approve_cancel_revision_race_and_restart`、`checkpoints_tests::r3_01_race_contestants_are_claimable_and_winner_selection_requires_verified_completion`、`wire_flows_tests::r3_01_r3_06_r3_13_r3_15_*`、`r3_regression_tests::r3_01_r3_06_r3_12_*`、Vitest `FleetP0bFeatures`、原生 `TC-AGENT-033` | **已实现 · 已接入 · Linux 本机实测通过**（真实 Fleet `run.plan`→取消→批准→3 任务 DAG→修订→竞速→重启闭环与 `com.taomni.app.qa` 原生 `TC-AGENT-033`）；**待验证/BLOCKED**：云端已登录 Claude/Codex 账号两回合实测与 Win/macOS 托管原生 |
| **R3-02** · CR-06 | `d6ba551d4` | Schema v5 扩展 `worktree_artifacts.{completeness, skipped_json, status_fingerprint}`；`checkpoint_git.rs`、`worktree_mgr.rs`、`supervisor.rs` 在清理前强制核验 `Complete`、零跳过项、捕获后无新修改/不可读文件及 `git status` 成功，任一不满足均拒绝自动删除并保留可恢复目录 | `worktree_mgr_tests::r3_02_partial_oversized_post_capture_edit_unreadable_and_git_failure_block_cleanup` | **已实现 · 已接入 · Linux 本机已验证**（覆盖超限文件、暂存删除、二进制、捕获后修改、不可读与 git 失败）；**待验证**：Win/macOS 文件锁与权限差异 |
| **R3-03** · CR-04 | `d6ba551d4` | `checkpoints.rs` 强制核验受管工作树与仓库身份，预览哈希绑定当前 `HEAD` 与文件状态；拒绝未知/漂移/非受管/非 Git/冲突/Partial/活跃进程原地恢复；默认还原至全新受管工作树并逐文件校验新增、删除与修改 | `checkpoints_tests::temp_index_checkpoint_restores_managed_worktree_and_enforces_r3_03_in_place_guards` | **已实现 · 已接入 · Linux 本机真实 Git 仓库已验证**；**待验证**：Win/macOS 托管原生 |
| **R3-04** · CR-01 | `d6ba551d4` | `mobile/orchestration_routes.rs` 改用独立临时 `GIT_INDEX_FILE` + `git commit-tree` + `update-ref` 隔离提交范围，完整保留用户既有暂存索引，逐项校验字面路径与实际提交差异、检测 `HEAD` 漂移与失败回滚；克隆强制核验主机授权来源白名单与主机代理配置 | `mobile::orchestration_routes::tests::mobile_orchestration_enforces_r3_04_isolated_commit_host_clone_proxy_and_r3_05_transport_and_challenge` | **已实现 · 已接入 · Linux 本机真实 Axum 回环与 Git 仓库已验证**；**待验证**：真机远程实测 |
| **R3-05** · CR-07/14 | `d6ba551d4`, `899243cba` | `mobile/orchestration_routes.rs` 由宿主核验真实 TLS/回环加密链路（明文拒绝 snapshot/events/answer/approve/workspace）；`mobile/settings.rs` 改用两步本人核验挑战（`mobile_device_begin_person_verify` → `mobile_device_verify_person`）；桌面 `FleetMobileDevicesSection.tsx` 接入真实命令；撤销即时 `401`，重连核对 `expectedTargetId`/`expectedGeneration`/`revision` | `mobile::orchestration_routes::tests::mobile_orchestration_enforces_r3_04_*`、Vitest `FleetP0bFeatures` & `OrchestrationPanel.test.tsx`、浏览器+原生 `TC-AGENT-032` | **已实现 · 已接入 · Linux 本机已验证**；**待验证**：真机 TLS/外网通道实测 |
| **R3-06** · CR-07/10/16 | `d6ba551d4`, `de9f35686` | `cc_bridge/mcp_http/tools.rs` 改为从真实桥接会话/dispatch/epoch 派生主体（忽略调用方自报角色/Run/scope）；`domain_auth.rs` 实现绑定目标+动作+参数的单次消费审批；`bootstrap.rs` 将实时 `PluginRegistry` 注入 `OrchestrationService` 并在 `domain_dispatch.rs` 调用 `authorize_from_live_registry`；Vault 锁定在 `dispatch_cmd.rs`/`service.rs` 实行 fail-closed（`VaultLocked`）；P3 三入口全部复用此授权边界 | `r3_regression_tests::r3_01_r3_06_r3_12_*`、`wire_flows_tests::r3_01_r3_06_r3_13_r3_15_*`、`delegate_mcp::internal_delegate_task_*`、`p3_tests` / `p3_mcp_tests` | **已实现 · 已接入 · Linux 本机已验证**；**待验证**：签名模块包跨端托管矩阵 |
| **R3-07** · CR-05 | `d6ba551d4`, `899243cba` | `supervisor.rs`/`supervisor_launch.rs`/`supervisor_events.rs`/`supervisor_loop.rs` 区分待投递/已确认/结果未知（失败不提前标 delivered）；工作树/目录/租约失败回滚并报告；活跃 Actor 异常断开即刻转 `EXIT_UNVERIFIED`/fenced；事件任务绑定退出证明与有界停机；`WriterLease::drop` 显式 `unlock()` 防 Linux 并发 `fork()` 短暂持锁 | `r3_regression_tests::r3_07_supervisor_start_failure_abnormal_disconnect_idempotent_stop_and_bounded_shutdown`、`orchestration_production_entry_full_lifecycle_e2e`、`orchestration_lifecycle_tests` | **已实现 · 已接入 · Linux 本机已验证**；**待验证**：Windows 进程树与 Job 托管实测 |
| **R3-08** · CR-11 | `d6ba551d4` | Schema v5 新增 `budget_blocks` 持久化阻塞状态表；`budget_store.rs` 仅在状态翻转时发一次 `budget.blocked`，预算未变更时抑制重复唤醒，其他 Run 正常推进，事件数/WAL/CPU 有界 | `budget_store_tests::r3_08_budget_blocked_emits_once_no_feedback_storm_and_unblocks_only_on_budget_change` | **已实现 · 已接入 · Linux 本机已验证** |
| **R3-09** · CR-08 | `d6ba551d4` | `domain_auth.rs` 从实际打开连接派生数据库身份（不再采信请求指纹），固定元数据操作改用后端固定 SQL 语句（`pragma_table_info(?1)` 等）；`db_qualification_probes.rs` 接入真实驱动取消与服务端确认（MariaDB `KILL QUERY` + `PROCESSLIST`、PostgreSQL `pg_cancel_backend` + `pg_stat_activity`） | `db_qualification_tests` 全部 4 引擎（SQLite / Redis 7.4.1 / MariaDB 12.1.2 / PostgreSQL 10.0）实机运行通过（`--include-ignored` 零跳过） | **已实现 · 已接入 · 4 引擎 Linux 实机已验证**；**BLOCKED**：其余 7 类数据库缺本机服务端实例，自由 SQL 默认保持锁定关闭 |
| **R3-10** · CR-10 | `d6ba551d4` | `domain_dispatch.rs`/`domain_exec.rs`/`domain_p2.rs`/`domain_download.rs` 对照 §5.2 接入真实后端服务（SQLite、Git/FS、固定会话 SSH/SFTP 绑定、备份 `backup_to_path`+SHA256、Range 断点续传下载等），未接通外部驱动项统一显式返回 `ToolUnavailable`，禁止伪状态 JSON | `domain_p2_tests::hard_forbidden_and_p2_domains_enforce_all_security_gates`、`domain_p2_tests::verified_resumable_download_*`、`domain_exec` 单测、`wire_flows_tests` | **已实现 · 已接入 · Linux 本机已验证**；**待验证**：Win/macOS 托管原生与外网代理 |
| **R3-11** · CR-11/17 | `d6ba551d4`, `776d1728c` | `budget_store.rs` 同时约束 Account 与 Run 全部匹配预算、缺少估算时在有预算策略下拒绝启动（不再 1 nano 绕过）、多轮按 `(scope_key, turn_id)` 逐轮精确核销；`usage_ledger.rs` 跨源对账绑定 `(provider_instance, account_scope, session_id, category)`，支持 provisional→confirmed 与**乱序 confirmed→provisional** 双向合并且保留 `dispatch_id` | `budget_store_tests::r3_11_simultaneous_account_and_run_budgets_strict_unbounded_and_per_turn_settlement`、`budget_store_tests::r3_11_cross_source_usage_handles_same_session_accounts_out_of_order_and_multi_turn_restart`、`usage_scanner::cr17_*` | **已实现 · 已接入 · Linux 本机已验证**；**待验证**：已登录云端双源账单对账 |
| **R3-12** · CR-12 | `d6ba551d4` | `automation_rt.rs`/`scheduler.rs` 使 Cron 与 Webhook 同时创建 Run 与可执行 Task（消除空 active Run 阻塞后续触发）；`automation_loop.rs` 核验真实 Vault 凭据可用性、解析标准 GitHub `/check-runs` 与 `/reviews` 及 `429` 退避；`dispatch_ext.rs` 拒绝调用端伪造 `poll` 载荷 | `r3_regression_tests::r3_01_r3_06_r3_12_*`、`r3_regression_tests::r3_12_poll_github_pr_snapshot_reads_standard_check_runs_reviews_and_429_backoff`、`automation_loop::cr12_*`、`automation_rt_tests` | **已实现 · 已接入 · Linux 本机回环已验证**；**待验证**：真实外网 GitHub API 托管长跑 |
| **R3-13** · CR-13/14 | `d6ba551d4`, `899243cba` | `gates.rs` 原生任务投影补齐 `task.handoff`（`json(...)` 数组，含 `deliveryState`/`previewHash`/`fields`）；`handoff_rt.rs` 保持 `pending` 直至收件端 `handoff.ack` 转 `injected`；桌面 `FleetMobileDevicesSection.tsx` 接入真实授权命令；`mobile-web/OrchestrationPanel.tsx` 改为选择 `authorizedWorkspaceRoots`、绑定 `expectedGeneration`/`expectedTargetId` 并在 `localStorage` 保留离线草稿 | `wire_flows_tests::r3_01_r3_06_r3_13_r3_15_*`、`handoff_rt` 单测、Vitest `FleetP0bFeatures` + `OrchestrationPanel.test.tsx`、浏览器 `TC-AGENT-031`、浏览器+原生 `TC-AGENT-032` | **已实现 · 已接入 · Linux 本机已验证**；**待验证**：真机离线重连与跨端 |
| **R3-14** · CR-15 | `d6ba551d4` | `listener_win.rs` 为连接后帧读写加入可取消 `tokio::select!` + 超时上限（防半帧无限挂起）与有界停机清理 | `listener_win::r3_14_framed_stream_aborts_half_frame_on_timeout_and_cancels_cleanly_on_shutdown`（Linux 便携协议层通过） | **已实现 · 已接入 · 便携帧取消单测已验证**；**BLOCKED（需 Windows runner）**：Windows Named Pipe 真机半帧/跨 SID ACL/停机实测 |
| **R3-15** · CR-19 | `d6ba551d4`, `899243cba` | `commands/orchestration.rs` 向上传递 Settings 代理解析失败；`usage_pricing_cmd.rs` 在 SQLite 锁外执行远端 HTTP 前先持久保存已校验路由，代理故障立即报错且保留最后可信价表；前端 `refreshUsagePricing()` 无参刷新发送 `{}` 复用已保存路由 | `wire_flows_tests::r3_01_r3_06_r3_13_r3_15_*`、Vitest `FleetP0bFeatures`、浏览器 `TC-AGENT-030` | **已实现 · 已接入 · Linux 本机已验证** |
| **R3-16** · CR-20/验收 | `d6ba551d4`, `de9f35686`, `899243cba` | `dispatch_all_commands_tests.rs` 对全部 **62 条**线命令（含 `Coordinator`/`Worker`/`ImBot`/`ExternalMcp`）逐一验证合法主体、拒绝主体、参数校验与可观察结果；`db_qualification_tests.rs` 移除缺依赖静默 `return`，改为显式失败/能力核验；补充真实 Fleet 入口集成 E2E 与 `TC-AGENT-032/033` 并保留原始 QA 回执于 `qa-ui-auto-report/` | `dispatch_all_commands_tests::r3_16_every_wire_command_enforces_authority_matrix_and_dispatches_real_handlers`、`orchestration_fleet_entry`、浏览器 27/27 + 隔离原生 11/11（`qa_ui_auto status --gate` 0 unmet / 0 rejected） | **已实现 · 已接入 · Linux 本机全量实测并保留原始回执**；**BLOCKED**：Windows/macOS 托管 CI |

### 2. P3（TASK-24a / 24b / 24c · AC-16）实现与本机验证

| 子项 | 提交 | 生产实现与安全边界 | 本机验证证据 | 待验证 / BLOCKED |
|---|---|---|---|---|
| **独立默认关闭开关** | `de9f35686`, `899243cba` | `p3_settings.rs`（`remote.settings_get/update`，仅 Desktop Human）+ `FleetP3ControlsSection.tsx`（3 个独立 `SettingsSwitch`，默认全关，互不影响，持久化到 SQLite） | `p3_tests`、Vitest `FleetP0bFeatures`、浏览器 & 原生 `TC-AGENT-032` | Win/macOS 托管原生 |
| **TASK-24a SSH 远端环境** | `de9f35686` | `p3_ssh_env.rs` + `p3_dispatch.rs` + `dispatch.rs`：固定主机指纹 `SHA256:...`、指纹漂移先提交永久冻结 `frozen=1` 再返 `Conflict`、非 root 受限账号与绝对根路径、租约执行、断线转 `liveness='unverifiable'` 阻塞重派/迁移、对账验证远端停止证明、Vault 锁定时冻结活跃远端执行 | `p3_tests::task24a_ssh_remote_env_fingerprint_freeze_disconnect_unverifiable_reconcile_and_vault_lock` | 真实远端 SSH 服务器跨机网络实测 |
| **TASK-24b Bots/IM 派活** | `de9f35686` | `p3_im_bridge.rs` + `mobile/im_adapter/{commands,actions}.rs`：分离派活白名单（`allowedChannels`/`allowedSenders`/`allowedTemplates`）与审批白名单（`approvalSenders`）、默认 `forwardBodyAndAttachments=false`、`p3_im_deliveries` 持久去重、`ImBot` 仅普通审批且硬拒 `person_only`（`HumanRequired`）、即时撤销、飞书 `fleet` 命令接入 `im.ingest`（零外部真实发送） | `p3_tests::task24b_im_bot_whitelists_separate_ask_approve_person_only_denied_dedupe_and_revoke`、`mobile::im_adapter::commands_tests`（8/8） | 真实外部 IM 租户端到端（按授权禁止外发） |
| **TASK-24c 外部 MCP** | `de9f35686` | `p3_external_mcp.rs`：独立回环 HTTP 服务（`127.0.0.1`）、SHA-256 哈希 Bearer 授权、严格 `read_only`/`supervised` 模式、非空非通配 `resourceScope`、TTL 硬上限 ≤7 天、撤销即时 `401`/过期 `401`/Vault 锁 `423`/总开关关闭 `403`、硬拦截内部控制与插件/CLI（`403`）、`supervised.propose_write` 仅生成 Core `person_only` 审批（`202`）且仅人类 UI 可决 | `p3_mcp_tests::task24c_external_mcp_loopback_server_ttl_cap_scope_supervised_human_only_and_revoke` | 外部第三方 MCP 客户端跨端实测 |

### 3. 最终本机复核计数与保留原始证据（基于 `776d1728c`）

- **Rust 单测与真实子进程/数据库**（总计去重 **133/133 通过，0 失败，0 跳过**）：
  - `cargo test --locked --lib orchestration -- --include-ignored`（含 `TAOMNI_QA_CLI`、真实 `bwrap`、`SIGKILL`、SQLite/Redis 7.4.1/MariaDB 12.1.2/PostgreSQL 10.0、5 项 `orchestration_lifecycle_tests`、1 项 `mobile::orchestration_routes`）：**107 passed, 0 failed, 0 ignored**
  - `cargo test --locked --lib mobile::im_adapter::commands_tests`：**8 passed, 0 failed**
  - `cargo test --locked --lib runtime::bootstrap::tests`：**14 passed, 0 failed**（与上项 `orchestration_lifecycle_tests` 重叠 5 项）
  - `cargo test --locked -p taomni-cli`：**5 passed, 0 failed**
  - `cargo test --locked --test integration orchestration -- --nocapture --test-threads=1`（含真实 Fleet 入口 E2E、生产监督者完整生命周期 E2E、无窗口全流程与 1/3/5 Worker 性能基线）：**4 passed, 0 failed**
- **前端 Vitest（更正历史 58/59 计数差异）**：
  - 历史 `0b80b6b0f` 上桌面+移动实际为 **58**（`AgentsPlatformView` 6 + `FleetInteractions` 35 + `FleetP0bFeatures` 6 + `OrchestrationPanel` 1 + `InstanceView` 10），原 `delivery.md` 误记为 59；本轮新增 R3-01/R3-13/R3-15/P3 回归后，`FleetP0bFeatures` 为 **7**，桌面+移动实测 **59/59**，加上 `src/stubs/mobileStub.test.ts`（3）总计 **62/62 通过**。
- **契约 / 静态 / 构建 / 工具单测**：`pnpm test:tools` **229 passed**（4 OS skip）、`pnpm check:refactor`（921 原生命令、6,792 文件全 ≤ 800 行、**62 条**编排线命令契约同步、空 UI lint 基线）、`pnpm build`、`dev_contract.py --base aa0f33eb6 --head HEAD`、`qa_ui_auto.audit --gate`（1,363 用例、0 错误、shallow 62→61）全部通过。
- **保留可复核的原始 QA 回执（`sourceIdentityDigest: 2d500a289bdc135a...`，`qa-ui-auto-report/` 共 16 MB 完整保留）**：
  - Linux 浏览器 **27/27**（`TC-AGENT-001`–`032` 浏览器模式 + `TC-WS-011`）：`qa-ui-auto-report/browser-r3/run-20261225-225654-885760657/runner_receipt.json`（`receipt-run-20261225-225654-885760657`，100.8s，0 failed，0 skipped）
  - Linux 隔离原生 **11/11**（`com.taomni.app.qa`，`binary_sha256: 72471585c9a5...`，独立 `Xvfb :10` + `openbox --sm-disable` + `dbus-run-session` + 独立 XDG 目录，`TC-AGENT-001/013/019/020/021/023/026/032/033` + `TC-WS-011` + `TC-MOBILE-003`）：`qa-ui-auto-report/native-r3/run-20261225-230110-836727581/runner_receipt.json`（`receipt-run-20261225-230110-836727581`，180.6s，0 failed，0 skipped）
  - 托管三端验证计划（9 shards）：`qa-ui-auto-report/selection-r3.json`
  - `qa_ui_auto status --gate --platform Linux` 覆盖全部 35 条用例：**0 unmet, 0 rejected**。
