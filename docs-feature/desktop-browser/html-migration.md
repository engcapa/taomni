# 本地 HTML 迁移与旧实现删除清单

对应 [主设计](../desktop-browser-design.md#links) DEC-05、DEC-06 和 TASK-06，验收见 [AC-08、AC-09 与 V-08、V-09](verification.md#test-cases)。本轮仅设计，现有代码继续运行。**开发内置浏览器时在同一改动切换所有应用内 HTML 预览入口、移植所需能力并删除旧代码。** Core-only 具备全部本地能力，不依赖插件安装、可用性检测或网络。

[本地文件与设置 v3，可用 draw.io 直接编辑](html-settings-v3.drawio.png) 采用 [v2 的 A 方案](local-html-v2.drawio.png)。网页标签与本地标签共用窗口、排序、地址区和菜单。本地标签有独立的文件授权、源码和脚本策略，在线引擎不可用时仍能预览本地文件。标题与地址区持续显示「本地文件」和只读路径，隐藏资源令牌。用户要访问网址时新建网页标签。

## 1. 从用户动作到唯一标签

| 入口与现状 | 切换后的路由和保留项 |
|---|---|
| [openFile](../../src/lib/openFile/index.ts) 对每个 scope 排队，优先委派工作区，后面还有 Explorer 和普通 viewer 分支 | 保留排队、路径与所有者检查、`stillCurrent`、文件关联和最近文件规则。在通用分支完成模式解析后、写入任何 viewer 标签前，将实际选择 HTML 预览的结果送到新服务 `src/lib/browser/openLocalHtml.ts`。大小写不敏感识别 `.html / .htm`，扩展名只决定候选类型。 |
| [工作区直开](../../src/components/editor/workspace/documents/workspaceOpenService.ts) 按显式选择、会话覆盖和未保存草稿保护调用 `resolveEditor` | 在决策结果为 HTML 预览且请求仍有效时调用同一服务，优先于创建 entry、分栏或改变活动组。为结果联合添加已转交浏览器的分支，返回稳定浏览器标签引用，更新调用者和最近文件记录，禁止把它当工作区 `viewId` 定位。失败、取消、过期不写布局和最近记录。 |
| Explorer 双击、回车、右键、预览窗格「打开」、最近文件、文件关联、Markdown 导出后「在 Taomni 中打开」 | 统一走上述分派。重复打开同一规范路径及同一访问身份时激活原标签，必要时前置其独立窗。保留原 Explorer 选中项、目录和历史。普通网页链接的「系统浏览器」偏好不改变文件关联。 |
| [Explorer 被动缩略图](../../src/components/explorer/preview/HtmlThumbnail.tsx) | 选择文件只显示净化后的静态缩略图。将渲染实现收归浏览器本地组件，保留 DOMPurify、禁止活动引用、严格 CSP、空 sandbox 和无 referrer。无脚本、无网络、无完整预览会话。明确打开才创建标签。 |
| 源码、Notepad、工作区代码编辑、系统应用 | 保留显式编辑、行列定位、已有用户关联、替代打开及系统文件操作。工作区「编辑」传显式代码或源码编辑意图，防止再进入预览分支。现有未保存编辑器优先激活或征得用户选择，不销毁草稿。 |
| [SFTP 和邮件临时文件](../../src/lib/fileOpenTemp.ts) | 沿用 `openTemporaryFile` 的去重、临时所有权和 `remote-temp / mail-attachment` 只读原因。正文和其他临时副本无权访问。授予文件自身及确属本附件的资源，不能以共享临时目录为根。关闭末个持有者后释放。下载失败按队列保留可续传分片，路由失败允许重试已注册的副本，打开授权单独撤销。不得写入历史、最近文件、书签或可恢复列表。 |

OpenFile 和工作区两个入口共用一份类型判定与一次打开事务。输入为规范文档键、原始路径、来源、只读原因、请求 ID、可选工作区代次和有效性信号。Rust 在授权时重新核实原始路径与文件身份，不能只检查前端规范化后的结果。请求在排队、授权、接管前后均复核有效性，迟到的结果立即回收。返回 `opened / reused / stale / cancelled / failed` 和相应的标签 ID 或错误。远程网站、文档脚本、未经授权的窗口均不能把任意路径转成打开请求。

## 2. 本地标签的操作与状态

| 操作 | 可见行为、失败与恢复 |
|---|---|
| 打开、刷新 | 显示加载、文件名、脚本和联网状态。只渲染磁盘已保存内容。加载超过现有 15 秒出现重试、在 Explorer 中定位和显式系统打开。失败说明缺失、无权、类型、超限或编码原因，保留草稿和原文件。脚本关闭时仍有受控的就绪信号。 |
| 预览 / 分栏 | 默认预览。分栏复用 `src/stores/documentStore.ts`、`EditorSurface` 和 CodeMirror HTML 支持。左侧显示入口文档，右侧显示预览。相对链接进入另一文件时明确标识预览的实际路径，提供回到入口文件。源码始终绑定原文档，保存后回到入口文件。窄窗允许在两栏间切换，切换不销毁编辑状态。 |
| 编辑、保存并刷新 | 脏状态提示「预览显示磁盘上已保存的版本」。使用当前文档版本、hash、mtime、编码、BOM、换行和冲突处理，成功再换令牌刷新。失败保留草稿，不写旧版本。只读副本可看源码，禁用保存和转工作区编辑并展示原因。关闭、重开、退出沿用保存、放弃、取消的决定。 |
| 后退、前进、设备、缩放 | 按标签保存已核准的相对路径和片段，后退后新跳转截掉前进段。失效项可回到入口。保留桌面自适应、平板 768、手机 390 CSS px 和原分档 50%–200% 缩放，100% 复位。狭窄容器只在预览区滚动。源码输入和 IME 不触发预览缩放。 |
| 控制台 | 按标签记录 log、info、warn、error 和资源拦截原因，纯文本、限制单条长度、最多保留最近 300 条，可展开、清空和关闭。刷新、撤权、关页清空，永不进入备份和应用日志。 |
| 本次允许网络 / 阻止网络 | 首次打开总是阻止。沿用 `block` 下主动点按钮才开启，`ask` 下还需本窗危险确认。展示当前代理来源和可撤销入口。只对当前文档标签授权。撤销立即取消网络、关闭旧资源会话并以离线状态刷新。代理失败可重试，禁止回退直连。 |
| 移出、并回、重启 | 窗口间仅接管文档引用、选择、设备、缩放和分栏状态。目标重新核验文件身份并默认阻止网络。旧授权、弹窗和资源令牌不能继承。重建本地预览会重跑允许的脚本，提交转移前说明。跨窗无法安全接管未保存源码时先让用户保存或取消，原窗在成功前保持可用。重启时本地项只显示待重新打开卡，按项明确打开才重新授权和运行脚本。 |

本地标签只持有一个可写文档所有者。其他窗口显式编辑同一文档时优先定位原编辑器，不能依赖不同 WebView 各自的 Zustand store 保持同步。转移提交前保留原文档引用和未保存保护，提交失败恢复源焦点。只读用途可显示已保存版本，并标明另有未保存编辑。文件替换、工作区关闭或临时副本失效后旧授权不可重新使用。

## 3. 浏览器内部的文件边界

1. 受信文件入口调用新增 `browser_local_grant`，Core 按本地打开权限、调用窗口、profile、来源及原文件身份签发短时一次性 `grantId`。`browser_request_open(local)` 交给唯一页组后由 `browser_apply(local.open)` 消费。以 `tabId + owner + epoch + documentGeneration` 管理资源会话，分开文件授权和渲染令牌。关闭、锁定、取消、重试、权限收紧和切窗使旧代失效。请求前后复核代次，阻止旧内容重新挂载。
2. 入口限定真实普通 HTML 文件，继承 20 MiB HTML 上限。沿用 `ScopedRoot` 固定入口目录，常规文档只读同级和子目录，拒绝父目录、绝对路径、链接及重解析点越界。只服务受控 GET，重新校验路径、文件类型、大小、所有者及当前令牌。保留 256 个活跃预览的现有限额，超限给出关闭其他标签再试的提示。
3. 本地预览用独立、不透明源的 `sandbox="allow-scripts"` 文件 frame 和响应头 CSP，附加 meta CSP、`no-referrer` 和禁用敏感设备权限。禁止 same-origin、顶层导航、弹窗、表单外送及直接网络。脚本关闭时仅带随机 nonce 的宿主最小事件桥运行，用户脚本和事件属性禁用。阻断文档自行导航至未授权来源，不能仅靠点击监听。没有可验证的阻断能力时只显示净化静态内容和源码。在线网站一律使用隔离原生视图。
4. Windows 保留 `http://taomni-preview.localhost` 映射，Linux 保留 `taomni-preview://localhost`，macOS 沿用限定随机端口和令牌的 loopback。自定义协议核对真实 WebView，loopback 校验 Host、路径、方法及内存中活动授权，不能把 HTTP 连接当作有可靠窗口身份。不同功能分开令牌空间，撤销后旧地址不可用。在线网页无此协议和资源权限。
5. 仅在本次授权生效时通过独立的本地 HTML 代理配置和受控 GET 加载资源。保留单资源 32 MiB、会话 128 MiB、重定向校验、时间与并发限制、取消和 CSS/资源改写。每次跳转复核协议、目标及应用保留端点。禁止继承网页 Cookie、登录分区、下载权限及任意网络方法。外部图片加载和点击超链接分开。
6. 监听在挂载提交期安装，核对 `event.source`、当前 frame、令牌、代次、字段上限和消息种类。就绪信号兼容 WKWebView 缺失 load 的情况。脚本可知道本页令牌，因此消息仅能提出请求。外部链接须经本窗确认，明确展示目标、默认打开方式和单次改选，默认焦点取消。只允许一个待决请求，沿用冷却，确认时复核可见性、当前文档和原地址，再调用 [统一分派](../desktop-browser-design.md#links)。取消、换页、隐藏、替换和旧消息不得引发跳转，不能用页内消息授予联网、文件或 IPC 权限。

## 4. 文件、命令与依赖的删除边界

表中为开发时的目标形态。仅改组件名称或保留旧 IPC 转发不满足删除要求。先把原行为写成回归，再迁移必要逻辑、改完所有调用者并删除旧路径。

| 现有位置 | 同批删除或替换 | 必须保留或迁入 |
|---|---|---|
| `src/components/viewer/` | 删除 `HtmlPreview.tsx`、`HtmlPreview.css`、`HtmlPreviewBridge.ts`、`HtmlPreviewSession.ts`、`HtmlPreviewExternalLinkDialog.tsx`，去掉 [ViewerShell](../../src/components/viewer/ViewerShell.tsx) 的 lazy 引用、渲染分支与过期注释 | 迁入拟新增 `src/components/browser/local/` 的文档控制器、隔离 frame、分栏、设备条、控制台和请求确认。迁移 `HtmlPreview.test.tsx`、`HtmlPreviewBridge.test.ts` 的行为断言，移除旧测试入口。保留通用编辑器及其他 viewer |
| `src/lib/openFile/`、`src/components/editor/workspace/documents/` | 删除在 `documentSessions.ts`、`workspaceViewer.ts` 把 HTML 预览实例化为旧 viewer 的路径，清理依赖旧实例的 switch 和回退 | 保留 `classifyFile.ts`、`editorRouting.ts` 对类型和源码可编辑性的识别。旧枚举只用于兼容解析或作分派结果。`workspaceOpenService.ts` 和 `index.ts` 共享 §1 的新去向 |
| `src/components/explorer/preview/` | 移除旧 `HtmlThumbnail.tsx` 的独立实现与导入，`ExplorerPreviewPane.tsx` 改用浏览器被动缩略组件 | `useExplorerPreview.ts` 保留限量读取、取消、过期保护及源码编辑。SVG、文本和 Markdown 预览不变 |
| [前端 IPC](../../src/lib/viewer.ts)、`src/stubs/commands/` | 删除 `ViewerHtmlNetworkOptions`、`viewerHtmlOpen / viewerHtmlClose`、`viewer.ts` 的旧命令、`htmlOpen`、会话表和 `viewerHtmlResources.ts` 旧归属 | 在浏览器客户端、浏览器 stub 和测试中承接模拟路由、错误、脚本开关、资源改写与对象 URL 释放。迁移 `viewer.test.ts` 的有关断言和 `viewerHtmlResources.test.ts` |
| [Rust 命令](../../src-tauri/src/commands/viewer.rs)、[启动注册](../../src-tauri/src/lib.rs) | 删除 `viewer_html_open / viewer_html_close` 定义、匹配列表、handler 注册及对应类型导出。移除 `viewer::register_protocol` 的 HTML 注册职责 | 仅由 `browser::local` 注册一次，命令归浏览器权限。保留模块协议链及 `viewer_markdown_image` 的严格代理 |
| `src-tauri/src/viewer/` | 迁出并删除 `html.rs`、`html_document.rs`、`html_bridge.js`、`html_network_bridge.js`、仅 HTML 所需的 `network_rewrite.rs` 及旧注册表。清理 `mod.rs` 引用和 `temporary.rs` 中的 `super::html::clear()` | `src-tauri/src/browser/local/` 拥有会话、文档重写、桥与资源传输。由 Core 统一关闭资源后再清理临时文件。复用受限文件操作，必要时抽到中立模块，避免 viewer 与浏览器循环依赖 |
| `viewer/network.rs`、[html_loopback.rs](../../src-tauri/src/viewer/html_loopback.rs) | 拆出依赖旧 `Preview` 的 HTML 逻辑和路由，去掉旧 HTML handler。将共享监听器及纯代理解析置于中立位置，调用方通过窄接口接入 | `markdown_images.rs` 仍依赖 `resource_client` 与代理解析。`drawio_frame.rs`、`media_stream.rs` 仍依赖回环地址和各自的服务分支。保留方法、Host 和令牌验证、[Wry 修补](../../src-tauri/vendor/wry/VENDORED.md) 与 `viewer/tests/windows_initialization.rs` |
| 设置、翻译、类型、样式与兼容基线 | [FileOpenSettings](../../src/components/settings/FileOpenSettings.tsx) 原 HTML 策略控件改为直达设置子项。清理旧文案、失效 CSS、指向旧窗口的测试和命令契约 | 文件关联仍可配置。更新 `settingsSearch.ts`、`SettingsPanelView.tsx`、`scripts/refactor-contracts.mjs`、`docs-issue/refactor-p0-p5/baseline-contracts.json` 中实际受影响项和新旧契约差异说明 |

## 5. 升级、设置和验证

- 读取 [文件偏好](../../src/lib/openFile/preferences.ts) 的 `taomni.fileOpen.preferences.v1`，验证 `htmlScripts`（缺省开）、`htmlNetwork`（缺省 block）、`htmlProxyMode`（缺省 app）及 `htmlCustomProxy`。按 profile 一次性迁入 `browser_preferences.local_html`，只迁移 Vault 引用。提交成功再标记已迁移，保留旧键供版本回退，之后新端只有一处写入。损坏字段回到安全默认并显示原因，代理配置缺失时禁止联网。不能将旧 HTML 专用代理套到普通网页。旧入口搜索或重置操作转到同一设置服务。
- [Viewer 恢复](../../src/lib/openFile/useViewerRecovery.ts) 的 `taomni.viewer.tabs.v1`、[Explorer 恢复](../../src/lib/explorer/useExplorerTabRecovery.ts) 及工作区序列化 entry 中的旧 HTML 预览只转换为本机待打开引用。按文档身份去重，事务成功才标记旧项已处理。临时副本跳过。源代码草稿优先走原恢复链。新本地标签单独记录可重新授权的路径引用及视图信息，不进网页 GET 会话。缺文件允许移除或重新定位，启动绝不自动执行作者脚本。
- 完成后检查产品目录、注册表、类型和构建依赖，`HtmlPreview` 旧组件、`viewerHtmlOpen`、`viewerHtmlClose`、`viewer_html_open`、`viewer_html_close` 和旧 viewer 入口应为零。保留类型分类、兼容数据和语义相同的 `html-*` 测试标识。对照原逻辑逐条验证测试、stub 和 [QA 观测器](../../.agents/skills/qa-ui-auto/scripts/qa_ui_auto/html_preview_observation.py)。
- 验收依次检查唯一入口、数据迁移、脚本和网络隔离、文档保存、旧命令消失、跨窗清理和相邻预览。所有关闭与失败路径验证无悬挂令牌、请求、订阅、对象 URL 和孤立临时文件。SFTP 续传队列和可重试副本按既有所有权保留。
