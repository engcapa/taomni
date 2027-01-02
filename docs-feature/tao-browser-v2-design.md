# Taomni Browser V2：独立 CEF 浏览器插件设计

> 2027-01-01 更新。产品负责人批准 [Windows x64 首发例外](tao-browser-v2/windows-release-candidate.md)，保留签名、沙箱与出口监管。此决定只涉及 Windows x64 的发布范围。G-CEF-01 技术验收仍为 BLOCKED，Linux 与 macOS 独立评审。下列基线与原计划保留供追溯。

- 修订日期 2026-12-27（评审修订版）。**可交接开发**：按实施计划逐卡认领。TASK-03A 及之后受 G-CEF-01（§4.1）约束。全部产品验收尚未执行。
- 当前基线 `feat/browser-v2` / `36fd55db92fccb9659924669f1d1d244352ac3d6`。初稿基线 `2fef558c2`。此轮只交付设计、图稿与任务分解。
- 阅读顺序：本文 → [实施计划](tao-browser-v2/implementation.md)（先读其 §0 交接协议）。代理默认值以 D-07 为准，配置和验收详见 §5.3、§9.3。
- 权威来源：决策看 §1.1 与 §8.2，验收目标 AC 看 §8，验证项 V 看 §9，任务范围、依赖和状态看实施计划。其他位置的映射只是摘要，冲突时以权威来源为准。
- 设计优先级：本文的已决事项取代 [原桌面浏览器设计](desktop-browser-design.md) 中 Core 内置在线浏览器、系统 WebView 网页引擎及 HTML 必须进入浏览器标签的决策。原 [安全整改设计](tao-browser-security-design.md)、历史实现和 QA 证据仍用于追溯及保留安全行为，不代表新版已实现或通过测试。

## 1. 背景、目标与非目标

当前 tao-browser 是尚未正式上线的试验性桌面在线浏览器，利用不同平台的系统 WebView；Core 同时承载了本地 HTML 预览。用户决定不继续维护该在线浏览器，而以独立 CEF（Chromium Embedded Framework）插件重新建设浏览能力，以获得统一内核、独立发布和后续 Agent 集成的基础。

### 1.1 已确认决策

| ID | 决策 | 验收方向 |
|---|---|---|
| D-01 | 直接移除旧版试验性在线 tao-browser，不做双引擎共存、不在原 BrowserRuntime 上实施换引擎 | Core-only 不再包含旧在线浏览器运行链 |
| D-02 | Core 仅保留简单本地 HTML 浏览/预览，不能演化为通用在线浏览器 | 不安装插件也能打开本地 HTML 文件 |
| D-03 | 新版在线浏览器唯一内核为 CEF/Chromium | 新版不存在 WKWebView、WebView2、WebKitGTK 的在线浏览器回退路径 |
| D-04 | CEF 浏览器作为独立插件开发、安装、升级、卸载和发布 | Core 安装包不携带 CEF；插件生命周期遵循模块规范 |
| D-05 | 保持 Core 及其他插件现有 Tauri 2 / 系统 WebView 架构 | 不更换 Taomni shell、通用 renderer host 或其他插件渲染内核 |
| D-06 | CEF 只做浏览器网页内容及其浏览器专属能力 | CEF 不承载整个 Taomni 应用 UI、其他插件或 Core 本地 HTML 预览 |
| D-07 | 浏览器初始直连，不默认启用或跟随 Application Proxy。保留跟随应用代理和独立代理两种显式选择 | 应用代理事先打开、系统有代理时首次访问仍直连；已保存的 V2 选择按身份恢复。与仓库通用网络规则的差异见 DEC-07 |
| D-08 | 启用插件后沿用 Settings → 浏览器，插件内可跳转 | 同一组设置、同一保存结果。未启用无空组，Core 设置独立可用 |
| D-09 | 本地 HTML 首版仅允许受限本地资源，保留脚本偏好和显式外链确认 | 旧放行记录不能恢复联网，脚本和 CSS 等资源都不能出网，取消外链无副作用 |

### 1.2 技术边界与候选方案

- 使用 `tao-browser` 作为新插件 slug，候选源码目录 `src-tauri/plugins/tao-browser/`。命名须核对历史 registry、manifest ID、已安装数据及发布目录，避免误识别旧模块；如有冲突先决策，不自动沿用旧身份。
- 插件为可选安装；未安装时可使用 Core 本地预览及显式系统浏览器打开链接，但**系统外部打开不是内置在线浏览器回退**。
- CEF 由插件原生 host/独立进程管理；浏览器工具栏等可信 UI 可采用现有插件 renderer，网页内容独立 CEF surface。具体 surface 模式、绑定库、CEF 版本、平台支持与性能预算须通过 Phase 1 决策。
- 旧在线浏览数据不要求自动迁移；保留用户原文件及未授权删除的数据。**本地 HTML 预览必要设置、稿件和用户文件不属于可随试验浏览器丢弃的内容。**
- 本地预览按 D-09 迁出，联网代理仅服务获准的其他业务。旧版 HTML 远程加载路径按 DEC-04 退役。具体设置归属见 §3.3。

### 1.3 非目标

- 不升级 Tauri 主版本来接入 CEF，不将 Core 或其他模块改为 CEF，也不长期维护两套浏览器。
- 不实现旧在线身份、Cookie、历史、标签页、下载任务的自动迁移或双写兼容层；不自动读取或启动旧网站会话。
- 不在首版承诺扩展商店、默认系统浏览器注册、跨设备同步、其他浏览器数据导入或完整浏览器所有高级特性。
- 不借新浏览器改造无关模块、系统 WebView、文件编辑器、安全策略、网络代理或 Agent 框架。手机端/远程自动化接入需单独定义授权与兼容范围。

## 2. 总体架构与职责边界

```mermaid
flowchart TD
    Core[Taomni Core: Tauri 2 + Rust]
    WV[现有系统 WebView / renderer host]
    Local[Core 本地 HTML 预览]
    Plugins[其他现有模块 renderer]
    Registry[现有模块注册、生命周期、授权服务]
    Browser[可选 tao-browser 插件: 浏览器业务层]
    Host[插件原生控制端]
    Owner[插件内 CEF 主进程]
    CEF[网页 surface 和 Chromium 辅助进程]
    Core --> WV
    WV --> Local
    WV --> Plugins
    WV --> Browser
    Core --> Registry
    Registry -->|认证和受限服务| Host
    Browser -->|版本化 Plugin API| Registry
    Host --> Owner
    Owner --> CEF
```

图中箭头表示所有权/调用边界，非最终接口或进程拓扑。Core/其他模块的系统 WebView 不是本项目的在线浏览引擎。CEF 的出现不得改变它们的启动、安装与渲染依赖。
两条跨边界路径另有约定：网页链接由 Core 分派后交给插件（§5.4）；网页画面优先走插件自有通道进入插件 renderer，Core 原生呈现只是备选（§4）。

| 组件 | 应负责 | 不应负责 |
|---|---|---|
| Core | 通用模块管理、签名校验、渲染器宿主、工作空间和窗口生命周期、权限、profile lease、受限 Vault、备份协调、文件打开及本地 HTML 预览、网页链接分派与交接 | CEF 初始化、Cookie、在线标签、网页导航、浏览器下载业务、CEF 专用平台引擎 |
| tao-browser 插件 renderer | 地址栏、标签栏、浏览器状态、设置、身份选择、错误与确认 UI，沿用现有 host React、翻译和 UI 标准 | 直接加载不可信在线网页到可信应用 renderer、绕过授权调用 Core |
| tao-browser 原生 host | CEF 生命周期、身份/请求上下文、网页 surface、网络路由、导航、下载、权限、数据存储、浏览器业务 IPC | 依赖 Core crate 或其他插件；读取任意 Core/Vault 数据；代其他插件渲染 UI |
| CEF 及其辅助进程 | 实际网页渲染与 Chromium 网络/渲染运行能力，遵循受支持的隔离机制 | 暴露应用管理 IPC、通用文件访问权限或未经授权的 Agent 控制端口 |
| Agent 平台 | 未来通过受控浏览器能力申请、调度、取消和审计用户授权操作 | 获得全部浏览器身份/凭据、直接接管 CEF 内部控制接口，或浏览器未安装时改用旧引擎 |

依赖方向：插件仅依赖 `taomni-plugin-api` 与获准共享 crate，不得依赖 Core crate 或其他模块。Core 不加入 CEF SDK/link/runtime 依赖；如 PoC 证明必须具备新的通用窗口/surface API，须先形成窄契约、权限模型、兼容策略和非浏览器模块回归，不将 CEF 实现代码移入 Core。参考 [模块化总体设计](taomni-modular-split-design.md)、[前端契约](taomni-modular-frontend-contract.md)、[Vault 服务设计](taomni-modular-vault-services-plan.md) 及 [manifest schema](../src-tauri/crates/taomni-plugin-api/schema/module.schema.json)。

## 3. Phase 0：删除试验浏览器，保住本地与共享能力

现状是原 [HTML 迁移设计](desktop-browser/html-migration.md) 已经将本地预览并入旧浏览器，因此禁止一次性按所有 `browser` 名称删除代码。先梳理引用和所有者、形成必要行为基线，将可用本地预览重新归入独立的 Core file-open/viewer 能力，再切换调用者并删除旧在线路径。以下路径为当前基线核查的候选范围，实施前须按新 HEAD 逐文件确认。

| 范围/当前入口 | 处置原则 |
|---|---|
| `src-tauri/src/browser/`、`src/components/browser/`、`src/lib/browser/` | 拆出 `local/`、`session_local.rs`、`openLocalHtml.ts`、本地设置/恢复/会话控制需要的逻辑；删除仅在线 BrowserRuntime、平台适配及在线业务 UI/IPC；不保留旧在线转发层 |
| `src/lib/openFile/index.ts`、`src/components/editor/workspace/documents/workspaceOpenService.ts` | 改为独立本地 HTML 预览服务；保留统一分派、读取类型判定、拒绝过期结果、只读来源、编辑器草稿和文档所有权 |
| `src/components/browser/local/LocalHtmlPane.tsx` 及桥、工具栏、本地 HTML 设置 | 保留受限预览的必要实现，移出旧浏览器业务目录；设置收敛到文件打开/预览归属，启用后由签名插件提供新的浏览器分组 |
| `src/lib/ipc/browser*.ts`、stores、stubs、i18n、`useBrowserShellIntegration.ts`、`BrowserSurfaceSlot.tsx` | 按依赖清理仅旧浏览器的命令、事件、路由、样式、主导航、偏好、恢复状态、代理管理、testid 与空入口；共享代码重新归属 |
| `openWebLink` 和其终端、邮件、Notes/Notepad、Markdown、插件前端、Settings、工作区调用者 | 保留链接确认与显式系统打开；新插件通过受控能力成为可选目标，未安装/禁用/运行失败要给出可操作状态，不在 Core 内渲染在线页面 |
| 保存的 `Browser` 会话（编辑器、快速连接、打开、工作区面板、导入导出、Agent `session_open`） | 属于用户数据。保留类型、数据和创建入口，打开改走 Core 链接服务，见 §3.4 |
| `src-tauri/src/browser/platform/proxy/`、`crates/taomni-browser-http1`、`crates/taomni-browser-routing` | 不随旧链丢弃。出口转发适配在 TASK-01H 抽为共享 crate；两个现有 crate 保留，供该适配和身份规则（05A）复用 |
| `src/layouts/main/BrowserSurfaceSlot.tsx`、`R/browser/layout_delivery.rs` | 随旧链删除。其中的显示/隐藏序号、遮挡处理可在基线提交 `36fd55db9` 查阅，供 V2 surface 参考 |
| `src-tauri/src/filebrowser/`、共享 viewer、代理及协议服务 | 名称含 browser 不代表旧在线浏览器；保留文件资源管理、SFTP、Markdown 图像、媒体、drawio 等共享消费者与窄服务 |
| `src-tauri/src/mobile/desktop/browser.rs`、相关移动接口、backup、配置、旧恢复/授权 | 逐调用者分类：只与旧在线浏览器绑定的关闭或移除，并提供明确不支持状态；保留独立远程/共享能力；新 Agent/移动能力不继承旧在线权限。保留已有文件及未授权删除的数据；清理失效引用不等于擦除数据 |
| QA、CI、兼容基线、历史文档 | 保留历史证据；按保留/替换/退役逐项说明现有用例、政策、依赖、feature list 与 contracts。禁止将旧用例整批删除或改为 skip 来获取绿色结果 |

旧在线业务不做自动迁移、旧 Cookie/凭据/身份数据不读取至新插件。仍存在的旧路径或历史配置在升级时应无害地成为不使用的遗留数据；实际需要清除时另行由用户确认。删除旧产品逻辑不授权删除用户数据。新插件使用独立数据目录与全新初始状态。

### 3.0 合入与发布规则（DEC-11、DEC-14）

- V2 全部工作在集成分支 `feat/browser-v2` 上进行。子任务 PR 指向集成分支，不直接指向 `main`。
- TASK-01A～01H 是一个整体。中间状态（旧浏览器部分拆除）不合回 `main`，不发版。
- 01G 的 Core-only 门槛通过后，Phase 0 可以独立于 CEF 合回 `main`。合回就意味着进入下一个发行版，须先按 DEC-14 由用户确认时机。02 及之后任务可在集成分支上继续，不受此确认阻塞。
- 移除发行版的发行说明须写明：内置在线浏览器已移除；旧身份、书签、历史和下载记录不迁移；相关文件留在原应用数据目录的 `browser/` 下，不自动删除；保存的 Browser 会话仍可打开。
- 已知事实：版本标签 v0.6.7～v0.6.14 包含旧浏览器代码与默认可见的导航入口。2026-12-28 已核实这八个版本均有公开的正式 Release，签名模块目录中未发现同名插件。见[兼容基线 §4](tao-browser-v2/legacy-compatibility-inventory.md)。实际安装量未知，DEC-14 合入与发布时机仍需用户确认。

### 3.1 本地 HTML 预览契约

- Core-only、CEF 缺失/未安装/禁用/损坏或断网时，文件打开服务仍可打开 `.html`、`.htm`、用户或 Agent 生成的本地 HTML、关联本地 CSS/图像/SVG；Explorer 被动缩略图保持净化、无作者脚本。
- 最小 UI：文件名/来源标识、打开、刷新、缩放、关闭、加载/错误、显式系统打开或源码编辑入口（复用既有共享编辑器），不提供远程地址栏、在线身份、在线历史/收藏、在线代理或浏览器下载列表。当前分栏、设备模式、控制台等高级本地预览交互先保留行为与断言，若要精简需另获确认，不能把减少功能等同于放宽安全或丢弃草稿。
- 通过真实文件身份及来源、权限和当前所有者授权，只允许必要本地关联资源；临时 SFTP/邮件文件各自受限、只读且不做自动恢复；会话到期、取消、切换和关闭回收资源。未授权文件及网络访问拒绝。既有脚本设置不得被升级重置为更宽权限；需要交互式本地 HTML 时仍在隔离上下文运行，不暴露 privileged IPC、Vault、通用文件访问或可信应用 origin。
- 首版禁止预览主动联网，去掉按次放行、远程代理与开发 origin 设置。即使启用作者脚本也拒绝远程请求；外部链接仅由明确用户操作和现有确认/分派服务交给系统浏览器或已授权 CEF 插件，取消/过期不得打开。无可验证的隔离能力时显示静态/源码等安全替代，不开启任意网页执行。
- 保留用户文档、草稿保护、文件关联、只读副本所有权、保存冲突处理、最近文件的有效语义，以及本地策略中仍适用的字段。正式移除前对照原 `TC-BROWSER-008` 与 file-open cases 明确回归或经产品确认的差异。旧在线会话恢复不可继续访问网页，旧本地恢复引用不得在启动时自动运行作者脚本。

### 3.2 拆除的先后顺序与兼容事务

按本章入口清单逐项拆除。以下 `R/` 指 `src-tauri/src/`。不增加旧在线链转发层；拆除结束后逐个调用旧命令必须安全失败。

**步骤 1 · 建账（00A、00B）**

- 从 `R/browser/commands.rs::handles` 当前 48 个命令逐项向前追到 TS、菜单、调用窗口和 stub，向后追到注册、事件、存储及退出钩子。
- 同时盘点保存的 Browser 会话调用点（§3.4）、链接偏好和要保留的可复用代码（步骤 6）。
- 以 70 个现有 TC-BROWSER ID、相邻工作流及应用兼容基线作证，记录原断言与退役原因。保留未授权删除的旧目录和原始备份。

**步骤 2 · 解除共享反向依赖（01A、01B）**

- 从 `R/browser/commands/origin.rs` 移出可信窗口与 origin 校验，保留 main 专属写权限，更新 `proxy/mod.rs`、`proxy/editor/`、`update.rs`。
- 将 `runtime/shutdown.rs`、`commands/plugin.rs`、`useApplicationExit.ts`、`updateService.ts` 及 MFA 重启的审批迁至 Core 文档关闭协调器。准备时收集 owner 和保存决定，提交前复核；任一拒绝则恢复全部参与者，全部同意后才最终丢弃。未装插件时不阻塞。
- 应用代理页解除对 `useBrowserStore` 的依赖。修改应用代理前对受影响在线页面的复核（`browser_app_proxy_preflight`）在旧浏览器存在期间必须保留，收进一个可拔除的适配点，步骤 7 随旧链删除。

**步骤 3 · 迁本地事务（01C）**

- 拟新增 `src/lib/openFile/localHtml.ts` 和 `R/viewer/local_html/`。
- 统一请求携带 requestId、documentKey、source、只读原因、workspace 及取消信号，返回 opened/reused 与稳定 previewRef，或 stale/cancelled/failed。
- grant 沿用现有约束：最长 60 秒（`R/browser/local/grant.rs::GRANT_TTL_MS`）、单次使用、绑定窗口实例、generation、来源和真实文件。刷新轮换 token，切换使旧会话失效，迟到结果不得改焦点、最近文件或写盘。
- 保留文件句柄身份、逐段 no-follow、声明关联集及单文件临时根。
- Mail 的只读 HTML / HTM 附件由 Core 按当前应用配置单独审批。用户可选仅本次、当前应用会话或持久授权，可在「常规 → 文件打开 → 本地 HTML」撤销。旧 Browser 身份授权不读取、不迁移，新的授权不随普通备份恢复。每次仍须核对启用的签名 Mail、来源窗口、请求时效和真实下载的单个文件。允许预览不授予相邻文件、写入、联网或恢复权限。
- Windows 映射域、Linux 自定义协议、macOS 随机端口 loopback 分别验证。macOS 路径缺 WebView label，必须严格验证 authority 与 bearer token，禁止记录或外传。
- 保留 opaque sandbox、响应 CSP、nonce 桥和净化。桥消息不能单独证明用户手势。

**步骤 4 · 迁偏好与备份（01D）**

- 新 Core profile 下只记录本地 HTML 字段、链接偏好、revision 与迁移结果。
- 读取顺序：已提交新值优先；其次读取已迁移的 `browser_preferences.local_html` 白名单字段；未迁移才看 `taomni.fileOpen.preferences.v1`。
- 核对 `taomni.browser.localHtmlMigrated.v1` 和逐身份 settings.sqlite。多身份冲突、损坏或来源不明时关闭脚本并提示，禁止恢复目录、网络或凭据授权。只读提取，提交后标记，失败可重入。
- 旧 `browser/portable-v1.json` 保留大小、路径、摘要、格式、历史加密校验；合法档隔离旧段并告知未导入，恢复其余数据。保留热备副本旧表脱敏与 journal 断点恢复，禁调用旧在线恢复钩子。

**步骤 5 · 切换共享入口（01E、01F）**

- `openWebLink` 与 `pluginFrontendHost.ts::openBrowserLink` 均经 Core 链接服务。链接偏好与 Browser 会话按 §3.4。URL 校验从 `R/browser/policy.rs::validate_web_url` 迁入该服务。
- 仅受信调用者可请求 HTTP(S) GET。邮件附件按只读移交，mailto 单独分派。主窗/分离窗复核签名、启用状态、真实来源、当前目标及请求时效。
- 原 internal 和旧恢复引用不默认为系统打开。缺插件时显示可用选择；取消、证书失败、撤权不转出。
- 关闭 `/api/v1/desktop/browser` 在线能力并向旧客户端返回明确不支持；更新 IM 别名/帮助、Web 移动端及窗口过滤；保留屏幕与输入的独立授权。

**步骤 6 · 抽取可复用代码（01H，可与步骤 2～5 并行，必须早于步骤 7）**

- `R/browser/platform/proxy/` 现为 loopback 转发器：每实例随机令牌，支持带 Basic 认证的 HTTP 上游和 RFC 1929 账号口令的 SOCKS5 上游，拒绝保留地址，失败时阻断。CEF 需要同样的适配（§5.3 第 5 条），抽为共享 crate 后由旧链和插件共同引用。

**步骤 7 · 摘除（01G）**

- 删除 BrowserRuntime 初始化、新库旧表创建、命令、专属能力 `browser-*`、菜单、快捷键、侧栏、恢复、测试替身与旧在线适配，以及步骤 2 的复核适配点。
- 同步 `src-tauri/build.rs::build_fetch_guard`、Linux helper、Cargo features 和 lock。先查历史备份格式是否仍需窄依赖；只删除不再被任何 crate 引用的依赖。
- 保留应用 WebView 启动与恢复、截图、文件资源管理、Markdown 图片、媒体及共享协议。

### 3.3 Settings 迁移边界

旧入口 `src/components/settings/panel/SettingsPanelView.tsx` 包含 general/file-open、network/app-proxy 和 browser。原 `BrowserSettingsPanel.tsx` 的 7 个分类承载 8 个搜索锚点。按下表**迁移内容及搜索词**，不把整个旧面板搬进新模块。原型展示宽屏内容和不同选项的条件状态，实际只展示所选模式。窄窗口按组纵向排列。

![Settings 与浏览器代理状态 v1](tao-browser-v2/settings-v1.drawio.png)

[可编辑图稿 v1](tao-browser-v2/settings-v1.drawio.png) · 1200 × 720 · 入口与默认值已确认，布局为示意，非产品截图。

| 旧组 / 锚点 | 新位置及 owner | 插件不可用时 |
|---|---|---|
| 常规 / `browser-links` | Core「常规 → 网页链接」。取值为打开前询问、系统浏览器、插件（启用时可选），迁移见 §3.4。插件设置可跳转，不复制偏好 | 仍可确认系统打开。已选插件时说明原因并给安装/启用入口，不改保存值 |
| 常规 / `browser-search` | 插件「常规」。搜索引擎与模板独立保存，校验 URL 和查询占位符 | 不提供在线搜索设置 |
| 身份 / `browser-identities` | 插件「身份」。创建、命名、选择、规则、启动和移除影响预览。新建不自动切换 | 不读旧身份，不初始化引擎 |
| 网络 / `browser-network` | 插件「网络代理」。身份名称、三态选择、生效状态、独立配置和测试。详见 §5.3 | 无浏览器编辑器，Core 应用代理照常使用 |
| 隐私 / `browser-data` | 插件「隐私与权限」。站点、弹窗、模块授权、分类清除及重试 | 仅模块管理可显示留存数据和单独永久删除确认 |
| 下载 / `browser-downloads` | 插件「下载」。当前身份的显示偏好、保存与冲突策略，预留任务不随视图删除 | 保留模块商店自身下载入口 |
| 本地 / `browser-local-html` | Core「常规 → 文件打开 → 本地 HTML」。替换 FileOpenSettings 中的旧跳转和双语说明，去掉 HTML 联网/代理开关，保留受限脚本开关、迁移提示和离线说明。显示当前应用配置下 Mail 的只读附件预览授权状态及撤销入口 | 完整可用。Markdown 图片原有代理独立保留 |
| 关于 / `browser-about` | 插件「关于」。CEF/Chromium 版本、更新、沙箱、WebRTC、DNS、网络覆盖分别显示已验证、未知或受限 | 由模块管理提供版本与修复，不用系统 WebView 代测 |
| 网络 / `app-proxy` | Core「网络 → 应用代理」。保留手工、会话、测试和写入回执。全新安装默认关闭，升级保留用户值 | 不挂载浏览器 store，不依赖插件进程 |
| 模块商店 / 模块下载、备份、移动服务 | Core 保留商店网络与通用备份协调。去掉旧浏览历史和旧远控浏览入口，获授权的 V2 历史在插件范围独立选入 | 可安装、修复、管理保留数据。旧历史不随普通备份导入 |

**导航和状态规则。** 沿用「Settings → 浏览器」，仅签名插件已启用时显示。插件菜单「设置」跳到同一面板、同一身份与锚点，已有草稿不能被第二个入口覆盖。Core 仅挂载受信 renderer 或跳转，并维护中英文搜索与无副作用的旧锚点别名。调整 `settingsSearch.ts`、`settingsNavigation.ts`、分组折叠、计数、空结果、快捷键、IPC 订阅与 i18n。搜索「代理」分别呈现应用、模块下载和已启用的浏览器代理，不能把浏览器代理链接导向全局编辑器。搜索与打开一般设置不能启动 CEF、探测站点或读取网页内容。旧链接定位到不可用项时显示安装/启用/修复动作。禁用或卸载后卸载 renderer、取消未提交编辑与订阅，焦点回到有效入口。

**控件验收。** 保留原设置的已改计数、加载/保存/失败重试、失败草稿及局部重置。只重置明确列出的当前身份偏好，展示影响并确认，不清历史、Cookie、下载、其他身份、Core 文件偏好或全局代理。复用 Core UI、窗口本地 appDialogs 和插件 API 共享 UI，使用 host React、翻译与主题 token。按 UI-FRM-04/05、UI-BTN-04、UI-DLG-04/06/07/10、UI-FBK-04、UI-KEY-02、UI-PLAT-01/02、UI-SRF-04、UI-A11Y-01 映射步骤。内容区例外查 §9 后另行登记，不能借用远程桌面例外。

### 3.4 保存的 Browser 会话与链接偏好（DEC-08、DEC-09）

`Browser` 是现有会话类型（`R/session/models.rs::SessionType::Browser`，默认端口 0），本质是网址书签。**保留类型、数据和创建入口，只替换打开后端。** 会话不保存身份或代理；在插件中打开时按 §5.4 选身份。

| 现有入口 | Phase 0 之后 |
|---|---|
| 会话编辑器新建/编辑；快速连接的 `browser`/`http`/`https` 前缀（`quickConnect.ts`） | 不变 |
| 双击与命令面板打开（`connectionQueue.ts`、`commandActions.ts`、`useShellSessionTabs.ts::openBrowserSession`） | 经 Core 链接服务按偏好分派；`sessionPolicy.tsx::browserUrlFromSession` 的拼接规则不变 |
| `WorkspaceAdditionalSessionPane.tsx`「在浏览器打开」 | 同上；文案不得承诺内置浏览器 |
| 导入导出（`sessionImportExport/`）、备份 | 字段原样往返 |
| Welcome 恢复（`is_recoverable_saved_session_type` 已排除 Browser） | 保持排除 |
| Agent MCP `session_open` / `session_open_editor` | 保留现有写授权检查，走同一链接服务；打开网页不授予页面读取或操作权限 |

Core 持有链接偏好 `ask | system | plugin`：

| 旧值或状态 | 新行为 |
|---|---|
| `system` | 保持 `system` |
| `internal`（含从未设置过的默认值） | 迁为 `ask` |
| 读取失败或未知值 | 按 `ask` 处理并提示，不覆盖原存储 |
| 已选 `plugin` 但插件不可用 | 当次按 `ask` 呈现原因和安装/启用入口，保存值不变 |

- `ask` 对话框提供：系统浏览器打开、插件打开（可用时）、复制链接、取消。复用共享对话框并遵守 UI 标准。
- 调用方显式传入的旧 `target: "internal"` 在兼容期按 `plugin` 解释。插件不可用时给出安装/启用和系统打开选项，不自动系统打开。
- 旧用例中「默认打开内置浏览器」的断言（如 TC-BROWSER-009）改为「默认询问」，保留系统打开、单次覆盖和去重断言。

## 4. Phase 1：CEF 技术可行性 Gate

只建设限于隔离 QA 的原型，不是正式产品，也不引入 Core 全量替换。选定明确的 CEF/Chromium 版本和分发来源、许可证、绑定方案（如 cef-rs 候选）及 Rust/C++ FFI 边界，记录 API 稳定性、原生工具链和维护者风险；本文未验证任何候选对具体平台/版本的支持。

| 候选 surface | 做法与优势 | 必须用原型验证的风险 |
|---|---|---|
| B1：CEF OSR + 插件自有通道（首选验证） | 插件 host 离屏渲染，经带一次性令牌的 127.0.0.1 WebSocket 把脏区发给插件 renderer 画到 canvas，输入经同一通道回传。沿用 RDP 模块已有模式（`src-tauri/plugins/rdp-client/renderer/` 下 `panel/useRdpConnection.ts`、`panel/canvas.ts`、`wire.ts`）。不改 Core，弹窗菜单天然位于画面之上 | 拷贝与带宽（1080p BGRA 60 fps 未压缩约 475 MiB/s，脏区或编码的效果须实测）、延迟、经隐藏输入框接入 CEF IME 接口、光标、文本选择、拖放、无障碍、视频、隐藏与释放 |
| B2：CEF OSR + Core 原生呈现 | 共享纹理或共享内存交给 Core 原生层合成，拷贝少 | 需改 Core（TASK-03E）并先发 Core；GPU 设备丢失、层级、裁剪、三端实现与目录兼容 |
| A：原生子窗口/视图嵌入 | 直接利用原生合成与输入 | Tauri 与独立 host 的窗口所有权、跨进程句柄边界、Z-order、裁剪、跨窗迁移、焦点、DPI、系统菜单与释放 |
| C：独立浏览器窗口 | 嵌入耦合低，适合隔离验证 | 与工作空间标签、键盘及窗口恢复的一致性。若最终不能嵌入，须用户明确接受后才能签收 |

验证顺序：先用 C 打通引擎，再验证 B1；B1 未达标时验证 B2 与 A。三平台分别验证窗口机制，允许同一 CEF 内核使用窄平台适配，但不能形成不同网页引擎。最终选型由证据决定。

### 4.1 Gate G-CEF-01（进入完整产品开发前）

2026-12-31 用户确认调整开发顺序。允许在 `feat/browser-v2` 提前编写 TASK-03A 及后续代码，正式插件保持默认关闭。此例外仅覆盖开发顺序，优先于本文和任务卡中的相反排序。沙箱、首帧、联网、签名、发布和实际验收条件保持不变。[实现范围与未接通项](tao-browser-v2/control-host.md)。

1. 在 Windows、macOS、Linux 的实际 hosted 环境明确支持 OS/架构；目标以现有常见模块 `windows-x86_64`、`linux-x86_64`、`darwin-aarch64`、`darwin-x86_64` 为候选，支持矩阵须由实际构建/运行证据核定，不提前宣称全覆盖。
2. CEF 最小独立 host 启动完成，连接/握手、确定性 fixture 网页显示和关闭成功；记录 CEF 版本、源码 SHA、运行时与 OS/runner、CPU 架构、包清单、辅助进程、资源与沙箱状态。不得以禁用沙箱或削弱 Core 安全换取可启动。
3. 对实际做过原型的候选（§4 的 C、B1，以及按需的 B2、A）形成定量对比：首画面、交互到可见更新延迟、冷/热启动、空白/多个标签 RSS 和 CPU、隐藏窗口活动、稳定运行、退出后进程/资源回收、包体积；固定 fixture、硬件、工作负载、样本数与分位数。以测得基线及产品要求确定正式性能预算、回归阈值和支持矩阵，不捏造数值。
4. 通过实际 OS 输入与 WebView/CEF 生命周期的验证确认焦点、IME、标准快捷键、缩放、高 DPI、多屏、原生菜单、遮挡和关闭行为；不以 renderer mock 冒充原生 surface。确认 Core 和非浏览器模块不需要 CEF 才可启动/运行。
5. 验证可签名、可安装、可卸载的 CEF 运行文件组织；评审依赖供应链、许可 notices、CEF 安全更新路径和运行时发布职责。任一平台缺可信证据，标记 BLOCKED 并评审支持范围，不默认为支持。
6. 输出 `G-CEF-01` 评审记录：选型、未选方案、支持 OS/架构、原型局限、性能预算、最小窗口/IPC 合同及原始证据。未通过不进入依赖该 surface 的完整 UI 交付；独立 Phase 0、文档、通用 UI 工作仍可按边界推进。
**通过条件（逐平台判定，任一缺失即该平台 BLOCKED）**

1. 所有发行进程角色的沙箱开启并经实测确认。
2. 签名包安装到空的隔离 profile 后可断网启动，不依赖开发机 SDK、PATH 或工作树。
3. 网页画面嵌在 Taomni 工作台内。独立窗口方案仅在用户书面确认后算数。
4. 系统级输入正确：中文组词、平台主修饰键快捷键、焦点进出、DPI 变化。
5. 默认直连时各代理记录器零请求；代理模式失败时源站零请求。
6. 正常关闭、强杀 Core、host 崩溃后均无所属残留进程。
7. 未安装插件的 Core 正常启动，且不链接、不携带 CEF。
8. 许可与第三方 notices 审查完成，安全更新路径与责任人明确。

**平台范围（DEC-13）。** `windows-x86_64` 为首发必需。`linux-x86_64`、`darwin-aarch64`、`darwin-x86_64` 各自判定；未通过的平台不写入清单 `platforms`，不阻塞其他平台。

**性能门槛。** 本文不预设数值。02E 按 §4.2 给出实测分布和建议阈值（至少包含输入到可见帧 p95、冷启动到首个可操作画面、单标签空闲 RSS 与 CPU、包体积），由用户批准后写入评审记录。批准前 G-CEF-01 视为未通过。

**不通过时。** 不开始 TASK-03A 及之后任务；记录 BLOCKED 与原始证据；向用户提出备选（换呈现候选、缩小平台范围、接受独立窗口、暂停插件）并由用户决定。Phase 0 成果留在原处，不自动回滚；是否发版仍按 DEC-14。

### 4.2 原型交付合同

以正式插件包的安装目录运行，禁止依赖开发机 SDK、环境 PATH 或工作树。按 §4 的顺序验证 C → B1 → B2/A。比较「小型签名模块 host 监管插件内 CEF 应用」与「host 直接作为 CEF 主进程」，前者先行，便于隔离入口和消息循环，但必须补齐第二条本地通道的双向认证和终止监督。CEF 应用仅属插件。C 若成为唯一可行路径，先呈交产品取舍，不自动修改交互目标。

| 候选目标 | 必须实测的差异和拒绝条件 |
|---|---|
| windows-x86_64 | 验证 HWND 父子关系、焦点、IME 候选、DPI、D3D 资源复制和设备丢失。按入选版本核对沙箱同一可执行入口。M138+ 验证 bootstrap + 客户端 DLL 或官方同构建方案，子进程分流、sandbox_info 与 Core 暂停创建和 Job 监督共同运行 |
| darwin-aarch64、darwin-x86_64 | 分开原生构建与执行。NSView 指针不能跨进程直接传递，A 的该路径排除。验证 IOSurface 复制、AppKit 主线程、菜单和红绿灯、Helper 沙箱早于 Framework 加载、各角色签名与 entitlement。Intel 缺证据不能由 ARM 代签 |
| linux-x86_64 | X11、XWayland、原生 Wayland 分列。验证原生父窗可用性、共享帧 fd/plane/格式与软件合成、glibc、库搜索路径、noexec、命名空间和 seccomp。用户态安装不得依赖提权。Xvfb 不能证明 Wayland 或硬件加速 |

**画面与事件分流。** `plugin/host.rs` 默认 RPC 帧 4 MiB，1080p BGRA 一帧约 7.91 MiB；`plugin/host/pump.rs` 当前 PluginEvent 分支为空。禁止传 JSON 像素、长期缓存 CEF 回调句柄或假定 WebView 可导入纹理。回调内复制到自有缓冲，经窗口绑定的有界通道同步序号、尺寸、脏区、栅栏、释放通知，拒绝失效实例及异常尺寸。慢消费者合并可替代帧，状态丢失补快照，权限决定和关闭回执不得丢弃。输入携带对应矩形/缩放版本，DIP 与屏幕像素转换可回验。真实截图需同时看到工具栏、网页及覆盖层。隐藏、模态及移交期间停止错误目标的输入，恢复时重绘。不支持的候选给出依据，不能填零延迟。

**性能验收。** 预登记同一 QA release、CPU/GPU/驱动、显示后端、DPI、夹具和缓存条件。建议 1080p/4K、1/5/20 标签、两身份、冷/热各 30 次、每场景交互 200 次、长稳 60 分钟起，样本量按尾部分布复核。分测未装、已装未用、首次验签与打开、热打开、视频/滚动、隐藏、并发下载、迁移及关闭。记录动作到首个可操作画面、OS 输入到匹配可见帧 p50/p95、失败率、帧队列/丢帧、CPU、全进程内存和私有量、GPU、流量、磁盘峰值及退出残留。预算须先列产品约束，再依据原型批准各平台阈值，用独立样本复验。超时、失败及长尾均留原始记录。不得套用 RDP 阈值。

## 5. 新版插件运行时与交互

建议插件拥有原生 host/CEF 浏览器 owner 与 CEF 自身辅助进程，Core 复用模块生命周期管理。CEF 相关 UI 线程、初始化/关闭顺序、进程启动/消息循环由 PoC 明确，禁止在 React renderer 内初始化 CEF 或假定现有通用 host 协议天然支持 surface 事件。

- 插件状态：未安装 → 可安装 → 安装验证 → 已禁用/已启用 → 按需启动 → ready/失败 → 停止/卸载；安装、启动、重启及升级按已有模块流程展示独立状态、取消和可重试错误。未安装或 host 崩溃不影响 Core、其他模块与预览。
- Core registry 验证权限、安装版本和活跃 generation 后才允许建立能力会话。通信契约带请求/实例归属、取消、超时、结构化错误、有限事件和失效检查，迟到响应不能恢复已关闭窗口或身份。能力范围见 §5.1，接口约束见 §5.2，具体名称待原型验证。
- 浏览器 UI 采用可信模块 renderer，网页 surface 仅属于指定浏览器标签/窗口。导航、标签、窗口转移、聚焦、关闭发生在单一 owner 下；源窗口在迁移提交前保持可用，失败恢复。Host crash 反馈错误和显式重试，不自动恢复网站或静默使用系统 WebView。
- 禁用、卸载、升级、应用退出、profile 锁/关闭时停止接受新请求，撤销有效会话和未完成授权，取消 I/O 和任务，按依赖顺序关闭 surface/browser/context/CEF 并清理自身辅助进程；不得终止不属于该插件的进程。处理超时、失败、重入和中途终止；保留数据，退出后不残留活跃浏览器任务。

### 5.1 首版能力边界

| 领域 | 插件拥有的能力 |
|---|---|
| 浏览与页面 | 显式打开、停止、刷新、前进后退、标签、弹窗/独立窗口的明确归属；显示当前页面来源与导航状态 |
| 身份 | 默认身份初始化、多个隔离 Profile、切换、无痕/临时上下文、清除与重启恢复策略；不跨身份泄漏会话 |
| 网络 | 每个身份默认直连（none），可主动选择跟随应用代理（app）或独立代理（custom）。失败禁止静默直连，不依赖另一插件。详见 §5.3 |
| 下载 | 单 artifact 后台任务、跨视图状态、连接/下载/验证/完成、字节与总量/百分比、取消、重启恢复与可重试错误；使用安全部分文件、Range 校验、可用校验和、原子替换，遵循 AGENTS.md |
| 浏览器数据 | 数据、书签和历史归插件，独立授权的备份/恢复及数据清除；可观测进度、失败与重试；浏览器状态不得变成 Core 业务表 |
| Agent 能力 | 有权限限制的已绑定浏览器会话及页面操作能力、可理解的审批/撤权、取消和审计；后续接入 Agent 平台公共接口，不建立通用不受控远程控制通道 |

首版功能目标包括常规网页浏览、标签/窗口、身份隔离、代理、下载、权限、书签/历史与恢复、键盘/主题；Agent 接入可在定义核心浏览器语义后分阶段交付。具体控件和行为范围以 §3.3、§5.3、§6.2 和对应任务卡为准。

### 5.2 生命周期与最小接口

**启动**

- 安装态与运行态分开。已安装且启用允许加载签名设置 renderer。打开设置可以只启控制端。
- 显式打开网页后按需经过 authenticated → engine-ready → surface-ready。
- 控制端接收实例令牌和 profile lease。浏览器进程及其辅助进程只得到运行所需的最小信息；握手密钥、环境、管道和文件句柄隔离。
- 确认沙箱、身份和出口后才允许首个请求。

**协议与授权**

- 复用 `plugin/host/launch.rs` 的握手与服务版本协商。
- 普通操作异步返回 operationId。状态带 hostInstance、generation、windowInstance、surfaceId、revision、序号和结构化错误。
- 订阅按窗口和插件生存期释放。缺序号拉快照；重试创建新操作；旧实例回执不改 UI。
- Core 签发类型化、限期、可撤销的操作许可。敏感命令拒绝经通用 `plugin_invoke` 透传。
- 页面操作再绑定身份、frame、已提交 origin、导航版本和动作，授权前及执行前各检查一次。

**线程与超时**

- 主程序及辅助进程按目标版本处理 CefExecuteProcess 分流、CefInitialize 早退、消息循环和 CefShutdown。Rust FFI 明确线程、引用计数、panic 隔离与销毁。
- CEF UI、RPC/心跳及文件 IO 分离。现有请求 30 秒、心跳 10 秒、停止约 5 秒仅为基线。不得持 registry/process 锁等待用户、首帧或网络。

**跨窗移交**

- 顺序为准备 → 目的端就绪 → 单点换主 → 释放旧端。失败保留源端，输入只到达当前 owner。

**关闭**

1. 可撤销预检（含 beforeunload）。
2. 提交后封入口、撤权、停 I/O。
3. 等待 popup 和各 browser 的 OnBeforeClose，隔离迟到 IO。
4. 释放 context、退出消息循环、主线程 Shutdown。
5. 确认进程树退出后才释放写租约。

**异常**

- 锁定和安全撤权立即遮挡并阻断，网页不能否决。
- 超时仅清理已确认归属的进程树；回收未证实时禁止换版或删除。
- 监督重启只恢复空控制端，不重放地址。网页进程、GPU、host 故障分别处理。

### 5.3 浏览器代理设置与生效规则

**初始值 `mode="none"`。浏览器默认直连。** 全局 Application Proxy 自身在新安装时仍为关闭。已有应用设置按原值保存。安装、首次打开、启用插件、创建或重置身份都不修改全局开关。用户曾在 V2 明确保存的身份配置跨窗口和重启继续生效。禁用、更新或卸载重装保留数据时也不重置。旧试验浏览器的网络设置、代理口令、会话引用不自动导入。插件安装器、更新器、Markdown、语音等其他消费者沿用各自的既有策略。

按原 `browser/ProxySections.tsx::NetworkProxySection` 排序与交互呈现。设置位置为「Settings → 浏览器 → 网络代理」，显示目标身份、已提交模式和实际出口。独立配置复用原 `ProxyEditorModal` 和 `AppProxyPanel` 的交互。由宿主提供受限编辑对话框或抽取到批准的共享组件，插件禁止反向 import Core。Core 的 `ApplicationProxySettings.tsx` 解除对 useBrowserStore 的依赖，改用窗口实例、Core profile generation 和编辑会话。应用代理只在「网络 → 应用代理」修改。

| 已选模式 | 服务端解析和实际出口 | 界面与边界 |
|---|---|---|
| `none` 直连（默认） | 显式直连。绕过应用、系统、环境及自动代理，阻断旧连接池复用。新身份不复制父身份代理 | 显示「当前生效 · 直连」。全局代理或其凭据变更不打断此身份，不触发其变更审批 |
| `app` 跟随应用代理 | 必须主动选择。复用 Settings 严格解析。明确关闭等效直连，与旧 `browser/network.rs::app_mode_follows_application_proxy_and_respects_disable` 一致。配置不可读、损坏、未配完整、凭据失效或连接失败必须阻止 | 只读显示已启用、已关闭（当前直连）、不完整或读取失败。跳转应用代理编辑或测试。切换到已关闭策略需明示将直连；从开启改关闭要复核受影响流量 |
| `custom` 独立代理 | 普通身份各自持久化配置，支持已保存 Proxy 会话引用与手动 HTTP CONNECT / SOCKS5。缺配置、会话被删或认证失败均阻止 | 摘要、编辑、测试连接、保存、取消、重试。切离模式不丢已保存配置，不写全局配置。凭据仅显示「已配置」 |

**提交与回滚**

1. 读取投影 `{identityId, generation, revision, mode, effective, routeRevision, customSummary, status}`，其中 effective 为 direct/proxy/blocked/pending。无历史的新记录才初始化 none。读失败、未知模式或已保存的配置损坏时显示 blocked，禁止用默认值掩盖故障。每个独立临时身份初始直连，仅会话内保留后续选择，已有代理身份切入无痕前须确认出口差异，不自动传递网址；同一身份打开标签、弹窗和移窗保持原出口。先展示将使用的出口再加载，绝不把已代理标签迁往新直连身份。
2. 选择模式沿用即时保存。若涉及活动页面、后台身份、下载或访问范围变化，先展示目标、受影响数量、出口差异和后果。取消保留原模式、任务和草稿。选择未配置 custom 时明确「未配置，已阻止连接」，不能沿旧直连继续。独立编辑器只提交草稿，字段有会话或主机、1～65535 端口、类型、用户名和替换/清除口令。测试连接只走草稿路径，不提交、不改当前出口，不把测试成功当作 CEF 生效证明。脏关闭先确认，取消编辑回到已提交的模式和配置。
3. 后端按 owner、revision 与授权原子提交。口令由受限 Vault 服务暂存和撤销，UI 不获得原值。保存中禁重复，失败保留可修正草稿并显示上一确认值。模式已提交但引擎应用失败时保持阻止并允许重试。切窗换身份、撤权、过期或冲突使旧测试/保存回执失效，清除暂存。重置要确认范围，当前身份网络恢复 none，解除其自有凭据引用，不删共享会话和全局凭据。
4. 变更按身份和 routeRevision 封住旧请求，处理现存连接、认证缓存、worker、长连接及在途下载，确认新上下文就绪才放行。不得自动重播 POST 或转移已绑定出口的下载。应用配置变化只通知 app 身份；无法继续在旧路由执行时阻止并提示重新确认。失败不得附带 DIRECT 备用出口。未显式选择 app 的用户永远不因全局开关开启而改走应用代理。
5. 兼容策略见[增补稿 §4.2](tao-browser-chrome-compat-design.md#42-网络执行)。直接读回 CEF 的 direct 或单一 fixed_servers 设置。认证转发器用仅当前引擎可用的回环地址与挑战响应，向上游执行 HTTP CONNECT 或 SOCKS5 认证。普通模式保留 Chromium 对 WebRTC、WebTransport、QUIC 和 HTTP/3 的协商。代理失败禁止网页、WebSocket、Worker 和下载直连重试。按类别核对实际目的 IP、DNS、实时通信、代理连接与进程归属。未经验证的路径保持不可用。受控限制组继续验证原有拒绝与零流量断言。
6. 本机策略按身份绑定风险、代次和出口修订，沙箱询问按本机共享。独立代理的密码或会话引用由 Core 在本机加密，模块只接收脱敏投影。便携文件沿用 V2 字段，依赖本机凭据时仅保存 Reconfigure。恢复、失去密钥或无法确认归属时要求重新配置。详情见[权限与资格矩阵](tao-browser-v2/chrome-compat-qualification.md)。

### 5.4 链接交给插件打开（DEC-09）

分工：Core 决定去哪里打开，插件决定用哪个身份、经哪个出口加载。

```ts
// Core → 插件 host；只在内存中存在，不持久化、不写日志
interface BrowserLinkRequest {
  requestId: string;        // 手势级去重键
  url: string;              // 完整的 http/https 地址
  source: string;           // WebLinkSource
  sourceModuleId?: string;  // Core 从已验证的调用方填入
  sourceWindow: string;     // Core 从调用窗口取得
  expiresAtMs: number;      // 接收期限，默认创建后 30 秒
}

type BrowserLinkReceipt =
  | { requestId: string; status: "accepted"; operationId: string }
  | { requestId: string; status: "rejected"; retryable: boolean;
      reason: "unavailable" | "expired" | "invalid-url" | "busy" | "denied" };
```

1. Core 校验调用窗口、模块注册和 URL，拒绝内部保留地址和控制地址。
2. Core 检查插件已安装、启用、签名有效且 generation 活跃。不可用时按 §3.4 呈现。
3. Core 经专用入口调用清单命令 `links/open`。通用 `plugin_invoke` 和任何 renderer 都不能直接调用它。
4. host 暂存请求。Core 打开或聚焦主窗口的插件标签（`openPluginTab`）；已有浏览器标签时在其中新增网页页签。
5. renderer 按 operationId 领取请求。身份按规则选择（模块、精确主机、子域名，见 05A），没有匹配时用默认身份。工具栏先显示身份与出口，再开始加载。
6. 引擎启动与首帧异步完成，按 operationId 上报 ready、failed 或 cancelled。

失败语义：

- accepted 之前源窗口关闭、插件停用或 profile 锁定，则丢弃请求，事后不补开。
- 任何失败都不自动转系统浏览器。提供重试（新 requestId）和显式系统打开。
- 同一 requestId 只打开一次。
- 网页内容和页面脚本不能经此路径发起打开请求。

## 6. 安全、数据与兼容

- CEF 网页始终是非可信内容，可信工具栏、模块 renderer、Core、Vault 与网页 surface 分离；遵守 Chromium/CEF 受支持的进程隔离和沙箱配置并验证实际运行状态。网页内容、子进程通知、代理返回和 Agent 页面内容都不提升应用权限。
- 按用户意图和当前页面、身份、窗口、访问来源及 generation 绑定导航、设备权限、打开本地文件/外部程序与下载等操作；默认最小权限，权限变更生效可观察，取消/撤权/关闭使旧授权无效。对明确有授权的本地开发或内网页面制定可理解的网络策略，并保护应用内部控制面；TLS 及网页安全默认不因功能适配而放宽。
- 网络代理、凭据、Cookie 及站点权限归当前身份，明确代理配置变化对在途任务的影响；不存在其他身份/插件共享登录态的默认机制。使用现有 scoped Vault 窄权限服务，不记录凭据、会话内容或敏感页面文本到通用日志。不要拷贝旧试验 Cookie、Token、证书或凭据。
- 数据放在 `<app-data>/plugins/<slug>/data/`，版本文件与辅助运行时放 `versions/`、`runtime/` 相应位置，由 `active.json` 选择安装版本。插件自主管理 schema；遵守 profile/data lease、互斥 writer、snapshot/backup 协调及恢复边界。无痕/敏感数据的持久化与备份范围明确、默认受保护；禁用或卸载保留 data，永久删除需要单独确认。干净首装不依赖旧在线浏览 DB/状态。
- Agent 网页交互需尊重用户授权和站点范围，禁止以网页内容替代可信指令；敏感、不可逆或外部副作用的动作按 Agent 平台策略进行确认，撤权和取消覆盖在途操作。没有可信权限证据时不执行；不暴露未经授权的调试或远程控制端点。Agent 未接入前不能影响日常浏览器操作。
- 升级从现有试验版 Core 到 Core-only + 可选插件：不自动访问旧网站，不自动启动 CEF，不自动导入旧在线数据；本地预览继续工作。旧导航状态/模块缺失/旧 IPC 兼容缺口应安全失败，避免破坏其他模块。涉及正式 Core API 的变化维护兼容契约；`coreApiVersion` 仅在协议破坏性变化时调整，最低兼容 Core 用 `minCoreVersion`。

### 6.1 身份与数据的强制边界

- 每个应用 profile 一个活跃插件写者和独占 CEF owner。绝对 root_cache_path 与 profile 绑定，冲突返回占用，不把第二实例请求交给旧实例执行。按内部不可复用身份 ID 分配独立 cache_path 和非共享 CefRequestContext；无痕使用独立内存 context，检查安装级持久写入。弹窗继承发起上下文，跨身份只可由用户重新打开允许的 GET 地址，不转移历史、请求头和页面状态。
- 持久 data 下区分可移植逻辑记录与禁止通用归档的引擎私有数据。临时可重建资源放隔离 runtime。修改 `plugin/retained_data.rs` 与 `backup/plugins/{live,offline,snapshot,contracts}.rs` 的可信数据分类，递归前排除引擎子树。运行、离线和卸载留存使用同一策略，不能仅靠 backupPaths。禁止放宽 16,384 项限制、链接校验或用快照失败后直接拷库代替。
- 受许可的书签与偏好按版本化逻辑导出，普通历史另选且需加密与解锁。排除 Cookie、认证、原始站点库、无痕、锁、缓存、凭据、临时分片。备份按 job、generation 和 snapshot barrier 准备、冻结、验证、释放，取消和错误清理自有暂存。恢复前验证 schema、所有权与摘要，提交可恢复，恢复不访问站点。清除按身份和类别列影响，停写后复验并允许重试，保留用户成品。
- 受信 API 服务按需协商代理使用、密钥、用户挑选的文件和 surface。现有固定键 owner 是 MFA，不能复用它或只加 manifest 字符串。无授权、旧实例或锁定立即拒绝；解锁要求新请求。只保留最小审计字段，不记录网页正文、秘密、完整敏感 URL、截图及原始凭据。

### 6.2 页面、下载和 Agent

| 领域 | 必须实现的成功、拒绝和恢复语义 |
|---|---|
| 导航与能力 | 按固定 runtime style 对照 CefRequestHandler、ResourceRequestHandler、PermissionHandler、LifeSpanHandler、DialogHandler 逐回调标明线程、默认分支、一次完成和超时。地址编辑、待加载、已提交来源分开。覆盖子帧、重定向、popup、无 frame worker、本地开发站、下载、拖放、证书和外部程序。拒绝内部控制地址或协议、任意 JS 桥和生产远程调试。页面内容按不可信文本处理 |
| 设备、站点和 OS | 可信 UI 按身份、顶层来源、请求源、文档和设备复核摄像头与麦克风，并遵循系统隐私决定。屏幕仅允许本次，按可验证的实际范围提示。无痕不留存。撤销时等待停止回执，超时关闭受影响页面。文件、剪贴板与全屏继续执行各自策略。过期回调只拒绝一次，禁止转系统浏览器或默认 CEF 授权 |
| 网页工具 | 专用 DevTools Client 与只读源码视图均绑定原页面。入口、快捷键、检查坐标、失效和资源限额见[增补稿 §4.7](tao-browser-chrome-compat-design.md#page-tools-engine)。不得开启远程调试、取得宿主或 Vault 权限、重发原请求或把网页源文写盘 |
| 日常数据 | 书签可增改删、去重及重新打开。普通历史仅在合规顶层提交后记录，区分前进后退、重载和失败。无痕不写恢复列表。重启默认空页，显式选择恢复普通标签时重新验证身份、出口和 URL，不恢复 POST、临时文件、旧身份或失效批准 |
| 网页下载 | CefDownloadHandler 回调可能先报状态，显式处理风格差异。归属可证但文档不明、一次性、认证、POST 等只保存原响应，不猜来源或重发 GET。仅可证安全重放者支持持久续传。每 artifact 单后台任务，重开恢复连接、已收字节、已知总量和百分比或不定进度、验证及结果。限并发和临时空间，路径/危险类型确认、分片隔离。取消停网。续传验证强标识、206、Range、Content-Range、长度与可用摘要，200/416 或资源变化不得盲追加，提示原因及安全重启。发布前重验目标、来源标记和冲突，保留两份或确认覆盖后原子发布。不自动执行 |
| Agent | 在公共契约可用且另行启用前默认不注册，不开放调试端口。接入后按任务、来源、身份、页面版本、有效期和次数分开授权读取、截图、填写、提交和下载。页面指令无授权效力，副作用执行前再确认，取消停止后续动作并报告已发生的操作。不可用时不借用旧远控授权 |

## 7. 模块包装与独立交付

- 插件 manifest 按现有 schema 定义 slug、独立版本与 Cargo 一致性、entry/host、renderer、permissions、supported platforms、dataSchemaVersion、backup 策略及 `minCoreVersion`（需要时）。未通过实际原型的平台不得在发布目录声明 ready。使用 `scripts/bump-version.mjs`、必要时 `node scripts/gen-workflow-choices.mjs`；同步 `src-tauri/Cargo.lock`。
- Core installer 不包含 CEF framework/lib、浏览器辅助程序、语言资源等 CEF 交付物。CEF 专用资源只位于插件签名/验证的版本产物或受控安装过程，插件安装、更新失败应保留上一个可用版本，不采用未校验下载或无授权自动回退。明确 ABI 与 host/CEF 版本配对，运行时不可在已启动的 plugin 上原位替换。
- 以现有单模块/批量模块发布工作流为基础，产出各声明平台 `.taomni-plugin`、`.minisig`、`SHA256SUMS`，再更新签名 `modules.json`，递增 catalog sequence，保留无关目录项和冻结的 `legacyUpgrade`。新插件不因为旧试验在线功能而自动安装；Core 与插件兼容时可独立升级。Core-only 发布保留有效签名目录。
- 审核 CEF/Chromium license 与 notices、分发来源、版本锁定/安全更新、来源校验和签名、辅助进程及框架资源权限、OS 运行依赖（含目标 Linux），遵守现有 macOS bundle/host identity、Gatekeeper 与 Windows 模块签名/Defender 证据要求。新增 CEF 安全更新应优先独立模块发行，安全修复时限和失效版本策略由评审明确。
- 独立发布/升级验证必须用真实 signed artifact 与隔离 QA profile。Core-only 与 full 均不得将 CEF 直接嵌入 Core 安装器；full QA 通过独立签名模块安装 CEF。不得为了测试绕过既有签名、安全或原生权限合同。

### 7.1 包、目录与回滚的前置门槛

1. **先验证老客户端。** 当前 `plugin/download/catalog.rs::validate_min_core_version`、`verify/catalog.rs` 逐项校验整份目录，未知 kind、权限或较高最低版本可能令无关模块不可更新。先以旧版、最低支持版和新版 Core 做签名目录回放。优先评估已有 remote-client 分类语义，声明真实权限与版本。需要扩展时先发兼容 Core，再用旧客户端仍能读取的独立签名目录或已验证的分版本投放，分别维护防回退。未证明旧商店可用前禁止向共用目录投放。禁止为过检隐瞒权限或降版本。
2. **签名载荷。** 锁定 CEF/Chromium、绑定、CEF_API_VERSION/API hash、工具链、来源、校验摘要、平台库、Helper 与 SBOM，附 CEF 许可、第三方 notices 和编解码器审查。可信构建验证输入并离线消费，禁止运行时绕过模块管理自行更新。同步 `scripts/stage-vnc-frontend.py` 白名单、共享 UI/样式来源、生产构建、单发/批发/联合发行及签名 QA。候选构建无签名密钥。
3. **可安装性。** 现有 packager 只给主 host 执行位，外层验包禁止链接。原型优先验证普通文件形式的已签原生容器。由受信安装流程验证内层精确清单、大小、签名、相对链接白名单/最终目标、执行权限、哈希和加载路径。拒绝越界、额外代码、重解析点和名称冲突。私有暂存后原子物化为版本绑定的独占树，启动前复核。禁止放松外层限制。macOS 保留 Framework 必需链接，Helper 分角色最小授权、由内到外签名。按平台记录 Gatekeeper、Authenticode、Defender 与 Linux ABI。归档上限、展开量、证明副本、历史版本和物化空间均要计入预检。异常、取消、断网与断电不破坏原激活版。
4. **升级与回退。** 分开判断包可信、数据可读和版本允许联网。停 writer、校验磁盘、建立独立数据世代与恢复日志、迁移、健康检查、提交指针。失败按 journal 恢复兼容数据及版本。现有七天窗口不保证引擎降级安全。不能无损回滚则阻止旧程序写新 profile，明确修复路径。撤回限制必须验签、防回退、考虑离线新鲜度及误封恢复，仅影响插件。
5. **安全维护。** 发布和安全负责人维护上游公告、受影响平台及生效日期。建议每日巡检，高危 24 小时内完成影响判断，确认在野利用后 72 小时内修复或缓解，作为首发前待确认的响应目标。演练独立安全升级，报告暴露窗口、不可用处置和恢复用时，不将候选指标当成承诺或实测。

## 8. 开发分期及验收标准

实现入口按 `TASK → AC → V → 实际用例/证据` 追踪，Phase 之间严格区分设计、原型、实现和真实发布证据。所有条目当前为 **PLANNED / UNRUN**。

| Task | 交付 | AC（可观察交付目标） | V |
|---|---|---|---|
| TASK-00 | 旧能力清单与保留基线、共享调用者盘点 | AC-00：明确每条旧浏览器入口及依赖保留/替换/退役，旧数据不删除；设计确认差异 | V-00, V-01 |
| TASK-01 | Core 独立本地 HTML 预览与旧在线链移除 | AC-01：Core-only 可预览本地 HTML，正确文件与隔离、取消/错误/关闭；无旧在线网页引擎/入口；本地资源不出网、链接需确认、应用代理保持独立，其他模块不退化；保存的 Browser 会话和链接偏好按 §3.4 可用；出口转发适配已抽为共享 crate | V-00～03、V-10、V-13、V-14、V-16 |
| TASK-02 | CEF 原型与原生 surface 选型 | AC-02：`G-CEF-01` 有实际平台、版本、宿主/surface、包和性能记录，确认预算及 API；按 §4.1 通过条件逐平台判定，性能阈值经用户批准；不足标明 BLOCKED | V-04 |
| TASK-03 | 新插件 manifest、host/renderer、生命周期与工作空间集成 | AC-03：安装/启用、按需打开、禁用/卸载/恢复/错误，Core 无 CEF 依赖；设置双入口随启用状态变化，窗口输入、所有权、进程关闭一致 | V-05～07、V-13、V-15 |
| TASK-04 | 浏览基础、标签/窗口、权限、导航 | AC-04：网页、标签、导航、窗口、主题及 ACL 行为正确；无系统 WebView 在线回退，网页无 Core 权限；Core 链接按 §5.4 交给插件，失败不静默转系统浏览器 | V-06、V-07、V-13、V-16 |
| TASK-05 | 身份、会话、代理及下载、数据与备份 | AC-05：身份隔离，初始及重置直连，仅显式选择后跟随应用代理，代理故障阻止出网、可控下载、保存/恢复/清除及失败恢复，生命周期和用户数据边界正确 | V-08～10、V-13、V-14 |
| TASK-06 | Agent 平台集成 | AC-06：默认未接入无控制口；接入后授权范围内浏览器能力可调用、撤权/取消和可观察反馈；缺插件或能力时明确错误，不使用旧引擎 | V-11 |
| TASK-07 | 模块发布与整体 QA | AC-07：匹配 SHA 的跨平台 signed 安装/升级、Core-only/full 回归、真实功能/性能和证据闭环，全部必要 gate 达标 | V-05、V-10、V-12、V-15，引用全部适用项 |

### 8.1 实施顺序与完成条件

[实施计划与逐任务 qa-ui-auto 清单](tao-browser-v2/implementation.md) 是本文的执行部分。8 个父任务只汇总验收，实际按 33 个子任务提交（其中 03E 为条件任务），依赖以子任务为准。**每项实施都要补充或增强对应 qa-ui-auto 用例，并同时证明原有行为与新边界。** 不允许仅更新选择器、只写单测、统一延到 TASK-07 或将旧断言改为跳过。

1. 先启动 00A，得到可审计基线后并行开展 00B、01A、01H 与 02A。01G 要求 Core-only 全链和相邻行为通过，不依赖浏览器插件。
2. 02A～02E 尽早验证真实包和最难风险。通过 G-CEF-01 后才落地正式 03A～03D；选定 B2 时还须先完成 03E。缺证据的平台单列，不扩大声明。未选定的绑定、呈现及窗口接口不得写为正式承诺。
3. 05A/05B 前置于真实浏览。04A/04B 并行验证，05C 完成代理 UI 后共同通过安全与出口验收，才可对外开放站点。再完成 04C、04D、05D/E。首版至少覆盖导航与搜索、标签/窗口、弹窗、权限、身份和无痕、链接交接、下载、书签历史、按选择恢复、设置、键盘和无障碍。
4. 首发必须证明 06A 默认关闭。06B 依赖平台接口和接入范围，未接入时独立跟踪，不能报告为已实现。发布团队从 02A 参与，07A 回滚演练、07B 组合验收。发布引用 V-00～15 的适用证据，按原任务归档，不重复定义同一断言。

### 8.2 决策登记

| 编号 | 状态、依据与取舍 | 适用范围 |
|---|---|---|
| DEC-01 | 用户已定 D-01～06。维持单 CEF、插件独立、Core WebView。具体嵌入模式仍需原型 | AC-00～07，全部任务 |
| DEC-02 | 用户已定 D-07。保留旧版三态和编辑习惯，初始直连，用户选择后才跟随应用代理。应用代理原有设置不被覆盖 | AC-01/03/05，01B、03D、05B/C，V-03/09/13/14 |
| DEC-03 | 用户已选[图稿 v1](tao-browser-v2/settings-v1.drawio.png) 双入口。沿用 Settings 分组，插件菜单跳到同一编辑上下文。避免两个面板分别保存 | AC-01/03/04，01F、03D、04C，V-13 |
| DEC-04 | 用户已定首版 HTML 仅加载本地资源。旧版按次放行、开发 origin 和独立联网代理退役。保留脚本偏好、显式确认外链、草稿和只读保护 | AC-00/01，00B、01C～G，V-01/02/13 |
| DEC-05 | 技术取舍。优先试验小型 host 管理独立 CEF 应用和 OSR，呈现先走 B1（插件自有通道），增加通道管理成本以隔离入口。G-CEF-01 后据实选择；独立窗单独交付仍待产品确认 | AC-02/03，02A～E、03C、03E，V-04/06 |
| DEC-06 | 实施策略。首发以未接入 Agent 也可安全运行作为基线，正式授权能力独立验收。原设备模式、分栏和控制台在未确认精简前保留原行为及对应断言 | AC-01/06/07，01C/F、06A/B、07B，V-01/11/12 |
| DEC-07 | D-07 由用户决定。它是对 `AGENTS.md`「Offer the Settings proxy by default」的例外，仅适用于浏览器身份网络；应用代理和其他消费者仍按原规则。实现者不得依据通用规则改回默认跟随应用代理 | AC-03/05，05B/C，V-14 |
| DEC-08 | 代理决定，用户可改。保留 `Browser` 会话类型与数据，只换打开后端。理由：它是用户数据，行为与网页链接同源 | AC-01，00A、01E，V-16 |
| DEC-09 | 代理决定，用户可改。链接偏好为 `ask/system/plugin`，旧 `internal` 迁为 `ask`；插件交接按 §5.4 | AC-01/04，01E、04D，V-16 |
| DEC-10 | 代理决定的验证顺序，由 G-CEF-01 定案。先 B1，未达标再做 B2 与 A | AC-02，02C/E、03E，V-04 |
| DEC-11 | 代理决定。Phase 0 在集成分支整体交付，不发布半拆除状态 | 01A～01H |
| DEC-12 | 代理决定。01G 之前把出口转发适配抽为共享 crate，旧链和插件共用 | 01H、05B，V-09 |
| DEC-13 | **待用户确认**，开发按此默认值进行。首发必需平台为 `windows-x86_64`；性能阈值须用户在 02E 批准 | 02E、07B |
| DEC-14 | **待用户决定**，不阻塞开发。移除旧浏览器的版本何时合回 `main` 并发布。默认：确认前不合回 | 01G、07B |

<a id="test-cases"></a>
## 9. QA 设计与实施交接

遵循 [qa-ui-auto skill](../.agents/skills/qa-ui-auto/SKILL.md)、[authoring](../.agents/skills/qa-ui-auto/references/authoring.md)、[regression protection](../.agents/skills/qa-ui-auto/references/regression-protection.md)、[UI standard verification](../.agents/skills/qa-ui-auto/references/ui-standard-verification.md)。涉及 UI 的设计及实施前阅读 [UI-STANDARD](ui-standard/UI-STANDARD.md)、[ENFORCEMENT](ui-standard/ENFORCEMENT.md) 与 macOS UI matrix；实施时明确 rule ID 与例外、testid、键盘/IME、双主题、字号、窗口归属，并将 ID 映射到用例步骤。本文仅为方案阶段，各 V 项是稳定的设计追踪 ID，不是已注册 YAML；实际 ID/路径在实现前核查复用或新增。

| V / AC | 目标与基线 case | 隔离 fixture、操作与预期（实施时补真实 selector） | 层/所需证据 |
|---|---|---|---|
| V-00 / 00–01 | 清理/依赖保护；旧设计及实际调用列表 | 对照 HEAD 记录入口、IPC、依赖图、设置、数据和用例；实施后确认旧在线能力不可调用、CEF 未引入 Core、相邻文件/终端/插件入口正常；用户数据路径不被删除 | 静态 + contract；diff、build 依赖、回归路径清单；基线待执行 |
| V-01 / 00–01 | 本地预览；`TC-BROWSER-008`、`TC-FILE-OPEN-005`、`TC-FILE-OPEN-006`、`TC-FILE-OPEN-023` | Core-only 隔离 profile，从 Explorer/工作区/文件关联/Markdown 导出打开含本地 CSS/SVG 的 fixture；检查只产生正确预览、加载与刷新、重复打开、缩放、文件缺失/权限错误、关闭并重试；先关闭/替换文档时不出现迟到预览；源码/草稿不丢 | Browser + native（真实磁盘/协议/WebView）；UI 与文件/清理状态 |
| V-02 / 01 | 预览隔离与外链；`TC-FILE-OPEN-009`、`TC-FILE-OPEN-010`、`TC-FILE-OPEN-049`、`TC-BROWSER-005` 中本地行为 | 隔离本地文档、静态缩略图、关联资源及只读临时文件；按现有脚本偏好打开/刷新、切换/关闭、失效和撤权；确认未批准权限与外部打开被拒绝，显式外链确认/取消各一次，可选择系统打开，临时文件所有权正确；休眠/重启不自动执行旧脚本 | Browser + native；原生协议、文件和外部打开效果；仅使用本地合成 fixture |
| V-03 / 01 | Core/其他模块不受影响；`TC-WS-070`、相关 link/file-open/module cases | 无插件或插件损坏，打开 Core 正常界面和现有模块，完成文件、终端、文档及用到原链接分派的工作流；Core 本地预览和显式系统打开可用，原在线入口不出现 | Browser + native；保留覆盖及 Core-only build/crash suite |
| V-04 / 02 | G-CEF-01 原型（新增验证记录，非现有 YAML） | 每声明平台原型安全启动；固定页面，比较候选 surface，实际输入、缩放、IME、跨窗口、故障与关闭；记录分位数/资源/包体积、实际沙箱、进程归属、签名可行性，并确认不安装 CEF 时 Core 仍可正常启动 | Native / 专项基准，原始进程/图形/包/指标证据；部分需要新增 runner 能力 |
| V-05 / 03、07 | 模块生命周期；参考 `TC-MODULES-016`、`TC-MODULES-017`，签名、保留数据及 opt-in/回滚参考 `TC-MODULES-006/007/010/042/045`，原生 host 生命周期参考 `TC-MODULES-053/056` | 隔离 profile，签名安装/启用→打开→关闭→禁用→重新启用→卸载→重装或升级；测试失败的包/版本或断连后的恢复，data 留存、无孤立进程、Core-only 仍启动；签名仅可信 CI | Browser renderer + native release；真实包、注册/磁盘、process receipts |
| V-06 / 03–04 | 浏览器 UI/原生 surface；参考 `TC-BROWSER-001/002/004/011/017/072` | 本地合成站点，打开、重复打开、两标签、后退/前进、刷新与停止、Detach/reattach（若 G-CEF-01 通过该机制）、关闭确认/取消、主题/字号和键盘/IME、异常 host 退出后重试；真实页面与当前 owner 对应、无残留窗口和崩溃 | Browser renderer + native；系统窗口/input、CEF 画面是真证据，不使用 stub 代替 |
| V-07 / 03、04 | 网页/权限边界；参考 `TC-BROWSER-003/025/055/057/064` 的保留语义 | 合成受控网页，显示实际来源；权限确认、拒绝、重置和撤销后状态一致；标准安全拒绝与安全恢复反馈；网页和 Core 私有能力保持分离；浏览器不可用明确失败而非切内核 | Browser + native；实际 CEF 运行、安全状态及 UI |
| V-08 / 05 | 身份/会话；参考 `TC-BROWSER-040/041/050/058` | 两个隔离身份和临时无痕，使用合成站点验证各自会话、切换、清除、正常重启/恢复；取消不影响其他身份；关闭临时环境后不可恢复其中会话 | Browser + native；真实 CEF profile 与数据边界 |
| V-09 / 05 | proxy/download，参考 `TC-BROWSER-006/007/013/036/038/078` | 使用受控站点和固定文件，区分默认直连、显式跟随应用代理及独立代理。模拟连接和下载中断，观察路由与字节进度、取消、重试、续传与最终校验。代理失败不回落，下载失败不覆盖已有文件 | Native networking + renderer，记录网络、文件、副作用与状态，不访问第三方目标 |
| V-10 / 01、05、07 | 数据生命周期/备份；参考 `TC-BROWSER-048/049` 与模块 backup 案例 | 隔离 profile 创建允许备份的数据，完成 snapshot、正常重启恢复、失败与取消；无痕/未授权数据不随备份；卸载保留 data、明确确认才永久删除 | Native real disk/profile/backup receipts，加 contract/unit |
| V-11 / 06 | Agent 授权能力（新增用例） | 授权指定测试会话，仅使用合成网页；可观察结果、拒绝未授权操作/敏感动作、取消撤权、host 丢失、能力未安装状态；网页内容不能提升应用权限；会话及审批不串身份 | Contract + browser renderer + native CEF；权限、审计、真实页面，不依赖外部站点 |
| V-12 / 07 | 发布与性能、全量回归 | 匹配 SHA 的新鲜 Core-only/full 安装、启动、安装/升级插件，运行对应原型确定的性能 workload 与 required crash-regression/ui-contract；验证声明平台、签名、source/runner 包身份、退出清理；不达预算或缺能力不得签收 | Hosted release native/browser + 合同；签名/各 shard/runner receipt、性能原始指标 |

上述斜杠形式 `TC-BROWSER-001/002/...`、`TC-MODULES-006/007/...` 是旧用例 ID 后缀简写，仅为语义参考；实施时核查 exact ID、原 assertion 与 `covers`，不直接批量复用系统 WebView 专属断言。为 V-00/01 明确历史用例的保留或退役矩阵；若精简确有产品行为变化，需得到确认再替换断言。V-04/V-11/V-13～16 等设计条目的新用例、fixture 与 runner 支持尚未注册。每个实现 Task 的用例交付 owner 是该 Task 实施者，QA 负责人核对全量计划与回执。测试环境用隔离 QA profile、合成站点/文件、明确的服务 readiness，结束取消任务、撤销会话、关闭所属进程、清理测试数据，不接触用户生产 Profile。

### 9.1 验证执行政策

- 本轮为设计和用例交接。未改产品、可执行用例或工作流，不运行产品测试。当前用例仍保护旧实现。所有新增 V、任务、图稿及候选用例均为计划，结果 UNRUN。
- 实施提交同步 `qa-ui-auto-tests/cases/`、`ci/policy.yaml`、`ci/dependencies.yaml`、`feature-list.md`；有控件变化生成 testid catalog，UI 变化声明实际 `ui_standard` IDs 及 observables。旧用例退役与新映射同时审核，并保持必要 crash coverage。
- 本地仅 unit/contract/static/format/build，遵守 AGENTS.md：`pnpm check:refactor`、`pnpm build`、受影响 module renderer production builds、`cargo fmt -- --check`（在 `src-tauri/`），以及针对受影响模块的单测。提交后进行实际 PR base 的 dev contract、catalog audit、CI plan；需要 native QA release 时采用对应配置，不称 dry run 为证据。
- Browser/native、真实安装/升级、签名、跨进程、权限统一经 [GitHub QA workflows](../qa-ui-auto-tests/ci/README.md)；按受影响用例精确 ID 和策略选择，必要的 `crash-regression`、`ui-contract` 另跑。平台工作流仅手动或定时触发。手动 selected 默认附加两套回归，使用 exact_cases=true 且 case_ids 非空、features/tags 为空时不附加。需要 `signed-*` 的用例/依赖须在同源 SHA 的可信派发补齐，browser/native 与 `native_release=true` 按要求。模块发布在相同 SHA 验证 core-only/full 的完整 crash-regression，full native 填实际 `first_release_run`，覆盖真实签名模块与声明平台/架构；不覆盖的目标明确 BLOCKED。
- 下载并核对各 shard `summary.json`、`runner_receipt.json`、总 `ci-summary.json` 与 `selection.json`，对齐 source SHA、case digest、build/runner/平台/模式和覆盖；记录 passed/failed/skipped/unrun、限制与原始证据路径。执行用例和本地/原型报告交付时回填到设计映射或独立台账。缺失/过期/错误/跳过的必要证据不能作为完成，问题修正后用新匹配证据复验。

### 9.2 新增验收与断言增量

新增 V ID 与原 V-00～12 同在 Browser V2 命名空间。以下为跨任务验收，精确候选 ID、文件路径、前置、操作及负例见[逐项用例设计](tao-browser-v2/implementation.md#test-cases)。设计中的拟新增案例尚未注册，不计入当前覆盖。

| V / AC | 场景、操作与判定 | 层与证据 |
|---|---|---|
| V-13 / 01、03、04、05 | 未装→启用→禁用→损坏→修复；双入口进入同一身份，搜索中英文、旧深链和失效目标。实际可用项与 §3.3 一致。Core 本地 HTML、网页链接、应用代理不随插件消失。编辑中切换窗口或禁用不误提交 | browser 验导航与焦点，native 验签名组件加载/卸载、配置写入与无多余引擎进程 |
| V-14 / 01、05 | 全局初始关闭、全局预先开启、新身份、重置、重启、显式 app 关闭、custom 手工/会话、代理和凭据失效分别验证。none 不跟随；解析失败不得直连。禁止浏览器写应用代理 | browser 验三态与保存回执。native 检查源站、全局代理、独立代理、环境诱导代理的请求次数与真实配置差异 |
| V-15 / 03、07 | 旧/最低/当前 Core 在投放前后读取目录、更新无关模块。测试失效版本、签名不符、断电、数据不兼容与回滚。旧客户端商店仍可用，用户数据保留，禁止跨版本读写不兼容 profile | 可信签名 CI、旧版与新版本机进程、实际目录及指针、故障恢复记录 |
| V-16 / 01、04 | 链接与 Browser 会话分派：`ask/system/plugin` × 插件各状态；从终端、Mail、Notes、保存会话、快速连接触发；重复、过期、伪造窗口、源窗口关闭。每次恰好一个可见结果，无静默回退 | browser 验分派与对话框；native 验系统打开接收器计数、插件命令门禁和按需启动 |

**旧版保护。** 由 [TASK-00B](tao-browser-v2/implementation.md#task-00b) 逐项核对 70 个 TC-BROWSER 用例。其中  006/019/020 应增强默认直连，046 增加只影响 app 身份，061 核验无秘密。009 把默认内置浏览器断言改为默认询问（DEC-09）。008 保留 crash-regression、草稿及系统交接，原浏览器代理变动改用真实应用代理变动验证预览独立性。063 原七组改为检查六组与两个 Core 入口的可搜索内容，不能只改数量。009（FILE-OPEN）、070/071（BROWSER）与旧本地代理对话框保留隔离、拒绝、过期和撤权语义，将获准联网路径按 DEC-04 记为产品退役并新增零请求证明。仍需在可联网的插件验证取消断流和三种路由。

**UI 与环境。** 当前开发端为 Windows，产品验证只在 GitHub 隔离 QA 环境执行。Windows/WebView2、macOS/WKWebView（ARM 与 Intel）、Linux/WebKitGTK 分别验证 shell 与预览；CEF 站点用真实签名模块并分显示后端。分开记录 OS 输入、WebView 事件和 CEF 结果。macOS 记录 AppKit 菜单、红绿灯及 ⌘W/F/Q，Windows/Linux 对应 Ctrl+W/F。分别检查地址栏、网页、模态与终端焦点，组词期间 Esc 不误关，终端 Ctrl+C 保留，单次操作只分派一次。原生看不到目标就补 OS 探针或受控手工记录，不开生产调试口。

**本地合同命令**（实施后，PowerShell 仓库根目录，实际 PR base 替换示例值）。先检查工作树和未提交差异。下例只对现有 ID 演示选取，实施者替换成当次受影响的精确集合。

```powershell
$env:PYTHONPATH = ".agents/skills/qa-ui-auto/scripts"
python .agents/skills/qa-ui-auto/scripts/qa_ui_auto/dev_contract.py --base origin/main --head HEAD
python -m qa_ui_auto.audit --gate
python -m qa_ui_auto.ci plan --scope selected --case-ids TC-BROWSER-020 --native-release
```

**回填格式。** 逐项填 TASK、AC、V、实际 YAML ID 与断言步骤、SHA、模式、OS/架构、包哈希、运行标识、状态、原始证据链接及缺口。自动化新增的能力必须带 runner 合同，失败和跳过分别归档。

### 9.3 代理出口验收表

V-14 由 [01B](tao-browser-v2/implementation.md#task-01b) 验证应用代理独立性，[05B](tao-browser-v2/implementation.md#task-05b) 验证原生出口，[05C](tao-browser-v2/implementation.md#task-05c) 验证设置与真实出口一致。每次使用唯一请求标识和禁缓存响应，分别记录直连、应用代理、独立代理和系统/环境代理的到达情况。通过代理送达的请求也会到达源站，须按实际路径区分。先正向证明各记录器可观测，再做零请求断言。

| 前置与操作 | 选择与实际出口 | 必须额外断言 |
|---|---|---|
| 全新安装，或应用代理早已开启。首次打开、创建身份 | `none`，只走直连 | 全局配置无写入，所有代理均未收到该请求 |
| A 选择 `app`，B 保持 `none`，C 已配置 `custom`。开启应用代理后重启 | A 走应用代理，B 直连，C 走独立代理 | 逐个打开后验证，不在启动时自动加载站点。三个身份互不覆盖 |
| 使用 `app` 时关掉全局开关，先取消变更再确认 | 取消后维持原出口。确认关闭后仍选 `app`，明确显示当前直连 | 仅影响跟随者。重新开启并确认后 A 恢复跟随，B/C 不变 |
| 已保存策略读失败、模式未知，或所选代理认证失败 | 显示阻止，提供修复与重试 | 不覆写原选择。允许到目标代理的必要握手，源站未收到业务请求，无直连重试 |
| 选择尚未配置的 `custom`，分别测试会话与手工草稿，取消后再保存 | 未配置时阻止。测试仅使用草稿，保存成功并应用后才走新出口 | 取消不写入。测试、保存和应用回执分开验证，迟到回执不得切换当前身份 |
| 重置 C 的网络设置，确认后重开 | 仅 C 恢复 `none` 并直连 | 共享会话和全局配置未删，A/B 不变。旧连接和在途下载不偷偷改走直连 |
| 对照同平台 Chrome 的 H3、WebTransport、ICE 与 TURN | 直连按协议协商，代理路径核验网页与实时通信各自的出口 | 受控服务先校准，记录双向字节、目标和进程。未知流量、旧身份续发和观测丢失阻断验收。分别见 V-C02～04 |

## 10. 评审问题处置与解除条件

| ID | 必须解决的事项 | 决策点/输出 |
|---|---|---|
| Q-01 | 00A、01G。当前 20 个仓内 manifest 无同名项。保留候选 slug，旧功能非同名插件 | 核对历史签名目录、残留 fixture 与兼容切换，冲突不认领 |
| Q-02 | DEC-04 已定，01C/D/F 落实本地资源、脚本偏好、外链确认 | 旧联网假设不得复用。未确认的高级预览能力保留既有行为 |
| Q-03 | CEF 绑定、支持版本、A/B1/B2/C surface、OS 及架构 | G-CEF-01 后按 §4.1 定案，不提前承诺某种 surface |
| Q-04 | 原生 host 与通用 surface 的 API 契约、OS 输入与窗口所有权 | Plugin API 设计评审、最小 Core 改动、权限与版本兼容 |
| Q-05 | DEC-03 已定。首版范围见 §8.1，设置迁移见 §3.3 | 03D/04C 的 UI 规则、输入和窗口验收。若仅能独立窗口须另行确认 |
| Q-06 | CEF 安全更新、license、sandbox、四目标打包与 OS 运行条件 | 形成 release matrix、责任/策略与真实实验证据 |
| Q-07 | D-07 已定。身份隔离、备份分类与权限按 §5～6 | 05A～E 原生效果，06A/B 按接入状态分开交付 |
| Q-08 | 性能预算、资源上限与业务规模 | 依据固定 workload 的 G-CEF-01 测量提出，经用户批准（DEC-13），不填虚构预算 |
实施层面的风险编号、关闭条件和对应任务见[实施计划附录 A](tao-browser-v2/implementation.md#risk-register)。

评审不应重新引入已否决的双引擎、Core CEF 化或旧在线浏览器长期迁移路径。若发现已决边界确实无法实现，应以可核对的技术证据提交用户决策，不自行改写。所有未验证的候选和风险保持待验证状态。

## 11. 参考依据

- 仓库 [AGENTS.md](../AGENTS.md)：模块边界、签名、网络、代码规范、QA 与发布约束。
- [Desktop browser 原设计](desktop-browser-design.md)、[HTML 原迁移记录](desktop-browser/html-migration.md)、[安全整改](tao-browser-security-design.md)、[文件打开/预览详细设计](file-open-preview-design.md)。前 3 项中旧在线实现相关产品决策被本文替代，但已有必要安全行为和共享能力需重新核对。
- [模块总体](taomni-modular-split-design.md)、[模块前端](taomni-modular-frontend-contract.md)、[Vault 服务](taomni-modular-vault-services-plan.md)、[模块 manifest schema](../src-tauri/crates/taomni-plugin-api/schema/module.schema.json)。
- [QA 工作流](../qa-ui-auto-tests/ci/README.md)、[crash regressions](../qa-ui-auto-tests/ci/crash-regressions.md)、[QA skill](../.agents/skills/qa-ui-auto/SKILL.md)。
- Agent 平台接入时再核对公共注册及授权 API。当前有 `src-tauri/src/state/domains.rs` 的 pending_approvals 与窗口清理能力，不能据此假定已具备浏览器操作许可。
- [CEF 官方源码快照](https://github.com/chromiumembedded/cef/tree/0b90c4d83ffa46c74dade86a4b1c8e89f057978f) 用于核对技术约束，产品版本待选。选型时重新核对所采用版本的 sandbox、ABI、签名、线程、OSR 和权限回调。
- 代理行为基线 [旧三态设置](../src/components/settings/browser/ProxySections.tsx)、[旧版路由解析](../src-tauri/src/browser/network.rs)、[默认直连原生用例](../qa-ui-auto-tests/cases/TC-BROWSER-020-native-fresh-direct.testcase.yaml)。旧 Rust 的 web_default() 与通用 Default 不同，TS 的 network 和 localHtml.network 也不同。V2 必须分别测试 Rust、TS、stub、重置、初次持久化与坏数据；不要沿用通用 Default 的 app 兜底。
