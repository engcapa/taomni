# Taomni 多 Agent 编排平台代码复审 · 775c4bb48

**结论为 Request Changes，暂不合并。** 本次审查覆盖 `feat/agent-platform-design` 上 `aa0f33eb6..775c4bb48` 的七次提交。范围为 P0a、P0b、P1、P2 的 TASK-01–23、25、26，排除 P3 / TASK-24。下列 P0 和 P1 表示缺陷严重程度。

这是针对开发成果的第二轮代码审查，与[原审查](taomni-agent-platform-review-20261225.md)分开记录。整改时以[总体设计](../docs-feature/taomni-agent-platform-design.md)、[详细设计](../docs-feature/taomni-agent-platform-detailed-design.md)和[交付与验收矩阵](../docs-feature/taomni-agent-platform/delivery.md)核对要求。定位均相对上述 HEAD，表内 Rust 文件默认位于 `src-tauri/src/orchestration/`，其他路径从仓库根开始。

## P0 阻断项

| ID | 定位与问题 | 必须验证的结果 |
|---|---|---|
| CR-01 | `src-tauri/src/mobile/orchestration_routes.rs:260–306` 只检查绝对路径，克隆失败直接递归删除目标，提交直接暂存全部文件。 | 限制授权根和来源，独占临时目录发布。克隆失败或取消后原有文件完整，提交核对 HEAD、文件及作者。 |
| CR-02 | `src-tauri/src/runtime/mod.rs:44–70` 只启动编排监听器。`OrchestrationSupervisor::new` 仅测试调用。 | 正常桌面与无窗口启动后自动领取任务、启动 Actor、处理审批、结算和关闭，测试无需手动推进。 |
| CR-03 | `src-tauri/src/commands/orchestration.rs:22–25` 每次成功请求均发事件，`src/components/agents/AgentsPlatformView.tsx:26–34` 收到事件后再请求 `events.since`，形成反馈循环。 | 只读查询不触发新通知，按 watermark 去重，空闲时请求次数有界，断线能追平。 |
| CR-04 | `dispatch_ext.rs:147–173` 信任客户端完整性和进程状态。`checkpoints.rs:236–275` 将脏修改等条件固定为 false，默认恢复也能强制覆盖已有目录。捕获未从基线树初始化。 | Core 核实安全条件，默认恢复至全新受管目录。原地恢复须预览确认，部分检查点、活跃进程或新修改均阻止覆盖。 |
| CR-05 | `dispatch.rs:163–225` 恢复时已为 active，`supervisor.rs:137–385,485–559` 仍走新建流程，启动错误可能绕过清理，十秒超时也可释放槽。 | 原会话只接收一次回答。长推理及待审批保持占槽。启动失败回收或隔离资源，早答、晚答均经监督者验证。 |
| CR-06 | `worktree_mgr.rs:147–158,243–297` 创建 detached 工作树，`supervisor.rs:581–614` 退出后强制清理，未先固定成果。 | 任务结算后未提交成果仍可评审，进程树退出、资源归属和成果留存均可证明后才回收。 |

## P1 高优先级项

| ID | 定位与问题 | 必须验证的结果 |
|---|---|---|
| CR-07 | `service.rs:157` 撤权函数未接入 `src-tauri/src/vault/commands.rs:78–84` 的真实锁定路径。 | 锁定后旧租约、未消费审批立即失效。 |
| CR-08 | `db_qualification.rs:159–174,187–392` 未核对资格与目标身份，取消、重连验证直接赋 true。 | 实测读写拒绝、取消和重连，绑定引擎、版本、账号和连接，缺乏证明时保持关闭。 |
| CR-09 | `store/legacy_import.rs:33–50` 读取 ai_threads/provider，真实表为 `src-tauri/src/chat/store.rs:67–75` 的 ai_chat_threads/provider_id。生产入口缺失。 | 使用真实旧库结构，验证只读、幂等、隔离、备份还原。 |
| CR-10 | `dispatch_ext.rs:319–329` 的 domain.execute 仅检查禁用名单并返回 policyChecked。 | 正式路由调用受控执行器，核验授权、真实结果、拒绝与取消。 |
| CR-11 | `budget_store.rs:158,276` 预留和结算未接入正常启动、恢复和终态。 | 并发超限阻止派发，未知结果保留预留，重复结算不重复扣费。 |
| CR-12 | `dispatch_ext.rs:243–279` 信任客户端传入的重叠、凭据、预算条件及轮询数据。未见生产 Cron 循环、Webhook 入站和 PR 主动轮询。 | 主机重验条件，实际触发、去重、轮询、退避和停用均可观察。 |
| CR-13 | `src/stores/orchestrationStore.ts:357–363` 只发 taskId，`dispatch_ext.rs:92–117` 仅记确认事件。 | 桌面走持久化预览、确认和投递，核对目标、修订及哈希，重连不重复投递。 |
| CR-14 | `src-tauri/src/mobile/auth.rs:280–323` 的能力授予与本人核验仅测试调用。 | 从正式入口授权和核验，覆盖撤销、明文限制、离线重连和工作区接续。 |
| CR-15 | `service.rs:523–526` 非 Unix 监听器直接返回 Ok(false)。 | 实现 Windows Named Pipe 服务端，验证发现、主体隔离、请求和退出。 |
| CR-16 | `plugin_bridge.rs:162` 与 `delegate_mcp.rs:39` 关键函数只有测试调用。 | 真正触发插件禁用或升级撤权、内部委派和级联取消，保持 P3 边界。 |

## 用量与契约

| ID | 定位与问题 | 必须验证的结果 |
|---|---|---|
| CR-17 | `usage_scanner.rs:166–215,512–514` 每批行号归零且记录键缺少文件代次。实时与日志键不同，账本仅按键合并。 | 增量、截断、轮换与全量结果一致，同一请求双源只计一次。 |
| CR-18 | `usage_scanner.rs:19–26` 返回 recordsUpserted，`src/stores/orchestrationStore.ts:502–514` 与浏览器 Stub 使用 recordsImported。 | 使用真实序列化响应，原生导入计数与数据库一致。 |
| CR-19 | `src/stores/orchestrationStore.ts:517–527` 只传 directMode，`dispatch_cmd.rs:500–520` 缺端点时重新保存内置价表。 | 实际刷新价格，覆盖 Settings、独立代理、直连和失败保留可信价表。 |
| CR-20 | `schema_export.rs:47–48` 声明 race.create、race.select，但分发缺失。`scripts/check-orchestration-contracts.mjs` 仍通过。 | 补齐竞速与选胜入口，对全部 49 条命令验证路由、参数、权限、响应和实际效果。 |

## 证据与后续验收

本轮复核通过 56 项 Vitest、契约脚本、dev_contract 和 git diff --check。独立比对发现两条竞速命令无分发，按真实建表 SQL 插入一条聊天后导入器探测结果为零。未重跑 Rust 全量、构建、浏览器或原生 QA，先前已清理的原始回执未能复核。

现有 `src-tauri/tests/integration/orchestration.rs:350–470` 手动驱动 Store 和 Actor，D4 也手动投递回答。TC-AGENT-030/031 使用浏览器样例。补一条从正式入口创建 Run，经自动派发、审批、修改、单槽轮换、真实 Diff、结算到重启核账的回归，并经生产监督者重测 1/3/5 Worker。缺数据库二进制时明确报告未执行。

在 delivery.md 按 CR 编号回填修复提交、证据和剩余缺口。另列三端原生及窗口/IME 矩阵、已登录 Claude/Codex 双回合、其余八种数据库、安装升级、签名与 G1–G11。遵守仓库验证边界与用户的本地限制，未获授权不推送或触发远端工作流。

---

## 整改追踪与本机复核结果（`33b46320b` → `77adf41d1`）

以下逐项记录 `CR-01`–`CR-20` 的修复提交、生产接线状态、新增回归验证及仍受外部条件限制的未验证项（严格排除 P3 / TASK-24，未推送 GitHub 或触发远端工作流）。

| ID | 整改状态 | 修复提交 | 关键改动与本机回归证明 | 剩余缺口 / BLOCKED |
|---|---|---|---|---|
| CR-01 | 已修复 · 本机已验 | `33b46320b` | `mobile/{mod,orchestration_routes,server}.rs` 强制主机授权根列表（`workspace_roots`）、允许来源白名单、独占临时目录克隆原子重命名（目标已存在返 `409`，失败/取消绝不删已有目录）、提交校验 `expectedHeadOid`（不匹配返 `409`）+ 显式验证文件清单（禁 `git add -A`）+ 显式作者信息；`mobile::orchestration_routes` 回归全绿 | 真机 iOS/Android 实测待托管/真机验证 |
| CR-02 | 已修复 · 本机已验 | `33b46320b` / `77adf41d1` | `runtime/mod.rs` 在桌面与无窗口 `ApplicationRuntime::try_start()` 正式启动 `RuntimeSupervisorHandle` 与 `AutomationLoopHandle`（`shutdown`/`Drop` 对称停机）；修复预提交事件订阅竞态；`orchestration_production_entry_full_lifecycle_e2e` 经正式 `run.create` + `task.create` 全自动领取、审批、改盘、轮换、Diff、结算、重启核账 | Windows / macOS 托管原生实跑待远端 CI |
| CR-03 | 已修复 · 本机已验 | `33b46320b` | 移除 `commands/orchestration.rs::orchestration_request` 的自发事件，仅 `orchestration_subscribe` 订阅已提交事件；`AgentsPlatformView.tsx` + `orchestrationStore.ts` 按 `watermarkSeq` 去重、串行 `syncEventsInFlight` 防重入、`online` 断线追平；新增 `FleetP0bFeatures.test.tsx` CR-03 回归 | 跨端 WebView2 / WKWebView 实跑待远端 CI |
| CR-04 | 已修复 · 本机已验 | `33b46320b` | Schema 升至 v4（`checkpoints` 表）；`capture_git_checkpoint` 临时索引先从 `HEAD` 初始化保留跳过项基线并遵 `.gitignore`；`restore_git_checkpoint_verified` 不再信任客户端标志，由 Core 核验 SQLite 活跃派发、子任务、真实 `git status`、共享工作树，默认全新受管目录，`InPlace` 须 `confirmedPreviewHash` 且零阻塞项；`checkpoints_tests` 全绿 | 无本机阻塞 |
| CR-05 | 已修复 · 本机已验 | `33b46320b` / `77adf41d1` | `supervisor.rs` 拆分新建与恢复路径（恢复时原子消费 `question_wakes` 投递驻留或持久 `sessions.native_session_ref` 仅一次，不重调 `mark_dispatch_active` 或建新 worktree）；启动失败停 Actor 并清理/隔离；移除 10 秒空闲超时且在原生/SQLite 待审批时阻止 `on_provider_idle` 释放槽；`orchestration_production_entry_full_lifecycle_e2e` 实测单槽 A/B 轮换 + 仅投递一次 | 已登录云端 Claude/Codex 账号真机双回合 `BLOCKED` |
| CR-06 | 已修复 · 本机已验 | `33b46320b` | `worktree_mgr.rs` 改用命名分支 `taomni/<branch>/<dispatch_short>`（告别 detached HEAD）；`preserve_attempt_artifacts` 先将脏树固定至 `refs/taomni/artifacts/<task_id>/<dispatch_id>`、捕获真实 `review_snapshots` diff 并入库 `worktree_artifacts`；`safe_cleanup` 在派发仍活跃或脏树未固定时拒绝清理；`worktree_mgr` 与 E2E 回归验证 | Windows / macOS worktree 路径/锁实测待远端 CI |
| CR-07 | 已修复 · 本机已验 | `33b46320b` | `vault/commands.rs::vault_lock` 调用 `OrchestrationService::on_vault_locked(now_ms())`（置 `vault_locked=true`、递增 epoch、撤销租约、作废未消费审批），`vault_unlock` 调用 `on_vault_unlocked()` | 桌面原生锁库 UI 端到端待补充三端托管运行 |
| CR-08 | 已修复 · 本机已验 | `77adf41d1` | `db_qualification.rs` + `db_qualification_probes.rs` 新增 `DbTargetIdentity` 与 SQLite `db_qualifications` 持久化；`authorize_db_operation` 强制核对 `(engine, server_version, connector, principal, target_fingerprint)` 与 `cancel_verified && reconnect_verified`；实测取消与重连探针覆盖 **SQLite、Redis 7.4.1、MariaDB 12.1.2、PostgreSQL 10.0** 四引擎 | 其余 7 引擎（PanWeiDB、Oracle、SQL Server、StarRocks、ClickHouse、Presto/Trino、HBase）无本机服务端 `BLOCKED`，自由查询默认锁定关闭 |
| CR-09 | 已修复 · 本机已验 | `77adf41d1` | `store/legacy_import.rs` 改读真实 `ai_chat_threads`（`provider_id`/`linked_session_id`/`source`）与 `ai_chat_messages` 只读计数；`store/mod.rs` 对隔离记录去重防重复膨胀；`service_client.rs::start_background_loops` 启动时幂等接入；单测使用真实 `crate::chat::store::init_chat_tables` 验证只读/幂等/隔离/备份还原 | 0.5.x→0.6.x 正式安装包升级演练待托管发布流水线 |
| CR-10 | 已修复 · 本机已验 | `77adf41d1` | 新增 `domain_dispatch.rs`，`domain.execute` 经 `check_hard_forbidden_action`、真实 `GrantScope`/Vault/审批门禁路由至 `ControlledFileExecutor`、`WorktreeManager`、SQLite 只读资格与真查、SSH、FTS/通知限频/剪贴板写、P2 各域执行器及内部 `delegate_task`；移除伪 `policyChecked`，未知动作返 `ToolUnavailable` | 跨平台系统剪贴板/原生浏览器边界待三端原生实测 |
| CR-11 | 已修复 · 本机已验 | `33b46320b` | `claim_in_run` 接入 `reserve_dispatch_budget_if_configured`（超限跳过不饿死有额度 Run）；`confirm_stop`、`abandon_dispatch`（保留 `unknown` 预留）、`record_start_failure`（`cancelled`）与 `effects::reconcile` 全部接入幂等 `settle_dispatch_budgets` | 无本机阻塞 |
| CR-12 | 已修复 · 本机已验 | `33b46320b` | `dispatch_ext.rs::trigger.fire` 改由主机权威计算重叠/凭据/预算（`evaluate_trigger_host_conditions`）；`automation_loop.rs` 启动生产 Cron 循环与 `reqwest` GitHub PR 主动轮询；`mobile/server.rs` 挂载原始字节 HMAC Webhook 入站 `POST /api/v1/orchestration/webhooks/{trigger_id}` | 真实 GitHub API 线上限流/Webhook 公网投递待受控远端环境 |
| CR-13 | 已修复 · 本机已验 | `77adf41d1` | 移除 `dispatch_ext.rs::handoff.confirm` 的 `{ taskId }` 旁路；`orchestrationStore.ts::confirmHandoff` 与浏览器 stub 统一走两步 `handoff.prepare` → `handoff.confirm`（核对 `handoffId`/`targetThread`/`previewHash`/`runId`/单次投递）；Vitest + `TC-AGENT-031` + Rust 回归全绿 | 无本机阻塞 |
| CR-14 | 已修复 · 本机已验 | `33b46320b` | 新增并注册正式桌面命令 `mobile_device_set_capabilities` 与 `mobile_device_verify_person`（920 条原生命令契约同步）；`mobile/orchestration_routes.rs` 增加 `require_trusted_transport` 拦截非回环/非 Tailscale 明文 HTTP 审批与工作区写入 | 真机 TLS/Tailscale 网络实测待真机环境 |
| CR-15 | 已修复 · 本机已验 | `77adf41d1` | 新增 `listener_win.rs`（`WindowsPipeListener`，显式 owner-only SDDL DACL `D:P(A;;GA;;;OW)`、拒远端客户端、首实例独占、原子发现记录、退出自清理）并接入 `service_client.rs` 的 `#[cfg(windows)]` 生命周期；跨平台命名/发现/帧解析单测在 Linux 通过 | Windows 真机命名管道 ACL 与跨用户 SID 实测 `BLOCKED`（待 Windows 托管 runner） |
| CR-16 | 已修复 · 本机已验 | `77adf41d1` | `OrchestrationService::on_plugin_disable_or_upgrade` 接入 `commands/plugin.rs`（禁用/安装/归档安装/回滚/卸载）与 `commands/plugin_marketplace.rs`；`agent/cc_bridge/mcp_http/{parameters,tools}.rs` 注册内部受限 MCP 工具 `delegate_task`；`dispatch_cmd.rs::worker.stop` 接入 `cancel_task_with_cascade` | 签名插件包升级回滚全矩阵待三端托管 CI |
| CR-17 | 已修复 · 本机已验 | `77adf41d1` | `usage_scanner.rs` 在 `CodexCumulativeCursor` 持久化 `line_no`，修复 `<256B` 文件增量增长误判轮转的真实缺陷（长度标记前缀哈希），回退键纳入 `generation`；`usage_ledger.rs` 将已确认 JSONL 自动与同会话/请求/回合的 `realtime_provisional` 合并去重；`cr17_...` 回归通过 | 已登录双账号实盘账单对账 `BLOCKED` |
| CR-18 | 已修复 · 本机已验 | `77adf41d1` | 桌面 Store、Settings Modal、浏览器 Stub、Vitest 与 `TC-AGENT-030` 统一对齐 Rust `ScanReport.recordsUpserted`，界面明确校验显示 `2 records imported` | 无本机阻塞 |
| CR-19 | 已修复 · 本机已验 | `77adf41d1` | `commands/orchestration.rs` 解析真实应用代理（`crate::proxy::resolve_default`）传入 `usage.pricing_refresh`；前后端支持 `settings` / `custom`（持久化校验 URL）/ `direct` 三模式及可选远端价格表端点，代理失败绝不回退直连且保留上一次可信价格表 | 无本机阻塞 |
| CR-20 | 已修复 · 本机已验 | `77adf41d1` | `dispatch_ext.rs` + `checkpoints.rs` 补齐 `race.create` 与 `race.select` 分发与 SQLite `races` 持久化；升级 `scripts/check-orchestration-contracts.mjs` 强制核对全部 49 条命令存在 Rust 分发分支；新增 `dispatch_all_commands_tests.rs` 穷举验证全部 49 条线命令 | 无本机阻塞 |

### 额外发现并同步修复的缺陷

1. **已完结 Run 发回 Diff 评审失败（`plans.rs` / `diff_review.rs`）**：生产入口 E2E 回归实测暴露 `review.send` 对已完结任务调用 `send_mail` / `create_task` 时因原 Run 已 `settled` 返回 `orch.error.runNotActive`。已修复为保持原 `settled` Run 不可变，自动创建关联的后续修订 Run 与修订任务并投递评审批次邮件（`77adf41d1`）。
2. **极快子进程早期事件订阅竞态（`supervisor_actors.rs` / `supervisor.rs` / `supervisor_loop.rs`）**：Actor 启动后在 `spawn_worker_pump` 订阅前可能已发出 `Initialized`/`UsageObserved`。已改为在提交首轮 prompt 前预先订阅并移交初始接收器（`77adf41d1`）。
3. **增量日志扫描 `<256B` 误判轮转（`usage_scanner.rs`）**：首轮不足 256 字节的文件追加后前缀哈希长度变化会误触发轮转重置。已改为按已校验前缀长度比对（`77adf41d1`）。
4. **遗留损坏行重复入隔离表（`store/mod.rs`）**：重启重复导入同一损坏旧线程时不再重复插入 `migration_quarantine`（`77adf41d1`）。

### 本轮复核实测汇总（基线提交 `77adf41d1`）

- Rust 编排/生命周期/移动单测：**104/104** + `--ignored` 真实 CLI/进程测试 **6/6** + `taomni-cli` **5/5** + 集成测试（含生产入口完整生命周期 E2E 与生产监督者 1/3/5 Worker 压测）**3/3** = **118/118** 全部通过。
- 前端 Vitest（桌面 Fleet + 移动 Web）：**5/5 文件（59 项）** 全部通过；`pnpm test:tools` **229/229**（4 skipped）；`pnpm check:refactor`（6,771 文件、920 原生命令、49 线命令同步且全部分发、空 UI lint 基线）与 `pnpm build` 全绿；`qa_ui_auto.audit --gate`（1,361 用例、0 错误）通过。
- Linux 浏览器 QA：**26/26**（`receipt-run-20261225-185131-498456069`，111.4s，0 failed，0 skipped）。
- Linux 隔离 `Xvfb :10` 原生 `com.taomni.app.qa`（`sha256:92b96fb0a117...`）：**9/9**（桌面 8/8 `receipt-run-20261225-185648-645847915`；无显示 headless 移动 1/1 `receipt-run-20261225-185944-295023611`），测试后已清理临时报告目录并确认无残留进程。
- **仍为 BLOCKED / 待远端托管验证项**：Windows（WebView2/Named Pipe ACL/AppContainer/NSIS）与 macOS（WKWebView/AppKit/`getpeereid`/双架构签名）原生与分离窗口/IME 矩阵；已登录云端 Claude/Codex 账号真实两回合出码；其余 7 种数据库实机（PanWeiDB、Oracle、SQL Server、StarRocks、ClickHouse、Presto/Trino、HBase）；正式三端安装包、签名目录与 G1–G11 发布门禁（按要求未推送 GitHub 或触发远端工作流）。
