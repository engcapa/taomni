# Taomni Agent 平台 R31–R39 开发与证据台账

基线：`5a22afdd4`（R30）；开工时 `feat/agent-platform-design` 工作树干净。
本台账以 [TASK / AC](delivery.md)、[R30 全量审计](final-p0-p2-audit.md) 和实际生产调用链为准，保留 §5.2 硬禁用边界及 P3 历史回归，不以目录、探针、构建、静态规划或模拟回执签收功能。

## 1. R31 · 最新评审整改

逐项源码、回归与剩余风险见 [R31 整改记录](../../docs-issue/taomni-agent-platform-code-review-20261227-r31.md)。该记录区分：未完成开发、实现待验证、外部条件阻塞及已验收。无对应新 SHA 的托管原生回执时，所有相关 AC 仍开放。

### R30 Vitest 遗留对照

| 遗留失败 | R30 记录 | R31 开发期间复测 |
|---|---|---|
| Java / TypeScript navigation in distinct, named group tabs | 全量失败；定向通过；组合有不稳定失败 | 当前源码两项均通过；R22 隔离源码定向通过，不足以证明已根治全量不稳定性 |
| Workspace editor unsaved buffer / original disk hash | 全量失败；定向通过 | 当前源码通过；R22 隔离源码定向通过 |
| Feishu independent proxy | R22 隔离源码复现同错误 | 当前仍失败，代理字段为空；保留断言 |
| ASR independent proxy / HF | R22 隔离源码复现同错误 | 当前仍失败，未显示 Connected；保留断言 |

四文件组合当前结果：**272 passed / 2 failed / 19 skipped**；R22 隔离源码的三种语言导航与恢复草稿定向共 **4 passed / 270 skipped**。没有以这些检查替代 R30 全量结果，也没有修改无关设置或编辑器断言。

### R31 本地检查（按实际运行范围）

- Fleet 定向 Vitest：`FleetFrozenRun` / `FleetP0bFeatures` 20/20；移动端定向 Vitest 8/8；工具测试 230 passed / 4 skipped / 0 failed。
- `pnpm check:refactor` 通过（921 native commands、274 facade exports、29 literal events、69 orchestration wire commands；空 UI lint 例外基线）。后续复审增量仍需重新检查。
- `pnpm build` 完成 TypeScript、refactor gate、移动及桌面 Vite 生产构建；仅现有 Vite 导入/分包警告。
- QA catalog 新增两个稳定 Cron 控件 ID；`audit --gate` 通过，原有十项 orphan 未增长。38 个选定 case 三平台 browser/native-release CI plan 生成 9 个执行条目 / 0 gaps / 0 unreviewed；该计划不代表用例实际运行。
- Rust 合并初次编译发现 E0502（委派 turnMode 借用），已修复。R31 本地源码 checkpoint `7ae287b53`；随后测试构建报 `ApiError` 缺少 `Debug`（两处测试已修正、不修改错误契约）以及与移动前端生成资源同时构建导致的旧 `include_bytes` 资产路径失效（前端生产构建已结束）。最终复审后的 Rust 单元与 integration 编译仍须实际取证，不以 checkpoint/旧编译替代。
- 后续提交 `753ce1e95` 修正移动测试类型，`322856b18` 为独立 R32 IPC 增量。`cargo check --offline --locked --test integration` 返回 0（只编译）。合并 Rust 回归 211 passed / 3 failed / 11 ignored；预算、授权、委派、PR 与 IPC 定向项通过；另对精确 mobile clone cancel/deadline 两项运行已编译 unit 二进制，2/2 通过。三项失败不可当作通过：两个下载测试默认临时目录受本机 umask=0002 影响被生产规则拒绝，改为明确私有 fixture 并新增组可写拒绝负例；旧 D5 用例（宽筛选误纳入既有跨进程测试）暴露 Frozen Run 遮蔽 EffectUnknown 的回归，恢复错误优先级并新增纯 SQLite 状态保持测试，不修改 D5 原断言；不再本地执行 D5，留托管复测。修正后的定向套件正在复测。
- 修复提交 `0091d7a55` 后定向真实 Rust unit 回归 **23 passed / 0 failed / 0 ignored**（`domain_download::tests`、`r31_authorization_tests`、`budget_store::r31_tests`、`delegate_mcp::ordinary_creation_budget_tests`、精确两项 clone 测试及 IPC writer 负例）。保留先前 3 个失败实测记录；D5 跨进程原用例本机不重跑。
- 提交后 `dev_contract --base origin/main --head HEAD` 返回 0；R32 对应静态审核 1366 个唯一用例、0 个错误、catalog 检查通过，TC-AGENT-013 计划成功。R32 的 `check:refactor`、38 个 case / 9 个条目 / 0 gaps / 0 unreviewed 计划再次通过。未派发远端工作流。

## 2. 后续工作包及验收状态

以下工作包必须以真实生产能力为结束条件，并逐项同步到 [最终审计](final-p0-p2-audit.md)。不得把可编写的代码归入环境 BLOCKED。对应账号、系统、托管或签名证据不能替代尚无实现的执行器。

| 轮次 | 目标 / 依赖边界 | 状态 |
|---|---|---|
| R32 | 三端隔离、可信 Provider 网络、身份租约与真实协议 | 部分实现：Windows Named Pipe 双向 SID / logon LUID / session、精确受保护 DACL 及单实例检查；已有受管驻留 Provider 续轮前重验绑定；实际 discovery 文件/受信父目录 ACL 与句柄操作新增；跨账户、完整 profile ACL、AppContainer、macOS/Linux 隔离和真实 Provider 仍开放 |
| R33 | 独立 Worker session、逐对象 DB/Redis/HBase、固定 SSH/terminal | 部分实现：Unix Core 工作树中的静态 SQLite 普通表结构独立读取，一次精确桌面本人审批、实时撤权、CLI；远程 11 引擎、独立身份与固定会话未完成 |
| R34 | 受控工作区执行、文件传输、LSP/Git、多源搜索及跨域交接 | 部分实现：Unix 受管链接工作树当前分支/HEAD 引用精确读取，Core/CLI/UI 接入；Unix 工作树内单普通文件 `fs.stat` 真实元数据投影；通用 build/test、其他 Git 动作、Windows、LSP/文件/移交仍待开发 |
| R35 | 移动监督与接续、真实 Agent/PTY、子任务、竞速/checkpoint/PR | 部分实现：手机冷离线恢复加密的配对草稿、仅本机编辑，重连按目标/version 核对及明确手动发送、已确认权限撤销清草稿、配对撤销持久围栏、设备级 capability 主动通知与回复授权 epoch 围栏；其余原生适配和完整真机接续未完 |
| R36 | 真实账户预算、价格/账单、Cron/Webhook/PR 与委派闭环 | 部分实现：跨 Run review revision 继承实际来源预算并在派发/恢复时检查所有来源 Run、组合/触发器预算；有界价表、checked 计价及过期/未验证估算不作结算，历史快照绑定；稳定 scope 的 v14 人工周期续订与迟到正差额；真多账户、价格账单、复合周期/在途、硬 cap、完整自动化仍待开发 |
| R37 | 对象存储/文档/Viewer/DAP/隧道/本地模型与 scoped plugin RPC | 部分实现：权限明确收窄的 Unix DOCX 直接正文段落文本读取、Core/CLI/UI 和真实 ZIP/XML 解析；完整 Word Viewer、文档撤销和其他业务域未完成 |
| R38 | 个人域、独立无登录态浏览器、可信媒体选择与 MFA broker | 部分实现：现有桌面 HOTP 原子计数/持久防重复；Agent 真实目标绑定 MFA broker 与敏感域仍未完成，缺可靠隔离及本人授权时保持禁用 |
| R39 | TASK/AC/19 域/42 预设/11 DB 全量再核查、性能、迁移及发布 | 已开展独立源码复审和具名开发优先队列，未完成全量性能/迁移/发行；不得仅因轮次截止宣称 P2 全量完成 |

## 3. 验证及授权

本轮不推送、不触发远端工作流、不发布，不读取个人凭据；托管 browser/native/真实实例、系统隔离与签名发行仍待用户授权后在同 SHA 取证。保留 TC-AGENT-001–036、TC-WS-011、TC-MOBILE-003 及原断言。仅运行仓库允许的本地单元、合同、静态、格式与构建检查，integration 仅编译。

## 4. R32 实际增量 · Windows IPC

`taomni-profile-locks::windows_identity` 读取真实 Win32 OS access token，绑定 user SID、AuthenticationId LUID 与 session。`listener_win.rs` 通过当前 SID 建立受保护的精确 GR/GW DACL、单实例限制及远程拒绝，校验实际管道权限和连线进程身份，在消费帧前另核验实际 writer token 并同步撤回 impersonation；`taomni-cli::transport_identity` 在发送任何 lease 数据之前用相同身份/实际 DACL 门槛验证服务端，使用 identification-only 安全 QoS。跨 RunAs/不同 logon 可能被有意拒绝。托管原生命名管道测试保留原断言并加入 GA ACL、匿名 writer 与 secondary instance 负例；真正不同 SID/LUID 的 fixture 尚无证据。复制实际 CLI、shared crate 及仓库锁文件至隔离临时环境的 Windows GNU `cargo check --offline --target x86_64-pc-windows-gnu -p taomni-cli --tests` 成功；完整 Windows Core 构建/真实原生执行未做。discovery 文件和 profile 目录 ACL、Windows AppContainer/restricted SID broker、macOS 隔离、Linux 可信网络中介、驻留 Provider 的持续凭据监测与 ACP v2 均是未完成开发，不因此项身份补强而签收 TASK-03/06/07c 或 AC-04/06。

R33 源码调查发现现有数据库桌面连接不可复用为 Worker 独立身份；Redis ACL WHOAMI 不能证明命令/对象权限或取消，不能只靠成功 GET 签收。后续优先独立 PostgreSQL 保存会话、最小权限角色、验证 TLS、对象级授权与固定目录读取、绑定 backend PID/开始时间的取消及明确 egress/用户审批；当前尚未实施，不列为外部环境阻塞。

## 5. R32 / R34 / R36 后续真实增量（合并验证）

- **R32 受管驻留 Provider**：`supervisor_resident.rs`、`supervisor_launch.rs`、`provider_guard.rs`、`provider_home.rs`、`supervisor_actors.rs`；轮换 lease 前及提交续轮前复用真实 resume 绑定核验（Core generation/instance、dispatch/epoch、Grant 祖先、工作树、可执行文件、登录种子、网络/读写限制、新 lease 的真实角色和主体）。失败先撤销 lease/事务 fence 后停止既有 actor，只有实际退出证明才处理 HOME；未知保留。已登记合成种子轮换 hosted Linux bwrap/UDS/真实进程第三轮拒绝用例与确定性本地 unit；TC-AGENT-006 原断言保留。未完成持续 Provider 凭据监测、真实付费账号证明及三种 OS 隔离网络中介。
- **R34 Git 当前分支引用**：`git_branch_read.rs`、`domain_dispatch.rs`、CLI `git-branch`、`FleetRunTools`。仅当前 active Run/Task/Dispatch 的 Core 登记 Unix linked worktree，授权前后复核、无 shell/网络/写入、限长 nofollow 文件句柄、精确 Core 分支与引用、稳定重复快照；拒绝其他 ref、symlink/hardlink、quarantine、stale/expired Grant、reftable。只报告实际 HEAD 引用与 base OID 的比较，不声称 Git commit 对象存在或完整性，也不支持 Windows/bare/reftable/分支修改。浏览器 preview 返回不可用而非捏造成功；TC-AGENT-035 新控件和原生真实 Git fixture 纳入托管。`FleetBranchRead` 定向 Vitest 1/1 通过，其他验证单列。
- **R36 跨 Run 预算继承**：`revision_budget.rs`、`diff_review.rs`、`budget_store.rs`；从 Core 持久化 `revision_origins` / parentage 解析实际完整来源，不允许 caller `originRunId` 或账户标签作为权威；创建 revision 前继承估算/模式/显式域，真实 claim/resume 追加所有实际历史来源 Run、组合及触发器策略，来源资金不明或不足时阻塞，保留合法未融资的待办而不启动 actor。新增连续 revision/旧缺估算/伪报来源回归并同步 TC-AGENT-026。没有供应商付费账户登录证明、真实发票及跨账号硬限额，不因此项增量签收 TASK-21a/21b/21c、AC-10/14。

R35、R37、R38、R39 未实现上述新增范围以外的功能；仍需继续逐项开发，不能将这些列为仅缺外部验证的 BLOCKED。

R37 同路径真实 undo 的生产链复核：既有 `local_document::edit` 仅写入私有旧字节快照，缺少快照与目标根/父路径 inode、编辑后版本与摘要、授权主体的持久绑定及崩溃阶段；简单 rename 可能覆盖编辑之后的外部更新。下一步需先实现持久 undo 记录/精确 person-only 授权、句柄锚定的 no-clobber hold/publish 与未知对账，再开放实际撤销 UI/CLI。未将旧快照或恢复副本视为同路径 undo，也未放宽现有文件权限。

## 6. 本地提交 / 最终检查

| 提交 | 范围 |
|---|---|
| `7ae287b53` | R31 授权、预算、自动化、下载、移动、回归及台账 |
| `753ce1e95` | R31 移动 clone 测试编译修正 |
| `0091d7a55` | R31 实际失败后恢复 EffectUnknown 优先级及 private partial fixture |
| `322856b18` | R32 Windows IPC 精确 SID/LUID/ACL 双向检查 |
| `2b308e761` | R32 驻留 Provider 续轮真实身份绑定检查 |
| `c390d3be2` | R34 Unix 受管链接工作树当前 branch/HEAD 引用 |
| `a9e7358d3` | R36 跨 Run 修订预算继承与源约束 |

最终开发源码（`a9e7358d3`）合并定向 `cargo test --offline --locked --lib` **24 passed / 0 failed / 0 ignored**，随后在同已编译 unit 二进制补跑准确 Provider/IPC/clone/普通委派六项 **6 passed / 0 failed / 0 ignored**（两次选例无重复，共 30 项）。`cargo check --offline --locked --test integration` 成功（只编译）。三项 Fleet Vitest 文件 **21/21**，移动端先前 8/8，CLI 在隔离锁文件副本的精确参数契约单测 1/1，`pnpm exec tsc -b` 与 `pnpm check:refactor` 通过；catalog 同步；QA audit gate 无 regressions、orphan 未增加。`dev_contract --base origin/main --head a9e7358d3` 通过；同 SHA 38 个 case、9 个分片、0 gaps、0 unreviewed 的静态 CI plan 通过。全仓格式检查仍有历史、非本轮修改的差异；`5a22afdd4..a9e7358d3` 全部变更 Rust 源文件定向 `rustfmt --check --config skip_children=true` 返回 0，完整差异 `git diff --check` 返回 0。真实 Git/Windows/Provider/跨进程用例保留并按环境执行，不以本机类型/单元/计划混称验收。

本轮暂未达到完整 P0/P1/P2 开发结束条件：R31-07 真实付费身份仍仅部分完成；R32/R34/R36 为局部生产增量；R33/R35/R37/R38/R39 后续可编码的能力仍未完成。现有 19 域、42 预设、11 DB 与 TASK/AC 矩阵见 [最终审计](final-p0-p2-audit.md)；没有新增已验收 AC 或 Agent 预设执行资格。

最终开发 SHA 的完整 `pnpm build` 返回 0，TypeScript、`check:refactor`、mobile Vite 和 desktop Vite 均完成；既有 Vite 导入兼容、分包大小及插件耗时提示保留。本轮未重跑全部 Vitest，R30 五项遗留按上文基线对照追踪，不把完整测试套件标为绿色。

## 6. 接续开发 · R32 Windows discovery ACL 与文件身份

从实际 HEAD `960933f2b` 继续，工作树初始干净。Core listener 和 taomni-cli 共用 `taomni-profile-locks/src/windows_private_files.rs` 与 `windows_identity.rs`。真实文件打开后验证当前用户 SID、DACL 保护、持久 ACL 本地卷、单链接及非重解析点；受信目录/祖先句柄检查，文件创建即施加精确私有 DACL，目录相对打开、替换和删除避免名称替换。兼容仅限可证明安全的旧记录，不静默覆盖不安全对象，不改动用户目录 ACL。CLI 在读取发现记录前采用相同验证，管道 SID/LUID/session 与实际权限检查不变。

- `listener_win.rs`、`taomni-cli/src/transport_identity.rs`；共享 ACL 单元断言、native 私有记录生命周期、目录继承/链接/宽 ACL 拒绝以及实际 CLI 读取回归；TC-AGENT-013 和 Windows 托管工作流已接入，既有 case 注册及依赖不变。
- 实际 CLI 与共享 crate 在隔离 Windows GNU target 的 `cargo check --locked --offline ... --tests` 通过；独立 listener 类型检查（Core stub）通过；改动 Rust 格式与 diff 检查通过。不是完整 Windows Core 构建、真实 Windows ACL 执行或已验收。
- **未完成开发**：完整 profile DB/lock/proof/lease ACL、每次调用跨生命周期的 canonical 目录身份、真实签名主体、AppContainer/SID broker、macOS/Linux 网络与文件隔离；对不可信目录的明确拒绝仍可能因原有启动耦合阻断其他后台服务，需要独立恢复 UX。
- **待托管验证**：真实 Windows ACL/链接生命周期、跨 SID、特殊卷、升级兼容与匹配源码回执。保留安全失效拒绝；未签收 TASK-03/06/07c，AC-04/06 仍开放。

## 7. R35 · 手机冷启动离线草稿与已确认配对撤销

- `mobile-web/src/OrchestrationPanel.tsx`：独立恢复此配对的 AES-GCM 本地草稿，不依赖成功获取 live snapshot，冷离线重开只显示本机未提交文字（不持久化旧问题/Run/审批或缓存允许决策），可编辑/丢弃未核对草稿，不提供发送；重连按 generation、dispatch 和 revision 核对，不自动绑定其他问题，版本冲突明确核对后仍须本人手动 Submit。旧请求的 storage read 不覆盖更晚的本地编辑。
- `orchDrafts.ts`、`live.ts`、`InstanceView.tsx`：确认回复能力失效后清除该配对草稿，确认设备撤销（HTTP unauthorized/origin denied 或事件 socket 4001）后持久本机 tombstone、拒绝在途/后续保存并隐藏面板；其他标签页收到 tombstone 时封闭，重新配对新 device ID 自然隔离。浏览器存储不可用时仍只内存保留，无法承诺持久性；断网期间无法知道远端新撤销，恢复时必须重新核对。尚需单项 capability 变更主动通知及跨标签页并发能力失效证据。
- 修复前新增两项挂载回归 2 failed / 6 passed（冷离线不显示、撤销后仍保留草稿）；相关实现后定向 5 个文件 34/34，再运行全部 `mobile-web/src` **22 文件 111/111**。原断言保留，新增真实 WebCrypto 单元 fixture、in-flight save 围栏、event 4001 与未打开面板时的已确认撤销回归。
- TC-MOBILE-022：新的可执行浏览器 oracle 验证 production bundle、真实浏览器 AES-GCM/IndexedDB/service worker、冷启动不执行 API 变更、重连必须明确绑定与手动提交、撤销；仅 HTTP/WS 远端边界为确定性 fixture，不以此验收真实 Rust listener/真机。TC-MOBILE-003 保留，现有政策/依赖、feature list 与 catalog 同步。QA audit 1367 个唯一用例 / 0 错误 / 原有 10 orphan 未增加；browser/native 留托管，不执行远端 CI。
- 仍未完成：单项能力撤销主动同步、自身真实移动接续/PR 工程链、三端真实 Provider/PTY/预设、赛车及 checkpoint 长期恢复。TASK-19a/19b、AC-07/08/13/18 保持开放。

## 8. R38 · 现有授权桌面 HOTP 原子推进与防重复

真实既有 `mfa_hotp_next` 路径（`taomni-mfa-engine/operations.rs` / `store/{accounts,mutations}.rs`、签名 MFA host `plugins/mfa/src/commands.rs`）。原实现自提交递增再另行 SELECT，可使两个独立连接返回同一计数，错误密钥/nonce 仍推进、整数溢出或历史非法值归零。现通过受限 UPDATE RETURNING 取得同一精确 sealed row，校验、解密与结果在 savepoint/上层真实写事务内一致，提交失败不释放结果；独立调用必须真实 autocommit 边界，host 保留自身 BEGIN IMMEDIATE 与 COMMIT。拒绝不可表示的 SQLite 计数及错误类型，不回绕或由非法值归零。保持既有合法桌面 wire/授权流程，不新增 Agent 读取 OTP 的接口。

- 隔离真实 engine + API crate，复用仓库锁的精确依赖版本/校验，仓库未改动之外的合成 DB fixture。原 21/21；原代码套用新测试真实红测：错误密钥后计数被推进、导入溢出和外层事务入口错误；真实 WAL 双连接用 test-only SQLite trace 确定性重排，原代码两次返回计数 (2,2)，应为 (1,2)。修复后全 engine 26/26（5 项新增），无失败或忽略，`/tmp/taomni-r38-hotp-patched-rebuild.log` 真实重编通过。测试用合成 RFC 数据，未访问个人密钥。
- TC-MFA-101 原 native 断言保留，解释实际独立计数/事务回归；托管 legacy-export Engine 的精确测试数同步为 26，policy/dependencies 及控件 ID 不变。本机未进行跨进程、签名模块、实际 MFA 登录。
- **未完成开发**：真实 Agent target/round MFA broker、本人审批消费与凭据租约、恢复旧备份的跨代次计数防回滚、前端超大整数契约、真实 OCR/ASR/邮件/联系人/日历/独立浏览器。禁止 Agent 获得 OTP/URI/密钥；TASK-22d、AC-06/12/19 仍开放。

## 9. R35 · 设备 capability 主动变更与回复代次

- `mobile/auth.rs` 将每个设备的 capability revision 与 reply authority epoch 持久化；快速撤回再授权仍使旧草稿失效。`streams.rs` 在现有 hello 中发送当前设备自己的 revision/epoch，并在真实 WebSocket 后续发送该设备专属、无 seq 的权限变化通知；不推进共享事件游标，不向其他设备泄露变化，重放及 live delivery 前再核对。`orchestration_routes.rs` snapshot 同步返回权威值。
- `InstanceView` / `OrchestrationPanel` 收到变化立即停用旧快照授权，重新读取真实 HTTP snapshot；新快照前不执行动作；在途异步旧回复不得覆盖有效草稿。`orchDrafts` 将加密草稿与 epoch 绑定，storage 变更清理其他标签页过期回复，保留旧无代次客户端的谨慎兼容，不在本机离线合成授权。
- 新增实际 auth 持久化单元、真实 socket 私有通知/共享 cursor 回归，以及挂载 Vitest 和草稿存储回归；TC-MOBILE-003 原有步骤与 policy/dependencies 保留，新增生产入口测试在托管工作流逐项取证。最新定向 mobile 全套加 Fleet 两文件共 24 文件、156/156 通过；生产 `pnpm build` 完成，含 TypeScript 和 refactor gate。Rust 重编译中，真实 socket 与真机仍需托管；不得将本机测试或 fixture 视为 native 验收。
- 完整跨环境手机权限选择、并发撤权/重连、真机任务工作区及双向接续尚待开发和验证。

## 10. R33 · 静态 SQLite 逐对象 Worker 独立授权

- `sqlite_object_projection.rs` / `sqlite_object_service.rs` / `sqlite_readonly.rs` 从真实当前 active Dispatch 对应 Core 登记的 Unix worktree，持有根/父目录与目标文件句柄，复核 inode、device、mtime/ctime、大小和 journal/WAL/SHM 等旁文件，拒绝链接、不普通或变化的文件。仅读取有限 16MiB 静态数据到独立内存只读 SQLite，返回显式 table 的列名和类型亲和性；拒绝行、视图/虚拟表、DDL/default 表达式及任意 SQL，3s 检查点、取消/Vault/Grant 及全祖先复核。不能避免内核卡死文件 I/O，也不代表完整数据库资源隔离。
- Worker 需要 plan 明确加入 `db.describe_table` 和 worktree:read，并通过真实 CLI `sqlite-describe` / IPC domain.execute 申请；本人主桌面审批绑定目标、文件 SHA、表和投影；一次确认后由同一 Dispatch 消费。不使用桌面已有数据库 session。改变文件/权限/代次、失败或重复消费拒绝；结果不存正文、不重放，未知结果需重新审批。`approval.rs` / `gates.rs` / `commands/orchestration.rs` / mobile routes 隐藏其他窗口、移动端和只读 Core 的审批详情，保留事件 seq 并仅投影私有事件占位，不可由非本人主窗口消费。没有声称自由文本的完整跨域 DLP。
- 桌面计划、申请/批准与状态 UI，CLI 参数及实际合成文件 Core 回归：命令精确权限/票据和独立真实 schema、身份变化/重连、取消/非普通对象、观察端隐私及两个根/源文件身份竞争。TC-AGENT-033 保留原测试并增加明确 opt-in，托管 workflow 将验证新增实际 unit。实际 Core Rust 首次编译到链接时文件系统满导致 ld Bus error，未执行单元；重新编译的结果另记。
- **开发未完**：Windows 该路径、工作树登记当时持久 inode 绑定、其他数据库独立会话/凭据/网络、行查询/DDL/stats/pagination、跨平台撤权和真实实例资格；不能标记全 11 DB、TASK-16 或 AC-11 完成。

## 11. R37 · 真实受控 DOCX 直接段落读取

- `docx_projection.rs` 通过真实 ZIP 和 namespace XML 解析直接正文的普通段落；仅 `.docx`，限制 8MiB 压缩文件/2MiB XML/128KiB 文本；拒绝异常包、DTD/外部关系/脚本等，不能执行和取外部资源，不返回 Word 样式、嵌入对象/非直接正文的内容。`docx_read.rs` 从 Core 当前已获 `viewer.read_docx` / worktree:read 的 active Dispatch 绑定真实 Unix 根目录与相对文件，精确文件身份和摘要、重复授权核验；审计不记正文，结果不可重放。`domain_replay.rs` 在响应释放前再次检查实际选中的 Dispatch/Grant，即使主桌面 principal 没有自身 dispatchId，并在获取写者锁后核验 Vault epoch。Vault 锁定/转换/新 epoch 后清理桌面旧投影并忽略迟到回复，SQLite 私有审批预览同时隐藏；不能把 renderer 尚未收到的 native 状态当成即时跨窗口同步。
- `FleetDocxRead.tsx` / FleetRunTools / 计划 UI 与 `viewer-docx --path` CLI 接入现有 `domain.execute`，浏览器 preview 不模拟文件内容，TC-AGENT-035 追加控件与真实授权路径；Rust 合成文档包 parser 以及实际 IPC、失效授权和释放前撤权回归。独立 parser 的实际 zip/quick_xml 单元 1/1；Fleet+移动定向 Vitest 24 文件 156/156；最新含 Vault 锁定/迟到回复的 FleetDocxRead 挂载回归 2/2；Core 单元未取得实际运行回执（同 R33 磁盘/链接错误）。
- **开发未完**：Windows 受控目录与文件身份、完整 Word renderer/layout、notes 服务、同路径持久 undo、对象存储写入/签名、DAP/隧道/LLM 与插件 RPC；不扩大默认授权，TASK-22a / AC-19 不签收。

### R35 追加独立回归 · 跨标签页旧草稿/权限持久化

`orchDrafts.ts` / `OrchestrationPanel.tsx` 将显示中的 draft callbacks 与读取时代次绑定，拒绝过期 HTTP 即使旧 response 声称 reply=true；独立存储每 epoch/decision 的不可覆盖标记，扫描当前最大代次、同代拒绝优先，成功持久化后清除严格较旧标记。配额失败仅尝试清理自身已失效密文，后续仍失败则当前实例禁止旧草稿和未确认的权限；不会清除其他配对。存储完全拒绝持久化和删除时，冷离线新进程仍不能保证得知先前服务器撤权，必须重新联网核实。多进程浏览器真实执行待托管。补充旧回调、旧 HTTP、近同时跨标签、存储 marker 冲突、冷重启和 quota 失败测试；隔离源文件实际 Vitest 4 文件 39/39 与移动 TS 类型检查通过。

## 12. R34 · 单文件真实元数据

Core `file_stat.rs` / `viewer/paths.rs` 使用持有真实 Core 登记 worktree 的根与父目录句柄执行 Unix `fstatat` nofollow，精确相对普通文件，拒绝隐藏元目录、符号链接、硬链接、特殊文件/设备、路径跨树；不打开内容、不枚举、不返回绝对路径、inode/owner。限定 active/真实 lineage、`fs.stat` 和 worktree:read 双授权，实际选择的 attempt 与 Vault epoch 发布前再核验，不持久化结果回执正文。只返回 sizeBytes/mtime 的精确十进制字符串。

CLI `file-stat`、计划 request/approve 独立默认未选、`FleetFileStat` 真实 IPC/预览拒绝；UI-INP-08 例外为不枚举外部目录，提供明确 relative path 输入及 Enter/IME 守卫。TC-AGENT-035 增加 R7/R8 保留既有断言，五个 Core regression + 一项 CLI parser 测试进入 hosted workflow。独立源代码 UI 45/45，实际 Rust ScopedRoot 文件系统 fixture 1/1，独立 TS 类型检查通过；新增 Vault 锁定后旧元数据/迟到回执不显示之定向红测 1 failed / 1 passed 后调整 UI，实际工作树两文件 45/45 通过（包含 Vault 复测）。不能替代真实 Core/CLI/原生 QA。Windows 仍 fail-closed，不扩展读内容、写/移动/删除、目录列举、SFTP/FTP、build/test；TASK-17a/b 和 AC-09 未签收。

### 先前 R33/R35/R37 真实 Core 编译回执

磁盘恢复后无原 target cache，使用 `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_BUILD_JOBS=3 cargo check --offline --locked --tests` 完整重新编译：exit 0，12m51s，含 lib tests 与 integration（只编译）。没有替代先前失败的实际单元链接，也没有原生/真实跨进程执行。

## 13. R36 · 价格输入可信度和未知预算结算

`pricing_fetch.rs` 实际 proxy-aware HTTP、5s deadline、2MiB/4096 model 上限、不跟随 redirect、严格版本/币种/数值范围/重复模型拒绝，保持代理失败不直连。`pricing_table.rs` 校验自报版本不覆写历史价格或伪称内置价表；内置 2026-12-25 reference 真实 24h expiry，不因重启刷新时效；自定义 endpoint 只能提供显示估计，非可信账户或发票。`usage.rs` 使用 checked u128 和精确 token 关系，`usage_ledger.rs` / `budget_reconcile.rs` 从实际 `pricing_version/model/updated_at` 复核估算资格，过期、未验证、仅前缀匹配或溢出则不作为可靠成本释放 hold，当前合法真实 reported_cost 仍可优先结转。界面明确显示 unverified，兼容可选字段，不增加 wire 命令。

实际生产源码与 SQLite 独立 harness 原实现 7 pass/4 fail（固定点溢出、空/错误价表、过期、lookalike model 错误释放 hold），整改后 **11/11**；实际 HTTP module 独立 type-check，不连接外部。TC-AGENT-030 保留原步骤，新增精确 hosted unit 检查；当前工作树 Fleet P0b Vitest 17/17 通过，QA audit gate 1367 unique、0 error、orphan 10 未增加。**还未开发完成**：可信现行价格发布/签名与实账户证明、真实 invoice/跨账期结转，旧周期归档与未知/在途策略、不依赖自报 profile 的多账户匹配及供应商严格硬 cap，内部 MCP 专用 transport；R31-07/21a-c/AC-10/14 仍开放。

## 14. R39 · 独立最终源码审计（继续开发，不签收）

[最终审计 §5.1](final-p0-p2-audit.md) 给出具名可实施任务与源码位置、依赖、已存在和必须新增的测试；R36 已解决其中价格输入/结算缺陷，不能替代账单身份/周期续订。继续优先解决周期续订、Profile 私有目录与真实系统隔离、Provider 客户端协议/真实权限、独立业务域连接器及跨上下文恢复、保留/清理和 1/3/5 真实 Worker 指标。外部条件只用于相应真实实例/平台/签名回执，代码缺口留在未完成开发分类。

## 15. R36 接续 · 历史价格与人工闭合预算周期

- 继续基线为 `f3a7e6180` 上保留的未提交 R36 实现。先复核历史账本：同一请求（包括实时与扫描合并）的 model 不得改变；迟到修正保留首次观察时间与定价版本，只用同一快照重新计算 token 金额。估算结算再次核验实际模型、观察有效区间与 checked 金额，不信任旧 `price_quality` 标签。自报 endpoint、过期价及无精确模型仍只供估算，实际 reported cost 优先，不主张账单账户证明。Native 汇总补齐日/模型/来源字段，保留旧别名；renderer 能安全显示旧 payload、未知费用和独立 reported cost。
- 价格刷新在任何持久化/网络访问前校验 endpoint，保留有效路由，SQLite 持久化错误不再忽略；错误分类不输出 reqwest 原始 URL。原有 Settings/custom/direct 及失败不直连契约保留；显式清空 endpoint 与无参数重试分别处理，允许修复旧无效 URL。并发刷新路由变更后的迟到结果围栏仍待补强。
- v14 为稳定且已配置的预算 scope 增加人工周期续期：仅本机主桌面 Human 提交精确 `renewExpectedResetAtMs`（已过期旧边界）与未来 `resetAtMs`，不改变 turn cap，不自动续期。不删除旧 `budget_reservations`，归档已闭合周期的限额、结算与警告状态；普通限额编辑不能擦除或改写旧截止时间。迁移保留 v13 数据，旧版本不可冒充可写新 schema。未决、在途或无法确认静止时拒绝续订；旧周期请求不可在新周期重新预留。正数迟到费用差额保守结转，旧未知费用再次阻断，负数修正不自动作新周期额度抵扣；新周期独立 80% 警告。尚不启用 composite scope 自动更名/替换，也不推断真实供应商账期。
- Fleet Run Tools 暴露可选周期截止时间、明确读取/匹配 Core 旧周期、再次确认、历史实际结算和迟到差额、未决阻断及失败后重新核对；旧 Core 缺完整归档字段时只显示，不构造续期权限。TC-AGENT-030/035 对照 UI-FND-03a、UI-I18N-01、UI-INP-01、UI-CHK-01/02/03、UI-BTN-01/04 等；仅隔离浏览器 fixture 模拟显示与操作，不作真实财务或原生证据。
- **实际本地验证（接续阶段）**：历史价格独立 SQLite 源码测试 16/16（新增 5 个红测原实现均失败），周期状态机与迁移独立 harness 9/9，组合当前实际源码 SQLite 23/23（含实际 usage upsert → reconcile → 迟到正差额/负差额无信用及精确额度）；harness 替换了非相关应用授权/HTTP/事件包装，不含真实 Core wire 或完整备份恢复。最终 Fleet 八文件定向 Vitest 80/80，`pnpm build`（含 check:refactor、桌面及 mobile）通过，追加 preview fixture 后 `pnpm exec tsc -b --pretty false` 再次通过；TC-AGENT-030/035 静态契约分别 52/168 步、5/10 条要求，catalog 重新生成，QA audit gate 1367 唯一 case、0 errors、shallow 62→61、orphan 10→10，三平台 browser CI 规划完成（未执行）。完整 Core `cargo check --offline --locked --tests` 首轮通过（6m02s），最终快照再次通过（9m51s），仅为编译证据，非 native 执行。全仓 `cargo fmt -- --check` 有 58 个未改文件差异，无本轮修改文件。
- 真实钱包/供应商发票、可信现行签名价格、完整账户身份、供应商硬 cap 与跨账期在途自动处理仍待开发；托管 browser/native、真实跨平台安装/升级/回滚仍需 matching SHA 回执，不能将独立 fixture 或静态检查标为 TASK/AC 验收。

后续开发见 [R40–R43 开发台账](rounds-40-43.md)，基线为 `bc6e0b9d5`；本台账的历史证据不改写为后续提交的验证证据。
