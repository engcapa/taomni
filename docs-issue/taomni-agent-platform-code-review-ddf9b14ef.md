# R44–R47 · Agent 平台接续独立复审整改

基线 `ddf9b14ef19e265a5c9744a235480e18892cb742`，本地分支 `feat/agent-platform-design`。依据 AGENTS.md、总体及详细设计 §3–6、§8.2、§10–11、TASK/AC、R40–R43 台账与本轮十项复审要求。本文区分生产路径、可执行回归和尚未取得的证据；旧轮次通过记录不得直接作为本轮 SHA 的验收结论。

## R44 · Vault 与真实 actor 生命周期（01–03）

| 项 | 原缺陷 / 生产重核 | 整改及仍需验收 |
|---|---|---|
| 01 | 已锁请求在 writer 等待中跨解锁；单纯事务内读取当前代次无法区分旧请求。 | service 在入口原子观察锁位和代次，desktop IPC / mobile 在排队前捕获，writer 内重新授权，SQLite 提交持短门禁。保留紧急 stop/abandon/archive/grant revoke/scan cancel/connect disconnect，外部副作用已有 receipt 不因撤权丢失、禁止释放过期成功响应。真实 desktop Vault 物理转换之前先建立逻辑 veto，串行化 lock/unlock/init/change-master，启动时已初始化的锁定 Vault 不准入。需托管并发及桌面 native 证据。 |
| 02 | 驻留旧 actor 在 claim 下一 epoch 后被拒时，旧 epoch 的 exit 不能直接归给新 dispatch，原来会冻住服务。 | worker map 锁内创建 pending handoff；精确检查 dispatch/task/run/attempt、相邻 epoch、实际 actor 与持久 dispatch.resumed；先撤 lease 并围栏，再停止真实进程、保存可证 exit、释放 slot；不放宽 epoch 验证。已有 managed Linux fixture 增加不得全局 shutdown、必须有 exit/释放 slot 的断言。 |
| 03 | strict 退出、submit_followup 失败以及未知启动结果对退出证明处理不一致。 | supervisor_exit 统一路径；严格续轮仅保留已退休 actor proof 直到 replacement 开始；返回 ActorLaunchFailure 区分已启动后停止、送出不确定与确定未启动。持久化失败仍停止已精确归属的 actor 并尝试记录，不跨 attempt 使用 proof；未知继续隔离。退出 slot 与费用判定独立；真实 SDK、OS 退出与重启验收待托管。 |

R40 的 Grant 祖先撤销与正常取消计划语义不改，安全停止仍可运行；已重新检查失败 descendant grant 与 dispatch 终态的调用链。新增 R44 入口队列、跨代次、rollback/receipt 与初始化锁定单测，以及精确持久 handoff 测试。前一源码快照授权组 4/4 实跑通过，不等同当前完整源码验证。

## R45 · 移动 Git 工作区（04–05）

- 04：不再用事先读取的旧 index 覆盖实际 index。基于真实 worktree 的 Git index.lock（含 linked worktree）以 create_new 排他占用，复制当时索引，校验选中文件 staged 项不与旧树/新树冲突；保留所有其他暂存项目。Compare-and-swap 更新精确 ref；检查 HEAD/branch/真实 index 在发布前后均未漂移。无法核实已更新 ref 或索引发布失败时报告 unknown，禁止重放。标准 Git 进程遵循 index.lock，直接篡改底层文件的恶意外部进程不在原子保证内。
- 05：host blocking pool 执行长命令；提交前持久 idempotency intent 与 owner/operation UUID/目标 hash/指纹，状态查回与取消独立，重启发现未决 intent 只返回 unknown。同一目标未决阻止再试，不发布假的失败或成功；授权/撤销及实时能力由 WorkspaceMutation 保持，最终 Git CAS 后未知也不得重放。mobile sessionStorage 保存提交 ID、轮询和取消，不因 15 秒 HTTP 超时重新提交。新客户端/旧客户端契约严格；旧协议无 ID 被明确拒绝。补充复审：CAS 前在同一 operation 回执持久保存精确 branch/ref、旧/候选 HEAD 与前后 index SHA-256，发布索引后复核 HEAD/ref；未知 UI 显示候选提交供核对。仍未提供自动消除未知 intent 的人工 Git 修复工具。
- R41 手机回复、clone 状态与取消保护保留。实际本地 HTTP/Git temp fixture 包含其他暂存内容与真实 index.lock 冲突；renderer 测试包含丢失响应后重开查回。物理设备断网/撤销、host crash、Windows 真实 index 文件原子发布需匹配 SHA 验收。

## R46 · 独立自动化与可信预算（06–08）

- 06：新增只读 owner-scoped trigger.list 与全局 Scheduled work 管理入口，不依赖 Run selection/archived Run。现有 trigger.register enable 接线持久化暂停/恢复；独立预算 scope 严格匹配 trigger:<id>，只允许独立预算编辑/明确续期。历史 Run-bound scope 可看，不擅改原 Run 预算；owner 不明不重新分配。Schema/IPC/授权、浏览器独立合成 fixture 与控件不足覆盖补齐；真实已归档触发器仍需生产 native/后端证据。
- 07：requiredCredentialKey 作为显式持久配置保留，再注册省略不擦除，malformed/non-null 未证要求在 host evaluate、直接 Cron/Webhook fire、claim/resume 都阻止。没有可信 connector 能证明该 key 时拒绝实际执行；明确显示 credentials pending，不伪造已验证的 Vault/账户证据。已有要求曾被历史实现静默丢弃的记录不可从缺失字段推断补回；旧记录缺字段同样拒绝 fire/claim/resume，不默认为无凭据。仅 owner human 可明确确认无凭据（写入 JSON null 并保持暂停，单独恢复），或完整重新注册明确凭据要求。旧明确非空要求不可用确认操作擦除。
- 08：SQLite v17 增加 fenced_turn_final_costs 与 provider 全 turn 收据唯一身份、精确 dispatch/reservation/session/native-turn 绑定以及版本单调。已确认每请求金额、临时/部分 usage 不等同全 turn 最终费用；只有可信全 turn 最终金额且已证退出才能解 hold；启动重新检查已 fenced 记录，恢复历史部分费用错误提前结算的未知 hold。保留旧金额 floor，迟到更正只计合法正差额（不把未知写零）。当前没有生产 Provider 的可信最终整轮费用 receipt adapter，保留未知、拒绝不具备证据的预算换代；这是明确开发/验收缺口，而不是已接通真实结算。单测覆盖真实临时库迁移、迟到确认/更正、重启及 archive scope。
- R42 原独立 trigger policy、无关 scope 的 fence 不阻塞以及 actor/cost 独立规则保持；v17 不修改 v16 价表历史。

## R47 · 价格路由发布围栏（09）

原生产链路在 Tauri IPC 先解析一次应用代理，再把无版本的 URL 交给 Core；价格请求自己的 routeRevision/refreshGeneration 只随价格命令更新。因此单独保存 Settings 即使已切换到另一代理，旧 HTTP 响应仍可能写入价表。仅复核最新价格请求 ID 无法解决 A→B→A。

- 应用代理持久化写入统一经过 `AppProxyConfig::save` 的进程内修订门禁；在实际写入前更新代次，序列化写入与价格发布；真实 Settings 保存通过 Browser 既有 preflight，不绕过其用户确认。
- Core 执行 `usage.pricing_refresh` 时使用与代理配置代次一起捕获的真实、严格解析结果（包括所选本地 proxy session、Vault 引用）；在持久化路由 admission、网络请求完成后的 publication 重新核对，门禁持有至 SQLite 外层事务提交。HTTP I/O 不持此锁。
- 删除 desktop IPC 的无版本代理解析旁路；直接 store handler 不得单独执行远程刷新。明确 direct/custom 仍走各自路由，Settings 已禁用不自动采用进程环境代理。
- 代次无需跨 Core 重启延续：网络请求不能跨进程存活；已有 routeRevision/refreshGeneration 与 v16 不可变历史窗口保持持久化，不重新定价旧账本。保存失败保守使在途观察失效；后续复审为真实 Session/Vault SQL 写入增加 owner 授权的同连接 data_version 与短非阻塞发布保护；非受控直接文件替换仍不在保证内。

新增回归从实际 Core service wire 入口发起真实本地 HTTP（代理绝对请求目标），用临时真实 Settings 文件和 SQLite 检查独立修改、禁用、合法 session 模式切换、A→B→A、新旧响应乱序、custom 合法请求。保留原请求代次、Vault、清空端点及不可变价表回归。TC-AGENT-030 的原有 browser 流程不改，独立 Settings 控件与并发 Native Fleet 刷新须由同 SHA 托管 QA 取证。


## R47-10 · 二次审查与证据边界

回看生产入口、事务、持久表、重启及前端：R40-01/R41-03/R41-04/R43-10 授权、回复、clone、历史价格窗口的既有合同不放宽；本轮复查增加 physical Vault transition fence、失败持久化仍停止精确 owned actor、strict handoff 失败和确定未创建 actor 的证明路径。复查时新增弹窗发现 Modal 初始焦点及合成预算展示断言问题，已对实际 UI/测试契约修正，抽出独立 locale 文件满足 800 行限制。三组子 Agent 的工作区读取工具反复挂起，改为独立设计摘录审核，不把它们的尝试计为独立源码阅读或执行证据。反馈的旧 actor 晚到事件与无条件 lease 撤销由主 Agent 核实：新增精确 dispatch/run/epoch lease 撤销和 worker map 同步检查真实 Actor 指针，旧回调不停止 replacement；新增 lease epoch 回归。继续核对 reject_resident 的最早失败分支：已过时 claim 不触发全局 shutdown，也不先移除可能被新 lease 复用的路径；补 actual persisted resume 状态与文件哨兵的定向 Rust 回归。独立摘录复核 Git ref CAS 后仍存在 HEAD 漂移窗口，补精确 ref/HEAD 事后检查，以及更新 ref 前的持久候选提交、索引摘要。另由独立摘录复核发现历史缺失凭据可能被当作无要求，补显式 null/旧未知分离、owner 确认及单独恢复。ref/index 双效应仍保守 unknown，人工恢复工具缺失。归档 trigger 查询与 claim 实时 enabled/credential 复核、Settings 统一 save 路径和 v17 cost/exit 两谓词核实。后续复查结论及验证结果以台账为准。所有真实平台/真实账单、跨进程退出、配对手机、签名/安装和 release evidence 仍保持开放。

### 独立源码复审恢复后的补充发现（源码 `1c11600b6`）

三个独立 Agent 成功以只读方式确认工作区并读取具体生产源码，不再仅审查摘录。R44 核对 IPC、writer、supervisor/launch/resident/exit/shutdown；R45 核对 Git/commit/workspace/routes 及原 WorktreeManager；R46 核对 automation management/runtime/loop/budget、dispatch、v17 迁移、最终费用 reconciliation。

- IPC admission 移到 lease verify 前并传入捕获代次。关闭先认证再跨 Vault lock/unlock 获取新代次的窗口。
- 事件驱动 terminal/stop/detach 回调在 worker-map 锁内复核真实 actor 与 epoch，区分旧 foreground 事件和实际物理退出。shutdown 在相同锁下核验持久 pending handoff，先 fence 后停止并记录真实证明；wake guard/prepare 失败终态显式处理。不放宽代次校验；新增 supervisor_terminal 模块满足大小门禁。
- 只读 inspect 不再持设备锁等待 Git：与写过程共享有界 containment，短锁 admission、执行间持续复核及结束复核；保留 Vault 锁下合法只读 inspect。无 ID 的 status 在同工作树存在任意未决提交时返回 unknown，不泄露其他设备的回执。
- 费用 proof 写入、重新读取均排除同一 reservation 的冲突 native-turn link、未能归属的空 native-turn link；保留追加历史，不只信任可被覆盖的 latest pointer。迟到关联恢复未知 hold，预算无法换代。临时 SQLite 查询复验确认 A 证明不能覆盖 B；补真实持久库回归，测试执行另列。
- 已核查的来源仅限上述独立审查范围。完整 R40–R47 全量独立源码覆盖仍未建立；linked worktree 的外部 Git metadata 授权边界、unknown Git 的人工安全解锁、真实 provider receipt connector 保持开放。未将源码审查、合成 fixture 或本地 plan 等同于三端真实验收。

### R47 最终补审：9f6bd4df6

独立复核 R40-01 取消/失败的授权谱系撤回与成功委派、R41-03 Reply 交集/epoch/幂等、R41-04 历史 clone owner/op/target、R43-10 不可变历史价格窗口均保留。修复 blocking HTTP unknown 被 clone UI 误认未接受、清除 ID；capture epoch 贯穿 clone intent COMMIT，terminal receipt 独立。WorkspaceActions 最新五项通过，含 409 unknown/remount/no replay。

Settings 引用的 Session/Vault 密码可在独立入口变更：同连接 SQLite data_version 观察真实源 DB、重解析后先由 Vault owner 在受权 permit/profile lease 下取得凭据 DB 非阻塞 BEGIN IMMEDIATE、再取得 Session DB 保留锁、最后 config 代次 gate；持到 orchestration COMMIT，期间不取得 VaultInner 或 Core DB 锁；网络期间不保留事务。非 Proxy 类型拒绝。真实 SQLite 试验证实 ABA 与短发布锁；新增 Rust 实库/loopback Session 和 Vault ABA 回归待实际执行。独立 Agent 逐文件再审没有发现直接锁序倒置。DB 级版本保守失效（无关记录修改可能需要显式重刷）；非受控文件替换、独立 profile quiesce/permit 与真实 hosted 平台验收仍开放。strict malformed proxy options 既有解析边界仍需后续收口。存储在真实 actor 退出后完全不可用时 proof 的可重试恢复仍为未完成故障边界。
