# R40–R43 · Agent 平台独立复审整改

基线 `bc6e0b9d5`，本地分支 `feat/agent-platform-design`。依据总体设计 §3–7/§10–11、详细设计 §3–6/§8.2/§10–11、TASK/AC、R31–R39 台账及本轮十项复审要求。以下为本轮源码整改与证据边界，不替代 P0–P2 准入。

| 项目 | 根因及生产整改 | 回归与剩余边界 |
|---|---|---|
| R40-01 | 取消计划与执行失败的历史语义混用；保留取消来源及未批准执行的持久否决，在重试、调度、Run 重开和 UI 投影统一检查。 | `r40_authorization_tests` / lifecycle、FleetFrozenRun、TC-AGENT-015；保留已批准执行的合法新 attempt 与权限收窄；独立运行 Rust 发现失败结算的旧 lineage 仍有效，保留失败断言并补修非成功结算、启动失败、supervisor 非正常结算的事务撤回与历史失败授权拒绝。 |
| R40-02 | 请求进入 writer 前的授权观察不能代表实际事务时刻；共享 guard 绑定请求 epoch，writer 内重新读 Vault/frozen，重点纯状态命令提交前复核；保留紧急停止和撤销。 | R40 writer 等待和换代回归、既有外部效果对账路径；真实跨进程撤销与外部副作用停止不能仅凭原子标记证明。 |
| R41-03 | 设备回复能力和已经发出的请求未绑定同一授权代次；实际 PWA 请求、设备锁内权限交集及 Core 内部幂等身份绑定。 | 移动前端 epoch 红/绿测、设备与路由独立回归；真实设备、加密链路和托管证据仍开放。 |
| R41-04 | 历史 clone 回执与当前授权代次混同；在当前有效授权下核对同一设备、同一操作及目标的历史回执，未知不自动重放。 | 保留操作身份、发布事实及未知状态独立；真实 Git 进程跨三端退出与重启核对仍需托管。 |
| R41-05 | 手机工作区变更必须在受管阶段复查实时 Vault 并处理取消与发布；复用受管过程与授权围栏；已有 Vault 的短子进程 admission 与发布采用 CoreOperationPermit.with_current 原子门禁，Vault permit 先于设备锁取得；空 Vault 使用真实共享 profile lease 排斥并发初始化，保留非秘密本地工作区兼容。 | 核对 Create/Clone/Commit 真实入口、运行与最终分发；实际 OS 进程树、Windows ACL、Git 隔离、未初始化 Vault 的初始化并发仍需托管验证；未知提交结果不自动重试。 |
| R42-06 | 触发时的预算判断未能约束实际执行；持久化自动化资金身份、每轮上限与模式，在 claim/resume 事务复核实时策略、来源和资格。 | `r42_trigger_claim_*`；尚无真实供应商付费账户证明及供应商硬 cap，不将自报身份或预留当成实际账单。 |
| R42-07 | Cron 的资金身份与原 Run 生命周期耦合；独立 `trigger:<id>` 政策及周期管理，旧绑定不静默转移债务。 | `r42_independent_cron_budget_renews_after_original_run_settles`、FleetBudgetCycles、TC-AGENT-035 R11；历史触发器需要明确管理或重新注册。 |
| R42-08 | 授权围栏、退出事实和费用对账未分开；按实际预算作用域判断未决 actor，可信历史退出记录与真实受管退出凭证独立持久化，未知费用继续保留。 | `r42_unrelated_historical_fence_does_not_block_budget_renewal`、`r42_verified_fenced_exit_and_cost_reconciliation_are_independent`；缺失可信退出证明或未结费用时保留受影响预算阻塞。 |
| R43-09 | 网络请求在写者外完成，结果发布必须绑定尚有效的路由和请求；持久化路由 revision、refresh generation，提交前复核请求 epoch、当前路由及授权，拒绝过期响应；renderer 忽略迟到响应。 | 价格路由和 Vault 回归、store 响应乱序红/绿测、TC-AGENT-030 R5。全局 Settings 代理单独变更而无新价格请求的路由版本化仍需进一步统一。本地回环 HTTP 迟到响应回归已纳入 Rust 测试；完整托管并发取证仍开放。 |
| R43-10 | 同版重复刷新覆写历史有效区间；v16 保持版本和各观察窗口不可变、分离当前刷新指针，规范账本绑定首次窗口，结算复核同一窗口和金额。 | 实际 SQLite 源码隔离红/绿测、同毫秒刷新、时钟回拨、v16 迁移及备份恢复回归；旧库只保留可证实的窗口，不能重建过去被覆写的区间。 |

## 边界及交付状态

本轮不执行远端 push、GitHub Action、发布、真实外部对象消息或写入。浏览器 fixture、单元与隔离 SQLite 仅说明覆盖的本地行为；编译不能替代实际原生执行、安装、升级、签名或真实账号验证。所有 TASK/AC 仍按最终审计判定。受阻的检查与可实施开发缺口分别记录，不以默认放行、填零、降级来源或自动重放替代证据。

具名验证和后续状态见 [R40–R43 开发台账](../docs-feature/taomni-agent-platform/rounds-40-43.md)。

## 验证结论（合并快照）

最终定向 Vitest 55/55，完整前端 build 与 Rust tests 编译均成功，工具合同测试 230 通过；全量 Vitest 9102 passed / 2 failed / 23 skipped，基线 `bc6e0b9d5` 精确源码快照复现同一 AsrPanel 和 FeishuAdapterSettings 代理测试失败。检查和托管执行证据分开记录，见开发台账。

Core 实际单测已经覆盖 R41（5/5）、R42（5/5）、R43 价格账本（11/11）与刷新请求（4/4），含本地回环 HTTP 并发、备份恢复、历史回执、独立预算和迁移；空 Vault 真共享/独占 profile lease 回归通过。QA audit/plan/dev_contract 均通过；全局 Rust 格式检查仍有 57 个未触及的已有文件差异，定向格式无差异。R40 首次单测 4/5 后保留失败断言、补修三处结算路径，最终 6/6；历史 R31 授权 8/8，成功异步委派的谱系回归 3/3。
