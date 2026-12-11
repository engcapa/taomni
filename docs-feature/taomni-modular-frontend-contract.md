# 官方模块前端接入契约

本页细化模块化设计的 TASK-007。当前实现接入主窗口与模块分离窗口，验证入口为 `TC-MODULES-016/017/018`。这不是 MFA 或其它实际业务已迁出核心的声明；生产 facade 切换、旧数据迁移、全部 G 门仍按实施台账推进。

## 包与入口

- 在 `module.json` 的 `entry.frontend` 声明 `frontend/` 内的相对 ESM 路径；原生宿主入口可以独立声明，至少声明一项。
- `tabs` 声明 `{kind,title}`；kind 在所属 slug 内唯一，打开时同时保存 slug/kind。原有内置 TabKind 不与模块声明混用。
- 默认导出 React 组件，或使用命名导出 `component`。普通函数、class、`memo` 和 `forwardRef` 均可；组件内部的懒加载由模块自己的 Suspense 管理。
- 入口及相对导入文件全部进入官方包和签名 inventory。不能只签入口、额外从远端加载可执行 chunk。
- 原生只从已启用、当前版本且通过完整性校验的受限协议读取文件。打包主窗/分离窗使用自身 `tauri://localhost/__taomni_plugins__/<slug>/<version>/frontend/...`（WebView2 为 http(s) 映射），由每个 app WebView 的 Tauri resource hook 交给同一 registry/路径/hash 验证器；其它核心资源的 body、CSP 和 headers 不改。该同源路径避免 WKWebView 跨两个自定义 scheme 导入 ESM 的真实失败，保持官方前端与核心同权的既有边界。外部 dev server 继续使用 `taomni-plugin` 协议，不回退到 Vite SPA 路径。版本目录不可覆盖，升级换版本；重试/重新激活的 fragment 只改变 ESM identity，不改变验签路径。两条路径均不允许任意文件、query、非前端文件或目录穿越；CORS 不增加 `null`、通配 origin 或 credentials。
- `hello-plugin/frontend/index.js` 与 `messages.js` 是可执行的最小示例。开发预览对 Hello 与 VNC 使用各自的源码入口，原生安装与验签由 GitHub runner 验证。
- 宿主通过可选的 `sandboxedModuleDocuments` 字段声明支持随包签名的 `*.sandbox.html` 前端资源。资源沿用当前版本、路径和哈希校验。响应附带 `Content-Security-Policy: sandbox allow-scripts`，模块文档用自己的 CSP 限制脚本和资源。PowerPoint 通过隔离框架建立 `MessagePort`，旧 API 1 宿主可以加载同一模块包内的脚本入口。
- VNC Client 也声明签名前端入口。它从保存的会话或快速连接取得 typed 会话参数，商店通过 `tabs: []` 隐藏无连接参数的打开动作。核心保留代理、凭据、系统剪贴板、截图与分离交接服务。TC-MODULES-053 核对主窗和分离窗的生产模块路径及绘制，TC-MODULES-054 覆盖 browser 预览的源码入口与启禁。 [VNC 模块构建](../src-tauri/plugins/vnc-client/README.md)

## 共享依赖与组件输入

按钮、分区标签与模态框的共享实现位于 `src-tauri/crates/taomni-plugin-api/frontend/ui/`。模块直接打包这些无平台依赖的组件，向组件传入翻译后的名称，React 与 Portal 使用宿主现有导出。独立前端构建检查组件边界，签名工作流核对所用的组件和样式来源。

文件查看模块可以在清单中声明 `document: {fileKinds, extensions}`。两项都使用无重复的小写 ASCII 名称列表，扩展名省略点号。发布器逐平台比对声明，并将同一份声明写入签名商店目录。核心可在安装前找到支持的文件类型。模块需声明前端入口，具体格式的解析器、UI 和资源归各自的模块包。文档模块使用已有的 `media` 分类值，旧核心仍能读取完整商店目录。新清单的文档声明需要支持此扩展的核心，现有模块沿用 `coreApiVersion: "1"`。

Craft 文档视图可使用 `document.openDocument(trigger)` 请求所属窗口显示系统文件选择器。核心验证所选文件的类型和请求的文档生命周期，按路径打开或激活对应工作区标签。该能力是可选的，模块根据能力是否存在选择桌面或内嵌文件选择流程。TC-TAOFFICE-175～178 验证此入口、同路径激活和保存归属。

Linux 桌面基座在创建第一个 WebKitGTK WebView 前默认关闭 Wasm 的 OMG 优化层，避免 Craft 启动期间 B3 分配失败使 WebProcess 退出。WebAssembly 的基线执行层与 JavaScript JIT 继续启用，`coreApiVersion` 继续使用 1。TC-NATIVE-CORE-001 在纯基座验证 WebAssembly 和本地终端，TC-TAOFFICE-203 验证签名 Excel 的真实画布首次打开和重开。

模块发现、启用及刷新产生的完整验签结果供当前版本的资源读取复用。每次读取都核对实际返回字节的签名哈希，并在返回前检查模块仍启用且版本与验证快照匹配。TC-MODULES-018 验证已启用模块的资源篡改被拒绝，恢复签名原字节后可以重试。

Craft 文档源可携带 `craftRuntimeScope`，将不可变 Wasm 绑定到当前窗口中的模块版本与激活代次。Word、Excel 和 PPT 各自的文档 iframe 使用自己的引擎实例，共享激活范围内首次从签名协议取得的 Wasm Blob。最后一个文档退出后释放引用。没有该字段的宿主按文档读取签名 Wasm。TC-TAOFFICE-180 核对两份 Word 文档和一条 Wasm 资源读取记录。

Word 和 PPT 的桌面文档视图可调用 `document.readSystemFont(family, style?)`。样式为 `regular`、`bold`、`italic` 或 `boldItalic`，省略时选择常规字面。核心按系统字体族匹配，字体集合只返回所选字面。请求样式无对应字面时返回空缓冲区，引擎沿用已有回退。沙盒仅能请求当前文件和其文字脚本的字体计划所列的字面。TC-TAOFFICE-181/182 核对签名引擎注册的系统粗体和缺失字体反馈。

查看器仅向已启用且持有 `fs.readUserFile` 的渲染器传入当前文件的读取操作。核心按当前清单版本与实际扩展名重新检查权限，并拒绝读取应用的配置、数据和缓存目录。关闭文件或停用模块会释放已打开的媒体流。发布器通过 `documentPermissions` 传递文档权限，使旧核心可以继续读取目录中的其他模块。核心逐包验证文档声明和权限。

TaOffice Project 读取 MPX 和 MSPDI，支持以 `.xlsx` 工作簿导出、编辑和导回任务排程。MPP 是仅导出格式，签名宿主在 Windows 上调用已激活的 Microsoft Project 桌面应用生成。核心在用户选定目的地后重新验证源授权，沿用只读副本、应用目录保护和禁止覆盖的规则。TC-TAOFFICE-029、030 和 119 验证工作簿导出和导回、取消及源文件字节。

TaOffice PDF 与 TaOffice Media 声明了独立版本和四个包平台，两者均为纯前端模块。PDF.js、worker、字体和解码资产随 PDF 包签名。媒体模块使用平台 WebView 解码，在 Matroska 设备播放不可用时，通过同一个文档授权准备 MP4 或 WebM 兼容副本。Mediabunny 的发行版本、许可证和前端构建回执随模块交付。模块自身不写入用户文件或持有业务数据，清单中的备份路径和旧表迁移列表均为空。

核心归档查看器支持 ZIP/CBZ、7z、TAR，以及 gzip、bzip2、xz、Zstandard 压缩的 TAR 和单文件。原生命令按条目读取并校验展开范围，在目标目录下暂存结果，校验完成后以禁止覆盖的方式提交。单文件压缩打开一个条目，解压直接生成文件。TC-TAOFFICE-006/009/010/011 覆盖核心归档视图和实际文件字节，TC-TAOFFICE-009 同时进入纯核心崩溃回归。浏览器预览支持常规 USTAR、gzip TAR 和单文件 gzip，TC-TAOFFICE-012 验证 7z 的桌面打开提示。

核心直接依赖 `zip` 9.9.0，启用 `deflate-flate2`。`archive-compat` 回归（TC-TAOFFICE-051/052）分别校验同一 ZIP 中 Stored 成员、Deflate 成员及源包的 SHA-256，并验证取消后恢复。模块包、备份、DeepSeek 附件和 LSP 的 ZIP 路径使用同一核心版本。Windows 上 `tauri-plugin-updater` 2.11.0 仍解析到 `zip` 4.6.1，Windows 专用别名保留它的 Deflate 支持。工作区锁文件中的 Calamine、Excel 宿主及其它 9.x 消费者同步解析到 9.9.0。

本地 Word 查看器通过可选的 `document.saveOriginal` 提交字节。核心用窗口、活动模块版本和同一打开句柄的文件身份与摘要建立租约。模块只提交请求 ID、编辑修订和候选字节。旧模块与非本地来源仍可使用其清单允许的查看和副本接口。Word 清单为原件备份声明 `plugins/taoffice-word/data/document-versions`。已有数据使用 schema 1，首次原路径提交时按文档建立版本目录。TC-TAOFFICE-061/062 覆盖原路径回读和保留冲突草稿，TC-TAOFFICE-021/022 覆盖独立副本与原稿脏状态。

DOCM 和 XLSM 使用同一文档读取契约，传入 `document.readOnly: true`，写入和草稿回调为空。各插件解析格式内容。TC-TAOFFICE-107 至 110 覆盖普通文件入口、原生签名安装与源文件摘要。

TaOffice Image 0.2.0 使用现有文档协议读取本地 PNG/JPEG，并通过 `document.copyExtensions` 协商 `png` 和 `jpg` 副本格式。核心按打开的文件和当前模块版本授权另存，写入时核对目标扩展名并保证目标路径为新文件。普通 PNG/JPEG 浏览仍可在仅装核心的配置中使用。TC-TAOFFICE-126/127 验证显式路由、像素读回和副本结果。Core-only 图片回归继续使用 F-FILEOPEN-1 的既有查看器用例。

Explorer 可向已启用的 TaOffice 前端请求可选的 `createDocument(extension)`。调用只传扩展名，返回 `Uint8Array`，允许同步返回或 Promise。Core 把生成结果交给现有创建命令。该命令的可选 `content` 参数使用字节列表，最大 4 MiB，发布到发起目录中的精确新路径。当前写入权限和普通 `local_create_entry` 调用方式继续适用。TC-TAOFFICE-128/129 验证模块前端、文件创建和工作区路由。仅 Core 的 Explorer 仍由 TC-EXPLORER-013/014 覆盖。

新建对话框订阅完整的模块目录时会读取当前清单。已启用且身份相同的模块继续使用各自的编辑器和文档租约。生命周期事件及显式重试继续撤销目标模块的旧入口。API 版本仍为 1。核心回归覆盖目录订阅、旧回包和模块撤销，见 `pluginFrontendStore.test.ts`。TC-TAOFFICE-129 验证在创建其他文件后仍能回到待保存的 Word 文档。

TaOffice Visio 0.2.0 通过 `document.copyExtensions` 协商 `drawio` 能力，以 `document.saveCopy(bytes, { extension: "drawio" })` 提交由独立插件生成的图形。核心向 Visio 授权该副本扩展名，继续检查当前文档授权、目标扩展名、受保护路径和重名，沿用原子提交。旧版核心提供它支持的导出入口。插件沿用四平台签名矩阵、API 1、schema 1 及空备份清单。TC-TAOFFICE-120/121 核对输出、源文件哈希与取消路径。

TaOffice PDF 0.3.0 以独立签名宿主解析和重开保存候选。原生渲染器 API 提供可选的 `api.native`，由支持此字段的核心指出原生 IPC 是否可用。浏览器与旧核心使用 PDF 的副本模式。普通本地 PDF 使用同一原路径提交和版本目录契约，清单的数据 schema 继续使用 1。TC-TAOFFICE-065 覆盖同一文件连续写入两次、表单值读回和外部修改后的冲突。加密 PDF 目前使用由宿主验证的加密副本。

当前核心可通过同一租约列出、读取和恢复已确认的备份。Word 0.5.1 在清单中登记 `plugins/taoffice-word/data/document-drafts`，并通过可选的 `document.drafts` 持久化压缩的 DOCX 检查点。核心将待发布记录重新解压校验后再原子替换。恢复绑定文件摘要和修订，并在窗口间独占草稿。TC-TAOFFICE-066 覆盖保留草稿、重启、继续编辑、原路径保存和精确恢复备份。

PowerPoint 0.3.6 通过同一可选草稿租约登记 `plugins/taoffice-ppt/data/document-drafts`，保存完整的 PPTX 检查点。普通视图的待保存幻灯片、版式和备注可随草稿恢复。TC-TAOFFICE-083/084 从「保留草稿」验证重开和原件保护。原路径备份通过「恢复上一版本」返回。

解压任务由当前应用配置持有。查看器显示准备、提取、校验、提交和终态，支持键盘取消、恢复和清除暂存文件。任务编号、输出目标和进度随查看器重开恢复，原生应用重启后会发现未完成的任务。已完成成员保存在目标目录下的独立暂存区，恢复时检查源压缩包和目的地的文件系统身份、源包的 SHA-256，以及暂存文件的大小和 SHA-256。固实格式重新遍历解码流。已校验结果通过一次禁止覆盖的重命名发布。TC-TAOFFICE-051/052 进入纯核心崩溃回归，并通过 UI-BTN-03、UI-FBK-04、UI-A11Y-03 和 UI-PAT-09 核对操作和进度。

核心归档查看器用同一 ZIP 读入路径打开 APK 和 JAR。ZIP 和 7z 的新建及另存副本使用当前应用配置的压缩任务，按发起目录或源归档恢复状态。写入者在目标目录暂存候选，重开比较每个成员的字节摘要，再用禁止覆盖的原子操作发布。压缩中断后重试从头生成候选。核心 API 1 下更新的归档任务命令接受可选 `compression` 字段，省略时选中解压任务。TC-TAOFFICE-115 至 117 进入纯核心验证选集。

PDF 工具栏使用应用按钮和字号。文档区域聚焦时，Windows/Linux 使用 Ctrl+F、Ctrl+=、Ctrl+-、Ctrl+0，macOS 使用 ⌘F、⌘=、⌘-、⌘0。查找输入接受 Enter 和 ↑/↓，在匹配页之间移动时保留输入焦点。Esc 回到原按钮或文档区域。按钮提示显示对应平台键位。TC-TAOFFICE-007 覆盖 UI-FND-13、UI-PAT-05/15 和 UI-ZOOM-02/03，TC-TAOFFICE-008 在原生 WebView 中验证查找、大纲跳转及缩放。媒体模块播放地址被 WebView 拒绝时，通过同一文档授权读取上限为 32 MiB 的本地 Blob，再尝试播放一次。

macOS WKWebView 的媒体源允许核心签发的 `http://127.0.0.1:<port>/media/<token>` 地址。TC-TAOFFICE-026 用超过 32 MiB 准备上限的 WebM 文件验证原生流读取、实际播放、切换标签后的暂停及源文件摘要。

加密 PDF 在当前文档内显示密码输入。Enter 提交，Esc 结束当前解码任务，用户可在同一标签重开提示。密码交给当前 PDF.js 任务后清空。TC-TAOFFICE-007/008 使用实际 AES-128 PDF 覆盖 UI-INP-02/04/06/07、错误反馈、重新打开和原始文件摘要。

PDF 0.1.4 在表单面板显示普通 AcroForm 文本、复选框和单选列表。Esc 关闭面板并返回工具栏，Windows/Linux 的 Ctrl+S 与 macOS 的 ⌘S 调用共享保存动作。PDF.js 负责生成带填写结果的 PDF，核心负责原生另存选择、目标扩展名检查、受保护目录检查和禁止覆盖的发布。共享文档状态跟踪未保存字段，关闭标签时提供保存副本、放弃和取消。远程临时副本、PDF 权限限制和签名表单保持只读。TC-TAOFFICE-017/018 验证实际输出和原文件摘要。

核心归档查看器通过 Apache-2.0 的 `rars` 支持 RAR4/RAR5 单卷目录、只读预览及解压。固实成员按顺序解码，应用继续校验路径、条目数量和体积并在校验后发布。加密和分卷归档在原生查看器中显示原因。TC-TAOFFICE-013/014 分别覆盖原生字节验证及浏览器桌面打开提示。

PDF 0.1.5 将表单更改同步到当前页面的画布。重绘保持当前缩放、文字层和表单输入焦点。TC-TAOFFICE-017/018 在保存前验证画布中的复选标记。

PDF 0.2.0 增加页面旋转、前后移动、移除和批注工具。指针或键盘均可添加高亮、方框、墨迹和便笺。批注和表单编辑共用文档的未保存状态及另存操作。授权、备份和数据结构沿用 API 1。TC-TAOFFICE-033/034 从文件浏览器验证编辑与副本重开。

PDF 0.3.4 通过现有文档租约声明草稿。加密检查点以 Vault 认证密文入库，备份会保留配套 Vault。PDF 宿主确认文件未加密时，渲染器可通过草稿写入的可选保护字段启用普通检查点。其它已安装模块沿用现有写入参数。TC-TAOFFICE-091/092 验证草稿恢复、锁定反馈、密码重试及原件读回。

PDF 0.3.35 支持通过同一文档租约保存到本地原路径。核心用请求 ID 和修订确认提交，并按实际写入的修订清理草稿。PdfCraft 保留现有加密和文档权限，由核心处理磁盘冲突并保留原件版本。PDF 0.3.20 至 0.3.34 和旧核心继续使用副本保存，模块 API 版本仍为 1。TC-TAOFFICE-074/092 检查受限密码打开、原路径保存及加密草稿恢复，由独立解析器核对 AES-128、权限和表单值。

文档副本复用应用的 Tauri 文件对话框。核心通过调用方窗口打开对话框，以原文档目录和建议文件名初始化面板，返回后再次检查模块版本、文件权限和目标目录。原生用例操作属于 Taomni 进程的 GTK、AppKit 或 Windows 保存面板。

核心在求值 ESM 前安装只读的 `globalThis.__taomniHost`。模块不能打包第二份 React；共享 hooks 必须使用该对象里的 React 实例。

TaOffice Excel 0.1.0 将 Calamine 放在独立宿主，通过分块 RPC 接收当前打开的 XLSX/XLSM。渲染器按工作表读取 32 行、12 列的窗口，显示缓存结果和原公式，支持键盘切换工作表和复制选区。每个工作表保留最近选中的单元格。工作簿数据随会话释放。清单的迁移和备份列表为空。TC-TAOFFICE-015 使用浏览器 RPC fixture，TC-TAOFFICE-016 使用签名包和真实工作簿验证原生解析、启用与停用。

TaOffice Excel 0.1.1 为已有的 XLSX 文字和数字单元格提供保存副本。Enter 和 F2 进入编辑，Enter 提交，Esc 取消，Tab 提交后移到邻格。工作表聚焦时，Windows/Linux 的 Ctrl+S 和 macOS 的 Cmd+S 提交有效输入并打开保存对话框。关闭对话框后保留未保存的更改。Excel 宿主修改对应的 XML 单元格和工作簿计算标记，并保留其他部件的内容。工作表显示缓存结果，打开副本后的重算遵循 Excel 的计算模式。含保护、合并、校验或数组公式的工作表提供预览。共享文档关闭守卫处理 PDF 和 Excel 的未保存内容。TC-TAOFFICE-019/020 分别覆盖键盘交互与原生保存重开。

渲染器可以通过可选的 `api.deferCleanup(command, payload)` 注册当前标签的资源释放操作。回调只派发一次，仍经过模块 IPC 的命令授权。关闭标签或发生渲染错误时，核心取消在途请求并执行释放回调。模块停用或版本变化后，原生宿主随注册表生命周期释放资源。

Excel 0.1.2 使用应用的主题边框区分单元格、选区和键盘焦点。滚动工作表时保留表头与行号。TC-TAOFFICE-019 验证实际渲染的网格边框和键盘编辑。

Excel 0.1.3 从工作表关系解析表格范围。列标题和汇总行与表格定义共享数据，查看器将它们标为只读并显示原因。Excel 宿主在保存副本前执行相同检查。表格内已有的普通文字和数值仍可编辑。TC-TAOFFICE-019/020 验证标题、键盘操作及保存后的表格和公式。

Excel 0.2.0 在原生宿主中使用 IronCalc 对编辑的 XLSX 重算。包含编辑列表的 workbook/sheet 请求返回可见区域的公式结果和计算状态，workbook/copy 使用同一编辑快照。保存只更新输入、公式缓存和计算标记。引擎无法处理的工作簿保留文件缓存并提示交由 Excel 打开时重算。协议、备份和模块数据沿用 API 1。

Excel 0.3.0 为 XLS、XLSB 和 ODS 提供只读的工作表窗口。渲染器用可选的 workbook/begin format 字段选择解析器，仍通过当前文档授权分块读取。XLS 和 ODS 使用 Calamine 的缓存值和公式，XLSB 按记录扫描可见单元格。旧格式共用 16 MiB 输入限制，ZIP 另受 24 MiB 单部件和 64 MiB 展开总量限制。XLS 与 ODS 在生成密集单元格前检查最多 500,000 个预览位置和 16 MiB 的文本展开预算。TC-TAOFFICE-049 映射 UI-TAB-02、UI-FND-03a 与 UI-FND-13，TC-TAOFFICE-050 检查签名包、真实磁盘样本和损坏文件恢复。模块无持久化工作簿，备份与迁移清单为空。

TaOffice Word 0.2.0 是独立打包的前端文档模块。离线页面预览显示 DOCX 的页眉、页脚、静态分页和表格。编辑模式支持含多个文本 run 的正文和表格单元格段落。另存副本按照原有文本 run 写入改动，保留段落与 run 的样式属性以及未修改部件的字节。含修订、字段或嵌入对象的段落保留为只读，受保护或签名的文件以预览方式打开。模块的备份和迁移声明为空。TC-TAOFFICE-021/022 验证混合格式、单元格、取消另存和副本重开。

TaOffice Word 0.3.0 在签名前端包中加入 Office Oxide DOC WASM 和 OfficeParser ODT/RTF worker。转换完全离线，关闭标签会取消当前任务。转换后的正文和表格沿用 DOCX 预览与编辑，界面说明分页、文本框和复杂布局的保真边界。核心仅为 Word 的 DOC、ODT 和 RTF 源文件选择 DOCX 副本扩展名，另存仍使用 API 1 的窗口、路径和只读权限校验。只读的压缩包、远程或附件副本可预览。两个 worker、WASM 与许可证随包签名，前端构建回执记录每个资源的摘要。TC-TAOFFICE-053/054 覆盖 UI-FND-03a/04/07a、UI-BTN-03/04/05、UI-FOC-02、UI-INP-06 和 UI-FBK-03，以及三种导入格式和原文件字节。

TaOffice Project 0.2.0 根据 MSPDI 命名空间打开 XML 和 MPPX 项目。普通 XML 继续使用文本查看器。任务表显示日期、工期、进度、前置任务 UID 和甘特条。自动排程任务可改工期，计算使用 FS、SS、FF、SF 依赖、提前量和滞后量、工作日历及例外。界面标注关键路径。另存副本在原 XML 中更新排程字段并保留基线和资源分配。手动和已开始任务保留导入日期。模块的数据、迁移和备份声明为空。TC-TAOFFICE-023/024 验证筛选和改名，TC-TAOFFICE-027/028 验证重算与另存。

Project 0.4.0 增加任务详情编辑，可新增或删除任务，调整日期和进度，编辑依赖类型、提前量或滞后量，分配计划中已有的资源。会影响排程的操作经日历、依赖循环和日期约束检查后提交。XML 副本保留未编辑的字段和对象，删除任务会同时清除指向该任务的本地依赖与资源分配。TC-TAOFFICE-037/038 验证新增任务及另存重开。

Project 0.5.0 使用同一原生导入命令接收 MPX 和 MPP。MPX 按创建记录的代码页与字段定义读取，识别本地化前置关系。核心为这两种导入格式生成 XML 副本名，并校验原生另存扩展名。回滚 0.4.0 后 MPX 显示缺少文件处理能力的占位页。无持久数据迁移，沿用 API 1 和四目标打包。TC-TAOFFICE-055/056 覆盖旧格式打开、错误恢复、改名及 XML 导出。

Project 0.5.1 的包内包含与 Cargo.lock 校验和一致的 mpxj-rs 源码、LGPL 许可证和绑定宿主提交的重新链接命令。构建端暂存文件，签名端重新校验源码和说明。数据模式仍为 1，文档副本由用户在系统对话框中选择保存位置。

TaOffice Media 0.1.2 在已加载且聚焦的播放器中支持 Space 播放或暂停，使用左右方向键定位 5 秒。TC-TAOFFICE-025/026 使用由旧编码样本离线转换的 VP8/WebM，验证 WebView 实际解码、定位和离开标签暂停。

文档来源增加可选 `copyExtensions` 与 `saveCopy(bytes, { extension })`。核心按模块限制输出扩展名，Media 可另存 MP4 或 WebM，Visio 可另存 SVG 或 PDF。模块在 `copyExtensions` 提供目标格式时开放相应操作，以兼容较早的 API 1 核心。系统对话框和原始文件保护由核心负责。

PowerPoint 的文档来源增加可选 `choosePicture()`。核心在所属窗口打开系统选择器，用户确认后重新校验当前文档的插件版本和授权，读取已选择的 PNG 或 JPEG，单张上限 8 MiB。取消返回 `null`。PowerPoint 插件负责解码尺寸、绑定选图时的幻灯片和编辑修订，以及写入 PPTX 部件。浏览器与没有该方法的 API 1 核心继续使用本地文件输入。TC-TAOFFICE-095/096 和 TC-UIC-DLG-ppt-picture-align-native 验证选图、取消、焦点及重开。

Media 0.3.0 的原生宿主使用模块包内的 FFmpeg 库处理 AVI、FLV、WMV 和 RM 等旧格式。浏览器预览在支持 WebCodecs 的环境中使用 Mediabunny。转换分别限制输入和输出为 32 MiB，原生直播放继续流式读源。另存支持以毫秒为精度裁剪，按原比例缩小，并输出 VP8/Opus WebM 或 H.264/AAC MP4。处理期间可取消，转换数据随标签或宿主释放。TC-TAOFFICE-043 至 046 验证转换前预览、恢复、播放和副本重开。

Media 0.3.2 在 macOS WKWebView 中预先转换 WebM，并通过相同签名宿主处理 Matroska 的兼容播放。准备播放优先选择设备支持的 MP4/H.264/AAC，缺少支持时保留 WebM。主动准备 WebM 若收到核心的 `too_large:` 读限制则退回已有授权流；权限、取消或解码错误不触发这条回退。显式另存继续使用用户选择的格式。事件观察只保留最多 48 条容器、解码、seek 和切源状态，不保留路径或源字节。观察器在 `HAVE_CURRENT_DATA` 且时长为有效正数后才读取 seekable/buffered，避免 WebKitGTK 将未就绪管线的未知时长改成当前位置；尚未读取的区间明确记为 null，timelineSampled 为 false。API 1、文档授权、32 MiB 边界、取消和清理、数据 schema 1、空迁移及空备份声明均沿用已有契约。四目标签名前端输入已覆盖整个 frontend 目录，包含观察器；没有新增控件或选择器，既有 testid 目录继续适用。003/005 记录实际 WAV 元数据，025/026、031/032 与 045 核对 UI-KEY-03/05/06 和实际 seeked 事件，026 还播放超过 32 MiB 的合法 WebM 并核对暂停及源摘要，043/044/046 保留导出重开的回归。

PowerPoint 0.1.1 在独立模块内离线导入 PPT、ODP。PPT 使用受内存限制的 Office Oxide WASM，ODP 使用 OfficeParser。转换在可取消的模块 worker 内进行，最多 24 MiB、300 张幻灯片，25 秒超时后可以重试。用户可以直接另存转换结果，也可以编辑文字后另存。核心仅授权独立 PPTX 目标文件。两个 worker、WASM 和依赖许可证计入签名前端回执。TC-TAOFFICE-059/060 覆盖导入、另存和重开，沿用 UI-BTN-03、UI-FOC-02、UI-FBK-03、UI-DLG-12。文件关联沿用既有数据目录、迁移和备份范围。

PowerPoint 0.1.0 通过独立前端渲染 PPTX。可在已打开的文档中替换受支持段落的文字并继承已有文字样式，或生成一页新的演示文稿。编辑副本只改动涉及的幻灯片部件。TC-TAOFFICE-039/040 使用两页 PPTX 验证预览、焦点、保存和重开。

Visio 0.1.0 使用模块内的 libvisio WebAssembly 解码器预览 VSDX、VSD 和相应模板。解码在独立 Worker 中运行，页面先清理成自包含 SVG，再用于预览和导出。查看器提供分页、缩放、查找和系统打开。TC-TAOFFICE-041/042 验证现代与旧版文件、坏文件恢复和导出的实际字节。

TaOffice Image 0.1.0 接管 HEIC、HEIF、PSD、CR2、NEF、ARW 和 DNG 的只读预览。常用位图和 TIFF 仍由核心打开。模块通过 API 1 的当前文档读取授权获取文件，在内存中生成缩略图，关闭文件或停用模块时释放预览。HEIF 解码器和许可证随模块独立签名分发。模块不持久化用户数据，备份和迁移清单为空。

| SDK 字段 | 当前公开内容 |
|---|---|
| `coreApiVersion` | 与 manifest 协商的核心 API 版本 |
| `React`、`jsxRuntime` | 与核心相同的 React 与 JSX runtime |
| `ReactDOM` | `createPortal`、`flushSync` |
| `zustand` | `create`、`createStore`、`useStore` |
| `icons` | 显式公开的 Check、Loader2、Package、RefreshCw、X |
| `i18n` | `getLocale`、`t`、`useLocale`、`useT` |
| `ui.AnchoredMenu` | 可选。SDK 的 `ModuleActionMenu` 传入翻译后的菜单项和当前窗口的触发控件。支持该字段的宿主使用与核心一致的键盘导航和焦点恢复。每层菜单只展开一个子菜单，切换后由当前子菜单管理关闭。门户子菜单打开后取得键盘焦点并保持页面滚动位置，Escape 回到父菜单。核心入口由 TC-EXPLORER-001 和 TC-NP-109 覆盖，Excel 入口由 TC-TAOFFICE-151/152 覆盖。早期宿主显示共享对话框。 |
| `formatShortcutDisplay` | 按当前平台显示快捷键。兼容旧版核心的模块可以回退到平台对应的标签 |

组件的类型以 `src/lib/pluginFrontendHost.ts` 为准：

```ts
interface PluginFrontendProps {
  tabId: string;
  kind: string;
  active: boolean;
  api: {
    invoke<T>(command: string, payload?: unknown,
      options?: { signal?: AbortSignal }): Promise<T>;
    dispose(): void;
  };
}
```

`invoke` 自动绑定当前 slug 与独立 request ID，不允许通过 payload 改变 owner。原生仍执行 manifest、权限和宿主准入检查。SDK 不提供通用原始 IPC；官方前端仍与核心共享 WebView 信任边界，不宣称第三方代码沙箱。

## 状态、取消与清理

TaOffice 文档入口可以由 Workspace 标签或独立文档视图承载。两处采用同一文件身份，首个活动编辑器持有写入和草稿，另一个标签显示只读预览。关闭编辑标签后，仍打开的预览可以接管编辑。Workspace 继续使用已持久化的文件标签记录。

渲染器可选用 `i18n.useDocumentLocale()` 获取宿主支持的文档界面语言。`i18n.useDocumentLanguages()` 提供有序语言列表供 Craft 引擎选择。用户显式选择的语言优先于 WebView 报告的系统偏好。Word 和 PPT 的快捷访问工具栏与功能区展开状态由宿主按编辑器保存在当前配置中，新文档在启动画布前读取。

普通切换标签保留组件实例和未提交输入；`active=false` 时由模块暂停无需继续的动画或预览任务。关闭标签、启禁变更、卸载和版本切换会卸载组件、撤销 API 并取消所有未完成请求。旧请求即使晚到，也不能向新激活的视图发布结果。

模块必须清理自己创建的 effect、订阅、计时器与事件监听。异步操作需要处理错误和取消；不能靠渲染错误边界接管异步异常。核心边界只隔离组件 render 错误，发生错误后撤销该视图的 API，允许用户显式重试。

不要在模块顶层安装无法回收的监听器，也不要在加载或重新挂载时自动重放写操作。业务数据归宿主的受控存储；示例通过 `hello/read` 与 `hello/write` 演示读取与显式提交。

## 保存、分离和返回

主窗 `taomni.plugin-tabs.v1` 仅保存经过清理的 tab ID、标题、slug/kind 和活动 tab ID。没有 manifest、路径、权限、业务 payload 或凭据。恢复活动模块时经普通 focus action 同时恢复 Sessions 可见区域；若用户已切到 Home/Workspace/Agents，只保留 locator，不保存隐藏模块为活动页。恢复 locator 不代表授予执行权限：缺失/禁用的模块展示占位，仍须重新读取 native registry。

分离窗口使用相同的 locator 契约：先写可读 handoff，成功创建窗口后才移除源 tab；存储失败、弹窗被拦截或 native 创建失败均保留源 tab。新 WebView 独立注册 registry 监听并安装 SDK，不依赖主窗口的 JS 全局对象。

原生 close-request 与返回按钮共用幂等回挂。返回时立即卸载分离窗口的模块，即使窗口关闭失败也不保留可操作的第二个副本；用户可重试关闭。主窗校验 envelope ID 与 locator ID 一致，再按原 ID 去重。浏览器 reload 不触发返回；preview 依赖显式返回按钮，浏览器 OS 关闭自动回挂仍是待办。

截图 overlay 当前没有模块 view，不在本批中初始化模块 SDK。新增其它能够渲染模块的独立入口时，必须像模块分离窗一样接入 registry、共享 SDK 与清理，并补对应场景。

## 验证边界

| 场景 | 验证入口 | 能证明的边界 |
|---|---|---|
| 真实 ESM、相对资源、保存、隐藏/启禁、reload、分离/回挂、卸载保留 | TC-MODULES-016 | GitHub native 的匹配官方包、真实进程/存储、独立 WebView |
| 同类 renderer 与真实 browser popup 的状态同步 | TC-MODULES-017 | browser-only model；不能替代 native 安装/存储 |
| 已安装 ESM 篡改拒绝、错误隔离、恢复原字节后重试 | TC-MODULES-018 | GitHub native 的生产协议和完整性边界 |
| 生命周期、晚到结果、render 错误、取消、保存清理和关闭失败 | pluginFrontendStore、pluginFrontendHost、PluginTabPane、PluginDetachedWindow 等单元 | 进程内行为；不能替代 native 副作用 |

上述新增场景必须取得匹配源码的 runner 证据，并与受影响功能及完整 browser/native crash-regression 一起验收。验签成功不证明操作系统签名、Gatekeeper、TCC、性能预算或真实业务迁移，后者仍由 G 门和升级任务分别验证。

TaOffice Visio 0.4.0 由已有文档宿主接收 .drawio。签名前端包携带 diagrams.net 的隔离文档、离线资源和许可证。新核心对本地 .drawio 提供可选的 `document.saveOriginal`、草稿及备份租约，并将显式 VSDX 请求限定在 .drawio 来源。已有读取及同格式副本回调继续兼容。Visio 数据 schema 为 1，新增声明的版本和草稿路径由 Core 按 profile 惰性创建。TC-TAOFFICE-122/123 检查文件会话与格式写出，TC-TAOFFICE-124/125 检查独立工作区路由。

计算器签名包包含 Decimal.js 许可证，签名前端回执绑定入口和许可证的字节摘要。0.1.1 在渲染器 API 可选声明 `calculatorRateUpdates` 时启用汇率更新。核心代理只允许从固定的 ECB HTTPS 地址获取更新，签名宿主验证后将快照写入其 profile 数据目录。旧渲染器继续通过原有接口加载，旧核心上的计算器使用已验证或随包提供的快照。TC-CALC-003/005 分别覆盖安装与窗口生命周期、代理选择与失败反馈。 [计算器设计](tools-calculator-design.md)
