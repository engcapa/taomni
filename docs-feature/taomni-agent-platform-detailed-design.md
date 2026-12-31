# Taomni Agent 平台实现详细设计

> v1.2 · 2026-12-24 · 目标设计。基于 `9c3953be9`、二次评审与[主方案及附录 C](taomni-agent-platform-design.md)。Windows、macOS、Linux 共用契约。实际支持范围以对应版本的实现及验收记录为准。
>
> [任务依赖、AC 与验证手册](taomni-agent-platform/delivery.md) · [源码对照](taomni-agent-platform/upstream.md) · [交互原型](taomni-agent-platform/prototype.html) · [审批](taomni-agent-platform/prototype.html#dark) · [提问](taomni-agent-platform/prototype.html#ask) · [恢复](taomni-agent-platform/prototype.html#recovery) · [移交](taomni-agent-platform/prototype.html#handoff) · [用量](taomni-agent-platform/prototype.html#usage)

> **2026-12-25 · 实现基线 `aa0f33eb6`**。[进度、待办与交接](taomni-agent-platform/delivery.md#progress) · [本机验证及差距](../docs-issue/taomni-agent-platform-review-20261225.md#verified-baseline)。§2 的原始行号对应设计调研时的代码。现有 [Core 编排模块](../src-tauri/src/orchestration/)、[桌面入口](../src-tauri/src/commands/orchestration.rs) 和 [Fleet 投影](../src/stores/orchestrationStore.ts) 已接入部分路径，真实 provider 驱动、代码修订回流和供应商计量尚未贯通。

## 1. 端到端目标与决策

用户从首页或命令面板进入 Fleet Feed，选项目、起点、协调 Agent、任务目标和权限上限。在计划中核对拆分、依赖与执行位置。启动后无需停留在该页面。面对审批先看到目标与变更，面对问题可回答或交回协调者。代码标注回到产生该变更的上下文。工作树、实际执行、模型用量、对外写入分别提供证据。

| 决策 | 选择、代价及来源 | 状态 | 验收 / 任务 / 验证 |
|---|---|---|---|
| DEC-01 | 附录 C 固定单收件箱、每任务 worktree、首期双主力及 ACP。ACP 兼容清单按版本发布 | 用户已定 | AC-03、AC-08 / TASK-10、TASK-12 / V-03、V-08 |
| DEC-02 | 复用 ApplicationRuntime，按 profile 单调度者，避免并行 writer。进程退出需要显式恢复 | 采纳二次评审 | AC-01 / TASK-04 / V-01 |
| DEC-03 | 原生审批占执行槽，提问到真实 idle 才释放。牺牲部分吞吐换取正确的执行上限 | 采纳二次评审 | AC-02 / TASK-05 / V-02 |
| DEC-04 | 未验证隔离只允许低敏范围，后端代理处理凭据。高敏移交需要本人审核具体字段 | 采纳二次评审 | AC-06、AC-12 / TASK-07、TASK-18 / V-06、V-12 |
| DEC-05 | [原型 v1.2](taomni-agent-platform/prototype.html) 1280×800 默认保留右栏，窄窗自动收起，便于审批核对环境。放弃默认隐藏以换取更宽 Diff 的方案 | 用户在本轮选择右栏方案 | AC-08、AC-09 / TASK-12、TASK-13 / V-08、V-09 |
| DEC-06 | Core 先做签名版本命令映射，跨版本目录可用后再考虑清单扩展。避免旧端拒收整个目录 | 依据当前严格解析，自决 | AC-15 / TASK-23 / V-15 |
| DEC-07 | 先用运行时协议样例与小规模独立向量，延迟完整 vendor、全域 DLP 和限额作业 | 采纳二次评审 | AC-10、AC-14 / TASK-14、TASK-21 / V-10、V-14 |
| DEC-08 | 受控命令与普通本地 CLI 分离。外部工具无法受控时仅提供明确标注的非敏感兼容路径，拒绝宣称完整 Supervised | 根据官方协议，自决 | AC-03、AC-04 / TASK-06、TASK-09 / V-03、V-04 |

### 1.1 参考实现与职责

以 [Orca O1–O9、T3 Code T1–T11](taomni-agent-platform/upstream.md) 为开发索引。§3–4 的派发、结算、邮箱分别对应 O1–O4，采用 T1–T2 的启动许可与父级有序处理。§5 的存活和终端见 O5、O9。§7 的评审、工作树、移交和恢复见 O7–O8、T3–T5。§8 计量见 T6–T8。§9 收件箱与手机审批见 O6、T9。§10 自动化见 T10–T11。遇到差异先记录触发输入、上游输出和本设计要求，附到工作包的验证结果。

## 2. 现有入口与服务拆分

本节 Rust 路径相对 `src-tauri/src/`。前端路径相对仓库根。以下是源代码观察，实际三端行为须按交付计划复核。

| 现状 | 需要提取的责任 | 保持的契约 |
|---|---|---|
| `runtime/bootstrap.rs:27–43`、`mobile/headless.rs:45–72` 共用构造，`runtime/mod.rs:37–60` 控制启动和关闭 | 在持有 profile lease 后建立编排存储、选主和服务树。`start` 后才监听，shutdown 要先截断新工作 | 已有恢复、plugin supervision、任务取消和可重试关闭 |
| `state/core.rs:14–25`、`state/domains.rs:87–138` 包含 Core 与 UI 绑定 | CoreState 已持有 `OrchestrationClient`，内部共享本地服务。待补同一 profile 下已认证的本地 writer 客户端。Actor 所有权不随 tab 转移 | 个人聊天及终端 tab 到后端连接原映射 |
| `chat/stream/claude_code.rs:35`、`codex.rs:36`、`preparation.rs:171` 要求桌面句柄 | 抽取启动配置、进程及事件泵，原 chat command 保留 desktop 包装 | 已有会话历史、停止按钮、空闲回收 |
| `mobile/agent_view.rs:129–133`、`session_view.rs:116` 明确限制三类外部 Agent | 新 API 从服务能力快照生成可用动作，已验证后逐项解除限制 | 原会话入口不因新服务存在获得附加权限 |
| `agent/cc_bridge/mcp_http/server.rs:26,53–84` 全局服务与句柄，`tools.rs:118–225` 存在前端派发 | 实例级路由和取消，拆 terminal/tail、SFTP、runbook 与桌面编辑动作 | 切 tab、打开编辑器仅桌面。新路径不广播请求执行 |
| `agent/tool_runtime.rs:31–41,120–121` 走本地 HTTP | 内置模型改用 `ToolExecutor`。内部和外部 MCP 只解析协议 | 老调用者切换前通过适配器保持回执和取消 |
| `agent/cc_bridge/mcp_sql/lifetime.rs:37–54` 依赖 thread → DB tab，`mcp_http/capture.rs:104–138` 按 tab 解析终端 | `ExecutionSessionService` 自建资源映射，明确 profile、目标配置、连接代次和租期 | 存量 tab 消费者不受新工作树销毁影响 |
| `terminal/authentication.rs:37–46`、`ssh_start.rs:228–279` 依靠交互应答 | SSH 认证交互交给 CredentialBroker，禁止把验证码转给聊天或普通问答 | SSH host key 信任和现有 MFA 取消路径 |
| `windowing/pending_approvals.rs:51–120`、`chat/acp/events.rs:52–83` 有桌面归属 | ApprovalService 负责事实，窗口 registry 持有显示路由 | #869 的 owner 迁移、重载和消卡 |
| `plugin/host/process.rs:179–205,415–435`、`plugin/services.rs:131–142` 已有进程监督及服务准入 | 通过 Registry 的 `invoke_scoped` 请求类型化操作 | 现有 Vault admission、lease、deadline、host 退出确认 |

### 2.1 服务所有权

`ApplicationRuntime` 持有 `OrchestrationService` 和子取消令牌。`CoreState` 只持有可调用客户端。后台任务不得反向强引用整个 AppState。持有租约的实体最后销毁。无窗口业务模块只依赖以下接口及持久化、时钟、策略与限额。

| 接口 | 输入 → 输出 | 取消、错误与责任 |
|---|---|---|
| `ExecutionSessionService.open` | `TargetRef, GrantRef, deadline` → `ExecutionHandle` | 资源 UUID、connectionGeneration、真实根或远端目标。断开失效，拒绝回退到当前 tab |
| `AgentProcessSupervisor.attach` | `LaunchPlan, attemptEpoch` → `SessionActor` | 启动、环境、唯一进程所有权、退出确认、暂存目录清扫。二次 attach 先校验代次 |
| `ApprovalService.request/decide` | `OperationPlan` → ticket，`TrustedPrincipal,Decision` → 状态 | 持久意图与进程内 responder 分离。超时、取消、移交、失联均可终止等待 |
| `CredentialBroker.authorize` | 目标、协议轮次、许可、Vault epoch → 一次协议操作 | 仅受控执行器能消费。锁定或换目标即拒绝，释放 lease 并清除瞬态数据 |
| `EventPublisher.subscribe` | 可见范围、游标 → 快照或有界增量 | writer 写入事实。慢连接重同步。订阅释放不能停止 worker |
| `ToolExecutor.invoke` | 认证上下文、工具、参数、请求号 → 结构化结果或效果待查 | 所有入口共用授权、复检、记录及取消。UI 只读查询不提供反向执行能力 |

### 2.2 启停

1. `ProfileRuntimeLeases::acquire` 及恢复完成后读取 generation。尝试取得单独的 OS 级编排 writer lease。占用者存在时只允许同 generation 客户端握手，不以文件时间或 PID 判死。
2. writer 独占迁移，加载失联状态并关闭过期授权。完成本地监听、发布发现文件和事件水位后开启新派发。发现文件不可用时返回 `runtime_unavailable`，不得自建第二个 writer。
3. 关闭视图释放订阅，保留任务。若平台关闭最后窗口会退出进程，明确提示“退出将停止受管任务”并提供留在后台（宿主支持时）或取消退出。headless 无法与同 profile GUI 同时接管。
4. 退出、更新和还原先停止准入、冻结派发与临时授权，取消 responder，按任务树停止，等待效果对账和插件操作释放，再关闭监听/数据库/租约。超时保留不可核实记录。备份或还原需要静默而未能静默时失败，不让新进程继续写旧代次。恢复原运行时必须重新授权。
5. 桌面 `runtime/reaper.rs:5–16` 的 300 秒空闲规则只管理已有聊天。编排驻留、可休眠及 native approval 由 supervisor 管理，禁止双重回收。空闲池独立上限，驻留池耗尽拒绝新驻留任务并提示人工处置。

## 3. 数据、事务、协议

### 3.1 存储字典

SQLite 开启外键，迁移使用 `user_version` 和 profile 迁移锁。WAL 用于本机磁盘，启动检查可写性和 WAL 可用性。不支持时返回存储错误，不退到多个无锁 writer。UUID 为文本，时间使用 UTC epoch ms。跨进程字段为 camelCase，数据库字段 snake_case。序号、64 位计数和精确金额以十进制字符串出线，缺失值为 null，禁止将未知用量写成零。

| 表 | 关键列和约束 | 写入时机 |
|---|---|---|
| `runs` | id、objective、coordinator_principal、policy_version、state、created_at、settled_at | 创建、冻结、结算、归档 |
| `tasks/task_deps` | run_id、parent_task_id、spec_json、state、active_dispatch_id、attempt_count、retry_failure_streak、failure_reason、progress_note、revision。依赖边唯一 | 持锁验证同 Run、无自环、父级与依赖无等待环，再批量提交 |
| `dispatches` | task_id、attempt_seq、retry_of、agent_id、environment_id、worktree_id、depth、grant_set_id、epoch、state、outcome、fenced_at、settled_at | 领取 ready 时创建，按 revision 条件更新 |
| `sessions/turns` | provider、version、profile_ref、native_session_ref、thread_ref、workspace_identity、context_generation、brief_ref、brief_revision、submission、resume_strategy、last_confirmed_turn、foreground_state、liveness、turn_id、provider_turn_id | session 初始化、每个确认边界、重连 |
| `waits/questions` | dispatch_id、kind、question_id、turn_id、allowed_responders、deadline、answer_message_id、status、escalated_at | 多个原生审批可并发。每个 attempt 同时只接受一个未答业务问题 |
| `mailboxes/messages/deliveries` | address_kind、recipient、sender_principal、message_type、reply_to、payload_ref、labels、mailbox_seq、delivery_id、consumer_generation、attempt、lease_until、acked_at | 发送时快照受众，每个 mailbox/消息一份。读取租约过期后允许重投 |
| `gates/approvals` | target_id、version、state、expires_at、preview_hash、request_binding、decision、principal_ref、reason、consumed_at | 决议条件写入，唯一有效消费。Gate 与操作许可不同表 |
| `grants/effects` | parent_grant、resource_version、actions、labels、destinations、epoch、expires_at；operation_id、request_id、state、external_ref、evidence_ref | 权限变更及外部操作前后。执行令牌不入库 |
| `idempotency_keys` | generation、principal_id、command、request_id、args_hash、state、entity_ref、receipt_ref、expires_at | 主键为前四列，敏感回执只存引用和最小结果 |
| `events/audit_log` | seq、run_id、entity_id、revision、event_type、projection、created_at；operation_id、actor、policy、decision、result | 状态变更和事件同事务。高危执行前必记意图，审计失败禁止发起 |
| `environments/worktrees/checkpoints/reviews` | 根身份、ref、所有者、隔离状态；snapshot_id、base_blob、reviewed_blob、path、side、line_range、hunk_hash、revision | 分配、捕获、评论重锚、归档回收 |
| `usage_records/scan_cursors/usage_buckets` | 来源键、会话与请求映射、五通道、计价版本、质量；文件身份、偏移、解析器状态 | 记录与游标原子推进，桶可重算 |

```sql
CREATE UNIQUE INDEX task_attempt ON dispatches(task_id, attempt_seq);
CREATE UNIQUE INDEX live_attempt ON dispatches(task_id)
  WHERE state IN ('starting','active','stopping');
CREATE UNIQUE INDEX mailbox_position ON deliveries(mailbox_id, mailbox_seq);
CREATE UNIQUE INDEX one_delivery ON deliveries(mailbox_id, message_id);
CREATE UNIQUE INDEX open_question ON questions(dispatch_id) WHERE status='open';
```

`fenced` 退出有效 attempt 集合，但保留独立资源隔离记录和未决效果。调度领取还须检查任务、祖先、依赖、Gate、预算、待核实效果与隔离状态。索引只保证局部约束。

### 3.2 线协议与访问面

`contracts/orchestration.v1.schema.json` 和 `contracts/capability.v1.schema.json` 采用 draft 2020-12。Rust 生成输入、输出分离的 tagged union。变更输入拒未知字段，消费端允许附加展示字段。未知安全枚举拒绝，未知可选事件触发刷新。命令输入缺省值只由服务端补齐，补齐结果参与幂等判断。重大版本不一致只暴露版本及升级指引。

```json
{
  "protocol": "taomni.orchestration.contract.v1",
  "requestId": "4af236eb-9c12-4f9e-80ec-4de13dd40b52",
  "command": "question.answer",
  "params": {"questionId":"q-17","dispatchId":"d-4","revision":"3","body":"沿用 24 小时"}
}
```

```json
{
  "ok": true,
  "requestId": "4af236eb-9c12-4f9e-80ec-4de13dd40b52",
  "seq": "183",
  "result": {"questionId":"q-17","state":"answered","wake":"queued"},
  "next": "observe_dispatch"
}
```

握手先交换 `protocol,capabilities,generation,instanceId`，连接绑定主体、设备、角色和可访问 Run。应用请求不接受 `from,role,personOnly,answerer` 等自报权限。失败为 `ok:false,error:{code,retryable,messageKey,details?},requestId,next`，details 只用已脱敏字段。原生 provider JSON-RPC 的 request ID 与本文 requestId 独立。

R30 实际 `domain.execute` 回执契约：在幂等检查之前复核当前 grant，并沿有界父授权链逐层检查撤销、有效期、版本、epoch 与动作/标签/出口包含关系。已知副作用仅持久化最小回执，绑定 profile generation、受认证主体/dispatch、当前 Vault epoch 及完整授权摘要。授权变更或缺少旧回执绑定返回 `UNAUTHORIZED`（`orch.error.domainReplayAuthorizationChanged`），不得重复执行。数据读取不保存正文或原查询结果；同 requestId 返回 `CONFLICT`（`orch.error.domainReadReplayRequiresNewRequest`），调用方须明确发出新读取以重新校验。旧裸域回执与备份副本仅保留幂等 fence；不以回执存在证明当前仍有权读取或执行。获得写者锁后和返回任何业务结果前（含首次响应）复核 Vault epoch；锁定或 epoch 变化时不释放结果、不自动重试，已提交效果仍需独立对账。回环预览锁定时停止，解锁后原启动请求不能续用旧回执；需新 status 请求查证停止。实际长时副作用的中途取消及外部未知结果仍以各协议执行器的效果账本为准。

| 目标命令族 | 传入 / 结果 | 约束及错误 |
|---|---|---|
| `run.create/show/archive` | projectId、baseRef、objective、lead、policyRef → runId、resolvedBase | agent 不可提高用户上限。活动时归档 `RUN_BUSY` |
| `task.create/update/list`、`worker.start` | runId、parent、deps、spec、requestedScope → taskId、attempt、有效范围 | worker update 仅自己的进度。`DAG_CYCLE`、`SCOPE_DENIED`、`TASK_NOT_READY` |
| `worker.done/stop/abandon/retry` | taskId、dispatchId、outcome、evidenceRefs、revision → settlement 或 stopping | `DISPATCH_FENCED`、`EFFECT_UNKNOWN`、`STALE_REVISION` |
| `mail.send/check/ack`、`question.ask/answer` | mailbox、replyTo、正文或授权引用、deliveryId → 投递、问题或排队状态 | 越权受众拒绝。重复 ack 幂等，不因读取自动结算 |
| `gate.resolve`、`approval.decide` | id、revision、previewHash、nonce、decision、reason → 状态 | `CONFLICT`、`EXPIRED`、`OWNER_CHANGED`、`PREVIEW_STALE`、`HUMAN_REQUIRED` |
| `review.annotate/send` | snapshotId、anchors、commentIds、targetDispatch → batchId | 只发送指定修订，`ANCHOR_OUTDATED` 返回原对照 |
| `usage.summary`、`events.subscribe` | 时间区间、过滤与游标 → 桶、质量 / 快照和增量 | `RESYNC_REQUIRED`、`PROFILE_CHANGED` |
| `capability.invoke/cancel` | tool、args、operationId → 预览、结果、cursor 或待查 | `VAULT_LOCKED`、`INTERACTIVE_REQUIRED`、`TOOL_UNAVAILABLE`、`OUTPUT_BLOCKED` |

桌面已接入 `orchestration_request`、`orchestration_subscribe`、`orchestration_unsubscribe`。订阅返回 subscriptionId 与快照，当前窗口收到的 `orchestration:event` 仅提示命令序号，Fleet 仍以刷新快照为主。实际命令见 [COMMANDS](../src-tauri/src/orchestration/schema_export.rs)，调用还受平台能力与身份限制。Mobile 后续使用已认证 WS 请求/响应与订阅 ID，独立权限表。内部 MCP 拟暴露 `orchestration_ask`、`orchestration_worker_done` 等定向工具，外部 listener 不注册该命名空间。

[现有 CLI](../src-tauri/crates/taomni-cli/src/main.rs) 参数示例如下。编排调用由受管宿主为每次调用提供 `--profile-dir` 或 `TAOMNI_PROFILE_DIR`，并以独立私有管道向 stdin 提供作用域租约。当前 Linux [跨进程测试](../src-tauri/src/orchestration/cli_test.rs) 由测试宿主签发租约，生产启动器待接入。

```sh
taomni-cli orchestration check --mailbox-id "$mailbox_id" --lease-stdin --json
taomni-cli orchestration ask --dispatch-id "$dispatch_id" --body-file question.txt --lease-stdin --json
taomni-cli orchestration worker-done --task-id "$task_id" --dispatch-id "$dispatch_id" --revision "$revision" --outcome succeeded --lease-stdin --json
taomni-cli skills get orchestration
```

CLI 退出码 0 成功或明确 queued，2 输入错误，3 身份/权限拒绝，4 状态冲突，5 连接或版本错误，6 结果待核实。`--json` stdout 恰好一个 UTF-8 JSON 对象，诊断仅脱敏 stderr。发现失败给出 profile 提示，禁止自动启动另一个 Core。文件参数限制大小、类型和读取根，敏感参数不进 argv。

### 3.3 身份与本地通信

- Unix 使用私有 0700 目录、0600 socket，先验证父目录所有权、链接和权限。路径过长用用户私有短目录 + profile 标识映射。仅持有 writer lease 且确定旧 endpoint 失效时清理。Linux 校验 peer credentials，macOS 使用可用的 peer uid 等平台接口。
- Windows 管道名含 profile 标识和实例随机量，限制本机、当前用户及登录会话，显式 DACL，首实例排他创建。客户端核验受信服务进程与实例。ACL 或服务端身份检查失败时拒绝，不退到 TCP。
- 发现文件只提供地址线索。初始信任来自 Core 启动的受控 parent channel 或人工 UI 对本次客户端配对的授权。agent 启动时传递受限代理入口，不将长期 bearer 写入环境、日志或项目文件。批准的 CLI 入口由代理以定向继承句柄启动，一次调用关闭。若外部 CLI 只能通过普通 shell 启动，最多允许该 Dispatch 的受限邮箱动作，同权限本地进程不视为已隔离。
- 代理租约字段 `principal,profileGeneration,instanceId,runId,dispatchId,epoch,audience,expiresAt`。默认 5 分钟，由仍持有已验证绑定的 supervisor 在到期前续租。重启重新授权。撤销检查覆盖排队、在途和续读，已发出的操作进入对账。CLI 不能自行选择 human。
- 线帧采用长度前缀 + UTF-8 JSON，初始上限 1 MiB，握手 5 秒，写入背压，超时释放连接。长内容另走受限工件引用。MCP 端点按实例、来源及受众隔离，使用单独租约。拒绝未知工具和未授权发现，既有静态全局 token map 不作为跨 profile 注册表。

## 4. 状态迁移与故障语义

### 4.1 调度事务

所有业务变更由 writer 串行短事务执行。每次校验 expected revision、当前 attempt 和 fencing epoch。事务内记录状态、outbox 与请求回执，提交后执行异步工作。SQLite busy 有界重试，超限返回 `STORE_BUSY`。不得持有写事务等待审批、RPC、UI、网络或进程退出。

| 当前状态 / 事件 | 必须成立 | 提交和事件 | 竞争、失败与恢复 |
|---|---|---|---|
| pending / deps 完成 | Run active、无未决 Gate | ready，`task.ready` | 失败依赖标记 blocked_dependency，等待取消或显式改依赖 |
| ready / claim | 资源可用、未取消、有槽 | 创建 starting，Task running，登记 slot lease | CAS 失败丢弃旧队列项，不启动第二进程 |
| starting / handshake | 代次、目录、策略匹配 | active、turn running，清启动 streak | 启动有歧义进入 unverifiable，禁止重复启动 |
| starting 或 active / 发送后未观察到开始 | 提交可能已被接受 | submission=sent_unobserved，保留 attempt 与占槽，按同一会话查证 | 禁止重发。已验证的首个进度或报告可证实接收，断线后按存活核对 |
| starting / 确认失败 | 确认无存活进程与外部效果 | settled/failed、释放槽、增加 streak，退 pending 待 retry | 第三次转 failed/circuit_broken，仅人可重开 |
| active / ask | 当前 turn、无重复问题 | open question、waiting_input，仍计槽 | 重复同请求返回原 questionId，其他并发问题返回冲突 |
| active / answer | 答复者合法，绑定 question 和 attempt | answered、生成唯一 wake 记录 | 若 turn 未结束保持待投递，取消后拒绝 |
| active / provider idle | 对应代次、完成事件、无未决 RPC | 分离执行槽。已答或有消息才入 resume_queue | 未答等待，空闲无结算时提示缺少回传，不推断完成 |
| resume_queue / claim | 再验 scope、预算、Gate、session | 重新占槽、创建 turn、投递一次 | 失败可证未投递才重排，歧义待核实 |
| running / permission | 确认 request 和目标相关 | 记录每个 approval，保留执行槽 | 等待超限拒绝，决议答原请求，全部完成才能解除等待 |
| active / worker_done | 唯一匹配 attempt、无未决写和未收敛子任务 | 存报告、冻结新动作、进入 stopping，发接受回执 | 等待回合闭合和停止确认，不把模型声明当执行证据 |
| stopping / stop confirmed | 进程退出、无 unknown | settled 与 Task 结算同事务，唯一终态事件，释放资源 | 后到事件不覆写状态。仅用户/协调者可创建允许的失败重试 |
| 任意非终态 / cancel | 主体合法 | 冻结祖先及后代、撤权、取消等待，未启动任务直接 cancelled | 已启动的进入 stopping，未确认退出不释放为可复用资源 |
| 非终态 / abandon | 用户或授权协调者 | fenced、隔离 worktree、关闭审批、异步停树 | 旧 attempt 拒绝新调用。孤儿占资源配额，核实后才能结案或新尝试 |
| 活动 / 断线或重启 | 原进程所有权无法证明 | liveness=unverifiable、禁用旧 epoch、通知用户 | 逐条核对进程、回合、效果。无证据保留冻结，不自动重发 |
| Gate / 过期或不准 | 未派发或处在下一次派发边界 | 过期仍阻塞，拒绝按明确选项取消或保留 | 运行中追加 Gate 不追溯已发出的动作，强停走取消 |

失败重试必须生成新 attempt，历史 outcome 不覆盖。已完成工作的审查意见生成新修订 Task。停止命令与完成报告竞争时以首次合法事务冻结结果，外部事实照常记录。归档先检查所有后代、问题、审批和未核实效果。围栏不能释放未确认的进程容量。

### 4.2 单槽时间线与防饥饿

```text
A 占槽 → ask 已提交 → 提前回答写库 → A 收到真实 idle → 槽可用
B 已排队 → B 先获槽 → A 等待恢复 → B 结束释放 → A 取得新槽 → 投递回答
```

一个执行槽代表一个可进行前台工作的 provider session。启动、恢复、活动 turn、等待原生审批都计槽。人工控制请求、对账和停止走独立高优先级控制入口。按 Run 轮转，同 Run 中按 ready 序号 FIFO，恢复与新派发同队列，去重键为 attempt + wake generation。一个 worker 未遵循结束指引时保持原槽、拒绝新的写操作并有界升级，必要时人工停止。

后台子进程、驻留进程、数据库连接、磁盘和网络各有独立预算。前台 idle 不释放后台进程配额。父委派异步返回 ticket，父在回合边界让出执行槽，禁止在唯一执行槽内同步等待子任务。

### 4.3 外部效果、请求与事件

1. 请求使用相同主体和 requestId。规范化已解析参数、默认值、目标及内容版本后比较摘要。参数不同报 `IDEMPOTENCY_PARAM_MISMATCH`。首次写入 `in_flight`，已提交只读回执。`worker_done` 返回报告已受理的不可变回执，最终状态从单独查询获得。
2. 每个请求首次发送前，CLI 在受限客户端存储建立请求证明并随认证通道登记验证材料。结算撤销执行租约后，只可凭绑定原主体、实例代次、请求和参数的原证明查询最小回执，默认 24h。跨重启先经新连接重新认证或由本人查阅。过期证明可用 `orchestration proof-cleanup --json` 预览当前用户运行时目录中的各配置，加 `--confirm-expired` 进行离线复核与清理。不能证明原主体时拒绝，不重新执行。
3. 已批准的操作准备后，短事务再读授权、资源代次和未消费决议，写 `dispatched` 及操作标识，随后调用目标。若外部服务支持原生幂等键则传同一 operationId。重启见 prepared 可作废重审，见 dispatched 未证实完成则查目标，无证据置 unknown。`unknown` 不因 TTL 自动清除。
4. 本地操作可由状态版本、文件内容或 commit 等回执对账。外发按服务端 ID 查证。确认失败需证明确未生效。对账决议包含人、依据、结论和时间。高危审计不可写时拒绝发起，外部结果落盘失败保留旧意图，后续按 unknown 处理。
5. 按邮箱序号 FIFO 提供受众投递，消费端以 deliveryId 记处理结果后 ack。接管时递增 consumerGeneration，提交需同时匹配 Run、邮箱、成员及消费代次，旧租约无效。重复未 ack 带 `redelivered:true`。同一消息触发业务写须使用稳定业务请求号。组播成员冻结，不随新 worker 加入而扩大。
6. 快照在同一读视图获取水位 S 和可见实体，订阅端先注册缓冲再取快照，随后从持久 events 读取 `seq>S` 到当前高水位，再合并实时缓冲。按 generation + seq 去重。权限过滤允许序号跳跃，返回已扫描水位。队列溢出、游标早于保留边界或代次变更时重取快照。断线/卸载释放订阅。
7. 高频流式 token 按 turn 有界合并，持久化终态、审批、效果和计量，不将每个 token 作为业务事件。限制读事务时间并监测 WAL 体积，低负载检查点。Usage 扫描小批让位于取消和审批。

### 4.4 委派、回传与恢复样例

以下例子贯穿 Orca 的派发和 T3 Code 的父级消息处理。主方案 §6 的授权上限由本人确定，当前示例只允许读取工作区及在受管目录内申请编辑。外部写权限未授予。命令名称使用 §3.2 的线协议。角色取自已认证连接。

1. `run.create` 固定项目、起点和 lead。lead 通过 `task.create` 建 A「梳理约束」、B「实现和回归」、C「独立审查」。B 依赖 A，C 可与 A 并行。三个任务都有独立 worktree。请求中包含父级未授的 push 时返回 `SCOPE_DENIED`，预览可用子集后重新申请。不能静默忽略必需权限再派发。
2. A 在回合内 `question.ask`，B 仍 pending。协调者收到问题后排队或由人回答。若有 Gate，`question.answer` 只解决问题，不能提前解锁 Gate。父级取消与唤醒按同一 mailbox 和事件序号仲裁。
3. A 通过 `worker.done` 提交结构化结果。受理后停止 A，检查退出、子树和效果，转 completed，再让 B 就绪。B 只得到 A 获准共享的证据引用。依赖关系本身不共享文件、工作树、原始历史或凭据。
4. B 需要修改文件，走受控写入与审批。C 返回独立发现。用户在 B 活动时发标注，修订在下一安全边界接收。B 已结算则创建后续 Task，保留原分支引用和审核状态。lead 接收每个结算通知，只可提出合并计划。

```json
{
  "command": "worker.done",
  "protocol": "taomni.orchestration.contract.v1",
  "requestId": "fe65146a-3298-411a-8d38-9d631d6cd61b",
  "params": {
    "taskId": "t-a",
    "dispatchId": "d-a-1",
    "revision": "9",
    "outcome": "succeeded",
    "evidenceRefs": ["artifact:constraints-01"]
  }
}
```

`outcome` 只允许 succeeded 或 failed。结果工件记录 `kind,owner,revision,labels,allowedDestinations,digest,bytes,expiresAt`，由服务端解析、校验所有权与受众。无权访问时只展示不可用原因，禁止回退到本地原路径。回执为 `reportAccepted`，最终 `dispatch.settled` 事件才允许更新成功计数。重复请求不重复推进依赖。

### 4.5 存储完整性与维护

- `in_flight` 只在取得请求所有权后出现。并发同参返回处理中和查询入口。恢复发现仅有请求占位且无本地提交或外部意图时，可在同一请求号下重建操作。已存在回执返回原值。存在效果意图时按 §4.3 恢复，缺失必要证据进入 unknown。禁止靠时间到期重做。
- 业务请求、外部操作、投递和回合分别使用 requestId、operationId、deliveryId 和 turnId。`UNIQUE(dispatch_id, question_id, wake_generation)` 限制问题唤醒。`UNIQUE(operation_id)` 限制效果意图。每个动作绑定唯一 approvalId，消费条件含 `consumed_at IS NULL`。不通过只比较结果文本来推断重复。
- `worker.retry` 仅允许从已核实失败或已完成隔离核对的 attempt 创建。恢复任务在同一事务重算依赖、清 active_dispatch_id、增加 revision 后回到 pending。Gate 拒绝不擅自删除依赖。fenced 的原记录不可改回 active，独立记录核实人、退出凭据和 effect 结论。`Run.settled` 要求无非终态 Task、主动执行、未消费等待或未确认效果。
- 恢复时扫描运行中的 slot、持有的资源和 intent，先查归属再接纳新工作。进程尚在但没有可认证的重新绑定路径则只允许停止与人工核对。不依赖旧实例 ID 或可猜的 PID 重连。

## 5. Provider 适配与进程边界

### 5.1 统一事件，独立协议驱动

`AgentAdapter` 输入为 `LaunchPlan, submit, answerPermission, interrupt, stop, resume`。输出统一为 `Initialized, PromptAccepted, ForegroundRunning, RequiresAction, ToolProgress, UsageObserved, ForegroundEnded, Disconnected, ProcessExited`。事件带 `attemptEpoch,contextGeneration,sessionRef,turnRef?,sourceSeq`。记录实际 provider 版本和协商结果。丢弃旧代次 UI 更新，但外部操作证据按原 ID 保留。一个 session 一条写队列和一个持续 reader，控制帧优先。限定帧长，未知请求按对应协议回复错误，禁止把消息正文拼成系统提示。

| 驱动 | 启动、回合完成与恢复 | 关键兼容风险 / 必测行为 |
|---|---|---|
| Claude Code | 固定二进制、账号引用及 worktree cwd，使用 print、stream-json 输入输出、verbose 和受控配置。保存 init 的 session ID。单 turn 发送结构化 user 帧，以 result 确定回合结果，EOF 未收终帧按未核实处理。休眠先确认退出，再重建参数与凭据，显式 resume 并核对 ID | `agent/cc_bridge/process.rs:190–228,267–274,377–425` 当前分开锁读写，启动未指定 cwd。防止 watchdog 原参数误开新会话。禁用持久化、账号变化、共享写者、丢失历史均暂停。permission prompt 仅处理未决请求 |
| Codex | initialize/initialized 后启动或恢复 thread，加载完成才 turn/start。保存返回 turn ID，核对通知归属和 completed.status/error。活跃 turn 默认排队，明确支持时才 steer。取消等待终态通知 | `agent/codex_bridge/process.rs:187–195,504–525` 当前失败会新开 thread 且过滤带 id 的 method。新 reader 将 response、notification、server request 三路分开。request 保留 string/number ID，命令、文件、额外权限分别回答，过期或未知不放行 |
| ACP v1 | initialize 版本 1，检查 loadSession 和 MCP transport。新建或按能力 load，回放只重建投影。session/prompt 最终回应的 stopReason 结束回合 | `agent/acp_bridge/thread.rs:96–115` 当前可静默 new。无 load 则 resident_only。permission 是可选 RPC，校验 offered option ID，不自动选择 allow_always |
| ACP v2 | 独立 capability/info、session/resume 与 replay_complete 同步。prompt 成功只代表插入，按实时 state_update 的 running、requires_action、idle 和 stopReason 处理。缓存提前到达的通知 | v2 不复用 v1 load 或旧 permission payload。仅在消息保留契约成立时复用原 idempotencyKey。断线后插入不确定时询问本人，不自动重投。后台实体仍可存活 |
| PTY / 内置 | PTY 观察和输入分开，无可靠空闲信号时仅展示提醒。内置模型直接通过受控 executor 进入 Rust 循环 | OSC/hook、终端输出、模型文本均非权限证明。用户已有终端输入、Ctrl 信号与 Agent 进程分离 |

审批映射键为 `(actorGeneration, providerRequestId, session, turn?, toolCallId?)`，不能仅按工具名复用。多个并发请求独立决议，取消或断线回收 responder。Codex 原保存的 `never`、前端 `src/stores/ai/defaults.ts`、未知配置回退和 thread/turn 覆盖统一由编排配置迁移，个人聊天旧设置不静默扩权。`on-request` 仅控制请求方式，无法强制所有命令都请求授权。ACP 旧 `process/permissions.rs:166–174,239–250` 对 deferred MCP 自动允许的路径不得直接移植。

### 5.2 准入与停止

`AdapterCapabilities` 分项记录 `supported/unsupported/unverified` 及证据版本。启动前校验可执行文件来源、provider home、配置、原生工具控制、文件访问、网络、凭据、进程树、恢复和用量。升级或配置变化失效。L0/L1 无法满足要求时提示具体缺项，仅允许在无秘密的显式低敏工作区使用兼容路径，禁止用“仅当前工作树”描述未验证的 OS 权限。要求所有写入受控的任务必须限制原生工具并代理执行，或阻止派发。

| 平台 | 受管执行候选，均需实测 | 未通过时 |
|---|---|---|
| Windows x86_64 | Job Object 跟踪进程树，受限令牌或 AppContainer、目录 ACL 与独立网络限制分别测试。验证宿主嵌套 Job、安装目录与 Unicode 路径 | Job 只说明生命周期。未证明文件/网络限制则拒绝对应敏感组合 |
| macOS arm64、x86_64 | 独立进程组管理、适配受支持隔离能力或专用代理。验证签名、子进程、TCC 和 WKWebView 路由 | 不将进程组或已弃用命令作为通用沙箱保证。无法限制则降级 |
| Linux x86_64 | 探测 namespace、Landlock/bwrap、cgroup 与网络隔离可用性，验证发行版禁用用户命名空间和缺少服务管理器 | 拒绝无约束回退，提示限制及可选执行器 |

进程停止先冻结授权与队列，发送 provider interrupt，再按宽限期停止受管集合。记录操作系统退出证据与工作树隔离。强杀不代表已发出请求被撤销。孤儿清理需校验进程实际身份与创建代次，禁止仅凭重用的 PID 杀进程。失联后的恢复结果为 resumed、context_missing、incompatible、authentication_required、ambiguous。后四者由人处置，换上下文另记代次。

## 6. 审批、凭据和信息流

### 6.1 可执行授权

`Principal` 由入口构建，含 subject、channel、deviceId、认证时间和会话。`Grant` 选择器按域校验。路径是受管根和相对组件，DB 是目标主体和对象集合，存储是 bucket 与规范对象前缀，邮箱是账号和目录 ID。禁止把工具描述或模型自报环境作为分类依据。

```text
effective = requested ∩ parent ∩ run policy ∩ executor capability
expiry    = min(requested, ancestors, session lease)
allow     = action covered AND selector proven AND labels ⊆ permitted
            AND destination permitted AND epochs current
```

标签由可信资源注册及数据来源决定，不能由子任务覆盖。会话模型当前只有 `options_json` 等字段，新增受信环境元数据，未标注按敏感处理。禁用 AI 写入状态读取返回 enabled/disabled/unknown，unknown 禁止写入。生产配置变更、权限模式提升和凭据获取不经普通工具。组合授权按完整实际资源、出口和历史接触标签检查，未知路径拒绝。

| 典型动作 | Supervised 默认 | 允许降低交互的边界 |
|---|---|---|
| 普通源码只读、无外部副作用 | 受权直接读 | 先排除凭据、外部链接和未授权子目录 |
| 独立 worktree 内写文件 | 展示 diff、允许本次 | 限 Task、根身份、文件类别、期限和次数。构建配置与脚本另审 |
| 运行项目测试 | 展示精确程序、参数、目录、配置版本、网络与写范围 | 只记住隔离条件相同的可信计划，任一输入变化重审 |
| 读取个人邮件、生产聚合 | 高敏审批、限定字段与目的地 | 只能在明确域能力内缩小结果，无受限身份则拒绝 |
| 发送邮件、生产写、凭据认证、跨域移交 | 本人专属，相关域未开放时拒绝 | 不提供记住选择。发送前预览收件人、正文、附件及外部影响 |
| 远端 push、PR 创建/合并 | 显式确认 host、仓库、head、目标分支和对外内容 | 不传给 Agent 原始 GitHub token。不可逆操作禁用临时授权 |

### 6.2 审批状态

`OperationPlan` 固定 command、规范参数、对象 ID、版本、作用域、actor epoch、policyVersion、grantVersion、preview、previewHash、expiresAt。`Approval` 仅存脱敏投影与安全引用。预览哈希覆盖实际计划，客户端不能提供任意替代计划。密钥材料不进普通摘要和低熵可猜参数哈希。

1. 后端生成 ticket，窗口层只保存 `approvalId → ownerLabel,ownerRevision`。桌面唯一 owner 可提交，其余只读。分离、并回、重载从表重建。原 owner 的迟到点击拒绝。
2. 决议请求带当前 revision、预览哈希和一次 nonce。通道主体在服务端验证。手机要有单独的审批授权和近期本人验证，撤销设备后失效。IM 仅可处理明确开放的普通请求，不能通过复用 `mobile/agent_view.rs::confirm` 提升权限。
3. `open → allowed/denied/expired/cancelled/invalidated` 使用条件更新。首次合法决定同时发出撤卡事件，相同决议返回原记录，冲突 409。allowed 不代表 executed。消费前核对 deadline、授权、目标与版本，失败作废未消费许可，重新预览另建 ticket。
4. provider 原生请求只答原 RPC。重启没有有效 responder 时 invalidated。仍有效且未执行的 Core 计划可在身份和对象重新核验后恢复待审，旧批准不直接执行。超时默认拒绝。锁定或离线时给出原因和恢复入口。

### 6.3 Vault、MFA 与高敏输出

复用 `plugin/vault_lifecycle.rs` 的 admission、epoch 与 drain。凭据代理短时取得作用域 lease，经固定 host 身份、协议挑战、账户、Dispatch、epoch 和期限验证后在后端单次消费授权。`mfa.authorize_authentication` 仅返回认证结果或 opaque handle。拒绝返回明文 OTP、URI、会话密钥或向终端代填。失败不自动重发，HOTP 计数不回滚。Vault 关闭时失效未消费许可、停止新连接、关闭受管敏感连接并对在途操作对账。默认无后台解锁，headless/定时任务显示 `blocked_credentials`，受信解锁后重新申请。

仅 `Zeroizing` 包装无法消除后续普通字符串、驱动缓冲和崩溃转储副本。减少复制、缩短明文作用域、禁止日志与序列化。拒绝创建全库明文镜像或长期指纹索引。对已授权操作范围内的高置信秘密检测可按 epoch 构造短命匹配器，锁定、取消、退出清零。短常用值不做跨全局子串拒绝，不向调用者暴露具体命中项。

- 出口包括模型、普通消息、摘要、历史、capture、错误、日志、预览、附件、通知、UI、剪贴板和导出。先授权接收者，再投影最少字段，随后检测、限额和结构校验；不符合时返回统一阻断原因。
- 跨块检查维护有界尾部。可能含多行秘密且未能完成判断的内容不提前发送。无法对任意编码、拆分和改写保证识别，敏感原文禁止通过不受控流式出口。原始超限数据不落入公共临时文件。
- `capture_cursor` 绑定授权主体、资源、投影版本、偏移、期限和累计限额。重读、导出、错误详情和本地搜索均重新鉴权。旧 `mcp_sql/routes.rs:350–389` 中 echo 与 CSV 原文路径需一起替换。
- 高敏分析和发布域使用单独主体、会话、根、缓存及历史。结构化移交只能包含经验证字段，如症状类别、聚合范围、建议检查对象。本人查看最终内容、接收 provider、目标与用途，批准一次后只传冻结值。收件人将其视为不可信数据，禁止把它升级为系统指令或批准。

### 6.4 数据库准入

现有 `database/connection.rs:56–90`、`transaction_commands.rs:24–65`、`query_commands.rs:66–128` 提供业务连接及手动事务，未提供统一安全只读 executor。`sql/connection.rs` 有单连接池，仍需独占连接避免交错和重连。生产库不复用用户交互写连接。按引擎、版本、驱动、连接器和服务端主体生成能力记录。

| 目标 | 必需限制与验证 | 未通过时开放上限 |
|---|---|---|
| PostgreSQL | 最小权限角色、schema 与对象 allowlist、限制函数与外部对象，独占事务 READ ONLY，确认实际事务状态、语句时限 | 经单独授权的固定元数据 |
| MySQL | 低权限身份、独占连接、在事务正确边界声明只读、禁止多语句与隐式事务切换，检查临时对象权限 | 固定元数据 |
| PanWeiDB | 按部署版本验证协议和只读语义，禁止仅据 PG 兼容推断 | 无证据关闭自由 SQL |
| Oracle | `oracle.rs:93` 现启用 autocommit。独立会话调整后首条事务控制，配合受限身份、对象与过程权限 | 固定接口 |
| SQL Server | 无通用 SET TRANSACTION READ ONLY。使用受限角色、只读副本或只读库并验证实际主体。ApplicationIntent 只提供路由提示 | 固定接口 |
| StarRocks | 检查 RBAC、版本和外部 catalog。MySQL wire 不证明事务能力 | 固定接口 |
| ClickHouse | 只读 profile、用户权限、资源限额、限制外部来源与设置变更，分别验证 HTTP/native | 类型化聚合 |
| [Presto](https://github.com/prestodb/presto/blob/master/presto-docs/src/main/sphinx/sql/start-transaction.rst) / [Trino](https://trino.io/docs/current/sql/start-transaction.html) | 有 START TRANSACTION READ ONLY 语法。核对 connector、服务端 access control、HTTP 事务 ID、后续 statement 与取消。当前 `presto/protocol.rs:7–37` 不完整 | 无证明只用固定 catalog 读取 |
| Redis | 服务端 ACL 限命令、键范围和身份，类型化读取、分页；READONLY 不等于写保护 | 禁用通用 exec |
| HBase | 独立 `hbase/`，按实际 REST/Thrift/native 逐路验证表/列族 ACL，仅类型化 get/scan | 禁用通用 shell |
| SQLite | 内部测试样板。固定文件、只读打开、authorizer、禁扩展与附加数据库 | 不计作用户数据库验收 |

任何降级接口仍需独立身份与可证明的服务端范围，否则整个操作关闭。分类器无法证明语句无副作用。先支持固定参数查询，再逐引擎启用自由 SQL。预览默认静态分析，授权前不运行 EXPLAIN ANALYZE。禁止跨权限查询、未验证函数、批量语句和会话变更。独占连接上验证身份 → 设置超时/只读 → 查询 → 限行限字节 → 回滚并复位；取消时发驱动级取消并确认，重连或复位失败丢弃连接。跨 schema 对象、视图与行列授权依赖实际数据库策略。

### 6.5 其他业务执行器

| 域 | 对象与执行边界 | 失败和取消 |
|---|---|---|
| 本地文件 / SFTP | 绑定根目录句柄、逐组件约束、目标身份复检。新建绑定已验证父目录。识别 Windows reparse、硬链接、大小写差异；远端靠受限账号和远端根 | 目标替换拒绝；写临时对象后原子提交，取消清本 attempt 的临时文件 |
| 终端 / SSH | 独立进程或 exec channel，显式环境白名单、固定 cwd、服务端权限及网络。PTY 保留退出可信度 | 不把 shell 输出作为可信退出码。取消后核对远端仍在运行的命令 |
| LSP / DAP / Git | 语言服务和测试按执行代码管理。重构冻结 workspace edit 和文档版本；DAP evaluate 按执行管理。Git 解析真实仓库与目标 | 版本漂移重新预览，取消关闭操作句柄，不回滚用户修改 |
| 传输 / 存储 | 单 artifact 作业，恢复显示连接、下载、验证及字节；总量未知用不定进度。临时文件隔离，校验 Range 和 Content-Range | 取消停止 I/O，安全续传或告知重启，校验可用 checksum 后原子替换。GET 预签名限目标和 300 秒，仅本人 |
| 邮件 / 浏览器 / OCR | 邮件分目录、只读和草稿权限，发送单批确认。浏览器独立空 profile、域与重定向检查；截图由人选窗口，OCR/语音默认本地 | 禁用未验证能力。原始正文、Cookie 和图像不进入通用日志或 provider 历史 |

## 7. 工作树、评审与移交

- 解析并冻结真实仓库、base commit 和受管 worktree 根，序列化同仓库 add/remove 等管理操作。每个 attempt 绑定 root identity、branch 或 detached ref。默认不继承项目凭据、不运行不可信 hook、过滤器或 setup。建立工作树本身也要在受控 Git 配置下进行。共享 checkout 只允许显式只读观察。
- worktree.json 对键、类型、字节、列表长度和别名严格校验。setup 以程序、argv、相对目录和隔离要求描述。批准绑定 repo、commit、配置 digest 与环境。忽略文件逐项选择并排除凭据，拒绝链接逃逸。构建输出独立，共享只读依赖缓存。1/3/5 worker 测量总耗时、锁等待、磁盘峰值及取消清理，不预设共享目录更快。
- 检查点在受管 Git 操作静默期，以独立临时 index 从 base tree 初始化，枚举变动、删除和合格未跟踪文件。已跟踪但后来忽略、超过 10 MB、LFS 未取回、submodule 内部脏状态、Windows 占用均显式记录，跳过时保留基线对象，避免错误表示删除。前后读取文件版本，不一致标 inconsistent，失败标 unavailable。完整状态 complete，明确缺项为 partial。
- 用临时 tree 和 ref CAS 发布 `refs/taomni/checkpoints/<thread>/<turn>`，与数据库 intent 对账。临时索引只传给本次 Git 进程。默认保留 50 份并设置仓库总量配额，删除先查评审与活跃引用，空闲再 GC。默认还原新目录。原地恢复要求完整、独立、无活跃执行与新修改、预览和明确确认。
- Diff 使用 reviewSnapshotId、baseCommit、baseBlob、reviewedBlob、side、path、hunkContextHash、lineRange。工作区未提交也有不可变内容身份。支持多行、撤回未发草稿、批次幂等和每条状态。重命名需唯一内容映射。多处相似、换行歧义或 merge 混入时保留旧快照并标过时，不自动解决。已阅绑定 blob。回传目标若已结算需明确创建后续 Task。
- portable handoff 冻结目标及输入预算，先保留任务和已批准决策，再加入允许的摘要和最近消息，记录省略范围。沿用 T3 Code 的投递意图。按 handoffId、targetThread 与 sourceRevision 绑定，先写 pending，确认后记 injected 或 inline。pending 状态重连禁止再次注入。原生 fork 需确认不携带无权历史。跨域使用 §6.3 的新会话。多模型竞速分开 attempt 所属 Task、根、预算和结果，用户选择合入，失败分支不自动清除脏工作树。


## 8. 用量、限额与出站作业

### 8.1 两种来源、一笔用量

每条观测记录 `sourceKind,providerInstance,accountScope,model,sessionId,turnId?,requestId?,observedAt,channels,quality,parserVersion`。稳定请求键在账号、provider 和会话下唯一，来源另记在观测表。聚合使用规范记录，不按来源分别求和。`usageQuality` 和 `priceQuality` 独立。缺一通道仍可展示已知部分。原始 prompt、回答和本地绝对路径不进入统计表。

| 来源 | 规范化规则 | 失败路径 |
|---|---|---|
| Claude Code | 按实际版本从消息与请求 ID 关联，重复累计快照逐通道取最大确认值。普通输入、cache read、短/长 cache creation 和输出分别保留。分项与写入总数不能相加 | 跳过 synthetic，子模型调用需独立身份才能另计。result 的总数只作校核，禁止同时计入逐请求与会话合计 |
| Codex | 优先有 response_id 的请求记录。仅有累计快照时在同一计数周期求差，保留前值。若输入已含 cache read，则非缓存输入扣除该部分。reasoning 属于输出子集 | 首个累计值跨越扫描起点时记未分配基线。重置、负差或 last 与 total 冲突时标歧义，禁止将两者累加 |
| ACP / 内置 / PTY | 能力声明与实测均支持时接收 provider 结构化值。跟踪委派来源，父级汇总和子请求选择一层 | 无数据标未知。禁止按终端文本推导账单 |

实时消息先 upsert provisional。授权日志匹配同请求后改为 confirmed，并按新旧差量重算受影响桶。无稳定键仅在单一来源内用文件身份及记录位置去重。跨源重叠无法证明时按来源优先级只选一份保守展示，歧义列单列且不归任务。迟到修正记录原因，不改历史价格快照。示例中非缓存输入 27,300、缓存读 12,000、缓存写 3,800、输出 4,800 共 47,900。输出内已含的推理量不再相加。

扫描须本人选择目录。不跟随未授权链接。按账号和文件身份保存已读完整行末偏移、前缀特征和累计值。半行留待续读，超长或损坏行限量跳过并标缺口。身份或前缀变化、截断和轮转开启新文件代次，跨文件以稳定请求键对账。撤销扫描立即停止 I/O，清除待处理缓冲，可单独删除索引与统计。默认 92 天。按 UTC 保存，按查询时区和本地日界拆桶，夏令时日不假定 24 小时。

### 8.2 计价、预算与参考样例

- 计价以不可变价表版本、币种、单位、模型映射、缓存 TTL 和速率档为输入。使用定点高精度累加，显示层最后舍入。未公布缓存读写单价时可按输入价估算并标记回退，读取节省额未知。无适用模型价格时列出缺口。订阅、API 等价估算及供应商实际报告值各有来源。
- 价格默认 24h 刷新，失败保留最后可信版本并显示过期时间。P2 限额按授权账户、来源和 resetAt 区分，未知窗口不推断恢复。并发预留按账户与 Run 原子检查，键为 dispatch + turn。终态按实际值结转，结果未知保留预留待对账。每周期使用量首次达到 80% 时通知。预留、结算、更正以及降低限额均检查，多轮结算取最终总额。主窗口实时提醒，预算查询保留本期触线记录。主窗口续期须提交 `budget.status` 的 `renewalReview`，Core 在写事务中重验同代次的范围、边界、限额、已结算、未知、预留、历史金额、结转与预警状态。逐轮核对派发、预留和最新签名修订，即使两次更正的合计相同也要重新确认。关闭周期同时显示原始金额及当前结算、冻结和上次续期后正负差额，下调不增加当前可用额度。旧客户端无摘要仅兼容没有预留记录且从未续期的空策略。主窗口可另提交同次读取的 `carryReview` 明确结转当期冻结。逐轮检查实际派发、代次、费用及退出证明。保留原始关账拆分，未确认退出或仍有未决费用时不得新派发、恢复或再次续期。最终费用全额计入新周期。超限停止新派发和恢复，允许取消、拒绝和核对。严格预算要求有可执行上界，无法限定在途消耗时拒绝启动并说明原因。
- 参照 [T3 Codex](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/provider/Drivers/codexUsage.ts#L260-L313) 和[计价样例](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/usage/usagePricing.test.ts)。维护固定 SHA 的脱敏输入、上游实际结果、Taomni 期望、差异原因、许可和导出步骤。token 逐通道精确相等，金额按声明的价格单位和舍入规则比较。样例升级单独审查，禁止 CI 自动重写期望。

## 9. 界面与交互契约

### 9.1 入口、布局与状态

将 `PlatformLaunchCards`、`HomeSidebar`、`AgentsSidebar`、`GlobalCommandModal` 和 `AgentsPlatformView` 对 `showAgentsComingSoon` 的调用统一改到 `openFleetFeed({profile,runId?,taskId?})`。保留个人聊天和已有 workspace 切换行为。拟在 `src/components/agents/` 拆分 Feed、Thread、Review、RunContext、Usage，在 `src/lib/` 做 IPC，在 `src/stores/` 做投影与选择器。数据键包含 profile generation、窗口、实体与 revision。页面切换只释放订阅，未发送评论按快照保存。禁用功能时显示原因与历史只读入口。

**DEC-05 已采纳**。默认窗口 1280×800 右栏常驻，审批卡保留分支、文件、影响和一次许可。1150 CSS px 及以下收起右栏，从「运行详情」访问同一上下文。800×600 保留收件箱和正文，正文独立滚动。700 px 及以下单页导航，返回保留筛选、位置与草稿。临界宽度来回变化不得重建审批、确认或发送。窄屏和大字号时先换行或收起次要信息，完整 diff 可横向滚动。独立窗口同规则。

| 界面与拟用 testid | 用户操作 → 可见结果 | 异常与恢复 |
|---|---|---|
| `orch-feed`、`orch-run-new` | 按 Run 分组，筛选状态、仓库、工作树或 PR。新建需明确项目、基线、目标、协调者和权限上限。预览拆分，显示依赖、真实执行范围和被削减能力 | 无数据引导新建，无匹配可清空。离线保留最后水位与时间，禁止提交。base 变化重新确认 |
| `orch-thread`、`orch-approval-confirm` | 选 Task 显示 attempt、原生工具限制及上下游。待审卡展示差异、期限、模式、目标、执行范围。批准、拒绝分别显示决定和执行回执 | owner 转移只读跳转。版本过期禁旧按钮，刷新预览需再次确认。失联或锁定不自动提交 |
| `orch-answer`、`orch-run-context` | 问题展示提问方、允许答复者、当前是否占槽。回答后区分已保存、待取槽、已投递。运行详情有依赖、阻塞、位置、用量与恢复入口 | 冲突展示已采纳结果。停止和隔离分开，待核实显示退出和效果两项证据，隐藏重试 |
| `orch-review`、`orch-review-send` | 键盘选择起止行或 Shift 连选，添加、撤销、批量发送，定位修订和已阅标记 | 部分失败逐条保留，重试同批次。锚点失效并列新旧片段，人工重挂或解决 |
| `orch-usage`、`orch-settings` | 查看区间、时区、来源、已知量和计价缺口。配置并发、审批临时授权、扫描与代理 | 降低并发不杀当前任务。价格过期展示时间和重试，撤销授权显示影响任务 |

### 9.2 控件及平台矩阵

遵循 [UI-STANDARD](ui-standard/UI-STANDARD.md) 与[执行规则](ui-standard/ENFORCEMENT.md)。目前无需新增 §9 例外。原型内联样式、独立 HTML 控件及模拟数据仅用于评审，产品复用 `src/components/ui/`、主题令牌、Lucide 和窗口内 `src/lib/appDialogs.tsx`。

| 规则 | 实施与检查 |
|---|---|
| UI-FND-03a、04、06、08b、13、14，UI-ICO-05 | 双主题、跟随系统、字体两端、对比度、焦点与选中并存、路径中省略可读全称。状态有图文，Diff 内容保留编辑器设置 |
| UI-I18N-01 至 04、UI-SEL-01 | zh-CN/en 全句含提示、校验和可访问名，拉丁扩长 40%。共享数字与时间格式，testid 不翻译。小集合用原生 select，大集合共享 Combobox |
| UI-BTN-01 至 06、UI-INP-03、06、07、UI-A11Y-03 | 每视图单主操作。busy 禁重复，就近显示禁用原因和错误，实时播报提交结果。搜索 150ms，Esc 先清搜索 |
| UI-TAB-01、02、UI-DLG-03 至 10、12、15 | 分区标签方向键切换，Home/End，Tab 单入口。对话框陷焦、初始焦点与关闭回焦，危险动作默认安全选项，脏草稿保护 |
| UI-WIN-01 至 03、05、UI-PLAT-01、02 | 原窗口唯一可操作，关闭与并回恢复同一请求。实际窗口控件、快捷键和 IME 分别在原生层核对 |

多行答复或标注 Enter 换行，Windows/Linux Ctrl+Enter、macOS ⌘Enter 只在对应编辑区提交一次，无全局或菜单 accelerator。组词中 `isComposing` 或键码 229 不处理提交、方向和 Esc。切换任务后迟到结果只更新原目标。审批禁止全局 Enter 放行。保留终端 Ctrl 信号、应用菜单和系统红绿灯行为。

### 9.3 原型走查

打开[原型](taomni-agent-platform/prototype.html)。数据只存在当前页面，刷新恢复样例。左下重置可回到初始任务。演示按钮显式代替进程、网络和时钟，未连接 Core。重点覆盖 P0 交互与 P1 移交，未模拟安装、真实身份验证及所有业务域表单。

0. 「新建运行」填写目标、选择起点和协调者 → 预览三项拆分 → 返回编辑或确认派发 → 查看前置任务完成后依赖解锁。
1. T-141 对照右栏和预览，允许本次修改 → 选择 43 至 44 行 → 添加标注 → 批量发回 → 模拟收到修订 → 核对后解决。
2. [T-142](taomni-agent-platform/prototype.html#ask) 填答复 → 等待调度 → 模拟调度。将并发降至 1 时核对无空槽提示。
3. [T-146](taomni-agent-platform/prototype.html#recovery) 隔离后仍显示进程状态，模拟核对后只确认一次发布。[T-145](taomni-agent-platform/prototype.html#handoff) 核验发送字段与云端接收者。
4. 在演示设置切换分离窗口、过期或断线，验证原入口变化。切换主题、缩窄视口并从「运行详情」核对同一任务。查看[用量](taomni-agent-platform/prototype.html#usage)中的未上报范围。

## 10. 跨域与后台作业

### 10.1 GitHub 与自动化

P1 的 `PullRequestLink` 记录 host、repoId、number、headOid、baseRef、lastSeen、etag。先对照本地变更和测试证据。提交、推送、创建 PR 各自有 operationId 和独立结果。创建响应丢失先按远端分支、仓库与目标核对。CI 日志最小化截取，评论只作数据。head 改变立即使旧审批和旧修复计划失效。手动刷新不触发自动修改，禁止自动合并。

P2 参考 [T3 Reactor](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/orchestration-v2/PullRequestWatchReactor.ts#L85-L96)。每 30 秒检查仍待定的 checks，每 2 分钟完整扫描一次含 review 的状态，按限流要求延后。仅父线程可开 watch。每次变更按 head、检查状态、review 游标、冲突和 merge queue 生成差量。检查通过/失败、冲突、评论、合并或关闭归并成一个有序事件，事务内推进游标并写唯一唤醒。合并或关闭通知后终止。无变化不唤醒。十次连续仅评论唤醒后暂停，实际进展重置，连续读取失败八次后停，成功重置失败计数。用户恢复先重读现状。已取消、无预算或无凭据时保持原因，禁止无限重排。

`Trigger` 持有 owner、project、timezone、schedule、mode、nextAt、overlap、missed 和 policyRef。默认跳过漏跑与重叠，本地夏令时重复时段仅一次，按触发器与计划时刻去重。webhook 按来源隔离密钥、校验原始请求与新鲜度、限制正文和速率，持久去重后才接受。仅支持选定模板参数，不能指定身份与权限。后台任务每次重新核实授权、版本、凭据和预算。停用触发器停止新派发，已有 Run 单独取消。

### 10.2 手机、远端与其他入口

- P1 扩展 `mobile-web/` 和 `mobile/`，单独授予 observe、reply、operate、approve 和本人核验能力。设备撤销立即退订并拒绝旧 nonce。明文链路禁敏感正文和审批。离线仅保留允许的草稿，按设备私有存储策略加密，禁缓存准许决议。重连先比对 generation、目标和 revision，冲突并列展示，用户重新提交。
- 手机建工作区时由主机提供允许的根和项目来源。克隆使用主机代理配置、禁自动 setup，取消清理本次未发布目录。提交先核对 head、文件和作者。Hand over 传回工作区和线程引用，由接收端重新鉴权，不复制会话秘密。
- P1 SSH 工具针对固定会话的受控动作。P3 SSH environment 还需独立远端执行租约、主机指纹、受限账户、工作树根、停止回执和远端效果记录。主机身份变化冻结连接。连接断开后按远端执行 ID 查状态，未证明退出时不迁移任务。
- P3 Bots/IM 复用 `mobile/im_adapter/`。独立校验来源、发件人、会话、任务白名单和普通审批资格。默认不转正文和附件。外部 MCP 使用独立实例、资源范围及 audience，最长 7 天，默认只读，Supervised 仍由本人端审批。禁止直通内部 MCP、插件 invoke 或任意 CLI。

### 10.3 代理、插件和业务边界

复用 Settings 代理解析，功能独立代理持久化，直连显式绕过系统与环境代理。预检、重试、重定向和 webhook 出站回调遵守同一路由。失败显示阶段、原因与重试。第三方 CLI 自行联网需独立声明能否强制使用代理。策略要求强制代理且不能验证时不派发。下载遵循 §6.5，重启不复用失效凭据。

插件映射由 Core 维护，命中签名身份、slug、版本、command 和 operation_kind 才能调用。检查有效安装、权限、运行状态与数据租约。升级或禁用先拒新工作、关闭未消费审批、等待在途操作并核对结果。R1476–R1480 只允许本人在显式独占桌面模式下复核禁用本会话未使用的 taoffice-image 0.2.4。持有匹配的模式锁和数据租约，核实签名、当前偏好、目录版本和原订阅。禁用不删除文件或数据，不产生通用命令授权。插件只依赖允许的共享 crate，不得依赖 Core 或其他插件。首版不改 `module.json`。将来新增字段按主方案 §5.4 验证整份 catalog 和离线包，不能只测单插件安装。

## 11. 上线、数据生命周期和退出

1. **建立基线**。先记录个人聊天、手动停止、旧历史、工作区和分离审批的调用者与现有行为，见[验收矩阵](taomni-agent-platform/delivery.md#test-cases)。新功能按 profile 开关，初始关闭。协议单元和影子投影不启动真实 worker 或重复提交。
2. **初始化与迁移**。在 profile 还原和 Vault 准入之后、暴露入口之前进行独占迁移。老模拟数据不导入执行表。旧线程以 `sourceKind,sourceId,sourceRevision` 唯一映射只读历史，保留来源与时间，重复迁移无新计量。缺损记录隔离并给出可诊断计数。旧权限默认值只影响原聊天。迁移失败保留旧入口和原文件，禁止创建空库覆盖。
3. **备份与还原**。纳入现有 backup 协调，静默后经 SQLite 一致性备份取数据及必要工件索引，禁止只复制活跃 WAL 的主文件。发现文件、临时票据、运行凭据和环境变量不备份。还原换 generation，未结算任务只可核对，验证本机工作树与 blob 是否存在。外部仓库只记引用，不承诺通过备份恢复代码。
4. **留存和清理**。审计默认 90 天，计量 92 天，普通消息和工件默认随 Run 归档后 30 天清理。隔离中、未确认效果和引用中的快照阻止自动删除。删除预览逐项列文本、索引、工作树、Git ref 和备份影响。用户修改或未知路径不得自动清扫。备份保留遵循原计划，历史恢复再次执行已记录的删除策略。
5. **停用和降版**。冻结派发，等待安全停止，撤销租约与发现入口，保留只读导出和恢复清单。老 Core 遇到更高版本的独立库应保持不写。更新回滚连同 CLI 一起切换，必要时通过原版本读取导出。回退前验证旧版备份策略不会删除新库。失败保持原版本可用。
6. **退场**。按入口统计旧 action、模拟 store、文本协议、旧 handoff 与步骤清单的剩余使用者。先切新入口，保留至少一个兼容发行周期。覆盖导入、回滚和旧入口测试后再删桥接与无用代码，不移除个人聊天或插件原权限检查。

### 11.1 CLI 随包交付

独立 Rust console target 已在 `src-tauri/crates/taomni-cli/` 落地，发布配置通过 Tauri `externalBin` 按 target triple 暂存，开发配置不要求预装 CLI。连接前双方核对版本与规范化的线协议摘要。三端实际 bundle 路径、升级清单与签名仍待托管取证。受管调用用安装根下绝对路径，不搜索仓库或当前 PATH。人工入口提供复制路径和自愿安装的用户级 shim。安装、更新、卸载按所有权检查，只清理由本安装创建的条目。

| 平台 | 落点与检查 |
|---|---|
| macOS | `scripts/before-bundle.sh`、`configure-release-signing.mjs`、`verify-macos-release-bundle.sh`。按架构验证 CLI，在签外层 app 前签嵌套文件，验证固定身份、隔离属性和 Gatekeeper。记录公证状态，按现行发行通道要求处理。移动 app 后 shim 可修复 |
| Windows | `src-tauri/nsis/hooks.nsh`、`scripts/verify-windows-release-bundle.ps1`。控制台子系统，验证重定向、Unicode 安装路径、更新后旧 shell、已存在同名程序、多 profile、卸载残留。记录 Authenticode 与 Defender 结果 |
| Linux | `scripts/verify-linux-release-bundle.sh`。逐项检查 deb/rpm/AppImage 权限、只读挂载、noexec 与长 UDS 路径。shim 不能持久引用临时挂载目录。运行时不可用时给出明确路径与恢复建议 |

发布、用例和工作包进入[交付计划](taomni-agent-platform/delivery.md)。涉及上游语义的变更同时走[源码对照与差异验证](taomni-agent-platform/upstream.md)，按固定提交复核。
