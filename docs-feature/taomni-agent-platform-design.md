# Taomni Agent 平台详细设计

> 状态：设计稿 v1.1（2026-12-24，架构评审修订版）
> 基线：Taomni main `47c1510e6`，core 0.6.11
> 原则：**语义参考 + JSON Schema 单源契约 + 无窗口 Rust 运行时（含编排、能力治理与 Usage）+ 精准最小 vendor。**

## 0. 定位与原则

Taomni Agent 平台把 Taomni 从「带 AI 助手的远程工作台」升级为「多 agent 编排平台」：一个 coordinator agent（或用户本人）拆分任务，多个 worker agent（Claude Code、Codex、ACP agent、直连 LLM 等）在隔离环境中并行执行，通过结构化契约汇报、提问、等待审批；所有 worker 在严格安全边界内调用 Taomni 的功能性能力（SSH/终端、SFTP、数据库、工作区/LSP/DAP/Git、对象存储、文档、邮件、沙箱浏览器、插件等）作为工具底座，形成超越纯 coding 编排的结构性差异化。

设计原则：

1. **无窗口 Rust 核心优先，前端纯薄投影。** 编排运行时（状态机、调度、mailbox、唤醒、审批、审计）、能力底座（工具注册表、二维风险矩阵、Scope Grant、输出 DLP）与 Usage 引擎（扫描、定价、五通道聚合、限额窗口、预算熔断）全部运行在脱离 `tauri::AppHandle` 与 WebView 的 Rust 核心中。关闭桌面窗口或 `--headless` 模式不影响任何执行、审批或预算熔断。
2. **契约单源与精准最小 vendor。** 编排线协议以 Rust 权威结构体导出 JSON Schema 为单一事实来源（SSOT），自动派生 TS 类型与契约测试，不引入上游 Electron/Node/Effect/Zod 运行时。vendor 仅限于高价值、零运行时耦合的参考资产（Orca 技能指南与契约测试向量、T3 usage 黄金测试向量、PTY 兜底态解析器），且明确区分“协议级 adapter 语义”与“PTY 兜底语义”，不机械照搬。
3. **无历史包袱，但诚实评估复用改造成本。** 放弃原生 ReAct 循环、Tao Home 的 ActionKinds 授权语义、手动 handoff、假编排 store。保留域服务、桥进程管理、MCP 形态、审批通道与分类器资产，但必须先补齐其 `AppHandle` 解耦、前端回调后端化、安全绕过修补与五通道 usage 解析升级。
4. **能力底座以“不可信 worker（Prompt Injection）”为前提设计纵深防线。** 权限默认保守（边界感知 Supervised），二维风险矩阵（破坏性 × 敏感度）取代一维分级；启发式分类器只作前置提示，真实安全靠引擎层硬兜底（DB 只读事务、路径 `canonicalize`、协议层句柄代持凭据、全局强制输出 DLP 与 Vault 指纹反查、跨工具外泄隔离）。
5. **跨平台安全通道先于功能铺量。** 独立控制台二进制 `taomni-cli` 与桌面 GUI 解耦（规避 Windows `windows_subsystem = "windows"` 管道失效）；本地 IPC 走受限权限 Unix Socket / Windows Named Pipe + 按 Dispatch 签发的角色 Token，严禁 worker 伪造身份或自批高危操作。
6. **契约先于实现，Spike 先于 P0 全面展开。** 任何跨进程接口先定 JSON Schema 与版本协商；回执普遍带 `next` 动作；进入 P0 前先以 5–7 天 Spike 实证无窗口运行时、Windows CLI 鉴权、协议级唤醒与 DB 只读/DLP 纵深防线。

## 1. 总体架构

```
┌──────────────────────────────────────────────────────────────────────┐
│ 薄投影视图层 (Desktop React WebView · 分离窗口 · Mobile Web)           │
│  Fleet Feed · Thread 视图 · Diff 标注 · 审批收件箱 · Usage 页 · Run 图  │
├──────────────────────────────────────────────────────────────────────┤
│ RuntimeHost / EventSink 抽象 (Tauri IPC/Event  |  Headless Mobile WS) │
├──────────────────────────────────────────────────────────────────────┤
│ 无窗口 Rust 核心运行时 (src-tauri/src/orchestration/ + capability/ +   │
│  usage/，零 AppHandle 依赖，桌面与 --headless 共用)                    │
│  ┌──────────────┐ ┌──────────────┐ ┌──────────────────────────────┐  │
│  │ 编排核心      │ │ Worker 运行时 │ │ 能力底座 (CapabilityRegistry) │  │
│  │ Run/Task/    │ │ 协议级Adapter │ │ 域工具: terminal/db/git/lsp/… │  │
│  │ Dispatch/    │ │ (CC/Codex/ACP │ │ 二维风险·Grant Scope·预览     │  │
│  │ Message/Gate │ │  /直连LLM/本地)│ │ 引擎硬兜底·全局DLP·审计       │  │
│  │ 唤醒/围栏/调度│ │ PTY 兜底     │ └──────────────────────────────┘  │
│  └──────────────┘ └──────────────┘                                   │
│  ┌──────────────┐ ┌───────────────────────────┐ ┌─────────────────┐  │
│  │ 审批中心      │ │ Usage 引擎 (全 Rust)       │ │ 自动化           │  │
│  │ 桌面+mobile  │ │ 增量扫描·LiteLLM 定价      │ │ Scheduled tasks │  │
│  │ +IM 统一收敛 │ │ 五通道聚合·限额窗口·预算熔断│ │ PR babysit      │  │
│  └──────────────┘ └───────────────────────────┘ └─────────────────┘  │
│  SQLite (orchestration.db) · 单调事件总线 · 审计日志 · 本地安全 IPC   │
├──────────────────────────────────────────────────────────────────────┤
│ Taomni 后端域服务 (纯后端调用，不依赖 WebView 回调)                     │
│  terminal/ssh · filebrowser/sftp · database(含RO事务) · workspace/   │
│  lsp/dap/git(linked_worktrees) · objectstorage · viewer/notes ·      │
│  vault(后端代持) · plugin host(有host插件) · mobile 控制面 · …        │
├──────────────────────────────────────────────────────────────────────┤
│ 外部 Agent 进程 (用户自有订阅/登录)                                    │
│  Claude Code · Codex · ACP agents · 直连 API · 本地模型 · PTY CLI     │
└──────────────────────────────────────────────────────────────────────┘
        ▲ 独立控制台二进制 taomni-cli (UDS / Named Pipe + 角色 Token)
        ▲ MCP Endpoint (按 Dispatch 签发 Grant Token，不透传给子命令)
        ▲ 进程内直连 (直连 LLM 直接调用 Rust CapabilityRegistry trait，零 HTTP)
```

关键架构边界：

- **无窗口 `RuntimeHost` 抽象**：桌面 Tauri 壳与 `src-tauri/src/mobile/headless.rs` 分别实现 `EventSink`（事件推送、桌面通知、UI 辅助查询），`orchestration/`、`capability/`、`approval/`、`usage/` 与 `mcp_http` **严禁直接引用 `tauri::AppHandle` 或向 WebView 回调执行副作用**。纯桌面 UI 控制动作（切 tab、开设置面板等）隔离为 `desktop_ui` 类别，headless 下不暴露。
- **三条调用通道，同一套 Rust 核心与单源契约**：
  - **CLI（P0 主通道）**：独立轻量控制台二进制 `taomni-cli`（与主 GUI 二进制分离，彻底解决 `src-tauri/src/main.rs` 在 Windows Release 下 `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` 导致的 stdout/管道失效），经本地安全 IPC（Unix Domain Socket `0600` / Windows Named Pipe 当前用户 SID ACL）与核心通信。
  - **MCP（内置给 worker + P3 外部受限开放）**：复用 `rmcp` 协议形态，后端直调 `CapabilityRegistry`（移除现有 `dispatch_side_effect` 的前端 WebView 回调）；内部编排工具与能力工具分 Grant 授权，外部 MCP 绝不暴露编排控制工具。
  - **进程内**：直连 LLM provider 的 agent 循环在 Rust 进程内直接调用 `CapabilityRegistry` trait，不经 loopback HTTP（替代现行 `tool_runtime.rs` 的 HTTP 客户端封装）。

## 2. 契约单源与 Vendor 策略

### 2.1 单源契约（SSOT）替代双写漂移

仓库 `package.json` 不包含 `zod` 或 `effect`，也不应仅为线协议文档引入重型前端依赖。采用 **JSON Schema 单源驱动**：

- Rust 权威类型（`src-tauri/src/orchestration/contract/`）通过 `serde` + `schemars` 导出 `contracts/orchestration.v1.schema.json` 与 `contracts/capability.v1.schema.json`。
- 前端 TS 类型与契约测试由脚本从 JSON Schema 生成或校验（`pnpm check:refactor` 阶段拦截 schema 漂移），消除“前端 vendor zod + Rust 手抄 serde”的双写漂移。

### 2.2 精准最小 Vendor 目录与工程纪律

```
src/vendor/
  orca-orchestration/     # Orca 技能指南 (去品牌) + 命令面规格 + 契约黄金测试向量
    UPSTREAM.md           # 上游仓库/pin commit/文件清单/patch 清单/license
    LICENSE               # Lovecast Inc. MIT 全文
  t3-usage-fixtures/      # T3 usage 算法规格说明 + 定价/聚合/合并/限额黄金测试向量
    UPSTREAM.md
    LICENSE               # T3 Tools Inc. MIT 全文
  (P1 仅限 PTY 兜底) orca-agent-status/  # 仅给 PTY 兜底 adapter 用的 OSC/hook 解析纯逻辑
src-tauri/resources/licenses/            # 随安装包分发的归属声明汇总
```

工程纪律：

- **仓库门禁对齐**：`scripts/ui-standard-lint.mjs` 已豁免 `/vendor/`；同步更新 `scripts/source-file-size.mjs`，仅对存在 `UPSTREAM.md` 且登记在清单中的 `src/vendor/` 文件给予明确例外登记，确保 `pnpm check:refactor` 全绿且不破坏上游三方合并。
- **不把控制面逻辑放前端**：T3 `usagePricing` / `usageAggregation` / `usageMerge` / `usageLimits` / `claudeUsage` / `codexUsage` 的**语义与公式在 Rust `src-tauri/src/usage/` 重写**，并以 T3 黄金测试向量作 Rust 单元测试保证数值与边界等价。
- **严控外部依赖与品牌剥离**：pin 明确 commit，季度评估同步，安全修复单独 cherry-pick；机械变换脚本（`scripts/vendor-transform.mjs`）只做去品牌与路径映射，不引入上游商标/图标/专有 SDK。
- **Spike 前待核实项**：① 浅克隆 `stablyai/orca` pin commit，核对 `agent-catalog` 42 行中对国产 agent 的实际覆盖度与单文件行数；② 浅克隆 `pingdotgg/t3code` pin commit，核对 usage 模块的测试用例输入输出格式以抽离黄金测试集。

### 2.3 参考资产取用分工表

| 参考资产 | 吸收方式 | 落点与理由 |
|---|---|---|
| Orca 五原语语义、命令面、回执 `next`、技能指南 | 语义重写运行时 + vendor 技能文档与测试向量 | 技能文档直接服务 agent；运行时用 Rust 重写并适配协议级 adapter |
| Orca `agent-status`（OSC/hook） | P1 仅对 PTY 兜底 adapter 引入；hook 安装自写走审批 | 主力 CC/Codex/ACP 走结构化协议事件，不依赖 PTY 猜测 |
| Orca 42 agent 注册表 | 抽数据表分 Tier 1/Tier 2 本地维护，权限 flag 反转 Supervised | 控制维护成本，保证主力可用、长尾靠数据与 ACP 覆盖 |
| T3 usage 定价/聚合/合并/限额/transcript 解析 | 语义重写于 Rust + vendor 黄金测试向量 | 保障无窗口/headless 下预算熔断与限额感知正常运行 |
| T3 `delegate_task` | 作为编排原语的 MCP 单步封装（不建第二套状态机） | 与 Orca `Task/Dispatch` 共享深度、并发、scope、预算与级联取消 |
| T3 `pullRequestWatch` / Schedule / webhook 验签 | 剥 Effect 后 Rust 重写，保留判定状态机与停止阈值 | 运行在 Rust 后台调度器，无需 Node/Effect 运行时 |

明确不拿：Orca federation/peer/paired-server、terminal handle 拓扑、dock/fleet UI 投影；T3 Effect 服务层、Workflows 脚本引擎、云 relay、仓库重型脚本动作。

## 3. 编排运行时（Rust 重写）

模块落点：`src-tauri/src/orchestration/`，按单一职责拆分（每文件目标 200–500 行、上限 ≤800 行）：`contract / model / store / state_machine / scheduler / mailbox / wakeup / fencing / approval / events / ipc_server`。

### 3.1 实体与解耦的两层状态机

**Run**：持久命名空间 + coordinator 收件箱。字段：`id, objective, coordinator_identity, permission_profile, budget_policy, state(active|settled|archived), created_at, settled_at`。Run 归档后历史邮件仍可达。

**Task**（只管 DAG 调度态，不与单次 Dispatch 等待态混叠）：
字段：`id, run_id, parent_task_id?, title, spec, deps[], state(pending|ready|running|completed|failed|cancelled), active_dispatch_id?, attempt_count, retry_failure_streak, result?, progress_note?, created_by, created_at, settled_at`。
Gate 阻塞通过派生视图 `blocked_by_gate: bool` 表达（未决 gate 阻止 `pending/ready → running` 派发，决议后自动恢复可派发）。

```
pending ──deps 全 completed & 无未决 gate──▶ ready ──worker-start──▶ running
   ▲                                                                   │
   │ Dispatch 启动失败/异常丢失 (streak < 3，用户/coord 重试)           ├─ worker_done(succeeded) ─▶ completed
   └───────────────────────────────────────────────────────────────────┤
                                                                       ├─ worker_done(failed) ────▶ failed
   熔断 (启动失败 streak >= 3) ────────────────────────────────────────┤
   取消 (父级联或用户取消) ────────────────────────────────────────────┴─▶ cancelled
```

- `spec` 必填且自包含（目标/约束/可编辑范围/验证标准/交付物）；brief 视图截断 160 字；`progress_note` 上限 500 字，不触发唤醒。
- 依赖只看 `completed` 解锁；“做完但审查不通过”是 `completed`（问题写 body，由 coordinator 建新修订 Task 或 follow-up）。

**Dispatch**（Task 的一次执行尝试，是 `worker_done`、权限与围栏的权威实体）：
字段：`id, task_id, run_id, attempt_seq, agent_id, adapter_kind(protocol|pty), model?, effort?, environment_id, worktree_ref?, session_ref?, state(starting|ready|running|awaiting_input|awaiting_approval|settled|failed|abandoned|lost), stop_reason?, fenced_at?, retry_of?, depth, scope_grant_id, started_at, settled_at, outcome?, evidence`。

核心迁移与不变量：
- **显式回迁**：`running ↔ awaiting_input`（`ask` 发起与回复唤醒）、`running ↔ awaiting_approval`（审批挂起与决议完成）；仅 `starting/ready/running/awaiting_input/awaiting_approval` 为非终态。
- **围栏（Fencing）**：`abandon` 在同一 SQLite 事务中置 `state = abandoned`、`fenced_at = now`，同步**立即吊销该 Dispatch 的 `TAOMNI_ORCH_TOKEN` 与 Capability `scope_grant_id`**，并标记其 worktree 为 `fenced`（禁止后续 retry 复用同一目录，强制新建 worktree 隔离未死孤儿进程写入）。任何来自 `fenced_at != None` 或已终态 Dispatch 的 `worker_done` 与工具调用一律返回 `DISPATCH_FENCED` 拒绝。
- **嵌套深度**：root coordinator=0，默认上限 4，仅用户设置可改，worker 不可自抬。
- **熔断**：同一 Task 连续启动失败 `retry_failure_streak >= 3` → `circuit_broken`，Task 转 `failed`；worker 正常运行后自报 `failed` 不计入启动失败熔断；熔断后仅人类操作可重开。
- **Liveness 分层**：
  - **协议级 adapter（CC/Codex/ACP/LLM）**：进程退出码 + 协议流事件是直接状态权威，无需靠静默猜测；仅在应用崩溃重启后把重启前处于活跃态的 Dispatch 置为 `unverifiable` 等待人工/coordinator 决策。
  - **PTY 兜底 adapter**：沿用 Orca `liveness: live|exited|unverifiable` 三分与 `stop_unknown / abandon / release / keep-open` 语义，沉默永不证明退出。

**Message & Delivery**：
字段：`id, run_id, from_identity, to_addr, subject, type, body, payload?, priority(normal|high|urgent), created_at`；投递表 `deliveries(id, message_id, recipient_dispatch_id, status[queued|delivered|acked], attempt, delivered_at, acked_at)`。
- 生命周期消息（`worker_done | heartbeat | escalation | decision_gate`）强制绑定确切 `dispatch_id`（由鉴权 token 推导，不可伪造），禁止群组地址。
- `worker_done` 恰好结算一次：必须双带 `task_id + dispatch_id`，服务端以唯一约束 `(dispatch_id)` 保证恰好一次结算；发送端预算内重放同 `--retry-request` 幂等返回原回执。
- 普通邮件不向终端乱插文本，由接收端 `check` 读取；`send` 触发运行时 `WakeupManager`。

**Decision Gate**：
`id, task_id, question, options[], status(pending|resolved|timeout), resolution, resolved_by, expires_at, timestamps`。首个决议为准，相同决议幂等成功，不同决议返回 `409 CONFLICT`。

### 3.2 调度器、非阻塞 `ask` 与唤醒机制

- **并发槽与 `ask` 防死锁**：活跃执行并发上限默认 3（上限 5，用户可调）。**当 Dispatch 进入 `awaiting_input`（`ask`）或 `awaiting_approval` 并结束当前 turn 后，立即释放活跃执行槽位**，彻底避免 3 个 worker 同时 `ask` 锁死整个调度器。
- **`ask` 非阻塞协议与超时**：
  - 协议级 adapter 中，worker 调用 `taomni-cli orchestration ask --question ...` 后记录问题、置 Dispatch 为 `awaiting_input` 并立刻返回 `{pending: true, next: "end_turn_and_wait_for_wakeup"}`；worker 结束当前 turn，不把 tool call 长时间挂死在 `--wait` 上。
  - 人类或 coordinator 回复后，运行时通过 `WakeupManager` 按 adapter 协议唤醒 worker 并注入答案（`awaiting_input → running`）。
  - `ask` 默认超时 30 分钟（可配），超时触发 `escalation` 通知用户/coordinator，不静默杀死 worker。
- **WakeupManager（按 Adapter 协议实现）**：
  - Claude Code：若长驻 `stream-json` 进程存活，向 stdin 写入结构化 user message 帧；若已休眠退出，以保存的 `session_ref` 发起 `--resume` 投递未读 mailbox 摘要。
  - Codex：通过 `app-server` 对目标 thread 发起 `turn/start` 注入收件箱消息。
  - ACP：向对应 session 发送 `session/prompt`。
  - 直连 LLM / 本地模型：Rust 进程内直接恢复对话循环。
  - PTY 兜底：检测 idle 后按 Orca 方式注入 `check` 触发指令。
- **统一 `delegate_task`**：MCP 工具 `delegate_task` 在运行时内部直接翻译为 `task-create + worker-start`（可选订阅完成事件自动唤醒父 thread），与手动编排共享同一 `Task/Dispatch` 实体、嵌套深度、Grant 衰减、并发槽、预算与父 stop 级联取消。
- **预算与限额联动**：Rust 侧实时消费 §7 Usage 引擎的 per-Run / per-Task token 与 USD 累计值及 provider 限额窗口状态；达预算上限立即暂停新派发并 escalation，限额吃紧时降速并提示用户（默认不自动换号）。

### 3.3 SQLite 持久化、幂等与崩溃恢复

独立库 `<profile-data>/orchestration.db`（SQLite WAL 模式，复用现有 `rusqlite` 基础设施）：

| 表 | 关键约束与内容 |
|---|---|
| `runs / tasks / dispatches` | 状态迁移与事件追加在同一事务提交；`dispatches` 含 `attempt_seq, fenced_at, scope_grant_id` |
| `messages / deliveries` | FIFO 投递与 `acked_at`；消费者重复拉取未 ack 消息时携带 `redelivered: true` 标记防重做副作用 |
| `gates / approvals` | 决议与审批全周期持久化（含 `preview_hash`、`answerer`、`reason`、`expires_at`） |
| `events` | 单调自增 `seq` 的 append-only 事件流，供桌面/分离窗口/mobile 断线按 `last_seq` 补齐 |
| `audit_log` | 能力调用审计（§5.3，含结构化骨架、参数哈希、预览哈希、高危行顺序 hash chain） |
| `usage_records / usage_buckets / scan_cursors` | §7 全 Rust Usage 存储 |
| `environments / worktrees / checkpoints` | 执行环境、worktree 状态（含 `fenced`）、turn checkpoint 元数据 |
| `idempotency_keys` | `(key, command, caller_id, args_sha256, status[in_flight|committed], response_json, expires_at)` |

崩溃恢复不变量：
- 主进程重启后，所有重启前非终态且无存活受管句柄的 `running` Dispatch 一律标 `unverifiable` 并产生 `escalation`，不自动重试写任务；
- `awaiting_approval` 未过期的审批自动重新装载进审批中心并推送桌面/mobile 重放；已过期的自动结案为 `expired`；
- `idempotency_keys` 中同 `key` 不同 `args_sha256` 直接返回 `409 IDEMPOTENCY_PARAM_MISMATCH`；重启残留 `in_flight` 记录按实体真实状态对账后返回明确错误或收敛结果；
- `deliveries` 中已投递未 ack 的消息重投并标 `redelivered: true`。

## 4. Worker 运行时与执行环境

### 4.1 Agent Adapter 分层与协议对齐

统一 Rust `AgentAdapter` trait：`start / resume / wake / steer / stop / abort / on_event`。

| Adapter | 类别 | 驱动与唤醒方式 | 状态与 Usage 来源 | 审批与内置工具拦截 |
|---|---|---|---|---|
| Claude Code | 协议级主力 | `stream-json` 长驻 + `--resume` 唤醒；复用现有桥 watchdog/熔断 | 协议事件流 + 升级 `parse_usage` 解析完整五通道 | `--permission-prompt-tool` 接管 `Bash/Read/Edit` + Taomni 能力工具 |
| Codex | 协议级主力 | `app-server` 协议 + `turn/start` 唤醒 | 协议事件流 + rollout JSONL 五通道 | **强制改写现有 `codex_bridge/config.rs` 默认 `approval_policy: "never"` 为 `on-request`**，接入统一审批中心 |
| ACP | 协议级长尾 | ACP v1/v2 协商 + `session/prompt` 唤醒 | ACP 事件流 | ACP 原生 permission RPC 接入统一审批中心 |
| 直连 LLM | 协议级内置 | Provider API + 进程内循环，直调 `CapabilityRegistry`（零 HTTP） | API response 五通道 | 每次工具调用直走 §5.1 流水线 |
| 本地模型 | 协议级离线 | 现有 `llama.cpp` / 本地模型服务 | 本地推理计数 | 同直连 LLM，天然满足本地数据不出境 |
| 任意 CLI | PTY 兜底 | PTY 启动 + 仅此路径用 `orca-agent-status`（OSC/hook） | PTY 解析 + transcript 扫描 | **内置工具不可拦截 → 默认仅授予低敏工作区工具，禁止直连高敏域（DB/Mail/Vault/Prod SSH）** |

**内置工具准入原则**：外部 agent 自身若带有本地 `Bash/File/Web` 工具，只有在其内置工具已纳入 Taomni 审批/拦截或 OS 级沙箱（Linux Landlock/bwrap、macOS sandbox-exec、工作区路径限制）时，才允许向该 Dispatch 授予高敏域能力工具，防止 worker 用原生 `Bash` 绕过能力底座直接读写宿主机敏感目录。

**42 Agent 注册表（P1，分层维护控负债）**：保留 42 行预配置覆盖（含 Kimi/Qwen Code/DeepSeek Harness/ZCode/CodeBuddy/Trae/MiniMax 等国产 CLI），所有预设权限 flag 默认反转为 `Supervised`，并在工程上分两层：
- **Tier 1（核心实测层，8–10 个）**：Claude Code、Codex、OpenCode、Gemini CLI 及 4–6 个主力国产 CLI，纳入 CI 协议/启动契约测试；
- **Tier 2（数据表扩展层，其余 ~32 个）**：纯声明式数据配置 + ACP/PTY 通用适配，按需验证更新，不拖垮核心发版节奏。

provider 原生 subagent 只读投影展示，审批冒泡到父 Dispatch 并标注来源子 agent。

### 4.2 Preamble 与技能文档

worker 启动时注入紧凑 preamble：身份（Run/Task/Dispatch ID）、任务 spec、核心纪律（`worker_done` 恰好一次、`ask` 后结束回合等唤醒不轮询、预算上限、不可越权）、该 Dispatch 实际获批的 Capability 工具摘要。preamble 带可识别前缀，follow-up / resume 时不重复注入。技能文档随二进制分发，`taomni-cli skills get orchestration` 按需分段加载。

### 4.3 执行环境（Environment）、Worktree 与 Turn Checkpoint

| 类型 | 阶段与说明 |
|---|---|
| 本地 worktree | P0。复用 [src-tauri/src/git/linked_worktrees.rs](file:///data-raw-ssd/code-src/person/taomni/src-tauri/src/git/linked_worktrees.rs)（`worktree list/add/lock/move/remove`）。增加极简声明式 `.taomni/worktree.json`（不引入脚本引擎）：仅支持 `setup_commands`（首次执行需审批）、`copy_ignored_files`（如 `.env`，需审批）、`shared_cache_env`（如 `CARGO_TARGET_DIR` / `PNPM_STORE_PATH`），解决多并行 worktree 磁盘爆炸与编译争用 |
| 本地共享 checkout | P0。运行中禁止自动切分支 |
| SSH 远程 | P3。复用 Taomni SSH 资产；远端需 git + agent CLI，审批与状态汇聚到本地运行时 |
| 容器/VM | 预留 trait 接口，不做托管云 VM |

**Turn Checkpoint（P1，安全与性能硬约束）**：
- 每 turn 使用**独立临时 `GIT_INDEX_FILE`** 写隐藏 Git tree + ref（`refs/taomni/checkpoints/<thread>/<turn>`），绝不锁主 `.git/index` 避免与 worker 的 `git` 命令冲突；
- 严格遵循 `.gitignore`，单文件超过 **10MB** 自动跳过并在 metadata 中记录，防止构建产物撑爆 `.git/objects`；
- 每 Thread 默认保留最近 **50 个** checkpoint，Run 归档/删除时自动裁剪隐藏 refs 并异步触发 `git gc --auto`；
- 「从此处编辑」连文件回退仅限独立 worktree 且目录未共享。

### 4.4 会话与 Portable Handoff

Thread 与 Dispatch 关联（follow-up 可复用同一 Thread）。mid-thread 换 provider/model 采用 portable handoff（P1）：预算化历史（默认 16k tokens，可配 1k–64k），保留原始请求 + 关键决策/工具摘要 + 最近消息，省略历史可按需检索。Fork 优先原生，否则 portable handoff。

## 5. 能力底座：以纵深防御为核心的 Taomni 工具体系

### 5.1 完备工具契约与修正后的 10 步流水线

每个内置与插件工具在 `CapabilityRegistry` 中必须提供完整静态声明（缺关键安全字段拒绝注册）：

```yaml
name: db.run_sql
description: …
input_schema: {…}                      # JSON Schema (运行时强校验)
output_schema: {…}                     # 结构化返回，禁止纯文本拼接
mutability: read | reversible_write | irreversible_write
sensitivity: workspace | personal | production | credential
side_effect_scope: worktree_local | host_local | remote_session | external_third_party
egress_policy: allow_cloud_llm | local_llm_only | no_llm_body   # 数据出境策略
scope_dimensions: [session, database, schema_table, workspace, path_prefix, bucket_prefix]
dry_run: supported | preview_only | unsupported
confirmation_preview_fields: [target_env, target_object, sql_or_action, estimated_impact]
approval: never | policy | always | person_only
idempotent: true | false
streaming: none | progress | output
undo: supported | snapshot | none
redaction: [password, token, …]        # 工具级补充脱敏字段（之外还有全局强制 DLP）
timeout_ms: 30000
max_concurrency: 2                     # per-Dispatch 并发上限
rate_limit: { max_calls: 30, window_secs: 60 }
output_budget: { max_bytes: 65536, max_rows: 200, pagination: capture_cursor }
```

**强制 10 步执行流水线（严格保序，消除先审后预览与黑名单滞后漏洞）**：

1. **Schema 校验**：校验 `input_schema`，拒绝未知字段与超长畸形负载。
2. **身份与 Capability Grant 校验**：按 Dispatch 的 `scope_grant_id` 校验工具白名单、资源范围（路径/DB/表/bucket/session）、`egress_policy`（若当前 worker 使用云端 LLM 而工具标 `local_llm_only`，直接拒绝）与 **跨工具外泄策略（见 §5.3）**。
3. **硬安全短路拦截（审批前）**：执行命令黑名单、`is_ai_write_disabled` 检查、文件系统 **`canonicalize` + 根目录前缀 / `O_NOFOLLOW` 检查**（彻底修复现行 `safety.rs` 不追 symlink 漏洞）、并发与频率限额检查。命中硬拒绝直接返回，不弹无意义审批卡。
4. **二维风险定级**：按 `mutability × sensitivity × side_effect_scope`（及目标会话的 `prod/dev` 环境标签）确定最终审批要求；**仅 `(read, workspace)` 组合可在默认模式下免审批**，彻底堵住“敏感读（邮件/生产库/个人笔记）免批泄露”漏洞。
5. **Dry-run / 结构化影响预览（审批前！）**：对所有写动作与高敏读，先生成 `PreviewSnapshot`（支持真 dry-run 的执行预览，如 LSP refactor diff、SQL `EXPLAIN`、文件 diff；`preview_only` 强制填充 `confirmation_preview_fields`），计算 `preview_hash`。
6. **审批判定**：需要审批时向 `ApprovalCenter` 提交带 `PreviewSnapshot` 与 `preview_hash` 的审批请求，等待桌面/mobile/IM 决议。
7. **执行前不变量复检**：审批通过后执行前，复检 Dispatch 未被 `fenced`/取消、会话未切为只读、目标对象未发生关键漂移（防 300s 等待窗口期 TOCTOU）。
8. **引擎层硬兜底执行**：
   - 数据库只读调用在引擎层**强制开启只读事务/只读连接**（PG/MySQL/Oracle `SET TRANSACTION READ ONLY`、SQLite `SQLITE_OPEN_READONLY` 等，补齐 `src-tauri/src/database/` 现行空白）；同时修复 `sql_classify.rs` 的 `PRAGMA`、副作用函数与 MySQL `#`/`/*!...*/` 注释绕过；
   - 终端/命令执行**剥离 `TAOMNI_ORCH_TOKEN` 与 MCP Bearer token 环境变量**；从 `cmd_classify.rs` 自动放行列表移除 `printenv`、`ps`，触及 worktree 外部路径的通配符降级审批；
   - 全部核心工具走纯 Rust 后端域服务，严禁走前端 WebView `dispatch_side_effect` 回调。
9. **全局强制输出 DLP 与限额**：不依赖工具自觉，统一过运行时输出管线：① 内置高置信度 secret 扫描（PEM、JWT、云厂商/GitHub/AI token、带密码 URI、常见 PII）；② **已解锁 Vault 明文指纹反向比对**（内存比对，命中直接阻断整段输出并记安全告警）；③ 截断至 `output_budget` 并返回 `capture_cursor` 供分页续读。
10. **审计落盘与结构化回执**：写入 `audit_log`（结构化骨架 + 规范化参数 SHA-256 + 脱敏预览 + `preview_hash` + 审批人 + 结果状态），返回结构化 JSON 与 `next` 提示。

### 5.2 能力目录、现状核对与明确不暴露清单

现有后端资产核对：Rust 核心约 55 个域模块、主路由表 `src-tauri/src/commands/mod.rs` 路由 **716 个** Tauri command（源码含内部/插件共 934 处 `#[tauri::command]`）、**26 种** `SessionType`（`src-tauri/src/session/models.rs`）、9+1 种数据库引擎、10 种 `ServerType`、**20 个插件**（其中 `hello-plugin`/`calculator` 为示例与计算器，6 个 `taoffice-*` 为纯前端无 host 插件，实际有 native host 的业务插件约 12 个）。

**明确禁止暴露给 Agent 的高危能力（默认不提供工具，与“敏感数据安全第一”保持一致）**：

| 不暴露/极窄化项 | 原因与替代方案 |
|---|---|
| `clipboard.read`（系统剪贴板读取） | 极易捕获用户正在复制的密码器/OTP/聊天隐私；用户需要时直接粘贴到对话即可 |
| `SocksCap` 进程流量重定向 | 无合理自主 agent 使用场景，却可劫持本机流量；保持纯人工操作 |
| `RDP / VNC` 键鼠输入注入 | 等价于完全接管远端桌面且难以 dry-run；仅在 P2+ 提供用户显式授权的单帧只读截帧诊断 |
| 本地服务器高危服务启停（`Telnet/FTP/TFTP/NFS/VNC/RDP`） | 极易在 `0.0.0.0` 暴露宿主机目录/控制权；仅开放绑定 `127.0.0.1` 的受限 HTTP dev server 与 cron |
| `vault.request_fill` 向 agent 可读终端明文代填 | 终端回显/capture/screenshot 存在明文回流侧信道；改为后端协议层句柄绑定（见下表） |
| 修改/删除 `production` 会话配置与备份恢复/删除 | 防止劫持 proxy/host 或破坏恢复点；`session.update/delete` 禁止改动标记为生产环境的会话 |

**分域能力工具清单（按风险分级与实现真相标注）**：

| 域 | 工具面（要点） | 风险、约束与现状标注 |
|---|---|---|
| 会话管理 | `session.list/get`（仅返 `vault:` 引用）、受限 `create/duplicate`（非生产）；`quick_connect` | 禁止改删生产会话配置；凭据字段永不返回明文 |
| 终端/SSH | `terminal.run`（后端 PTY captured，结构化退出码）、`read_tail`、capture 分页检索、连通性测试、端口转发（仅 `127.0.0.1` + TTL） | **现有前端回调 `run_in_terminal` 后端化**；剥离编排/MCP token 环境；生产主机写命令强制审批 |
| 文件/SFTP/FTP | `fs.list/read/write/stat/mkdir/move/delete`、`sftp.upload/download`（后端化）、传输进度流 | `canonicalize` + 路径前缀 Grant；覆盖需预览 diff；禁止 `O_NOFOLLOW` 逃逸 |
| 代码工作区 | `workspace.read/write/search`、文件树、多语言构建/测试执行器、SDK 探测 | 写限定 worktree 根目录；构建命令走分级与并发限额 |
| LSP / DAP | `lsp.diagnostics/symbols/definition/references/rename/refactor`；`dap.start/breakpoints/step/variables/evaluate` | 重构先 `dry_run` 预览 workspace edit diff；DAP `evaluate` 视为写/可执行分级 |
| Git / PR / CI | `git.status/diff/log/blame/commit/push/branch/stash/rebase/merge`、`worktree` 生命周期；`pr.create/list/read/comment/review/merge/checks/logs` | P1 先 GitHub（token 后端 Vault 代持）；`push/force-with-lease/merge` 强制审批 |
| 数据库 | `db.list_catalogs/schemas/tables/indexes/describe/ddl/stats`、`run_sql`、分页导出 | **引擎层强制只读事务兜底** + 修复 `sql_classify`；schema/table 级 Grant；生产库写 `person_only` |
| Redis / HBase | `redis.list_keys/get/set/del/exec`；`hbase.catalog/query/shell` | 子命令白名单区分读写；生产实例写 `person_only`；大结果强制分页 |
| 搜索/本地数据 | `search.local`（FTS5 多源检索）、`history.search` | 按来源单独授权；升级替代弱正则 `safe_excerpt`，统一走全局输出 DLP |
| 对象存储 | `storage.list_buckets/objects/get/put/delete`、`presign`（受限） | 凭据后端 Vault 代签；bucket/prefix 级 Grant；`presign` 仅限 GET、TTL ≤300s、`person_only` |
| 笔记/文档 | `notes.search/read/write`、`viewer.read`、`document.edit`（草稿+备份 undo）、`archive.list/extract` | 编辑走草稿备份可 undo；纯前端 `taoffice-*` 文档读取走 core `viewer` 服务，不假定有 plugin host |
| 邮件/日历/联系人 | `mail.search/read/draft/send`、文件夹、`calendar.list/create`、`contacts.search` | **P2 独立个人数据安全闸门**：文件夹/只读 Grant；`send` 强制草稿先行 + `person_only`；禁止与公网代码外发同 Dispatch 混授 |
| 浏览器 | `browser.open/navigate/snapshot(DOM)/click/type/screenshot` | **现状核实：现有 `src-tauri/src/browser/` 无 DOM 自动化能力，属 P2 独立研发项**。强制独立无登录态 `user_data_dir` 沙箱 profile + 域名白名单 + 独立安全闸门，严禁复用用户登录 Cookie |
| 截图/OCR/语音 | `capture.screenshot`（用户显式框选/指定窗口）、`ocr.recognize`、`voice.transcribe` | **P2 独立个人数据安全闸门**：`person_only`；本地 ASR/OCR 优先，默认 `egress_policy: local_llm_only` 可配 |
| 隧道/代理/本地服务 | `tunnel.list/start/stop`（TTL 自动回收）；受限 `127.0.0.1` HTTP dev server 与 cron 任务 | 禁止绑定 `0.0.0.0`；禁止启停高危本地服务；SocksCap 不暴露 |
| Vault / MFA | **无明文接口**；后端协议层代持建连（返回 opaque `session_handle`）；`mfa.request_code` 绑定单一目标一次性消费 | `person_only`；严禁向 agent 可读终端流代填密码；若极端场景需代填，必检 PTY `ECHO=OFF` 且冻结该会话输出读取 |
| 通知/剪贴板写/备份/本地 LLM | `notify.send`（频率限额）、`clipboard.write_text`（低风险，无读接口）、`backup.status/trigger`（无恢复/删）、`llm.chat`（本地模型） | 备份触发需审批；本地模型下载校验来源与哈希 |
| 插件系统 | `plugin.list/invoke`、`install/enable/disable` | 安装/启用 `person_only`；仅带 host 插件走 host 通道；风险由 Core 按权限封顶（§5.4） |
| WSL / 串口 / nettools | `wsl.list`；`src-tauri/src/serial` 与 `nettools` 当前为空桩，后端落地后再接入 | — |

### 5.3 结构化 Scope Grant、防泄漏与审计追溯

- **Capability Grant 模型（替代单一 session 绑定）**：
  每个 Dispatch 签发一组结构化 Grant：
  `{ grant_id, dispatch_id, domain, actions[], resource_selector(workspace_root | path_prefix | session_ids | db.schema.table | bucket_prefix | mail_folder), access_mode(ro|rw), max_sensitivity, egress_allowed, expires_at }`。
  - **严格单调衰减**：子 worker / `delegate_task` 签发 Grant 时，运行时强制执行静态求交 `child_grant = requested ∩ parent_grant ∩ policy_ceiling`（路径前缀包含、资源集合子集、权限模式 `ro ⊆ rw`、敏感度上限不增）。
  - **Lethal Trifecta（跨工具外泄）防线**：同一 Dispatch 默认禁止同时持有「高敏数据读取（`sensitivity >= personal/production`）」与「外部通信写动作（`git.push`、`pr.comment`、`mail.send`、未受限外网终端）」。确需跨界任务必须由 coordinator 拆分为两个隔离 Dispatch（高敏只读分析产出脱敏摘要 → 人工核验后交给写/发布 Dispatch），或由用户显式解锁且每步 `person_only`。
  - **Token 防子进程窃取**：本地 IPC 优先校验对端 UID/PID；MCP Bearer token 通过 `0600` 临时凭据文件传递且仅绑定特定 Dispatch；`terminal.run` / 构建执行器启动子进程前显式清除 `TAOMNI_ORCH_TOKEN` 与 MCP token 环境变量；Dispatch 结算或 `abandon` 时立即吊销。
  - **外部 MCP 接入（P3）**：分 `Read only` / `Supervised` 两档为主（取消默认全局 `Full access`，仅允许绑定单可抛弃 worktree 的限时授权）；token 有效期上限 **7 天**，强制显式绑定 resource selector，支持一键吊销，绝不暴露内部编排控制工具。
- **审计日志（双层结构兼顾追溯与隐私）**：
  - 记录：`audit_id, run_id, task_id, dispatch_id, caller_type, tool_name, mutability, sensitivity, args_skeleton_json, args_canonical_sha256, preview_hash, approval_id, answerer, decision, dlp_hits, result_status, duration_ms, prev_row_hash(高危链), created_at`。
  - **不存原始敏感载荷**（如完整邮件正文、全量 SQL 行、文件内容），通过 `args_skeleton + args_sha256 + preview_hash` 实现“证明审批与执行一致且可追溯”而不把 `orchestration.db` 变成明文隐私黑洞。
  - 默认保留 90 天自动清理、支持按 Run 一键擦除；备份时随主数据加密保护，默认排除未加密导出。

### 5.4 插件工具扩展（安全封顶与 Schema 演进）

- **Schema 兼容演进**：[module.schema.json](file:///data-raw-ssd/code-src/person/taomni/src-tauri/crates/taomni-plugin-api/schema/module.schema.json) 设了 `additionalProperties: false`。新增可选字段 `agentTools`（声明工具名、schema、建议风险与所需 host command），同步更新 `taomni-plugin-api` 与签名校验，并通过 `minCoreVersion` 门控（不触发不必要的 `coreApiVersion` 破坏性升级）。
- **Core 风险封顶（不盲信插件自报）**：Core 根据插件已授予的 `permissions[]` 与签名来源对插件工具强制提级——若插件持有 `network`、`fs:write`、`vault`、`process` 权限或非官方内置签名，即便其自报 `mutability: read`，运行时也按需审批策略执行，不可自动免批。
- **区分有 Host 与纯前端插件**：只有声明 `entry.host` 的插件通过现有 plugin host IPC 暴露工具（如 `mail`、`mfa`、`screenshot`、`servers`、`ai-voice-local`、`taoffice-excel/video`）；纯前端 `taoffice-*` 渲染器不经 plugin host，由 core `viewer` 层统一提供只读解析能力。

## 6. 权限与审批

四档 permission mode（per-Dispatch，coordinator 设定但受用户/策略上限封顶）：

| 模式 | 语义 |
|---|---|
| Supervised（默认，边界感知） | 所有写操作、命令执行、高敏读均审批；隔离 worktree 内支持用户一键切换「本次 Task 自动接受 worktree 内文件编辑」以消除审批疲劳 |
| Auto-accept worktree edits | 仅限隔离 worktree 根目录内的文件编辑与白名单本地测试命令免审批；越出 worktree、远端 SSH/DB、网络外联、git push/PR、高敏读仍严格审批 |
| Auto | 二维风险分级 + 引擎兜底放行常规低/中危动作；`irreversible_write`、`production/credential` 敏感域、`external_third_party` 仍强制审批 |
| Full access | 仅限可抛弃 worktree + 明确人工开启 + 限时自动回落 + 全量审计，且仍受黑名单、Vault DLP 与 `person_only` 约束 |

**细化 `allow-for-session`（修复现行按工具名一票放行隐患）**：
- 废弃现行 `mcp_http/permissions.rs` 中 `session_approved.insert(tool_name)` 的粗粒度做法；
- 改为**带范围规则的模式授权**：`(tool_name, resource_prefix_or_id, command_prefix_or_sql_pattern, max_uses_or_ttl)`（例如仅放行 `terminal.run` 在当前 worktree 内执行 `pnpm test*`，绝不放行任意 `Bash`）；
- **硬性禁止** `irreversible_write`、`high_risk` 与 `person_only` 工具提供 `allow-for-session` 选项。

审批实体与通道：
- 实体：`approvalId, state(open|answered|expired), dispatch{runId,taskId,dispatchId,agentId}, preview{title,tool,targetEnv,targetObject,summary,diffOrExplain,previewHash}, allowedActions[allow|deny], allowPattern?, personOnly, expiresAt, outcome{by,decision,patternRule,reason}`。
- **脱离 `windowLabel` 强绑定**：由 Rust `ApprovalCenter` 统一托管（替代仅支持 `Cc/Acp` 且绑死单窗口的 `PendingApprovals`），同步投递到桌面全局审批收件箱、Thread 所属窗口、Mobile confirmation 与 IM；先答者胜，多端实时消卡；窗口关闭或重载按事件 `seq` 完整重放。
- **人机边界**：默认仅人类可 `allow`；coordinator 可 `deny` 并附修改理由；开启「coordinator 可批」后仍不可批 `person_only`；**`person_only` 审批拒绝任何 CLI/MCP 通道批准，只接受已认证桌面/mobile 人类操作**。超时默认 300s 拒绝并通知 worker。

## 7. Usage 子系统（全 Rust 控制面 + T3 黄金用例）

### 7.1 分层架构（彻底消除前端倒挂）

```
数据源层 (本地目录 / SSH 远端 / 实时 Adapter 事件)
        │  逐 provider opt-in 授权
        ▼
Rust Usage 引擎 (src-tauri/src/usage/ — 无窗口/headless 全量可用)
  ├── 增量扫描器 (parse_pos + 64B guard + device/inode 指纹 + 并发 4)
  ├── Transcript 解析器 (Claude JSONL / Codex rollout JSONL 差分状态机)
  ├── LiteLLM 定价引擎 (Settings 代理拉取，24h TTL，本地缓存，fresh/cached/unavailable)
  ├── 五通道聚合与多机去重合并 (对齐 T3 usagePricing/Aggregation/Merge 黄金测试)
  ├── 限额窗口与 pace 计算 (对齐 T3 usageLimits 黄金测试 + 逐 provider 配额探测)
  └── 实时记账 & 预算熔断回调 ──▶ 直接驱动 §3.2 调度器暂停/降速
        │
        ▼ (Tauri IPC / Mobile 事件流，只传聚合投影)
前端 Usage 页 / Thread 成本条 / 限额警告
```

### 7.2 数据模型与数据源

- `UsageRecord`：provider、timestampMs、model、rateModel、sessionId、五通道 totals（`uncachedInput / cachedInput / cacheCreation / output / reasoning`，reasoning 为 output 子集不重复计）、`cacheCreation1h`、`reportedCostUsd`、speed 档、`dedupeKey`，以及 Taomni 关联字段 `runId / taskId / dispatchId / agentId / environmentId`。
- **升级现有桥接解析**：改造 `src-tauri/src/agent/cc_bridge/protocol.rs`（当前仅解析 `input_tokens/output_tokens/total_cost_usd`）与 `codex_bridge/protocol.rs`，实时提取完整五通道 token，实现运行时实时记账与历史扫描无缝对齐。
- 定价缺失回退沿用 T3 语义（cache write 缺失→input 价；cache read 未公布→节省额未知；无价模型记 `unpriced` 不硬估，支持用户 per-model 覆盖）。
- 首批数据源：Claude（`~/.claude/projects/**/*.jsonl`，`messageId:requestId` 去重取最大、advisor 子调用独立记、跳过 synthetic）与 Codex（`~/.codex/sessions/` rollout JSONL 差分 + model 前向携带 + fork burst 抑制）；均须逐 provider 显式 opt-in 授权；默认保留 92 天。

### 7.3 编排记账与预算熔断

实时 adapter 事件与历史扫描汇入同一 Rust 聚合管线（按 `sessionId` 回填 `taskId`）；per-Run / per-Task 成本实时累加并直接向 Rust 调度器发出预算超限事件（无需前端打开）；80% 限额告警、重置倒计时与最紧限额优先排序推送桌面与 mobile。

## 8. 前端形态

遵循 `docs-feature/ui-standard/`，复用 `src/components/ui/` 与主题 token，所有新界面登记规则 ID 与偏差；前端只做薄状态投影，按单调事件 `seq` 断线补齐。

- **Fleet Feed（P0 主入口，替代四列看板）**：
  - `Needs You / Working / Done / Blocked` 状态流 + 侧边栏状态字形（spinner=working、琥珀问号=等你、翠绿点=done、红点=blocked/failed、灰点=idle），支持按 Project/Workspace/Run/PR 过滤；
  - **`Needs You` 上下文增强**：支持按 `Run` 分组折叠，卡片内联显示「父 Task 目标 + 当前阻塞的下游 Task 数 + 快捷审批/直达 diff」，避免平铺卡片丢失编排拓扑上下文。
- **Thread 视图**：对话 + 工具调用时间线（含脱敏/DLP 标记与预览摘要）+ 审批卡内嵌 + 五通道用量与成本条 + worktree/diff 入口；原生 subagent 只读投影。
- **Diff 标注回流（P0）**：
  - 对 start-from ref 的 diff 支持单行/多行锚定评论，批量打包回发 agent 修订；
  - **评论锚定与四态核验**：每条评论绑定 `(base_sha, head_sha, path, hunk_context_hash, line_range)`，生命周期含 `open / sent_to_agent / outdated / resolved`，修订后自动按 hunk 文本重锚或标 `outdated` 并保留修订前后对照核验；turn diff 排除 merge 带入无关文件；文件 viewed 标记。
- **审批收件箱**：跨 Run 待审批队列，醒目标注 `targetEnv(prod/dev)`、二维风险、dry-run 预览与 `personOnly` 标识；支持模式化 `allow-for-session` 规则查看与一键回收。
- **Run 视图 / Usage 页 / 设置**：Task DAG 依赖与 gate 状态、mailbox 与审计回放；多维用量与限额窗口；permission mode 默认值、并发上限、嵌套深度、预算上限、provider/工具白名单、usage 目录 opt-in、vendor 同步状态。

## 9. 独立 CLI、本地安全 IPC 与技能文档

### 9.1 独立控制台二进制与跨平台通信

- **独立二进制 `taomni-cli`**：作为独立 Cargo bin 目标编译并随安装包分发（Windows 为 console subsystem `taomni-cli.exe`，彻底避免与主 GUI `windows_subsystem = "windows"` 冲突，确保 agent 子进程可稳定捕获 `--json` stdout 与准确退出码）。
- **本地安全 IPC**：
  - Unix：`<profile-runtime>/orchestration.sock`（权限 `0600`）；
  - Windows：`\\.\pipe\taomni-orchestration-<profile-hash>`（仅当前用户 SID ACL）；
  - 通过 `<profile-runtime>/runtime.json` 发现活跃实例（兼容多 profile 与 `--headless`），运行时未启动时输出结构化恢复指引。

### 9.2 角色 Token 权限隔离（严防 Worker 越权自批）

运行时启动 worker/coordinator 时通过 `TAOMNI_ORCH_TOKEN` 注入角色绑定短时凭证，服务端强制从 token 解析调用者身份（拒绝参数自报 `from`）：

| 角色 Token | 允许命令 | 明确禁止 |
|---|---|---|
| `worker:<dispatch_id>` | `check / inbox / reply / ask / send(普通或自身 worker_done/heartbeat) / task-list / task-update(仅自身 progress_note) / skills get` | **`approve / deny / gate-resolve / worker-abandon / worker-release / run-create / reset`**；禁止伪造其他 `dispatch_id` |
| `coordinator:<run_id>` | 上述 + `run-show / task-create / worker-start / worker-list / worker-show / worker-read / worker-stop / worker-abandon / worker-release / worker-keep-open / dispatch / gate-create / deny(审批)` + （仅用户开启授权时）`approve(非 personOnly)` | **`approve(personOnly)`**；禁止跨 Run 越权 |
| `human`（本地交互终端） | 全部观测与编排管理命令 + `usage` + `approve(非 personOnly)` | **`approve(personOnly)` 默认仅允许已认证桌面/mobile UI 确认**，防恶意本地脚本复用终端批准高危操作 |

全局 `--json`、`--full`（默认 agent 友好精简视图）、mutation 必填/支持 `--retry-request`；多行文本强制 `--body-file/--spec-file`；协议版本 `taomni.orchestration.contract.v1` + capability 协商。

## 10. 自动化

- **Scheduled tasks（P2）**：单 prompt 定时/webhook 触发（复用现有 cron 引擎与 Rust 编排派发），支持新 thread/续聊/每跑新 session；webhook 本地优先，带签名校验、重放去重，payload 严格标记为不可信数据而非系统指令。
- **PR watch / babysit（P2）**：每 2 分钟轮询 watched PR，针对 check 失败/通过、review 评论、冲突、merge queue 变更、merge/close 唤醒父 thread（子 agent 禁止 watch）；沿用 T3 停止阈值（连续 10 次纯评论唤醒、8 次读失败）。判定逻辑以 Rust 实现，参考 T3 `pullRequestWatch` 语义。
- **Workflows 脚本引擎：不做。**
- **Bots/IM 入口（P3）**：飞书/Slack/Telegram 等复用 `mobile/im_adapter` 长连接形态，先校验 Who-can-ask 白名单，默认 Supervised。

## 11. Mobile 与远程

复用现有 `src-tauri/src/mobile/`（opt-in 监听、配对 auth、PTY broker、confirmation、IM adapter、headless）：
- 因为核心运行时与审批中心已彻底脱离 `AppHandle`，**桌面与 `--headless` 下的全部编排任务状态、审批（含 `personOnly`）、`ask` 回答、worker 启停与用量投影天然对手机可用**；
- 手机可建 workspace、克隆/新建项目、commit、Hand over 交接（含草稿与离线队列同步，P1）；
- 配对码短时过期换持久可撤销 device token，明确提示配对设备具有操作权限；LAN/Tailscale 直连优先，公网自建 relay 后置；SSH environment（P3）的远端审批经本地运行时汇聚。

## 12. 放弃、保留与前置改造清单

**放弃（删除或停止演进）**：
- 原生 ReAct 循环、JSON-in-text 工具解析与旧 9 工具注册表（保留 dry-run 接口概念融入 §5.1）。
- Tao Home `ActionKinds` 五种动作与独立授权语义（`Ask/Do/Research` 界面形态可并入 coordinator thread 类型）。
- 手动 handoff / bring-back 摘录、`agentsStore` 假编排与 `AgentsPlatformView` 占位、内置 workflow 步进清单。

**保留但必须前置改造的既有资产（诚实登记改造成本）**：

| 现有资产 | 现状问题（代码核实） | 改造动作 |
|---|---|---|
| `cc_bridge` / `codex_bridge` / `acp_bridge` | 15 个文件耦合 `tauri::AppHandle`；`codex_bridge/config.rs` 默认 `approval_policy: "never"`；`cc_bridge/protocol.rs` 仅解析 2 通道 token | 抽离 `RuntimeHost` 解耦 `AppHandle`；修正 Codex 默认审批策略；升级五通道 usage 解析 |
| `mcp_http` 四组工具与 `TokenScope` | `handler.rs`/`tools.rs` 中 7 个工具走前端 WebView 回调；`TokenScope` 仅绑单 session + 单 Flavor | 终端/SFTP 工具后端化；升级为结构化 `CapabilityGrant` 列表 |
| `tool_runtime.rs` | 实际通过 `StreamableHttpClientTransport` 走本地 HTTP，非进程内直调 | 重写为 Rust 进程内直调 `CapabilityRegistry` trait |
| `windowing/pending_approvals.rs` | 仅支持 `Cc`/`Acp` 且强绑定桌面 `windowLabel`；`allow-for-session` 按工具名一票放行 | 重建无窗口 `ApprovalCenter`；细化为模式级 `allow-for-session` |
| `sql_classify.rs` / `cmd_classify.rs` / `safety.rs` / `shell_safety.rs` | `sql_classify` 放行 `PRAGMA`/副作用 `SELECT`/MySQL 注释；`safety.rs` 不追 symlink；`cmd_classify` 放行 `printenv`/`ps`；DB 层无只读事务 | 补齐 DB 引擎级只读事务、`canonicalize` 路径校验与全局输出 DLP，分类器退居前置提示 |
| `git/linked_worktrees.rs` / 域服务 / `plugin host` / `mobile` / FTS5 | 后端能力完备（`browser/` 除外，无 DOM 自动化） | 直接复用后端服务；升级 `safe_excerpt` 为全局 DLP；`browser/` 自动化单列研发 |

## 13. 工程约束

- Rust 新文件目标 200–500 行、上限 ≤800 行；`orchestration/`、`capability/`、`usage/` 按单一职责拆分，具备明确取消（`CancellationToken`）与清理生命周期。
- `src/vendor/` 仅放零运行时依赖的文档/测试向量/PTY 解析小件，在 `scripts/source-file-size.mjs` 与 `scripts/ui-standard-lint.mjs` 显式登记豁免并维护 `UPSTREAM.md`；不引入 `zod`/`effect`/Electron。
- 模块边界：核心编排、能力注册表与 usage 在 core；插件工具扩展经 `taomni-plugin-api` 与 `module.schema.json` 可选字段 + `minCoreVersion` 演进，插件不依赖 core crate 或其他插件。
- 提交前必须通过 `pnpm check:refactor`（含 JSON Schema 契约一致性检查）+ `cargo fmt -- --check` + Vitest + Rust 单元/集成测试；用户可见工作流同步 `qa-ui-auto` 用例（TC 编号、policy、dependencies、feature-list）与 UI 标准映射。
- 网络：LiteLLM 定价拉取、限额探测、webhook、PR 轮询全部走 Settings 代理解析，代理失败不静默直连回退。

## 14. 分期实施与前置 Spike（严格对齐附录 C）

### 14.0 前置 Spike（进入 P0 开发前必过闸门，5–7 工作日）

目标：在投入大规模开发前，先实证整套架构风险最高的 4 个耦合点。

- **范围**：无窗口 `RuntimeHost` 最小原型 + `cc_bridge` 去 `AppHandle` 改造 + 独立 `taomni-cli`（含 Windows Release 验证）与 UDS/Named Pipe 角色 Token IPC + 非阻塞 `ask`/resume 唤醒 + 单域样板（SQLite/PG 引擎级只读事务兜底 + 后端化 `terminal.run` + 全局输出 DLP）。
- **通过标准（全过才启动 P0）**：
  1. 无桌面 WebView 的 headless 进程下，2 个并行 Claude Code worker 在独立 worktree 内完成任务：其一触发 `ask` 释放并发槽并被回答唤醒，其二触发写操作经带预览审批后执行，`worker_done` 恰好一次结算；
  2. Windows Release 构建下子进程调用 `taomni-cli orchestration check --json` 稳定返回完整 JSON 与正确退出码；
  3. 安全对抗用例 100% 拦截：worker 自调 `approve`/伪造 `dispatch_id` 被拒；`abandon` 后迟到 `worker_done` 与工具调用被 fence 拒；`PRAGMA`/副作用 `SELECT`/symlink 读 `~/.ssh` 被引擎只读与 `canonicalize` 拒；输出混入 Vault 测试密钥被全局 DLP 阻断；
  4. 进程 `kill -9` 重启后，活跃 Dispatch 正确标 `unverifiable`、待审批项可重放且 `--retry-request` 重放幂等。

### 14.1 P0：无窗口编排核心 + 状态收件箱 + Diff 回流 + 用量基础版

分两段递进，范围与附录 C 完全对齐：

- **P0a（核心地基与单主力闭环）**：
  - 落地 `RuntimeHost` 解耦、JSON Schema 单源契约与最小 vendor（Orca 技能文档/测试向量、T3 usage 黄金向量）；
  - Rust 编排运行时（Run/Task/Dispatch/Message/Gate/Approval、围栏、幂等重放、SQLite 持久化、崩溃恢复）、独立 `taomni-cli` 与角色 Token IPC；
  - Claude Code adapter（非阻塞 `ask`/resume 唤醒、升级五通道 usage 解析）、本地 worktree（复用 `linked_worktrees.rs` + 极简 `.taomni/worktree.json` setup/cache）；
  - Rust 侧 Usage 基础版（Claude 实时+扫描 + LiteLLM 定价 + 黄金测试通过）与桌面统一审批中心（默认边界感知 Supervised、`person_only`、模式化 `allow-for-session`）。
- **P0b（双主力 + P0 完整体验闭环）**：
  - 接入 Codex adapter（修正 `approval_policy` 默认受控审批 + 五通道 usage）；
  - Fleet Feed 状态收件箱（`Needs You / Working / Done / Blocked`，按 Run 分组 + 下游阻塞数）；
  - Diff 标注回流（行/多行锚定评论、批量回发、`open/sent/outdated/resolved` 四态核验）；
  - Usage 页基础版（Claude + Codex 五通道 token 与等价成本）。
- **P0 验收（含故障注入与安全对抗）**：
  - coordinator 拆 3 个并行 Task 到独立 worktree，worker 经非阻塞 `ask` 释放槽位并被唤醒、经带预览审批执行命令、`worker_done` 恰好一次回传；Diff 批注回发完成第二轮核验；Usage 页展示双 provider 五通道成本；
  - 故障注入：worker `kill -9`、审批等待中关窗重载、主进程强杀重启、同 `--retry-request` 重放与参数冲突均符合 §3.3 恢复不变量；worker 越权调 `approve` 100% 拦截。

### 14.2 P1：能力底座第一批 + PR/CI + 手机监督与干活 + 多模型/Handoff/Checkpoint

- **能力底座第一批（安全内核先行）**：落地完备 `CapabilityRegistry`、10 步流水线、二维风险矩阵、结构化 `CapabilityGrant`、全局强制输出 DLP 与双层审计日志；上线低/中风险高价值域：**后端化终端/SSH、文件/SFTP、工作区/LSP/Git、引擎级只读优先的 DB/Redis、脱敏 FTS5 搜索、通知/剪贴板写**。
- **PR/CI 闭环与多模型竞速**：一键 commit/push/PR（GitHub，token 走 Vault 后端代持）与多模型 worktree fan-out 对比。
- **扩展生态与长会话能力**：ACP adapter + PTY 兜底（仅 PTY 路径引入 `orca-agent-status`）；42 agent 注册表（Tier 1 实测 8–10 + Tier 2 数据表，全员默认 Supervised）；portable handoff；turn checkpoint（独立索引 + 10MB/50 turn 限额）；provider 原生 subagent 只读投影与审批冒泡。
- **手机监督与干活**：mobile 接入统一 `RuntimeHost` 事件流与审批（含 `person_only`）、`ask` 回复、用量查看、建 workspace/克隆项目/commit/Hand over 与离线队列同步。
- **P1 验收**：worker 跨“生产库只读查询（引擎 RO 兜底）→ 改代码 → 跑测试 → 开 PR”全程受控、有预览审批与审计回放；Lethal Trifecta 默认隔离策略可阻断高敏读与外发写混用；手机可完成审批与工作区操作。

### 14.3 P2：自动化 + 能力底座分波补全（逐域安全闸门）

- **自动化与成本治理**：Scheduled tasks（定时/webhook，payload 仅作数据）、PR babysit（Rust 实现 T3 判定语义）；完整限额窗口与 pace/告警、Rust 侧 per-Run/per-Task USD 预算熔断；`delegate_task` MCP 封装。
- **能力底座分波补全（拒绝高危域打包裸奔）**：
  - **第一波（中低风险）**：对象存储（bucket/prefix Grant、受限 GET presign）、文档/笔记/viewer 读取与草稿编辑、受限 `127.0.0.1` HTTP dev server 与 cron、本地 LLM/ASR；
  - **第二波（独立个人数据安全闸门，逐域单独评审通过后上线）**：邮件/日历（文件夹 Grant + 草稿先行 + `person_only` 发送）、独立研发的**无登录态沙箱 profile 浏览器**（域名白名单）、显式授权截图/OCR、带 host 的插件工具扩展（`module.schema.json` 可选字段 + Core 权限封顶）。明确不暴露 §5.2 禁用清单。
- **P2 验收**：定时任务与 PR babysit 无人值守闭环；关窗/headless 下预算熔断与限额降速真实触发；每个个人数据域通过独立 prompt injection 对抗验收。

### 14.4 P3：SSH 远程 Environment + Bots/IM + 外部 MCP

- SSH 远程 environment 联邦 worker（远端 worktree + 本地审批/审计汇聚）、Bots/IM 入口分期（白名单 + 默认 Supervised）、外部 MCP 分级授权（`Read only`/`Supervised`，≤7 天 token + 显式 resource selector + 禁止暴露编排工具）。
- **P3 验收**：手机审批 SSH 远端 worker 高危操作；外部 MCP 客户端在显式授权 scope 内运行且越权访问/超时 token 100% 被拒。

## 15. 风险与开放问题

- **上游 churn 与单源契约维护**：黄金测试向量 pin commit 季度评估，Rust JSON Schema 变更由 CI 自动校对前端与 CLI，防止契约漂移。
- **外部 Agent 原生工具隔离深度**：CC 与 Codex 走协议拦截相对成熟，ACP/长尾 CLI 的 OS 级沙箱（Linux Landlock/bwrap、macOS sandbox-exec、Windows受限令牌）在多平台的一致性需在 P1 重点实测。
- **个人数据域的跨工具外泄平衡**：默认隔离“高敏读 + 外发写”能有效防 prompt injection 外泄，但也可能增加合法跨界任务（如“读邮件再回复”）的步骤摩擦，需在 P2 结合人工确认体验微调拆步交互。
- **浏览器沙箱自动化工作量**：现有 `browser/` 无 DOM 自动化层，P2 需在独立评审中决定自研轻量 CDP/WebView bridge 还是复用受控无头内核，并严守独立 profile 隔离底线。
- **多 worktree 构建资源争用**：`.taomni/worktree.json` 的共享缓存策略对 Rust/Java/Node 项目的实测锁竞争（如 Cargo target 锁）需在 P0a 实测调优。

## 附录 A：契约版本与兼容

- 编排契约 `taomni.orchestration.contract.v1`（由 Rust 权威类型导出 JSON Schema 作为 SSOT），capability 字符串协商；`taomni-cli`、核心运行时与技能文档同版本发布。
- usage 契约与多 environment 合并带版本检查，防止新旧版本字段混杂。
- 退役命令/方法返回结构化恢复指引，回执普遍带 `next`。

## 附录 B：归属声明

- Orca 编排技能指南与测试向量：MIT License，Copyright (c) 2026 Lovecast Inc.，位于 `src/vendor/orca-orchestration/`，品牌已替换。
- T3 Code usage 算法规格与黄金测试向量：MIT License，Copyright (c) 2026 T3 Tools Inc.，位于 `src/vendor/t3-usage-fixtures/`，品牌已替换。
- 后续 vendor 对象（如 PTY 兜底用 `orca-agent-status`）在各自 `UPSTREAM.md`、`scripts/source-file-size.mjs` 例外表与 `src-tauri/resources/licenses/` 中登记。

## 附录 C：需求定稿（2026-12-24，与 §14 严格对齐）

| # | 需求 | 决定 |
|---|---|---|
| 1 | 带自己的 agent 订阅（主流 CLI + ACP 长尾），不转售 token | 做，P0 |
| 2 | 状态收件箱（working/等你/done/blocked），不做四列看板 | 做，P0 |
| 3 | per-task worktree 隔离 + 多模型竞速 | 做，P0（竞速 P1） |
| 4 | lead agent 拆活委派，结构化回传，子权限不超父级 | 做，P0 |
| 5 | diff 标注回流 + PR 闭环 | 做，P0 diff 回流，P1 PR/CI |
| 6 | 审批分级，默认 Supervised、person-only、手机/IM 可批 | 做，P0（mobile 通道 P1 汇合） |
| 7 | 手机/远程监督与干活 | 做，P1 |
| 8 | 自动化触发（定时/webhook/PR babysit），本地/SSH 自带云执行 | 做，P2 |
| 9 | 用量可见 + 预算熔断 | 做，P0 基础版，P2 完整限额/熔断 |
| 10 | 能力底座：全域能力工具化（安全边界/禁用域/审批/审计随行） | 做，分批 P1 起 |
| 11 | agent 驱动平台的接口 | 独立 CLI 薄壳 P0，MCP 入口后补 |
| 12 | SSH 远程 environment | 做，P3 |
| 13 | 托管云 VM 机队 | 不做 |
| 14 | 转售 token / 自有模型 | 不做 |
| 15 | 团队 SaaS 治理（SSO/RBAC/审计门户） | 推迟，先本地版 |
| 16 | 组织架构图/董事会治理 | 不做 |
| 17 | 蜂群共识/自学习记忆 | 不做 |
| 18 | Bots/IM 派活入口 | 推迟 P3 |

T3 Code / Orca 功能清单集成决定：两家共有功能 A1–A18 全部纳入（期次见 §14）；T3 独有中纳入 B1 portable handoff、B2 turn checkpoint（加独立索引与体量上限）、B4 PR babysit（P2）、B7 外部 MCP（P3，收紧为 ≤7 天与显式 resource scope）、B12 原生 subagent 投影，不纳入 B3 Workflows 脚本引擎、B6 云 relay、B9 Live Activity、B10 重型仓库 actions 引擎（仅保留极简声明式 `.taomni/worktree.json` setup/cache）、B11 多 host 扩展（P1 先 GitHub）；Orca 独有中纳入 C1 五原语契约（适配协议级与 PTY 兜底分层）、C2 42 agent 注册表（Tier 1/Tier 2 分层维护）、C4 手机干活、C10 群组地址、C11 嵌套深度、C12 进度 note，不纳入 C5 stacked PR/auto-merge、C6 账号轮换续跑、C7 Cloud VM recipe、C9 GitHub Projects 任务源，C3 Bots 推迟 P3，C8 浏览器预览由独立沙箱 profile 浏览器研发项承接（P2 安全闸门后上线）。
