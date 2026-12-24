# Taomni Agent 平台详细设计

> 状态：设计稿 v1.0（2026-12-24）
> 基线：Taomni main `47c1510e6`，core 0.6.11
> 原则：**vendor 契约与解析器，重写运行时。**

## 0. 定位与原则

Taomni Agent 平台把 Taomni 从「带 AI 助手的远程工作台」升级为「多 agent 编排平台」：一个 coordinator agent（或用户本人）拆分任务，多个 worker agent（Claude Code、Codex、ACP agent、直连 LLM 等）在隔离环境中并行执行，通过结构化契约汇报、提问、等待审批；所有 worker 都能调用 Taomni 的全部功能性能力（SSH/终端、SFTP、数据库、邮件、浏览器、代码工作区、LSP/DAP、Git、远程桌面、隧道、本地服务器、截图、文档、插件等）作为工具底座，能力边界远超纯 coding 场景。

设计原则：

1. **vendor 契约与解析器，重写运行时。** 编排契约（类型、状态机语义、CLI 命令面、技能文档）与纯逻辑解析器（usage 聚合/定价、agent 状态检测）从上游 MIT 项目 vendor 进来并保持可同步；编排运行时（调度、mailbox、状态机执行、审批、审计）在 Rust 侧全新实现，不引入上游的 Electron/Node/Effect 运行时。
2. **两个起点先行。** Orca 编排契约三件套（补编排地基）与 T3 usage 子集（S 级工作量、立刻见效）是第一批 vendor 对象，其余解析器（agent 状态检测、rate-limits providers、PR watch 判定）按同一模式后续引入。
3. **无历史包袱。** Taomni 现有 agent 相关实现不作为约束：原生 ReAct 循环、Tao Home 的 ActionKinds 授权语义、手动 handoff、假编排 store 均可放弃或删除。保留的是能力资产本身（域服务、桥接进程管理、风险分级器、审批投递通道、MCP 工具面形态），它们以新契约重新包装。
4. **能力底座一等公民。** Taomni 的每个功能域都要以带 schema、风险分级、dry-run、审批、审计、scope 的工具形态暴露给 agent；工具注册表是运行时的一等组件，不是某个桥的附属品。
5. **安全默认保守。** 权限默认 Supervised；凭据永不以明文进入 agent 上下文，只提供代填/代签式受限动作；敏感数据安全优先于可达性。worker 权限永不超过其 coordinator。
6. **契约先于实现。** 所有跨进程接口（CLI↔运行时、worker↔运行时、前端↔运行时）先定 schema 与版本协商，再实现；回执普遍带 `next` 动作，agent 照做即可，不需要猜。

## 1. 总体架构

```
┌────────────────────────────────────────────────────────────────┐
│ 前端 (React)                                                    │
│  Fleet Feed · Thread 视图 · Diff 标注 · 审批收件箱 · Usage 页    │
│  vendor TS: t3-usage 聚合/定价/限额展示 · agent 状态解析         │
├────────────────────────────────────────────────────────────────┤
│ Tauri IPC / 事件流                                               │
├────────────────────────────────────────────────────────────────┤
│ Rust 运行时 (src-tauri/src/orchestration/ + capability/)         │
│  ┌─────────────┐ ┌──────────────┐ ┌─────────────────────────┐  │
│  │ 编排核心     │ │ Worker 运行时 │ │ 能力底座 (工具注册表)     │  │
│  │ Run/Task/   │ │ adapter:     │ │ 域工具: terminal/db/    │  │
│  │ Dispatch/   │ │ CC/Codex/ACP │ │ mail/browser/git/lsp/…  │  │
│  │ Message/Gate│ │ 直连LLM/本地  │ │ 风险分级·dry-run·审计    │  │
│  │ mailbox/调度 │ │ worktree/env │ │ scope token·审批         │  │
│  └─────────────┘ └──────────────┘ └─────────────────────────┘  │
│  ┌─────────────┐ ┌──────────────┐ ┌─────────────────────────┐  │
│  │ 审批中心     │ │ Usage 子系统  │ │ 自动化 (定时/PR watch)   │  │
│  │ 桌面+mobile  │ │ Rust 扫描层   │ │                         │  │
│  │ +IM 投递     │ │ +vendor 聚合  │ │                         │  │
│  └─────────────┘ └──────────────┘ └─────────────────────────┘  │
│  SQLite 持久化 · 事件总线 · 审计日志                              │
├────────────────────────────────────────────────────────────────┤
│ Taomni 域服务 (现有资产, 不重写)                                  │
│  terminal/ssh · filebrowser/sftp · database · mail · browser   │
│  workspace/lsp/dap/git · rdp/vnc · tunnel/proxy · servers      │
│  vault/mfa · screenshot · viewer/taoffice · plugin host · …    │
├────────────────────────────────────────────────────────────────┤
│ 外部 agent 进程 (用户自己的订阅/登录)                              │
│  Claude Code · Codex · ACP agents · 直连 API · 本地模型          │
└────────────────────────────────────────────────────────────────┘
        ▲ CLI (taomni orchestration …)      ▲ MCP endpoint
        └── coordinator/worker agent 经 CLI 或 MCP 调用运行时
```

三条调用通道，同一套契约：

- **CLI**：`taomni orchestration <cmd> --json`，coordinator/worker agent 的主通道（vendor Orca 命令面规格，Taomni 自写实现）。
- **MCP**：运行时暴露 MCP endpoint，工具集 = 编排工具（delegate、task、message）+ 能力底座工具（域工具），供不支持 CLI 的 agent 或外部 agent 使用；内部编排工具与能力工具分 scope 授权。
- **进程内**：直连 LLM provider 的 agent 循环经同一工具注册表调用，不走网络。

前端是薄视图：所有状态在 Rust 运行时 + SQLite，前端订阅事件投影；关闭窗口不影响 worker 执行（headless 模式与 mobile 控制面共用运行时）。

## 2. Vendor 层

### 2.1 目录与纪律

```
src/vendor/
  orca-orchestration/     # Orca 契约: shared 类型 + rpc 参数 schema + 技能文档
    UPSTREAM.md           # 上游仓库/pin commit/文件清单/patch 清单/license
    LICENSE               # Lovecast Inc. MIT 全文
  t3-usage/               # T3 usage 纯逻辑
    UPSTREAM.md
    LICENSE               # T3 Tools Inc. MIT 全文
  (后续) orca-agent-status/ · orca-rate-limits/ · t3-pr-watch/
src-tauri/resources/licenses/   # 随安装包分发的归属声明汇总
```

纪律：

- vendor 目录内代码**原样保留**，本地修改只允许三类机械变换：import 路径改写、品牌字符串替换、类型抽取；变换写成脚本（`scripts/vendor-transform.*`），同步上游时重跑脚本后三方合并，冲突面 = patch 清单。
- 每个 vendor 目录一份 `UPSTREAM.md`：上游仓库、pin 的 commit 与日期、引入文件清单、本地 patch 清单及理由、license 归属、同步记录。
- pin stable/明确 commit，不跟上游 main；季度评估同步，安全修复单独 cherry-pick。同步走分支：bump → 契约测试（vendor 自带测试随行）→ 合并。
- 不引入上游品牌资产（名称、logo、图标、吉祥物、字体）；文档与技能指南改名去品牌，保留版权声明。
- 第三方依赖逐模块审计：vendor 代码的 import 必须能在 Taomni 现有依赖内满足或为宽松协议；专有 SDK 相关模块一律不引入。

### 2.2 起点一：Orca 编排契约三件套

vendor 内容（四块，缺一不完整）：

| 块 | 上游路径 | 内容 | Taomni 落点 |
|---|---|---|---|
| shared 契约 | `src/shared/orchestration/` 子集 | approvals payload、mailbox 输出格式、workers（nested depth、preamble 识别、stop receipt）、rpc-contract 方法集、runtime-capabilities、timing budgets、task summary | `src/vendor/orca-orchestration/`，前端与类型层使用；Rust 侧 serde 镜像 |
| RPC 参数 schema | `src/shared/rpc-contract/orchestration/` | check/reply/inbox/taskCreate/taskList/dispatch/ask/reset、worker-start、gates、runs、approval-answer、worker-control 参数 zod schema | 线协议规格；Rust 运行时按 schema 实现，CLI 按 schema 发参 |
| CLI 命令面 | `src/cli/orchestration/` | 命令名、flags、回执形态、`next` 动作、精简视图 vs `--full` | 规格 vendor，`taomni` CLI 自写实现（§9） |
| 技能指南 | `src/cli/skills/guides/orchestration.md` + references | 给 coordinator/worker agent 读的契约说明 | 全文 vendor 改名，版本与二进制匹配、按需加载 reference |

明确不拿：federation/peer/paired-server 契约、legacy/compatibility 层、bots 相关语义、dock/fleet UI 投影、终端拓扑（terminal handle/pane key 地址，Taomni 用 thread/session 地址替代）。

本地改动点：

- 品牌前缀与常量（`ORCA_*` 环境变量、preamble 前缀句、可执行名解析）换 Taomni 等价物。
- 身份接缝：上游 from 是 terminal handle，Taomni 换 thread/session 标识，identity 解析层自写。
- capabilities 裁剪为本地能力集，contract version 自定 `taomni.orchestration.contract.v1`。
- 权限默认值反转：worker 启动不预填任何绕过审批的 flag，默认 Supervised（§6）。

### 2.3 起点二：T3 usage 子集

vendor 文件（纯逻辑，零/近零 Effect 运行时耦合）：

| 上游路径 | 职责 | 本地变换 |
|---|---|---|
| `apps/server/src/usage/usagePricing.ts` | 定价引擎：LiteLLM 价格解析、费率查找、等价成本与 cache 节省 | import 改本地类型 |
| `apps/server/src/usage/usageAggregation.ts` | 按 (day/hour, provider, model) 聚合、别名解析、去重 | import 改本地类型 |
| `packages/shared/src/usageMerge.ts` | 多 environment 用量合并、跨机去重、契约版本兼容 | 原样 |
| `packages/shared/src/usageLimits.ts` | 限额窗口池合并、pace、重置倒计时 | 剥 `effect/DateTime` 改原生 Date |
| `packages/provider-core/src/server/usage.ts` 类型部分 | `UsageRecord`、`ProviderUsageReader` 等 | 抽为本地 `types.ts` |
| `packages/contracts/src/usage.ts` 类型部分 | 线缆类型 | 手写 TS interface，不引 Effect Schema |
| `claudeUsage.ts` / `codexUsage.ts` / `grokTranscriptUsage.ts` 的 parseLine 纯逻辑 | transcript 解析状态机 | directories 部分改 Rust 侧路径解析 |
| 上述文件的测试 | 契约测试 | 随行 |

剔除：`UsageService`、`UsageLimitSources`、`cliproxyApi`、扫描缓存、Codex service tier 解析（P1 再评估）、其余 provider reader（按需逐个引入，专有 SDK 相关避开）。数据读取层（目录枚举、增量扫描、断点续读）在 Rust 侧按上游语义重写（§7）。

### 2.4 后续 vendor 候选（同一模式）

- Orca agent 状态检测：`shared/agent-status/` + `agent-hook-listener/providers/`（20+ agent 的 OSC title/hook 解析）进前端；hook installation 逻辑不拿，Taomni 自写并走审批（它会改写用户各 agent 配置文件）。
- Orca rate-limits providers：挑 Claude/Codex/Kimi/DeepSeek/OpenCode Go，凭据读取走 Vault 审批；与 T3 usageLimits 窗口模型对接。
- T3 `pullRequestWatch.ts` 判定逻辑 + scheduledTasks 的 Schedule/webhook 去重验签小件：剥 Effect Schema 后 vendor，服务 §10 自动化。
- Orca agent 注册表数据表：42 个 agent 的启动命令/模型/权限模式数据，抽数据不拿 UI，yolo flag 反转。
- T3 contracts 子集作规格书：orchestration/workflow/pullRequest schema 语义译 Rust 类型，pin 快照不追 churn。

## 3. 编排运行时（Rust 重写）

模块落点：`src-tauri/src/orchestration/`，子模块 `model / store / scheduler / mailbox / dispatch / approval / events / cli_rpc`。单文件 ≤800 行（仓库既有约束）。

### 3.1 实体与状态机

**Run**：持久命名空间 + coordinator 收件箱，不调度。字段：`id, objective, coordinator_identity, created_at, state(active|settled|archived)`。命令未指定 Run 时用最新 active Run。Run 邮件在 Run 归档后仍可唤醒 coordinator（历史可达）。

**Task**：工作项。字段：`id, run_id, parent_task_id?, title, spec, deps[], state, result?, progress_note?, created_by, created_at, settled_at`。

```
pending ──deps 全部 succeeded──▶ ready ──worker-start──▶ dispatched
   ▲                                                        │
   │ worker 未报告退出 (Dispatch 失败)                        ├─ worker_done succeeded ─▶ completed
   └────────────────────────────────────────────────────────┤
                                                            ├─ worker_done failed ────▶ failed
   blocked ◀── gate 未决 / ask 等待 / 审批等待 ──────────────┘
   熔断 ────────────────────────────────────────────────────▶ failed
```

- `spec` 必填且自包含（目标/变更/约束/可编辑范围/完成证据/交付物）；brief 视图截断 160 字。
- progress note 上限 500 字，note 不发消息、不唤醒。
- 依赖只看 `succeeded` 解锁；「做完但结果差」是 succeeded，问题写 body——检查失败是结果，不是 Task 失败。

**Dispatch**：Task 的一次尝试，是 `worker_done` 的生命周期权威。字段：`id, task_id, run_id, agent_id, model?, effort?, environment_id, worktree_ref?, thread_id, state(ready|running|awaiting_input|awaiting_approval|settled|failed|lost), stop_reason?, retry_of?, depth, started_at, settled_at, outcome?, evidence`。

- worker-start 参数：`task`/`spec` 二选一互斥；`retry_of` 必须配 `task`；`worktree: current|new-child|new-top-level|selector`；`setup: run|skip|inherit`；`agent/model/effort/timeout`；回执含 `dispatchId/state/next/failedStage`，state 非 ready 时退出码非零。
- 嵌套深度默认上限 4（root coordinator=0），只有用户设置可改，worker 不能自抬；超限回执带 next steps。
- 熔断：同一 retry 链 3 次启动失败 → `circuit_broken`，Task failed；worker 自报 failed 不计数；熔断后禁止绕开，只有用户明确要求才能重开同一 Task。
- liveness 三分：settled（结果）/ ended（会话休眠）/ destroyed（进程证死）是三件事；`stop_reason: exited|lost`，`liveness: live|exited|unverifiable`。沉默/超时/unverifiable 永不证明退出、不授权自动恢复。stop 无法证明时回执 `stop_unknown`；abandon 只 fence 结算不杀进程；release 做结算后清理；keep-open/retain 防自动关闭。

**Message**：收件箱邮件。字段：`id, run_id, from, to, subject, type, body, payload?, priority(normal|high|urgent), read, delivery_id?, follow_up?, created_at`。

- 普通类型：`status | handoff | question | dispatch | merge_ready`；生命周期类型：`worker_done | heartbeat | escalation | decision_gate`，属于确切一个 Dispatch，禁止群组地址、禁止 interrupt。
- 地址：`dispatch:<id>`、`run:<id>`、`thread:<id>`、群组 `@all|@idle|@<agent>|@worktree:<id>`（群组只指发送者自己 Run 的活 Dispatch）。
- 投递：FIFO 取最旧未读为一个 Delivery；`check --unread|--peek|--all` 三模式互斥，`--wait` 阻塞等待新邮件，ack 整批确认。回执只代表已存储，不代表已读。普通邮件永不打进终端输入框，agent 用 check 读取；send 唤醒收件人。
- worker_done 契约：恰好发送一次（失败也要），必带 `outcome: succeeded|failed`、非空 body、taskId+dispatchId 双带防过期重试错完成，可带 `files_modified` 与结构化 evidence（diff 摘要、测试结果、产物路径）。发送端等 settlement 确认，预算内重试、超时只 replay 不新发，防报告丢失。

**Decision Gate**：`id, task_id, question, options[], status(pending|resolved|timeout), resolution, resolved_by, timestamps`。gate 阻塞 DAG 中该 Task；首个决议为准，重复相同决议幂等成功，不同决议报冲突。

**Approval**：见 §6，实体与 vendor 的 WorkerApprovalPayload 对齐。

### 3.2 调度器

- 就绪判定：deps 满足且 gate 已决的 Task 进入 ready；调度器按并发上限（默认 3、上限 5，用户可调）与 environment 容量派发，或由 coordinator 显式 worker-start 派发（两种模式并存：自动调度与 coordinator 手动编排，同一状态机）。
- 并行启动：独立 worker 同时启动，约 4 个一批（等 agent ready 约 10s）；回执缺失 = 结果未知，先查 worker-list 再决定，禁止盲目重发。
- 唤醒而非轮询：worker 报告/提问/停止/审批等待时唤醒 coordinator；coordinator 在 worker-start 后结束回合。禁止 watch 脚本轮询吃掉自己的邮件。
- heartbeat：worker 周期发送（Taomni 自定 60–120s，写进 preamble）；超时只标 `unverifiable` 并 escalation，不自动判定死亡。
- 时序预算：readiness 60s、prompt effect 30s、contract preflight 5s、mail reconciliation 5s、worker-start 客户端宽限 +20s（vendor timing budgets，按 Taomni 实测校准）。
- 预算熔断：per-Run / per-Task token 与 USD 上限（接 §7 usage），到限暂停派发并 escalation，不静默超支。
- 限额感知：provider 限额窗口耗尽或 pace 落后时降速派发或提示切换 provider；默认只提示，不自动切换账号。

### 3.3 持久化与恢复

SQLite（复用现有 rusqlite 基础设施，独立库文件 `orchestration.db`）：

| 表 | 内容 |
|---|---|
| `runs / tasks / dispatches` | 实体与状态机，状态迁移同事务写事件 |
| `messages / deliveries` | mailbox 与投递确认 |
| `gates / approvals` | 决议与审批记录（含 answerer、reason、时间） |
| `events` | append-only 事件日志（状态迁移、唤醒、结算），投影与审计共用 |
| `audit_log` | 工具调用审计（§5.3） |
| `usage_records / usage_buckets` | §7 |
| `environments / worktrees` | 执行环境与 worktree 绑定 |
| `idempotency_keys` | mutation 幂等重放 |

恢复语义：进程重启后，running 的 Dispatch 一律标 `unverifiable` 并 escalation，由 coordinator/用户决定 follow-up、abandon 或 retry；mailbox 未 ack 的 Delivery 重新投递；审批未决的保持 open 至过期。所有 mutation 支持 `--retry-request` 幂等重放：同一请求 ID 重放返回原回执，不重复执行。

### 3.4 事件总线

运行时事件（Task/Dispatch 状态迁移、message 到达、approval open/answered、usage 更新、environment 健康）经 Tauri event + mobile 事件流双投递；前端与 mobile 都是投影消费者。事件带单调序号，断线重连按序号补齐。


## 4. Worker 运行时

### 4.1 Agent Adapter

统一 adapter 接口（Rust trait），每个 adapter 负责：启动/恢复会话、投递 prompt、流式事件归一化、审批请求透传、steer（中途转向）、stop、usage 事件、状态探测。

| Adapter | 驱动方式 | 说明 |
|---|---|---|
| Claude Code | 官方协议（stream-json / Agent SDK 等价通道），进程管理复用现有桥的 watchdog/熔断/usage 解析 | 主力 worker |
| Codex | app-server 协议 | 主力 worker |
| ACP | ACP v1/v2 协商，任意 ACP agent | 长尾覆盖，默认接入方式 |
| 直连 LLM | provider API + 进程内 agent 循环（工具经注册表） | 无外部 CLI 时的兜底；循环全新实现，支持原生 function calling |
| 本地模型 | llama.cpp 本地服务 / 本地语音模型等现有资产 | 离线与隐私场景 |
| 任意 CLI | PTY 启动 + 状态解析（vendor agent-status） | 兜底形态，只保证启动/输入/输出/状态 |

归一化事件流：`started / output / tool_call / approval_requested / question / heartbeat / usage / settled / failed`，与 Dispatch 状态机对接。provider 原生 subagent 只读投影展示，审批冒泡到父 Dispatch 并标注来源；T3 式 `delegate_task` 委派（跨 provider/model/worktree/environment、子权限不超父级、父 stop 连带子）作为编排工具提供，与 provider 原生 subagent 并存。

Agent 注册表：数据表驱动（启动命令、模型清单、权限模式、状态解析器、usage reader、限额 provider），新增 agent 以数据 + 解析器接入，不改运行时。注册表数据可 vendor Orca agent-catalog 子集后本地维护。

### 4.2 Preamble 与技能文档

worker 启动时注入 preamble：身份（Task/Dispatch ID）、任务 spec、契约要点（worker_done 恰好一次、ask 后结束回合等唤醒、heartbeat 节奏、工具面说明、权限模式、预算）、能力底座工具清单（按 scope 过滤）。preamble 前缀可识别、可压缩（vendor 解析器改品牌前缀），follow-up 时不重复注入。

技能指南（vendor 改名）随二进制分发，`taomni skills get orchestration` 按需输出，版本与运行时匹配；coordinator 循环、并行启动、spec 写法、唤醒处理、follow-up、teardown 等 reference 按情形加载。

### 4.3 执行环境（Environment）

Environment 是 worker 的落点，统一抽象：

| 类型 | 说明 |
|---|---|
| 本地 worktree | per-Task git worktree（独立分支+目录），setup/cleanup hook（装依赖、复制 env 类文件需审批），settle 后保留/归档/删除策略 |
| 本地共享 checkout | 同一工作区多 worker，运行中禁止切分支 |
| SSH 远程 | Taomni 既有 SSH 资产即 environment：worktree 与 agent 在远端，编辑/diff/审批在本地；远端只需 git + agent CLI，不部署常驻服务（P3 再评估远端 runtime） |
| 容器/VM | 预留接口，recipe 形态后置 |

worktree 生命周期：Create → Work → Review（对 start-from ref 的 diff）→ Ship（commit/push/PR）→ Archive/Delete。同 prompt 多模型 fan-out：每模型独立 Dispatch + 独立 worktree，比 diff 留赢家。

Turn checkpoint：每 turn 隐藏 Git refs 快照，diff 三粒度（单 turn / branch / uncommitted）；「从此处编辑」可只回退对话或连文件恢复到消息前 checkpoint（限 worktree 且目录未共享）。

### 4.4 会话与 Thread

Thread 是用户可见的对话/任务视图，与 Dispatch 一一对应或一对多（follow-up 复用）。mid-thread 换 provider/model 用 portable handoff：预算化历史（默认 cap 16k tokens，可调 1k–64k），短对话全量、长对话保留原始请求+最近消息+命令结果，省略部分可由 agent 按需取回。Fork 优先 provider 原生，否则 portable handoff。

## 5. 能力底座：Taomni 功能给 Agent 做工具

### 5.1 工具契约

每个能力工具在注册表中有统一声明：

```yaml
name: db.run_sql              # 域.动作
description: …                # 给 agent 的说明（含约束与示例）
input_schema: {…}             # JSON Schema，运行时校验
output_schema: {…}            # 结构化返回，禁止纯文本拼接
risk: read | reversible_write | high_risk
scope: [session, database, workspace, environment, global]
dry_run: supported | preview_only | unsupported
approval: never | policy | always | person_only
idempotent: true | false      # 配合幂等键
streaming: none | progress | output   # 长任务进度/输出流
undo: supported | snapshot | none
sensitivity: normal | personal | production | credential
redaction: [password, token, …]       # 返回前脱敏字段
timeout_ms: …
```

运行时对每次调用执行：schema 校验 → scope 校验（token 绑定）→ 风险分级（命令/SQL 分类器复用）→ 审批判定 → dry-run 预览（写操作默认先预览）→ 执行 → 输出脱敏与限额（行数/字节/时长）→ 审计落盘 → 结构化回执（含 `next` 提示）。

### 5.2 能力目录与工具面

现有资产盘点：Rust 后端约 55 个域模块、716 个 Tauri command、27 种会话类型、9+1 种数据库、20 个插件。能力几乎全在 command 里（给自家前端），给 agent 的 MCP 面此前只覆盖终端/SFTP/SQL/Redis/会话控制五块。本设计把域服务按三级风险重新包装为工具注册表，增量价值最大的五组是工作区+LSP+Git、浏览器、邮件、对象存储、截图/OCR。

| 域 | 工具面（要点） | 风险与约束 |
|---|---|---|
| 会话管理 | session.list/get/create/update/duplicate/delete、group 管理、quick_connect、导入导出 | 配置含 vault 引用，只回引用不回明文 |
| 终端/SSH | terminal.run（captured，结构化退出码）、run_interactive、read_tail、capture 分页检索（head/tail/range/grep/stats）、send_input、端口转发管理、SSH 密钥生成、连通性测试 | 命令经 classify 分级；scope 绑定会话集合；生产主机默认审批 |
| 文件/SFTP/FTP | fs.list/read/write/stat/mkdir/move/delete（本地+远程统一）、sftp.upload/download、传输队列与进度流 | 覆盖须结构化确认；路径 scope 限定；大文件分块 |
| 对象存储 | storage.list_buckets/objects、get/put/delete、传输、presign | 凭据 host 侧代签，永不出 Vault |
| 数据库 | db.list_catalogs/schemas/tables/indexes、describe、ddl、stats、run_sql（captured）、事务边界、保存查询、结果分页/导出 | SQL classify；行数/超时限额；生产库写操作 person_only 可配；结果脱敏策略 |
| Redis | redis.list_keys/get/set/del/exec | exec 子命令分级 |
| HBase | hbase.shell/catalog/查询 | 同数据库约束 |
| 邮件/日历/联系人 | mail.search/read/draft/send、文件夹、过滤规则、calendar.list/create、contacts.search | 发送强制审批且草稿先行；正文/附件限额与脱敏；个人数据默认 scope 隔离 |
| 浏览器 | browser.open/navigate/snapshot（结构化页面快照）、click/type、screenshot、下载管理、书签/历史检索 | cookie/登录态隔离：agent 用独立 profile 或显式授权的会话；提交类动作审批 |
| 代码工作区 | workspace.read/write/search（全文+结构化）、文件树、构建/运行/测试（多语言执行器）、SDK 探测 | 写限定 worktree/workspace scope；构建命令 classify |
| LSP | lsp.diagnostics/symbols/definition/references/rename/refactor（workspace edit 预览） | 重构先预览 diff 后应用 |
| DAP | dap.start/breakpoints/step/variables/evaluate | evaluate 表达式分级 |
| Git | git.status/diff/log/blame、commit/push/pull/branch/tag/stash/rebase/merge/cherry-pick、worktree 全生命周期、clone | push/force 审批（force-with-lease 显式）；diff 结构化返回 |
| PR/CI | pr.create/list/read/comment/review/merge、checks 状态、失败日志 | 先 GitHub，token 走 Vault；merge 审批 |
| RDP/VNC | remote.connect/list、screenshot（画面帧） | 输入注入 person_only；画面内容敏感，范围限定 |
| 隧道/代理/SocksCap | tunnel.list/start/stop/test、proxy 配置、进程流量重定向 | 开端口/改流量走向高危：审批+审计+TTL 自动回收 |
| 本地服务器 | servers.list/start/stop、10 种类型（SSH/FTP/HTTP/Telnet/VNC/NFS/Cron/Iperf/RDP 等）、cron 任务管理 | 对外开端口高危；cron 触发 agent 走 §10 |
| MFA/Vault | **不暴露明文**；vault.request_fill（代填到指定会话）、mfa.request_code（一次一用、绑定目标） | 逐次审批 person_only；审计必记；agent 上下文永不出现密钥 |
| 截图/OCR/录制 | capture.screenshot（区域/窗口）、ocr.recognize、recording.start/stop | 屏幕内容敏感：范围限定+审批；OCR 文本返回 |
| 笔记/文档 | notes CRUD/搜索、viewer.read（md/txt/html/code/image/archive/office/pdf 等）、document.edit（草稿+备份 undo）、archive.list/extract/compress | 编辑走草稿/备份机制可 undo |
| Notepad | notepad.read/write、宏执行 | 宏执行分级 |
| 语音/ASR | voice.transcribe（文件→文本）、录音转写、模型管理 | 音频个人数据，本地模型优先 |
| 本地 LLM | llm.chat（本地模型）、models.list/download | 下载体积与来源校验 |
| 插件系统 | plugin.list/invoke（插件声明 agent 工具，见 §5.4）、install/enable/disable | 安装即代码执行：person_only；插件工具 per-tool 权限与审计 |
| 移动控制面 | mobile.notify、confirmation 通道（§6）、任务状态推送 | 远程控制面本身不作为 agent 工具 |
| 搜索/本地数据 | search.local（FTS5 多源检索，来源开关随工具走）、history.search | 脱敏与来源授权；敏感数据优先 |
| 备份 | backup.status、backup.trigger | 恢复/删除不暴露；触发审批 |
| 剪贴板 | clipboard.write_text/files、read（受限） | 读敏感：审批+限额；写低风险 |
| 通知 | notify.send（系统/IM/应用内统一） | 频率限额防刷屏 |
| WSL/串口/网络工具 | wsl.list/import；串口与 nettools 后端未实现，工具面预留，能力落地后接入 | — |

会话类型全集（27 种）：SSH、Telnet、Rlogin、RDP、VNC、FTP、SFTP、Serial、LocalShell、File、Browser、Mosh、MySQL、PostgreSQL、PanWeiDB、Oracle、SQLServer、StarRocks、ClickHouse、Presto/Trino、Redis、HBaseShell、Proxy、Mail、S3 兼容、AzureBlob。数据库引擎：MySQL、PostgreSQL、PanWeiDB、Oracle、SQLServer、StarRocks、ClickHouse、Presto/Trino、Redis + HBase。插件 20 个：mail、mfa、screenshot、servers、sockscap、rdp/vnc client+server、ai-voice-local、taoffice 八件套等。

### 5.3 Scope、审计与限额

- **Scope token**：每个 Dispatch 签发绑定 token，声明可达的 session/database/workspace/environment 集合与工具白名单；worker 权限永不超过 coordinator；token 随 Dispatch 结算撤销。外部 MCP 接入分 Read only → Supervised → Full access 三档，登录 30 天过期，内部编排工具不外露。
- **审计日志**：每次工具调用落盘（谁、何时、工具、参数摘要（脱敏）、风险等级、审批决定与 answerer、结果状态、耗时、关联 task/dispatch），可按 Run/Task/Dispatch 回放；审批决定持久化，不再只存在于 UI。
- **限额**：输出字节/行数、执行时长、并发、频率四类限额按工具声明；超限截断并在回执标注，agent 可分页续读（capture 模式推广到所有大输出工具）。
- **脱敏**：返回前按工具声明字段脱敏；命令/SQL 中的密钥路径触发降级审批；本地检索结果走既有 safe_excerpt 语义。

### 5.4 插件作为工具扩展点

插件在 `module.json` 中声明 agent 工具（名称、schema、风险等级、权限），core 负责注册、权限校验、审批与审计，调用经现有 plugin host 通道。约束沿用仓库规则：模块只依赖 `taomni-plugin-api` 与批准的共享 crates，不依赖 core crate 或其他模块；插件工具与内置工具同契约、同审计。mail/mfa/screenshot/servers/taoffice 等既有插件按此声明逐步暴露工具面。


## 6. 权限与审批

四档 permission mode（per-Dispatch，coordinator 设定、用户可改）：

| 模式 | 语义 |
|---|---|
| Supervised（默认） | 写操作与命令执行都审批 |
| Auto-accept edits | 文件编辑自动，命令与外部动作仍审批 |
| Auto | 风险分级器放行常规操作，高危才审批 |
| Full access | 仅限可抛弃 worktree + 明确授权，显式开启、限时、审计全量 |

审批实体与 vendor 契约对齐：`approvalId, state(open|answered|expired), worker{handle,dispatchId,taskId}, summary{title,tool,detail,reason}, allowedActions[allow|deny], allowForSession?, personOnly?, expiresAt, outcome{by,decision,forSession,reason,reasonDelivered}`。answerer 枚举：person / coordinator / worker-chat / auto / terminal-only / worker-ended / unknown。

规则：

- 默认只有人能批准；coordinator 可 deny 并给理由让 worker 换路；用户开启「coordinator 可批准」后 coordinator 可 allow，先答者胜，用户始终看到 Allow/Deny。
- `personOnly` 审批拒绝 agent 的 allow（凭据代填、生产库写、输入注入、插件安装等）。
- 只读工具可豁免审批卡，但不豁免安全检查（黑名单、敏感路径、scope）。
- 审批投递三通道：桌面窗口（thread 所属窗口 + 全局审批收件箱）、mobile confirmation、IM 通知；窗口重载后待审批卡重放。超时默认拒绝（300s，可配），过期回执明确告知 worker。
- 风险分级器复用既有资产：命令分类（ReadOnly/Mutating，保守默认 Mutating，密钥路径降级）、SQL 分类（含 EXPLAIN ANALYZE 识别）、敏感路径拒绝、shell 黑名单——作为纵深防御在审批判定后复检。
- 企业/团队策略预留：maxRuntimeMode、provider 白名单、工具白名单由运行时强制，客户端无法绕；策略不可读则拒绝启动编排。

## 7. Usage 子系统

### 7.1 分层

```
Rust 数据层                          vendor TS 逻辑层 (src/vendor/t3-usage/)
┌──────────────────────────┐        ┌──────────────────────────────┐
│ transcript 目录枚举        │        │ usagePricing   定价/等价成本  │
│ 增量扫描+断点续读(guard)   │───────▶│ usageAggregation 聚合/去重    │
│ 文件指纹(device/inode)     │ Usage- │ usageMerge     多机合并       │
│ 扫描缓存 SQLite            │ Record │ usageLimits    窗口/pace/池   │
│ LiteLLM 定价拉取(24h TTL)  │        │ parseLine 纯逻辑(Claude/Codex)│
│ SSH 远程 environment 读取  │        └──────────────────────────────┘
└──────────────────────────┘                    │
        ▲ 逐 provider opt-in 授权                ▼
   ~/.claude ~/.codex 等目录            Usage 页 / per-task 成本 / 预算熔断
```

读用户 agent 历史目录属敏感路径，必须逐 provider opt-in 授权；SSH environment 的用量在远端读，复用既有 SSH 通道。定价表运行时拉 LiteLLM JSON（24h TTL、本地缓存、离线用缓存、fresh/cached/unavailable 三态），不进仓库、不 vendor 价格数据；用户可配 per-model 价格覆盖。

### 7.2 数据模型

`UsageRecord`：provider、timestampMs、model、rateModel（定价名与记录名分离）、sessionId、五通道 totals（uncachedInput / cachedInput(cache read) / cacheCreation(cache write) / output / reasoning，reasoning 为 output 子集不重复计）、cacheCreation1h、reportedCostUsd（自报成本）、speed 档、dedupeKey。Taomni 扩展字段用 wrapper 附加，不改 vendor 类型：`taskId / dispatchId / agentId / environmentId`。

聚合：bucket = (day[+hour], provider, model)，含分项成本（input/cacheRead/cacheWrite/output）、cache 节省、costSource 三态（providerReported / modelPriced / unpriced，不混淆自报与估算）、sessions。定价：五通道 per-token 价 + 速度档 + context tiers；缺失回退规则沿用 vendor 实现（cache write 缺失→input 价，cache read 未公布→节省额标未知，无价模型计 unpriced 不硬估）。

限额窗口：已用/剩余百分比、重置时间、窗口类型（5h/周/模型专属）；账号池同订阅多机去重合并；pace（剩余% vs 时间进度）；reset credits。配额探测逐 provider 实现（或 vendor Orca rate-limits providers），usage 子集提供窗口模型与展示逻辑。来源指纹（hostId+provider+homePath+volumeId+physicalSourceId）支撑多机合并去重，SSH environment 场景直接可用。

数据源（第一批 Claude + Codex）：

- Claude：`~/.claude/projects/**/*.jsonl`，取 assistant 行 usage，dedupeKey = messageId:requestId 按通道取最大值，advisor 子调用单独成记录，synthetic 模型跳过。
- Codex：`~/.codex/sessions/` rollout JSONL，token_count 差分 + 状态机前向携带 model，fork 头部 burst 抑制；service tier 先记 standard。
- 增量扫描：每文件 parse position + 64 字节 guard 校验、状态机 state 持久化、mtime 窗口过滤、字段投影预过滤、并发 4；历史保留期可配（默认 92 天）。

### 7.3 与编排记账对接

两条路径汇合到同一聚合管线：①运行时实时记账——worker 结算时 adapter 的 usage 事件直接构造成 UsageRecord 打 task 标签；②历史扫描补齐非编排用量，按 sessionId 回填 taskId。per-task 成本 = 该 Task 全部 Dispatch 的 bucket 求和；预算熔断支持 per-Run/per-Task 的 token 与 USD 双上限；Usage 页按 provider/model/day/task/agent 多维查看，80% 限额警告、重置倒计时、最紧限额优先排序。

## 8. 前端形态

遵循仓库 UI 标准（`docs-feature/ui-standard/`），复用 `src/components/ui/` 与主题 token；新界面登记偏差与规则 ID。

- **Fleet Feed**（主入口）：Needs You / Working / Done / Blocked 状态流 + 侧边栏状态字形（spinner=working、琥珀问号=等你、翠绿点=done、红点=blocked/failed、灰点=idle），搜索与 Project/Workspace/PR 过滤，卡片直达活 thread。不做四列看板。
- **Thread 视图**：对话 + 工具调用时间线 + 审批卡内嵌 + 用量与成本条 + worktree/diff 入口；子 agent 投影只读展示。
- **Diff 标注**：对 start-from ref 的 diff，行/多行范围留锚定评论，批量打包回发 agent 修订，评论保留核验；turn diff 排除 merge 带入的无关文件；文件 viewed 标记。
- **审批收件箱**：跨 Run 的待审批队列，含风险等级、工具、参数摘要、allow/deny/allow-for-session，personOnly 明确标识。
- **Usage 页**：§7.3 多维视图与限额窗口。
- **Run 视图**：Task DAG 列表（状态、deps、gate）、mailbox、事件时间线、审计回放。
- **设置**：permission mode 默认值、并发上限、嵌套深度、预算上限、provider/工具白名单、usage 数据源 opt-in、vendor 同步状态。

前端状态只做投影：关闭/重开窗口按事件序号补齐；分离窗口与 mobile-web 共用投影层。

## 9. CLI 与技能文档

`taomni orchestration <cmd>`，全局 `--json`（结构化回执）、`--full`（完整字段，默认 agent 友好精简视图）、mutation 支持 `--retry-request` 幂等重放。命令面 vendor Orca 规格：

| 组 | 命令 |
|---|---|
| Run | run-create / run-use / run-current / run-list / run-show |
| Task | task-create / task-list / task-update |
| Worker | worker-start / worker-list / worker-show / worker-read / worker-stop / worker-abandon / worker-release / worker-keep-open |
| Dispatch | dispatch / dispatch-show（--dry-run / --return-preamble） |
| 消息 | send / check / inbox / reply / ask |
| Gate | gate-create / gate-resolve / gate-list |
| 审批 | approve / deny |
| 其他 | reset / mutation-request-show；`taomni skills get orchestration`；`taomni usage …` |

文本纪律：多行用 `--body-file/--spec-file`，不用 heredoc；失败只按回执 `next` 指示行动，不自行重试、不换 ID。CLI 是运行时 RPC 的薄客户端，运行时未启动时给出明确恢复指引（退役/未知方法返回恢复文本而非裸报错）。能力协商：`taomni.orchestration.contract.v1` + capability 字符串集，CLI 与运行时版本不匹配时协商降级。

## 10. 自动化

- **Scheduled tasks**（先行）：单 prompt 定时/webhook 触发，可选新 thread/续聊/每跑新 session；调度语义 vendor T3 Schedule 小件 + webhook 去重/验签；执行接现有 cron 引擎与编排派发；webhook 入口本地先行，公网暴露走用户自有通道，payload 作为信息而非指令。
- **PR watch / babysit**：运行时每 2 分钟查 watched PR，check 失败/需批准、required checks 通过、他人评论/review、冲突、离开 merge queue、merge/close 时唤醒负责 agent；停止条件含连续 10 次纯评论唤醒、8 次读失败；子 agent 不能 watch，父 thread 负责。判定逻辑 vendor T3 pullRequestWatch。
- **Workflows 脚本引擎：不做。** durable 脚本串 agent 的形态由 Scheduled tasks + 编排契约覆盖，不引入独立脚本运行时。
- **Bots/IM 入口**（后置）：飞书/Slack/Telegram 等提问入口与事件触发，Who-can-ask 白名单先校验，默认 Ask for approval；连接器分期，云中继自建或用用户通道，不依赖第三方云。

## 11. Mobile 与远程

复用现有 mobile 控制面（opt-in 监听、配对 auth、PTY broker、confirmation、IM adapter、headless）：编排任务状态、审批、ask 回答、worker 启停、用量查看接入同一运行时事件流；手机可建 workspace、克隆/新建项目、commit、Hand over 交接，草稿与离线队列同步；配对码短时过期换持久 device token，可撤销；明确告知配对设备不是只读沙箱。LAN/Tailscale 直连优先；公网 relay 后置且自建。SSH environment 的 worker 审批与状态经本地运行时汇聚，手机只连本地。

## 12. 放弃与保留清单

放弃（删除或停止演进）：

- 原生 ReAct 循环与 JSON-in-text 工具解析、9 工具注册表（dry-run 接口形态保留进新工具契约）。
- Tao Home ActionKinds 五种动作与独立授权语义（Ask/Do/Research 形态可保留为 coordinator 的一种 thread 类型，执行面并入编排运行时与能力底座）。
- 手动 handoff 与 bring-back 摘录（由 Dispatch + portable handoff 取代）。
- agentsStore 假编排与 AgentsPlatformView 占位（由 Fleet Feed 取代）。
- 内置 workflow 步进清单（由 §10 取代）。

保留并重新包装：

- CC/Codex/ACP 桥的进程管理（watchdog、熔断、usage 解析、反向 MCP 形态）。
- MCP 四组工具（domain/control/sql/redis）与 TokenScope，升级为工具注册表的首批工具。
- 命令/SQL 风险分级器、安全黑名单与敏感路径拒绝。
- 审批投递（桌面窗口、mobile confirmation、IM）与待审批重放。
- tool_runtime 的协议中立形态（工具面与 agent 形态解耦）。
- 全部域服务与插件 host、mobile 控制面、FTS5 检索、worktree 管理。

## 13. 工程约束

- Rust 新文件 ≤800 行、目标 200–500 行；`orchestration/` 与 `capability/` 按单一职责拆分，typed inputs/state/effects/cancellation/cleanup。
- vendor TS 进 `src/vendor/`，strict TypeScript；不引入 Effect/Electron 依赖；vendor 代码豁免 UI lint 的范围在 lint 配置中显式声明并登记。
- 模块边界：编排运行时在 core；能力工具的插件扩展走 `taomni-plugin-api`，模块不依赖 core crate 或其他模块；manifest/permissions/签名目录同步更新。
- 提交前 `pnpm check:refactor` + `cargo fmt -- --check`；前端测试 Vitest 同目录，Rust `#[cfg(test)]` + integration 场景；新用户工作流同步 qa-ui-auto cases（TC 编号、policy、dependencies、feature-list）与 UI 标准映射。
- 网络：定价拉取、provider 限额探测、webhook 等走 Settings 代理解析，失败不静默直连回退；下载类任务单实例、进度可见、可取消续传、校验后原子替换。
- 发布：编排运行时随 core；vendor 同步不单独发版；插件工具面随各模块独立版本。

## 14. 分期实施

### P0：两个起点 + 编排骨架

- vendor Orca 契约三件套 + T3 usage 子集，UPSTREAM.md 与变换脚本、归属声明齐备。
- Rust 编排骨架：Run/Task/Dispatch/Message/Gate 实体、状态机、SQLite 持久化、mailbox 投递、CLI 命令面（run/task/worker/send/check/ask/gate/approve）。
- Worker 运行时：Claude Code + Codex adapter、本地 worktree environment、preamble 注入、worker_done/ask 闭环、审批中心（桌面）。
- Usage 子系统：Rust 扫描层（Claude+Codex）+ vendor 聚合/定价 + Usage 页基础版。
- 验收：coordinator 拆 3 个并行 Task 到独立 worktree，worker 经 ask 提问、经审批执行命令、worker_done 结构化回传，coordinator 汇总；Usage 页显示两 provider 的 token/等价成本；重启应用后状态与 mailbox 可恢复。

### P1：能力底座第一批 + 状态与 diff

- 工具注册表与契约落地；首批工具：终端/文件/数据库/Redis/会话控制（现有 MCP 面迁移）+ 工作区/LSP/Git + 搜索/通知/剪贴板写。
- vendor agent 状态检测，Fleet Feed 与状态字形；diff 标注回流；一键 commit/push/PR（GitHub）。
- ACP adapter 与任意 CLI 兜底；portable handoff 与 mid-thread 换 provider；turn checkpoint。
- 审计日志与回放；mobile 审批接入编排语义，手机建 workspace/克隆项目/commit/Hand over 与离线队列。
- agent 注册表扩至 42 行预配置（含 Kimi/Qwen Code/DeepSeek Harness/ZCode/CodeBuddy/Trae/MiniMax 等国产 agent），数据 vendor 后本地维护，权限 flag 反转为 Supervised。
- provider 原生 subagent 只读投影与审批冒泡（标注来源）。
- 验收：worker 用能力工具完成跨域任务（如查生产库只读、改代码、跑测试、开 PR）全程有审批与审计；diff 评论回发修订闭环。

### P2：能力底座补全 + 自动化

- 工具面补全：邮件/日历、浏览器、对象存储、截图/OCR、文档/taoffice、隧道/本地服务器、插件工具声明、Vault 代填。
- Scheduled tasks + PR watch；用量限额 provider 子集与 pace/警告；per-task 预算熔断。
- 多模型 fan-out 与 delegate_task 委派工具（MCP 内部工具面）。
- 验收：定时任务与 PR babysit 无人值守闭环；限额窗口与预算在调度中生效。

### P3：远程与生态

- SSH environment 联邦 worker（远端 worktree + 本地审批汇聚）、mobile 完整编排操作、Bots/IM 入口分期、外部 MCP endpoint 分级授权。
- 验收：手机审批远程 worker 的高危操作；外部 agent 经 MCP 在授权 scope 内驱动 thread。

## 15. 风险与开放问题

- 上游 churn：契约与解析器 pin commit 后与上游渐行渐远，季度同步评估要有固定 owner；契约 schema 变更时 Rust 镜像与 vendor TS 同步更新，契约测试拦截漂移。
- provider 协议长尾：adapter 的审批/steer/fork/compact/usage 语义对齐成本高于「能发消息」，ACP 兜底、原生只做主力两家。
- 能力工具的安全面：工具面越宽，prompt injection 的爆炸半径越大；scope token、风险分级、personOnly、审计与脱敏是硬门槛，新增工具必须声明完整契约才可注册。
- 浏览器与邮件的个人数据边界：profile 隔离、发送审批、附件限额需在 P2 前定稿。
- 远端 environment 的凭据与网络：SSH 远端读 usage/跑 agent 的授权模型、离线与断线恢复语义。
- 体积与性能：vendor TS 约数百 KB 可控；transcript 扫描与 FTS5 索引的后台资源占用需限额与可暂停。

## 附录 A：契约版本与兼容

- 编排契约 `taomni.orchestration.contract.v1`，capability 字符串协商；CLI/运行时/技能文档同版本发布。
- usage 契约冻结在 vendor pin 版本，多 environment 合并用版本兼容检查防新旧混杂。
- 退役命令/方法返回恢复指引文本，不裸报错；回执普遍带 `next`。

## 附录 B：归属声明

- Orca 编排契约与技能文档：MIT License，Copyright (c) 2026 Lovecast Inc.，vendor 于 `src/vendor/orca-orchestration/`，品牌已替换。
- T3 Code usage 逻辑：MIT License，Copyright (c) 2026 T3 Tools Inc.，vendor 于 `src/vendor/t3-usage/`，品牌已替换。
- 后续 vendor 对象在各自 `UPSTREAM.md` 与 `src-tauri/resources/licenses/` 中登记。

## 附录 C：需求定稿（2026-12-24）

需求取舍逐条定稿如下，本文分期与之对齐：

| # | 需求 | 决定 |
|---|---|---|
| 1 | 带自己的 agent 订阅（主流 CLI + ACP 长尾），不转售 token | 做，P0 |
| 2 | 状态收件箱（working/等你/done/blocked），不做四列看板 | 做，P0 |
| 3 | per-task worktree 隔离 + 多模型竞速 | 做，P0（竞速 P1） |
| 4 | lead agent 拆活委派，结构化回传，子权限不超父级 | 做，P0 |
| 5 | diff 标注回流 + PR 闭环 | 做，P0 diff 回流，P1 PR/CI |
| 6 | 审批分级，默认 Supervised、person-only、手机/IM 可批 | 做，P0 |
| 7 | 手机/远程监督 | 做，P1 |
| 8 | 自动化触发（定时/webhook/PR babysit），本地/SSH 自带云执行 | 做，P2 |
| 9 | 用量可见 + 预算熔断 | 做，P0 基础版 |
| 10 | 能力底座：全部功能域工具化（scope/审批/审计随行） | 做，分批 P1 起 |
| 11 | agent 驱动平台的接口 | CLI 薄壳 P0，MCP 入口后补 |
| 12 | SSH 远程 environment | 做，P3 |
| 13 | 托管云 VM 机队 | 不做 |
| 14 | 转售 token / 自有模型 | 不做 |
| 15 | 团队 SaaS 治理（SSO/RBAC/审计门户） | 推迟，先本地版 |
| 16 | 组织架构图/董事会治理 | 不做 |
| 17 | 蜂群共识/自学习记忆 | 不做 |
| 18 | Bots/IM 派活入口 | 推迟 P3 |

T3 Code / Orca 功能清单集成决定：两家共有功能 A1–A18 全部纳入（期次见正文）；T3 独有中纳入 B1 portable handoff、B2 turn checkpoint、B4 PR babysit（P2）、B7 外部 MCP（后补）、B12 原生 subagent 投影，不纳入 B3 Workflows 脚本引擎、B6 云 relay、B9 Live Activity、B10 仓库 actions 声明、B11 多 host 扩展（P1 先 GitHub）；Orca 独有中纳入 C1 五原语契约、C2 42 agent 注册表、C4 手机干活、C10 群组地址、C11 嵌套深度、C12 进度 note，不纳入 C5 stacked PR/auto-merge、C6 账号轮换续跑、C7 Cloud VM recipe、C9 GitHub Projects 任务源，C3 Bots 推迟 P3，C8 浏览器预览用 Taomni 既有浏览器会话承接。
