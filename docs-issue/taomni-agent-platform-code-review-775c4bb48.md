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
