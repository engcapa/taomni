# Taomni Agent 平台 R17–R21 开发与复审台账

> 2026-12-27 · 分支 `feat/agent-platform-design` · 请求基线 `a36cb3469`。
> 开工实际 HEAD 为 `8e23f648c8e099b5411853c15d6a355b3d5ef0b0`，工作树干净；
> 中间仅多出 `chore(codex): remove obsolete repository configuration`，已保留。
> [交付与验收](delivery.md) · [R12–R16](rounds-12-16.md) · [R06–R11](rounds-06-11.md)
> · [详细设计](../taomni-agent-platform-detailed-design.md) · [架构](../taomni-agent-platform-design.md)

> 后续进展见 [R22 复审整改](round-22.md)。下文保留 R17–R21 当时的验证结果和待办。

## 1. 交付口径

本台账记录实际接入生产入口的实现、测试边界和未完成项，不把验证计划、协议样本、
测试服务、浏览器 fixture、能力声明或本地编译视作真实平台/外部服务验收。
**当前未达全量交付，也没有正式发布。** 缺少能力时保持关闭；验证缺外部依赖时
标记 BLOCKED，不使用个人凭据，不自动推送、不派发 CI、不对真实远端写入。

R17 第一批已本地提交 `b79d97900`
（`fix(orchestration): bind managed Linux identities and leases to each dispatch (R17)`）。
其后源码和 QA 变更以实际工作树为准，等待 Git 写权限完成本地提交。不要将前一
提交的 SHA 当成后续轮次的源码/测试标识。工作区差异另行核对。

## 2. 分轮实现

### R17 · P0 · 跨平台隔离与身份恢复

- 管理租约使用派发专属目录和私有权限；拒绝符号链接、硬链接及不属于当前
  调度的路径。Linux 生产启动复用明确的 bwrap 参数策略，限制环境、系统挂载、
  工作树、单派发租约和私有 HOME；只读工作树不能通过同一挂载获得写权限。
  不再接受由环境变量开启的共享宿主网络（它不构成 Provider 专属网络）。
  尚无受验证的代理/网络中介，所以联网 Provider 仍有真实功能缺口。
- 独立 HOME 的恢复绑定 profile 代次、Provider、二进制和工作树身份、权限及
  登录种子。种子只接受受信登录明确导出的已知凭据文件，不复制个人 HOME，也不
  在缺会话时创建空历史冒充 resume。受信操作员登录脚本
  [orchestration-provider-login.sh](../../scripts/orchestration-provider-login.sh)
  需本人在受信终端操作，登录时网络仅用于该人工流程；本轮未执行该登录。
- 进程所有权和退出证明集中到 `actor_process.rs`：复用 Windows 挂起创建后分配
  Job Object 的 containment 及活动进程数核验、macOS 受管进程组与 kqueue
  parent-death watchdog、Linux 隔离包装器正常退出证明。只有正向退出证明后
  才允许释放资源及关闭终态私有 HOME；将已知会话日志目录移至 profile 私有
  `provider-history/<dispatch>` 再清理 HOME，不归档凭据；无法证明则隔离，
  不允许自动重用。归档尚需用户明确选择扫描，非自动在线账单同步。
- Windows 和 macOS 的进程所有权并不等同文件、凭据和网络隔离。
  Windows AppContainer 及 macOS 对应受验证的文件/网络限制未实现完整启动链；
  两端外部 Fleet Provider 仍拒绝启动。不得将平台探针的未验证值改报支持。
- Linux 真实隔离测试需要可用 bwrap、用户命名空间和托管 runner。已配置
  `qa-orchestration.yml` 执行真正的受控写/网络/停止测试；本轮仅在本地运行
  允许的单元/契约检查，不执行该标为 ignore 的实机测试。

入口：`provider_guard.rs`、`provider_private.rs`、`provider_home.rs`、
`linux_sandbox.rs`、`actor_process.rs`、`supervisor{,_actors,_launch}.rs`、
`controlled_exec.rs`、`policy.rs`。参考 TASK-03/06/07/09、AC-03/04/05/06。

### R18 · P0 · Provider、预算与用量

- 监督者把每个 Provider 事件绑定启动 epoch、profile 代次、原 session、原 turn
  与递增序号；旧 actor 引用、回退序号、不同 session/turn 和所有已结束回合的
  迟到事件不得推进调度、批准、计量或复用会话。持久化再查当前派发 epoch；唤醒必须收到原生 prompt 接受，
  原生权限请求未决时的结束或断流不得静默当成正常结算。
- Claude Code 帧、Codex JSON-RPC 三路分流和原请求身份、ACP v1 的原生 optionId
  与 toolCallId 校验加强。ACP 不将任意 ID 文本解释为永久权限，只有已提供
  一次性选项可决议。CC 的重复权限 ID 不能覆盖原输入或在后续回合复活；
  决议执行复核原请求身份+参数摘要、当前派发 epoch 和有效审批。审批写入未确认
  或协议发送超时则隔离，不将未知效果视作成功。取消/重启与续接保留原请求的
  关闭证明。ACP v2 Preview 名称也不可落入 ACP v1 解析器。
- Codex 默认启动采用[正式 App Server 文档](https://developers.openai.com/codex/app-server)
  的显式 `--listen stdio://`。真实二进制握手探针不再从普通 PATH 自动发现并
  启动个人 CLI，也不把缺二进制当通过；改为专用 Linux 托管探针，在私有 HOME、
  只读工作树、无宿主网络的受管启动路径执行，要求预先提供经过信任的独立
  native CLI。未核验该版本真实握手、模型调用或账单，不将历史握手证据沿用新 SHA。
- 严格限额缺能力或缺有效单轮上限时阻止派发，不能通过仅有预留或普通预算
  恢复绕开。仅 Claude Code 接线原生严格上限参数；Codex/ACP 是预留模式，
  明确不是硬限制。真实云端额度、计费语义仍需受信账号核验。
- JSONL 扫描改为有界逐块读取（单行上限 2 MiB）、保留半行游标、逐块检查
  取消，拒绝链接和非普通文件，Unix 逐层 FD 相对打开。实时记录键补派发
  epoch，避免序号在重新启动时撞键。保留原规范账本匹配、迟到修正和价格未知
  机制。现有扫描 IPC 仍是同步调用，内部 cancel 标志尚无独立用户取消通路；
  非 Unix 的文件身份保护仍弱于 Unix。真实 CC/Codex 双源差额、长期账户轮换
  与准确账单未签收，不宣称已完成。
- 42 项目录逐一验证 ID 唯一及未验证适配器的启动拒绝（参见 §4）。

入口：`actor_event_cursor.rs`、`supervisor_events.rs`、
`cc_actor.rs`、`cc_frame.rs`、`codex_actor.rs`、`codex_notifications.rs`、
`acp_actor.rs`、`acp_permission_options.rs`、`budget_store.rs`、
`usage_scanner.rs`、`usage_scan_io.rs`。参考 TASK-02/09/10/14/21、AC-03/10/14。

### R19 · P1 · 业务域真实执行

本轮不把仅策略闸门当执行器，不给 Worker 复用主窗口连接、凭据或无界数据。

- Redis 版本单次授权绑定 Run、派发、Task、主体、epoch、Vault、目标和有效期。
  签发、查询状态与消费均求交现有 GrantScope，Vault 锁定/停止清理；
  主窗口显式撤销，已撤销或跨派发不可消费。它只是公开版本快照，不是 Worker
  的独立 Redis 会话。R21 补内存票据与 SQLite 审计事务的原子发布：签发或消费审计
  失败不发布变更或披露结果；撤权已生效但审计写入失败仍保持撤销，返回错误而非
  成功回执；事务前后再查 Vault/代次，范围内故障注入覆盖见 §6。桌面入口调用既有
  `domain.execute`，不增加线命令。授权状态未知时 UI 仅允许刷新；签发、撤销后重新
  查询原目标，不接纳过期查询结果。
- 主窗口通过真实已连接 DB session 固定查询 8 类 SQL 引擎表目录；
  `db.describe_table` 返回有限的表/列元数据，不执行自由 SQL 或披露默认表达式。
  缺同版本只读资格仍锁定自由 SQL。SQLite 授权路径保留。
- 主窗口通过既有 S3/Azure session 读取真实对象 HEAD、有限 UTF-8 文本预览
  （最多 16 KiB、受限 key、无签名链接/外发），不能凭这一能力获得写/删除权限。
  SFTP 仅主窗口真实已连接 session、home 可见顶层目录/文件的小量读取；
  LSP 保留已接入符号/诊断；DAP 新增仅线程数量的固定读取，超时拒绝，
  无任意 evaluate/控制。
- 独立 Worker 会话（除上述 Redis 版本快照）、通用 SSH/SFTP 动作、
  对象写/签名 URL、数据库自由 SQL 资格、DAP 控制仍未完成；邮件、日历、
  联系人、浏览器实操、插件 RPC、媒体、本地模型下载等未接通/仅策略探针，
  按 [delivery §0.5](delivery.md#domain-actions)
  如实分类。永久禁止项仍拒绝。

入口：`session_grants.rs`、`live_reads.rs`、`gates.rs`、`dispatch_ext.rs`、
`database/catalog_commands.rs`、`objectstorage/bounded_read.rs`、
`objectstorage/{session,azure/objects,s3/objects}.rs`、`dap/session.rs`。
参考 TASK-16/17/18/22、AC-06/11/12/19。真实外部对象仍需一次性环境与凭据。

### R20 · P1 · 交互与自动化

- SQLite v11 增加持久化交接方向及设备索引，v10 历史记录按手机到桌面的方向
  兼容。主窗口可向已配对、有 observe/operate 权限的设备发出限定目标、
  代次、过期时间的接续；手机可明确接受/拒绝并获得持久化回执。一个 Run
  同时只有一个待决交接，错误收件设备、撤权、过期、错误代次和相反重复决议
  拒绝；同决议幂等。授权 mutex 保持至关键状态提交，撤权与能力移除使未决
  交接失效；设备不能看到其他设备的待决票据。HTTP 一次性快照释放订阅，
  旧离线答复/批准不重放。交接只是接续视图，不扩大运行工具权限。
- 桌面运行工具支持 2 或 3 个模型，并在 Core 再校验解析后的 Provider/模型
  去重（默认模型与同 Provider 显式模型冲突也拒绝）；保留既有 Git 检查点、
  新工作树恢复、原数据保全以及分步提交/推送/创建 PR 屏障。
- PR Watch 修订计划从真实本地 checkout 的仓库身份、精确 HEAD 核对开始，
  事务领取精确唤醒记录，以本地已有的远端头提交作为固定 baseRef，不自动 fetch。
  创建计划前再次核对仓库来源与提交；后续审批/执行保留固定目标检查，远端状态
  变化仍须实际联调及核对。
  新唤醒、暂停、终态和读失败只废弃尚未派发、未批准的旧计划，不暗中取消
  已开始的任务；保持待核对远端效果而非盲重放。本轮没有推送或请求真实
  GitHub，也没有执行 PR 长跑。
- P3 SSH/IM/MCP 配置面板增加主动刷新、不可确认状态及错误反馈；连接或
  profile 代次变更清除过期的一次性 token/旧查询结果；并发刷新只接收最新
  结果。三个开关及权限隔离不变。外部 MCP 状态未知时不允许签发新授权。
- 桌面及 PWA 轮次、设备撤销、双向回执、三模型输入和 P3 刷新有单元/QA
  场景；受权真机、重连、跨进程、键盘/IME、真实 GitHub 和 P3 外部联调仍
  需托管实测。

入口：`mobile_handover.rs`、`store/{schema,upgrade}.rs`、
`mobile/{auth,settings,server,orchestration_routes}.rs`、
`commands/orchestration.rs`、`races.rs`、`pr_revision.rs`、
`FleetRunTools.tsx`、`FleetTransfers.tsx`、`FleetP3*Panel.tsx`、
`mobile-web/src/OrchestrationPanel.tsx`。参考 TASK-08/12/19/20/21/24、
AC-05/07/08/12/13/14/16/17/18。

### R21 · P1 · 复审与证据同步

复审重点为启动身份、平台探针、进程停止/目录清理证明、持久化 epoch、
原生权限请求和旧事件、严格预算、代次绑定、幂等/并发、交接迁移、PR 修订
领取/废弃、业务域权限交集和 renderer 过期响应。发现的实现缺陷在相应生产
路径直接修复。未覆盖的路径不视为完成。

- `TC-AGENT-032`：P3 配置和主动刷新；`TC-AGENT-033`：真实原生
  无合格设备时接续入口不可提交；`TC-MOBILE-003`：观察者不能执行手机决议；
  新 `TC-AGENT-035`：browser 专用 fixture 检查三模型输入、合格设备选择、
  Redis 票据状态未知只能刷新，明确拒绝运行实际 Provider/交接/业务授权，绝不
  生成成功回执。此 fixture 只用于 renderer 检查，真实授权手机的操作由 Rust
  路由测试和后续 native 验收覆盖；Redis 票据事务使用本地真实 SQLite 故障注入，
  不代替连接真实 Redis 服务的取证。
- 独立复跑发现旧 R3 停止测试误将 `fenced/unverifiable` 当成退出证明；加强断言
  保持重复停止不变，重新构建 v6 SSH 迁移夹具以排除尚未存在的 v11 列/索引；
  Linux socket 测试目录按实际生产要求 0700；PR Watch 增实际本地 Git 提交、
  错仓库/错 head 拒绝测试。并行端口关闭测试失败后两项分别重跑通过，最终串行
  验证保留断言，不以端口状态静态返回替代。
- 原有真实 Codex 单测在首次组合运行中发现系统 CLI 并返回 `codex stdout closed`，
  未完成握手；本轮未主动提供登录凭据或要求真实模型推理，旧二进制内部访问未获
  隔离证明。新探针强制显式 `TAOMNI_QA_CODEX_BINARY` 和受管隔离，并在托管工作流
  中缺依赖时写出 BLOCKED 文件，保留此初次失败，不声称已经实机修复。
- 用例、feature-list、CI policy/dependencies、Linux 集成工作流同步；新增
  控件的 testid catalog 必须正常重新生成。未获授权时只能在临时文件生成
  预览，不能声称受保护目录的 catalog 已更新。
- Linux 托管工作流补齐五项原先标为 ignore 的 CLI/UDS 场景：固定已构建 CLI，
  逐个 `--exact --ignored` 串行执行并检查一个通过的原始回执。实际 CLI 与 IPC
  配合协议夹具，并非云端真实 Provider。修复缺依赖说明中的 YAML 标量语法；
  静态解析 11 个 shell 步骤、逐一 `bash -n`，五个精确测试名称与最终 ignore
  清单匹配均通过，未派发工作流。
- 本轮没有运行 browser/native QA、安装、升级、跨进程权限、签名或使用
  真实服务凭据。计划和静态审计并不产生 runner receipt。

<a id="domain-audit"></a>
### R19/R21 补充 · 架构 §5.2 各域逐行准入台账

候选上限不等于已注册或已授权的工具；以下按架构表全部 19 个域核对
`domain_dispatch.rs`、`domain_dispatch_p2.rs`、`live_reads.rs`、相关 P3/专属入口。
“接入”只表示确有生产调用路径，实例、三端和外部取证看 §6。没有真实宿主调用的
候选保持未实现或策略探针。普通 Taomni 人工功能不自动成为 Agent 可调用能力。

| §5.2 域 | 本轮可用子集/分级 | 剩余候选与限制 |
|---|---|---|
| 会话管理 | P3 独立 SSH 环境登记、受限主窗口 session 读取、Redis 版本票据 | 通用 `session.list/get/create/duplicate/quick_connect` 未挂 Fleet，生产改删永久禁止；不得返回凭据 |
| 终端/SSH | Linux 受控本地执行器与真实隔离探针（通用域调用尚未接）、P3 远端 v1 协议路径（外部待验） | `terminal.run/read_tail` 通用入口、SSH exec/PTY/capture/连通性与端口转发独立有权会话未接通；无真实服务器不宣称执行完成 |
| 文件/SFTP/FTP | 工作树限制内原子文件执行器（非 bwrap 进程沙箱），主窗口 SFTP home 可见叶项列表/有限 UTF-8 read | 通用 fs 目录/递归移动删除、远端 SFTP stat/open 原子目标绑定、写/传输进度及 FTP 独立目标授权未完成 |
| 代码工作区 | `workspace.read`、`worktree.write`、Git 隔离工作树、`search.local` 授权树检索 | 任意文件树、语言构建/测试执行器和 SDK 探测的统一域入口待接；缺实际平台沙箱不启动 |
| LSP/DAP | 主窗口 LSP symbols/diagnostics、DAP threads 有界数量 | definition/references、rename/refactor dry-run、DAP start/breakpoints/step/variables/evaluate 未接通 |
| Git/PR/CI | status/log、Diff/Review、worktree/checkpoint/race、PR 预览与分步交付、PR Watch | 通用 blame/branch/stash/rebase、真实受权 PR 评论/review/checks/logs 未完整；远端推送/建 PR 待真实实例，Fleet `pr.merge` 永久禁止 |
| 数据库 | SQLite 真实限制只读；8 类 SQL 已连 session 固定表/列目录 | 独立最低权限 Worker、其他目录/DDL/stats/分页导出和自由 SQL 资格，逐引擎同版本验证 |
| Redis/HBase | Redis 公共版本快照，一次授权和撤销 | Redis keys/get/set/del、HBase catalog/get/scan 未挂独立执行；禁止透传 shell |
| 搜索/本地数据 | `search.local` 真实授权树遍历，限量内容与现有脱敏 | FTS5 多源纪要、history.search、逐来源授权与真实出口投影待办 |
| 对象存储 | 主窗口真实 S3/Azure list/head/get 有限预览 | Worker 独立 bucket/prefix scope，put/delete、短期 GET presign 未接通；不返回签名密钥 |
| 笔记/文档 | notes.write、document.edit 草稿/undo、archive.extract 既有路径 | notes.search/read、core viewer.read、archive.list 等统一域执行未接通，不能仅凭插件映射声称可读 |
| 邮件/日历/联系人 | 策略闸门/草稿和本人审批约束 | mail.search/read/draft/send、calendar.list/create、contacts.search 与个人数据安全隔离的真实连接、取消和回执均未完成 |
| 浏览器 | navigate 仅策略探针 | 独立无登录 profile、DOM open/navigate/snapshot/click/type/screenshot 与域名白名单实际引擎未实现；禁止个人 Cookie |
| 截图/OCR/语音 | 明确选区和本地优先策略探针 | capture.screenshot、ocr.recognize、voice.transcribe 的宿主真实执行未接通，不宣称模型已看见或处理图像/声音 |
| 隧道/代理/本地服务 | 人审回环 HTTP 文本预览 start/status/stop、既有 cron | tunnel.list/start/stop 及 TTL、真实连接代理/取消未完整；禁止公开绑定和高危本地服务 |
| Vault/MFA | Vault 锁定撤权、凭据句柄边界、MFA 绑定目标/轮次策略探针 | 完整认证轮次原生执行未接通；无明文接口、禁止终端明文代填 |
| 通知/剪贴板写/备份/本地 LLM | notification.send 实际总线事件、批准 clipboard.write_text、backup.status/trigger | 限频/真实各端证据、`llm.chat` 本地模型及校验下载的 Fleet 入口未接通；read clipboard、备份恢复/删除禁止 |
| 插件系统 | 实际 registry 启用/版本/权限下限探针，失配拒绝 | `plugin.invoke` 宿主 RPC、列表/安装/启停的限定 Fleet 接口未接通；禁用/前端-only 模块不可冒充 host |
| WSL/串口/nettools | 暂无 Fleet 实际域执行 | wsl.list 待接，串口/nettools 需先有后端实现 |

## 3. TASK-01–26 逐项复核

本表按设计 §2 的目标逐行核对。“保留/增加”表示生产代码路径存在或新增相应
防护，不表示所有子项、各平台或整个 TASK 通过验收。优先级指接续缺口。

| TASK | 本轮保留/增加的具体范围 | 剩余缺口 / 解除条件 |
|---|---|---|
| 01 | runtime 单写者、headless、持久化保留 | P0 三端匹配 SHA 原生生命周期 |
| 02 | CC 原会话/turn/权限/断流绑定 | P0 受信账号真实两回合、允许/拒绝副作用 |
| 03 | 派发 epoch、私有租约、退出证明 | P0 Windows/macOS 跨主体强退、ACL/SID/UID |
| 04 | 68 命令、不新增旁路、v11 迁移 | P0 三端 writer、发现、协议回执 |
| 05 | 旧 actor 拒绝、停止与原 prompt 确认 | P0 多 Run/三 Task、熔断、重启真实调度 |
| 06 | 逐派发租约、私有文件、身份失效 | P0 三端 CLI、Named Pipe/UDS 跨主体 |
| 07 | Linux 断网强约束、主窗口/Worker 授权交集、Vault、退出 | P0 AppContainer 与 macOS 文件/网络隔离、可信网络中介及实际负例 |
| 08 | 保留工作树数据保全、检查点、PR 本地原 HEAD 验证 | P0 三端异常/孤儿/未知远端效果真实验证 |
| 09 | CC、Codex 协议状态机和一次性决议 | P0 真实协议版本、云端授权、网络隔离、再启动恢复 |
| 10 | ACP v1 session/option 身份，v2 拒绝降级 | P0 至少一个登录 ACP v1 实测；v2 独立适配 |
| 11 | v11 兼容 v10，交接方向、旧授权不能跨代 | P0 旧数据、损坏、备份、实际安装升级/回滚 |
| 12 | 三模型、设备接续、版本授权、P3 刷新 UI | P1 三端 browser/native、双语双主题字号、键盘/IME/分离窗口 |
| 13 | 原 Diff/Review 锚定及检查点入口保留 | P1 重复行/重命名、多行批注和跨端回执 |
| 14 | bounded JSONL、游标、epoch、原多源账本 | P0 双源真实费用和账户绑定、取消 IPC、真实价表与长日志 |
| 15 | 原 CLI 包与发现契约保留 | P0 三端实际随包安装/升级/卸载/签名 |
| 16 | 固定 DB 目录读取，资格不足禁自由查询 | P1 11 类目标引擎同 SHA 实例/版本/受限凭据/取消重连 |
| 17 | 主窗口目录/对象/SFTP/LSP/DAP，Redis 版本交付 | P1 Worker 独立 SSH/SFTP/DB/LSP、目标级撤权和实际副作用 |
| 18 | 原脱敏移交与收件人绑定、单次 Redis 版本 | P1 独立受权域真实跨上下文、禁止夹带源正文 |
| 19 | 双向持久化接续、精确设备/撤权/回执 | P1 手机真机授权、离线/重连/撤权、旧远控和 native |
| 20 | 42 项诚实声明、2/3 模型、原 checkpoint/分步交付 | P1 38 项未验证适配、原生子线程、三模型真实运行、远端 PR |
| 21 | 严格/预留清晰、旧唤醒隔离、PR 修订队列核对 | P0 真实严格额度；P1 自动化长跑、并发副作用/远端回执 |
| 22 | S3/Azure HEAD 和限量文本、DAP 固定读；余项明确拒绝 | P1 邮件/日历/联系人/浏览器/插件 RPC/媒体/模型下载及其取消恢复 |
| 23 | 既有 registry 权限下限/撤权与插件缺席拒绝 | P1 真实插件 RPC、签名和旧目录兼容；不扩跨模块依赖 |
| 24 | 三独立开关、状态恢复、权限/TTL、既有真实回环与 SSH 路径 | P1 外部受信 SSH 执行器/IM 租户/MCP 客户端+异常恢复 |
| 25 | 聚焦单元、迁移/路由、QA case 与计划更新 | P1 受保护 catalog、本轮最终 Git 差异、三端 QA/性能回执 |
| 26 | 68 命令、v11，保留历史入口和发布契约 | P1 G1–G11、三端包/签名/升级/回滚，正式发布未开始 |

## 4. 42 项支持声明逐一核对

对应 `agent_catalog()` 与 `resolve_provider_model()`，不把 registry 展示、
OSC 解析器、协议回放或其他聊天入口视为 Fleet 执行支持。协议路径“已接入”仍
需 R17 宿主强隔离与真实 Provider 证据；Built-in 仅限既有受控本地计划/检查，
不是任意模型工具调用能力。所有其余项目均为 **Unverified / 不可派发**。

| # | ID | 传输 | 实际边界 |
|---:|---|---|---|
| 1 | claude-code | stream_json | 协议路径，Linux 受管条件；真实登录/两回合/硬限额待验 |
| 2 | codex | json_rpc | 协议路径，Linux 受管条件；真实登录/两回合待验，仅预留 |
| 3 | acp-gemini | acp_v1 | 协议路径，Linux 受管条件；登录、能力/load 实测待验，仅预留 |
| 4 | acp-v2-preview | acp_v2 | 未验证，拒绝 v1 降级与派发 |
| 5 | builtin-llm | builtin | 受控本地检查/计划，非任意工具或云端模型 |
| 6 | aider | pty | 未验证 |
| 7 | amp | pty | 未验证 |
| 8 | augment | pty | 未验证 |
| 9 | cline | pty | 未验证 |
| 10 | continue | pty | 未验证 |
| 11 | copilot-cli | pty | 未验证 |
| 12 | cody | pty | 未验证 |
| 13 | cursor-agent | pty | 未验证 |
| 14 | devin-cli | pty | 未验证 |
| 15 | droid | pty | 未验证 |
| 16 | goose | pty | 未验证 |
| 17 | junie | pty | 未验证 |
| 18 | kilo-code | pty | 未验证 |
| 19 | kiro | pty | 未验证 |
| 20 | mentat | pty | 未验证 |
| 21 | opencode | pty | 未验证 |
| 22 | openhands | pty | 未验证 |
| 23 | plandex | pty | 未验证 |
| 24 | q-cli | pty | 未验证 |
| 25 | qwen-code | pty | 未验证 |
| 26 | roo-code | pty | 未验证 |
| 27 | sweep | pty | 未验证 |
| 28 | swe-agent | pty | 未验证 |
| 29 | tabby-agent | pty | 未验证 |
| 30 | trae | pty | 未验证 |
| 31 | windsurf-cli | pty | 未验证 |
| 32 | zed-agent | pty | 未验证 |
| 33 | mistral-vibe | pty | 未验证 |
| 34 | deepseek-coder | pty | 未验证 |
| 35 | kimi-cli | pty | 未验证 |
| 36 | glm-code | pty | 未验证 |
| 37 | minimax-agent | pty | 未验证 |
| 38 | doubao-code | pty | 未验证 |
| 39 | tongyi-lingma | pty | 未验证 |
| 40 | baidu-comate | pty | 未验证 |
| 41 | tencent-codebuddy | pty | 未验证 |
| 42 | custom-pty | pty | 未验证 |

## 5. AC-01–19 结果与下一步

全部 AC 保持开放；以下是本轮代码增量与验收缺口，不是 hosted 验收结果。

| AC | 当前实现/保护 | 未通过或缺失的验收 |
|---|---|---|
| 01 | 生命周期与 SQLite 兼容保留，交接 v11 | 三端实机启动/退出/重启/只读 writer |
| 02 | 单槽、精确原 prompt 接受与旧 actor 拒绝 | 托管三 Task、真实取消/熔断 |
| 03 | CC/Codex/ACP v1 frame、session/turn/epoch、一次性请求 | P0 真账号两回合、拒绝无副作用、隔离与 v2 |
| 04 | 私有租约、严格身份、68 契约 | P0 三端 UID/SID/CLI 进程与租约泄漏负例 |
| 05 | 退出证明、未知资源保留、PR 修订事务 | 三端强退、重启、无重放真实效果 |
| 06 | Linux fail-closed；授权交集、Vault、撤销 | P0 Win/mac 强隔离、受控网络、所有域真实负例 |
| 07 | 手机操作再鉴权、旧交接拒绝、既有审批 | 窗口 owner/并回/IME/person_only，真机及三端 |
| 08 | 运行工具、双向接续、P3 刷新 | 三端 browser/native、主题/字号/响应式/快捷键 |
| 09 | 原工作树/Diff 锚、checkout 身份验证 | 多仓并发真实 Diff、修订、保全 |
| 10 | 有界日志扫描、游标、epoch、双源账本 | P0 真实费用与双源、账户、可取消扫描 |
| 11 | 固定 DB/Redis、SFTP/对象等有限实际读 | P1 全引擎资格、独立会话、取消/重连与越权 |
| 12 | 原数据移交、单次 Redis 版本、PR 预览 | P1 实际跨域完整链、远端限制与源数据防泄漏 |
| 13 | v11 手机接续、设备回执、撤权、断档 | P1 配对授权真机、断线重连及真实仓库 |
| 14 | 严格/预留区分、预算与唤醒边界 | P0 云端硬限额/账单；P1 cron/webhook/PR 长跑 |
| 15 | registry 拒绝无权限，原发布契约 | P1 G1–G11、签名目录及旧模块兼容 |
| 16 | P3 独立状态刷新及原权限 | P1 外部 SSH/IM/MCP、断流与 TTL 同 SHA 回执 |
| 17 | v11 增量迁移、授权代次 | 三端安装升级/回滚/卸载、备份和 CLI 配对 |
| 18 | 42 声明、三模型输入、原恢复/交付 | 38 项未验证、实际竞速/恢复、远端分步 PR |
| 19 | 新有限真实读、过期 UI 防护，余项关闭 | P1 余域宿主适配、取消/代理/续传/插件禁用实测 |

<a id="local-verification"></a>
## 6. 本地静态与构建验证、待托管证据

以下只记本地允许的验证；执行结果随最后一批测试/提交更新。禁止把未跑用例
计为通过，也不将编译成功计入真正的集成用例执行数。

<!-- R21-LOCAL-RESULTS -->
| 检查 | 本轮工作区结果 |
|---|---|
| 聚焦 Vitest | 最初 5 files，63/63 通过；扩大至 agents、完整 mobile-web、mobileStub、桌面移动设置与认证/桥接后，最后一批 30 files，190/190 通过、0 失败/跳过（包含先前测试，不相加）；Redis 票据未知状态、旧查询、撤销错误后的状态复核均包含在内 |
| `pnpm test:tools` | 234：230 通过、0 失败、4 跳过（Windows 专用缓存/安装场景；本机 Linux 无对应条件） |
| `cargo test --locked -p taomni-cli` | 6/6 通过，0 失败/忽略；独立临时 target，不与 Core 编译锁竞争 |
| `python3 -B -m unittest discover -s scripts/remote-executor` | 11/11 通过；不启动真实 SSH 服务或连接 |
| `bash -n scripts/orchestration-provider-login.sh` | 语法通过；未使用实际登录或凭据 |
| 68 条 orchestration wire contracts | 通过 |
| `pnpm check:refactor` | 最后一个源码修订后复跑通过：契约、模块边界、源码尺寸与 UI lint |
| `pnpm build` | 最后源码修订及 Cargo 集成复编之后串行执行，桌面 TypeScript、check:refactor、Mobile TypeScript/Vite、桌面 Vite 全部通过，退出 0；10 个 Rust 内嵌 mobile 资源文件的路径与 SHA256 前后一致。保留既有 Vite 大 chunk、动态导入及 configLoader 迁移警告 |
| 跨目标静态类型检查 | 临时小 crate 直接引用当前 `actor_process`、`actor_io`、`provider_guard`、`provider_private`、`contract`、`policy`、`adapters` 与实际 `plugin/host/containment` 模块；依赖的 82 个包版本均来自仓库 Cargo.lock。Windows x86_64 GNU/MSVC、macOS x86_64/arm64 的 `cargo check --offline --target` 全部通过；无完整 Tauri/SDK 链接、无实机进程/ACL/网络验证 |
| 托管工作流静态检查 | `qa-orchestration.yml` YAML 加载通过，11 个 shell 步骤的 `bash -n` 通过，补充的 5 个 CLI/UDS 场景精确名称与实际 ignore 清单相符。未派发或执行工作流 |
| `cargo fmt -- --check` | 最后一个源码修订后复跑仍报告全仓 55 个未改动文件的格式差异（backup/browser/部分 vendor）；与本轮 Rust 文件交集为空。81 个改动源码/测试文件均 ≤800 行，最大 786 行 |
| `git diff --check` | 通过 |
| QA catalog/audit | 1365 个唯一 case ID、0 schema error；临时生成的 catalog 覆盖 gate 通过（required 3693、covered 2896、shallow 62→61、orphans 10→10；仍有全仓 797 个未覆盖必需控件）；正常 audit 因受保护 catalog 未同步失败，待同步 10 条生成记录 |
| QA native-release 规划 | 001–035、WS-011、MOBILE-003，9 shards，37 个 ID、114 个适用实例（84 browser、30 native，108 N/A，0 planning gaps），实际执行 0；完整 ui-contract/crash-regression 合并选例另规划 275 ID、1026 实例（537 browser、489 native）、21 shards、624 N/A、0 planning gaps（包含上述范围），均未执行；保留已有 TC-015 未复审标记 |
| committed `dev_contract` | 开工基线与实际 PR 基线已查（仅含首批 R17），前者提示尚无 case 修改；最终工作区诊断通过（76 product/4 case，PR 215 product/37 case；历史总基线 193 product/11 case），正式提交后仍须重跑 |
| `cargo test --locked --lib orchestration -- --test-threads=1` | 最后一批 163 项：**152 通过、0 失败、11 ignore**，包括 SQLite 审计失败/恢复/撤权故障注入与先前回归。同一最终测试二进制默认并行复跑亦为 152/0/11。早期实际执行 145 通过、7 失败、10 ignore；六项先前失败回归经修订或复跑通过，原真实 Codex 探针未握手并移入明确托管 ignore，不计入通过 |
| 相关 Rust lib filter | 第一轮 cargo mobile 100/100、runtime::bootstrap 14/14、bounded_read 1/1；最后一批 lib 测试二进制复跑及最后串行 `cargo test --locked --lib` 对上述 filter 的复编验证仍为 100/100、14/14、1/1。四个 lib filter 去重 260 个通过、11 个 ignore、0 失败；全仓其余 2429 个未选，不把过滤器重叠重复计入 |
| `cargo test --locked --test integration --no-run` | 早期组合构建因并行前端构建替换 embedded mobile 资源的哈希文件失败；此后串行重编通过。最后审计修订后的复编通过，输出目标经 `--list` 核对包含 86 个集成用例（编排 6 个、实际执行 0） |

本地环境 Node 24.18.0（仓库要求 22；版本偏离，不等同目标 Node 22 CI）、pnpm 10.30、
Rust 1.98。

按最终执行日志对选定的测试去重：Rust Core 260、CLI 6、remote executor Python 11、
Vitest 190、Node tools 230，合计 **697 通过、0 失败、15 跳过/ignore**（Rust 11、
Windows 专用 Node tools 4）。复跑不累计次数；早期失败保留在表内。另有 2429 个
未选 Rust Core 用例、86 个只编译未执行的集成用例及 1026 个规划未执行的托管 UI
实例（含 114 个聚焦实例，不能相加）。整仓 Rust fmt、正式 catalog gate 当前各有
上述未解决的静态门禁问题，不能因最终选定单测通过而签收。

11 个 Rust ignore 中，5 项要求匹配 CLI 与 Linux UDS、1 项为受管真实 Codex 探针、
1 项为真实 bwrap 原生隔离/取消、3 项要求一次性 MariaDB/Postgres/Redis 服务二进制、
1 项为专用崩溃子进程入口。未将这些作为通过，也不直接用 `--ignored` 批跑实际
外部/原生用例。解除条件分别是托管受信二进制/执行环境或经授权的一次性服务；
专用崩溃子进程只能由其对应父测试启动。

暂存证据位置为本机 `/tmp/taomni-r21-*.log`，不提交日志、测试凭据或构建产物。
托管验证以匹配最终提交的源码和 runner receipt 为准，按 [QA CI](../../qa-ui-auto-tests/ci/README.md)
分别保存 selection、summary、runner_receipt、case digest 和构建身份。

因暂未获 Git 写权限，分轮检查点另存 `/tmp/taomni-r{17,18,19,20,21}-pending.patch`，
相对首批 R17 已提交 SHA。另在临时树中重建逐轮增量补丁，逐阶段验证应用前后
文件内容与可执行位，最终快照与实际工作区一致。这是防丢失和补交材料，不是
Git 提交或各中间快照独立构建通过的证据。提交前必须再次核对 HEAD、工作树与
其他 Agent 的变更，不应用或覆盖已经合入的内容。

| 层级 | 当前状态 / 下一步 |
|---|---|
| 代码实现 | 上述具体功能与缺口；不可将进程所有权视作完整平台沙箱 |
| 本地检查 | 以 §6 实际结果为准；未提交差异必须单独检查 |
| 托管验收 | BLOCKED：未获推送/派发权限；需 Linux 真 bwrap/受限 CLI、三端 browser/native-release、ui-contract、完整 crash-regression；真实账号/外部服务另需一次性凭据与明确授权 |
| 发布 | 未执行；需签名流水线、G1–G11 全部适用回执及安装/升级/回滚；禁止提前发布 |

**接续顺序**：先核对实际 HEAD/工作树、完成本地验证和正常提交；P0 优先补
AppContainer/macOS 文件及网络限制、受信账号与受限网络、真实 Provider 和双源
费用；P1 优先 Worker 独立会话及明确撤销、逐域实际执行，再完成真机与真实远端
流程、三端 QA 和发布门禁。没有证据的项目保持关闭或标明 BLOCKED。
