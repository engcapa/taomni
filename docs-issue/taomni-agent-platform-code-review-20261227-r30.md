# Taomni Agent 平台 R30 复审 · P0–P2

基线 `91be7244e`；[增量台账](../docs-feature/taomni-agent-platform/rounds-23-30.md)、[TASK/AC/19 域/42 预设全量检查](../docs-feature/taomni-agent-platform/final-p0-p2-audit.md)。复审范围包括当前生产 dispatch/host/存储及兼容路径，不把历史模拟执行作为真实效果，不扩大 P3。

## 已整改的风险（验收仍受对应证据限制）

| 复审项 | 风险与整改 | 具体证据 |
|---|---|---|
| R30-01 | 实例发现早于 Windows listen 成功、文件可被链接/替换、CLI 可读到错误 UID/session；R23 先建立排他入口后发布并核对身份，不修复或截断未知文件 | writer lease/CLI 单测，Windows 原生 pipe 受信回执待获取 |
| R30-02 | 用量扫描取消等待同一写队列/歧义对账；R24 原 request+桌面窗口取消路径独立，拒绝歧义候选，R27 未知费用非零 | usage_scan_jobs、wire/Vitest、ledger tests |
| R30-03 | 路径级 SQLite 资格可被替换、Query SQL 漏出；R25 资格绑定文件/连接器，真实只读防护、限制和取消，禁 ATTACH/WAL；不将固定接口声明为自由 SQL | sqlite_readonly 真实一次性文件测试 |
| R30-04 | 手机授予与撤权并发、任意审批目标、匿名旧明文草稿、clone 未再复查；R26 同锁设备校验、代次/规范 target、独立草稿与原子 no-overwrite 发布 | mobile auth、origin、Vitest；实际路由集成待托管 |
| R30-05 | 预算溢出/周期归零、多 scope 部分预留、未报告费用错误结算；R27 严格整数、到期阻塞、unknown 下限、exact request/turn、原子预留和委派交集 | budget_store/reconcile/delegate tests；真实 Provider invoice/hard cap 未取证 |
| R30-06 | Webhook header 未被签名内容绑定、错误重放/重叠、cron 延迟重复；R27 v13 持内容摘要与阻塞状态、严格 envelope、时间窗/限流、规范槽/错过跳过 | v13/automation_rt_tests、route fixture、既有 hosted workflow |
| R30-07 | PR review/comment ID 命名空间混用、旧 head 下误使用旧计划；R27 独立游标、复核 head、失败不推进、退避 | 实际回环 API fixture 与 PR cursor 单元；真实 GitHub 长跑未取证 |
| R30-08 | 文档可覆盖旧 undo/链接、ZIP 可能部分提取且预览非原字节；R28 绑定内容摘要、私有 undo、严格归档路径/有限条目、immutable snapshot/list、Core Viewer 授权普通文本；R30 固定根句柄与工作树外私有暂存、原子提取，无私有 ACL/跨 FS 不降级 | local_document/local_archive、真实 wire worker grants，Windows 旧文件拒绝缺 ACL 证明 |
| R30-09 | 备份可能忽略 scrub 错误、写事务阻塞、重复/覆盖目标、回执暴露宿主路径；R28 committed WAL reader、私有暂存、完整 scrub/VACUUM/quick_check、流式 hash、no-replace、审批或 request 确定 ID；R30 备份本身冻结旧 Run | 实际 persistent SQLite/活动事务/故障碰撞测试；不是完整灾难恢复和原生签名测试 |
| R30-10 | 下载 Range 只检查前缀、隐式代理 fallback、挂起网络无法即时取消、全量 artifact 入内存、覆盖现有文件；R28 严格后缀/内容长度、显式 proxy 或 direct、禁 redirect、有界流式 hash、cancel race、no-replace | 受控 loopback 传输 primitive 与纯 parser 取消测试；未接模型 manager/下载页面/续传作业 |
| R30-11 | 插件最低版本误接受 prerelease、`LIKE` 把 slug `_` 当通配、registry/writer 锁逆序、静态映射似真实 inventory；R28 稳定 SemVer、字面前缀、分离锁、live registry 限定投影 | plugin_bridge tests、真实空 registry wire；不签收 host RPC、signed install/lifecycle |
| R30-12 | 无真实 MFA 认证桥却返回 authorized，把进程内 set 当持久 HOTP 防重放；R29 删除合成回执，实际认证 broker 未绑定就拒绝；浏览器 probe 不冒充独立 DOM、实际 Core 私人 profile 根/严域；媒体需本人/Vault/选择，禁止伪装请求；个人域拒绝代码树/未知出口/非个人动作，历史未知 send 跨主体阻断 | 明确 `ToolUnavailable`、无秘密/无认证副作用；纯 policy tests |
| R30-13 | 换代只撤销票据，旧排队 Run/定时器/PR 计划仍可能执行；R30 普通重启同 generation 不清空，换代或未知旧代次冻结 active Run，撤销 automation/交接/preview 和预算保持，保留历史与未知效果。备份副本冻结但不改变原库；冻结 Run UI 关闭旧授权动作，保留只读历史及止损/对账 | 真实 reopen / generation change 与备份副本同 generation 测试；原 run 需要新的授权接续 UX，暂不可自动重启 |
| R30-14 | catalog `Supported` 与本机准入混淆，异步结果可跨 profile；R30 区别 3/1/38 execution boundary，旧代次与断线清理/忽略旧响应，现有控件不增测试 ID | adapter catalogue 和 Vitest/TC-AGENT-033 新断言 |
| R30-15 | 搜索仅工作树或本人 Git subject；R30 新增实际 transient FTS5 Run/Task/事件元数据索引，独立 Run 目的地和当前 dispatch 绑定；本人 coordinator 需确认、无事件正文/任务 spec/个人内容 | 实际 SQLite 与 wire 回归；持久全来源索引和完整 DLP 不签收 |
| R30-16 | 备份目录不可读或路径被替换仍可能显示 0；R30 区分真实缺失、普通文件、目录与不安全链接/未知 I/O，限定枚举范围，不把文件存在视为校验成功 | `backup_inventory_distinguishes_missing_from_unsafe_storage` |
| R30-17 | 普通业务的 idempotency 缓存以前先于实际 Grant 撤销/收窄判定；新路径绑定当前主体、Run、dispatch、完整 Grant 祖先与 Vault epoch。未绑定旧回执不返正文、不重新执行；已知效果使用最小回执，真正的读取需新 request ID。启动清理历史裸域回执及快照清理保留幂等 fence，避免转移旧数据。| 实际文件、通知总数、SQLite receipt、Grant 收窄/撤销、Vault 变更的 wire 回归；仍不替代按域出口及全部旧物理页擦除 |
| R30-18 | 即时 delegation ceiling 不等于全祖先有效；现在有界向上检查元数据、权限集合包含/版本/epoch/时限、撤销及环。已撤销上层 Grant 挡住子孙新 claim/resume 和实际动作，合法无关候选可继续。| 真实 store 调度与 Grant 祖先链测试；真实多 Provider 终止与操作中途取消仍须托管 |
| R30-19 | 本地模型验证底层曾允许全零占位 checksum 进入网络路径；现在源/文件访问之前拒绝。当前 bundled manifest 的 3 个 LLM 与 3 个 sidecar 均为全零，缺少正式可信摘要，禁止 Fleet download/chat 以存在文件通过资格。 | `placeholder_digest_is_rejected_before_any_transfer_or_file_access`；B-MODEL-DIGEST |
| R30-20 | 最终回归发现旧 preview 测试跨 Vault 锁定/解锁时仍期待取回旧启动回执。新规则不允许跨 epoch 重放；保留原端口关闭与 stopped 检查，新增拒绝旧回执和新 status 对账，并把响应前 epoch 闸门覆盖首次业务响应。 | `preview_serves_only_confirmed_text_and_dies_on_lock`；并发中途已经执行的外部副作用仍需效果对账，不等同已取消。 |

## 仍未解决 · 不可仅靠外部账号解除

1. **高**：Windows AppContainer/完整 ACL/可信服务身份、macOS 文件和联网强隔离、Linux 可信网络中介仍未完整。拒绝缺证明的外部 Provider 启动；不允许改为共享宿主网络，不以 Job/process group、安装 bwrap 或签名文件等单项冒充完整准入。
2. **高**：Worker 独立 DB/SSH/SFTP/FTP/对象存储/session 身份与逐对象授权、撤权和取消未完。桌面固定读取不是 Worker 完整会话；外部账号不足不能替代实际 connector。
3. **高**：真实个人域（邮件/日历/联系人、无登录态 browser/DOM、选区媒体与 MFA）必要数据投影、可信 host/目标轮次，仍无实际执行路径；保持不可执行。禁止真实个人数据发送或复制 Cookie/secret。
4. **高**：备份/Core Viewer/文档/ZIP/下载的 pathname 前后核对与 staging 不是防同 UID 恶意并发 race 的完整根句柄/OS sandbox。Windows 旧文档 undo 缺 ACL 证明，明确拒绝。备份中可含用户历史正文（限 Core 内部）；不把脱敏 transient auth 当作全量 DLP。需后续真实隔离/目录句柄和边界测试。
5. **高**：实际 scoped plugin RPC、签名版本与 host operation 许可/取消/清理未接；`plugin.list` 只投影真实 metadata 且 `fleetInvocationAvailable=false`。模块 schema 不更改；通用 install/enable 权限仍缺 Fleet 接口。
6. **中高**：ACP v2 独立 actor、37 PTY 适配、真实原生子任务和多模型竞速；目录和 OSC framing 不能替代实际派发。已接的三协议也仍需实际登录和强隔离实证。
7. **中高**：真实模型 manager、llm.chat、使用 Settings/feature/direct 代理并具可见字节/总量/取消/重启状态的下载生产闭环未完成；下载 helper 不注册，无自动覆盖已安装版本。
8. **中**：Cron/Webhook/PR 完整操作界面与 CLI、Webhook 上游签发兼容（v13 envelope 不向旧不绑定载荷降级）、真实 GitHub PR 用户操作、真实预算/价表/resetAt 续订与异常对账未完成完整验收。
9. **中**：本机还原新代次冻结 run，旧结果保留，重新建立经人审的任务可启动；针对原冻结 Run 的显式重新授权和恢复体验未完成。现有普通同 generation 重启不受冻结政策影响。
10. **中**：FTS5、history、Core Notes/Viewer、完整 workspace build/test/LSP/DAP、实际 Fixed-SSH 端口转发、生产诊断数据链与所有新域的细粒度 UI/IPC/cancel/recovery 尚未完整接线。

## 验证与发布裁决

以分轮实际 Git SHA/本地测试日志为准。无当前匹配 SHA 的 browser/native/真实外部实例签名回执；禁止声称 TASK 或 AC 已全量签收。`TC-AGENT-001–035`、新增 `TC-AGENT-036`、`TC-WS-011`、`TC-MOBILE-003` 保留其原断言和 mode/fixture/policy；新增断言针对现有控件，不改受保护 `.agents` 目录。需要 user-authorized 托管运行且匹配源码、case digest、平台/runner/build/receipt，按 [CI 规范](../qa-ui-auto-tests/ci/README.md) 下载逐 shard 证据。无推送、工作流派发或发布授权，不使用真实个人凭据。
