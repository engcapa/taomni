# Taomni Agent 平台架构方案

> v1.2 · 2026-12-24 · 二次评审修订稿。基线为 `feat/agent-platform-design` 的 `9c3953be9`（v1.1，原基线 `47c1510e6`）。附录 C 保留原决议。以下为目标架构，当前实现与准入状态见 §14。
>
> [实现详细设计](taomni-agent-platform-detailed-design.md) · [任务、七天 Spike 和验收](taomni-agent-platform/delivery.md) · [Orca 与 T3 Code 源码对照](taomni-agent-platform/upstream.md) · [离线交互原型](taomni-agent-platform/prototype.html)

## 0. 定位与原则

用户带自己的 Agent 订阅，在本机将一个目标交给 lead agent 或亲自拆分。每个 Task 在独立 worktree 执行，结构化提问、授权请求和代码审查集中在 Fleet Feed。按附录 C 分阶段接入远程工作台的业务能力。

本版将安全承诺限定在能实际强制的边界内。把仓库、工具结果、邮件、网页、PR 文本、Agent 输出和外部 CLI 发来的声明都视为不可信输入。信任安装验证过的 Core、受控执行器和经过身份验证的决策端。受提示注入影响的模型、同用户进程与不可信可执行文件要分别评估。系统管理员或已被控制的 OS 不在本机防护承诺内。

1. Core 只保证自己仲裁的调用。原生工具权限提示、系统沙箱、工作树和角色凭据分别提供不同的限制。缺少证据时降低能力，禁止显示“已隔离”。
2. 问题已存、回合已结束、进程已退出、外部效果已确认是四个事实。失联时保留不确定性。
3. 敏感数据在进入模型前按目标裁剪。原始数据进入云模型本身就是外发。换模型、换 Dispatch 或生成摘要都不能自动降密。
4. 本地结算事务唯一。对无法核实的外部写入保留 `unknown`，人工对账前不重放。
5. 复用现有 Rust 启停和租约机制。前端负责投影与交互。关闭视图不会取消任务，退出宿主会走明确的停止与恢复协议。

## 1. 总体架构

```
Desktop / Detached / Mobile               taomni-cli / 内部 MCP / 进程内工具
          │ 身份、投影与决策                        │ 分通道鉴权
          └────────────────────┬────────────────────┘
                    ApplicationRuntime（每 profile 单 writer）
              ┌────────────────┼──────────────────┐
         调度与 mailbox     审批与授权           Usage 账本
              │               │                  │
         Session actor     执行代理 ── 凭据代理    │
              │               │                  │
         CC / Codex / ACP   域服务 / 受限插件     │
              └────────── 持久事件、效果与审计 ─────┘
```

外部进程还可能自行使用文件、终端和网络，图中受控执行代理不覆盖这些路径。按 §4.1 决定是否允许派发。

- 在 `src-tauri/src/runtime/bootstrap.rs` 完成恢复及取得租约之后初始化服务。`ApplicationRuntime` 持有启停、取消和清理责任，`RuntimeHost` 表示注入的会话、审批、凭据、进程监督和事件接口。编排、能力、审批、Usage 和新的 MCP 调用路径不引用 `AppHandle`、`tauri::State` 或 WebView registry。
- `EventSink` 只投影已提交状态。UI 专属动作归 `desktop_ui`。需要交互的操作返回 `interactive_required`、`locked` 或 `unsupported`，不向空 sink 发送请求后等待。
- 同 profile 只选一个编排 writer。保持桌面共享、headless 独占的既有模式锁。其他桌面只连接 writer。关最后窗口、进程退出、升级和备份恢复分别处理，禁止无协调接管。
- CLI 是 P0 的薄客户端。内部 MCP 面向受管会话，外部 MCP 到 P3 单独开放。直连模型调用 Rust trait。三条路径进入同一授权和执行服务，禁止反向调用 WebView 完成副作用。

## 2. 契约和参考资产

### 2.1 单源契约与行为测试

Rust `serde + schemars` 导出 `contracts/orchestration.v1.schema.json` 与 `contracts/capability.v1.schema.json`，生成 TS 类型、CLI 帮助数据及示例校验。使用明确的输入/输出 schema、未知字段策略、可空性和安全整数表示。将确定性再生成与差异检查接入 `pnpm check:refactor`，当前脚本尚无此能力。

状态迁移、权限交集、错误码、超时、跨版本兼容和幂等由独立的行为用例约束。协议版本与 Agent 的运行能力分别协商。细节见[详细设计 §3–5](taomni-agent-platform-detailed-design.md)。

### 2.2 Orca 与 T3 Code 的设计来源

以两个项目的源码和回归用例作为首选参考。按[固定提交的实现与差异清单](taomni-agent-platform/upstream.md)交接。任务拆分使用 O1–O9、T1–T11 追踪。每项先提炼输入、状态变更和用户可见结果，明确能直接沿用的算法、需要适配的协议，以及因 Taomni 权限边界而刻意保留的差异。

- **Orca 主导编排和交互**。沿用派发结果不明时避免重发、Task 与 attempt 分离、收件箱消费代次、结构化问题、状态筛选和标注快照。用已认证的 session actor 和资源句柄承接终端身份的职责。
- **T3 Code 主导上下文、计量与自动化**。采用父级有序唤醒、原生子任务投影、移交意图、checkpoint 恢复隔离、逐请求用量合并及 PR 差异判定。预算、投递和授权均在 Rust 服务端执行。
- **组合规则**。Orca 的派发、提问和收件箱形成生命周期。T3 的调度节流、父子反应及上下文投递共享该生命周期。原生子任务和 UI 不额外创建可执行身份。上游测试提供独立样例，三端与真实协议另行准入。

### 2.3 参考资产与依赖

| 来源 | 已核事实 | Taomni 做法 |
|---|---|---|
| [Orca 命令](https://github.com/stablyai/orca/blob/bdbfa4628e232be28b57bafa21fe482090d0abd9/src/main/runtime/rpc/methods/orchestration/messaging/ask-methods.ts#L194-L202) | 存在等待与提前返回两条路径 | 参考 Run、Task、Dispatch、Message、Gate 五原语、`next` 与行为案例。自写面向本产品的技能指南，拒绝照搬终端身份与提权指引 |
| [Orca catalog](https://github.com/stablyai/orca/tree/bdbfa4628e232be28b57bafa21fe482090d0abd9/src/renderer/src/lib/agent-catalog) | 抽查两份列表有 47 个不同 ID | P1 自选并维护 42 个预设。OSC/hook 解析仅供 PTY 兜底，安装 hook 需批准 |
| [T3 计价测试](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/usage/usagePricing.test.ts) | 测试依赖 TS 环境、构造器和近似断言 | 在隔离维护环境导出少量 JSON 输入输出，标明 SHA、生成器、时区、价表、误差与刻意差异。Rust 对账，产品不引入 Effect、Zod 或 Electron |
| T3 委派、PR watch | 调度和 provider 依赖较多 | 复用语义，`delegate_task` 为既有创建与派发原语的封装，PR 判定独立测试 |

仅实际复制的资产登记到 `src/vendor/<source>/UPSTREAM.md`、清单和许可证。按季度比较语义，安全修复单独评估。新文件按仓库行数限制拆分。不得将未经运行的上游样例称为黄金向量。

## 3. 编排运行时

### 3.1 实体与迁移

| 实体 | 权威字段与规则 |
|---|---|
| Run | `id,objective,coordinator_identity,permission_profile,budget_policy,state`。active 可派发，settled 无活动执行，archived 只读。显式恢复另发新授权 |
| Task | `id,run_id,parent_task_id?,spec,deps[],state,active_dispatch_id?,attempt_count,retry_failure_streak,failure_reason?,result?,progress_note?`。pending → ready → running → completed/failed/cancelled。依赖失败与 Gate 阻塞显示原因 |
| Dispatch | `id,task_id,run_id,attempt_seq,agent_id,adapter_kind,environment_id,worktree_ref,session_ref,scope_grant_id,depth,retry_of?,state,outcome?,fenced_at?`。starting → active → stopping → settled，撤权围栏可转 fenced。终态不再接收新工作 |
| 执行观察 | `provider_state,wait_reason,liveness,slot_lease,process_exit,workspace_state` 独立记录。`unverifiable` 属于存活判断。断线不等于退出 |
| Question / Gate | 各有 id、目标、版本、期限与决议。问题绑定 attempt，Gate 绑定 Task。首个合法决议生效，等价重放返回原结果，冲突返回 409。超时不自动放行 |
| Mailbox / Delivery | 稳定邮箱地址可指向 Run、Task、人或 Dispatch。普通组播在提交时冻结成员，生命周期消息由身份推导精确 attempt，禁止群发。`check` 与显式 ack 分离 |
| Effect | 写前记录执行意图，跟踪 prepared、dispatched、confirmed、failed、unknown。与模型报告的 outcome 分离 |

spec 必填目标、约束、可改范围、验证和交付物，简览 160 字，进度 500 字且不唤醒。依赖只由 completed 解锁，审查修订建后续任务。默认深度 4，根为 0。连续三次启动失败触发 `failed/circuit_broken`，仅用户可重开。父取消先封闭整棵子树的派发和执行入口，再异步停进程、对账和结算。

### 3.2 调度与唤醒

- 默认 3 个执行槽，可调 1–5。每 session 一个 actor 串行拥有 stdin、事件读取、provider request 映射和重连。普通消息合并唤醒，PTY 只在确认可输入后传递受控提示。
- `ask` 原子记录问题和邮箱消息，返回 `{questionId,pending:true,next:"end_turn_and_wait_for_wakeup"}`。模型可能继续执行。只有 adapter 确认当前前台回合结束才释放槽。提前回答先存，等待边界后按公平队列重新取槽。默认 30 分钟升级通知，不静默终止。
- 原生审批保留当前 RPC 和执行槽，批准或拒绝回答原请求。不使用新 prompt 代答。人工回复和拒绝不占 worker 槽。等待配额、过期拒绝、取消和失联独立处理。
- `delegate_task` 复用相同 Task/Dispatch、权限衰减、深度和停止级联。P0 可通过协调 CLI 拆活，P2 增加 MCP 封装。

### 3.3 SQLite、幂等与恢复

独立 `<profile-data>/orchestration.db` 使用 WAL、短写事务和单写队列。实体、幂等回执、审计意图和事件同事务提交，之后广播。外部等待不持写锁。快照带 `generation,snapshotSeq,minimumAvailableSeq`，游标过期重新同步。交付至少一次，`redelivered` 仅提示，应用效果需独立去重。

遵循 Orca O1–O5。派发后未观察到开始时记 `sent_unobserved`，保留当前 attempt，禁止重复注入。消费者换代使旧 ack 失效。

`worker_done` 仅受理当前 attempt 的报告，停止和效果核实后只结算一次。结算即撤销执行权，丢失回执可通过独立限时原请求证明查询。`abandon` 立即撤权、隔离工作树并请求停止，保留退出未确认和外部结果待核实标记。未核实不能自动重试、复用、清理或宣告完成。恢复时扫描所有未终结尝试和未决效果，过期或失联的 provider 请求不能靠重放卡片复活。

## 4. Worker 与环境

### 4.1 Adapter 准入

| 路径 | 回合与恢复 | 审批和降级 |
|---|---|---|
| [Claude Code](https://code.claude.com/docs/en/cli-reference) | 长驻 stream-json，显式 result 边界。休眠后在相同账号、目录和持久历史下校验 `--resume` | [权限提示](https://code.claude.com/docs/en/agent-sdk/permissions)只覆盖需决策的请求。`--add-dir` 扩大访问范围。Core 工具在执行入口独立检查 |
| [Codex](https://github.com/openai/codex/blob/main/codex-rs/app-server-protocol/src/protocol/common.rs) | 校验 thread/resume，空闲后 turn/start，按 threadId/turnId 处理 completed、失败与中断 | 接收带 id 的 server request，校验 thread 和 turn 的有效 sandbox。`on-request` 由模型决定是否申请升级 |
| [ACP v1/v2](https://github.com/agentclientprotocol/agent-client-protocol/blob/4d2733921c2959dc5d22c777af67ee37f394c706/docs/protocol/v2/migration.mdx#L339-L373) | v1 用 prompt 返回的 stopReason，load 可选。v2 用 state_update.idle，prompt 回应仅确认插入，按 resume 协议同步 | P0 至少交付明确版本范围的 v1。v2 独立协商及验收。无恢复支持则驻留，失联不静默新建 |
| 直连 / 本地模型 | 进程内循环，按 provider 实际字段记账 | 每次工具调用经过 Core。是否本地处理按实际端点及外联能力判断 |
| PTY 兜底 | OSC/hook 提示状态，沉默不证明退出 | 仅受限低敏任务，禁止直接授予高敏域，无法可靠输入时转人工 |

能力按平台、provider 版本、运行配置逐项验证，包括原生工具控制、文件、网络、凭据、进程树、恢复与计量。L0 未验证仅公开低敏，L1 协议受控仅受限工作区，L2 对实际隔离维度授予对应操作，L3 专用执行器与凭据代理可按域处理敏感数据。L3 能力不转交给外部 CLI。任何档位都不能靠模式切换绕过准入。

42 个预设分 Tier 1（8–10 个核心实测）和 Tier 2（声明式、按需验收），包括 Kimi、Qwen Code、DeepSeek Harness、ZCode、CodeBuddy、Trae、MiniMax 等候选。原生 subagent 在 P1 只读投影，无法关联来源的高敏动作拒绝。

### 4.2 启动与技能

启动注入 Run/Task/Dispatch 身份、spec、实际获批能力、`ask` 和 `worker_done` 纪律。身份由鉴权确定，不信任 prompt。恢复核对上下文代次、授权和工具集，必要时更新声明。`taomni-cli skills get orchestration` 返回当前版本指引。

### 4.3 Worktree 与 Checkpoint

复用 [linked_worktrees.rs](../src-tauri/src/git/linked_worktrees.rs)。P0 每 Task 独立 worktree，围栏后新尝试使用新目录。共享 checkout 仅显式低风险用途，禁止自动切分支及原地恢复。Git 元数据共享，worktree 不提供 OS 隔离。

`.taomni/worktree.json` 默认不执行 setup、不复制忽略文件。内容、来源 commit、环境和目标明确审批。每工作树独立构建目录，`shared_cache_env` 仅可指定受信缓存别名。P1 checkpoint 使用独立临时索引和隐藏 ref，遵循忽略规则，单文件默认上限 10 MB，每线程保留 50 次。有缺失或并发变化时标记部分/不一致，默认恢复至新 worktree。

### 4.4 会话移交

P1 同一授权域优先原生 fork，按 T3 Code 的移交记录区分待送达、已原生注入与已随消息发送。未证实送达禁止自动改走另一通道。换 provider 的 portable handoff 默认 16k token（可调 1k–64k）。摘要、原始请求、工具结果和省略内容检索均受目标授权。跨敏感域要求独立会话、定向核验与最小字段移交。P3 SSH 远端必须独立证明执行和撤销边界。容器/VM 只保留环境接口。

## 5. 能力底座

### 5.1 统一执行入口

工具声明保留以下字段。声明描述上限，执行器根据实际参数和资源身份提级。数据标签可并存，不对 personal、production、credential 做数值排序。

```yaml
name: db.run_sql
description: …
input_schema: {…}                      # JSON Schema (运行时强校验)
output_schema: {…}                     # 结构化返回，禁止纯文本拼接
mutability: read | reversible_write | irreversible_write
sensitivity: [workspace]              # personal / production / credential 可并存
side_effect_scope: worktree_local | host_local | remote_session | external_third_party
egress_policy: allow_cloud_llm | local_llm_only | no_llm_body   # 数据出境策略
scope_dimensions: [session, database, schema_table, workspace, path_prefix, bucket_prefix]
dry_run: supported | preview_only | unsupported
confirmation_preview_fields: [target_env, target_object, sql_or_action, estimated_impact]
approval: never | policy | always | person_only
idempotent: true | false
streaming: none | progress | output
undo: supported | snapshot | none
redaction: [password, token, …]        # 补充字段，仍须按目的地投影
timeout_ms: 30000
max_concurrency: 2                     # per-Dispatch 并发上限
rate_limit: { max_calls: 30, window_secs: 60 }
output_budget: { max_bytes: 65536, max_rows: 200, pagination: capture_cursor }
```

所有调用共享同一组检查，成本按操作选择。P0 先为编排及受控文件/命令样板实现强制部分，P1 开放业务目录。

1. 限帧、限速、传输身份检查之后，按所协商的输入 Schema 校验并限制嵌套、长度与未知字段。
2. 解析权威目标，验证调用主体、Grant 版本、范围、运行时能力、出境和信息流。云端模型接收正文即为外发。
3. 检查硬拒绝、AI 写入禁用、资源配额和实际路径访问。会话读取错误或必需绑定缺失时拒绝执行。
4. 展示变更性质与敏感标签，同时按作用域、环境、实际命令和模式计算决策。未知环境不按开发环境免批。
5. 对写和高敏读生成结构化影响摘要。预览自身受读权限、限额及脱敏控制。禁止默认执行任意 SQL 的 EXPLAIN 或仓库脚本。无可信预览的高危动作拒绝。
6. 绑定规范参数、目标版本、预览、执行人、期限和一次性决议。等待不持 DB 写锁、连接操作锁或 Vault lease。
7. 在副作用前重新验证以上事实，原子消费批准、预留配额并记录执行意图。资源变化须重新预览。
8. 在绑定对象身份的执行器中操作。数据库用可验证最小权限身份，文件使用目录或文件句柄，终端使用受管进程与环境白名单。命令和 SQL 分类仅作提示。
9. 对所有出口进行目标投影、字段过滤、秘密检测、限量和输出 Schema 校验。捕获游标按主体和资源授权，续读重新检查。
10. 持久化结果、审计和回执。响应丢失可对账，结果不明时冻结自动重放。

**Supervised 默认矩阵**。下表约束 Core 能力调用。请求同时命中多个标签时取所有约束的交集，冲突拒绝。表格中的批准要求仅在该域已准入且具备执行隔离时适用。

| 影响 | 普通工作区 | 个人数据 | 生产资源 | 凭据 |
|---|---|---|---|---|
| 读取 | 已授权且无副作用时直接读 | 审批并投影 | 审批、独立身份、限对象与出口 | 禁止向 Agent 返回值 |
| 可撤销写 | 本次审批，可限时授权普通文件编辑 | 审批草稿和目标 | 本人审批 | 禁止普通工具修改 |
| 不可撤销写 | 单次审批，外部发布须本人 | 发送与删除须本人 | 本人审批且需效果核对 | 禁止普通工具修改 |

执行命令、启动语言服务、运行仓库测试和访问网络最低按需审批的执行动作管理。未证明可撤销时按不可撤销处理。凭据代理认证有独立本人许可，不提供直接读取。邮件草稿与对外发送、生成补丁与 Git push 分拆授权。

### 5.2 能力目录与禁用清单

基线 `database/connection.rs` 有九个 engine 路径，Presto 包括 Trino 方言。HBase 是独立模块，SQLite 为内部持久化。20 份插件清单中 15 份有 host、5 份无 host。下表列出候选上限，每项均须按域准入。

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
| 终端/SSH | `terminal.run`（优先独立进程或 SSH exec，PTY 标注退出码可信度）、`read_tail`、capture 分页检索、连通性测试、端口转发（仅 `127.0.0.1` + TTL） | **现有前端回调 `run_in_terminal` 后端化**；显式环境白名单、隔离执行；生产主机写命令强制审批 |
| 文件/SFTP/FTP | `fs.list/read/write/stat/mkdir/move/delete`、`sftp.upload/download`（后端化）、传输进度流 | 根目录句柄 + 路径 Grant；覆盖需预览 diff；逐组件约束并验证实际句柄，远端独立授权 |
| 代码工作区 | `workspace.read/write/search`、文件树、多语言构建/测试执行器、SDK 探测 | 写限定 worktree 根目录；构建命令走分级与并发限额 |
| LSP / DAP | `lsp.diagnostics/symbols/definition/references/rename/refactor`；`dap.start/breakpoints/step/variables/evaluate` | 重构先 `dry_run` 预览 workspace edit diff；DAP `evaluate` 视为写/可执行分级 |
| Git / PR / CI | `git.status/diff/log/blame/commit/push/branch/stash/rebase/merge`、`worktree` 生命周期；`pr.create/list/read/comment/review/merge/checks/logs` | P1 先 GitHub（token 后端 Vault 代持）；`push/force-with-lease/merge` 强制审批 |
| 数据库 | `db.list_catalogs/schemas/tables/indexes/describe/ddl/stats`、`run_sql`、分页导出 | 专用最低权限身份 + 已验证的引擎约束；按对象限制，未通过仅固定接口；生产库写 `person_only` |
| Redis / HBase | `redis.list_keys/get/set/del`；`hbase.catalog/get/scan` | 类型化命令与服务端 ACL，禁止任意透传；生产实例写 `person_only`；大结果强制分页 |
| 搜索/本地数据 | `search.local`（FTS5 多源检索）、`history.search` | 按来源单独授权；升级替代弱正则 `safe_excerpt`，逐来源执行出口投影与限量 |
| 对象存储 | `storage.list_buckets/objects/get/put/delete`、`presign`（受限） | 凭据后端 Vault 代签；bucket/prefix 级 Grant；`presign` 仅限 GET、TTL ≤300s、`person_only` |
| 笔记/文档 | `notes.search/read/write`、`viewer.read`、`document.edit`（草稿+备份 undo）、`archive.list/extract` | 编辑走草稿备份可 undo；纯前端 `taoffice-*` 文档读取走 core `viewer` 服务，不假定有 plugin host |
| 邮件/日历/联系人 | `mail.search/read/draft/send`、文件夹、`calendar.list/create`、`contacts.search` | **P2 独立个人数据安全闸门**：文件夹/只读 Grant；`send` 强制草稿先行 + `person_only`；禁止与公网代码外发同 Dispatch 混授 |
| 浏览器 | `browser.open/navigate/snapshot(DOM)/click/type/screenshot` | **现状核实：现有 `src-tauri/src/browser/` 无 DOM 自动化能力，属 P2 独立研发项**。强制独立无登录态 `user_data_dir` 沙箱 profile + 域名白名单 + 独立安全闸门，严禁复用用户登录 Cookie |
| 截图/OCR/语音 | `capture.screenshot`（用户显式框选/指定窗口）、`ocr.recognize`、`voice.transcribe` | **P2 独立个人数据安全闸门**：`person_only`；本地 ASR/OCR 优先，默认 `egress_policy: local_llm_only` 可配 |
| 隧道/代理/本地服务 | `tunnel.list/start/stop`（TTL 自动回收）；受限 `127.0.0.1` HTTP dev server 与 cron 任务 | 禁止绑定 `0.0.0.0`；禁止启停高危本地服务；SocksCap 不暴露 |
| Vault / MFA | **无明文接口**；凭据代理持有连接；`mfa.authorize_authentication` 绑定已验证目标及认证轮次 | `person_only`；严禁向 agent 可读终端流代填密码，锁定时停止签发 |
| 通知/剪贴板写/备份/本地 LLM | `notify.send`（频率限额）、`clipboard.write_text`（显式确认目标，无读接口）、`backup.status/trigger`（无恢复/删）、`llm.chat`（本地模型） | 备份触发需审批；本地模型下载校验来源与哈希 |
| 插件系统 | `plugin.list/invoke`、`install/enable/disable` | 安装、启用及专用停用均为 `person_only`。仅在本人独占桌面会话核实未使用、已明确启用且签名匹配的原件后，按独立授权停用 [Image](taomni-agent-platform/rounds-1476-1480.md)、[Word、PowerPoint、Visio](taomni-agent-platform/rounds-2346-2350.md) 或 [PDF](taomni-agent-platform/rounds-2481-2485.md)。仅带 host 的插件走 host 通道，逐版本、逐命令映射（§5.4） |
| WSL / 串口 / nettools | Windows x64 的 `wsl.list` 仅核对本人注册名称。Linux 的 `serial.list` 仅核对本人批准的两类 USB 串口登记快照。Linux 的 `nettools.interface_summary` 仅显示本人授权的非回环接口状态计数，不作连通判断或探测 | 不启动、不连接设备或提供 Worker 读取权 |

### 5.3 Grant、数据流与审计

- `GrantSet` 包含动作、资源选择器、ro/rw、允许数据标签集合、出口集合、环境、版本、到期、父授权及上限。子授权逐项求交，父撤销/过期立即阻断子树。不能证明包含关系的选择器拒绝。普通邮箱、群组、摘要和附件同样受限。
- 同一执行上下文默认禁止高敏读取与任意外发混授。只读分析使用受限执行器。到发布域的结构化结论须本人查看具体字段和接收者后批准，建立独立会话和工作树，不带原文、历史、凭据或共享可写缓存。不得用显式 Full access 绕过。
- 凭据只供专用协议执行器使用。DLP 作为补充，取消全 Vault 明文反查和任意编码零泄漏承诺。按域限制输出到模型、文件、通知、UI、日志、预览和下一跳。
- 高风险写前记录意图，结果到达后补充目标、策略版本、预览摘要、决议与效果状态。P0 按 Run 保留最小审计，默认 90 天，删除协调消息、capture、快照和备份保留边界。不设置跨 Run 的全局 hash chain。

### 5.4 插件扩展与兼容

P2 优先在 Core 建立版本绑定的命令映射。仅签名验证通过、已启用、有 host 且显式许可的命令通过 scoped operation 执行。按 `plugin_id + version + command + operation_kind` 强制权限下限，真实名称如 `network.egress`、`vault.fixed-key`、`desktop.input`。禁止从空 permissions 推断安全。纯前端模块通过已有 Core 服务按实际解析能力开放只读子集。

[清单 Schema](../src-tauri/crates/taomni-plugin-api/schema/module.schema.json) 和 `plugin/mod.rs` 严格拒绝未知字段。现有 `plugin/download/catalog.rs` 任一最低版本不满足可拒整份目录。新增 `agentTools` 前先发兼容 Core，验证旧 Core 可继续获取适配目录，离线包和回滚保持可用。再同步 schema、Rust 类型、包验证与签名发布。若旧客户端分发无法兼容，继续使用 Core 映射。仅破坏共享协议才改 `coreApiVersion`。

## 6. 权限与审批

策略优先级为硬拒绝 → 身份与资源 → 出境与执行隔离 → person_only → 强制审批 → 受限预授权 → 模式默认。`approval:never` 不能越过前面的限制。所有新 Dispatch 默认 Supervised。

| 模式 | 生效边界 |
|---|---|
| Supervised | 仅确认低敏工作区无副作用读取可免批。写、命令与敏感读审批。允许本人限时切换单 Task 的工作树编辑模式 |
| Auto-accept worktree edits | 只自动接受已隔离根内普通文件编辑。测试需单独绑定精确执行计划和隔离条件 |
| Auto | 按确定的低中风险规则执行。不可逆写、生产、凭据、外部影响仍需审批 |
| Full access | 本人限时、仅可抛弃 worktree，硬拒绝、隔离要求、数据出口及 person_only 保持有效 |

临时批准绑定规范操作、目标对象、版本、参数、次数和期限。禁止 shell 前缀和 SQL 字符串模式授权，不可逆、高危与 person_only 禁止记住。所有受控工具在执行时强制校验，即使外部 provider 未请求权限。

桌面审批唯一可操作 owner，其他窗口显示摘要及跳转。并回主窗口延续同一请求。手机 P1 独立认证后可作答，服务端条件更新、全端消卡。默认仅人类可批准。协调者可拒绝普通请求，获用户授权可批准非本人专属动作。`person_only` 仅受信桌面或授权手机近期本人确认，禁止 CLI、MCP、IM 和离线补交。默认 300 秒过期拒绝。

## 7. Usage 子系统

Rust 统一采集实时事件与授权目录扫描。P0 先提供 Claude/Codex 基础计量和 LiteLLM 等价估算，P2 接入完整限额、跨环境合并和预算调度。

- 账本键包含 provider 实例、账号范围、session、turn、request、来源和计量类别。用执行映射关联 Task/Dispatch，不能证明时归未分配。实时 provisional 与扫描 confirmed 对账，不叠加同一笔。
- 五通道为非缓存输入、缓存读取、缓存写入、输出、其中推理。推理不得重复计算。保留 1h cache、速率档、计价模型、提供方报告值和未知标记。订阅权益、等价估算、实际账单分列。
- 逐 provider 目录 opt-in，支持自定义 home，默认保留 92 天。兼容轮转、半行、截断和跨平台文件身份。价格缓存默认 24h，展示版本、时效和缺价。未知不填零。
- P2 调度前预留预算，按账本修正，默认 80% 提醒，超限阻止新派发与恢复并通知。在途可能超支，缺失价格或计量的严格预算任务暂停。限额紧张只降速或等待，不换号。

## 8. 前端形态

[高保真原型](taomni-agent-platform/prototype.html) 可离线操作，模拟数据只驻留于页面内存。宽窗保留右侧上下文，≤1150 px 自动收起并提供运行详情，≤700 px 收件箱与详情逐页切换。沿用首页、侧栏与命令面板入口。UI 规则及状态见[详细设计 §9](taomni-agent-platform-detailed-design.md)。

- Fleet Feed 按 Run 折叠，待处理、进行中、受阻、已完成可筛选。显示父目标、下游阻塞数、Agent 和下一步。运行视图展示依赖与 Gate，保留项目、工作区、Run 和 PR 过滤。
- Thread 时间线区分模型报告与执行事实，展示权限范围、等待原因和审批预览。右侧展示运行进度、环境与用量。只读投影不复制操作入口。
- Diff 从起点 ref 比较。标注绑定不可变工作区快照、两侧 blob、路径、行段和 hunk 上下文，支持批量发回、修订对照与已阅。仅唯一匹配重锚，歧义进入 outdated。状态为 open、sent_to_agent、outdated、resolved。
- 设置管理模式、并发、深度、临时授权回收、扫描、工具白名单及预算。窗口关闭保留任务与草稿，重连按事件游标同步。

## 9. 独立 CLI 与本地 IPC

独立控制台 `taomni-cli` 同 Core 发布。worker 以验证过的绝对路径调用，人工 CLI 有独立安装与发现指引。UDS 私有父目录和 0600 socket，Windows Named Pipe 限本地登录主体、明确 DACL 并校验服务身份。`runtime.json` 原子发布 profile generation、实例与 endpoint，不存秘密。不匹配时拒绝，不猜其他实例。

角色是服务端租约。CLI/MCP 分 audience，限时、按执行代次轮换与撤销。默认不将通用 `TAOMNI_ORCH_TOKEN` 或 MCP Bearer 注入通用 shell。优先定向继承通信端点或受管本地代理，不可证明隔离时降级。相同 UID/SID、进程号和 TTY 均不能证明人类身份。

| 主体 | 上限 |
|---|---|
| worker | 本 Run 可见的 check/inbox/reply/ask/send、绑定自身的 worker_done/heartbeat、受限 task-list、仅自己进度更新、skills get。拒绝审批、Gate 决议、控制其他 worker 和管理 Run |
| coordinator | 另可在本 Run 建 Task、派发、读授权摘要、停用/围栏、处置普通 Gate，按 §6 决议。子委派须单独授予衰减权限 |
| human CLI | 经可信 UI 建立短时管理租约，观测、管理和普通审批。本人专属动作必须回到受信界面 |

支持 `--json`、`--full`、`--body-file`、`--spec-file`。变更请求必须具有稳定 request ID，CLI 首次生成并输出，重试使用 `--retry-request`。退出码、回执和过期处理见详细设计。

## 10. 自动化

P2 复用 cron 的时间计算，触发类型化请求，禁止把提示拼入 shell。定时与 webhook 按触发 ID 去重，定义时区、漏跑与重叠策略。入站监听、验签、重放和载荷限制独立管理。GitHub PR babysit 采用 T3 Code 的 30 秒待定检查刷新、2 分钟完整扫描、10 次纯评论唤醒及 8 次连续读取失败停止，额外定义游标、退避、限流与终止条件。P3 复用 IM 长连接，Who-can-ask 白名单与审批资格分开。无脚本引擎。

## 11. Mobile 与远程

P1 在现有配对与可撤销设备会话上增加编排授权、事件投影与审批。支持监督、回答、建 workspace、克隆/新建项目、commit、Hand over 与离线草稿。离线变更草稿重连先核对原目标及版本，不缓存批准。LAN/Tailscale 优先，敏感决策要求可信加密链路。P2 定时仅使用可用环境，SSH 执行依赖 P3。远程断线不推断进程结束。

## 12. 迁移与复用边界

`chat/stream/{claude_code,codex,preparation}.rs` 和 `mobile/agent_view.rs` 有明确桌面前置条件。`state/domains.rs` 持有窗口、终端 tab、实时 DB 及工作区绑定。`agent/cc_bridge/mcp_http/tools.rs` 仍有七处前端副作用调用。先替换资源所有权和审批路径，再逐条开放 headless 能力。

保留个人聊天、既有线程、审批并回和历史访问。新入口就绪后退役模拟 `agentsStore`、占位页、旧 ReAct/文本工具协议、ActionKinds 独立授权、手工摘录式 handoff 和旧步骤清单。旧记录只读导入，不伪造运行事实或有效授权。保留兼容期及数据回退步骤。

## 13. 工程约束

- Rust 2024、严格 TS、单职责，新增文件目标 200–500 行、上限 800 行。Core 与插件仅通过允许的共享 crate 和协议交互。UI 使用共享控件、双语、主题、窗口级对话框、IME 与键盘规范。
- 定价、配额、PR 轮询等出站服务支持默认 Settings 代理、独立持久化代理和绕过系统/环境代理的直连。代理失败不静默降级。下载按 artifact 唯一任务、进度恢复、取消停流、断点校验、校验和及原子替换执行。
- 变更时同步契约、核心回归、qa-ui-auto、签名来源与安装兼容。产品和发布证据见[交付计划](taomni-agent-platform/delivery.md)。设计原型不作为真实验证结果。

## 14. 分期与准入

> 2026-12-25 · 已推送 `aa0f33eb6`。Spike 部分验证，P0 尚未通过，P1/P2 有独立组件待集成。Linux 本机已验证计划、计划批注及内置只读 Git 检查。Claude Code、Codex、ACP 在 Fleet 中仍只建计划。后续按[状态与待办](taomni-agent-platform/delivery.md#progress)推进，详见[实现复核](../docs-issue/taomni-agent-platform-review-20261225.md#verified-baseline)。

### 14.0 前置 Spike（七个工作日）

只验证无窗口所有权、单槽真实 CC 交互、撤权与恢复、Windows/Linux CLI 通道。D1 状态约束，D2 headless 原型，D3 CC，D4 单槽竞争，D5 故障对账，D6 IPC，D7 协议差异与决策。[逐日命令与退出标准](taomni-agent-platform/delivery.md#spike)。

通过要求为 A 等待释放唯一槽、B 运行、提前回答不抢写、A 重新调度，真实权限往返，已失效审批不能继续，重复结算可查回执，外部结果不明不自动重放，错误实例与凭据拒绝。未取得真实 CC、Linux 与 Windows Release 匹配证据时只记录已验证部分，不能将模拟通过当成准入。数据库、终端、全出口 DLP、安装升级和完整 UI 分开验收。

### 14.1 P0

- P0a 交付最小执行授权、身份租约、独立 CLI、CC、会话与工作树所有权、调度/邮箱/Gate/审批/恢复、Usage 账本和迁移。前置验证实际文件及进程边界。
- P0b 交付 Codex 双向 RPC、明确支持范围的 ACP、Fleet Feed、Diff 标注、用量页及三端安装回归。协调者拆三个任务、权限求交、回答/批准/拒绝、第二轮修订、断线重放均须真实验证。

### 14.2 P1

业务工具开放前先做数据库与数据流验证。按域接入终端/SSH、文件/SFTP、工作区/LSP/Git、只读优先 DB/Redis、脱敏搜索、通知及受控剪贴板写。生产诊断 → 本人核验字段 → 独立代码任务 → 测试及 GitHub PR 分段验收。并行交付手机监督与干活、多模型独立 worktree 竞速、42 预设、PTY 兜底、handoff、checkpoint 和原生子任务投影。

### 14.3 P2

在凭据阻塞与预算不确定性处理就绪后开放定时、webhook、PR babysit、完整限额和委派封装。分波补全对象存储、文档、受限本地服务、本地模型，再逐域审查邮件、独立无登录态浏览器、截图/OCR/语音、MFA 代理与插件。维持 §5.2 禁用范围。

### 14.4 P3

SSH environment、Bots/IM 派活、外部 MCP。外部 MCP 只提供 Read only / Supervised，限资源、最长七天且可撤销，禁止内部编排控制。远端进程、身份、取消和断线单独准入。

## 15. 持续风险

三端 OS 隔离、真实 provider 恢复、数据库版本与连接器、同用户进程威胁、历史清理和旧 Core 目录兼容仍待实证。缺证据按操作关闭或降级，详见交付计划。禁止根据版本字符串、预设存在或单个正向演示宣称可用。

## 附录 A 契约兼容

编排 `taomni.orchestration.contract.v1`，能力 `taomni.capability.contract.v1`。CLI、技能、Core 同版本构建。Usage 与事件版本单独声明。重大版本不匹配仅返回升级指引，退役命令给出 `next`。

## 附录 B 来源与许可

本次仅引用上游。实际取用时随分发包保存完整 MIT 文本及变更清单。Orca 为 Copyright (c) 2026 Lovecast Inc.，T3 Code 为 Copyright (c) 2026 T3 Tools Inc.。原型内嵌本仓库图标和 Lucide 图形，附原许可。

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
