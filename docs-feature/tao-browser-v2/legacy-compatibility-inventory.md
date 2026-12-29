# TASK-00A — 旧 Browser IPC 与兼容入口盘点

基线：`be592bd48b9ac424d44b39ad0b4d41ca26e7854e`，Windows `feat/browser-v2`。本清单基于当前源码、命令注册和真实 TS 调用路径的静态盘点；不是迁移完成或安全验收。对应设计 §3.4、DEC-04/08/09、任务 01A～01H、03～05、07A。

## 1. 48 个旧 IPC

`src-tauri/src/browser/commands.rs::handles` 中 48 个精确命令 ID，每项原所有者是 Core 内置 Browser；子文件相对于 `src-tauri/src/browser/commands/`，`commands.rs` 为其父文件。调用者列是生产 TS 的直接 IPC 调用位置（`ipc/` = `src/lib/ipc/`，`components/browser/` = `src/components/browser/`），不含 mock 和测试。行号为审查锚点，迁移时重新定位。

最后列是**迁移验收目标**，不是现有命令的别名。01G 必须移除旧命令注册并验证旧调用不可达、无副作用；新功能必须经相应 Core 或签名插件接口实现。不得保留旧名字作隐式转发，也不得以移除旧 IPC 代替安全与相邻流程的重新验证。

| 旧 IPC | Rust owner | TS 直接调用者 | 当前授权边界 | 持久/运行状态 | 替代任务与拒绝结果 |
|---|---|---|---|---|---|
| `browser_app_proxy_preflight` | `commands.rs:578` | `ipc/browser.ts:720` | 可信应用壳 | DB、代理编辑预检、旧 Browser 服务 | 01B；Core 代理不再依赖浏览器预检，拒绝不变更 |
| `browser_apply` | `commands.rs:281` | `ipc/browser.ts:583` | 受信挂载 + lease/epoch、代理事务锁 | DB/Vault、会话操作与代理配置 | 01C/04A/05B；过期或不符 owner 拒绝 |
| `browser_data_clear` | `commands.rs:545` | `ipc/browser.ts:646` | 可信应用壳 | DB、Vault、身份目录、清理决策 | 05E；不能删除非获授权数据 |
| `browser_decision_resolve` | `identity_ipc.rs:70` | `ipc/browserIdentity.ts:169` | 可信应用壳 + 决策请求 | 服务的 pending 决策 | 04B/05A；拒绝不匹配或已消费的决策 |
| `browser_download_pick_path` | `save_picker.rs:16` | `components/browser/BrowserDialogs.tsx:267`、`components/browser/BrowserOfferPicker.tsx:95` | 受信挂载 + lease/epoch、picker 重检 | 下载 UI 决策、目标路径 | 05D；取消、过期不发布 |
| `browser_exit_cancel` | `commands.rs:246` | `ipc/browser.ts:699` | 可信应用壳 + operation | 退出事务 | 01A；取消无退出副作用 |
| `browser_exit_commit` | `commands.rs:226` | `ipc/browser.ts:695` | 可信应用壳、仅 main + operation | 退出事务及决策 | 01A；变更后拒绝旧批准 |
| `browser_exit_finalize_ack` | `commands.rs:261` | `ipc/browser.ts:704` | 可信应用壳 + operation/receipt | 窗口关闭确认 | 01A；不接受异 owner 或重复确认 |
| `browser_exit_prepare` | `commands.rs:193` | `ipc/browser.ts:687` | 可信应用壳、仅 main | 退出事务、脏稿与临时关闭审查 | 01A；取消不退出、不写稿 |
| `browser_identity_activate` | `identity_ipc.rs:43` | `ipc/browserIdentity.ts:157` | 受信挂载窗口 | DB、Vault、活动身份及租约 | 05A；不继承旧控制窗口，拒绝错误身份 |
| `browser_identity_apply` | `identity_ipc.rs:18` | `ipc/browserIdentity.ts:144` | 可信应用壳 + 授权操作 | 目录、身份配置／修订 | 05A 身份编辑；拒绝过期或异身份操作 |
| `browser_identity_cleanup` | `identity_ipc.rs:102` | `ipc/browserIdentity.ts:192` | 可信应用壳 | 身份清理状态及树 | 05A/05E；清理失败可见，不扩大权限 |
| `browser_identity_download_display` | `identity_ipc.rs:216` | `ipc/browserIdentity.ts:195` | 受信挂载 + lease/epoch | DB、身份下载显示偏好 | 05D；只读写本身份，过期拒绝 |
| `browser_identity_draft` | `identity_ipc.rs:117` | `ipc/browserIdentity.ts:193` | 受信挂载 + lease/epoch/tab | 活动 session 的脏稿状态 | 01C 本地稿；04A 插件标签；拒绝非 owner 快照 |
| `browser_identity_impact` | `identity_ipc.rs:88` | `ipc/browserIdentity.ts:191` | 可信应用壳 | 身份目录及依赖影响 | 05A；无跨身份影响数据 |
| `browser_identity_list` | `identity_ipc.rs:4` | `ipc/browserIdentity.ts:135` | 可信应用壳 | 身份目录（普通/临时资源范围） | 05A 独立身份；拒绝其他 owner 的目录 |
| `browser_identity_reopen` | `identity_ipc.rs:148` | `ipc/browserIdentity.ts:188` | 受信挂载 + lease/epoch | DB、Vault、活动标签及身份 | 05A/04A；不自动重开旧网站 |
| `browser_identity_startup` | `identity_ipc.rs:246` | `ipc/browserIdentity.ts:197` | 真实主窗 + lease/epoch | DB、Vault、启动选择 | 05A/07A；旧档不自动重放 |
| `browser_link_target_read` | `commands.rs:530` | `ipc/browser.ts:655` | 受信链接调用者 | DB 窄接口：link_target、revision | 01E；默认 ask，失败不隐式系统分派 |
| `browser_local_grant` | `commands.rs:382` | `ipc/browser.ts:607` | 受信链接调用者；Mail 附件特定门禁 | 本地文件 grant | 01C；保留附件及路径范围，越界拒绝 |
| `browser_module_grants` | `module_approval.rs:151` | `ipc/browserIdentity.ts:207` | 真实主窗、重检 | 模块授予记录 | 03B/04D；签名、调用方、能力不符拒绝 |
| `browser_open` | `commands.rs:119` | `ipc/browser.ts:568` | 受信挂载窗口 | DB/Vault、旧 Browser 窗口与会话 | 01C/03C；不自动安装/恢复旧页面 |
| `browser_open_failed_system` | `recovery_ipc.rs:63` | `ipc/browserSecurity.ts:13` | 受信挂载 + 失败 subject | 失败导航及显式系统分派 | 01E/04D；无自动 fallback 或重复分派 |
| `browser_popup_permissions` | `commands.rs:426` | `ipc/browser.ts:617` | 可信应用壳 | 当前服务弹窗授权 | 04B；拒绝越权、保留默认拒绝 |
| `browser_preferences_read` | `commands.rs:449` | `ipc/browser.ts:623` | 可信应用壳 | DB、代理公开偏好（密钥脱敏） | 01D/01E、05C；不返回密钥 |
| `browser_preferences_write` | `commands.rs:466` | `ipc/browser.ts:631` | 可信应用壳 + revision、操作复核 | DB/Vault、代理秘密、偏好事务 | 01D/01E、05C；冲突/拒绝不写 |
| `browser_preview_network_origin` | `project_ipc.rs:71` | `ipc/browserProjects.ts:9` | 可信应用壳 + owner 重检 | 预览 origin grant | 01C/DEC-04 退役远程授权；保持零未授权请求 |
| `browser_privacy_apply` | `privacy_ipc.rs:33` | `ipc/browserPrivacy.ts:46` | 可信应用壳 + review | 身份数据及清理回执 | 05E；跨范围取消或拒绝 |
| `browser_privacy_review` | `privacy_ipc.rs:19` | `ipc/browserPrivacy.ts:44` | 可信应用壳 | 清理选择及 review | 05E；过期审查不得清理 |
| `browser_privacy_targets` | `privacy_ipc.rs:6` | `ipc/browserPrivacy.ts:42` | 可信应用壳 | 身份范围可清理目标 | 05E；不泄漏其他身份 |
| `browser_private_cleanup_status` | `identity_ipc.rs:307` | `ipc/browserIdentity.ts:203` | 受信挂载、仅 main | 临时清理状态 | 05A/05E；不得隐藏清理失败 |
| `browser_private_open` | `identity_ipc.rs:273` | `ipc/browserIdentity.ts:200` | 受信挂载 | 临时身份及窗口预留 | 05A；不可用时不打开普通身份 |
| `browser_private_review` | `identity_ipc.rs:291` | `ipc/browserIdentity.ts:201` | 受信挂载 + review token | 临时会话关闭状态 | 05A/01A；无痕未完成关闭不得当作完成 |
| `browser_project_list` | `project_ipc.rs:9` | `ipc/browserProjects.ts:4` | 可信应用壳 | 本地项目授权目录 | 01C；仅显示当前授权 |
| `browser_project_pick` | `project_ipc.rs:36` | `ipc/browserProjects.ts:6` | 可信应用壳 + picker + owner 重检 | 项目 grant（声明资源） | 01C；取消/过期不增加授权 |
| `browser_project_revoke` | `project_ipc.rs:22` | `ipc/browserProjects.ts:5` | 可信应用壳 | 本地项目授权 | 01C；撤回后不能读原资源 |
| `browser_release` | `commands.rs:366` | `ipc/browser.ts:598` | 受信挂载 + lease/epoch | 服务窗口租约 | 01C/03C；不释放其他 owner |
| `browser_request_open` | `commands.rs:71` | `ipc/browser.ts:559` | 本地受信链接调用者、插件签名/范围 | DB/Vault、路由、请求队列 | 01C/01E/04D；未授权不打开、不回退 |
| `browser_review_linux_sandbox` | `sandbox_ipc.rs:139` | `ipc/browserSecurity.ts:15` | 真实主窗、generation 重检 | 旧引擎沙箱 review | 02B/01G 退役旧引擎特例；不得放宽沙箱 |
| `browser_route_answer` | `identity_ipc.rs:191` | `ipc/browserIdentity.ts:184` | 真实主窗 + 路由令牌 | DB/Vault、路由结果 | 01E/04D；过期、取消、不可用不分派 |
| `browser_route_choices` | `identity_ipc.rs:177` | `ipc/browserIdentity.ts:183` | 真实主窗 | 身份路由选择 | 01E/04D、05A；默认询问 |
| `browser_settings_scope` | `security_ipc.rs:25` | `ipc/browserSecurity.ts:10` | 真实主窗 + identity/generation/expected | 当前身份与下载显示及安全摘要 | 03D/05C/05D；失效身份不写 |
| `browser_site_info` | `commands.rs:149` | `ipc/browserSite.ts:10` | 可信应用壳 + lease/epoch/navigation | 站点和当前安全状态 | 04B；错误导航不返回状态 |
| `browser_site_rule_revoke` | `commands.rs:168` | `ipc/browserSite.ts:12` | 可信应用壳 + lease/epoch/nav/revision | 站点规则 | 04B；过期规则无修改 |
| `browser_snapshot` | `commands.rs:349` | `ipc/browser.ts:594` | 受信挂载 + lease/epoch | 活动窗口 session 快照 | 01C/04A；不泄漏别的 session |
| `browser_transfer_ack` | `transfer_ipc.rs:32` | `ipc/browser.ts:752` | 可信应用壳 + lease/epoch/transfer | 转移草稿和回执 | 01C/04A；禁止重复或丢稿 |
| `browser_transfer_close_receipt` | `transfer_ipc.rs:6` | `ipc/browser.ts:762` | 可信应用壳 + lease/epoch/transfer | 关闭、转移回执 | 01A/01C、04A；不消费错误 owner |
| `browser_transfer_take` | `transfer_ipc.rs:68` | `ipc/browser.ts:756` | 可信应用壳 + lease/epoch/transfer | 待交付的草稿 | 01C/04A；不跨 owner 泄漏 |

### 2. Browser 会话和链接偏好

- 数据模型：`src-tauri/src/session/models.rs`、`session/db.rs`；前端会话编辑器（`src/components/session/editor/serialization.ts`、`sessionPolicy.tsx`、`SessionConnectionFields.tsx`、`SessionEditorSections.tsx`、`reset.ts`、`useSessionEditorState.ts`），快速连接 `src/lib/quickConnect.ts`，能力模型 `src/lib/sessionCapabilities.ts`。继续允许建立/编辑 Browser 书签，端口 0、原始数据字段及 URL 拼接不变。
- 打开链：`src/layouts/main/connectionQueue.ts`、`commandActions.ts`、`useShellSessionTabs.ts::openBrowserSession`、`sessionPolicy.tsx::browserUrlFromSession`、`useMainConnectionActions.ts`、`useMainWorkspaceOpening.ts`、`controlTools.ts`；`src/components/workspace/WorkspaceAdditionalSessionPane.tsx`。`src/components/search/GlobalCommandModal.tsx` 选择会话时先挂载工作区，用户在面板明确操作才打开。现由 `src/lib/webLinks/savedSession.ts` 持有拼接规则和打开回执，旧 sessionPolicy 保留重导出。只有首次成功才写最近连接，校验失败、过期和被动挂载不写。01E 普通链接已通过 Core 的 `core_web_link` 准入与分派，默认询问。04D 的签名插件交接仍待实现。
- 导入导出：`src/lib/sessionImportExport/{model,shared,portable,csv}.ts`（完整目标按网页链接上限导入，超限不截短，TC-BV2-SESSION-001）、后端 `src-tauri/src/session/db.rs` 与备份；保持内容往返，不将网页会话重放。Welcome 还原 `src-tauri/src/session/resume/{validation,legacy}.rs`、`resume.rs` 继续排除 Browser。Agent 入口 `src-tauri/src/agent/cc_bridge/mcp_http/{tools,scope}.rs`、`mcp_control/routes.rs`、`agent/safety.rs`、`cc_bridge/session_card.rs` 与前端 `src/components/agent/bridge/tools.tsx` 保留写授权；打开链接不附带网页访问能力。
- `link_target` 读写：`browser/model/state.rs`、`browser/store.rs` 的 browser_preferences 表与 revision、`browser/preferences.rs` 校验和窄读、`browser/commands.rs` IPC；`browser/portable_backup.rs`、`browser/portable_restore.rs`、`proxy/editor/runtime.rs` 的脱敏视图。旧前端 `src/components/settings/BrowserSettingsPanel.tsx`、`settings/browser/{LinkSearchSections, browserPreferencesStore, defaults}`、`src/lib/browser/openWebLink.ts`、`src/lib/ipc/browser.ts`；测试 stub `src/stubs/commands/browserStubCommands.ts`。[01E 的 Core 设置和一次性决定](core-web-links.md) 使用 `WebLinkSettings.tsx` 与 `src/lib/webLinks/client.ts`。01D/01E 保持 system；internal/未设置改 ask；未知或读取失败仅当次 ask、不覆盖原档。插件不可用不默默回退；旧显式 internal 兼容为 plugin 意图，须确认。不自动授予身份/代理。
- 当前身份路由：`browser/identity/{routes,directory,types}.rs`，规则含模块、精确主机、子域名；调用方/身份和 generation 在 `browser/commands/{identity_ipc,module_approval}.rs`、`browser/service/scopes/{module_access,startup}.rs`。05A/04D 在新接口中按相应范围重新验证；旧规则不直接产生可访问 CEF 权限。

## 3. 出口和存储边界

- 旧 `browser/platform/proxy/{mod,forward,upstream,limits,tests}.rs`；直接 Browser 调用路径 `browser/platform/{native_proxy,linux/mod,macos/mod}.rs`，Windows 平台另有导航、协议、资源 guard。01H 抽取可审计的转发库；01B 保留 Core config、Vault 与事务，05B 仅读受限快照。旧转发器不能成为允许绕过代理、直接出网或访问 Core 的通用渠道。
- Workspace/Cargo 成员和根依赖：`src-tauri/Cargo.toml` 中 `taomni-browser-routing`、`taomni-browser-http1`（两者在 `src-tauri/crates/`）。routing 被旧策略、身份目录/规则、站点、popup、导航、Linux admission/macOS/Windows 等调用；http1 在 `browser/platform/proxy/forward.rs`、Linux fetch guard 等路径；`backup/restore/archive.rs` 亦有 browser crate 关联。01H/01G 需逐个消除旧 Core 引用，不能整库删除后再修编译。
- 旧磁盘数据和迁移责任：`browser/{paths,store,preferences,portable_backup,portable_restore,history,crypto}.rs`、`browser/checkpoint/`、`browser/download/`、`browser/identity/` 与 `backup/restore/archive.rs`。01D 仅本地预览策略、链接与可移植记录的明确迁移，旧私有目录不自动读取、删除或认领；05A/05E/07A 独立签名插件的存储/备份与回退证据另行完成。退出和锁定事务仍由 Core 负责。

## 4. 候选签名 slug 与缺证据项

在当前工作树的 `src-tauri/plugins/`、`src-tauri/src/plugin/`、根 Cargo 清单和 `scripts/refactor-contracts.mjs` 检索 `tao-browser`/ `taomni-plugin-tao-browser`，未发现候选已注册插件或同名插件目录；该结论仅及当前受控源码，不证明历史发行包或用户目录安全。不得扫描真实用户档案。02A/03A/07A 以隔离样本验证候选签名清单、历史签名目录、同名非可信残留、插件不可用、旧档不动和零自动网站请求。

### 2026-12-28 公开发行物核对

[engcapa/taomni Releases](https://github.com/engcapa/taomni/releases) 的 v0.6.7～v0.6.14 均已发布，draft 和 prerelease 均为 false。逐标签核对 GitHub API 的文件大小和 SHA-256，使用仓库锁定构建的 `taomni-plugin-package --verify-catalog-signature` 与内置公钥验签。八组目录和分离签名均匹配，八次验签通过。每份有 19 个模块、10 项 legacyUpgrade，均无 `tao-browser` 或 `taomni-plugin-tao-browser`。结果限于本次下载时的目录内容。

| 版本 | 发布日期（UTC） | sequence | modules.json SHA-256 |
|---|---|---:|---|
| [v0.6.7](https://github.com/engcapa/taomni/releases/tag/v0.6.7) | 2026-12-18 | 534 | `c980bdaa482c071cb0f2c3b8f60ab42aed815bfccb80b516220286eacffbaefd` |
| [v0.6.8](https://github.com/engcapa/taomni/releases/tag/v0.6.8) | 2026-12-19 | 534 | `c980bdaa482c071cb0f2c3b8f60ab42aed815bfccb80b516220286eacffbaefd` |
| [v0.6.9](https://github.com/engcapa/taomni/releases/tag/v0.6.9) | 2026-12-21 | 536 | `90317cc53445598eb1876f3e5f369bfae423162845e6a462d9f2d75e3bccf84a` |
| [v0.6.10](https://github.com/engcapa/taomni/releases/tag/v0.6.10) | 2026-12-22 | 536 | `90317cc53445598eb1876f3e5f369bfae423162845e6a462d9f2d75e3bccf84a` |
| [v0.6.11](https://github.com/engcapa/taomni/releases/tag/v0.6.11) | 2026-12-24 | 540 | `d6d4f3a61cfe8ad0a408aea4e0c29e05835689547ff5f5b6f9a725e372402bc5` |
| [v0.6.12](https://github.com/engcapa/taomni/releases/tag/v0.6.12) | 2026-12-24 | 541 | `cf6c6f5a3aa9cdab12112902bb950b311faffe79e01390f83a7e7a02056eca27` |
| [v0.6.13](https://github.com/engcapa/taomni/releases/tag/v0.6.13) | 2026-12-25 | 542 | `c2454a5a7c42eebf133397d81c0abb8aaeff15a528969c05fc363d267514c91b` |
| [v0.6.14](https://github.com/engcapa/taomni/releases/tag/v0.6.14) | 2026-12-27 | 542 | `c2454a5a7c42eebf133397d81c0abb8aaeff15a528969c05fc363d267514c91b` |

另核对 v0.6.14 Windows x64 安装包 `Taomni_0.6.14_x64-setup.exe`（40,629,318 字节，SHA-256 `17ef0ca035e7caadf083b6b23b40246d6d7a6927d938fea1ab62920fc6153142`）、分离签名和 latest.json。版本、Windows 下载地址与签名一致，`node scripts/verify-updater-signatures.mjs` 通过。仅验证 updater 签名，未启动安装器、未读取用户 profile。随后在相同 SHA-256 的安装包上运行 Windows Get-AuthenticodeSignature，结果为 NotSigned，SignatureType 为 None。updater 分离签名与 Windows 代码签名分别记录。本机样本与元数据位于忽略目录 `qa-ui-auto-report/_local/bv2-history/`。

**2026-12-28 同名残留验证**　`41cfc7741` 的 TC-BV2-001 在 Windows 隔离 QA profile 写入无执行代码的未签名 `tao-browser` 清单、旧版本指针、保留数据和过时的启用偏好。启动及重启后，原生 `plugin_list` 均只返回 disabled 占位项，版本 `0.0.0`，有错误原因，保留数据，host、frontend、tabs、commands、permissions 均为空。版本目录、指针、清单和资料文件内容原样保留，未生成 runtime 或新代码。相邻 TC-BROWSER-005 正常重启和延后恢复时旧站点请求计数保持不变。两个用例均走真实 Windows QA Release。前者是合成残留，后者是相同版本重启，均未安装生产应用。

**2026-12-28 双版本隔离验证**　TC-BV2-UPGRADE-001 从独立的 v0.6.13 源码构建 Windows QA Release。旧版实际创建并释放一次临时 HTML 授权，写入普通访问记录和未保存的 Unicode 草稿。旧进程正常退出后，新版使用同一 QA 目录启动并重启。两次读取的密文历史、密钥摘要和文件标识均与旧版退出时一致，旧站与图标无新增请求，插件目录与注册表无新增模块，草稿仍在原 Explorer 标签中。测试排除了重复恢复到第二个工作区。详见[开发记录](development-checkpoints.md#cp-00a--two-windows-qa-releases-2026-12-28)。

**2026-12-28 真实临时身份**　v0.6.13 只有单一浏览身份。另以设计基线 `36fd55db9` 独立构建 Windows QA，TC-BV2-UPGRADE-002 实测普通和隐私窗口分别加载受控站点的两个页面，核对临时分区及其 owner，确认原生窗口已关闭后由旧版界面的「重试」完成延迟清理。候选首次启动和重启均保持 6 个请求，只有一份普通身份和一条历史记录，无私有会话残留。主窗可见，预热截图层隐藏。详见[隔离记录](development-checkpoints.md#cp-00a--pre-refactor-private-window-2026-12-28)。

这两次 QA 版本切换均未运行生产安装器。完整验收还缺最终 Core-only 候选上的升级和同名残留复核，以及精确 SHA 的托管回执。

### 2026-12-29 Linux x86-64 已发布样本

[两版 Linux 清单、运行范围与复核命令](linux-core-checkpoints.md#linux-signed-history)。v0.6.13 与 v0.6.14 的 AppImage、Deb、RPM 均通过 updater 签名验证。两次目录验签均为 sequence 542，各有 19 个模块、10 项 legacyUpgrade。签名目录、包内路径以及实测 Deb 主进程映射均未发现候选冲突。每个包里的主程序摘要独立记录，不能用版本号推定其余包也匹配。未检查任何实际用户目录。

**包管理器复核**　[Debian 13 隔离安装与升级](linux-core-checkpoints.md#linux-dpkg)通过。两个已发布版本在同一临时 HOME 首先安装 0.6.13，再覆盖为 0.6.14 并移除。程序和菜单入口消失，合成哨兵仍在。同机 [AppImage 解包运行与 RPM 兼容安装](linux-core-checkpoints.md#linux-packaged-history)均已核对两版、关闭和哨兵。未覆盖 FUSE 或原生 RPM 发行版。V2 旧身份和草稿另由 TC-BV2-UPGRADE-001/002 验证。

## 01G · 已移除的注册与保留的边界

`3d6208c85` 是摘除前的完整参考。上面 48 个命令保持逐项列举，另有过渡期新增的 `browser_retire_empty_main` 与 `browser_transfer_pending`。50 个名称排序并以换行结尾后的 SHA-256 是 `32973cf26d29760f92d610591f6e0cc374c62438e39b74396121bc0640f450dc`。

TC-BV2-009 先核对声明、分派器、专用能力和旧窗口类型，再用无参数的固定命令核验未注册响应。首尾各检查一次。Windows 本地已实际验证旧 hash 和 query 入口均恢复到主窗，未自动加载模块，原始占位文件不变。原有 `activeSideTab` 仅在内存中，回归测试将其作为失效历史状态模拟。完整证据、检查过的文件和进程范围见[本地记录](windows-core-checkpoints.md#2026-12-29--01g-core-only-integration-and-real-windows)。

兼容保留的名称包括会话类型 `Browser`、书签导入导出、历史数据文件、旧恢复引用键、离线文档关闭对话框的测试 ID 和退出错误码。它们不提供在线页面执行能力。文件管理器、应用 WebView、独立本地文档、工作区、截图与共享转发库仍归原服务维护。
