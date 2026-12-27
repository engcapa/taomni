# Agent 平台 R23–R30 接续开发台账（P0–P2）

2026-12-27 · `feat/agent-platform-design` · 开工 HEAD `91be7244e`，工作树干净。
依据 [总方案](../taomni-agent-platform-design.md)、[详细设计](../taomni-agent-platform-detailed-design.md)、
[交付任务与 AC](delivery.md)、[R22](round-22.md) 和 [R17–R21](rounds-17-21.md)。总方案当前没有编号 §16；功能范围用 §14、附录 C 和 delivery 中的 TASK/AC 核对。
不推送、不派发工作流、不发布、不使用真实个人凭据或外部写权限。P3 不扩展。

每轮只将确实接入生产调用链的行为列为代码实现，把本机单元/静态验证、托管验收和发布分别记录。历史验证不能替代本轮 SHA 回执。

## R23 · 执行底座与安全隔离（TASK-01–08、11）

| 核查项 | 实施与保留边界 | 验证入口 |
|---|---|---|
| 单写者 | `WriterLease` 抽为独立模块。打开不截断、不跟随最终路径链接，拒绝非普通对象；Unix 核对所有者、写权限、链接数量、打开句柄与命名 inode；Windows 打开 reparse point 并拒绝该类型、持有期间不共享删除。旧安全普通文件仍可加锁。失败不删除/修正其他文件 | `orchestration::writer_lease`、bootstrap 与 P0a 原有读写分离单测、TC-AGENT-013（重启后再保存） |
| Windows IPC | 先成功创建排他首管道才发布 discovery，同一个 listener handle 复用、停止前有界等待读取回执；拒绝远端与其他登录 session。失败不发布错误地址，取消后按实例移除 discovery。未获得实际跨 SID、登录态 ACL 或签名身份的运行证明 | `listener_win` 便携帧测试；Windows 托管 `native_pipe_publishes_only_live_endpoint_and_reuses_first_instance`（不在 Linux 执行） |
| CLI | 读取有界普通 discovery 文件，核对协议、传输类型、私有 Unix socket 与 peer UID、Windows 本机实例管道与 session 后才发送 lease。Unix 请求证明仅首次写入私有 UID 目录，不覆盖或修复旧路径；Windows 暂停不具 ACL 证明的可选本地证明缓存，真实跨终态回执证明仍未接入 | `taomni-cli` 单测、既有 Linux UDS/CLI 托管负例矩阵；Windows 托管探针 |

本轮新增的锁、transport 和 listener 不改变线命令/API 或 UI 控件；沿用 `TC-AGENT-013` 的 F-WS-6、reset_db、native 模式以及原 policy/dependencies，增强重启后的实际写断言；无需变更受保护 testid catalog。全部旧用例保留。

本地：writer lease 单测 2/2，CLI 8/8，Node 22.18.0 / pnpm 10.30.0 的 `check:refactor`（68 条线命令、空 UI lint baseline）通过。QA `audit --gate` 通过，013/MOBILE-003 native-release 计划生成，workflow run 块经 YAML 与 `bash -n` 校验。未执行托管 Windows 探针或任何 browser/native 用例；本轮新增 Windows 路径尚未完整跨目标编译。

**剩余开发缺口（不等于仅缺环境）**：Windows AppContainer/目录完整 ACL/可信服务程序身份，macOS 可靠文件与网络约束，Linux 受控目的端联网中介，跨终态原请求证明、完整三端隔离与恢复链。未证明的 Provider 组合仍 fail-closed；Job/进程组/登录 session 不等价于完整隔离或人类身份。Spike D1–D7、单槽/DAG、孤儿及还原既有实现需同 SHA 托管回执，未经验证不得签收。

## R24 · Provider 与用户流程（TASK-09–15）

本轮重点是已经接入真实账本的扫描链，而不是增加未验证 Provider 的可执行声明。

| 核查项 | 实施与保留边界 | 验证入口 |
|---|---|---|
| 日志扫描取消 | 新增 profile 内单作业注册表，真实 `usage.scan_cancel` 按原扫描 requestId、已认证桌面主体及窗口发送取消信号；不等 SQLite 写锁，不伪造完成序号。扫描执行、审计及幂等回执仍由原请求负责；Vault 锁定和服务退出取消活动扫描。正式线命令增至 69 条 | `usage_scan_jobs`、真实 dispatch 取消与拒绝矩阵、schema contract |
| 用量合并 | 请求和时间匹配必须唯一；遇到多条候选返回显式冲突并回滚导入，不任意选第一条或推进有争议游标 | `usage_reconcile` 歧义单测及旧的合法合并回归 |
| UI | `FleetSettingsModal` 通过共享 store 保留原请求、目录、取消中/已取消/失败/成功状态，关闭设置后重新打开不重复执行，旧结果不能覆盖新请求。中英文标签、共用按钮，不提供虚假取消回执 | Vitest deferred IPC 测试；TC-AGENT-030 保留全部旧断言并增加扫描设置重新打开与原目录/状态断言 |
| QA/契约 | schema/Rust/export/preview stub 同步；生成 testid catalog（仅新增可选的取消控件），F-AGENT-10 路径与 TC-AGENT-030 同步；原 policy/dependencies 中 030 的模式和资源继续适用 | `check:refactor`、目录审计及 selected CI plan |

本地：Fleet P0b Vitest 16/16；`pnpm build`（移动与桌面）成功；`check:refactor` 通过（69 线命令、921 原生命令、空 UI lint baseline）；QA gate audit 与 TC-AGENT-030 选例计划通过。Rust `cargo test --offline --locked --lib orchestration -- --test-threads=1`：159 passed、0 failed、11 ignored（真实外部/隔离探针保留忽略），53.06s；未运行 browser/native 或实际账号请求。

**未完成**：真实账号绑定及迟到账单更正的人工调解、完整独立 ACP v2 actor/实机双轮、隔离环境下的 Claude/Codex 真实出码、真实三任务 DAG 与跨窗口验收、长日志作业重启续接与占用写者改善，以及三端 CLI 安装升级卸载。取消信号不承诺回滚已经成功写入的批次；已有扫描游标仍是后续恢复的依据。候选歧义需明确对账才能继续导入，不将冲突当作零费用或已对账。

## R25 · 真实业务域执行（TASK-16–18）

| 核查项 | 实施与边界 | 验证 |
|---|---|---|
| SQLite 资格 | 生产 `domain.execute` 与资格测试统一使用 `ScopedSqlite`；实际新连接校验只读、query_only、defensive/trusted_schema 设置、文件身份及单链接。资格绑定规范路径和文件身份、连接器 `rusqlite-bundled-guarded-v2`；旧路径级资格不解锁替换后的文件 | 真实 SQLite 文件、固定 Core-owned DDL 返回 `SQLITE_READONLY`、interrupt 与重新连接 |
| 真实读 | 只读 authorizer 限主数据库、固定安全函数及 table_info；拒绝 ATTACH、扩展、连接策略变更、写 SQL、无界递归；16 KiB SQL、200 行、128 列、512 KiB JSON、16 KiB 文本单元格、2 秒/VM 步数、无 WAL/journal 的静态文件 | 两项新增 SQLite 单测，原 `wire_flows_tests` 增实际 wire 上拒绝修改 PRAGMA/ATTACH 且不创建文件 |
| 主体 | Worker 不可自行签发 SQLite 自由查询资格或借用桌面资格。固定目录操作仍须既有实际工作树/GrantScope；Worker 独立业务会话和逐目标撤权尚未完成 | 原跨主体、Redis 一次释放/撤权与权限矩阵回归 |
| QA | F-WS-6 文件清单同步；原有 UI 控件、case ID、policy/dependencies 和 testid catalog 不变（本轮不增加桌面交互）。`qa-orchestration.yml` 要求两个真实读连接回归输出；保留 TC-AGENT-035 的预览层 session grant 与 TC-AGENT-033 的原生 Fleet 覆盖，**不将它们计为 SQLite 运行证据** | 托管 Linux 单测执行收据仍待新 SHA |

本地：`cargo test --offline --locked --lib orchestration -- --test-threads=1` 161 passed / 0 failed / 11 ignored；`check:refactor`、QA gate audit、TC-AGENT-035 选例计划通过。R24 dev_contract 通过。本轮 Rust 功能开关不改变 Cargo.lock；无需改共享 manifest。未运行真实外部数据库或 browser/native。

**未完成**：独立 Worker 连接生命周期/目标撤销、各服务目标的真实资格与只读查询分页导出、固定会话 SSH/终端及 SFTP 写、LSP/build 执行入口、跨域生产诊断移交的完整敏感数据闭环；现有 SQLite 连接采用打开前后身份复核，非完整抗恶意并发路径替换的 OS 隔离。非静态 WAL/journal 数据库需独立受控快照工作流，Windows/macOS 的文件身份还须真实跨目标验证。仅保留原有八类 SQL 的有限已连接桌面元数据读取和 Redis 窄释放，不谎报九个其他引擎的 Worker 实会话。

## R26 · 手机与扩展体验（TASK-19、20a–d）

| 核查项 | 实施与边界 | 验证 |
|---|---|---|
| 设备与审批 | 实际 HTTP bearer 与 capability 同锁核验；答复、审批、workspace 变更必须匹配当前 profile generation；批准使用数据库中的规范 targetId 而非预览展示值。本人证明仅进程内、单次尝试，重新签发、撤销 Approve、重启均失效 | 真实路由测试补缺省 generation/target 拒绝和单次证明，未执行该 HTTP 集成；本地 auth 纯单元测试 |
| 手机草稿和恢复 | 已配对设备 AES-GCM 存储保持不变；旧版不绑定设备的明文草稿绝不迁入新的设备身份，原记录保留供用户人工处理。收到 unauthorized/capability_denied 清除当前内存快照及草稿显示，离线并不重放审批 | 两个移动 Vitest 文件，包含旧明文、规范目标、撤权及已有离线/双向接续断言 |
| 真实 workspace 操作 | 路径校验不再创建目录；HTTPS 来源按协议、精确主机/端口/路径段授权；SSH 无独立身份时拒绝。create/clone 先在同父目录暂存，验证设备与代次后不覆盖发布；clone 启动在设备锁内，I/O 后复核。清除继承的 Git 环境、禁用个人配置、交互式凭据及重定向 | 根路径纯解析、来源负例单测；原真实 clone/commit 路由测试仍在托管工作流 |
| QA | TC-MOBILE-003 保留 observe-only 原生回执要求，记录本轮其他证据的实际位置；F-MOBILE-1 文件清单、qa-orchestration 工作流更新。无新增 testid 控件，无 policy/dependencies 变化 | QA gate audit、带 native-release 的 TC-MOBILE-003 静态计划；未派发 |

本地：Rust `--lib orchestration::` 155 passed / 0 failed / 11 ignored；`--lib mobile::auth` 6/6；`--lib mobile::orchestration_git::scope_tests` 2/2。移动 Vitest 8/8；`pnpm build`（两端）和其中 `check:refactor` 通过（69 wire commands、921 native commands、空 lint 例外基线）；QA gate audit 和选例计划通过。Rust 及 Vite 仍有既有未阻断告警。未在本机启动 browser/native QA 或手机真实路由综合场景。

**未完成**：完整设备资源选择器、撤权即时中止已启动 clone 网络 I/O（本轮保证撤权后不能发布）、跨平台 Git 可执行文件解析/独立 SSH 授权、完整操作副作用持久化和 crash 对账。42 预设不因 UI 列出而视为已支持；未验证 PTY 及 ACP v2 仍拒绝派发。原 2/3 模型、checkpoint、保全及分步 PR 投影保持，真实三模型运行、GitHub 评论/Review/Checks 及推送/PR 未获账号与托管证据。

## R27 · 自动化与预算（TASK-21a–c）

| 核查项 | 实施与保留边界 | 验证入口 |
|---|---|---|
| 多 scope 预算 | 严格十进制整数、溢出拒绝、80% 精确阈值、Run/账号/环境等作用域合并预留；超限或周期已结束时关闭准入。`resetAt` 不抹掉已结算、预留或未知费用，须显式续订。无估算时不在受约束 scope 冒充零费用 | `budget_store_tests`、Fleet Run Tools 显示 resetAt、可区分预算不足与周期到期；TC-AGENT-033 增 Unknown 独立金额断言 |
| 迟到用量 | 精确 native turn/request 与本地 reservation 关联；不把缺失、损坏、冲突的费用当成 0 或估算实际账单，保留未知下限，实际更正可重新结算。恢复 CAS 失败只释放新预留；既有回合不可随之归零。多 scope 预留和相应提醒事件使用原子 savepoint | `budget_reconcile`、`budget_store_tests`、旧日志/双源账本用例 |
| 内部委派 | 父任务的真实 accountScope、run、策略和预算上限与子任务求交，禁止自由选择父预算域；任务建立与初始预算预留同事务，首派发接管预留，未启动取消释放；保持父子深度和级联取消 | 内部 `delegate.task` 既有真实 store/权限测试 |
| Cron | 同一时间槽/时区按日字段语义计算，范围/列表/步长校验；DST 重复槽 canonical，重读 writer 内当前 schedule/owner，手动触发也须到期。重叠消费槽；凭据/预算阻塞记一次，错过的时间槽不事后执行；禁用/更新撤销待决槽 | Cron grammar/DST/overlap/blocked 单测；旧触发测试保留 |
| Webhook · v13 | 已签名正文必须绑定 triggerId/deliveryId/sentAtSec，时钟窗、目标模板及 ref、禁止权限覆盖，30 次/分钟新流水，持久化 payload digest 与状态；重复 ID 不能使用其他已签名正文，已触发/过期/重叠不重放。凭据/预算恢复仅允许同一有效签名内容 | `webhook_delivery`、v13 迁移旧记录 terminal（不制造 digest）、实际 HTTP 路由 fixture 契约更新；上游 sender 须同步新 envelope |
| PR watcher | 真实 GitHub API 读取 review、issue comment、inline comment，三组独立单调游标；只返回计数与状态，不返回个人评论正文。轮询前后复核 head；部分结果中观察到 head 变化使旧未派发计划失效，读取失败不推进游标；共享 throttle/退避，保持 10 次纯评论、8 次连续读取失败终止/暂停策略 | 回环 HTTP 单测/游标、原 R3/automation_loop 验证；未访问真实 PR |

QA：F-WS-6 新增 ledger/webhook 源文件映射；TC-AGENT-033 在现有 USD 读回基础上增加未知费用断言及对应 UI-PAT-06 证据步骤，保留原有测试；TC-MOBILE-003 仍为实际观察者负例，原 wire route 单测/托管集成维持。无新增 ID/控件，现有 policy/dependencies/catalog 保持同步。CI workflow 要求新增账本、Cron、迁移、评论游标回归实际通过。

本地：Vitest 16/16；`pnpm build` 两端通过，其中 `check:refactor` 保留 69 条 wire commands、921 native commands 和空 UI lint baseline；QA gate audit 通过、TC-AGENT-033/TC-MOBILE-003 native-release 计划完成。Rust 首次测试目标编译因新增游标测试的 `Debug` 约束失败，修补后首次完整执行 160 passed / 1 failed / 11 ignored，旧 SSH 迁移 fixture 暴露 v13 重复列问题。保持原回归，修复迁移逐列幂等校验及损坏旧 envelope 的终态处理；最终 `cargo test --offline --locked --lib orchestration:: -- --test-threads=1` 161 passed / 0 failed / 11 ignored（3m58s 编译、28.87s 测试）。未运行真实 GitHub、外部 Provider、browser/native。

**未完成**：真实 Provider 账单/严格硬限额证据、跨账户真实价表与 resetAt 自动续订规则（本轮明确停止，要求人工续订）、完整触发器管理 UI/CLI 编辑体验、全生产 30s/2min PR 长跑/8/10 阈值同 SHA 托管验证、真实远端认证与未知写对账。预算预留非 Provider 硬上限，未取得可靠硬限额时不可将它标为严格。Webhook 新 envelope 与真实签发/反向代理接入仍需兼容验收。

## R28 · 通用能力与插件（TASK-22a、23）

| 核查项 | 生产调用链与限制 | 验证入口 |
|---|---|---|
| 文档与 Viewer | `document.edit`/`notes.write` 实际工作树文本编辑；2 MiB 上限、普通单链接文件、拒绝链路与缺失父目录，Worker 审批必须含原始全文件 SHA-256 或 `ABSENT`。现有文件保留私有独立 undo 快照（Unix profile；Windows 无已验证私有 ACL 时拒绝现有文件替换）。新增实际 Core `viewer.read`：ScopedRoot 打开、lossless codec、仅授权普通文本（128 KiB 输入/256 KiB wire，完整 SHA-256，拒绝隐藏路径/非文本格式和秘密标记）；不读取个人 Notes 数据库或调用登录态前端。 | `local_document` 本地实际文件回归；R5-03 wire 授权/内容/摘要/限量/越界、拒绝伪造和单次审批回归 |
| ZIP | `archive.list` 真实有界快照、完整摘要、512 条/64 MiB 总量/16 MiB 单条、入口名/链接/设备/重名检查与输出过滤；提取需明确的规范源/目标工作树范围，Worker 精确绑定摘要及审批，一次性发布暂存目录且不替换已存在目的地。拒绝越界、已存在目标和不安全条目，失败不发布半成品。 | `local_archive` 实际 ZIP 单测、R5-03 实际 `domain.execute` 列表/提取/文件、篡改及票据重复使用拒绝 |
| SQLite 备份 | 实际 `backup.status/trigger`，在 writer 事务内使用提交态只读连接，独占暂存、有限备份步进、scrub 失败整笔失败（包括 secret-only `tokenOnce`、待决审批、授权、移动移交、PR 预览/自动化）、secure_delete/VACUUM/quick_check、摘要与无覆盖发布。请求或审批派生唯一备份 ID；异常后同目标拒绝重复并提示未知结果；Worker 不返回 profile 绝对路径。 | `store::backup` 真实 WAL/备份字节、权限失效、不可覆盖及 scrub 错误回归；原备份迁移测试保留 |
| 插件 | `plugin.list` 读取实际 Core registry，按 Worker 精确 `plugin:slug:<id>` + action 匹配，最多 128 条，投影仅版本/状态/host 能力，不泄露 host 路径，不宣称 RPC；版本必须稳定 SemVer 且满足命令权限下限，逐 slug 撤权用字面匹配并传播审计错误，去除 registry/writer 锁倒序。共享 manifest schema 不变。 | `plugin_bridge` 版本、有限清单及字面撤权测试，原 R3 live registry 回归 |
| 模型下载底层 | 真实传输 helper：受信调用者提供 URL、明确代理或直连、非占位摘要及 private 目录；拒绝重定向、校验完整 Range/Content-Range/长度/64 GiB 上限，取消网络等待和分块写，流式校验成功才无覆盖发布，失败保留安全 partial。不注册为模型下载/运行工具；既有 bundled 模型有全零占位 SHA-256，不能作为 Fleet 资格证明。 | `domain_download` 解析/取消单测及原真实环回下载 Range/代理负例 |

QA：F-WS-6 实际后端源文件映射、TC-AGENT-035 说明真实效应须由单元/托管后端链验证；现有预览层断言及全部 case 保留。qa-orchestration 要求实际执行上述回归；没有新 renderer 控件，不需 testid/policy/dependencies 改动。R27 提交后 `dev_contract` 通过。

本地最终检查：`cargo test --offline --locked --lib orchestration:: -- --test-threads=1` **172 passed / 0 failed / 11 ignored**；初次缺 Sha256 显式导入已修正，第二次 171 passed / 1 failed / 11 ignored（原下载夹具受 `umask 0002` 影响不满足新私有目录要求），仅修正夹具权限后全量重跑通过，原代理/续传/校验断言不变。Fleet Vitest 16/16，`pnpm build` 移动和桌面构建以及 `check:refactor`（69 wire、921 native、990 implementation modules、6867 files、空 UI lint 基线）通过；触及 Rust 文件格式与 `git diff --check` 通过。全仓 `cargo fmt -- --check` 仍有此前 55 个未改文件的格式差异。QA gate audit 和 TC-AGENT-033/035 三端 native-release 静态计划（6 entries、0 gaps）通过；本轮无托管执行或签名回执。R27 提交后 dev_contract 通过。

**未完成**：Core Notes 独立受限业务 session、实际 undo 恢复 UI/操作、非文本 Viewer 解析、文件/ZIP 在恶意并发路径替换时完整 OS 隔离与跨平台证明、S3/Azure 独立写 session/签名链接、DAP 和受限隧道、实际 `llm.chat`/可信模型清单/下载 job/proxy/IPC/UI/重启、真实 scoped plugin RPC/安装启停及离线签名。当前文档备份是快照，不宣称恢复按钮已接通。备份只尝试有限步进，完整 scrub/摘要总耗时尚非全程取消保证；待托管三端验证。

## R29 · 敏感业务准入（TASK-22b–22d）

| 核查项 | 实施与剩余边界 | 验证入口 |
|---|---|---|
| 个人上下文 | 从真实 `grants`、工作树绑定与 durable `effects` 推导隔离；个人动作只允许 `local:personal`、`local:desktop`、`local`，独立个人动作集合，拒绝任何代码工作树、非个人动作及不认识的出口。拒绝用调用方字段证明隔离。邮件未确认效果按整个 profile 的 outbox 阻断新 actor/dispatch，待真实 account/draft broker 后才可缩小范围 | `personal_context_rejects_code_worktrees_and_unclassified_destinations`、`unresolved_mail_effect_is_not_cleared_by_new_actor_or_dispatch`；R5-03 真实 wire 负例 |
| 邮件/日历/联系人 | 保留 Confidential、真实 grant、独立上下文、草稿与本人门控；显式加入 `calendar.create` 的本人检查。实际 scoped mail/calendar/contact connector 未接通，返回 `ToolUnavailable`，不返回模拟内容或发送成功 | `domain_p2` 个人数据与 calendar 门控回归 |
| 浏览器 | 不采用伪造 personal profile 根，使用实际 Core `<app-data>/browser`；候选 profile 必须与其分离且空目录，只接受 HTTPS、无凭据的精确允许域/端口，重定向重新检查。仍无实际独立浏览器/网络 mediator，不能打开、DOM 操作或采集用户 Cookies | `browser_policy_never_claims_execution_or_reuses_nonempty_profiles` 目录和 URL 负例；实际调用仍拒绝 |
| 媒体 | 本人及 Vault 实际门槛，合法选区候选，OCR/语音默认本地、云模式显式且须持真实 grant，不把调用方传来的 `cloudOptIn` 视为授权。选区参数不是系统选区证据，不合成截图或识别回执 | `media_admission_never_claims_capture_or_local_engine_without_person` 等负例 |
| MFA 与硬禁止 | 移除内存模拟 HOTP 账本及假 `authorized` 回执；必须有本人、真实 Vault、精确非空认证对象和轮次；未接可信 broker 则拒绝；不能冒充真实认证、永久禁止 Agent 获取秘密/明文 OTP/代填、共享浏览器状态及任意对外监听 | `hard_forbidden_and_p2_domains_enforce_all_security_gates`、媒体门控，R5-03 |

QA：F-WS-6、TC-AGENT-035 真实边界说明、qa-orchestration 单元断言同步；现有 testid、policy、dependencies 不改，无新增 renderer 控件。R28 提交后的 dev_contract 已通过。没有外部账号、个人凭据、对外消息、媒体采集或 GitHub 写入。

本地最终检查：`cargo test --offline --locked --lib orchestration:: -- --test-threads=1` **176 passed / 0 failed / 11 ignored**；首次编译遗漏 `PathBuf` 导入，已修正并停止确认失败的旧编译（保留日志），全量重新构建及执行通过；Fleet Vitest 16/16，`pnpm test:tools` 230 passed / 0 failed / 4 skipped，`pnpm build` 移动/桌面、`check:refactor`（69 wire、921 native、空 UI lint）、触及 Rust 文件格式及 Git diff check 通过。全仓 `cargo fmt -- --check` 仍为 R28 同样的 55 个未改文件差异（新增 0）。QA gate audit、TC-AGENT-035 三端 native-release 静态计划（3 entries、0 gaps）通过。无 hosted 或签名执行证据。

**未完成**：实际最小权限个人会话及邮件搜索/读取/草稿/确认发送、日历与联系人真实操作；独立无登录态浏览器与可信 DOM/网络控制；系统本人选区、本地 OCR/ASR、真正目标/认证轮次的 MFA 代理与持久 HOTP 防重放。以上属于仍待开发的功能及对应具名环境阻塞，不计入可执行能力，也不计为签收。详见 R30 逐项矩阵。

## R30 · 全量复审、恢复与交付（TASK-25、26）

| 核查项 | 实际整改与边界 | 验证入口 |
|---|---|---|
| 恢复/换代 | 旧或未知 profile generation 撤销 grant、未消费审批及 canonical args、待决移动交接、PR preview/queue；停用旧 Cron、阻塞中 Webhook，暂停 PR watch，冻结仍 active 的 Run、保留历史和未知效果，禁止重试绕过冻结。同 generation 普通重启保持 Run；冻结 Run 任务详情明确提示并关闭旧审批/问题/重试/Run Tools/Diff 写，保留历史查看及止损/对账；安全备份副本即使沿用 generation 仍冻结，原库不变。泄漏 token/旧 tokenOnce 票据清理区分普通 boolean 回执 | `generation_change_freezes_queued_work_and_revokes_automation_not_history`、`backup_frozen_run_never_claims_even_if_profile_generation_is_reused`、既有恢复/撤权测试、FleetFrozenRun Vitest 与新增浏览器 TC-AGENT-036 |
| 容量与性能 | 真实调度 store（内存 SQLite）的 1/3/5 slot 检查，保证未确认退出不能提前释放或复用；公平性和相同代次普通重启保持，不将本机 store timing 冒充真实 Worker 指标 | `slot_capacity_one_three_five_never_reuses_unconfirmed_worker_slot`，单测/时间记录 |
| 归档/文档/备份 | 实际 Core `ScopedRoot` 固定 ZIP 源句柄与重命名父目录；private staging 不得与授权 worktree 重叠，跨 FS/Windows 无合规 private stage 拒绝，不降级逐个复制；所有主体写入都需要准确 digest。Undo 存储与 worktree 分离；`backup.status` 区分真实缺失/未知或不安全存储，枚举有限，存在不意味着通过完整性校验 | `scoped_archive_stages_privately_and_refuses_aliased_source_or_destination`、`undo_storage_never_falls_inside_the_authorized_worktree`、`backup_inventory_distinguishes_missing_from_unsafe_storage`、R5-03 |
| 历史检索 | `search.history` 真实 Run/Task/event-type 元数据的 transient FTS5；授权 Worker 必须有当前 active dispatch 对应 Run 和独立 `history:run:<id>` 目的地；本人 coordinator 明确确认。限制查询/每源行数/结果，只返回实体索引，排除已知秘密标记、不索引个人正文、task specs/事件投影；不是全量持久化多源 FTS 或任意跨 Run 搜索 | `history_fts_indexes_only_bound_run_metadata`、R5-03 wire 正负例 |
| 授权链、幂等回执与历史最小化 | 每次派发/恢复、业务执行和新委派校验完整有界 Grant 祖先链，撤销、过期、越界或错误代次拒绝且不阻塞其他合规任务；`domain.execute` 的重放先以当前 principal、Grant/祖先摘要、Vault 代次验证，只保留已知副作用的最小回执，数据读取必须使用新 request ID。原 request ID 不自动重复执行，历史裸回执和备份回执脱敏但保留幂等 fence；Vault 代次在获取写者后及释放每个业务结果前复核（含首次结果；已提交副作用保留 fence，拒绝响应不意味着撤销或自动重试） | `grant_lineage_denies_revoked_ancestor_and_scope_expansion`、`revoked_grant_ancestor_blocks_queued_descendant_without_starving_another_task`、`domain_receipt_replay_rechecks_live_authority_and_never_persists_read_body`、`legacy_domain_receipts_are_scrubbed_but_keep_the_duplicate_fence`、`preview_serves_only_confirmed_text_and_dies_on_lock`（强化：旧 epoch 请求拒绝、**新** status 请求对账停止且端口继续关闭） |
| 可信模型清单前置 | `verified_resumable_download` 在检查 URL、访问文件或联网之前拒绝全零 SHA-256 占位符。随包清单 3 个模型与 3 个平台 sidecar 均无已发布非占位 digest，不能据“存在”开放 Fleet 下载/运行；已有独立桌面模型功能不作无授权破坏性替换 | `placeholder_digest_is_rejected_before_any_transfer_or_file_access`；B-MODEL-DIGEST |
| 42 项实际准入 | 协议支持字段保留，新增可向后兼容的 `executionBoundary`：3 managed_prerequisites，1 local_inspection，38 not_dispatchable；UI 双语显示、换代或断线清除旧结果/忙状态，旧 Core 结果不等于本机可启动 | Rust catalog 数量及类别断言、FleetAgentCapabilities/Vitest、TC-AGENT-033 新增实际边界文本断言，保留原 Step 与 UI 标准要求 |
| 全量交付 | [最终源码核查](final-p0-p2-audit.md) 逐项 TASK-01–23、25–26 和 AC-01–15、17–19、19 域、11 引擎、42 预设及具名 BLOCKED；[R30 代码复审](../../docs-issue/taomni-agent-platform-code-review-20261227-r30.md) 对照实际调用链和历史缺陷复核。明确未实施与外部环境缺口，不增加范围外 P3 能力 | 各轮实际 SHA、静态/契约/本地回归、完整 QA plan；尚无对应托管回执或正式发行 |

R30 本地检查：第一批恢复/搜索/归档/准入改动的 Rust 全量回归 **183 passed / 0 failed / 11 ignored**；随后新增祖先授权、幂等回执与占位 digest 修复，首轮完整复测 187 passed / 1 failed / 11 ignored；失败为旧回环预览测试预期跨 Vault epoch 返还已失效的启动回执。改为明确断言旧 request ID 被拒绝、无结果、新授权 status 对账为 stopped 且端口仍关闭，并收紧首次业务响应的实时 epoch 闸门；最终 `cargo test --offline --locked --lib -- orchestration:: mobile::auth mobile::orchestration_git::scope_tests --test-threads=1 --nocapture` **196 passed / 0 failed / 11 ignored**（188 orchestration + 8 mobile，33.60s；preview 与新增授权回归均通过）。新增/原 Fleet 定向 Vitest 3 文件 20/20；最终 `pnpm build` 移动/桌面通过（保留既有 Vite 分块/动态导入警告），`check:refactor` 通过（69 wire、921 native、6873 files、空 UI lint）；`pnpm test:tools` 最终 230 passed / 0 failed / 4 skipped。全仓 `cargo fmt -- --check` 与基线相同 55 个未改文件差异，新增 0，触及文件格式化与 Git diff check 通过。QA gate audit 通过，**38 exact case IDs** 三端 browser/native-release 静态计划 9 entries、0 gaps、0 unreviewed；均非执行回执。

手机身份/撤权、clone 目标范围及 1/3/5 槽位补充 Rust：9 passed / 0 failed（0.27s）；内存 SQLite 单元场景对应槽位 69.527 / 70.323 / 80.059 ms，不等同真实 Worker/provider 的 P95、资源隔离与吞吐验收。 `cargo test --offline --locked -p taomni-cli` 8 passed / 0 failed；`cargo test --offline --locked --test integration --no-run` 编译成功（未执行集成用例）。

全量 `pnpm test` **9057 passed / 5 failed / 23 skipped**（1087/1091 文件通过）。飞书及 ASR 独立代理的两个失败在 R22 `91be7244e` 原始 tracked 源码上用同一依赖隔离复测，17 passed / 2 failed，原错误分别为代理输入 value 不符和找不到 Connected；不把原有失败标记为通过。编辑器两文件当前复测 254 passed / 1 failed / 19 skipped，TypeScript 导航与 WorkspaceEditorLifecycle 恢复通过但 Java 导航仍失败。R22 独立复测 WorkspaceEditorLifecycle 13/13，两个导航定向用例 2/2；R22 完整 CodeWorkspaceTab 文件 241 passed / 1 failed / 19 skipped，失败项为项目级配置切换而非 Java 导航；当前 Java/TypeScript 导航单独定向最终 2/2。说明组合/全套运行结果不稳定，Java 同一失败未在基线复现，不把未稳定复现的问题说成基线或已修好。现有 TC-AGENT-001–035、TC-WS-011、TC-MOBILE-003 均保留；无新 testid，新增 TC-AGENT-036 登记 policy/dependencies（无额外前置边），`.agents` 未修改。仅检索、本地检查与本地提交，未推送、未派发工作流、未使用用户凭据或签名、未发布。
