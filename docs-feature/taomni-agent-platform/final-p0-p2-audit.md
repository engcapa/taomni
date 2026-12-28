# P0–P2 源码核查与未签收清单（R30 基线、R31–R51 局部开发增量）

基线：`91be7244e`（R22），分轮提交、实际验证与缺口见 [R23–R30 台账](rounds-23-30.md)。
依据 [总体方案](../taomni-agent-platform-design.md) §5.2–5.4、§6–11、§14.0–14.3、附录 C；
[详细方案](../taomni-agent-platform-detailed-design.md)；[TASK / AC](delivery.md)；[R22](round-22.md) 及 [历史复审](rounds-17-21.md)。
当前架构文档不存在编号 §16；以实际附录 C 的需求定稿核对功能清单，不虚构章节。

**验收结论：未达 P0/P1/P2 全量签收。** 下列“接入”只表示有实际生产调用链；“受限”表示仅列明的操作/主体可用；“探针”没有业务副作用；“未接通”不允许执行；“禁止”是设计永久禁止项。单元、构建、QA 审计/计划不是 hosted browser/native/签名验收。旧 SHA 的证据不能作为当前签收证据。TASK-24a/b/c、AC-16 属于 P3，不纳入本轮完成统计；既有外部 SSH、IM、MCP 回归保留，P1 固定会话 SSH 和 P2 内部委派仍在本范围。

**R31 增量（从 `5a22afdd4` 接续）**：详见 [最新问题整改](../../docs-issue/taomni-agent-platform-code-review-20261227-r31.md) 与 [分轮台账](rounds-31-39.md)。TASK-05/07a/07b/11/12/19b/20d/21a/21b/21c 及 AC-02/05/06/07/08/13/14 的运行时、权限、重试、预算/自动化和移动 clone 路径有修补；TASK-22a 下载底层及 AC-19 增加续传恢复保护。真实账户归属、实际外部 Provider、多域独立 session、系统隔离及签名发行依然是开发或验收缺口。R31-07 仅部分实现，不能将保守账户限额计作精准多账户 ledger；R31-10 不等同模型管理器，R31-11 不等同三端真机验收。以下历史矩阵仍保留未签收项；本轮没有新增 Agent 预设支持等级、外部 DB 引擎资格或可派发个人域。

**R32 增量（部分实施）**：TASK-03/06 的 Windows Named Pipe 生产入口现通过共享 Win32 token 检查双方 SID、登录 AuthenticationId LUID、session 和实际管道精确受保护 DACL，限制一个实例；实际 pipe writer token 在处理帧前复核，CLI 发送 lease 前复核服务端。Windows GNU CLI 交叉类型检查不是 Windows 原生执行。后续 Windows discovery 文件/受信根目录 ACL、新建私有 DACL、句柄相对原子替换与 CLI 实查已接入；完整 profile ACL、AppContainer、macOS/Linux 隔离、真实 Provider 身份/协议仍待开发，AC-04/06 未签收。见 [分轮台账](rounds-31-39.md#4-r32-实际增量--windows-ipc)。

**R48–R51 增量**。见[复审整改与验证](rounds-48-51.md)。补充授权代次、恢复预算、触发器重启和换代、手机提交基线及显式核验。遇到非完整发布、未知来源回执或工作树变化仍保留未决状态。真实 Git、提供商和三端托管证据待取得。

## 1 · TASK 拆项复核

**R44–R47 增量（不改变全量未签收）**：TASK-06/07/09/14/21a/21c 对入口与 writer/commit 实时 Vault 代次、实际 actor handoff 与退出、移动 Git worktree/index/持久 operation、独立归档 trigger 管理、凭据准入、v17 fenced 全轮费用完整性、Settings 代理修订发布进行了接续修补。映射及验证边界见 [复审](../../docs-issue/taomni-agent-platform-code-review-ddf9b14ef.md) 与 [台账](rounds-44-47.md)。真实最终费用 receipt 的生产 connector 尚无，保守拒绝释放未知费用；真实三端、配对移动端、provider 账户、外部域及签名交付仍需适用证据。补充复核：旧缺失凭据意图需 owner 明确确认并保持暂停，再单独恢复；移动提交在 ref CAS 前保存候选 HEAD/真实索引摘要，并复核最终 HEAD/ref；迟到过时 actor 拒绝不暂停整个 Core。独立源码补审另修 IPC lease 前捕获代次、exit/stop/shutdown 实际 actor 及交接、无长设备锁 Git inspect、跨 native-turn receipt 冲突与迟到恢复未知 hold。末轮追加 owner 受权 Session/Vault SQLite 版本保护与 clone unknown ID 保留；真实跨端/故障恢复仍开放。未关闭任何完整 AC，不扩大 P3。

**R40–R43 增量证据**：在 `bc6e0b9d5` 基线之后，针对审批与 writer 权限、移动端授权/恢复、周期预算和价格一致性进行了十项复审整改，涉及 TASK-06/07/14/21 等。独立问题、生产实现、验证状态与遗留边界参见 [复审记录](../../docs-issue/taomni-agent-platform-code-review-bc6e0b9d5.md) 与 [分轮台账](rounds-40-43.md)。本节及下文不因这些风险降低而自动关闭 TASK 或 AC；未取得真实退出/付费账户/签发与跨端托管证据的能力继续保守阻塞。

| TASK | 实际代码范围（含基线保留与本轮新增） | 仍未完成的开发或验收条件 |
|---|---|---|
| 01 · Spike | Run/Task、单写者、无窗口入口与 WAL；R23 锁身份/普通文件、排他 listener；R30 容量测试 | D2 无 WebView 真实启动、第二 writer、清理，三端匹配 SHA 托管证据 |
| 02 · Provider Spike | 原 CC 双向协议、单槽、询问/审批 | D3/D4 指定真实版本、已登录隔离账号、允许/拒绝、A/B/A 两回合与驻留恢复证据；隔离网络中介未完成 |
| 03 · 故障/通信 Spike | 代次/epoch、故障核对、R23 UID/session transport；R30 还原刷新；R32 Windows 管道真实 SID/LUID/session 和实际 DACL 双向核验、discovery 文件身份和实际 ACL | D5 真进程异常、D6 跨 SID/UID、D7 独立 provider 协议实证；完整隔离与其他 Profile 数据/租约 ACL 仍待开发 |
| 04 · 运行时/契约 | 单 writer、CLI/事件；69 条命令，v16 DB，R24 `usage.scan_cancel` 跨 writer 取消 | 三端运行时及 ABI 验收；旧 Core 遇新 schema 不写，仍需正式升级/降版验证 |
| 05 · 编排 | DAG/邮箱/阻塞/公平性、预算 scope、内部委派、真实持久化槽位与停止后释放 | 真三 Task 询问/拒绝/允许/二次改码、真实进程停止和重启恢复；1/3/5 actual Worker 性能 |
| 06 · 身份/CLI | UID/登录 session 约束、实例发现、私有 proof/租约，严格拒绝代次/epoch；R32 Windows 管道及 discovery 文件身份/权限实查、驻留续轮前重新核验持久化绑定 | 完整 Windows profile ACL 与服务签名身份、CLI 原请求跨终态完整证明、三端安装/权限负例 |
| 07a · 授权 | 已有 grant/人类/worker 交集、Vault epoch，R25/26/27 逐动作复核；R30 完整祖先链、撤销/收窄/换代重放 fence 与最小回执 | 每个真实业务域独立 session/object 授权、出口和注销；不能沿用主窗口身份 |
| 07b · 审批 | owner/preview hash/dispatch/budget/device generation 检查，R30 恢复时冻结 | 多窗口/IME、本人真实认证轮次与副作用并发实测；无 MFA broker |
| 07c · OS 隔离 | Linux bwrap 断网、已知独立 HOME/退出证明，Windows Job/Named Pipe 与 macOS 停止证明保留 | Windows AppContainer 及目录完整 ACL、macOS 实际文件/网络隔离、Linux 受信目的端网络中介，均是开发缺口，不是仅缺凭据；缺项关闭 |
| 08 · Git/工作树效果 | 命名隔离树、Git ref/树 OID、checkpoint/保全、未知结果、不覆盖，R28 本地文件/归档；R34 当前 Unix 受管工作树分支/HEAD 引用及 base OID 核验（非对象完整性） | setup 审核实际执行，完整三端孤儿核对、真实取消/资源回收，保留而非盲删；Windows/reftable、分支其他动作尚未接通 |
| 09a · Claude Code | stream_json 协议/turn 权限适配，严格 cap 能力条件，旧聊天保留 | 已登录受管真实两回合、决策/退出/恢复、硬限额真账单；跨平台隔离链 |
| 09b · Codex | JSON-RPC typed id、thread/turn、批准一次，reserve（非硬 cap） | 真实 app-server 版本双回合、断流/恢复、请求与账单一致性 |
| 10 · ACP | v1 协商/session/permission；v2 明确不降级/不派发 | 至少一个真实 v1 登录/驻留/load；**ACP v2 独立 actor 未实施完** |
| 11 · 迁移 | 旧线程幂等/损坏隔离，v12 设备授权代次，v13 automation；R28 SQLite 安全备份，R30 换代冻结 Run / 撤销待决 | 任务详情已显示冻结状态并关闭旧授权操作；恢复后重新审批并接续原 Run 的完整 UX 未接通（冻结旧 Run，重新建立经授权 Run）；三端旧包升级/回滚/真实备份 |
| 12 · 收件箱/UI | 五入口既有 Fleet、审批/Run tools、Usage 扫描取消、三模型与移动接续，R30 catalog 实际边界、旧代次恢复及冻结 Run 只读历史 | 三端 native/browser、双语主题/字号、分离窗口和 IME；完整旧聊天/多屏和崩溃回归 |
| 13 · Diff | 基线的多行锚点、重命名、快照/二次修订、检查点 | 多仓同 SHA、重命名重复行、实际批注二轮改码和 UI 证据 |
| 14a · 用量 | R24 真实 scan job/cancel、分来源去重、代理、R27 严格 ledger/未知/迟到 | 账户接入与真实 price table、完整 restart resume 作业调度/写者解耦、长日志实际吞吐 |
| 14b · 用量 UI | 双 provider 投影、九位精度、取消、未知与周期结束清晰 | 真实发票/账户/fork/轮转对照，不以模拟费用签收 |
| 15 · CLI 随包 | 既有 CLI 打包及契约、R23 跨主体发现约束 | 安装/同版本配对/升级/回滚/卸载保护 PATH、三端签名包实际验证 |
| 16 · DB | R25 SQLite 独立只读连接/身份/authorizer/时限/限制；八种 SQL 桌面已连目录、Redis 版本；R33 Unix 当前工作树静态 SQLite 普通表的独立有界 schema 投影，精确本人一次审批/撤权与 CLI | 11 类逐实例/版本/只读身份与取消重连；远程独立 Worker session、完整对象级权限、DDL/stats/分页导出缺失；未获资格禁自由 SQL |
| 17a · session/terminal/SSH/SFTP | 工作树受控执行器、主窗口固定会话读、SFTP 限读；R34 Unix 明确相对普通文件的 `fs.stat` 真实有界元数据；P3 远端原路径不扩展 | P1 独立固定会话 SSH exec/PTY/cancel、SFTP/FTP 写入、传输/审批/逐目标撤权实际入口未完 |
| 17b · workspace/Git/LSP | workspace.read/write、Git status/log/checkpoint/Diff、固定 LSP symbols/diagnostics 与有限数据库读 | 构建/测试/SDK、LSP definition/ref/rename/refactor、Git 其他操作以及可取消 bounded executor 统一接线未完 |
| 17c · 搜索/通知/剪贴板 | 授权树 `search.local`、R30 `search.history` 授权 Run 的真实 transient FTS5 多元数据源、真实通知、本人确认 clipboard 写 | 持久 FTS5 多源（工作树/跨会话历史等）、完整隐私投影与取消/恢复；剪贴板读取永久禁止 |
| 18 · 移交 | 既有脱敏 handoff.prepare/confirm/ack、收件人/代次、一次 Redis 版本票据 | 完整真实生产诊断 → 本人批准 → 独立代码任务 → 实际构建测试 → 远端交付；源正文不允许跨上下文 |
| 19a · 手机 | 配对、设备级 capability/epoch、精确 generation/审批 target、一用证明、R35 确认配对撤销的持久草稿围栏、设备级主动通知/回复 epoch、跨标签不可覆盖代次标记、旧快照停用及 UI 清除 | 真机能力选择/撤权并发、各端窗口与观察者，真实浏览器兼容 |
| 19b · 手机 | 设备加密草稿、R35 冷离线只恢复本机文字/手动重绑、旧匿名草稿隔离，create/clone 暂存授权发布、固定 HTTPS origin、已有关联 commit | SSH/各端 Git executable、安全 clone 即时网络取消、未知副作用对账、双向真机任务接续 |
| 20a · 适配器 | 42 项目录、3 协议路径+1 本地检查；其余不可派发 | 37 PTY 独立隔离/可靠帧与退出、ACP v2、真实原生子任务投影未完 |
| 20b · 竞速 | 既有 2/3 模型独立 worktree、checkpoint 和保全路径 | 真三 Provider/环境、安全恢复、未选树生命周期完整托管证据 |
| 20c · portable handoff | 既有两步 handoff/receiver 证明，R26 mobile 移交与权限复查 | 跨上下文投影、真实后续执行与回执全链、外部受信验证 |
| 20d · PR/CI | 分步 review/commit/push/create、旧 head 验证，R27 三组真实评论轮询读路径 | 真实有权 GitHub PR review/comment/checks/logs 用户入口及未知写入核对未完；无外部写权限、不自动合并 |
| 21a · 预算 | 多 scope 原子预留、检查溢出、未知费用不归零、精确 80%、周期到期 fail-closed、父子求交；R36 持久化原始 Run 修订链预算与派发时原子匹配；严格价表版本/来源/时间验证与未知估算 hold；v14 稳定 scope 主桌面人工闭合周期、历史保留与迟到正差额 | 多账户真实发票、可信现行价格、复合 scope 迁移/真实账期、跨周期在途及严格硬 cap；不能将 reserve 宣称硬限额 |
| 21b · 自动化 | Cron/DST/重叠/漏跑、签名 envelope/时间窗/限流、阻塞/恢复，PR 三游标/head/退避 | 真实服务 Webhook 兼容签发、长跑/10/8 阈值托管，完整运行时/UI/CLI 设置与异常对账 |
| 21c · 内部委派 | 真实 `delegate.task` 父子范围、同 Run/账号、原子创建预留/接管、级联取消；R30 全祖先 scope/expiry/revoke 复核，跳过不合规候选 | 真 Provider 父子并发/取消、预算和工具投影多层原生证据 |
| 22a · 能力补全 | R28 bounded 文档文件编辑/私有 undo 快照、Core Viewer 真实授权文本读取、真实 ZIP 目录/摘要与原子提取（R30 根句柄+私有暂存）、安全 backup、有限插件目录，模型传输底层（全零 digest 在 URL/文件/网络访问前拒绝）；R37 Unix worktree DOCX 直接正文段落真实文本读取、显式 scope 与 Core/CLI/UI | Core Notes 数据库/完整非文本 Viewer/实际 undo、S3/Azure Worker 独立 scope/上传/删除/签名 GET、DAP/隧道、实际 llm.chat/模型管理、下载 UI/IPC/重启未完 |
| 22b · 个人通信 | R29 grant 独立个人上下文（无代码工作树、未知出口或其他动作）、草稿/本人、跨 dispatch 未知发送阻断 | 邮件/日历/联系人实际 scoped adapter、附件和投影、发送副作用与核对未接通；未经本人批准不发送 |
| 22c · 浏览器 | R29 profile/真实 Core 数据根/空目录/HTTPS 精确域与跳转等政策 | 独立浏览器 DOM 和网络中介、缓存/Cookie 隔离与截图引擎未实现，策略通过仍不可执行 |
| 22d · 媒体/MFA | R29 本人及选择/本地优先/无明文门控；撤销无真实认证的模拟回执；R38 现有桌面 HOTP 同事务原子计数及失败拒绝 | 窗口选择/本地 OCR/ASR host、实际 target/round MFA broker、Agent HOTP 一次消费及跨代次恢复防重放与审计未实现，拒绝而非模拟成功 |
| 23 · 插件 | 实际 Core registry、最低稳定 SemVer/权限、精准撤权、受限真实 `plugin.list`；不改共享 schema | actual scoped RPC、签名/启停升级/离线包的 Fleet 权限、旧目录兼容与操作 drain 托管证据 |
| 25 · 测试性能 | 局部真实文件/SQLite/回环单元，静态检查、原用例保留、1/3/5 slot store；R31 增加 2 个 Cron 控件且 catalog 已同步；验证记录见分轮 | 三端 browser/native、完整 crash-regression/ui-contract、真实 Worker 性能与托管 receipts 未取证；最新 Rust 回归及失败修复见分轮 |
| 26 · 发行 | 69 wire/v16、旧数据/模块边界保留，拒绝无签名、无执行证明 | 未签发、未推送、未发布；三端包与 CLI 兼容、签名发行/G1–G11 未完成 |

## 2 · AC-01–15、17–19（全部保持开放）

| AC | 实际保护 / 开发增量 | 尚需真实验收 |
|---|---|---|
| 01 | writer、实例发现、v13；还原冻结旧代次 | 无 WebView、桌面/headless 互斥、关闭/升级、三端原生无残留 |
| 02 | 公平调度、单槽/1/3/5 容量、父子取消、预算 | 真三 Task 允许/拒绝/二轮改码，一槽 A/B/A、熔断 |
| 03 | CC/Codex/ACP v1 状态机、严格 id/epoch、v2 禁降级 | 指定真实版本，两回合，原请求、断线和无重复/权限副作用 |
| 04 | Unix UID/文件身份、Windows 首管道/双向实际 SID/LUID/session/DACL、CLI discovery、69 commands | Win 跨主体/私有 discovery 原生证明、完整 Profile ACL、三端 CLI 负例、lease/argv/环境泄漏检查 |
| 05 | 故障和 unknown、孤儿保全、R28/R30 no-overwrite/restore | 真四断点 kill/restart、资源和效果计数、对账/退出证明 |
| 06 | grant/Vault/SQLite/目标绑定、严格不可用；全祖先链及当前授权回执重放检查、读取不存正文；MFA 无模拟成功 | AppContainer/macOS/Linux 网络隔离、逐域越权/出口/原生目标、副作用与缓存泄漏检查 |
| 07 | 预览/owner/版本、手机精确目标/代次/单次证明、私有主动权限通知与旧回复 epoch 围栏 | 双窗口竞争/关闭并回、真机、IME、本人认证、超时无写 |
| 08 | 五入口与 Run Tools、扫描取消、catalog 准入声明及旧代次清理 | 三端两语言/主题/字号/尺寸、快捷键/IME/分离窗口、真实断线 |
| 09 | Diff 锚/工作树保全、ZIP/文档 no-overwrite 额外保护；R34 Unix 受管工作树精确分支/HEAD ref 与 base 比较、单普通文件元数据 | 两仓并发、setup、锚点重命名与真实修订、原 index/未选树保全；完整 Git 真机及 Windows |
| 10 | 有界双源 ledger、歧义拒绝、可取消扫描、未知 ≠ 0；R36 checked 成本、过期或未验证估算不作结算 | CC/Codex 实际日志/账单/真实账户/价格、轮转/fork、长扫描重启 |
| 11 | SQLite 资格/只读身份和 8 SQL 固定目录，Redis 版号释放；R33 明确单表审批/独立静态 schema 投影 | 全 11 引擎实例只读资格、取消/重连/禁写、逐对象独立 Worker |
| 12 | handoff 预览/脱敏/收件人、代码/个人域互斥 | 实际生产诊断→独立代码任务→测试/交付，收件人变更/撤销拒绝及出站清单 |
| 13 | v12、精确设备/target、加密草稿、设备独立 capability revision/回复 epoch、clone 原子发布 | 授权/观察者真机、建项目/clone/commit/双向接续、撤权重连 |
| 14 | 多 scope unknown/80%/周期停止、Cron/DST、Webhook 防重放、PR head/三游标、祖先授权撤销挡住排队与恢复；R36 原始 Run 修订链真实预算约束 | 真实并发/成本、Webhook 真实入口/长跑，10/8/退避/恢复与 hard-cap |
| 15 | 真实 registry 与稳定版本/权限、精准撤权，实际 inventory projection | 签名旧新目录/离线包/模块安装启停升级、真实 scoped host 操作与 drain |
| 17 | v13 迁移、在线备份 scrub/check/no-overwrite，generation 冻结 | 旧数据升级两次、实际还原与重新授权、降版/卸载及三端签名 CLI |
| 18 | 42 项逐项边界、代次/连接结果失效、2/3 竞速、portable handoff、分步 PR | 38 未验证不可派发、实际原生子任务、三模型与恢复、Remote PR 独立审批/未知效果 |
| 19 | 真实有限域/策略探针诚实区分，下载底层严格校验/取消，R37 有界 DOCX 直接正文读取，不可用不注册 | 剩余域真实 connector、live tab scope、代理、下载 IPC 复用/断点、模块禁用时取消与清理 |

## 3 · §5.2 全部 19 域：实际动作、主体和剩余边界

| 域 | 已接入的实际子集/等级 | 未接通、禁止或还需独立认证 |
|---|---|---|
| 1 会话管理 | **受限** `live_reads` 主窗口已连对象；Redis 版本一次票据和目标级 revoke/status | 通用 session.list/get/create/duplicate/quick_connect 及独立 worker session；production 修改/删除禁止，秘密永不返回 |
| 2 终端/SSH | **底层** `run_controlled_command` Linux 隔离执行器且断网；P3 远端保留但不属于本次 | P1 固定 SSH exec/PTY/尾部/capture/端口转发独立身份未接通；工作区命令入口缺失；无可靠隔离不启动 |
| 3 文件/SFTP/FTP | **接入** 工作树限制读/原子写、R34 Unix 当前 worktree 明确授权 `fs.stat` 非枚举无内容元数据；**受限** 已连接主窗口 SFTP 顶层/小 UTF-8 read | 根句柄逐组件与同 UID 恶意竞争残余；通用目录/跨平台 stat、移动/删除、SFTP 上传/下载/写、FTP scope/取消未全接入 |
| 4 代码工作区 | **接入** workspace.read、worktree.write、授权树搜索、隔离 Git 工作树 | `workspace.build/test`/语言 SDK 与本地命令的统一授权入口、树和跨平台沙箱未完 |
| 5 LSP/DAP | **受限** 主窗口 symbols/diagnostics、DAP 线程数量 | definition/references/refactor/rename dry-run、受控 DAP 启停/断点/step/variables/evaluate 未接通 |
| 6 Git/PR/CI | **接入** status/log、Diff/Review、checkout/checkpoint/race、分步交付；R34 Unix 受管链接树精确当前分支/HEAD 引用读取，不启动 Git、不声称对象验证；PR watcher 三类评论 API 读取需可信连接 | blame/branch list/write/stash/rebase 等通用域、Windows 与其他 ref layout 未完整；实际 PR review/comment/checks/logs、push/create 及未知写核对待真实凭据和适配；禁止自主 `pr.merge` |
| 7 数据库 | **接入受限** SQLite 静态只读具名文件；R33 Unix Worker 精确本人一次审批的静态普通表结构独立投影；**受限** 8 SQL 已连会话固定 table/column | 远程独立 Worker、Catalog/index/stats/DDL/分页/取消与重连的各 engine 资格；资格缺失自由 SQL 关闭 |
| 8 Redis/HBase | **受限** Redis 公共版号、一次独立票据与撤销 | Redis keys/get/set/del、HBase catalog/get/scan 未接；禁止任意命令/shell；无生产写 |
| 9 搜索与本地数据 | **接入受限** `search.local` 实际授权树查找、有界/现有脱敏；`search.history` 独立精确 Run scope 或本人 coordinator 确认，FTS5 检索实际 Run/Task/事件元数据，仅返回 entity 引用 | 持久 FTS5 全部数据来源/跨会话历史、完整来源授权及秘密检测/出口投影、取消/索引迁移 |
| 10 S3/Azure | **受限** 实际桌面连接 list bucket/list object/head/16KiB UTF-8 get | Worker bucket/prefix 精确独立会话、put/delete/短期 GET 签名链接、代理/取消/回执未接通 |
| 11 笔记/文档/归档 | **接入受限** 授权工作树文本 notes.write/document.edit、私有 undo（Windows 旧文件无 ACL 证明拒绝）；`viewer.read` 实际 Core ScopedRoot、文本 codec、完整 SHA-256；`archive.list` 实字节摘要/条目，批准后原子不覆盖提取（R30 Core 根句柄和私有暂存，Windows ACL 未证则拒绝）；R37 Unix 当前工作树 DOCX 直接正文段落文本，明确授权、实际 ZIP/XML、无外部资源 | 不是 Core Notes 数据库服务；notes.search/read、完整非文本 Viewer 文档与实际 Undo UI/操作、各种格式、全面路径竞争隔离未完 |
| 12 邮件/日历/联系人 | **策略门控** Confidential/local:personal、代码/任意未知出口互斥、独立上下文、draft/person/跨 dispatch 未知发送阻断 | 所有实际 mail.search/read/draft/send、calendar list/create、contacts 未绑定 scoped connector；不输出个人正文，不发送 |
| 13 浏览器 | **探针** 实际 Core 私有数据根、独立空目录、HTTPS 精确允许域、跳转复核 | 非真实浏览器，未绑定 DOM engine/独立网络与 cache，open/navigate/snapshot/click/type/screenshot 不可执行；个人 Cookie 不复用 |
| 14 截图/OCR/语音 | **策略门控** person-only、有效选择候选、local egress 与真实 Vault 锁 | 可信窗口/选区、local OCR/ASR host/选择内容范围及输出脱敏未接；不以请求参数冒充本人选择或采集结果 |
| 15 隧道/代理/本地服务 | **受限接入** 回环 HTTP 固定纯文本预览 start/status/stop + TTL，非任意服务；实际 cron | 独立 tunnel.list/start/stop、SSH 受限隧道及安全取消未接通；公开绑定、高危服务、SocksCap 永久禁止 |
| 16 Vault/MFA | **接入边界** Vault epoch/锁定撤权；**探针** MFA 本人、目标、认证轮次与禁空值；R38 实际桌面 HOTP 原子推进/持久防重复（非 Agent） | 真实认证 broker、Agent 一次授权与 HOTP 目标/轮次仍未绑定，无成功模拟回执，无 secret/OTP/明文填入 Agent |
| 17 通知/剪贴板/备份/LLM | **接入** notification 实际事件、确认 clipboard.write_text、backup.status/trigger 安全一致性脱敏发布（区分缺失与未知状态，存在不代表完整性验证）；**底层** 验证下载（零 digest 拒绝） | `llm.chat` scoped 入口、模型目录/管理下载 UI/IPC/proxy/cancel/resume、通知/剪贴板各端实测；B-MODEL-DIGEST 3 个模型与 3 个平台 sidecar 缺真实可信摘要；clipboard.read 与 backup.restore/delete 禁止 |
| 18 插件 | **接入受限** `plugin.list` 实际已安装 registry 投影（worker 仅授权 slug）；**探针** 启用/稳定版本/权限下限/精确撤权；保留 schema | `plugin.invoke` 无 scoped RPC，安装/启停/升级的 Fleet 审批及签名取证缺失，不能将 host 存在视为可执行 |
| 19 WSL/串口/nettools | **未接通** | `wsl.list` 没有 Agent scoped 执行接口；串口/nettools 后端尚缺，保持禁用 |

### 3.1 · 11 类数据库逐引擎边界

| engine policy | 当前 fleet 实际可用 | 自由查询 / 必需证据 |
|---|---|---|
| sqlite | 静态普通文件、独立只读连接，固定目录；桌面资格查询；R33 Unix 当前 worktree 内通过独立内存只读 SQLite 投影特定普通表列及类型亲和性，一次精确本人授权；禁止 WAL/journal/链接、替换作废 | 已有 R25 实文件单测；R33 Core 新单元待实际运行（首次编译链接资源不足）。Worker 非任意查询，Windows、WAL 和全量跨平台快照/隔离未完成 |
| postgres | 已连主窗口固定表/列目录 | 独立受限角色、真实 fixture 版本、写拒绝/取消/重连待本轮托管 |
| panweidb | 同上（依实际驱动/连接） | 同上；具名实例与版本/账号欠缺 |
| mysql（含 MariaDB） | 已连主窗口固定目录 | 独立 readonly 账号/目标 ACL/版本及当前 SHA 复测 |
| oracle | 已连主窗口固定目录 | disposable 实例、最小权限/只读证明、取消/重连 |
| sqlserver | 已连主窗口固定目录 | disposable 实例、最小权限/只读证明、取消/重连 |
| starrocks | 已连主窗口固定目录 | disposable 实例、查询限制与取消/重连证据 |
| clickhouse | 已连主窗口固定目录 | readonly profile / 限对象 / cancel reconnect 证据 |
| presto_trino | 已连主窗口固定目录 | 逐 catalog 角色/版本与取消/重连；不假定两方兼容证据 |
| redis | 固定公开版号与一次 Worker 释放 | 类型化 keys/get 等独立 ACL 未实现；禁止任意命令透传 |
| hbase | 无独立 Fleet 实际查询 | 独立目标 ACL、catalog/get/scan 分页与取消；禁止 shell |

历史 PostgreSQL、MariaDB、Redis 实例记录仅参考。不得将方言政策表、静态目录或旧 SHA 资格视为本轮实例验收。

## 4 · 42 项 Agent 预设（真实准入层次）

`agent_catalog()` 返回适配器 `support` 和单独 `executionBoundary`；UI 不再单靠 `Supported` 宣称此主机可运行。
三条外部协议为 `managed_prerequisites`（要求可靠隔离/受信凭据与网络，缺条件不启动）；一条 Built-in 为 `local_inspection`（不生成外部 actor）；剩余 38 项 `not_dispatchable`。历史 PTY OSC 增量解析不是完成适配。

| # | ID | 传输 | 实际支持 |
|---:|---|---|---|
| 1 | claude-code | stream_json | 协议接入；真实登录两回合/严格 cap 与隔离网络待证 |
| 2 | codex | json_rpc | 协议接入；真实登录/断线恢复与 reserve 账单待证 |
| 3 | acp-gemini | acp_v1 | 协议接入；真实版本、session/permission 和受管环境待证 |
| 4 | acp-v2-preview | acp_v2 | Unverified，不可派发；不得回落 v1 |
| 5 | builtin-llm | builtin | 受控本地检查/计划，不是任意模型或外部 actor |
| 6 | aider | pty | Unverified · 不可派发 |
| 7 | amp | pty | Unverified · 不可派发 |
| 8 | augment | pty | Unverified · 不可派发 |
| 9 | cline | pty | Unverified · 不可派发 |
| 10 | continue | pty | Unverified · 不可派发 |
| 11 | copilot-cli | pty | Unverified · 不可派发 |
| 12 | cody | pty | Unverified · 不可派发 |
| 13 | cursor-agent | pty | Unverified · 不可派发 |
| 14 | devin-cli | pty | Unverified · 不可派发 |
| 15 | droid | pty | Unverified · 不可派发 |
| 16 | goose | pty | Unverified · 不可派发 |
| 17 | junie | pty | Unverified · 不可派发 |
| 18 | kilo-code | pty | Unverified · 不可派发 |
| 19 | kiro | pty | Unverified · 不可派发 |
| 20 | mentat | pty | Unverified · 不可派发 |
| 21 | opencode | pty | Unverified · 不可派发 |
| 22 | openhands | pty | Unverified · 不可派发 |
| 23 | plandex | pty | Unverified · 不可派发 |
| 24 | q-cli | pty | Unverified · 不可派发 |
| 25 | qwen-code | pty | Unverified · 不可派发 |
| 26 | roo-code | pty | Unverified · 不可派发 |
| 27 | sweep | pty | Unverified · 不可派发 |
| 28 | swe-agent | pty | Unverified · 不可派发 |
| 29 | tabby-agent | pty | Unverified · 不可派发 |
| 30 | trae | pty | Unverified · 不可派发 |
| 31 | windsurf-cli | pty | Unverified · 不可派发 |
| 32 | zed-agent | pty | Unverified · 不可派发 |
| 33 | mistral-vibe | pty | Unverified · 不可派发 |
| 34 | deepseek-coder | pty | Unverified · 不可派发 |
| 35 | kimi-cli | pty | Unverified · 不可派发 |
| 36 | glm-code | pty | Unverified · 不可派发 |
| 37 | minimax-agent | pty | Unverified · 不可派发 |
| 38 | doubao-code | pty | Unverified · 不可派发 |
| 39 | tongyi-lingma | pty | Unverified · 不可派发 |
| 40 | baidu-comate | pty | Unverified · 不可派发 |
| 41 | tencent-codebuddy | pty | Unverified · 不可派发 |
| 42 | custom-pty | pty | Unverified · 不可派发 |

## 5 · 具名 BLOCKED（环境 / 外部授权），与开发缺口分开

| ID | 缺失条件 / 影响 | 解除和复测 |
|---|---|---|
| B-PROV-CC | 隔离条件满足后的合法测试账号、固定 Claude Code 版本、真实价格/账单；AC-02/03/07/10/14 | 受信 runner，专用一次性仓库与账号，记录两回合、允许/拒绝、取消、用量实际数额与硬限额；先完成网络/OS 隔离开发 |
| B-PROV-CX | 专用 Codex app-server 账号／固定版本；AC-03/10/18 | 同样隔离确认后，真实绝对路径启动、双向 RPC 两回合、断线恢复和真实账单；不得声称 reserve=硬限额 |
| B-PROV-ACP | 已登录且支持至少一个 v1 的 provider/固定实际版本；AC-03/18 | v1 驻留与 load/权限真实证据；v2 与 PTY 是待开发工作，不以缺账号代替 |
| B-WIN / B-MAC | 可用 Windows/macOS 受信原生 runner、真实 ACL/SID/AppContainer、文件和网络证明；AC-01/04/05/06 | 先完成隔离实现，再针对匹配 SHA 的 QA 原生包验证进程树、跨主体、失效、网络与文件边界；禁止共享宿主网络降级 |
| B-DB-11 | 全部 11 engine 一次性实例、版本、独立只读账号和受控取消/重连 fixture；其中 SQLite 本地静态文件有实测 | 同 SHA 受限身份、服务端 RO、读/取消/重连、写尝试前后 checksum；真实 fixture 独立于个人数据库；AC-11 |
| B-SSH-SFTP / B-FTP | 封闭测试固定会话/独立最小权限账号与临时远端目录，无个人凭据；AC-06/11/19 | 完成 P1 受控后端接线后托管执行；实际端点身份/目标与清理/取消。P3 外部环境单独保持历史 |
| B-MODEL-DIGEST | 随包 `src-tauri/resources/models.manifest.json` 的 3 个 GGUF 模型与 3 个 llama-server sidecar 均为全零 SHA-256 占位符；无受信发行摘要/模型和实际隔离 sidecar；AC-06/19 | 由正式发行来源发布、核验版本固定的非占位摘要及可信模型/sidecar 包；先完成独立模型 manager/job/代理/IPC 和本地执行隔离，再以受控镜像/本地模型进行取消、Range、摘要、启动与重启验证；不得将已存在文件当作校验。 |
| B-OBJECT | 一次性 S3/Azure bucket/container 精确 prefix、受限 credentials、可核对上传/删除与短期签名；AC-06/19 | 先完成独立 Worker connector 与批准/目标绑定，再测严格 ACL 和未知效果，不向个人对象写入 |
| B-GITHUB | 授权真实测试组织/仓库、PR、粒度化 GitHub credential；禁止本轮未经授权 push/PR/workflow | 真实评论、Review/Checks/logs、30s/2min 长跑、10/8、head 变更与失败恢复；分步批准、绝不自动合并；AC-12/14/18 |
| B-MOBILE | 合法测试配对设备、三端匹配 QA app 与移动真机/网络/离线 fixture；AC-07/08/13 | 真机操作/观察者负例、撤权/重连、草稿、真实 repo clone/commit/双向接续；保留精确代次证据 |
| B-PERSONAL | 专用测试邮件/日历/联系人、独立 browser/profile 和本地 OCR/ASR 模型、授权 MFA 目标；无个人凭据或真实消息写入 | 在实际安全 broker 完成后逐目标托管；明确本人选择/批准、数据与代码隔离、模拟外部效果不能验收；AC-06/12/19 |
| B-QA-HOSTED | 用户未授权推送或触发 GitHub 工作流；无当前 SHA runner receipts | 授权后 exact cases `TC-AGENT-001`–`036`（新增 036 浏览器只读冻结状态）、`TC-WS-011`、`TC-MOBILE-003`，三端 browser/native-release、ui-contract 与完整 crash-regression；取 selection/ci-summary/runner_receipt/source SHA/case digest；AC 全部 |
| B-SIGN-RELEASE | 签名与发布专用凭据、三端包、正式升级/回滚、G1–G11；无本轮发行授权 | 同 SHA core-only/full crash-regression，`first_release_run`、signed capabilities 受信 dispatch、平台/包身份/签名清单和审计；AC-15/17 |
| B-PERF | 真实 1/3/5 Worker、固定 Provider/隔离环境、对比 baseline、同 SHA 托管指标 | 记录 startup、event/DB、slot、取消延迟、p95/资源峰值、进程终态与负例；本机 store 计数/时间不是生产性能验收 |

**独立开发缺口**：表 1、3 已逐项写明；特别是各平台强隔离和网络中介、ACP v2/37 PTY、独立业务 Worker session/connector、真实模型 manager/下载 IPC、mail/calendar/contact/browser/media/MFA broker、真实 scoped plugin RPC、跨域 UI/CLI 与恢复授权流程。即使提供全部账号和 runner，也不能立即把这些项签收。

### 5.1 · R39 再核查及 R40–R43 更新：可实施开发优先队列（非环境 BLOCKED）

以下按安全/正确性与依赖排序，依据实际生产入口与最新设计 §5–8、10–11，而非再抄历史完成声明。这里列出的项目均仍属**未完成开发**；其现有子集及已实现待验证的测试条件见各具体分轮、表 1–4。不应因无账号或 runner 跳过本地可编码、可单元验证的部分。

| 优先 / TASK | 生产源码实查与可实施下一步 | 已有证据 / 必需新测试及依赖 |
|---|---|---|
| 1 · 21a/14a · 价表与预算可信度 | R36 已接入 `pricing_fetch` / `pricing_table` 真实有界表校验、不可覆写同版价格、checked fixed-point；`usage_ledger`/`budget_reconcile` 将过期/未验证/非精确 model 估算仅用于显示，未知 hold 不释放；接续绑定同一请求模型与首次定价快照、复核有效区间/精确金额，真实 reported cost 保持优先。路由可显式清空并保留无参数重试语义；R43 v16 价格观察窗口/当前刷新指针、路由与请求代次及实时 Vault epoch 发布保护。**剩余开发**：可独立验证的签名/API 可信现行价格来源、明确账户归属和真实发票折扣/计量合并，逐账户账期与严格 cap；不可因缺供应商账号跳过 Core authority/receipt 模型。 | R36 接续实际源码+SQLite 红测新增 5 项均失败，修复后 16/16；R43 完整 Core 价格账本 11/11、刷新路由 4/4（本地回环 HTTP）、v16 迁移与备份恢复通过。托管 HTTP 及真实账户发票待验证。新增 signed/version/revocation/source mismatch 与可信价格回滚的负例，真实供应商签发/账单外部条件单列。 |
| 2 · 21a · 周期续订/结转 | R36 接续 v14 `budget_cycles` 对稳定 scope 增加主桌面人工确认旧边界的原子续期、历史记录与闭合时金额归档、已结算旧记录迟到正差额结转、旧未知/在途拒绝及独立 80% 警告；普通策略编辑不能清除原结束时间。R42 v15 独立 trigger budget、claim/resume 实时资金契约、确认退出与费用对账分离及按 scope 判断 fenced 影响；未知费用不释。未替代真实 provider 账期。**剩余开发**：跨周期在途与未决持续管理、复合账户 scope 显式替换/继承（旧过期域仍挡住派发）、真实供应商账期及全实际 revision/automation 匹配验证。 | `budget_cycle_tests.rs` 的周期/迟到修正、回滚、主窗口 wire、v13 迁移及持久恢复，以及保留的 `r31_budget_tests.rs`/`budget_store_tests.rs`；独立实际源码 SQLite 9/9；R42 完整 Core budget_cycle_tests 9/9、r42_ 5/5（组间有重复），含独立 Cron 与历史 fence；同 SHA 托管真实迁移/原生和浏览器仍待执行。 |
| 3 · 03/06/07c · Windows 全私有 profile | `listener_win.rs`/CLI 已检查发现记录与管道身份；`writer_lease.rs` Windows 分支仍只检 reparse/类型和普通 OpenOptions，`store::OrchestrationStore::open` 对 DB/WAL/SHM 使用普通路径连接。复用 `taomni-profile-locks::windows_private_files` 证明真实根、锁、DB 集合和租约/proof 的权限、身份及生命周期（SQLite 自建 sidecar 需受控私有目录和实际 ACL）；提供安全旧数据迁移/拒绝并将诊断与普通应用启动解耦，禁止凭假 metadata 或裸路径修复。 | 现有 Windows 私有 discovery/pipe fixture、`writer_lease` 单测、TC-AGENT-013；补真实宽 ACL/链接/文件替换、不同 SID/LUID、SQLite WAL、升级与失败不改旧数据用例。原生执行需 B-WIN，但共享实现、交叉类型检查及不依赖系统的状态单测可继续。 |
| 4 · 02/07c/09/10 · 强隔离与真实 Provider | `provider_guard::sandbox` 非 Linux 直接拒绝；Linux 显式 `network=false` + `linux_sandbox::base_args`，已证明的断网不等于出站授权。实现单独可信目的地网络代理/协议与连接绑定、取消撤权实际切断、登录种子更新围栏，同时各平台构建真实 restricted token/AppContainer/ACL 或 macOS 受支持隔离/专用受控 executor；不允许 host network、主凭据或 naked fallback。 | `provider_home`/`provider_guard` 驻留重验、`cc_d4_tests.rs`/`codex_actor_tests.rs`/`acp_actor_tests.rs` 有协议/受控 fixture，缺真实 provider 文件/网络/凭据三端负例及实际两轮恢复。开发独立于个人账号；仅 TLS/真实登录、供应商两轮/限额及系统原生取证属外部条件。 |
| 5 · 14/21a · 多账户与归属 | `supervisor_events::persist_session_ref_and_backfill` 的 `sessions.profile_ref` 源于 `task.spec_json.accountScope`，实时/扫描 `usage_ledger`/`usage_reconcile` 用作相关标签；`budget_scope` 对未证账户保守匹配全部，自动化账户预算拒绝。不是已证账单主体。先加 Core 受信账户配置/identity proof/credential-instance-generation 绑定与未知状态，禁止将扫描标签或任务自报晋升为账单身份；持久映射和实际 connector receipt、来源审计、逐账户/周期价格和合并以此为依赖。 | 现有同请求去重与保守账户 scope 测试；补伪报账户、seed 轮换、相同 session/request 跨账户、晚到账单和撤权；外部账号仅阻塞证据/实际供应商身份协议及发票的验收，不阻塞权威 model/store/receipt 设计。 |
| 6 · 10/20a/21c · ACP v2、PTY、内部 MCP | `adapters.rs` ACP v2/37 PTY 未准入，`acp_actor.rs` 实际 `session/load/new` 只接 v1 且 `mcpServers: []`；`domain_dispatch_p2::delegate.task` 调 `delegate_mcp::handle_internal_delegate_task` 已是内部 IPC 业务动作，不是完整 MCP transport。新增 v2 独立 actor/session+replay/permission/未知插入、受控 PTY 真实停/帧语义及 scoped 只内网/本地 MCP `delegate_task` transport，使用同一父子授权/预算/取消原语，不启用 P3 外部 MCP，不复用 v1 load 或从模型文字获取权。 | 现有 `acp_v1_two_turns_resident_only_permission_guard_and_v2_mismatch_rejection`、`ordinary_creation_budget_tests`、`r5_p0_mcp_delegate_tests.rs`。补 v2 协议向量、早通知/idempotent resume/unknown、授权失效和实际 provider transport/cancel；协议/本地 fixture 工作可做，指定真实版本/账号需托管。 |
| 7 · 16–22 · 独立域执行先于连接器扩张 | R33 SQLite 独立单表审批与 R37 DOCX 是真实有界子集；`live_reads.rs` 多数调用现有桌面对象，`db_qualification` 资格不等于 Worker 身份；`controlled_exec` 仅底层、`domain_dispatch_p2` 个人域 fail-closed，`domain_dispatch::plugin.invoke` 有 registry 权限校验但无真实 scoped RPC。下一阶段先独立 session manager（主桌面批准/精确对象/凭据 lease/取消审计）与持久 operation receipt，接 PostgreSQL 等固定读；同时 Unix 已存在安全句柄路径可推进 worktree build/test/同路径 undo，不能以策略门控、主窗口共享 session、任意命令透传冒充功能。 | 已有 SQLite 单次与 DOCX 有界投影真实新回归（实际 Core 运行须取证）、R30 FTS、Git 分支 unit；需各目标的具体入口/取消/结果/重连/泄漏负例与独立真实 fixture。仅远程真实实例/凭据、模型摘要、真实签名 broker 属 B-*；connector 与生命周期仍开发。 |
| 8 · 11/12/25/26 · 恢复、保留/清理与发行准备 | `store::reconcile_generation_authorizations` 将旧 active Run 冻结并撤销旧权限，`backup` scrub 保留历史；任务详情当前没有本人 fresh grant 的明确可核验恢复原 Run/等价独立新 Run 接续（不得令旧授权复活）。详设 §11.4 的 90d 审计/92d usage/归档 30d 内容留存和删除预览需持久 policy、依赖/unknown 保全与实际受管文件/索引清理；目前不可把旧备份或清理守卫当完整生命周期。同步新增 schema/release compatibility、真实 app/CLI wire 与恢复 UX；性能先建真实受控 1/3/5 Worker fixture 指标收集（startup/slot/cancel/DB/内存/清理），现有 `slot_capacity_one_three_five_never_reuses_unconfirmed_worker_slot` 仅 store 容量。 | `store/{restore_tests,legacy_import,upgrade,backup}.rs` 现有幂等迁移/安全备份单测，TC-AGENT-036 冻结只读；增权限重建/迁移二次/清理确认/崩溃对账、老 schema 拒写和真实 worker 指标案例。开发/fixture 不需签名；匹配 SHA 三端安装/旧包升级回滚/G1–G11、真实 provider 性能、native/browser/crash/ui-contract 仅需授权托管取证。 |

**仅缺外部验证与未开发应分别登记**：上表各生产子集（Windows discovery + pipe、Unix SQLite 单表、Git HEAD 引用与单文件 stat、Unix DOCX 文本、移动离线草稿/capability epoch、桌面 HOTP 原子计数、R36 有界价格表和 unknown settlement）若最终 source 合并且单元/构建通过，仍为“已实现待验证”，其真实 Windows/各平台/浏览器/设备/签名回执属于 B-WIN/B-MAC/B-MOBILE/B-QA-HOSTED/B-SIGN-RELEASE 等。尚无独立 connector/session/network/账单身份/IPC 的动作则是“未完成开发”，不能归入 B-*。R39 未签收任何完整 TASK/AC；本次复核为源码审计，不新增执行证据。

## 6 · 本地检查、托管验证、正式发行

精确结果和分轮 SHA 见 [R23–R30 台账](rounds-23-30.md)。 R30 最终 Rust 196 passed / 0 failed / 11 ignored（含 8 mobile）、CLI 8/8、integration 仅编译通过，Fleet 20/20、tools 230/0/4；`pnpm build`、`check:refactor`、QA 静态 audit 通过。全仓格式检查仍有 55 个未改基线差异。 全量 Vitest 期间发现飞书与 ASR 的独立代理设置回归；已将 `91be7244e` 原始 tracked 源码以 Git archive 提取到隔离临时目录，复用同一安装依赖单独运行 `FeishuAdapterSettings.test.tsx`、`AsrPanel.test.tsx`，结果 17 passed / 2 failed，复现相同两个失败（代理字段为空与找不到 Connected 状态）。本轮不改设置模块或弱化断言；全量 `pnpm test` 9057 passed / 5 failed / 23 skipped，4/1091 文件失败。当前两编辑器文件组合复测 254 passed / 1 failed / 19 skipped，TypeScript 导航与未保存 buffer 恢复通过，Java 导航仍失败；基线 R22 WorkspaceEditorLifecycle 13/13、导航定向 2/2 通过；R22 完整 CodeWorkspaceTab 241 passed / 1 failed / 19 skipped，失败项不同（项目级配置切换）。当前 Java/TypeScript 导航独立定向最终 2/2，不能认定组合运行失败是同一既有基线或已解决；不得将定向结果替换原全量结果。Fleet 20/20 定向通过，工具契约 230/0/4、三端 38 IDs 静态规划 9 entries / 0 gaps / 0 unreviewed；精确最终 Rust、CLI、构建与编译记录见台账。基线复现不等于正式签收。本机严格限单元/契约/静态/格式/构建；integration 只编译，未执行托管或签名用例。计划与审计不能算验收。若当前 HEAD 未获对应 hosted receipts，视所有 AC 未签收。P3 原能力不扩展，仍需既有回归。
