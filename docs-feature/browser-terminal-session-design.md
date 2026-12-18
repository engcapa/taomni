# 浏览器、终端链接和会话创建的桌面交互设计

**状态　可开始实施 · 产品尚未改动 · 2026-12-18**

基线为 `main` 的 `82e4ea6bcc3a53dda05a6f0dbf62b6973132c7e5`（0.6.7），调研时工作区干净。需求来自用户对 Windows 桌面版的反馈及后续交接指令。适用 Windows、macOS、Linux 的 Tauri 2 桌面端。browser 模式用于核对渲染器，独立站点视图、系统输入、窗口与网络须在 native 模式核验。

- [测试用例、夹具、基线和执行清单](browser-terminal-session/test-cases.md#test-cases) · [7 份待接入的 YAML 草稿](browser-terminal-session/cases/)
- [界面图 v1，可直接用 draw.io 编辑 PNG](browser-terminal-session/desktop-v1.drawio.png) · [既有浏览器契约](desktop-browser-design.md) · [UI 规范](ui-standard/UI-STANDARD.md) · [执行规则](ui-standard/ENFORCEMENT.md)
- 接手顺序：先读下表中各自负责的行，再看对应方案和第 6 节的任务依赖。Windows 新窗口能力需先以受控页面验证。其他任务不等待该验证。

## 1. 交付范围和验收

| 验收 | 用户可观察的结果 | 实施 | 用例 |
|---|---|---|---|
| AC-01 | 从侧栏能分辨浏览器、语言、会话。工具入口和菜单使用同一浏览器图标，点击仍打开或聚焦原浏览器组。 | TASK-01 | V-01 |
| AC-02 | 用户点击普通 HTTP(S) 新窗口链接后，来源所在组只增加一个活动标签。原页、历史和登录态可用。同页跳转不新增标签。危险或无法安全转交的请求不发送，有可理解的反馈。 | TASK-02、TASK-03 | V-02、V-04 |
| AC-03 | 新配置普通网页默认直连，可独立配置或选择跟随应用。路由保存、重启、取消、恢复默认和错误重试一致，保留既有有效选择及本地 HTML 隔离。 | TASK-04 | V-03、V-05 |
| AC-04 | 在可视区发现文件、目录和网址，名称与位置分行，能搜索、筛选、复制、打开、定位、从原行重试。键盘可完整操作。 | TASK-05、TASK-06 | V-06、V-07、V-08、V-09 |
| AC-05 | Windows 等价路径合并，空格、UNC、软换行、标点和源码行列不丢失。打开实际命中的对象，远端不访问本机。 | TASK-05、TASK-06 | V-06、V-07、V-08 |
| AC-06 | 终端原有两个 Explorer 右键项全部保持原样，包括文案、翻译、顺序、分隔、出现条件、快捷操作和复用语义。 | TASK-06 只做回归 | V-09 |
| AC-07 | 新会话支持仅创建和创建并打开。保存及发起打开各至多一次，编辑、模板、校验、凭据及原有保存快捷键行为保留。 | TASK-07、TASK-08 | V-10、V-12 |
| AC-08 | 支持分离的会话可创建并在独立窗口打开。只影响本次，认证、并回、重试后不串会话、不重复连接。 | TASK-07、TASK-08 | V-11、V-12 |
| AC-09 | 两种主题、中英文、字号端点及小窗口下无操作丢失。焦点、输入法、辅助名称、忙碌、错误和窗口归属正确。 | TASK-01～09 | V-13 贯穿上表 |

### 决策记录

用户授权沿用上轮方案并由设计者决定细节。下表中的编号同时指向上表对应的任务和用例。

| 决策 | 状态和依据 | 取舍 |
|---|---|---|
| DEC-01 · AC-06 | 用户明确指定 | 撤回上一轮菜单改名建议。首次打开两个结果相同，有同目录标签时才有区别。弹窗内新操作不改终端菜单。 |
| DEC-02 · AC-01、04、07、09 | 授权代决，界面图 v1 | 会话已用 PanelsTopLeft，浏览器选 AppWindow。弹窗使用可搜索单选列表，常用动作直达，次要动作放更多菜单。创建区三个动作均可见，保留低副作用的仅创建为主按钮。图稿为设计示意，未经单独用户评审。 |
| DEC-03 · AC-02 | 授权代决，沿用 Core 拥有标签和站点隔离的约束 | 将新窗口链接交给来源组的新标签。普通链接要求一次点击完成。能证明是用户触发且可独立导航的脚本 GET 才可转交。拒绝未知方法、POST、依赖 opener 和无手势弹窗。 |
| DEC-04 · AC-03 | 用户指定默认不跟随，授权代决采用直连 | 沿用 `none/app/custom`。旧值缺少“是否用户主动选择”标记，保留全部有效旧行，避免升级后意外绕过企业代理。 |
| DEC-05 · AC-05 | 设计者依据现有文件路由决定 | 分离显示文本、身份键、打开参数。保留不同源码位置。对歧义路径保留可核对的候选，不依靠盲目拼接或访问网络猜测。 |
| DEC-06 · AC-07、08 | 授权代决，依据现有连接队列和启动偏好 | 本次打开位置覆盖长期偏好一次。保存失败留在表单，已保存后连接失败只重试连接。保持既有协议适用范围。 |

![桌面交互图 v1，左侧为可视区路径列表，右侧为浏览器入口与代理，下方为会话创建页脚](browser-terminal-session/desktop-v1.drawio.png)

图中 1200 × 880 是并列展示的画板，左侧弹窗约 736 × 548，右侧单独表示设置分区，底部只截取会话页脚。三处独立出现。AppWindow 字样和右侧说明用于标注设计。产品使用语言包和主题令牌，图中数值及颜色不作为 CSS 常量。

## 2. 浏览器

### 2.1 入口图标

`src/components/sidebar/PrimaryNavigationRail.tsx` 的 `side-tab-browser` 与 `window/LanguageSwitcher.tsx` 的 rail 变体均用 Globe。切换为 lucide-react 的 `AppWindow`，同时统一 `sidebar/ToolsPanel.tsx` 的 `sidebar-tool-browser`、`tabbar/ControlBar.tsx` 的 `context-menu-item-browser`、`settings/BrowserSettingsPanel.tsx` 标题和 `session/SessionProtocolIcon.tsx`、`session/editor/sessionPolicy.tsx` 的 Browser 协议图标。保留各宿主尺寸、图文间距、选中样式、tooltip、快捷键、testid、点击路由及自定义会话图标。

保留语言 Globe/Languages、会话 PanelsTopLeft、地址栏的站点或风险标识、网页 favicon 及缺省占位、链接设置和网络搜索图标。不得全局替换 Globe。macOS AppKit 菜单保持系统文案和动作。

### 2.2 Windows 新窗口链接

**已证实的路径。** `src-tauri/src/browser/platform/windows/handlers.rs` 处理 NewWindowRequested 并调用 SetHandled(true)。`windows/admission.rs::classify_popup` 无法从此事件得到方法，对手势请求传空方法和 Other。`platform/decide.rs::classify_new_window` 先报 unknown-method，即使只填 GET，Other 仍会触发脚本弹窗拦截。`session_driver.rs` 把未知方法映射为 new-window-post。现有提示有可能把普通链接说成表单。反馈中“完全无提示”仍需实测，检查 `BrowserNoticeStack` 是否被原生子视图遮挡。Linux 的 `linux/view/admission.rs` 与 macOS 的 `macos/delegates.rs` 有导航类别和方法，保留原分支。

**先验证再接入。** WebView2 新窗口事件自身不足以证明请求类型。TASK-02 在受控站点上验证以下候选链路，记录 WebView2 版本、事件次序、原生请求标识与源端计数。能力结论尚未实测。只有通过 V-02、V-04 的正反例后才能启用。

1. 在原生视图的 UI 线程取得请求对象和 deferral，冻结 driver、来源 tab、文档代次、所属窗口、路由版本、原始 URI 与用户手势。先按现有策略拒绝网络未就绪、内部协议、保留地址、无手势和无效目标。非网页协议继续走现有外部协议提示。禁止让引擎产生自由窗口。
2. 优先验证 WebView2 原生可观测的导航原因（如 DevTools Protocol 的 `Page.frameRequestedNavigation` 的 reason/disposition）能否**唯一**关联本次新窗口点击。该事件可能缺失，`Page.windowOpen`、同 URL、时间相近、IsUserInitiated 单独都不构成证据。只在能绑定同一文档和请求且证明普通 anchor GET 时采纳。不得开启远程调试端口、注入页面脚本、读取表单正文或新增站点到 Tauri 的桥。
3. 若直接事件不够，验证同 Environment、同 profile 的未导航临时 WebView2 控制器。先装拒绝所有出站资源、下载、权限、子窗口的处理器，再通过 deferral 指定 NewWindow。仅在已有路由下，用首个顶层 Document 的 WebResourceRequested 在出站前取得真实方法并就地返回空拒绝响应。不得放行探测流量；任务必须验证缓存、service worker、重定向、回调失败及 opener 隔离。不能在导航前保证隔离和阻断就禁用这一路径。已取消的原请求与临时视图都不进入历史、最近关闭或恢复表。
4. 已证实的标准链接使用现有 Link 分类。有原生证据表明为用户触发、独立且无 opener 依赖的 GET（如可验证的 noopener 脚本请求）可增加窄类型，由共享分类器显式接收。仅看到方法不能把 Other 改成 Link。空白页后写入、具名窗口复用、自动脚本、POST、未知或矛盾证据保持拦截。现有严格单测继续保留。
5. 每次请求使用唯一标识，决议只消费一次。临时控制器在 UI 线程释放，deferral 每条出口仅 Complete 一次。关闭、来源导航、窗口迁移、代理切换、创建失败或超时令待决结果失效，撤销监听与定时器。禁止阻塞 WebView2 回调等待另一个回调。Core 消费前再次校验来源存活和所属组，不能回落到当前活动窗口。
6. 成功复用 `DriverEvent::NewWindowRequest` → `session_driver.rs` → 来源组 `TabState::web` → `load_tab_view`，只发一次真实 GET。保留 query/hash、站点 profile 和当前浏览器路由。来源页不跳转。检查创建或加载失败返回值，展示可重试错误。原生 webview 始终不得持有 Tauri 权限。

**失败与退出标准。** 拒绝走 NewWindowBlocked。将未知方法与真实表单分开提示，例如“无法确认此链接的打开方式。可在系统浏览器中打开来源页后重试”。沿用 `src/components/browser/BrowserNotice.tsx` 的来源页动作，显式带原 tabId，来源已关闭则禁用。不要把 POST 地址当 GET 打开，不自动调用系统浏览器。普通链接仍被阻止时 AC-02 **未达标**，提交探测结果和缺少的证据给后续适配，不能把显示提示当修复成功。三端对不安全弹窗保持原保护。

### 2.3 默认直连与保留用户配置

入口为设置 → 浏览器 → 网络代理。复用 `src/components/settings/browser/ProxySections.tsx` 的 NetworkProxySection、ProxyEditorModal 和 AppProxyPanel。按直连（默认）、跟随应用代理、使用浏览器专属代理排列，模式即时生效，专属编辑器明确保存或取消。保留测试连接、凭据引用、失败原因和重试。网络分区说明指出真实作用范围，跟随项显示应用配置状态。专属值在切换时保留，全局恢复默认仍按原确认流程处理。

| 层 | 实施要点 |
|---|---|
| Rust 初始值 | 在 `src-tauri/src/browser/model/state.rs` 增加普通网页网络默认构造器，例如 `BrowserNetworkPreferences::web_default()`，用 `mode = "none"`，保留其余字段。只让 `BrowserPreferences::default().network` 使用它。共享 Default 继续服务本地 HTML 和旧损坏数据的既有保守处理。 |
| SQLite | `browser/store.rs::init_tables` 同步改新表的 network 列默认 JSON，并在 INSERT OR IGNORE 时显式传 network。旧表的列 DEFAULT 不会随 CREATE IF NOT EXISTS 更新。无行时即使旧表仍能得到 none，有行一律不覆盖，包括 revision=0。保持 `preferences.rs` 的无行读取、版本冲突、损坏字段与未来 schema 保护，不能把读失败作为新建配置。 |
| 渲染器 | `src/lib/ipc/browser.ts::defaultBrowserPreferences` 只改顶层 network.mode。`settings/browser/defaults.ts` 和 `browserPreferencesStore.ts` 的改动标记、复位及 `src/stubs/commands/browserStubState.ts` 的场景覆盖须一致。localHtml.network.mode 仍 app，networkPolicy 仍 block。 |
| 实际路由 | 复用 `browser/network.rs`、`service/proxy_switch.rs`、`service/lifecycle.rs`、`service_prefs.rs`。none 绕过系统与环境代理，app 读取当前应用配置，custom 仅使用浏览器专属值。网页、子资源、搜索、WebSocket、下载、新标签和独立浏览器窗口共用选择。应用代理变化不能中断 none/custom 页。 |
| 异常 | 确认重建时锁定原视图集合和 revision，取消不改路由或下载。提交失败恢复已确认值。已提交的代理不可用则阻断并提示，修复后显式重试。暂停下载保留安全部分和原任务，恢复仍做范围校验。凭据只经原 Vault 引用，不写日志。 |

不新增偏好字段、IPC 或数据库版本。现有配置若仍显示“跟随应用代理”，可在本分区切换直连，无需重置其他偏好。更新历史文档中与此默认值冲突的说明及 `TC-BROWSER-006` 的跟随前置，不能删除原失败断言。

## 3. 终端可视区中的路径和链接

### 3.1 边界和数据流

入口沿用 `src/components/terminal/panel/useTerminalContextMenu.tsx` 中的 `terminal-context-links`。现状是 `viewportLinks.ts` 按空白和标点切分，以原始 path、line 去重，`ViewportLinksDialog.tsx` 点击时才 stat，网址直接调用系统浏览器。上轮复现的具体输入见 V-08。改动只涉及可视区弹窗及需要复用的纯函数。保留 `terminalTarget` 的其他调用、终端选区、Ctrl/Cmd 点击、右键网址、滚动历史、SSH 及工作区终端行为。

**冻结来源。** 点击命令时读取当前 PTY、可视行、viewportY、滚动换行标记、tabId、工作区身份、当时的 cwd、远端会话及 reveal 能力。每次打开分配 snapshotId，随后即使切换标签或执行 cd 也不能改变本次相对路径基准。菜单打开时的旧 cwd 不可替代点击时的值。只拼接 isWrapped 的相邻可见行，保留行末真实空格，排除越界片段、硬换行和滚动历史。关闭即清除，不持久化终端输出、搜索词和候选。

建议在 `panel/` 新增 `viewportTargetParser.ts`（词法与位置）、`viewportTargetIdentity.ts`（解析与去重）、`useViewportTargets.ts`（快照、校验及动作）。让现有 `viewportLinks.ts` 保持小型兼容入口。拟用的内部模型如下，名称可按仓库风格调整。

```ts
type TargetScope = { kind: "local"; platform: AppPlatform; cwd: string | null }
  | { kind: "remote"; sessionId: string; cwd: string | null };

interface ViewportTarget {
  id: string;
  scope: TargetScope;
  raw: string;
  target: string;
  kind: "file" | "directory" | "url" | "path";
  line?: number;
  column?: number;
  occurrences: number;
  status: "unchecked" | "checking" | "ready" | "missing" | "denied" | "ambiguous";
}
```

- **识别顺序**。先完整提取 HTTP(S)、本地 file URI、成对引号、盘符和 UNC，再处理包含分隔符的相对路径及可信裸文件名。URL 用共享 `validateWebLinkHref`，保留平衡括号、合法百分号编码、端口、参数顺序和片段，只剥除明确的外层包装/句末标点。拒绝用户信息、控制字符、脚本伪协议、远端 file URI、命令行选项和提示符。拒绝的整体不能再次拆出伪文件。
- **空格与边界**。对有路径根或明确文件语法的片段保留空格，先取引号或完整行内路径，再考虑日志分隔符、下一个根或合法文件名末尾。未加引号的 `C:\Program Files\Taomni\notes.txt` 只产生完整目标。用非重叠区间消除内层碎片。先识别 `:行:列`、`(行,列)`、`#L行C列`，位置为正整数，从 1 开始。不要把盘符、URL 端口和普通文件名中的括号当位置。相同文本有多个合理边界时显示待确认及全路径，允许复制或选明确候选，禁止试开多个文件。
- **路径解析**。按来源语义处理 `.`、`..` 和相对路径。保护盘根及 UNC 的 server/share 根，拒绝越根、设备命名空间和缺失基准的相对目标。复用 `src/lib/filePathLinks.ts` 的位置与 URI 能力、`terminalCwd.ts` 的 Windows 驱动器转换。将 `//server/share/...` 恢复为合法 UNC 再传给本机打开链，不能把 documentPathKey 的比较结果当作打开路径。兼容 `/D:/...`、Git Bash 的 `/d/...` 和已知 WSL 分发版的 `/mnt/d/...`。未能证明所属分发版或本地映射的 Linux 路径只允许复制并说明原因，禁止猜成本机根目录。远端路径保留 POSIX 大小写、~ 和原连接语义。
- **去重**。本地按 `scope + documentPathKey(解析后路径) + line + column`，复用 `src/lib/openFile/pathIdentity.ts`，保留真实大小写用于访问。已有可靠规范路径时优先采纳。远端按连接、解析后的 POSIX 路径及位置。URL 使用规范 href，路径大小写、query 和 hash 不同要保留。保留第一次出现顺序与次数，同一文件的不同位置为不同项。标识稳定，异步结果不能令操作移到另一行。
- **校验与安全**。先展示纯解析结果。仅在可确定本机普通路径、无网络副作用时按需使用已有元数据，未知目录显示“待确认”，文件后缀只是提示。不得因扫屏主动探测 UNC、映射盘、外部 URL、SSH 或未知挂载，避免网络认证和隐私泄漏。无安全探测能力时延迟到用户打开。目录与文件以显式操作时的 `sftpStat("", path, "local")`、`effectiveFileType` 为准，不存在也保留可重试行。缓存只属于该快照，重试必须重新 stat。展示期间避免逐字符 IPC、串行阻塞首屏或无界并发。

### 3.2 弹窗与动作

使用共享 Modal，标题“可视区中的路径和链接”，打开聚焦 `terminal-links-search`。固定搜索区和页脚，中段一个滚动容器。类型筛选为全部、文件、目录、网址，存在未确定目标时增加“待确认”。各类别显示搜索后去重计数，按上述顺序分组，组内保持出现次序。搜索文件名、原文、完整地址和父目录，大小写不敏感，不解释为正则。筛选和搜索取交集。区分“当前可视区没有可识别的路径或链接”和“没有匹配结果”，后者提供清空筛选。

每行左侧是类型图标和文本，第一行显示名称、行列或域名，第二行显示父路径或 URL。长地址中间省略，可在更多菜单展开完整值并复制。动作列右对齐，窄窗口允许副信息换行或将次要动作收入更多菜单。保留选中标识与独立焦点环。选择不触发网络。用单选复合列表或 grid 的单一 Tab 入口，避免交互按钮嵌套在 button 或 option 中。

| 对象 | 打开 / Enter | 更多动作与失败恢复 |
|---|---|---|
| 本地文件 | 使用 `src/lib/openFile/index.ts`，保留 terminal-link、taomni、原工作区和 `location: {kind: "text", line, column}`。同步传旧 line 兼容需要它的调用方。 | 复制完整路径、打开所在目录并定位文件。检查现有 Explorer 定位能力，缺少时在 Explorer 提交目录列表后按原 tabId 和文件身份选中，不能选中同名其他文件。 |
| 本地目录 | `openExplorer(path)` 复用同目录 | 弹窗内“在新标签中打开”调用 `openExplorer(path, {forceNew: true})`，复制目录。 |
| 网址 | `src/lib/browser/openWebLink.ts` 的 `openWebLink({href, source: "terminal", target: "default"})`，遵循链接偏好。 | 提供“在内置浏览器打开”“在系统浏览器打开”和复制网址，分别显式指定 internal/system。检查返回的 ok，失败不静默改走另一目标。 |
| SSH | 调用源会话的 reveal(path, cwd)，在 SFTP 定位远程文件或目录，禁止本地 stat。 | 复制远端路径。当前 reveal 是 void，需在源会话暴露可等待的结果或监听匹配的列表提交与选中事件，复用旧回调时保留旧调用者。失败时保留原行。 |
| 待确认 / 已失效 | 仅在可唯一解析时允许用户主动校验并打开。 | 说明无 cwd、权限不足、文件缺失或来源已关闭。提供复制、重试或重新识别建议，拒绝危险协议和执行命令。 |

复制当前项或“复制全部”只写用户明确选择的目标，全部按当前筛选可见结果的稳定顺序逐行复制，保留源码位置，不含出现次数、隐藏项和提示语。空列表禁用。成功显示数量，失败保留选择，剪贴板原文不入日志。URL 不预取，错误详情去凭据及敏感参数。

搜索框 ↑↓ 移动当前行但保留输入焦点，Enter 打开当前项，Esc 先收起子菜单、再清空非空搜索、最后关闭弹窗。列表单击选中、双击或 Enter 打开，支持 Home/End/PageUp/PageDown、Ctrl/Cmd+C、Shift+F10 和方向键到行动作。按钮 Enter/Space 仅触发一次。停止组词前不抢按键。关闭返回原终端输入；成功打开后焦点给目标，原终端卸载则回存活容器。弹窗外终端 Ctrl+C 仍为中断。

每次动作绑定 snapshotId、targetId、操作序号和原窗口。忙碌时防双击，原行显示进度，错误就地显示原因、重试和复制详情。关闭时撤销订阅和可取消工作，不能取消的 IPC 返回后先校验身份再启动后续副作用。已开始的打开不可重复投递。成功才关闭，复制不关闭。保留失败时的搜索和滚动。

**菜单冻结项。** `terminal-context-explorer` 仍为“在 Explorer 中打开当前目录”，传 false；`terminal-context-explorer-new` 仍为“在新的 Explorer 标签中打开”，传 true。保留 `src/lib/explorer/terminalExplorer.ts` 在激活时解析最新 cwd 与 `openExplorer.ts` 的同目录匹配。不得把弹窗冻结的 cwd 用于这两个命令。保留主终端、WorkspaceSessionPane 和 TerminalDockPanel 现有适用范围。

## 4. 创建会话并打开

### 4.1 入口与协议

主入口 `src/layouts/main/MainLayoutView.tsx` 挂载 SessionEditor。新建和带预选协议或文件夹的新建共用页脚。保留测试连接、保存模板、重置、目标组和错误摘要。使用两行布局，第一行辅助操作，第二行右对齐“取消 / 创建并打开 / 创建并在独立窗口打开 / 仅创建”。窄窗可换行，不能裁切。保留 `session-save` 为唯一主按钮。编辑既有会话保留保存、删除、取消，不增加两个新动作。模板及另存为代理不触发连接。

| 入口 | 新建行为 |
|---|---|
| `session-save`、原 Mod+S / Mod+Enter | 仅创建，保存并关闭，不新增连接。 |
| `session-create-open`（新） | 保存并按正常会话入口在主窗口打开。对有标签的协议明确使用主窗口本次目标。Browser、File、Mail、对象存储、Proxy 等按原协议入口处理，例如 Proxy 打开代理测试，不能额外创建空终端。 |
| `session-create-detached`（新） | 保存后仅对此次请求分离。仅当 `sessionCapabilities(type).detachedWindow` 且现有启动路径可分离时显示。不可启动的模块沿用现有禁用理由，仍可仅创建。 |
| `session-open-new-window`（已有） | 保存用户选择的长期偏好。两个快捷打开按钮均不改写它，后续从会话树、快捷键和启动队列正常读取。 |

依据 `src/lib/sessionCapabilities.ts`，SSH、本地 Shell、WSL 和其他终端型协议、SFTP、RDP、VNC 及受支持的数据库走现有分离能力。Redis、HBaseShell、File、Browser、Proxy、Mail、S3/AzureBlob 等当前不提供分离按钮。按 `serialization.ts` 中最终持久化类型与能力判断，不能以展示名或协议大类猜测。未知类型不得投递虚假的成功。切换协议即时重算，保留原有协议选项清理。

### 4.2 保存、认证、窗口归属

1. 在 `src/components/session/editor/` 提取拟新增 `SessionEditorFooter.tsx`。用 `CreateIntent = "save" | "main" | "detached"`，按钮显式传参，不能把 click 事件当意图。所有动作共享 `useSessionEditorActions.ts` 的 pending 锁和 `persistenceActions.ts::createHandleSave` 的校验、凭据存储及 buildConfig。校验失败定位第一个错误。不可中断的持久化阶段说明原因，防止关闭、重复提交或切换协议导致串写。
2. `serialization.ts` 每次 buildConfig 可能生成新 UUID。一次创建固定一个 ID，构建最终配置后保存一次。`src/stores/sessionStore.ts::addSession` 先 saveSession 再刷新 sessions/groups，返回 Promise<void>。保留原 API，抽出内部区分“写入”和“刷新”的路径或增加兼容封装。写入成功刷新失败要提示“已保存，刷新失败”，只重读该 ID，校验与本次提交一致后才能继续。写入结果不明先查询该 ID 对账，禁止重新生成 ID、重复写入 Vault 或凭活动选中项猜目标。
3. 建议为 `SessionEditor.tsx` 增加可选 `onCreated(saved, {requestId, placement})`，只由两种打开动作调用。先完成保存并取已保存的配置，再关闭编辑器、让主布局接管焦点并排入 `useMainConnectionActions.ts` 的既有 connectQueue。关闭清理不能抢后续密码框焦点。仅创建和普通编辑不调用它。提交后发起打开失败不能落入保存失败处理。
4. 扩展队列条目及 `connectionQueue.ts` 的恢复上下文，携带可选一次性 `{requestId, sessionId, placement}`。从 `useMainWorkspaceOpening.ts`、Vault 解锁、手动认证、跳板密码、协议启动一路传到创建标签时，绑定**本次实际 tabId**。标签公布前登记内存意图，普通连接无此字段。不要写 options_json、localStorage、备份或凭据，不按“最后一个标签”或 sessionId 单独匹配。
5. `useMainWindowLifecycle.ts` 与 `useBookmarkWindows.ts` 只保留一个自动分离决策点。main 标记本 tab 已处理，压过偏好 true；detached 压过偏好 false，终端等待 backendSessionId 就绪，随后按类型复用 `detachedWindows.ts`。SFTP 使用现有专用入口。无意图沿用长期偏好。标记已消费后再交接，窗口确认接管才移除源所有权，并回同 tab 不二次分离。
6. 锁定、取消认证、队列跳过、标签提前关闭、分离失败或窗口销毁时清理请求，继续无关队列项。保存后认证取消保留会话。连接失败给“重试连接”，分离失败保留已连接主标签并提供“重试在独立窗口打开”，复用同一连接。失败或延迟结果不操作后来激活的会话。维护现有多选连接、快速连接、启动自动连接和快捷键行为。

## 5. UI 规范和兼容约束

| 控件 | 适用规则与验证要求 |
|---|---|
| 导航轨、图标与按钮 | UI-ICO-01～05、UI-TIP-02、UI-BTN-01～05、UI-A11Y-01。复用 Button、IconButton 和当前提示体系。图标有 accessible name，禁用理由可通过键盘获知。 |
| 搜索、筛选、列表、菜单 | UI-INP-01/03/06、UI-LST-01～05、UI-PAT-05/15、UI-PNL-07、UI-MNU-01、UI-POP-03。操作菜单属于当前模态层，返回原行。 |
| 会话及代理表单 | UI-FRM-02～08、UI-DLG-01～10/14/15、UI-FBK-03。沿用共享控件、窗口本地 appDialogs 和代理编辑器。SessionEditorView 当前手写外壳，接入共享 Modal 时须保留可拖动、尺寸、嵌套对话框和原有快捷操作。避免重复注册监听。 |
| 窗口和按键 | UI-WIN-01/03、UI-KEY-01/04/06/07、UI-FOC-03、UI-PNL-08。§9 EXC-REMOTE 只适用终端或远程画布拥有的信号，EXC-NATIVE 只适用系统绘制部分。无新增例外。 |

共享 Modal 使用原生 dialog 时，`src/hooks/useModalShortcuts.ts` 遇到 dialog[open] 会直接返回。需由当前层处理已有保存、测试与取消，验证无双投递。不要全局解除保护。中英文资源同步，其他语言沿用回退机制。按 [macOS 矩阵](../.agents/skills/qa-ui-auto/references/macos-ui-compatibility.md) 分开验收 AppKit、WebView 与 OS 输入。

## 6. 开发任务及依赖

所有任务都要先保留受影响路径的改前断言，在同一变更中实现对应单测和正式 QA case。新增文件按职责拆分，遵循仓库行数与依赖边界。以下是实施分工建议，尚未启动开发。

| 任务 | 依赖 | 文件责任、输出和完成判据 |
|---|---|---|
| TASK-01 浏览器入口 | 无 | 按 §2.1 替换功能图标，检查主题、语言、菜单和打开组不变。完成 AC-01、V-01，交给 TASK-04 合入 019。 |
| TASK-02 Windows 最小验证 | 无，优先 | 扩展 browser_site、click_targets 和 018。记录原版本失败及同页成功，隔离验证 §2.2 的事件证据、请求次数、权限和生命周期。输出可用方法及不可用版本，交给 TASK-03。 |
| TASK-03 新窗口修复 | 02 | 负责 Windows 适配、共享分类、来源校验、通知和三端回归。完成 AC-02、V-02/04，普通链接不允许只交提示。 |
| TASK-04 浏览器网络 | 无，019 汇合 01 | 负责 §2.3 全链路、旧表测试、原生代理用例和设置资源，完成 AC-03、V-03/05。与 03 共同核对代理切换期间的待决导航。 |
| TASK-05 终端解析 | 无 | 落地 §3.1 纯函数、来源模型和 Windows 表驱动回归。给 06 提供稳定 targetId 与打开参数。完成 AC-05 的解析部分和 V-08 单测。 |
| TASK-06 弹窗及实际打开 | 与 05 约定类型后开始 | 负责 §3.2 界面、SFTP 结果、真实文件和 URL 路由、复制、焦点和取消。接入三份 TERM-LINKS 草稿，维护生成用例。完成 AC-04～06、V-06～09。 |
| TASK-07 会话提交 | 无 | 负责 §4 表单、能力、store 写入与刷新边界、onCreated 契约，覆盖保存失败和重复点击，完成 V-10/12 的提交部分。 |
| TASK-08 会话打开 | 与 07 约定回调后开始 | 负责队列、认证恢复、按 tabId 消费意图、窗口交接、失败保留和并回。与 07 联调，完成 AC-07/08、V-10～12。 |
| TASK-09 集成验收 | 各功能提交后 | 各负责人交付 case 和控件映射，集成者合并共享语言包、policy、dependencies、feature-list、testid 目录，检查无遗漏。执行 V-13 与全部相关 V，回填 SHA、平台和原始证据。 |

不发布版本、不修改模块签名边界、不引入跨模块依赖。设计阶段的单测和图稿仅为基线材料。实现完成须以[验证清单](browser-terminal-session/test-cases.md#test-cases)中的实际断言和运行收据为准。
