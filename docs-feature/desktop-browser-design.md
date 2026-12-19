# Taomni 桌面浏览器设计

**产品决策**　浏览器随 **Core 内置**，按需加载系统 WebView。左侧主导航按「会话 → **浏览器** → 文件资源管理器」排列。点击地球图标直接打开，支持整组切换窗口和单独移出网页。重启后先显示恢复提示，点击恢复才访问上次的网站。

**HTML 迁移必须与开发同批完成**　所有应用内打开 `.html` / `.htm` 的预览路径统一进浏览器的本地文件模式，开发浏览器时删除旧 HTML 查看器、专用 IPC 和重复实现。Core-only 也可打开 HTML，取消先前的浏览器插件、安装检测和安装提示方案。[迁移与删除清单](desktop-browser/html-migration.md)

**首版目标**　在 Taomni 内完成日常查找资料、登录网站、同时查看多个页面、下载文件和重启后继续浏览。搜索、下载和会话恢复均纳入首版验收。暂不做扩展商店、云同步、跨设备密码管理、默认浏览器注册、自动导入系统浏览器数据、网页自动化或手机远控联动。

**交付状态**　2026-12-16 设计可交接，用户已完成本轮产品决策。以 `main@ffe01eb8376e`（Core 0.6.6，调研前工作区干净）为基线。下文把现有事实和拟新增契约分开。图稿是交互示意，未变更产品、构建候选安装包或运行产品用例。三端原生可行性需由 TASK-01 验证。

[入口与示意图](#entry) · [内置方案与体积](#ownership) · [浏览行为](#behavior) · [链接与设置](#links) · [窗口与接口](#runtime) · [平台限制](#platforms) · [下载](#downloads) · [决策记录](#decisions) · [实施顺序](#tasks) · [验收与测试](desktop-browser/verification.md#test-cases)

<a id="entry"></a>
## 1. 用户从哪里打开

![主窗口左侧浏览器入口及同一组页面切换到独立窗口](desktop-browser/workspace-v2.drawio.png)

[当前图稿 v2，可用 draw.io 编辑](desktop-browser/workspace-v2.drawio.png) 展示主窗 1280×800 和独立窗 1100×720 的关键区域，纵向省略无关内容。图中网页与下载是示例。浏览器标签栏占用原工作台标签区域，网页工具栏在其下。主窗最小 800×600，沿用普通分离窗最小 640×360。macOS 用原生窗口按钮和 AppKit 菜单。

| 入口 | 行为 |
|---|---|
| 主窗口左侧导航栏 | 在 `side-tab-sessions` 后、`side-tab-explorer` 正上方插入 `side-tab-browser`，用 Lucide `Globe` 和「浏览器 / Browser」。图标模式显示 Tooltip，显示名称、调整轨宽和窄高窗口时维持顺序与键盘可达性。 |
| 工具面板和工具菜单 | 「计算器」下方增加「浏览器」，macOS 走 AppKit。所有入口调用同一个 `browser.open`，不接收待执行脚本或页内命令。 |
| 首次使用 | 即使没有安装任何模块也可用。不查询模块目录、不提示安装插件。在桌面壳已能启动的前提下，若隔离网页所需的系统组件缺失或版本过低，显示具体原因、可用操作和修复指引。 |
| 已打开 | 主窗存在浏览器页组时切回其活动页。仅独立窗有页组时前置该窗并保留当前工作区。重复点击、双击、按键长按不新建页。新页面由「＋」创建。 |

主窗采用独立的 `browser` 导航模式，和 Explorer 一样只保留一条主导航轨。这里不展开工具列表、文件树、分隔条或会话标签。切回会话恢复原侧栏宽度和活动项。独立窗不复制主导航轨。下载、收藏、历史面板从浏览器工具栏打开，同侧只展开一个，缩小网页可用区域。空间不足时换为本窗内的整页列表，返回时恢复网页焦点。工具栏优先保留地址、后退、停止与「更多」，其余按原顺序进入「»」溢出菜单。

[第一轮 A/B 对照 v1，已被 v2 替代](desktop-browser/layouts-v1.drawio.png) 比较了独立窗口和工具内双层标签。用户选择同时支持两种窗口，后又指定左侧 File Explorer 上方的入口。v2 采用一排网页标签，工具面板只承担启动功能。v1 的终端同栏、窗口和恢复提示仅供追溯。

<a id="ownership"></a>
## 2. 为什么内置 Core

| 方案 | 好处 | 代价与决定 |
|---|---|---|
| **Core + 系统 WebView** | 随应用可用，统一文件打开、原生窗口、权限、下载、恢复。直接复用现有 React、网络与系统引擎。 | 功能更新随 Core 发布，系统能力有差异。按需初始化和按能力限制，用户最终选定。 |
| 独立官方插件 + Core 管理系统 WebView | 业务界面可单独发版 | 仍要在 Core 增加受控的原生视图、文件与网络服务。另需插件包、安装引导、授权和版本协商，未安装时 HTML 无法直接打开。首轮方案已撤回。 |
| 纯前端 iframe | 改动少 | 壳 CSP 限制嵌入来源，网站也可拒绝嵌入。跨域导航、出口、登录及下载难以按要求控制。排除。 |
| 自带 Chromium | 网站兼容性更一致 | 需额外分发引擎、沙箱及辅助进程，维护安全更新及四个构建目标的签名。用户选择优先控制体积。 |

**包体估算**　沿用系统 WebView，原独立插件若带单独 Rust host，压缩包粗估为数 MB 量级。改为内置后不再分发浏览器插件包。建议按各平台 Core 压缩安装包净增 **约 1–5 MiB** 做前期容量规划，置信度低，不是承诺值或验收上限。主要变量是新增平台绑定、网络和恢复逻辑及链接方式。系统引擎安装或升级所占空间、浏览数据及运行内存另计。

本机已有构建目录的两个 `HtmlPreview-*` 文件共 22,972 B，分别 gzip -9 后合计 8,361 B。作为量级对照，两个 `MarkdownEditor-*` 文件为 186,746 B / 59,581 B。仅统计命名分块，不含共享依赖、Rust 代码、签名和安装器，产物未经同 SHA 认证。删除旧查看器节省的空间不能按整个 WebView 引擎计算。V-12 用同平台、同工具链和打包参数比较迁移前后产物，回填精确 bytes、差值及原因。

### 2.1 调研依据

| 已有代码 | 可复用部分与限制 |
|---|---|
| [主导航](../src/components/sidebar/PrimaryNavigationRail.tsx) 的 `modes`、[主布局](../src/layouts/main/MainLayoutView.tsx) 的 `railOnlyExplorer`、[ControlBar](../src/components/tabbar/ControlBar.tsx) | 当前会话下方直接是 Explorer。布局同时决定侧栏、活动标签、标题栏和隐藏面板。只加一个按钮会让后台会话继续接收关闭命令。 |
| [导航状态](../src/stores/app/tabSurface.ts)、[侧栏](../src/components/sidebar/Sidebar.tsx)、[分离路由](../src/lib/detachedSession.ts) | 当前有独立 Explorer、文档工作区及会话视图。沿用导航与本地分离窗机制，新增浏览器路由，窗口间仅交接标识。 |
| [文件打开](../src/lib/openFile/index.ts)、[工作区](../src/components/editor/workspace/documents/workspaceOpenService.ts)、[ViewerShell](../src/components/viewer/ViewerShell.tsx) | 工作区在通用查看器分支前有独立路由，Explorer 还有独立缩略图。只改 ViewerShell 会漏掉直接打开和旧状态恢复。 |
| [Tauri 配置](../src-tauri/tauri.conf.json)、[权限](../src-tauri/capabilities/default.json)、[环境配置](../src-tauri/src/webview_environment.rs) | 壳启用全局 Tauri，受信任窗包含 `main` 和 `plugin-*`，现有环境接入模块资源和 QA 目录。远程页不复用壳的环境、初始化脚本、协议或能力。 |
| [手机远控](../src-tauri/src/mobile/desktop/browser.rs) 的 `open_browser` | `mobile-remote-browser` 是远控单窗，固定标识与加载序号供远控流程使用。可参考 HTTP(S) 与凭据校验，不共享实例、会话、远控 API 或历史。 |
| [HtmlPreview](../src/components/viewer/HtmlPreview.tsx)、[本地预览隔离修补](../src-tauri/vendor/wry/VENDORED.md)、[系统打开](../src-tauri/src/filebrowser/local.rs) | 本地预览有独立资源与安全边界。现有工作区、Markdown 和设置使用 `openExternalUrl`，终端、便笺、邮件等还有直接调用系统的分支。普通网页统一按 §3.4 分派，保留显式系统打开。 |
| [代理](../src-tauri/src/plugin/network.rs)、[模块下载命令](../src-tauri/src/commands/plugin.rs)、[完整性检查](../src-tauri/src/plugin/download/integrity.rs) | 可复用严格路由解析、Range 判断和校验思路。模块包只能写入专用暂存根且上限 4 GiB，不给该命令新增任意写路径。 |
| [Core 备份](../src-tauri/src/backup/engine.rs)、[资料库](../src-tauri/src/session/db.rs) | 主库已有一致性快照。可迁移的收藏和偏好与仅保存在本机的 Cookie、历史、下载恢复数据分开，见 §8。 |

### 2.2 边界与数据流

| 所有者 | 拟新增职责 | 不授予的能力 |
|---|---|---|
| 桌面壳 `src/` | 主导航、菜单、可信窗口和槽位、浮层、快捷键、用户授权与本窗对话框 | 不接受来自网页的 IPC 或文件指令 |
| 浏览器 UI `src/components/browser/` | 标签、地址、搜索、新标签页、收藏、历史、本地 HTML 工具、下载与设置。按窗口投影 | 不直接访问原生句柄、文件系统、代理密码或网页 DOM |
| Core `src-tauri/src/browser/` | 统一会话、存储、原生视图、导航事件、网页隔离、本地文件授权、代理策略及下载任务 | 不向前端开放任意脚本执行、任意路径写入或导出 Cookie 的接口 |
| 系统引擎中的站点与本地文档 | HTTP(S) 网站与本地 HTML 分属不同安全上下文，详见 [HTML 迁移](desktop-browser/html-migration.md) | 无 Taomni IPC、模块 API、Vault、宿主资源和远控权限 |

可信 React 壳显示地址栏与菜单，Core 在同一原生窗口内把独立网页视图放入受控矩形。网页响应、密码和下载字节留在原生侧。入口图标随 Core 发布，面板首次访问时 lazy import，首次确需展示内容时才建原生视图。未使用浏览器时不启动额外进程、不订阅网站事件、不创建站点资料。主壳与受信任的官方模块仍共用原有信任域。

<a id="behavior"></a>
## 3. 浏览行为

### 3.1 搜索和访问网址

新标签页是本地界面，聚焦唯一地址栏，下面列出收藏、最近访问及可恢复会话。无推荐内容请求、远程联想或预取。地址栏展示当前使用的搜索引擎，默认 Bing，与 [Notepad 的默认值](../src/stores/notepadPreferences.ts) 一致，独立保存偏好。允许选择 Bing、Google、DuckDuckGo 或自定义 HTTPS 模板。模板限单个查询参数值 `{query}`，无凭据或片段，提交时仅编码一次。替换引擎不影响其他模块。

| 输入或动作 | 首版处理 |
|---|---|
| `https://example.org/a?q=1`、`http://intranet:8080` | 按显式地址访问。HTTP 在地址栏持续标「不安全」。证书校验失败显示原因和返回入口，不提供忽略按钮。 |
| `example.org/docs`、IP、带端口的主机 | 缺协议补 HTTPS，localhost、127.0.0.1、[::1] 的开发地址默认 HTTP。用 URL 解析器识别主机和端口，避免将 `host:8080` 判为协议。HTTPS 失败不自动改 HTTP。 |
| `git 合并分支`、普通单词 | 中文输入结束后按 Enter 才向所选搜索引擎提交。单标签内网主机可用显式协议访问。输入时只查本地收藏、历史，选择结果与直接提交分开处理。 |
| 空白、无效显式地址、含凭据或控制字符的 URL、文件路径、未知协议 | 就近报错并保留待改文本，既不导航也不作为搜索词发送。拒绝 `javascript:`、`data:`、`file:`、`blob:`、`tauri:`、应用私有协议等顶层输入。 |

地址栏维护 `draft`、加载目标 `pendingUrl` 和引擎已提交 `committedUrl`。编辑中收到重定向或后台标题事件不覆盖草稿。Esc 先交给输入法，再收起建议，再撤销本次编辑。失焦时恢复可信已提交地址，未提交草稿按标签暂存，重新编辑可取回。选中建议用上下键和 Enter。页面标题只作纯文本，域名保持可辨，含混淆字符时展示 ASCII 主机名。只有提交后的真实 URL 能用于收藏、复制和外部打开。

### 3.2 页内与多页操作

| 操作 | 结果与失败处理 |
|---|---|
| 提交、后退、前进、刷新、停止 | 按原生导航栈决定可用性，URL 和前进后退随重定向、站内锚点、History API 更新。加载时刷新切为停止，收到取消确认才退出忙碌态。页面的 HTTP 错误正文仍可查看，DNS、TLS、代理、超时或引擎进程退出显示可信错误区、复制脱敏详情与重试。 |
| 点击链接、在新页打开 | 同页导航保持原生语义。有真实用户手势的 HTTP(S) 新窗请求经同一准入后进入新标签。脚本连开、未经授权的外部协议、弹出下载自动拦截并说明。依赖 opener、跨窗 POST 或特殊登录弹窗且无法安全接管时提示改用系统浏览器，禁止将 POST 改成 GET。 |
| 新建、切换、拖动、关闭 | 各页保留滚动、表单、历史、查找及缩放。可固定、拖排、用菜单左移右移、关闭当前/其他/右侧/全部及重新打开最近关闭项。关闭非活动页保持原选择，关闭活动页按原位置选后继，越界取末项。末页关闭显示本地新标签页。最近关闭只恢复安全 GET。 |
| 填写表单、离开或批量关闭 | 引擎报告离开保护时显示来源和后果，取消保留网页。无法可靠判断的破坏性重建、批量关闭、清除或重建站点存储和退出应先说明影响，初始焦点为取消。批量操作先收集决定，取消时不销毁其他页面。普通切页不触发离开。 |
| 收藏、历史 | 星标按规范化 URL 去重，可编辑标题、打开、移除与撤销。仅已提交的顶层访问进入历史，失败、内部页、重定向中间跳转不记。历史仅保留最近 30 天，可按标题或站点过滤、删除单条或清空。清历史不删除收藏或已下载文件。 |
| 查找、缩放、菜单 | 查找栏显示命中和无结果，Enter / Shift+Enter 跳转，Esc 回到网页。缩放只影响活动网页，复位回到有效基准。选区、输入框、链接、空白处分别提供编辑、复制链接、新页打开、导航等适用操作。下载入口始终指向同一任务列表。 |
| 登录与网站权限 | 允许页面内正常表单与会话 Cookie，默认在本机保留网站允许持久化的登录状态。无法提供独立持久存储时，登录前标明「此系统仅在本次运行期间保持登录」。会话 Cookie、网站过期策略和 MFA 仍由站点控制。相机、麦克风、定位、通知、屏幕采集、无交互剪贴板、外部协议及无人值守文件访问默认拒绝。显式复制粘贴由当前焦点处理。文件上传仅允许能绑定真实手势和系统选择器的适配器，否则说明限制。 |

### 3.3 快捷键与焦点

下列均为拟新增的浏览器上下文绑定。菜单、Tooltip 和命令显示通过宿主 `formatShortcutDisplay` 解析有效键位。只在前台浏览器窗口的活动页生效。标题栏或地址栏经壳注册表，网页获焦时必须由原生键盘适配器分发。macOS 对标有菜单的命令使用前台窗口 AppKit accelerator，已消费则 WebView 和 React 不重复执行。Windows/Linux 使用窗口内命令，无系统全局注册。

| 命令与可见入口 | Windows / Linux | macOS | 接收者与结果 |
|---|---|---|---|
| `browser.location` 地址栏 | Ctrl+L | ⌘L | 当前窗口地址栏获焦并全选，普通鼠标聚焦保留光标位置 |
| `browser.newTab / close / reopen` 标签菜单 | Ctrl+T / Ctrl+W / Ctrl+Shift+T | ⌘T / ⌘W / ⌘⇧T | 只创建、关闭或恢复一个网页，后台终端和工作区不动 |
| `browser.next / previous` 全部标签 | Ctrl+Tab / Ctrl+Shift+Tab | Control+Tab / Control+Shift+Tab | 当前窗口内循环，标签栏支持方向键、Home/End、中键关闭 |
| `browser.back / forward / reload` 工具栏 | Alt+← / Alt+→ / Ctrl+R | ⌘[ / ⌘] / ⌘R | 原生导航一次，输入框优先编辑，保留 Option 移词 |
| `browser.find / bookmark / downloads` 更多菜单 | Ctrl+F / Ctrl+D / Ctrl+J | ⌘F / ⌘D / ⌘⇧J | 打开查找、编辑收藏、切换下载面板。历史仅设菜单入口，保留 ⌘H |
| `browser.zoomIn / zoomOut / reset` 视图菜单 | Ctrl++ 或 = / Ctrl+- / Ctrl+0 | ⌘+ 或 = / ⌘- / ⌘0 | 支持 Shift 产生的加号和小键盘，切页不串改缩放 |
| `browser.local.save` 保存并刷新 | Ctrl+S | ⌘S | 只在可写本地 HTML 源码模式保存当前文档，失败时保留草稿 |
| 区域切换、退出当前层 | F6 / Shift+F6、Esc | F6 / Shift+F6、Esc | 在标签、地址、网页、展开面板间移动。Esc 依次交给 IME、顶层弹层、编辑或查找、正在加载的页面，每次只处理一层 |

编辑区保留平台剪切、复制、粘贴、撤销、重做和全选。组合输入、229、AltGr、模态层、按键重复和应用后台均要检查。终端保持原 Control 信号，macOS 保留 ⌘,、⌘Q、⌘M。网页无法接收快捷键时提供可聚焦的菜单等价入口，并标明受限项目。

<a id="links"></a>
### 3.4 应用链接和浏览器设置

![本地 HTML 源码分栏、默认打开方式和右键临时改选](desktop-browser/html-settings-v3.drawio.png)

[本地 HTML 与设置 v3，draw.io 可编辑](desktop-browser/html-settings-v3.drawio.png) 展示 1280×800 窗口的内容区和设置局部。上半图采纳 [本地 HTML v2 的 A 方案](desktop-browser/local-html-v2.drawio.png)，分栏只在本地文件标签出现。下半图体现默认内置、单次改选与分项清理。文件打开规则见 [迁移清单](desktop-browser/html-migration.md)。

在「设置 → 浏览器」中增加「网页链接打开方式」，选项为「内置浏览器（默认）」和「系统浏览器」。使用 `settingsSearch.ts` 索引中英文名称，面板还提供搜索引擎、网络代理、历史与网站数据管理。本地 HTML 的脚本、联网和代理属于独立子项。面板选项即时生效，标出已改项并支持恢复默认。需提交的自定义搜索模板和代理表单在单独编辑层保存，关闭时保护未提交修改。首次升级缺少偏好时使用内置，用户切换成功即持久化到当前 profile，更新已注册的各个壳窗口。读取或写入失败保留上次确认值、提示重试，不能假报保存或悄悄改用另一种出口。

| 来源 | 默认点击、键盘激活 | 单次操作或例外 |
|---|---|---|
| 工作区、文档、终端、便笺、设置、适配后的邮件中的普通 HTTP(S) 链接 | 按当前偏好。内置时在主窗已有页组新增活动页，仅有独立页组时在最近活动窗新增，无页组时由主窗创建。保留原文档、选择与草稿，返回原处不重载。 | 右键或 Shift+F10 列出「在内置浏览器打开」「在系统浏览器打开」「复制链接」，标注默认项。前两项只覆盖这一次，并保留各处原有菜单。 |
| 浏览器内的网页、地址栏、收藏、历史、恢复 | 继续在本浏览器内导航，即使应用默认设为系统。 | 使用浏览器菜单显式在系统打开已校验的 HTTP(S) 地址。受限状态解释系统与内置浏览器的代理、登录态差异。 |
| 本地 HTML 中的外部链接 | 先由受信壳显示真实目标和打开方式并确认，确认后按选择分派。取消、源失效或切窗时不打开。 | 网络资源授权与点击链接是两项独立决定。HTML 文件自身始终走本地标签，显式「用系统应用打开文件」保留。 |
| 指定外部浏览器的服务授权，如备份设备验证 | 保持服务要求的外部流程，不进入浏览历史、恢复或建议。 | 不提供改入内置的操作。邮件撰写、`mailto:`、文内锚点、文件路径、内部路由、下载及应用自有弹窗仍由原功能处理。 |

拟新增 `src/lib/browser/openWebLink.ts`，接收 `{href,source,target:"default" | "internal" | "system",requestId}`。调用处同步拦截该次默认网页跳转，冻结原链接、来源窗口与动作。只解析完整 HTTP(S) 地址，校验协议、主机、凭据、控制字符和保留地址，不把无效链接当搜索词。预期使用默认值时读取已提交偏好，显式改选优先。菜单展开后来源失效则关闭，禁止改用当前选区。共用同一手势 ID 抑制菜单、键盘与点击重复分派。

- 内置路径提交 `browser_request_open`，由 Core 只投递给选定窗口并等待接收。外部路径最终调用 [openExternalUrl](../src/lib/sftp.ts) 与 `open_external_url`，保持单向调用。打开失败在原窗提示原因和显式重试，绝不静默改道。禁止全局覆写 `window.open` 或把 URL 塞进分离窗地址。
- 审查 [主工作区](../src/layouts/main/useMainWorkspaceOpening.ts)、`useShellSessionTabs`、`WorkspaceAdditionalSessionPane`、`useWorkspaceLibrarySources`、`referenceDocumentation`、[Markdown](../src/components/viewer/markdown/useMarkdownLinks.ts) 及其 `MarkdownEditor / liveMarkdown / TableCell / markdownExport`、`NoteTextField`、Notepad `extraCommands`、`FeishuSetupGuide / LlmProviderRow / AsrPanel`。保留已有非网页分支、确认和失败反馈。[终端](../src/components/terminal/panel/sessionLifecycle.ts) 的 WebLinksAddon 与 `useTerminalContextMenu` 共用解析结果，保留选区、原激活修饰键与文件跳转。
- [MailClientTab](../src-tauri/plugins/mail/renderer/MailClientTab.tsx) 当前直接调系统，`createMailMenus` 另建菜单。通过 [邮件宿主](../src/lib/mail/rendererHost.ts) 和 [构建映射](../src-tauri/plugins/mail/vite.config.ts) 暴露限于已验证网页链接的回调与当前默认项，邮件模块不依赖 Core crate。只有用户主动打开链接才调用，邮件正文和远程图片不会触发。已发布的旧签名包保留原外部行为，升级适配版后生效，新版在旧宿主缺少回调时保持兼容。同步更新签名构建输入、兼容测试与 Mail 发布说明。

<a id="runtime"></a>
## 4. 原生承载和窗口切换

**单个资料空间，一页一个所有者。** 每个应用 profile 的浏览器有一份逻辑会话。Core 的 UI 线程表管理原生句柄与唯一窗口归属，Core 存储服务串行保存可恢复状态，renderer 只投影本窗的页组、临时草稿和焦点。普通页共享浏览器专用站点存储，主应用、其它 profile、远控窗和系统默认浏览器互相隔离。

### 4.1 网页如何在工作台内显示

1. 壳在 `MainLayoutView` 为浏览器建独立内容区，`ControlBar` 预留一个标签栏挂载点。浏览器组件通过本窗 Portal 渲染标签，地址栏下方留一个矩形给原生网页。应用标题栏、地址栏和系统控件始终在网页范围外。
2. 受信任壳根据可见性、`ResizeObserver`、DPI、页面缩放、工具栏和面板计算客户区逻辑坐标，与允许区域取交集。Core 校验真实父窗口、范围、非负有限数和布局版本，每帧合并变更。原生适配器仅做一次单位转换。切模式、最小化、丢失挂载或空矩形时立即隐藏并释放输入。
3. 原生视图可能压过 DOM Portal。弹出共享菜单、Tooltip、拖影、全局设置、确认、锁屏或审批前，宿主先裁切或隐藏相交网页，收到确认再显示交互层。维护窗口级遮挡计数，末层消失才按最新布局恢复。后台视图不可截获点击、Tab 或系统快捷键。与网页无交叠的地址栏按钮保持可用。
4. 不在主壳 WebView 导航，不给网页开 Tauri 窗口、`plugin-*` 权限、应用协议 handler、预览令牌、脚本桥或宿主初始化脚本。不放宽 `csp/devCsp`。原生层检查顶层跳转、重定向、新窗口及外部协议，阻断应用内部源及其 HTTP 别名、运行中的开发/QA 服务和本机敏感控制端点。普通用户显式访问本地开发站点与这些保留地址分开处理。保留站点自身 CSP、同源和证书检查。
5. Core 创建前先读窗口生命周期、文件授权、profile、网络与平台能力。受保护内容需要的隔离或路由无法保证时保持本地页并给出原因。网络层和网页进程故障不销毁其余标签。隐藏页保留实例，首次恢复的后台页不创建实例。内存压力优先使用引擎暂停功能，不能无提示丢弃表单。

### 4.2 切换窗口协议

- 工具栏默认搬移整组，标签右键、Shift+F10 的「移至独立窗口」或把网页标签拖出窗口只搬移目标页。每次移出创建一个独立页组，允许两个窗口同时看不同网页，同一页不能被两个窗口同时操作。非活动页移出时源窗保持选择，活动页移出按 §3.2 的后继规则。移出主窗最后一页后回到上一个有效导航模式，移出独立窗最后一页后该空窗关闭。只剩独立页组时左侧入口前置最近活动窗，菜单仍可并回。
- 「在独立窗口打开」迁移当前页组。「并回主窗口」及独立窗系统关闭请求执行反向交接。显式「关闭标签」才移除该页。应用退出先统一冻结并保存会话，避免触发逐窗并回。
- 扩展 `open_detached_window(kind="browser")`，真实窗口标识 `browser-<uuid>`、应用路由 `index.html#browser=<uuid>`。只向受信任的本地壳授予所需最小窗口权限，站点不是 Tauri WebView。标题固定为「浏览器」。窗口 URL、跨窗消息与恢复定位只传随机 ID，检查 Core 待接管表。网页 URL 和恢复凭据不写入通用交接存储。
- 事务顺序为准备、目标就绪、迁移、提交。Core 核实源所有者和 `revision`，暂锁选中页面，生成短期一次性转移 ID，按实际窗口定向投递。目标完成本地壳加载、槽位测量和事件订阅后报告就绪。主线程隐藏原生视图、调整父窗口和尺寸，验证可显示后一次提交所有权、递增版本、恢复目标焦点，最后源窗移除旧投影。跨窗中禁止重复关闭或重入。
- 打开失败、源取消、目标先关或准备超过建议 10 秒时撤销交接。部分已移动则逆序移回。引擎无法原样迁移时先保留源，说明会重新加载并可能丢失表单，只有用户选择重新加载安全 GET 才继续。POST、未知请求或无法安全重建的页面保留在源窗。原窗意外销毁且句柄失效则显示恢复卡，不静默重放请求。
- 主窗口已存在的其他页面按原顺序保留，移入页面追加并按移出时的活动页选中。待决下载路径、覆盖和网站权限决定始终绑定原请求。原窗口关闭时将仍有效决定转交新所有者，撤销原呈现，过期决定无副作用。并回失败保留可操作的原窗。通用分离窗仍维持现有广播与去重语义。

![重启后确认恢复与从标签右键单独移出网页](desktop-browser/actions-v2.drawio.png)

[恢复与分离 v2，draw.io 可编辑](desktop-browser/actions-v2.drawio.png) 展示 1100×720 窗口的局部。恢复是显式选择，与切换主窗和独立窗的即时接管分开，详见 §8。

## 5. 共享契约与兼容性

浏览器采用 Core 内部 v1 协议，保留现有 `coreApiVersion` 和显式外链 IPC。无需 `plugins/browser`、独立 host 或浏览器模块发布。邮件是 §3.4 的可选调用方，配套 renderer 按既有 Mail 流程签名升级。若必须依赖新增的宿主能力才提高其 `minCoreVersion`。旧 HTML 专用命令在同一改动删除，见 [迁移清单](desktop-browser/html-migration.md)。

### 5.1 受信任端与 Core

`src/lib/ipc/browser.ts` 封装拟新增 Tauri 命令 `browser_request_open`、`browser_open`、`browser_apply`、`browser_snapshot`、`browser_release`。Rust 按真实调用 WebView、当前本地应用来源、profile 和窗口注册表授权，拒绝远程网页、未注册窗口与伪造的归属。严禁通过站点 `postMessage` 发起特权动作。

| 请求 | 主要入参 | 返回值及约束 |
|---|---|---|
| request_open | `{requestId,source,resource}`，资源限 `home / web{url} / local{grantId}` | 受信壳在尚无浏览器挂载时也可请求。按真实来源验证请求、文件授权与目标，返回 `{operationId,disposition}`。短期队列等待唯一接收方就绪，移交超时撤销并通知原窗。主导航的 home 请求仅定位或首次创建。 |
| open | `{mountId, groupId?, protocol:1}`，首次不传 groupId | 壳登记挂载点，首次挂载返回 `{leaseId, epoch, groupId, caps, snapshot}`。租约绑定 profile generation、运行代次、原生窗口和挂载代次，仅驻内存。一次挂载幂等。 |
| apply | `{leaseId,epoch,requestId,baseRevision,action}` | 按 requestId 去重，校验对象所有者和版本，返回 `{accepted,revision,operationId?}`。接收不代表加载、移动或取消完成。 |
| snapshot / release | `{leaseId,epoch}` | 前者返回权威投影，后者幂等释放挂载、监听和输入权。React 重挂、窗口切换或组件卸载均保留网页和下载。 |
| 定向事件 `browser://change` | `{epoch,groupId,revision,tabId?,navId?,kind,delta}` | 按目标壳 WebView 投递，禁止全窗广播。挂载时先订阅、再读快照，旧 epoch、旧导航、重复 revision 丢弃，发现跳号重读。退出先撤销租约再清理回调。 |

所有字段用 camelCase，实例 ID 为不可预测字符串，序号为安全整数，时间用 UTC 毫秒。标签状态为 `{id,order,pinned,title,committedUrl:string|null,navId,phase,canGoBack,canGoForward,zoom,error?}`。页面阶段为 `blank | deferred | loading | ready | stopped | failed | crashed`。重定向不另开页。命令仅在对应阶段可用。每次导航产生新代次，停止或新导航立刻废弃旧结果。引擎不提供导航标识时为加载操作串行配对，无法确认归属的完成事件只触发原生状态重读。

- 页面动作含 `create`、`select`、`move`、`pin`、`navigate{tabId,url}`、`back/forward/reload/stop/close{tabId}`、`find{tabId,text,direction}`、`zoom{tabId,delta|reset}`。用户输入先由浏览器地址栏识别，Core 只接受重新验证的绝对 HTTP(S) URL。
- 窗口动作含 `transfer.prepare{tabIds,target}`、`transfer.ready/abort{transferId}`。窗口和屏幕坐标由壳提供，`layout{rect,visible,layoutSeq}` 走仅壳可用的通道，使用独立序号，不与快速下载进度竞争写版本。
- 下载动作含 `download.choose{offerId}`、`download.pause/resume/cancel{taskId}`、`download.answer{decisionId,choice}`。只有原生下载事件或明确的链接另存操作能产生限时 offer。下载有独立任务版本，页面释放后仍可列举。网络设置以 `network.read/write` 映射 §6，清站点数据必须经本窗确认。
- 错误统一为 `{code,retryable,detailId?}`，覆盖 `UNAVAILABLE`、`STALE_OWNER`、`UNSUPPORTED`、`INVALID_URL`、`POLICY_DENIED`、`PROXY_FAILED`、`TLS_FAILED`、`TIMEOUT`、`CANCELLED`、`STORAGE_FAILED`、`SOURCE_CHANGED`、`INTEGRITY_FAILED`。不把 URL 参数和原生异常直接写入日志或国际化文案。用户取消不显示故障警告。

### 5.2 数据与命令

`browser_apply` 的动作是 Rust 枚举与 TS 判别联合。`library.read/apply`、`history.read/remove/clear`、`siteData.clear`、`session.restore/defer/discard`、`preferences.read/write` 与 `network.read/write` 各校验字段、权限和原目标。读取支持分页游标和上限。写入携带预期版本，冲突时重读再应用仍有效的动作。Core 在引擎真实提交后才把地址写入历史和会话，另按 §8 保存页组结构变化。本地文件通过 `local.open{grantId}` 独立准入。设置面板和未挂载浏览器的其他可信壳用窄接口 `browser_preferences_read` 和 `browser_preferences_write` 调用同一服务，权限按来源限制，更新时仅定向通知偏好版本变更。链接调用方只读打开方式，无权读取历史或代理凭据。

存储写入串行事务化。UI 线程不阻塞等待磁盘或网络，不持锁跨线程等待壳回调。操作超时和视图关闭时取消未完成请求，关页与退出先完成必要检查点，写入失败允许重试或明确放弃。退出撤销租约并清理订阅，旧实例不能覆盖新状态。

<a id="platforms"></a>
## 6. 三端系统 WebView 与网络

### 6.1 平台探测先于功能开发

以下是候选原生实现和待验证假设。仓库 [Cargo 配置](../src-tauri/Cargo.toml) 使用 Tauri 2.12.0、vendored Wry 0.57.0。优先通过 Core 的平台适配器直接创建独立原生视图，统一成内部 `WebSurfaceDriver`。使用 Wry 辅助时逐端检查实际初始化，不能假设不给 `ipc_handler` 就没有注入。例如 [GTK 实现](../src-tauri/vendor/wry/src/webkitgtk/mod.rs) 仍有 `window.ipc` 初始化。网页不走 Tauri 自动创建的顶层应用 WebView。

| 平台 | 拟用适配与验证要点 | 无法保证时 |
|---|---|---|
| Windows x64 | WebView2 独立 Environment、用户资料目录和子 HWND。用控制器导航事件、历史、标题、进程失败、权限和 DownloadStarting。移动时更新父窗口、DPI、裁切和焦点。按环境固定代理参数，区分系统代理、回环默认例外和强制直连。 | 运行时缺失提示安装 WebView2。参数冲突不得借用主壳目录。当前环境不能建立安全路由时阻止对应导航。 |
| macOS arm64 / x64 | 用 WKWebView、独立 WKWebViewConfiguration、WKWebsiteDataStore、导航与 UI delegate，主线程迁移 NSView。14+ 探测独立持久 store 标识及按 store 的代理配置。核对红绿灯、坐标翻转和焦点。 | [Wry 的代理与数据存储说明](../src-tauri/vendor/wry/src/lib.rs) 要求相应能力在 macOS 14+，代理还需相应特性。Core 最低 10.15 不变。旧系统先探测非持久独立 store，并逐路由验证。无法控制出口时仅提供本地收藏、历史及显式系统打开，不把系统默认代理当直连。 |
| Linux x64 | WebKitGTK 独立网站数据管理器、WebContext、UserContentManager 和 GTK 容器，设定 Custom 或 NoProxy。通过原生策略、下载、查找和进程信号观察结果。Tauri 宿主用 GTK Overlay/Fixed，分别验证 X11、Wayland、缩放、输入法与重新挂载。 | 不依赖仅支持 X11 的原始子窗口路径。不共享默认上下文，缺少必要运行库或隔离失败显示具体原因与解决建议。 |

`caps` 至少包含 `isolated`、`routes`、`persistentSites`、`liveMove`、`find`、`downloadKinds` 和不可用原因。缺少可选能力只限制相关操作。没有隔离、可信地址显示、下载拦截或当前网络策略保证时不给站点发请求。支持基线上的三端都要跑通导航、搜索、切窗、可恢复文件下载和确认恢复。针对旧系统的受限提示不能替代基线成功证据。系统组件由 OS 更新，帮助页展示实际引擎版本和受限功能。

### 6.2 统一出口

- 复用 [ReferenceRateNetworkSettings](../src/components/plugins/ReferenceRateNetworkSettings.tsx) 的 `createModuleNetworkStore` 与 `AppProxyPanel` 组合，抽出可注入网络操作的宿主控件。新建网页配置默认 `none`，保留已有有效配置，`app` 跟随设置，`custom` 只改浏览器持久配置，`none` 绕过系统和环境代理。将 `ModuleNetworkConfig` 和 `plugin::network::resolve` 的通用解析逻辑提取为中立服务，模块与浏览器分开读写各自配置，共用 [resolve_strict_with_db](../src-tauri/src/proxy/mod.rs)，支持手工与会话代理，密码只用 Vault 引用。用户可测试、重试和恢复默认。
- 首次访问、恢复、续传、应用网络配置变化时向 Core 获取有效路由。网页、子资源、重定向、搜索、WebSocket、后台请求和下载遵从同一选择。显式代理使用引擎代理接口或受限的本机转发适配处理 HTTP CONNECT / SOCKS5 和鉴权。转发仅限当前用户的临时授权连接，无公开监听、无 TLS 解密，关闭时销毁。不能阻止代理绕行、未经授权使用或旁路网络时，禁用相关能力或阻止本次访问。
- 直连必须显式关掉引擎系统代理和下载客户端自动代理。当前配置缺凭据、Vault 锁定、代理失败时停止、保留输入并提供「检查代理」「重试」。不自动改直连或打开外部浏览器。显式外部打开提示使用系统浏览器自己的网络与登录状态。
- 切换时先阻止旧出口新请求，冻结后台工作并暂停下载。需要重建引擎环境时提示会影响的窗口与表单，浏览器内取消保留原设置。全局设置已变化则保持阻断直至适用新策略。新路由就绪后才恢复允许的请求，进程退出清理旧环境和网络连接。

<a id="downloads"></a>
## 7. 下载任务

**先确定任务归属再落盘。** 页面通过链接、Content-Disposition 或「链接另存为」发起下载。Core 拦截引擎默认保存，记录原生响应来源、请求方法、引擎上下文、建议文件名、长度、验证器和可用校验信息。用户在原窗口选择保存位置。取消选择立即终止对应请求，不创建任务或用户文件。来自网页的文件名只作建议，剥离目录、保留设备名和异常字符。任何覆盖都要单独确认，保留原文件到最后一步。

| 来源 | 传输方式 | 无法继续时 |
|---|---|---|
| 普通可重放 HTTP(S) GET | 优先使用可控制的原生传输。显式链接另存可从头通过浏览器专用下载客户端发起。接管已有响应时先确认原读流停止，避免重复下载。 | 有强验证器及 Range 支持时允许跨重启续传。无验证器、服务端忽略 Range 或内容变更时明确告知需重新下载。 |
| 依赖登录、短效 URL 或站点策略的 GET | 使用当前站点数据分区与原生下载对象。仅在引擎可安全恢复相同身份、资源和范围时允许重启续传。Cookie、Authorization 和 Referer 不导出到 renderer、命令参数或任务日志。 | 身份过期显示「回到网站重新授权」。无法确认同一资源时保留旧文件，重新授权后走显式重新下载。 |
| POST、一次性生成、blob 流 | 引擎能纳入同一任务、取消和校验流程时仅使用原响应。无可重放源时在保存前说明中断后需要返回网站重新生成。 | 禁止模拟 GET 或自动重提表单。平台无法纳入受管流程时在写盘前拦截并提示原因，提供返回网站的动作。 |

- **去重与生命周期**　以 profile、站点分区、资源身份和目标文件预留去重。相同资源重复触发定位已有任务，目标冲突由用户选新名称或明确处理。任务由原生服务持有，网页关闭、切换侧栏、并回或 renderer 重载都不取消。需要原生上下文的任务单独持有最小保活引用，不能依赖可见标签。关闭面板再次打开从快照与事件恢复。主窗状态栏显示在途数，点击定位下载面板。
- **状态反馈**　`choosing → connecting → downloading → verifying → completed`，另有 `pausing / paused / cancelling / cancelled / failed / needsSource / restartRequired`。连接开始就显示已收字节，已知总量同时显示总量和百分比，未知时显示不确定进度。错误注明下一步。暂停、取消先中断请求并等待写端退出再确认。暂停保留可用分片，取消终止任务并提供清理分片的选择，清理失败可重试。进入不可中断的原子提交时禁用取消并说明。成功后可显示所在文件夹，不自动运行文件。
- **持久化与恢复**　按 taskId 将路由版本、可恢复来源、去重键、文件授权、强 ETag、字节数、预期总量、校验类型和值、阶段及更新时间写入受保护的本机日志。退出应用先暂停并同步刷盘。重启仅列出可继续或需要重新授权的任务，明确点击「继续」才联网。重读文件长度、身份和目标授权，防止路径替换、链接跳转及同名竞争。恢复时使用当前有效代理，显示变更。
- **续传正确性**　只对相同资源和字节表示追加。以实际安全前缀长度 N 请求 Range 与 If-Range。206 必须验证 Content-Range 起点为 N、终点、总量、段长度及响应身份。200 表示重新开始，明确告知并从新分片写入。416 仅在完整长度和期望摘要均验证一致时转校验，否则提示重下。错误范围、编码变化、短读、校验失败、磁盘已满均不得覆盖成品。
- **发布**　分片使用目标同一文件系统中的受控临时文件。验证所有可用且作用于相同字节表示的服务端摘要或用户给定摘要，缺少可信摘要时只显示长度核对和实际摘要。刷盘后复核授权、目录和原文件身份，原子发布并保留平台下载来源标记。崩溃恢复区分已发布与待提交，不能重复替换。复用 [模块下载](../src-tauri/src/plugin/download.rs) 的纯解析、取消测试和文件预留模式，独立日志及大小策略，不影响模块包签名验证。

## 8. 重启恢复、存储与清理

### 8.1 恢复是用户主动操作

1. 已提交的可恢复导航、页组变更、排序、固定、关闭和活动页变化触发版本化检查点。每次只提交完整的一代，正常退出刷盘，异常退出取最近一次有效提交。记录 `{schema:1,generation,cleanExit,groups:[{id,activeId,tabs:[{id,url,title,pinned,zoom}]}],lastGroupId}`，数组即顺序。跨进程启动重建新句柄和授权。
2. 启动 Taomni 保留原启动规则。第一次进入浏览器只读本地资料，显示「恢复上次打开的 N 个标签页？」。不提前创建会联网的视图、激活旧站点后台任务、解析站名、拉图标、自动搜索或续传。没有有效记录时直接显示新标签页。用户主动访问新网址仅触发该次访问。首次启动站点分区可能唤醒旧站点的后台网络，平台适配必须在开放出口前验证这一点。无法阻止后台访问的引擎需禁用相应后台能力，仍无法保证时使用独立临时分区并标明登录限制。
3. 点击「恢复 N 个标签页」才加载上次活动页。其他页置为 `deferred`，选中后分别访问。重启时将此前各窗口的页组依主窗、其余窗口创建顺序合并到当前窗，保留各组内部顺序、固定标记及全局最后的活动页，不在启动时突然弹出多个窗口。手动恢复前已开的新页保留，重复点击按 generation 去重。
4. 「暂不恢复」保留本地入口，可经「更多 → 恢复上次会话」再取回。上次待恢复集与本次检查点分开保存，空页或暂不恢复不会覆盖上次记录。最多保留一代待恢复集和一代工作集，若又有未处理的上次记录，重启时按原页 ID 合并去重。显式关闭的页不自动复活。明确丢弃、成功消费或清除会话后撤销旧恢复入口。
5. 仅保存允许重访的已提交 HTTP(S) GET，不序列化 POST、请求头、口令、页面 DOM、表单值、一次性认证回调、下载签名地址和内存导航栈。敏感或无法判定能否重访的条目列为不可恢复，展示原因并支持重新输入。历史、最近关闭和收藏沿用 URL 校验，敏感地址不得隐式保存。恢复失败逐页报错，不影响其他页。坏记录隔离、保留可读条目，新版 schema 不回写覆盖。

### 8.2 数据边界

浏览器按 Core profile 管理。使用 `resolved_app_data_dir`，资料库写入现有主库，站点状态、历史和续传信息物理分离。

| 内容 | 保存位置和所有者 | 备份与清除 |
|---|---|---|
| 收藏、链接方式、搜索偏好、浏览器代理及本地 HTML 策略 | `taomni.db` 增量建表 `browser_bookmarks(id,title,url,created_at)` 和 `browser_preferences(schema_version,revision,link_target,search_template,network,local_html)`。`link_target` 仅允许 `internal / system`，缺省为 `internal`。`network` 只存模式、自定义配置和密码引用，`local_html` 不存运行期授权 | 随主库一致性快照。提示收藏会进入备份，禁止存含凭据的地址。恢复后缺少凭据要求重配，不改直连 |
| 历史、最近关闭、会话检查点 | `<app-data>/browser/private/browsing.sqlite` | 仅本机，跨普通重启保留。支持分类清除。排除于所有备份范围 |
| 网站数据、缓存 | `<app-data>/browser/sites/<profile-id>/` 或按 profile 绑定的 WKWebsiteDataStore UUID。独立于壳 | 不进备份。清除前说明退出登录、受影响页面和任务。删除本 profile 的 OS store，失败保留清理标识供重试 |
| 下载记录、分片、成品 | `<app-data>/browser/private/downloads/` 的任务日志。临时分片与成品分离，成品保存在用户选择的位置 | 日志、分片、下载内容均不随浏览器备份。删除记录不删成品。清理仅针对身份校验通过的本任务分片 |

私有存储限制为本用户访问，敏感 URL 与恢复凭据通过受保护的本机密钥加密，密钥不可用时阻止保存敏感字段并显示无法恢复原因。站点存储使用系统专有接口。历史按提交时间保留最近 30×24 小时，启动、写入时清理，读取、联想和分页均按 UTC 截止时间过滤，运行中跨日再清理。历史可随时删除，清空同步清除历史联想和最近关闭记录，保留用户收藏、未关闭的页、独立恢复列表、网站登录和下载。确认框明示可另选清除恢复列表、清站点数据或移除下载记录。各入口均显示实际范围，部分清理失败明确列出未完成项并可重试。清除时先更新删除代次再回收旧文件，避免旧回调重新写回。日志和诊断默认只含随机 ID、阶段与错误码。

更新、回滚、Vault 锁定和退出先禁止新操作，排空网络与任务，保存检查点，撤销窗口和权限。Vault 锁定需立即遮住网页，依赖凭据的访问中止，解锁后用户重试。迁移通过事务新增表，不导入手机远控或系统浏览数据。回滚不得用旧版引擎盲开不兼容资料。恢复备份时撤销旧 profile 的会话授权，不复用旧恢复任务或自动打开历史页面。旧备份无新增表时幂等建立空表。

## 9. UI 规范符合性

以 [UI-STANDARD](ui-standard/UI-STANDARD.md)、[ENFORCEMENT](ui-standard/ENFORCEMENT.md) 和 [macOS 矩阵](../.agents/skills/qa-ui-auto/references/macos-ui-compatibility.md) 为准。使用 `src/components/ui/` 的 Button、IconButton、Modal、AnchoredMenu、Tooltip、Toast 等，本窗 `src/lib/appDialogs.tsx`、共享 MenuSurface、主题令牌和 `useT`。壳与浏览器共用现有 React。

| 表面 | 规则 ID 与必须观察的结果 |
|---|---|
| 主导航、网页标签、面板 | UI-TAB-01/02/03/04/05/06、UI-PNL-03/04/08、UI-DND-05。可纯键盘切换、关闭、移出、并回，提供溢出和拖动等价命令。 |
| 地址、搜索、图标、列表 | UI-INP-01/02/03/06/07、UI-ICO-03/05、UI-CTL-01、UI-TIP-02、UI-LST-02/03/04/07、UI-A11Y-02。可访问名称、校验、IME、长网址、空列表和无结果均可辨。 |
| 控件与反馈 | UI-BTN-03/04、UI-FBK-02/03/04/05/08、UI-FRM-04/05、UI-SRF-01/02/04/05、UI-PAT-09/12/14/15。忙碌防重复、失败可复制并重试，按钮不被网页盖住。 |
| 菜单、确认与文件 | UI-MNU-01/02/03/04/08/09/10、UI-POP-03、UI-DLG-04/06/07/10/12、UI-DST-01/02/05、UI-OTH-03/04。绑定原目标，危险操作默认取消、逐层 Esc、焦点返回。 |
| 多窗、键盘和外观 | UI-WIN-01/02/03/05、UI-FOC-02/04、UI-KEY-01/02/03/04/05/07、UI-PLAT-01、UI-ZOOM-01/02/03、UI-FND-03a/03c/08b/13/14、UI-I18N-01/04。主题、字号和中英文跟随设置，控件可聚焦且命中区至少 24×24，缩放仅影响当前页。 |

§9 已有 EXC-NATIVE 仅用于系统装饰和选择器，EXC-REMOTE 保留终端 Control 信号。第三方站点内容按原样呈现。若平台强制使用原生网页菜单、查找或离开确认，实施时将对应平台、具体操作、替代入口及证据登记到 §9（建议 ID `EXC-BROWSER-CONTENT`）。目前未新增例外，地址栏、权限决策和下载面板不能套用内容例外。

<a id="decisions"></a>
## 10. 决策记录

产品问题已一次收齐，最后一轮答复为「1A、2C、3A」。以下选择可直接指导实现。原生能力、体积和登录保持效果由实测确定。

| ID 与问题 | 结论、理由及取舍 | 状态与依据 | 验收、任务与验证 |
|---|---|---|---|
| DEC-01 首版范围 | 覆盖日常浏览、搜索、下载、会话恢复。轻量查看器开发量较小，但无法支持中断续传及多页工作。 | 用户已定，首轮指定日常替代场景 | AC-02、AC-05、AC-07 · TASK-02、TASK-03、TASK-07 · V-02、V-05、V-07 |
| DEC-02 所有者与引擎 | 系统 WebView 随 Core 集成，按能力展示限制。独立发布的便利让位于无需安装、统一打开 HTML 和较小包体。 | 用户已定，先选独立插件和系统引擎，询问体积后明确改为 Core，保留系统引擎。§2 的数字待实测 | AC-03、AC-06、AC-12 · TASK-01、TASK-08 · V-03、V-06、V-12 |
| DEC-03 入口与双窗 | 采用 [工作台 v2](desktop-browser/workspace-v2.drawio.png) 和 [标签操作 v2](desktop-browser/actions-v2.drawio.png)，浏览器在 Explorer 正上方，支持整组切窗、单页移出及并回。以跨窗所有权管理换取同时看不同页面。 | 用户已定，反馈要求主窗和独立窗都要、增加左栏入口并选择整组优先。[布局 v1](desktop-browser/layouts-v1.drawio.png) 已替代，工具面板和菜单沿用工程惯例 | AC-01、AC-04、AC-11 · TASK-03、TASK-04 · V-01、V-04、V-11 |
| DEC-04 恢复时机 | 重启先显示 [恢复提示 v2](desktop-browser/actions-v2.drawio.png)，用户点击后才访问，增加一次操作以避免未经选择访问旧站。 | 用户已定，选择主动恢复 | AC-05 · TASK-02、TASK-04 · V-05 |
| DEC-05 HTML 迁移 | 在浏览器开发批次删除旧查看器，移入源码、设备、控制台、联网授权。仅保留阅读会损失原有编辑和调试能力。 | 用户已定，1A，采纳 [HTML v2 A](desktop-browser/local-html-v2.drawio.png) 并细化到 [v3](desktop-browser/html-settings-v3.drawio.png)。本轮只设计 | AC-08 · TASK-06 · V-08 |
| DEC-06 普通网页链接 | 默认内置，设置切换，右键单次指定。比固定打开方式多维护一组调用点和菜单，允许临时借用系统登录环境。 | 用户已定，2C，[设置 v3](desktop-browser/html-settings-v3.drawio.png) | AC-09 · TASK-05 · V-09 |
| DEC-07 本地资料 | 本机保留网站允许的登录态，提供收藏及 30 天历史，可手动清理。减少重复登录，限制本地留存和备份范围。 | 用户已定，3A，[设置 v3](desktop-browser/html-settings-v3.drawio.png)。登录态和历史不进入备份 | AC-10 · TASK-02、TASK-03 · V-10 |
| DEC-08 搜索与恢复细节 | 默认 Bing，可更换。确认恢复后各组并入当前窗，只加载上次活动页。保留各组内部顺序，减少启动请求和突然弹窗，原窗口布局不重建。 | agent 自决，沿用 Notepad 默认搜索引擎和 §8 主动访问原则 | AC-02、AC-05 · TASK-02、TASK-03、TASK-04 · V-02、V-05 |

<a id="tasks"></a>
## 11. 实施顺序与交接

先从 TASK-01 的最小原生验证和改前基线开始。下列路径相对工程根，`browser/` 相关文件均为拟新增。所有任务在开发时同步补本层测试与对应的可执行用例，TASK-08 汇总验证。任务号表示交付依赖，不单独发布半成品。

| 任务和依赖 | 负责路径、输入与产出 | 完成条件 |
|---|---|---|
| TASK-01 原生可行性和基线，无前置 | 据 §4、§6、§7 拟建 `src-tauri/src/browser/{driver,platform,network}/` 和按目标编译的 Cargo 依赖。记录改前窗口、HTML、代理、启动及压缩包基线。用受控站验证隔离、代理和直连、焦点裁切、重新挂载、登录分区、启动无旧站请求、下载拦截与取消，按平台交付 `caps` 和受限原因。 | AC-03、AC-06、AC-12 · V-03、V-06、V-12。凡涉及原生或网络的验证进 GitHub 工作流 |
| TASK-02 权威状态与资料，依赖 TASK-01 契约 | 在 `src-tauri/src/browser/{session,store,policy}`、`src-tauri/src/commands/`、`session/db.rs`、`backup/` 落实 §5、§8。在 `src/lib/ipc/browser.ts`、`src/stubs/commands/browser.ts` 同步类型、事件、迟到与失败模拟。覆盖旧库升级、幂等、撤销、恢复、清理及备份排除。 | AC-03、AC-05、AC-10 · V-03、V-05、V-10。交付稳定事件和迁移夹具 |
| TASK-03 入口与浏览交互，依赖 TASK-01、TASK-02 | 按 §1、§3、§9 修改 `src/stores/app/{types,tabSurface}.ts`、`PrimaryNavigationRail`、`MainLayoutView`、`ControlBar`、`ToolsPanel`、`menubar/commands.ts`、`nativeAppMenu.ts`、`layouts/main/{commandActions,usePlatformShortcuts,useMainMenuBridge}.ts`。新建 `src/components/browser/` 及本窗 store，接入地址、标签、收藏历史、查找、设置、反馈、翻译和原生遮挡。 | AC-01、AC-02、AC-10、AC-11 · V-01、V-02、V-10、V-11。Core-only 首次进入可用，无重复命令 |
| TASK-04 独立窗与恢复，依赖 TASK-02、TASK-03 | `src/App.tsx`、`src/lib/detachedSession.ts`、`src-tauri/src/windowing/mod.rs`、`src-tauri/capabilities/`、`browser/session` 按 §4、§8 实现两阶段交接、故障回退、退出协调和恢复卡。主窗、独立窗和全局退出仅一处决定页组归属。 | AC-04、AC-05、AC-11 · V-04、V-05、V-11。窗口关闭和超时不丢页，重启前后不擅自联网 |
| TASK-05 统一链接，依赖 TASK-02、TASK-03，联调 TASK-04 | 按 §3.4 完成 `openWebLink`、`src/components/settings/{settingsSearch.ts,panel/SettingsPanelView.tsx}`、各调用点和 Mail 可选宿主映射。保留系统打开、外部授权、终端与编辑器原手势。覆盖旧版和新版 Mail 组合。 | AC-09、AC-11 · V-09、V-11。触发一次只打开一次，偏好持久生效 |
| TASK-06 HTML 整体切换，依赖 TASK-02 至 TASK-05 | 按 [迁移清单](desktop-browser/html-migration.md) 同时完成本地标签、授权、文件路由、旧会话导入、设置、旧查看器与命令删除。保留共享资源、测试和非 HTML 调用方。入口与删除同一改动交付。 | AC-03、AC-08、AC-09 · V-03、V-08、V-09。无双实现或插件安装分支 |
| TASK-07 下载，依赖 TASK-01、TASK-02，与 TASK-03、TASK-04 联调 | `src-tauri/src/browser/download/` 与 `src/components/browser/downloads/` 按 §7 完成引擎接管、任务日志、原生保存、状态栏、跨窗进度、取消、恢复和发布。共享纯解析逻辑需保留模块下载回归。 | AC-06、AC-07 · V-06、V-07。对照网络、分片和最终成品验证 |
| TASK-08 集成和发布前核验，依赖上述任务 | [验证计划](desktop-browser/verification.md) 所列用例、`qa-ui-auto-tests/ci/`、兼容契约、Core-only 选择及签名 Mail 适配。汇总三端能力表、证据路径和升级前后体积实测。 | AC-01 至 AC-12 · V-01 至 V-12。缺口按平台和版本列明，不能把规划或跳过记为通过 |

### 11.1 风险与回退

- 系统引擎对站点分区、网络路由、下载取消、控件遮挡与跨窗迁移的支持差异最大。优先验证最小闭环。缺少单项能力按 §6 限制，支持基线上关键路径失败则修复后再发布。不能通过复用壳权限、放开全局 CSP 或直接联网解决。
- 新命令、状态、组件和测试按职责拆分，遵循 [AGENTS.md](../AGENTS.md) 体量上限。已有超长文件只保留委派并同步提取职责。同步维护 [兼容契约](../scripts/refactor-contracts.mjs)、基线及 Core-only 选择。无需改变插件安装、卸载、版本租约和手机远控。
- 升级前后用同一份脱敏夹具验证。新存储使用版本化独立表和目录。写入失败保留原数据与重试入口。需撤回时整批回退浏览器、HTML 路由与删除改动，恢复匹配版本的壳和原生命令。旧版本忽略独立新数据，禁止自动清空、自动联网或覆盖分片。用户下载成品和已保存文档不随回退删除。
