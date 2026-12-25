# Taomni Agent 平台 v1.2 实现复审与交互回归

2026-12-25 · 分支 `feat/agent-platform-design` · 设计基线 `761d44aac` · 评审提交 `62e9420dc`、`6c3c96a27`、`88b8ac3a1`

> **交接更新**。修复已随 [aa0f33eb6](https://github.com/engcapa/taomni/commit/aa0f33eb656291870e03faee9660c0caff7df30c) 推送。以下至「本机执行结果」为修复前基线。参见[修复后复核](#verified-baseline)与[后续 TASK、验收状态和交接提示词](../docs-feature/taomni-agent-platform/delivery.md#progress)。

**No-Go。不能按 P0 交付，更不能认定全量完成。** 仅考虑本机产品链路就有三个阻断点。用户能创建计划，找不到把它启动并回收的运行循环。审批、Gate 和授权交集的反例在 Rust 单测中可重现。桌面复用样例 Diff、估算用量和本地状态，界面能报告尚未发生的成功。

不把 Windows/macOS 实机、签名以及真实供应商、IM、GitHub 联调列为本轮拒收理由。下文以 [详细设计](../docs-feature/taomni-agent-platform-detailed-design.md)、[交付验收表](../docs-feature/taomni-agent-platform/delivery.md#test-cases)、[固定版本上游对照](../docs-feature/taomni-agent-platform/upstream.md) 为准。Orca O1–O9、T3 T1–T11 是行为对照，未在本轮运行上游。文中简写 `orch/` 指 `src-tauri/src/orchestration/`，`ui/` 指 `src/components/agents/`。产品行号取自被审 HEAD。

## 【阻断】

| 编号与位置 | 发现、证据和后果 | 具体修复及验收 |
|---|---|---|
| B1 · §2、4、5、7，AC-02/03/09，O1–O5、T1 · `src/stores/orchestrationStore.ts:161–206`、`orch/service.rs:435–456`、`orch/dispatch.rs:76–125` | 点击 Dispatch Run 只建 Run 和固定三项任务。唯一生产 `claim_next` 调用来自显式 `worker.claim`。领取分配 worktree/grant 标识并写 `starting/prepared`，没有真实 worktree 创建、provider 启动和监听。`mark_dispatch_active`、`on_provider_idle`、`confirm_stop` 在编排路径没有生产调用。`adapters.rs:94–190` 解析 RPC 和协商能力，未驱动两回合。 | 先关闭默认入口或明确仅可草拟计划。由唯一 writer 驱动 claim、隔离目录、一次提交、事件消费、停止与结算。先在托管隔离环境用确定性本地 provider 做一槽两任务，记录进程、路径、磁盘变更、问答轮转、拒绝零写、最终槽数，再接各协议。 |
| B2 · §6.2、9，AC-07，T9 · `src-tauri/src/commands/orchestration.rs:15–20`、`orch/contract.rs:184–195`、`orch/approval.rs:188–235,284–302` | 桌面主体带真实 channel，但决策只比较请求自报的 `expectedOwnerLabel` 与数据库，快照暴露同一值。非 owner 的模拟桌面主体提交成功，返回 `allowed`。批准后消费只查状态和未消费，过期仍成功。两条 Rust 回归均失败。这里验证的是服务层，未证明任意原生窗口都可调用 IPC。 | 从可信调用窗口解析 owner，绑定 ownerRevision、attempt epoch、预览和一次性凭据。换窗、并回、锁库时废旧。在执行事务中再次检查目标、权限、有效期和消费状态。补 detached 实窗、主窗关闭、旧窗口迟到、并发相反决策，计数最多一次效果。 |
| B3 · §4.1–4.2，AC-02 · `orch/gates.rs:77–115`、`orch/dispatch.rs:32–59,76,134–146` | 新任务只排除 `open`，deny 变 `denied`、迟到点击变 `expired` 后均能领取。两条负例失败，对照组 allow 只领一次通过。恢复队列未查 Gate，新 ready 始终先返回，持续新任务可饿死已回答任务。 | 统一首次和恢复准入，在同一提交中确认所有生效 Gate 均明确通过，拒绝/超时有独立阻塞或终结迁移。用共同排队顺序或有界轮转，测单槽持续入队、重复回答和新 Gate。 |
| B4 · §5.2、6.1，AC-06 · `orch/policy.rs:114–139,153–200`、`orch/scheduler.rs:338–359` | 不同 worktree 根求交得到 `None`，路径检查只在根与目标同时存在时执行。不同 Vault 代次直接取最大值，旧父权限可能被当作新代次。子任务仅写入 requestedScope，未看到运行时授予时强制求交。新增权限测试直接断言交集不能扩大父权限。 | 区分无路径约束、受限根、空集。根冲突或代次不符直接拒绝。文件动作强制携带目标，并在持有安全目录句柄时完成实际打开。每次委派与消费均由 Core 验证有效授权。 |
| B5 · §4.3、7、8，AC-05/09/10/12，O7、T3–T8 · `ui/FleetTaskDetail.tsx:24–32,121,323–355`、`src/stores/orchestrationStore.ts:240–311`、`ui/FleetUsageView.tsx:12–51` | 桌面每项任务都展示同一支付回调。发送标注、解决、批准移交和核对结果只改 Zustand，刷新后会出现服务状态与本地确认冲突。零尝试任务也出现 24,000 输入 token 和 $0.1258，预算写死为 $1。用户可能依据伪数据批准改动或决定重试。 | 样例只留预览夹具。真实视图由不可变 blob、锚点、投递回执、效果账本和 Rust 用量投影驱动。无数据展示未产生或不可计量，未确认不显示成功。用接收者计数、刷新及重启核对结果。 |
| B6 · §3.2–3.3、11.1，AC-04 · `src-tauri/crates/taomni-cli/src/main.rs:93–148,165–167,274–312`、`orch/ipc.rs:198–249,290–321`、`orch/service.rs:403–538,587–609` | CLI 依赖 discovery 与监听端点，未查到生产 bind/accept、写 discovery 或转入 envelope 的链路。令牌接受 argv；校验传入空的最小 epoch。stop、claim、done、gate、mail 的命令分支未统一绑定主体与目标归属。当前是服务设计缺口，未认定已有可连接的未授权端点。 | 先在命令入口落实默认拒绝、角色与 run/dispatch/mailbox 归属、当前 epoch 及撤销，再启监听。使用受控管道交付短期凭据，禁止 argv。托管 Linux 上验证双 profile、错误主体、重启后旧租约和正常收发。 |
| B7 · §4.3–4.5，AC-05，O2、O5 · `ui/FleetTaskDetail.tsx:86–88,156–165`、`orch/dispatch.rs:557–618,674–705`、`orch/effects.rs:161` | `EFFECT_UNKNOWN` 仍显示 Retry。后端按失败状态直接清空当前 dispatch、清零失败计数并排队，不要求进程退出、worktree 可用及效果核对。取消则按整个 run 撤授权，并未按子树处理。恢复函数只有测试调用。 | 未核实先冻结，确认结果、退出和目录隔离后才能显式重试。取消按目标子树撤销，独立兄弟仍可用。启动先恢复未决效果再允许调度，验证终止前后同一操作的实际执行次数。 |

## 【重要】

| 编号与位置 | 发现、证据和后果 | 具体修复及验收 |
|---|---|---|
| I1 · §4.1、9，AC-02/08 · `src/stores/orchestrationStore.ts:169–206` | 第二、三步从可选结果取依赖，前项失败可退化成空依赖。第三项响应完全忽略。逐项注入冲突，三次均关窗且不报错，前两次仍发足三次请求。 | 用单一带请求 ID 的计划事务，或保留可恢复草稿并在任一步失败时停下。重新提交复用已有身份。检查无孤儿、无错误解锁，保留目标和失败原因。 |
| I2 · §3.1、4.3、11，AC-01/05/17 · `src-tauri/src/state/core.rs:47–56`、`orch/service.rs:58–64,357–380,640–654`、`orch/scheduler.rs:55–136,338–375`、`orch/dispatch.rs:81–112` | writer 忙或持久层失败会另开内存服务，用户看到成功但状态可丢失。先写幂等占位，校验或授权失败后不清理。相同非法请求第一次 InvalidInput，第二次 Conflict。任务更新、dispatch 插入、事件和幂等回执有多个提交点，部分事件错误被丢弃。 | 第二实例只读/转发或显式不可用。纯校验前置，业务变更、序号、事件与回执同事务。外部效果另走持久 intent 与核对。注入各提交点错误，核对无悬空 running、无长期 in_flight 和无重复副作用。 |
| I3 · §3.2、9，AC-05/08 · `orch/service.rs:187–217`、`src-tauri/src/commands/orchestration.rs:18–21`、`src/stores/orchestrationStore.ts:107–152`、`ui/AgentsPlatformView.tsx:18–38` | 刷新反复创建订阅，卸载只解绑选中事件。桌面直接 emit 命令结果，未接有序投影。延迟快照实测水位从 13 回退到 12。历史问题与审批按 taskId 首条匹配，可遮蔽当前尝试。 | 每窗口一个订阅，卸载和过期响应均释放。依 generation、序号和刷新代次拒绝旧响应，断档补拉。按活动 dispatch、revision、状态定位卡片，历史只读。 |
| I4 · §3.1、9 · `orch/store/mod.rs:36–79`、`src/stores/orchestrationStore.ts:275–283` | 打开库固定上限 3，写失败仍返回成功，前端直接回填本地值。真实临时 SQLite 写 2 后重开读到 3。 | 在迁移后加载并校验设置，写成功后再更新内存，UI 以服务回执为准。覆盖写失败、取消、刷新和跨进程重启。 |
| I5 · §9.1–9.2，AC-07/08 · `ui/FleetTaskDetail.tsx:70–105,201–216,239–253,369–382` | 相反审批按钮在请求中仍可点，未保存批注随任务切换串到另一目标。回答缺少提交快捷键，批注使用单行 input。 | 按票据统一 busy。按 profile、task、dispatch 和 review snapshot 保存草稿与范围，切换时按 UI-PAT-06 处理。使用多行编辑器，Ctrl/⌘+Enter 仅本编辑区触发，组词期间忽略。 |
| I6 · §9 DEC-05，AC-08，O6 · `src/components/sidebar/AgentsSidebar.tsx:46–55`、`ui/AgentsPlatformView.tsx:20–26,145–184`、`ui/FleetFeedList.tsx:17–34,48–85`、`orch/gates.rs:235–268` | 侧栏发 runId，视图只接 taskId。列表依赖预览 uiKind，原生快照未输出此字段，运行中待审批可能不进待办，失败项可能显示 Working。视图没有用户选定的运行上下文右栏及窄窗替代入口。 | 以实际票据和状态构建统一投影、消费 runId 并同步选中项。按 1280×800、1150、800×600 和 ≤700 宽度验证右栏、折叠入口、草稿、焦点与审批目标。 |
| I7 · §3.2，AC-03/04 · `contracts/orchestration.v1.schema.json:6–28`、`orch/schema_export.rs:11–31`、`orch/service.rs:174–181,381–639` | 入库 schema 有命令枚举，导出器仅有 defs。worker.start、review.send、usage.summary、capability.invoke 等无分发实现；agent.catalog、platform.probe 又不在枚举。握手仍宣布 reviews 和 usage。 | 从同一张已实现命令表导出 schema、客户端类型和 capabilities。CI 重生零差异，每命令有授权、解码、成功与拒绝向量。 |
| I8 · §5.2、6.3–6.4、10，AC-06/11/14/15/19 · `orch/policy.rs:37–68`、`orch/executor.rs:32–90`、`orch/domain_gates.rs:19–39,60–100`、`orch/automation.rs:80–90` | 发现 bwrap 和内核开关就标记隔离支持。过滤器在无动态模式时不保留尾部，内置敏感标记分块识别不可靠。数据库只组合调用方传入的三个布尔值，插件表和自动化去重是局部对象。没有从这些函数到真实连接、插件生命周期或持久任务的交付证据。 | 探测结果绑定实际执行环境并做隔离负试验。过滤器统一所有模式的保留窗口，检测前不外发待判定内容。DB 按连接器和账号核验，未知能力禁用。去重持久化，插件停用撤销未消费资格。 |
| I9 · §9，AC-08 · `src/stubs/commands/orchestration.ts:119–141,234–257,317–325`、`src/stores/orchestrationStore.ts:262–274` | 预置五项含 T-146，下一编号按长度仍得 T-146。实测 8 行只有 7 个 ID，React 报重复 key。未实现的命令统一回成功空对象，stop/retry 不会改变投影，前端又忽略错误。仅为浏览器夹具和 UI 消费问题，不能推断 SQLite 主键也重复。 | 从已用 ID 分配新值。按真实状态机模拟停止、确认退出、再试。未支持命令返回明确错误，前端保留原目标并显示可恢复错误。 |
| I10 · §11，AC-01/17 · `orch/store/mod.rs:117–193`、`src-tauri/src/state/core.rs:47–56`、`src-tauri/src/runtime/shutdown.rs:167` | 有备份和旧线程迁移函数，在本次产品改动中未找到启动迁移、还原前冻结、备份纳入和 profile 开关联动。仅关闭服务不足以证明旧数据安全。 | 入口默认关闭。绑定 profile 生命周期，升级两次验证无重复历史，损坏记录隔离，恢复后重新授权。加入真实旧聊天与新入口共存回归。 |

## 【建议】验收顺序和仍需核实的边界

1. **先固定不能发生的事。** B2–B4、B7 和 I2 的负例转绿前，不扩大本地 IPC 或敏感执行权限。审批消费、Gate 准入、真实进程退出和外部效果核对应各有独立事实。权限测试仅运行规则函数，未执行任何跨目录写或外发。
2. **再接首条真实链路。** 按 [交付计划 §2.1](../docs-feature/taomni-agent-platform/delivery.md#packages) 从 Home 提交，驱动三个独立 Task，包含一次询问、拒绝、允许、两轮真实 Diff、用量核对和重启。用本地可复制夹具计数，禁止用 preview 状态代替接收方记录。对照 O1–O4 看回执和重投，O7 看重锚，T6–T8 看使用量去重及不可计量分类。
3. **【需核实】原生可达性。** 在隔离 QA build 创建同一审批的主窗和分离视图，记录 Tauri 权限、实际调用窗口、owner 代次与效果数量。验证非 owner 看得到但不能决策。Rust 的模拟主体反例不能替代原生权限检查。
4. **【需核实】视觉与输入。** 托管 browser 和 native 分别跑 DEC-05 尺寸、双语、两端字号、两主题。录制焦点、原生输入法和快捷键投递。现有 022 验证 Web 键盘语义，不能证明 OS 输入。完整工作流还缺运行详情侧栏、空/过期预览、停止中的真实进程、审批移交、执行后 receipt、真实工作树及断线重放的测试入口。
5. **【需核实】运行环境。** 按 AC-01/03/04/05/11/17，在 GitHub 托管任务绑定当前 SHA，记录无窗口状态、双 writer、真实 CLI、故障恢复、受限数据库的负向写入计数与旧库迁移。未接入的适配器、连接器和外部域标明不可用。此要求不改变原 P0–P3 分期。

## 本次新增验证

交互用例沿用 F-WS-6 和 TC-AGENT 命名。原有 `TC-WS-011` 继续验证导航和命令面板。`TC-AGENT-001` 保留原步骤，额外检查表单焦点、精确目标、批注内容和返回选择，修正原来对执行、持久化与计价的过度声明。`001` 至 `022` 合计 44 项需求、215 处显式断言（不含运行时错误断言）。其中 17 条仅 browser、4 条仅 native、1 条双模式。没有把这些用例直接计为交付表中 `TC-ORCH-*` 的完成证据。

| 用例尾号 | 模式 | 检验内容与局限 |
|---|---|---|
| 001 | 双模式 | Home、新建、批注状态、槽位与用量导航。样例标注仅验证显示，接入真实 Diff 后应换为受控变更夹具。 |
| 002–003、009、018 | browser | 启动卡和侧栏、表单预览、取消回焦、组合筛选、空结果、键盘切页、跨 Run 切换。 |
| 004–006、022 | browser | 两条互斥审批路径、人工确认信息、空白答复、原文回显、待办移除、编辑器提交快捷键。 |
| 007、016 | browser | 逆向 Shift 选区、普通点击重置、多草稿、批量发送、跨任务隔离、单条解决。 |
| 008、019 | browser / native 分案 | 清空重填、取消与已保存状态、刷新重新打开、下调上限不挤掉运行项。 |
| 010–012、014–015 | browser | 移交范围、确认/失败核对、未核实不允许 retry、停止后重试与兄弟任务。缺真实 worker 和效果回执。 |
| 017 | browser | 创建后身份唯一、预置发布任务和新分析互不污染。 |
| 013、020–021 | native | 重启同一 profile 后核对任务与槽位，三个计划项分别可选，切页保留选择，两入口取消无残留。 |

### 本机执行结果

| 检查 | 结果与证据范围 |
|---|---|
| `pnpm exec vitest run src/components/agents/__tests__` | **12 通过，13 失败**。原 6 条通过。[新增 19 条](../src/components/agents/__tests__/FleetInteractions.test.tsx) 中 6 通过。失败覆盖两处编辑器提交、相反审批按钮、跨任务草稿、旧票据优先、未知结果重试、重复 ID、三次建任务失败注入、水位回退、退订和合成费用。旧票据测试刻意改变返回顺序，验证客户端与顺序无关。 |
| `cd src-tauri && cargo test --lib orchestration` | **28 通过，9 失败**。原 27 条通过，新增 10 条中批准只领取一次通过。[spike.rs](../src-tauri/src/orchestration/spike.rs#L436) 的非 owner、消费过期、拒绝和过期 Gate、配置重开与失败重试 6 条失败。[policy.rs](../src-tauri/src/orchestration/policy.rs#L246) 两条交集失败，[executor.rs](../src-tauri/src/orchestration/executor.rs#L179) 内置标记分块失败。 |
| `pnpm exec tsc --noEmit`、`pnpm check:refactor`、`git diff --check` | 通过。918 个 native 命令契约和 UI lint 通过不代表运行链路打通。 |
| `cargo fmt -- --check` | 全仓失败，涉及 55 个文件，与设计基线至当前工作树的改动文件交集为空。改动的三个 Rust 文件单独 `rustfmt --edition 2024 --check` 通过，未改动无关格式。 |
| qa-ui-auto development contract | 仅检查已提交 `761d44aac...88b8ac3a1`，46 个产品文件、2 个 QA 文件、1 个聚焦测试文件。未提交新增用例另做目录审计、步骤引用和选例检查。 |
| `python -m qa_ui_auto.audit --gate` 与 `ci plan --scope selected --native-release` | 目录 1,352 条，0 用例错误，相对基线无回退。按 001–022 和 WS-011 选例，每平台含 Agent browser 18 条、native 5 条。选例不证明执行。 |
| 实际浏览器 / 原生 | **本轮未执行。** 既有本机报告最后一次 001、WS-011 两种模式通过，只对应旧版步骤。未推送、未触发远端 CI，无本次 GitHub 收据。首次托管验证要另含 ui-contract、crash-regression 和匹配的原生 release。 |

本轮仅新增评审、测试与 QA 元数据，保留失败断言，未修改产品行为。测试失败数包含同一问题下的不同场景，不能当作独立缺陷计数。

---

<a id="verified-baseline"></a>
## 修复后复核 · aa0f33eb6

以上为修复前基线，保留原始失败数和对应反例。以下记录复核 [v1.2 详细设计](../docs-feature/taomni-agent-platform-detailed-design.md)、[HTML 原型](../docs-feature/taomni-agent-platform/prototype.html)、[交付计划](../docs-feature/taomni-agent-platform/delivery.md) 与 [Orca / T3 行为向量](../docs-feature/taomni-agent-platform/upstream.md) 后的实际范围。

**可以在 Linux 本机验收计划、计划评审和显式只读 Git 检查。P0 整体仍为 No-Go。** 选择 Claude Code、Codex 或 ACP 只会创建计划。选择 Taomni Built-in、填写绝对仓库路径和基线后，可以从任务详情显式启动本地检查。程序不执行项目命令，不向外部模型发送仓库内容。新建时的读权限上限、检查前固定的真实提交和任务完成状态可以分别核对。

### 修复追踪

| 原问题与设计 | 变更与证据 | 尚未覆盖 |
|---|---|---|
| B1、I1 · §4–5、7 | `orch/plans.rs` 的 `run.plan` 在同一事务内建 Run、三项任务及依赖。`orch/local.rs` 按选中 Run 领取，使用私有裸库和三个 detached Git worktree，检查树对象、暂存区和检出文件。每次记录真实工作树、所有者和提交，跨重试禁止混用不同基线。完成后清理临时目录、结算 Run 和槽位。`TC-AGENT-020/023` 和真实 Git 单测检查范围、工作目录和未提交内容。 | 仅支持本地完整的 SHA-1 仓库。通用 provider 调度与无人值守回收尚缺。只读检查不会运行项目测试或生成代码补丁。 |
| B2、I5 · §6.2、9 | `approval.rs` 绑定活跃 Dispatch、epoch、实际桌面调用窗口、版本和预览，消费前再次查有效期和归属。`FleetApproval` 缺失有效预览、窗口不匹配或到期时不提供可用的批准操作。决定与执行回执分开显示。`004/005` 覆盖两个结果，组件与 Rust 测试覆盖相反决策、过期、换窗、恢复代次。 | 真实多窗口归属迁移、Vault 锁定时撤销、实际业务执行器的最终授权校验。 |
| B3、B7 · §4.1–4.4 | `dispatch.rs` 首次领取和恢复都要求 Gate 通过，恢复队列按等待顺序竞争槽位。`mailbox.rs` 校验当前问题、答复者、截止时间与非空回答。`store/mod.rs` 重开时隔离遗失的进程，关闭未消费审批，保留未核实占用。`effects.rs` 不重放已派发的未知效果。`011/012/014/015` 加持久重开与早答单测。 | 进程确实退出需要独立证据。失联进程的自动识别、接管和人工释放资源仍缺生产闭环。 |
| B4、I8 · §5.2、6 | `scheduler.rs` 每级限制子请求范围，`policy.rs` 根冲突或 Vault 代次不同清空可用动作。`executor.rs` 保留内置标记扫描尾部，清理内存。探测出工具不代表文件系统和网络隔离通过。 | 未接入通用 OS 强隔离、完整输出缓冲与业务授权管道、真实数据库只读连接、插件撤权及代理。不能据此开放高敏工具。 |
| B5、I9 · §7–9 | `review.annotate/send/discard/resolve` 绑定任务和快照，批量入邮箱与状态变化在同一事务，失败批次回滚。`026` 重启验证已撤销草稿消失、已发内容和行号保留。桌面评审文档为 `plan.json`。新建任务在两端均评审自己的计划。仅浏览器预置任务使用支付示例，样例以外的未支持命令返回错误。费用显示识别零价和缺价，保留定点金额。 | 真实代码 Diff 的两侧重锚、修订回传、送达与已读确认、供应商用量采集和合并、受控跨域发送。 |
| B6、I7 · §3.2–3.3 | `listener.rs` 在 Linux 提供私有 UDS、同 UID 验证、帧上限、超时和发现记录回收。`admission.rs` 在幂等查询前检查角色、Run、Dispatch、任务与 epoch。真实 CLI 进程用私有 stdin 传租约，测试错误租约、跨 Dispatch、正常提问与撤销。Rust 导出器和命令准入共享命令表，回归比对仓库中两份 Schema。 | 该测试由测试宿主签发租约。生产 provider 启动器的租约下发、其他平台传输、安装器和从 Schema 自动生成完整 TS 类型尚缺。 |
| I2、I3、I4、I10 · §2–4、11 | 持久化或 writer 锁失败时服务禁用。普通命令在事务中写幂等回执、投影和事件，提交后发布持久事件。恢复保存的并发上限。客户端释放失效订阅，拒绝水位回退，profile 切换清理草稿和弹窗。`008/013/019` 验证设置和重启。 | 桌面仍以快照刷新为主。还缺订阅长连断点续传、完整旧数据导入与备份还原、无窗口完整生命周期、多实例和发布验证。 |

### 原型逐项核对

| 原型操作 | 当前结果与检查 |
|---|---|
| 从 Home、侧栏和命令面板进入 | `TC-WS-011`、`001–003`、`018`、`021`。收件箱复用可调整的工作台侧栏，按 Run 分组。用量页的侧栏可选择运行返回任务。支持分支、Agent、任务、`repo:` 仓库过滤和 Esc 清搜索。 |
| DEC-05 审批时核对上下文 | `024/028`。1280×800 保留右栏，1150px 收起。800×600 核对收件箱、正文和详情入口的实际位置。700px 及以下返回列表，保留目标和未提交文本。右栏展示任务、前置依赖、项目、基线、模式、权限与用量，本地计划在启动检查前即可核对完整提交。 |
| 任务线程、变更、标注 | `007/016/025/026`。支持 Shift 正反向选行、草稿撤销、批量发送、解决和切换视图保留草稿。计划仅显示当前状态和证据，尚无真实 provider 多轮时间线。 |
| 问答与恢复 | `006/022/027`。编辑区换行、组合键提交、未授权读者、运行详情切换与用量返回。`010–012/014` 验证样例移交和核对界面。原型的模拟调度、模拟修订和模拟外发不能作为生产回执。 |
| 并发与计价 | `008/009/013/019` 和组件测试。空白、非整数和越界值禁止保存。展示本地时区、七个日历日、四个独立通道、已知估算及缺价项。缺少观测日期的任务不按更新时间归入当天。时间区间切换、真实来源筛选和价表刷新尚缺。 |

本轮保留桌面标准控件、全局导航、应用主题和窗口布局。原型中的演示开关、模拟事件和静态数据没有接入原生环境。上述证据不覆盖未列出的 AC，特别是 AC-03、AC-10 至 AC-19 的外部集成或发布验收。

### 本轮复测中追加的修复

- **计划与检出。** 单独的 `inspection_pins` 表在 SQLite v2 中保存真实路径和提交。仅主窗口可发起内置 Git 读取。解析提交在 writer 事务外进行，固定值与 Run、Task、幂等回执一同提交。首次领取前再解析，任何路径或提交变化都要求新建计划，原计划保持零次尝试。测试先移动 HEAD，再用原请求 ID 确认仍得到旧 Run，另建计划后才能检出新提交。以 `88b8ac3a1` 版建库脚本另做一次临时库实测，连续两次打开 v2 保留旧计划，不推断其基线，旧程序重新打开 v2 会拒绝。此验证只覆盖编排库。
- **浏览器与原生评审一致性。** 新建计划此前沿用了预置任务的支付示例。`001` 在两个模式都检查 `plan.json` 和刚输入的目标，再实际发送、解决并检查批注正文。示例代码仅供浏览器预置任务演示。旧版浏览器兼容路径仍逐项建任务，原生 `run.plan` 走事务。
- **DEC-05 与 I6。** 原先恰好 700 px 时返回按钮和列表同时出现。统一单页边界为小于 701 px，`028` 核对 1151、1150、800、700 等临界值与同一草稿，`024` 核对 1280×800 和窄窗。浏览器 1151 px 时实测右栏宽 230.19 px，1150 px 时收起，详情按钮宽 92 px。
- **T6 与 AC-10、14。** 按原型输入 27,300、缓存读 12,000、缓存写 3,800、输出 4,800，原先右栏显示 32,100。修复后右栏和按 Agent 统计均为 47,900。`009` 检查七天统计、已知估算 $0.6400 和缺价时的总额占位。按本地日历日归桶，不使用当前任务更新时间填充历史。预算单测覆盖同一轮重复预留、金额冲突、重复结算、未知结果和溢出。预算账本当前仍是内存组件。

### 与交付表的差距

| 设计验收项 | 本地证据边界 | 仍需验证或接入的实际链路 |
|---|---|---|
| AC-01、02、04、05 | Rust 调度和恢复、独立 CLI、本地 SQLite 重启、站内任务状态 | 第二 OS 主体、多 profile 并行、无显示恢复、外部进程接管、事件断流补齐 |
| AC-03、06、07 | 协议样例、权限单测、浏览器审批和问答 | 主力驱动连续两轮、原生工具拒写、真实窗口转移与凭据撤权。接入前只保存外部 Agent 计划 |
| AC-08、09 | 实际入口、布局、问答草稿、批注、计划快照和本地独立检出 | 浏览器已测英文浅色小字及中文深色大字。原生多语言、系统 IME 与平台快捷键矩阵、真实文件修订和重命名回流仍待验证 |
| AC-10、14 | 计价与预算单测、浏览器用量向量 | 真实日志扫描、轮转去重、价表与订阅来源、预算持久化和后台任务 |
| AC-11 至 13、15 至 19 | 部分命令门禁与模拟交互 | 多引擎验证、真实跨域交付、移动端、插件发布、远端通道、升级和备份全流程、断点恢复与业务执行器 |

交付计划中的 `TC-ORCH-*` 为拟定场景。此处只引用实际注册的 `TC-AGENT-*` 和 `TC-WS-011`。未用局部测试替代完整验收。


### 最终本机验证

测试执行于 `feat/agent-platform-design` 提交前的工作树，随后以 `aa0f33eb6` 提交。报告根目录为 `/data-raw-ssd-512g/temp/agent-review.oKGA8g/`。本地用例集从 1 条 Agent 案扩展到 29 条，合计 58 个需求检查点组、326 个显式断言，另有运行时错误检查。`TC-WS-011` 单独验证入口。按模式计数时同一条跨模式用例会执行两次。

| 检查 | 结果 |
|---|---|
| `cargo test --locked --lib orchestration -- --include-ignored` | 45 通过，0 忽略，过滤其他 2,536 条。`TAOMNI_QA_CLI` 指向本地编译的独立 CLI。构建并发为 1，Core 测试包关闭调试信息和增量编译。`rust-complete.log` |
| CLI 与临时库 | `taomni-cli` 单测 4/4。旧库升级与拒绝降级额外验证 1/1，见 `cli.log`、`upgrade.out`。升级验证脚本仅在临时目录 |
| `pnpm exec vitest run --maxWorkers=1 src/components/agents/__tests__ src/components/tao/home` | 8 个文件 60/60。`usage-before.log` 保留计量反例。`vitest-verified.log` 为最后一次结果 |
| 类型、契约、构建 | `pnpm exec tsc --noEmit --pretty false`、`pnpm check:refactor` 通过。918 条原生命令、模块边界、文件大小及 UI 空例外基线通过。`native_build.py` 完成移动前端、桌面 QA 前端及独立调试应用构建 |
| 格式 | `git diff --check`、改动文件 `rustfmt --edition 2024 --check` 通过。全仓 `cargo fmt -- --check` 失败，55 个文件与 `761d44aac` 至本次工作树的改动无交集，见 `fmt-global.log` |
| qa-ui-auto 静态检查 | 已提交范围及工作树 development contract 均通过。`audit --gate` 通过，1,359 条用例、0 错误，无覆盖回退。全目录仍报告 10 个孤立选择器。`plan-final.json` 为 001–029 与 WS-011 的选例计划，计划中的 release 要求未在本地调试构建中验证 |
| Linux 浏览器 | `browser/run-20261225-101324-731029822` 23/23，`browser/run-20261225-102210-040083134` 1/1。`029` 从设置实际切换英文浅色 10px 和中文深色 18px，确认目标路径、批准和拒绝按钮、上下文，标题对比度分别为 16.30∶1 和 12.70∶1 |
| Linux 原生 | `native/run-20261225-102306-540461064` 8/8，`com.taomni.app.qa` 调试构建，独立 Xvfb 会话和数据目录串行执行。包含真实 SQLite、IPC、两类重启、固定基线和独立 Git 工作树 |

三份 `summary.json` 的源码和运行器摘要一致且运行期间稳定。按 `plan-final.json` 逐项核对 Linux 的 24 个浏览器和 8 个原生用例 ID、用例摘要、退出码与夹具，0 失败、0 跳过、0 漏跑。按 `runner_receipt.json` 复算 144 份产物的大小和 SHA-256，原生二进制摘要与构建记录一致，见 `final-receipts.log`。源码摘要 `720b96b7595b7cdfbbf082124da3fad66085c11adf5e3fbb6a817e70bb0d4865`。

验证结束后已将 4 个提交一次推送到 `origin/feat/agent-platform-design`。本报告未收录托管 CI 结果。未执行完整 `ui-contract`、`crash-regression`、原生 release、Windows/macOS 实机、签名发布及外部服务联调。以上是本机选定用例的证据，不能据此关闭所有交付门禁。
