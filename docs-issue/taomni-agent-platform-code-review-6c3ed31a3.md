# Taomni 多 Agent 平台第四轮代码复审 · 6c3ed31a3

**Request Changes，暂缓签收。** 复核 `feat/agent-platform-design` 的 `0b80b6b0f..6c3ed31a3`，共 5 个提交、88 个文件。最后一个代码提交是 `776d1728c`。本轮已包含 P3。保留已落地的计划批准与取消、部分产物隔离、移动端授权入口和三项默认关闭开关。下列问题仍能在当前源码定位，需更正 [delivery.md](../docs-feature/taomni-agent-platform/delivery.md) §0、§0.4a、完成口径和相应 AC。

依据 [总体设计](../docs-feature/taomni-agent-platform-design.md)、[详细设计](../docs-feature/taomni-agent-platform-detailed-design.md) §3–11、[上游对照](../docs-feature/taomni-agent-platform/upstream.md) 和交付矩阵。追溯 [R3](taomni-agent-platform-code-review-0b80b6b0f.md)、[CR](taomni-agent-platform-code-review-775c4bb48.md)、[初审](taomni-agent-platform-review-20261225.md)。下文 Rust 文件默认位于 `src-tauri/src/orchestration/`，行号对应本次 HEAD。优先级表示整改顺序。

## P0　先修复授权、数据与执行边界

| 编号 | 代码证据与影响 | 修复验收 |
|---|---|---|
| R4-01 · 本地只读任务误派 | `src/components/agents/FleetTaskDetail.tsx:208–240` 对 Built-in 也显示普通批准。批准清除 planOnly 后，`dispatch.rs:74–91` 的普通领取会选中它。`supervisor_actors.rs:131–213` 将未匹配 Codex/ACP 的任务交给 Claude。用户选择本地检查却可能启动外部模型进程。 | Core 隔离 `local.inspect` 和模型调度，未知 Agent 拒绝执行。内置任务走固定只读检查，覆盖批准、取消、重启和双入口竞争，证明外部 Actor 启动数始终为零。 |
| R4-02 · MCP 秘密与还原 | `p3_external_mcp.rs:201–208` 返回原始 token，`p3_dispatch.rs:233–237` 原样透传，`dispatch_cmd.rs:66–76,596–603` 和 `scheduler.rs:64–83,109–130` 将完整结果存入 `idempotency_keys.receipt_json` 并重放。`store/mod.rs:174–186` 整库备份，`../backup/restore.rs:79–93` 做完整性检查，`p3_external_mcp.rs:276–320` 校验不绑定还原代次。备份还可能带回未过期的旧授权。 | 仅首次展示秘密，幂等重试只返非敏感元数据且不重复签发。清理历史敏感回执，撤销受影响授权。测试数据库、事件、重试及备份无明文，备份后撤销再还原，旧授权仍失效，符合 AC-17。 |
| R4-03 · 跨 Run 控制与委派 | `admission.rs:96–135` 校验调用方活跃后，对 Coordinator 的停止、放弃、回答、解门只检查角色。`dispatch_cmd.rs:332–355` 和 `dispatch.rs:635–664` 按目标 ID 操作。`scheduler.rs:259–309` 仅有父任务时检查权限子集，`supervisor_launch.rs:319–322` 从根任务 spec 认定 Coordinator。 | 在写事务内核对目标 Run、任务关系和授权。由 Core 确定父任务和角色，禁止自行创建特权根。双 Run 交叉测试确保拒绝后任务、子树、审批、问题均未改变。 |
| R4-04 · 交接收件证明 | `admission.rs:134` 对活跃 Worker/Coordinator 放行 ack。`dispatch_ext.rs:97–102`、`handoff_rt.rs:367–404` 仅比对传入线程名。`src/components/agents/FleetTaskDetail.tsx:323–340` 允许从源任务点确认。没有证明目标会话消费了对应投递。 | 绑定真实收件主体、Run、目标线程、deliveryId 和消费代次。源端、其他 Worker、旧代次和未消费消息不能置为 injected。断线重连后只投递一次。 |
| R4-05 · 工作树保全 | `worktree_mgr.rs:415–439` 先抓树再计算指纹，期间的编辑可能只被指纹记录。`:657–708` 验证 ref 存在但未核对目标树 OID。`checkpoint_git.rs:270–279` 用逐行 trim 处理 Git 引号路径并忽略删除失败，中文或含空白的删除可能漏记且仍报 Complete。 | 使用无损路径和 NUL 分隔，任何捕获失败均阻止强拆。核对保存树、ref 指向和清理前实际内容一致。覆盖捕获中修改、ref 改指、中文删除、路径空白及索引失败，未保全时留树隔离。 |
| R4-06 · SSH 远端执行与停止证明 | `service.rs:543–555` 特殊分支跳过通用幂等处理。`p3_dispatch.rs:38–88` 接收请求方指纹、epoch 和停止证明，`p3_ssh_env.rs:273–311,416–450` 本地写 running/live，再按 verified_stopped 标记回收。未见实际 SSH 启动、远端状态查询或租约续期。 | 由受信传输取得主机身份，绑定受限账户、根、活跃 dispatch 和租约。远端执行幂等，断线或到期不能重派，只有核对同一远端执行的可信停止结果才可回收。接通前保持关闭，禁止合成成功。 |

## P1　补齐真实执行与结果

| 编号 | 代码证据与影响 | 修复验收 |
|---|---|---|
| R4-07 · Fleet 目标与 DAG | `src/components/agents/FleetNewRunModal.tsx:22–29` 默认 workspace。`service_client.rs:109–115` 默认无仓库，`supervisor_launch.rs:399–460` 找不到 Git 时创建空目录。`plans.rs:63–105` 保存完整目标，但 `supervisor_launch.rs:319–335,499–510` 只传标题，分析标题截取 48 字，实施与验证标题不含目标。各阶段仍从原 baseRef 建树，验证看不到上游未合并修改。 | 代码 Run 解析授权仓库并固定批准的 OID，失效时明确阻止启动。向每阶段提供完整任务、上游结果和指定产物。用长目标的末尾条件驱动改码，验证阶段读取实现产物，去掉修改必须失败。修订任务同样验证。 |
| R4-08 · Actor 失败与只读约束 | `cc_actor_tests.rs:359–375` 实机测试关闭两个生产参数，生产 `supervisor_actors.rs:201–210` 全开。`cc_frame.rs:245–282` 和 `codex_actor.rs:675–695` 提供失败原因，`supervisor_events.rs:102–129` 一律按空闲处理，`mailbox.rs:312–356` 只释放前台槽。只读授权也没有改变 Codex 的固定 workspace-write 配置。 | 同一生产启动计划验证握手、只读和审批。区分认证失败、失败、中断、等回答与正常结束，覆盖无 worker.done、Actor 仍驻留及后续退出，检查可恢复状态、预算和清理。 |
| R4-09 · 用量与预算 | `supervisor_events.rs:66–84` 将显示名作为 provider 和 model，固定 default 账号。扫描端 `usage_scanner.rs:352–359,467–475` 用 claude-code/codex，`usage_ledger.rs:400–452` 精确匹配。预留键 `dispatch.rs:112–116,193–200` 为 turn-1、resume-N，Claude 的 `cc_actor.rs:327` 用 turn-epoch-seq。未命中的有标签费用在 `budget_store.rs:581–605` 可按 0 结算。 | 统一提供方、账号和真实模型标识，保存预留与原生回合、请求的关系。以实际 Actor 事件和扫描解析器验证双向乱序、多轮、混合无标签用量、重启和迟到更正。每笔只计一次，各预算作用域结算总额与账本一致，未知不得作零。 |
| R4-10 · 竞速模型与回滚 | `races.rs:189–239` 把模型名写入 agent_id，逐个创建 Git 分支与工作树。生产 `supervisor_actors.rs:131–213` 只按名称选适配器，Codex 传 model=None。中途失败时 SQLite 回滚不撤销已创建的 Git 对象。 | 显式解析并传递 provider/model，记录实际模型，拒绝未知选项。验证同提供方不同模型和三模型竞速，第二项创建失败后仅清理本轮新建且安全的资源，保留已有成果。 |
| R4-11 · 外部 MCP 服务 | `ExternalMcpServer::start_loopback` 唯一调用在 `p3_mcp_tests.rs:218`。`p3_external_mcp.rs:354–386` 注册自定义 `/mcp/v1/call`，请求为 tool/args。`:549–608` 写提案只检查 Run 白名单及若干非空字段，未核对路径根及任务、派发的归属。 | 接入运行时启停和独立标准 MCP 协议，补授权管理、撤销和状态展示。测试初始化、工具发现与调用、只读、跨资源拒绝、过期、锁库、本人审批后重新鉴权及关闭释放监听。 |
| R4-12 · IM 与配置入口 | `../mobile/im_adapter/actions.rs:319–367` 只转 dispatch，旧 approve/reject 仍走原会话。`p3_im_bridge.rs:248–280,330–359,375–427` 先返回去重缓存再查策略，默认目标 im-workspace，普通审批仅见 Core 分支。`src/components/agents/FleetP3ControlsSection.tsx:22–77` 只有三开关。 | 提供可操作的 SSH 注册、IM 策略和模板绑定、MCP 授权管理。通过可信适配器接入普通审批，保持既有命令兼容。策略撤销后重放不得返回旧业务数据，验证来源、派活与审批名单分离、本人动作拒绝和目标仓库绑定。 |
| R4-13 · 域能力 | `admission.rs:107–135` 未放行 Worker/Coordinator 的 domain.execute。`domain_exec.rs:150–157,208–212` 的 SSH/SFTP 和 LSP 固定不可用，`:282–291` 通知仅限流和返回 sent。`domain_dispatch.rs:226–239,412–431` 数据库仅接 SQLite，搜索使用请求语料。`domain_auth.rs:96–145` 缺失或读取授权失败时可沿用 requested_scope，缺工作树时可回退请求根。 | 先使权限与目标缺失时默认拒绝，再通过受控入口逐域接入。按 AC-11/19 列出真实可执行、仅探针、未实现及外部阻塞。以目标端副作用、取消和拒绝验收，禁止虚报发送成功。 |

## R4-14　验证与交付证据

- 本轮独立运行 Node 22.22.0、pnpm 10.30.0 下的聚焦 Vitest，6 文件 62/62。62 条 Wire 静态检查、`git diff --check 0b80b6b0f..6c3ed31a3`、`dev_contract.py --base aa0f33eb6 --head 6c3ed31a3`、`qa_ui_auto.audit --gate` 通过，已生成 032/033 的 native-release 计划。未重跑 Rust、全量构建、浏览器、原生、跨进程或托管工作流。
- 内存 SQLite 取源码 SQL 做了三组局部验证。普通领取对 Built-in 在 planOnly 清除前后由 0 变 1。幂等表写入含虚构 token 的响应后查询能原样读回。账号、会话、分类及请求相同时，分别用 Claude Code/claude-code 和 Codex/codex 匹配均为 0，统一名称后各为 1。实验只证明相应查询行为。
- 已核对本地 `qa-ui-auto-report` 中 Linux browser `receipt-run-20261225-225654-885760657` 和 native `receipt-run-20261225-230110-836727581` 的汇总与产物摘要。分别 27/27、11/11，失败及跳过均为零，64+108 个所列产物的 SHA-256 全部相符。原生路径为 debug 构建。未独立证明构建与 Git SHA 的绑定，不能代替托管 release 证据。
- `TC-AGENT-032` 验证开关及面板，`033` 验证批准、取消与卡片消失。`src-tauri/tests/integration/orchestration_fleet_entry.rs:25–98,129–138,242–271` 使用 Python 模拟两种供应商，直接写文件并调用 worker-done。`dispatch_all_commands_tests.rs:96–138` 的全命令循环仍以空参数与拒绝为主。保留这些测试，补合法主体成功结果、跨 Run 负例、真实生产入口、下游产物与失败恢复断言。缺依赖不得计为实测通过。
- 按 [AGENTS.md](../AGENTS.md) 和 [qa-ui-auto](../.agents/skills/qa-ui-auto/SKILL.md) 同步用例、策略、依赖、目录和 UI 规则。本地只跑允许的单元、静态、契约、格式、依赖与构建。浏览器、原生、集成、跨进程、真实安装与权限验证等留给获授权的托管流程。逐项保留修改、回归、提交和证据，区分未实现、未接入、待运行与 BLOCKED。
- 继续 TASK-25/26、三端原生与窗口/IME、ui-contract 和完整 crash-regression、登录模型双回合与账单、其余七类数据库、受控 SSH/IM/MCP 联调、PR 长跑、签名安装升级与 G1–G11。缺凭据、环境或授权时写明解除条件。未经单独授权不推送、不触发远端、不发布、不向真实外部对象发信或写入。

---

## 第四轮复审整改台账（R4-01～R4-14 · `6c3ed31a3..HEAD`）

> 严格执行“先写暴露缺陷的回归测试确认 RED → 修复源码 → 本地允许范围校验 GREEN”流程；遵循 `AGENTS.md` 与 R4-14 边界：本地仅执行单元、静态、契约、格式、依赖、构建与托管计划检查，**未推送远端、未触发 GitHub 工作流、未发布、未向真实外部对象发送消息或写入**。历史 `776d1728c` 下的本地 Linux 浏览器/debug 原生回执**不作为**本轮修改后当前 `HEAD` 的托管 release 执行证据。

### 分阶段本地提交

1. `87457c3de` — `fix(orchestration): resolve R4-01..R4-04 Built-in isolation, MCP secret/restore safety, cross-run authority, and handoff proof`
2. `991f4f6e8` — `fix(orchestration): harden worktree preservation and real russh SSH transport (R4-05, R4-06)`
3. `289c3ae44` — `fix(orchestration): close Fleet DAG flow, actor classification, usage reconcile, and race rollback (R4-07..R4-10)`
4. `f500a4eb0` — `fix(orchestration): wire external MCP lifecycle/JSON-RPC, IM policy/approval, P3 UI, and fail-closed domains (R4-11..R4-13)`
5. `ccdb76bb2` — `test(orchestration): strengthen positive/cross-run & DAG tests, fix MCP active flag, and sync QA cases (R4-14)`
6. 本文档收尾提交 — 同步本整改台账与 `docs-feature/taomni-agent-platform/delivery.md`

### 逐项整改与回归证据

| 编号 | 提交 | 根因修复与生产入口 | 回归测试（先红后绿） | 本机状态 / 剩余待办与 BLOCKED |
|---|---|---|---|---|
| **R4-01** | `87457c3de`, `ccdb76bb2` | `supervisor_actors.rs::resolve_provider_model` 拒绝 `Taomni Built-in`（`ScopeDenied`）与未知 Agent（`InvalidInput`，移除回退 Claude）；`dispatch.rs::claim_in_run` 物理隔离 Built-in 与模型领取；`plans.rs` 禁止 Built-in 走 `run.approve(approve)`（保留 `cancel` 与 `local.inspect`）；`FleetTaskDetail.tsx` 对 Built-in 隐藏 `fleet-plan-approve`；同步 `TC-AGENT-033`。 | `r4_p0_tests::r4_01_*`、`FleetP0bFeatures.test.tsx`、`orchestration_fleet_entry.rs`（`orchestration_r4_long_objective_dag_artifacts_builtin_isolation_and_recovery`） | Rust 单测与 Vitest 已过；集成测试已编译待托管 CI 运行；`TC-AGENT-033` 待三端托管 `native-release` 运行。 |
| **R4-02** | `87457c3de`, `ccdb76bb2` | Schema 升级至 **v6**（`store/schema.rs`）；`dispatch_cmd.rs::sanitize_receipt_for_idempotency` 写入 `idempotency_keys.receipt_json` 前剔除 `token`/`tokenOnce`/`secret`，原始令牌仅内存中一次性返回；`p3_external_mcp.rs` 绑定 `created_generation` 并在 `list_external_mcp_grants` 补齐 `active` 字段；`store/mod.rs` 启动清理历史敏感回执与撤销泄漏授权、换代失效并清理+`VACUUM` 备份；`backup/restore.rs` 对 `databases/orchestration.db` 做只读 schema 校验。 | `r4_p0_tests::r4_02_*`、`dispatch_all_commands_tests::r4_14_*` | Rust 单测已过（含库/事件/重试/备份零明文与还原换代失效）；真实升级/还原安装包矩阵待托管 CI。 |
| **R4-03** | `87457c3de`, `ccdb76bb2` | 新增 `authority.rs` 在事务内核验 `resolve_bound_caller`、`is_task_in_subtree`、`verify_actor_controls_{task,dispatch,question,gate}`、`verify_mail_recipients_in_run`；`scheduler.rs::create_task_for_principal` 限制特权根仅限 Human 创建，Coordinator 子任务由 Core 强制绑定父任务、子树与 `worker` 角色；`supervisor_launch.rs` 读取权威 `t.role`；同步修正 `listener_win.rs` 测试主体角色。 | `r4_p0_auth_handoff_tests::r4_03_*`、`dispatch_all_commands_tests::r4_14_*`、`listener_win::tests` | Rust 单测全绿（双 Run 交叉拒绝后目标状态/版本零变化）；跨平台托管实跑待授权 CI。 |
| **R4-04** | `87457c3de`, `ccdb76bb2` | `admission.rs` 拒绝 Desktop Human 调用 `handoff.ack`；`handoff_rt.rs` 绑定 `deliveryId` 并在 ack 时核验活跃收件主体、Run、目标线程（禁止源端/旁观者）、精确 `deliveryId`、`consumerGeneration` 以及 `deliveries.attempt > 0 && acked_at IS NOT NULL`；`FleetTaskDetail.tsx` 移除源端伪 `fleet-handoff-ack` 按钮；同步更新 `TC-AGENT-031` 与 `feature-list.md`/`testid-catalog.md`。 | `r4_p0_auth_handoff_tests::r4_04_*`、`FleetP0bFeatures.test.tsx` | Rust 单测与 Vitest 已过；`TC-AGENT-031` 待托管浏览器实跑。 |
| **R4-05** | `991f4f6e8` | `checkpoint_git.rs` 与 `worktree_mgr.rs` 全程启用 `-c core.quotePath=false` 与无损 NUL 分隔路径解析（`parse_nul_paths`/`parse_porcelain_z_paths`），索引删除失败显式入 `skipped`；增加捕获前后指纹比对（捕获中漂移转 `Inconsistent` 并隔离）；`safe_cleanup` 严格校验 `rev-parse(artifact_ref^{tree}) == saved_tree_oid`、指纹一致与 `compute_live_worktree_tree_oid == saved_tree_oid`。 | `r4_p0_worktree_tests::r4_05_*`（覆盖中文与空白删除、ref 漂移、捕获中修改、不可读文件） | Linux 真实 Git 仓库 Rust 单测已过；Windows/macOS 文件系统语义待三端托管 CI。 |
| **R4-06** | `991f4f6e8` | 新增 `p3_ssh_transport.rs`（`RusshRemoteTransport`，在 `check_server_key` 提取真实服务端 `SHA256:...` 主机指纹，支持密钥认证与远端 exec；未配置传输凭据时 fail-closed 返回 `ToolUnavailable`，严禁合成成功）；移除 `p3_dispatch.rs` 幂等旁路与调用方自报指纹/epoch/verifiedStopped 信任，异常提前返回必清 `in_flight`；指纹不匹配先提交 `frozen = 1`；`p3_ssh_env.rs` 与 `dispatch.rs` 按 DB 权威 epoch 与过期租约阻断重派；补齐 4 条线命令至 **66 条**。 | `r4_p0_worktree_ssh_tests::r4_06_*`、`p3_tests::task24a_*`（真实回环 `russh::server`） | 回环真实 `russh` Rust 单测全绿；真实跨机外部 SSH 服务器演练 **BLOCKED**（缺目标服务器与授权）。 |
| **R4-07** | `289c3ae44`, `ccdb76bb2` | `plans.rs` 在 `run.plan` 固定 `runs.{pinned_repo_root,pinned_base_commit}`，批准时若 `baseRef` 漂移拒返回 `PreviewStale`；新增 `supervisor_context.rs` 对代码任务缺失/非法仓库直接阻止启动（不再静默建空目录），加载上游 `task_deps`/`originTaskId`/`parent_task_id` 保存的 `worktree_artifacts` 并用 `git read-tree --reset -u` 物化到下游工作树，构造未截断 `RUN_OBJECTIVE` + 上游结果 + `REVIEW_ANNOTATIONS` 启动简报；`dispatch.rs::record_start_failure` 对永久配置错误直接置 `failed`；`diff_review.rs` 修订任务继承固定仓库/提交与完整目标；`FleetNewRunModal.tsx` 与 `orchestrationStore.ts` 移除虚假 `"workspace"` 默认值并同步 `TC-AGENT-001/017/021/026`。 | `r4_p1_exec_tests::r4_07_*`、`orchestration_fleet_entry.rs`、`FleetInteractions.test.tsx` | Rust 单测与 Vitest 已过；集成测试已编译待托管 CI；QA 用例待托管运行。 |
| **R4-08** | `289c3ae44` | `supervisor_actors.rs` 提取生产共享启动计划构造器 `build_claude_launch_plan`（`permission_prompts_host=true`, `restricted=true`, 只读时加 `--disallowedTools Edit,Write,NotebookEdit`）与 `build_codex_launch_plan`（无 `worktree:write` 时 `sandbox="read-only"` 并传 `model`）；`cc_actor_tests.rs` 实机测试切换复用生产构造器；`cc_actor.rs`/`codex_actor.rs` 在驻留 EOF 时发送 `ProcessExited`；`supervisor_events.rs`/`supervisor.rs` 区分 `auth_required`/`failed`/`cancelled`/正常驻留与后续退出。 | `r4_p1_exec_tests::r4_08_*` | Rust 单测已过；已登录云端 Claude/Codex 两回合出码 **BLOCKED**（缺有效账号凭据）。 |
| **R4-09** | `289c3ae44` | `usage_ledger.rs` 增加 `canonical_provider_instance` 统一 `Claude Code`/`claude-code` 与 `Codex`/`codex`；修复 `codex_actor.rs` 响应处理在读取后续通知前同步更新 `thread_id`/`active_turn_id`；提取 `budget_reconcile.rs` 持久化 `reservation_turn_links`（`native_turn_id`/`native_request_id`），逐轮精确核销且 `missing_price` 保持 `unknown`（绝不作零），覆盖多轮、双向乱序、混合无标签用量、重启与迟到更正。 | `r4_p1_usage_race_tests::r4_09_*`、`budget_store`、`usage_ledger`、`usage_scanner` | Rust 单测全绿（账本与各预算作用域总额精确一致）；已登录云端双源账单实测 **BLOCKED**（缺账号）。 |
| **R4-10** | `289c3ae44` | `races.rs` 在任何 Git/DB 变更前预校验全部参赛模型（`resolve_provider_model`），持久化显式 `providerInstance` + `modelId` 并传递至 Claude/Codex(`thread/start.model`)/ACP，使用唯一参赛者预算域，中途失败仅回滚本轮新建的 `(worktree_path, branch)`，完整保留仓库已有分支/工作树。 | `r4_p1_usage_race_tests::r4_10_*`（同提供方不同模型、三模型竞速、中途失败安全回滚） | Rust 单测全绿；真实多模型云端竞速 **BLOCKED**（缺账号）。 |
| **R4-11** | `f500a4eb0`, `ccdb76bb2` | 新增 `p3_external_mcp_rpc.rs`（独立轻量运行时 `ExternalMcpRuntimeHandle` + `CancellationToken`，停止/Drop 释放监听端口；标准 MCP JSON-RPC 2.0 `/mcp`：`initialize`/`notifications/initialized`/`tools/list`/`tools/call` + `/mcp/v1/call`；加固 `supervised.propose_write` 核验任务/派发/根归属与 `resolve_contained_path`，`supervised.apply_approved_write` 重新鉴权锁库/开关/令牌/授权/作用域后原子落盘）；接入 `service.rs` 与 `service_client.rs` 启停生命周期与 `remote.settings_update` 联动；修复 `list_external_mcp_grants` 补齐 `active`。 | `r4_p1_p3_domain_tests::r4_11_*`、`p3_mcp_tests::task24c_*`、`FleetP0bFeatures.test.tsx` | 回环 JSON-RPC `/mcp` 与前端单测全绿；外部第三方 MCP 客户端跨端联调 **BLOCKED**（缺外部客户端/跨端托管环境）。 |
| **R4-12** | `f500a4eb0`, `ccdb76bb2` | `p3_im_bridge.rs` 增加 `template_repos` 持久化绑定（移除虚假 `im-workspace`），将开关/策略/频道/发送人/模板校验前置到 `p3_im_deliveries` 去重缓存之前（撤销重放不泄漏旧回执）；`mobile/im_adapter/{commands,actions,fleet_actions}.rs` 新增 `fleet-approve` 接入 `im.ingest(approve)` 并保持既有 `approve`/`reject` 兼容；新增 `FleetP3SshPanel.tsx`/`FleetP3ImPanel.tsx`/`FleetP3McpPanel.tsx`（含一次性令牌条、撤销与实时状态，符合 `UI-STANDARD.md`）并同步 `TC-AGENT-032`。 | `r4_p1_p3_domain_tests::r4_12_*`、`p3_tests::task24b_*`、`mobile::im_adapter::commands_tests`（8/8）、`FleetP0bFeatures.test.tsx` | Rust 单测与 Vitest 全绿；`TC-AGENT-032` 待托管运行；真实外部 IM 租户收发联调 **BLOCKED**（未获外部发信授权与测试租户）。 |
| **R4-13** | `f500a4eb0`, `ccdb76bb2` | `dispatch.rs::claim_in_run` 铸造权威 `grants` 记录；`domain_auth.rs` 在查询报错或缺失有效授权/工作树时严格 fail-closed（`orch.error.grantRequired`，禁止沿用 `requested_scope` 或回退调用方 `requested_root`）；`domain_dispatch.rs` 中 `search.local` 基于授权目录经 `ignore::WalkBuilder` 真实遍历磁盘文件（忽略调用方 `corpus`、跳符号链接与 `.git`、脱敏），`notification.send` 持久化并发射真实 `domain.notification` 总线事件；按 AC-11/19 在 `delivery.md` §0.5 诚实分类真实可执行/仅探针/未实现(`ToolUnavailable`)/外部阻塞。 | `r4_p1_p3_domain_tests::r4_13_*`、`dispatch_all_commands_tests::r4_14_*` | Rust 单测全绿；其余 7 类数据库与未接通域适配器状态已诚实标注于 `delivery.md`。 |
| **R4-14** | `ccdb76bb2`, 文档提交 | 补强 `dispatch_all_commands_tests.rs` 合法主体成功状态变更与跨 Run 负例断言；补强 `orchestration_fleet_entry.rs` 长目标尾部驱动 DAG 产物传播、Built-in 零外部启动与永久失败恢复；同步 7 条 `TC-AGENT-*` 用例、`feature-list.md` 与 `testid-catalog.md`；严格按 `AGENTS.md` 执行本地允许验证并生成 9-shard `native-release` 托管计划；全面更正 `delivery.md` §0/§0.4a/§0.5/§3/§4。 | 见下方本地允许验证回执 | 本地允许校验全绿；浏览器/原生 QA、集成实跑、跨平台/IME、`ui-contract`、`crash-regression`、签名安装包与 G1–G11 待授权托管工作流执行。 |

### 本轮允许范围内本地验证汇总（对应提交 `ccdb76bb2`）

- **Rust 单元测试与集成编译检查**：
  - `(cd src-tauri && cargo test --locked --lib orchestration)`：**113 passed, 0 failed, 9 ignored**（9 项 `#[ignore]` 为需外部环境/实机探针或 `TAOMNI_QA_CLI` 的显式 opt-in 测试，未计入本轮免外部通过）
  - `(cd src-tauri && cargo test --locked --lib mobile::im_adapter::commands_tests)`：**8 passed, 0 failed**
  - `(cd src-tauri && cargo test --locked --lib runtime::bootstrap::tests)`：**14 passed, 0 failed**（与 `orchestration` 重叠 5 项，去重合计 **135 passed, 0 failed, 9 ignored**）
  - `(cd src-tauri && cargo test --locked -p taomni-cli)`：**5 passed, 0 failed**
  - `(cd src-tauri && cargo test --locked --test integration --no-run)`：**0 errors**（集成测试编译验证通过；实际运行留待托管 CI）
  - `rustfmt --edition 2024 --check`（本轮 `6c3ed31a3..ccdb76bb2` 全部修改 Rust 文件）：**0 diff**（注：全仓 `cargo fmt -- --check` 存在 `src/backup/`、`src/browser/`、`vendor/` 等本轮范围外历史格式差异）
- **前端与静态/契约/构建校验**：
  - `pnpm exec vitest run src/components/agents/__tests__ mobile-web/src/OrchestrationPanel.test.tsx mobile-web/src/InstanceView.test.tsx src/stubs/mobileStub.test.ts`：**6 文件 64/64 passed**（含 `FleetP0bFeatures` 9/9）
  - `pnpm test:tools`：**229/229 passed**（4 项 Windows 专属跳过）
  - `node scripts/check-orchestration-contracts.mjs`：**66 条线协议命令**跨 Schema / Rust / TS IPC / `taomni-cli` 同步通过
  - `pnpm check:refactor`：**921 原生命令、274 facade 导出、29 字面事件、990 实现模块边界、6,810 文件 ≤ 800 行、Desktop UI lint 零例外基线**
  - `pnpm build`：`tsc -b` + `pnpm check:refactor` + `pnpm build:mobile` + `vite build` 全部退出码 0
  - `git diff --check`：**0 错误**
- **QA 契约、静态审计与托管计划（仅规划就绪，不充当执行凭证）**：
  - `dev_contract.py --base aa0f33eb6 --head HEAD`：通过（137 product files, 8 QA case files, 3 focused test files）
  - `qa_ui_auto.audit --gate`：通过（1,363 用例、0 错误、5,491 controls、`catalog: up to date`、无覆盖回归）
  - `qa_ui_auto.ci plan --scope selected --case-ids "TC-AGENT-001..033,TC-WS-011,TC-MOBILE-003" --native-release`：生成 9 个三端托管 shard（`linux`/`windows`/`macos` × browser + native release shard 1/2），待授权推送后于 GitHub Actions 执行。

### 剩余未闭合 / BLOCKED 清单（需外部条件或授权）

1. **三端托管 QA 与集成测试运行（BLOCKED：未获推送与触发远端工作流授权）** — 需授权推送并运行 `qa-ui-auto-platforms.yml`（`TC-AGENT-001..033`、`TC-WS-011`、`TC-MOBILE-003`、`ui-contract`、完整 `crash-regression`、`native_release=true`）及 `cargo test --test integration orchestration`（含 Windows Named Pipe/AppContainer/NSIS 与 macOS WKWebView/AppKit/IME 实机矩阵）。
2. **已登录云端模型两回合出码与双源账单对账（BLOCKED：缺可用云端账号凭据）** — 需提供有效 Claude Code / Codex 测试账号于受信环境实测两回合出码、拒绝无副作用及实时+JSONL 账单对账。
3. **其余 7 类数据库只读资格证明（BLOCKED：缺一次性服务端实例与凭据）** — PanWeiDB、Oracle、SQL Server、StarRocks、ClickHouse、Presto/Trino、HBase 缺本机/托管服务端实例，当前默认锁定关闭自由 SQL 查询。
4. **真实外部 SSH / IM / 第三方 MCP / GitHub PR 长跑联调（BLOCKED：缺测试目标环境、凭据与外发授权）** — 需独立测试 SSH 主机与密钥、测试 IM 租户与发信授权、外部第三方 MCP 客户端及授权 GitHub 仓库 PAT。
5. **三端签名安装包、升降级回滚与模块化发布门禁 G1–G11（BLOCKED：需远端签名密钥与发布流水线授权）** — 需经授权运行 `release.yml` / `release-modules*.yml`、`core-only` 与 `full` 双 profile `crash-regression`（含 G5 `TC-RDPS-PERF-01-performance-budget` `modular_rdp_p95=true`）并逐门禁归档原始回执。
