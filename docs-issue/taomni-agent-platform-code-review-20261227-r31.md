# Taomni Agent 平台 R31 评审整改

基线 `5a22afdd4`，本地 `feat/agent-platform-design`。依据 R30 审计、设计 §5.2–5.4 / §6–11 / §14.0–14.3 与 TASK/AC；旧批准、旧账本、旧预览及外部结果不得被恢复为新权限。

| 评审项 | 实际变更与回归 | 剩余限制 |
|---|---|---|
| R31-01 | `dispatch_recovery.rs`、`grant_lineage.rs`、`dispatch.rs`：被放弃 attempt 和 Grant 子树同事务撤销，队列任务取消、活动 descendant 请求停止，历史 fenced 祖先亦不准入；保留正常完成父级后合法异步委派。`supervisor_loop.rs` 检查实际活动主体及停止路径；新增 `grant_lineage` 回归。 | 真 Provider 活动子树跨进程停止、恢复及退出证明待托管；不将请求停止当成确认退出。 |
| R31-02 | `scheduler.rs` / `delegate_mcp.rs` 统一普通 Coordinator 子任务创建和 MCP 委派入口，继承/收窄父祖预算，预留与任务创建/授权关联原子提交；旧委派在实际 claim/resume 重新核验。新增 `delegate_mcp` / `r31_budget_tests` 回归。 | 实际计费身份与真实 Provider cap 仍受 R31-07 / R32 限制。 |
| R31-03 | `service.rs`、`store/mod.rs` 取得 writer 后取时，正式域执行、审批和结果释放重新核验 Grant/祖先/票据；cron 与 webhook 重新读取当前 slot/时间窗及预算条件。新增 writer 等待到期回归（`r31_authorization_tests.rs`）。 | 已开始的长时间外部副作用仍由各域取消和效果对账协议处理，不能仅由时间校验保证真正回滚。 |
| R31-04 | `tests/integration/orchestration.rs` 用每分钟 Cron 及实际绑定预算；保留过去槽显式 `Conflict` / `orch.error.cronNotDue` 反例。成功请求由 Core 在写者内计算当前槽，断言活动 Run overlap 被跳过。 | 集成仅在获授权的托管 CI 实际执行，本机只编译。 |
| R31-05 | `dispatch_recovery.rs` / `scheduler.rs` 显式重试可重开 settled Run，产生新 attempt，不恢复原授权；frozen/archived 保持只读；`FleetTaskDetail.tsx` 明示重开及归档限制，浏览器 fixture / `FleetFrozenRun` / TC-AGENT-015 扩展回归。 | 换代冻结 Run 的独立重新授权 UX 仍待开发，不允许简单恢复。 |
| R31-06 | `FleetRunTools.tsx` 注册 recurring trigger 提交预算域、估算和模式；Core 验证绑定 Run/trigger、模式与实际可用余额，未知进入 `BlockedBudget`；浏览器 fixture 不假装实际执行；TC-AGENT-035 与 Vitest 新增负例。 | 实际付费身份和严格 cap 必须进一步验证。 |
| R31-07 | `budget_scope.rs`、`budget_store.rs`、`run_budget.rs`、`automation_loop.rs` / `webhook_delivery.rs`：生产解析 provider、Core 执行环境、Run、周期键和已绑定预算，禁止以请求自报 accountScope 排除限额；未知账户对可能适用的账户策略保守执行，自动化遇到账户身份未验证则阻塞。增加多维/虚假身份、周期的回归。 | **部分实施**：没有实际 provider-attested 付费账户租约、多账户真实 invoice/精确归属。不得称为真实多账户计量或全量完成。 |
| R31-08 | `budget_reconcile.rs` / `budget_store.rs` 统一未启动预留的原子释放、核销和受阻任务唤醒；claim 回收失效、终态和永久不可调度的任务预留。增加取消后同域阻塞任务可继续的回归。 | 真实际费用与在途未知支出不能被归零或释放为未启动。 |
| R31-09 | `pr_poll.rs` / `pr_revision.rs` / `dispatch_ext.rs` / `automation_loop.rs`：恢复及消费绑定新鲜成功远端读取和计划 revision，不在未轮询、读错、限流或 head 改变后继续消费旧计划。 | 真实 GitHub 受权凭据长跑与 10/8 终止策略托管证据欠缺。 |
| R31-10 | `domain_download.rs` 校验已完整 partial，处理标准 HTTP 416，摘要失败仅在同一来源/代理策略下有界安全重启；保持取消、无覆盖和最终完整校验。新增完整 partial、416 解析、摘要错误回归。 | 依旧是实际底层传输，不是完整模型管理/下载 IPC 或 UI；可信 manifest 摘要欠缺。 |
| R31-11 | `mobile/orchestration_clone.rs`：由 Core 独立持有后台作业、稳定 operation ID、完成/取消/未知状态，受管进程树、超时和设备代次复核，私有暂存无覆盖发布，以及持久幂等 fence 和发布 marker；移动端对原作业轮询、取消和状态展示。 | 三端实际 process containment / Git 安装路径与 Windows ACL、网络停止、重新启动后的未知结果核对仍需托管验证；未知不自动重放。 |

## 验证边界

二次独立复审补充：旧组合预算键的内嵌周期截止同样约束历史记录；实时 session 冻结未验证的关联标签，canonical usage 拒绝跨 dispatch 挪用费用记录，保留人工导入与合法同一 dispatch 的对账。手机 clone 后台取消按 Core 生成的精确 nonce 绑定，禁止省略取消 operationId，排队时间计入超时，暂存清理失败显式回报。上述防护不等于已获得 Provider 付费账户身份或三端进程隔离实证。

本轮严格仅本地 unit、contract、static、format、build；integration 仅编译。实际 browser/native、跨进程 QA、外部账号与签名验收均需同 SHA 的托管回执，不予签收；未推送或触发远端、不发布、不使用个人凭据。所有未实施业务域继续保持原 fail-closed 边界，P3 不扩展。

具名测试结果和剩余工作包见 [R31–R39 台账](../docs-feature/taomni-agent-platform/rounds-31-39.md)。

R31 实际 checkpoint `7ae287b53`，测试编译修正 `753ce1e95`，实际回归失败后修复 `0091d7a55`；修复后定向 Rust 23/23，后续最终开发源码再通过 30 项非重复定向 Rust unit（包含 R31/R32/R34/R36）。初次合并回归 211/3/11 保留，D5 原跨进程用例留托管复测。R31-04 integration 编译通过，实际执行无当前 SHA 托管证据；R31-07 无供应商付费账户证明，保持部分实施。上述结果不构成 P0/P1/P2 完成签收。
