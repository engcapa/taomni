# R57–R61 本地开发及验证台账

接续 [R52–R56](rounds-52-56.md)，共同基线 `b0191b74d`。依据[架构设计](../taomni-agent-platform-design.md)、[详细设计](../taomni-agent-platform-detailed-design.md) §3、§5.1、§6、§11.4 和[终审](final-p0-p2-audit.md) §5.1。以下范围没有对应托管签收。

## R57 · TASK-11 / 12 · 归档清理

主窗口的 Run 所有人通过 `run.retention` 分别预览、修改全局保留策略或确认删除。默认审计 90 天、计量 92 天、归档后内容 30 天。UI 提供默认值或统一 365 天。每批至多 100 项。预览 5 分钟有效，绑定本人、Run、代次、Vault epoch、策略、归档时间和候选摘要。重启、备份副本、策略变更和使用后均不再接受旧预览。事务失败回滚，保留重新核对的机会。

- 清空可过期消息及其已投递缓存，保留未读、回复、问答、交接和审查引用。仅清理终态效果的到期审计、无预算或发票绑定且有明确上报金额的已确认计量、同文件已有新版且不再被引用的旧快照。
- 运行中、隔离、未结算、未确认效果、活跃 PR 监听与待交接均会阻止处理。工作树和 Git 引用在预览中列为保留，搜索索引按查询临时构建。未清理备份、用户目录或来源不明的文件。历史文件和外部 Git 资源的可恢复清理需单独实现。
- 冻结计划补测原派发没有退出证明时拒绝接续。已有历史的继续操作仍会创建新 Run 和新审批。

## R58 · TASK-25 · 原生性能取证

`orchestration_perf_benchmark_1_3_5_workers` 由生产调度器、真实 CLI 与隔离脚本驱动。每档等全部 Worker 同时占槽后再批准，逐项记录启动到审批、审批到结算、槽位与快照查询、RSS、WAL、总耗时及停机。另起 Run 在审批时取消，直到任务取消、无待批、槽位释放且无残留工作树才记时完成。工作流的 `verify-orchestration-perf.mjs` 要求恰好一组完整结果并绑定源 SHA，输出 `orchestration-perf.json`。没有自行设定延迟门槛。该样本不能替代真实云端模型耗时或三端对比。

## R59 · TASK-21c · 内部 MCP

受管 Linux 调度仅为已请求 `delegate.task` 和 `worktree:read` 的 Claude Code 或 ACP · Gemini 协调任务装配本地 stdio。新建、恢复共用配置。MCP 工具只接受标题与幂等键。子任务沿用该代理，权限限读，父任务和 Run 来自调度上下文。Core 在 `domain.execute` 中验证活跃派发、父子范围、预算及重复请求。P3 入口不扩权。

`taomni-cli orchestration delegate-mcp` 只处理有界换行 JSON-RPC。检查私有租约文件、Core 实例、代次与 UDS 对端。租约换代后原连接不可继续使用。未确认投递须沿用相同键与标题，停止沿用父任务级联。未新增对外监听、第三方工具或任意命令转发。驻留协调者换代需重新建立 stdio 连接，真实客户端自动重连兼容性待测。

## R60 · TASK-10 · ACP v2 协议

按设计引用的 [ACP 4d273392 迁移说明](https://github.com/agentclientprotocol/agent-client-protocol/blob/4d2733921c2959dc5d22c777af67ee37f394c706/docs/protocol/v2/migration.mdx) 和同版稳定 Schema 实现。v2 单独协商 info 与 capabilities，stdio 需要明确标记。恢复通过 session/resume 请求从起点回放，要求先收到 replay_complete，再收到同会话实时状态，最后才能接受成功响应。已有活跃前台或未知状态时不投新任务。权限仅接收已绑定的 tool_call subject 和单次选项，撤销移除对应请求。

插入响应中的 messageId 与用户消息更新匹配。提前到达的 running、requires_action、idle 在有限状态中处理，重复 idle 不重复结算，失联后不自动重投。保留 ACP v1 loadSession 规则。尚无已核验的 v2 供应商版本，目录中的预览项仍禁止生产调度。支持实际供应商和后台实体全生命周期仍需开发与取证。

## R61 · TASK-14 / 21a / 21b · 账户预留

SQLite v20 新增按派发和 epoch 记录的 `dispatch_billing_pins` 与按自动化 Run 记录的 `automation_billing_pins`。受管执行以本机独立登录种子的签发证明识别账户。预留前按实际代理核对，并保留显式预算、来源、通配和无法识别的限制。没有证明的普通 Worker 仍匹配所有可能账户。独立登录种子换代、失效或签发者撤销后不能使用之前的证明。启动时核对本轮预留的主体，受证凭据副本以只读文件挂载，恢复还要核对副本内容。

自动化注册和创建实例时分别记录证明摘要，按当前模板和发生时的绑定复核。缺少账户证明时不执行受账户上限约束的无人值守任务。显式凭据要求仍须另行满足。发票密钥撤销后，完整对账也检查没有 usage 行的已结算派发。尚需供应商真实轮换流程、计量订阅与多币种、跨账期更正、持续执行的网络切断和严格限额能力验证。

## 证据与阻塞

- R57 定向 Rust 78 项通过，R59 扩至 83 项通过，R60 扩至 88 项通过，R61 扩至 90 项通过，集合重叠。CLI 14 项通过。前端 13 文件 142 项通过。R58 的 integration 仅编译。后续以最终复核记录为准。
- B-QA-HOSTED 需同 SHA 的三端 browser、native release、ui-contract、完整 crash-regression、原始 runner 回执。TC-AGENT-013/015/030/033/035/036 的外部核对项不计作 UI 自动执行。独立 qa-orchestration.yml 还须提供 CLI 哈希、真实 UDS 和租约轮换、父子取消、ACP v1/v2 子进程、1/3/5 Worker 逐档原始样本与无残留证明。
- B-PROV 需指定二进制版本和摘要、受控账号、凭据签发方、登录及轮换、双回合出码、授权拒绝、真实账单和独立对照。B-WIN / B-MAC 需同源系统权限、IPC、窗口、输入法和真实进程边界。B-SIGN-RELEASE 需打包的 Core 与 CLI 同源证明、安装及降版拒写、备份恢复与 G1–G11 原始回执。
- 数据库实例、SSH、IM、第三方 MCP、GitHub PR、外部写入和移动设备条件按[终审 §5](final-p0-p2-audit.md)逐项保留。本地未推送、未触发工作流、未部署或对外写入。
