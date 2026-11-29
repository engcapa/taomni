# TaOffice 重设计方案 v2.3

- 修订日期 2026-11-29。本文原位修订 v2.2：将 Word 文本框编辑、Excel XLSM 只读查看，以及 PowerPoint 备注编辑/独立新增文本框/基于已知版式新增页/复制重排页/母版/动画/切换/连接器编辑纳入首批范围（详见 §1、§6 TASK-04/05/06、§7 DEC-07），并新增 §9 登记剩余后续规划项。产品基线为 `feat/taoffice-document-modules @ a8858804b`。三版设计使用同一产品代码基线 `627c5b98e`。
- 交付对象为 Windows、macOS、Linux 的 Taomni 桌面端。设计状态为可实施。核心原路径保存与 Office 三件套同期交付，Excel 的功能和界面操作以桌面 Excel 为对齐参照。
- 设计目标是在 Taomni 中完成 Office 365 / WPS 的常用桌面工作流。打开文件，在页面、网格或画布中修改内容，撤销或重做，保存成原格式，再用原应用继续工作。Office 三件套是体验主线，PDF、图像、Project、Visio、媒体和核心归档按各自的工作流交付。
- 程序沿用 Taomni 官方模块生命周期和离线处理方式。允许现有模块原生宿主及随签名包交付的 Worker/WASM。运行时依赖限于模块及其签名资源，项目原有的 JVM、.NET、独立转换服务和外部 sidecar 约束继续适用。文档模块包上限按现有发布器的 100,000,000 字节执行。[模块前端契约](taomni-modular-frontend-contract.md) · [包体积检查](../scripts/compose-modules-manifest.mjs)

## 1. 用户体验和首批范围

| 场景 | Office 365 / WPS 参照 | TaOffice 首批可验收体验 | 后续增量 |
| --- | --- | --- | --- |
| Word 改合同、通知和表格 | 页面内选区、直接输入、段落和字符格式、撤销、查找 | 在页面内跨行选择并输入中文，拆分或合并普通正文段落，在已有表格单元格编辑，切换粗体和内置段落样式。一次粘贴或一次 IME 提交可一次撤销。查找定位到正文，原格式保存并重开。支持查看和修改已有文本框：选中框体、编辑框内文字并保留格式，按原格式保存并重开。 | 列表、表格增删行、图片插入。修订、批注、复杂域、SmartArt、嵌入对象优先作保留性验收。 |
| Excel 更新业务台账 | 活动单元格、公式栏、区域复制粘贴、撤销、冻结、筛选 | 工作表标签、行列标题和公式栏同步。支持区域选择、键盘移动、F2/双击、矩形纯文本粘贴、清空范围及批量撤销。基本值类型和公式分开处理，复制公式时遵守相对、绝对和混合引用规则，跨表依赖结果在编辑后可见。新增支持 XLSM 的只读查看：复用现有只读预览通道渲染工作表、公式与值，保留宏及其它未支持部件原样，不提供写入入口（写入支持见 §9）。 | 常用数字格式与列宽、冻结、按区域筛选和排序分别交付。进一步扩展验证规则和条件格式。图表、透视表等进入后续工作流，首批验证未编辑对象能随原包保留。 |
| PowerPoint 修改现成演示稿 | 普通视图的缩略图、画布、选区、备注和撤销 | 在画布双击定位已有文本框，输入、撤销并保留格式。对受支持的普通形状做移动和缩放。左侧选页、主画布与状态栏同步，键盘可编辑选中对象。可保存及再打开现有演示稿。首批同时覆盖备注编辑、独立新增文本框、基于已知版式新增页、复制与重排页，以及母版、动画、切换和连接器的查看与编辑；后四类编辑能力须先完成上游引擎复核（见下方风险提示及 §3），复核未通过前以保留性验收为底线。 | 嵌入对象优先做保留性验收，详见 §9。 |
| PDF 查阅并整理 | 搜索定位、表单、高亮/批注、旋转或重排页面 | 巩固当前文本搜索、原生表单、标注、合并拆分和页面操作。对表单值、页面顺序及标注坐标做读回验收。 | 数字签名及 PDF/A 另立范围。正文重排属于 Word 工作流。 |

> **范围扩展说明与风险提示（2026-11-29）**：经用户确认，本轮将 Word 文本框查看与编辑、Excel XLSM 只读查看，以及 PowerPoint 备注编辑、独立新增文本框、基于已知版式新增页、复制与重排页、母版、动画、切换、连接器的查看与编辑一并纳入首批范围（嵌入对象仍为保留性验收，归入 §9 后续规划）。其中 PowerPoint 母版、动画、切换、连接器的编辑能力在 §3 的上游复核中仅确认 BetterOffice PPTX 的 `openPresentation/save`、版本化命令与布局绘制接口，未验证其是否覆盖母版版式继承、动画时间线、切换效果参数及连接器几何重算；纳入首批前需在 TASK-06 补充一次专项复核（spike），若现有引擎不支持，需调整技术方案或引入补充库，详见 §6 TASK-06 与 §7 DEC-07。

参照已核对官方键盘和使用说明。Word 的编辑单位是当前选区，Excel 的 F2、Enter 与 Shift+Enter 都取决于单元格和编辑状态，PowerPoint 的普通视图区分缩略图与画布焦点，WPS 在 Windows 用 Ctrl+S、在 macOS 用 ⌘S。Microsoft 365 的 AutoSave 面向 OneDrive/SharePoint，TaOffice 的本地手动保存与崩溃草稿恢复采用分开的状态和命令。[Word 键盘](https://support.microsoft.com/en-us/accessibility/word/keyboard-shortcuts-in-word) · [Excel 键盘](https://support.microsoft.com/en-us/accessibility/excel/keyboard-shortcuts-in-excel) · [PowerPoint 普通视图](https://support.microsoft.com/en-us/powerpoint/training/choose-the-right-view-for-the-task-in-powerpoint) · [PowerPoint 键盘](https://support.microsoft.com/en-us/accessibility/powerpoint/use-keyboard-shortcuts-to-create-powerpoint-presentations) · [WPS Docs](https://help.wps.com/c/wps-docs) · [WPS Sheets 粘贴](https://help.wps.com/c/wps-sheets-quick-start/2101962058915512321-wps-sheets-copy-paste-and-cut-feature-guide) · [WPS Slides 保存](https://help.wps.com/c/wps-slides-quick-start/2104502262621130753-wps-slides-save-and-save-as-feature-guide) · [Microsoft AutoSave](https://support.microsoft.com/en-us/office/collab-files/what-is-autosave)

首批采用各格式已有的工作区构图。顶部使用可折叠的分组命令，常用命令可从菜单和键盘调用。Word 保留纸面和缩放，Excel 保留公式栏和工作表标签，PPT 保留左侧缩略图和中央画布，PDF 保留工具栏与缩略图/大纲。底部显示当前选择、页或工作表，以及与该模块有关的缩放。窄窗先合并次要命令到「更多」，缩略图和大纲可收合，内容区焦点保持。界面主题随 Taomni 设置，内容颜色、样式和字号随文档，控件使用仓库令牌和应用图标，产品标识使用 Taomni 的资产。[现有 Windows 编辑界面](taoffice-research/office-windows-editing-f6388728b.jpg) · [UI-STANDARD](ui-standard/UI-STANDARD.md)

### 1.1 保存、撤销和焦点

1. 从资源管理器或最近文件打开到同一查看器。当前文件范围有保存能力时显示对应命令，已签名、保护或解析边界之外的内容显示原因和「用系统应用打开」入口。可编辑锚点和只读内容由每个格式会话检测。
2. 编辑后把标签记为未保存。正文/网格/画布先处理选区和输入。快捷键、菜单和工具栏调用同一命令，IME 组词期间暂缓提交。一次粘贴、一次段落格式或一次拖拽完成作为一个撤销单位。系统保存对话框取消后回到原选区或触发器。
3. 普通本地 DOCX/XLSX/PPTX 按 Ctrl/⌘+S 原路径保存。保存成功更新当前文档基线，检测到磁盘版本变化时保留当前草稿，提供「查看磁盘版本」「另存副本」。另存成功后显示副本名和「打开副本」。当前本地文档的原路径、基线和未保存状态继续以原件为准。只支持副本的会话用最后一次成功副本记录保存位置。
4. 关闭或退出统一进入查看器的未保存确认。保存成功或用户明确丢弃后关闭。已启用可恢复草稿的模块还提供「保留草稿」，以落盘确认作为关闭条件。停用或切换版本时由核心在撤销文档会话前完成同一决策。

| 操作及焦点 | Windows/Linux | macOS | 菜单与结果 |
| --- | --- | --- | --- |
| 保存当前文档，焦点在其编辑区或工具栏 | Ctrl+S | ⌘S | 文件菜单显示实际目标「保存」或「另存副本」，一次投递，等待实际的磁盘写入结果后更新状态。 |
| 撤销、重做，焦点在内容区 | Ctrl+Z / Ctrl+Y | ⌘Z / ⌘⇧Z | 编辑菜单和工具栏作用于当前文档的同一历史。文本输入尚未提交时先由输入控件处理本地历史。 |
| Excel 活动单元格编辑 | F2 或双击，Enter/Shift+Enter 提交上下移，编辑中的 Tab/Shift+Tab 横移，Esc 取消 | 同样的工作表局部按键，系统键盘可能需要 Fn+F2 | 「编辑单元格」和公式栏可操作。浏览状态的 Tab 允许离开网格。PPT 的缩略图和画布各自拥有焦点及方向键。 |
| 查找、关闭当前标签 | Ctrl+F / Ctrl+W | ⌘F / ⌘W | 查找后 Esc 恢复触发焦点。关闭复用窗口自己的草稿对话框及原生菜单分发。 |

键盘句柄只在活跃窗口与选中文档生效，遵从有效键位映射。Excel 和 Word 的输入控件、PPT 画布编辑入口都检查 `isComposing` 和键码 229。正文文档 Tab 与功能区 Tabs 各自处理导航。跨窗口切换、弹窗忙碌期间的重复保存及系统菜单重复投递列入三端验证。[macOS 验证准则](../.agents/skills/qa-ui-auto/references/macos-ui-compatibility.md)

## 2. 当前 Taomni 基线

八个模块的清单状态为 `provisional`，产品分类是 `media`，文件路由靠 `document.fileKinds/extensions`。Excel、Project、Video 使用独立原生模块宿主，Word、PPT、PDF、Visio、Image 由模块前端运行。商店在清单现有 `media` 分类下通过文档声明组织入口。正式发布状态和分类是不同的发布变更。[清单 schema](../src-tauri/crates/taomni-plugin-api/schema/module.schema.json) · [Excel 清单](../src-tauri/plugins/taoffice-excel/module.json) · [Word 清单](../src-tauri/plugins/taoffice-word/module.json)

| 现有入口和所有者 | 已核对行为 | 可复用与工程缺口 |
| --- | --- | --- |
| 前端路由 `openFile` → `documentProvider` → `ModuleDocumentPane` / `PluginTabPane` | 依据扩展名、内容探测和模块声明路由，签名商店可以发现缺失模块。`ModuleDocumentPane` 绑定当前路径、slug、版本和 epoch，传入 `read/openMedia/saveCopy/trackDraft`。远程、归档、附件临时来源沿用只读。 | 继续作为打开、权限提示和生命周期入口。文档内容、编辑操作与格式序列化分别归所属模块。 [打开入口](../src/lib/openFile/index.ts) · [查看器适配](../src/components/viewer/ModuleDocumentPane.tsx) |
| Rust `viewer_document_read / viewer_document_save_copy` | 检查当前清单、文档扩展名和 profile 目录。调用系统另存选择器后重新校验，目标扩展名受限，源路径和已有目的地受保护。目标目录内暂存、同步再 `persist_noclobber`。前端二进制转为 IPC 数组，现有副本限 32 MiB。 | 同格式副本继续使用这一链路。原路径保存需要绑定文档身份和快照的新操作，文本查看器的条件原子写可提供基础实现。 [核心命令](../src-tauri/src/commands/viewer.rs) · [副本写入](../src-tauri/src/viewer/document_copy.rs) · [原子写](../src-tauri/src/workspace/atomic_write.rs) |
| 前端 `documentDraft.js`、`closeGuard.ts`、`documentStore.ts` | 模块草稿注册的是窗口内存中的保存和丢弃回调，Word/PPT 共用 `useDocumentDraft`。Excel/PDF 各自持有草稿、异步计算和保存状态。 | 扩展已有关闭/保存入口，显式处理保存快照、成功后的修订号与草稿恢复。文本查看器的草稿持久化是另一套契约。 [模块草稿 Hook](../src-tauri/crates/taomni-plugin-api/frontend/documentDraft.js) · [窗口关闭守卫](../src/lib/openFile/closeGuard.ts) |
| Word 0.4.0 | `wordXml.js` 负责定位、补丁和保留混合格式 run，页面模式可改正文和表格单元格。DOC 走 Office Oxide WASM，ODT/RTF 走离线转换 Worker。 | 保留已验证的 OPC 编辑路径作为兼容模式。新增完整选区、输入法和段落结构需要编辑会话和分页引擎。 [Word 模块](../src-tauri/plugins/taoffice-word/renderer/WordViewer.jsx) |
| Excel 0.3.1 | Calamine 0.38.0、IronCalc 0.9.1 和 zip/XML 补丁。宿主以工作簿 ID 分块读写，`workbook/sheet` 返回 32×12 窗口，原有保存入口上限 128 单元格改动，输入 16 MiB、宿主副本 24 MiB。编辑集合变更时，当前宿主先生成并重开一份 XLSX 才投影公式结果。XLS/XLSB/ODS 走只读预览，XLSM 也没有写入入口。 | 先把编辑预览与生成包分开，支持版本化的范围编辑和读取，生产 `workbook/copy` 继续用于保存。 [前端网格](../src-tauri/plugins/taoffice-excel/renderer/Worksheet.jsx) · [会话](../src-tauri/plugins/taoffice-excel/src/sessions.rs) · [保存补丁](../src-tauri/plugins/taoffice-excel/src/workbook_copy.rs) |
| PPT 0.1.4 | `pptxviewjs` 在签名隔离文档内渲染，`MessagePort` 传选中页和缩略图 PNG。`presentationPackage.js` 修改受支持文本并保留未改部件。已有新建以及 PPT/ODP 导入。 | 沿用签名隔离和旧预览回退。新增画布命中、选区和编辑锚点。记录裁剪/缩放坐标与源页面坐标的映射。 [构建与 CSP](../src-tauri/plugins/taoffice-ppt/vite.config.ts) · [隔离预览](../src-tauri/plugins/taoffice-ppt/renderer/SlidePreview.jsx) |
| PDF 0.2.0 | `pdfjs-dist` 6.5.438 渲染、查找和大纲，`@cantoo/pdf-lib` 2.11.1 写表单、标注及页面结构。 | 先补字体、密码、坐标和保存后重开的语料。以直接使用 pdf.js 的现有路径为准。 [PDF 草稿](../src-tauri/plugins/taoffice-pdf/renderer/usePdfForms.js) |
| Visio 0.1.2、Project 0.5.1、Image 0.1.1、Video 0.3.2 | libvisio WASM 转 SVG 及有限形状编辑。mpxj-rs 加自研调度，编辑并导出 MSPDI。位图/HEIF/PSD/RAW 预览。原生播放器结合 ffmpeg-next 转码及导出。 | 按 §5 独立收口，继续走各模块四平台构建。 [M4 回执](taoffice-m4-verification.md) |
| 核心归档 | `archive.rs` 支持 ZIP/CBZ、RAR、7z、TAR 及压缩流。限值为输入 64 MiB、条目 32 MiB、展开 256 MiB、数量 4,096。任务支持暂存、取消、恢复和禁止覆盖发布。核心直接依赖 zip 4.6.1。 | 先交付依赖升级并核对核心其它消费者，创建/编辑/加密分开进入产品。 [归档处理](../src-tauri/src/viewer/archive.rs) · [任务管理](../src-tauri/src/viewer/archive/jobs.rs) |

历史回执是较窄编辑能力的基线。Apache POI 公开语料各 30 份，生成 20 份 DOCX 和 22 份 PPTX，LibreOffice 均读回预期文本。Linux WPS PDF 文本提取分别为 20/20 和 17/22，后五份在 Windows PowerPoint 形状模型和导出中均读回完整文本。Excel 的签名模块原生另存件经 Microsoft Excel 读回工作表、结构化表和公式结果。每次变更保留应用版本、文件摘要和具体验证范围。[Office 往返](taoffice-m4-verification.md#word-与-powerpoint-语料往返) · [Excel 回执](taoffice-candidate-verification.md)

## 3. 上游复核与选型

| 引擎 | 2026-11-29 核查结果 | TaOffice 集成结论 |
| --- | --- | --- |
| BetterOffice DOCX / PPTX | npm `@betteroffice/docx`、`@betteroffice/pptx` 均为 0.6.1 / Apache-2.0，JS core 支持框架无关的 WASM 接入。DOCX 发布了 `createYrsSession/openDocx/saveYrsDocx`、版本化命令和锚点。PPTX 发布了 `initWasm/openPresentation`、版本化命令、布局绘制和 `save`，另有 Worker API。公开导出和发布说明已核对，未改部件保留以实际模块保存结果验收。 | D1 的正式集成使用框架无关的 core，Taomni 控制页面交互、剪贴板命令、生命周期和写入权限。已有格式补丁继续为兼容模式提供独立保存能力。按输入与操作逐项启用增强编辑。 [DOCX 0.6.1](https://registry.npmjs.org/@betteroffice%2Fdocx/0.6.1) · [PPTX 0.6.1](https://registry.npmjs.org/@betteroffice%2Fpptx/0.6.1) · [固定源码快照](https://github.com/openooxml/betteroffice/tree/45e96dc3df6c1ec800822d584763fec6cd1f7981) |
| BetterOffice 的 React、字体及基准 | React 组件另行发布，含第三方 UI 依赖。DOCX、PPTX npm tarball 分别约 13.68、5.66 MB，解包分别 37.31、14.69 MB。基础字体包依赖 Latin，CJK 完整可选包解包约 57.63 MB。上游 SSIM 测的是特定字体与文档上的渲染，保存、IME、WebView 资源加载需要自己的证据。 | 在 Vite 中只引用运行时所需的导出，字体、WASM 和许可进入模块签名 inventory。可分发的 CJK 字体按实际覆盖和排版测量选取。禁止运行时 CDN。最终大小以每个目标签名 `.taomni-plugin` 文件为准。 [DOCX React](https://registry.npmjs.org/@betteroffice%2Fdocx-react/0.6.1) · [PPTX React](https://registry.npmjs.org/@betteroffice%2Fpptx-react/0.6.1) · [字体包](https://registry.npmjs.org/@betteroffice%2Ffonts/0.5.0) · [CJK 包](https://registry.npmjs.org/@betteroffice%2Ffonts-cjk/0.5.0) · [基准方法](https://github.com/openooxml/betteroffice/blob/45e96dc3df6c1ec800822d584763fec6cd1f7981/scripts/office-quality/README.md) |
| Univer Sheets 1.6.2 / IronCalc | Apache-2.0 核心使用 `IWorkbookData` 快照。Sheets Core 预设依赖 `engine-formula` 和 `sheets-formula`。`initialFormulaComputing: NO_CALCULATION` 只跳过初始化计算。官方 XLSX 交换插件需要商业组件及后端。 | 可选网格适配只接收 Taomni 的单元格投影与操作事件。位于编辑器的公式文本由 Taomni 保留，投影只接收宿主计算值。表格、结构关系、公式缓存和最终包由 Rust 宿主维护。 [预设包 1.6.2](https://registry.npmjs.org/@univerjs%2Fpreset-sheets-core/1.6.2) · [公式配置](https://docs.univer.ai/guides/sheets/features/core/formula) · [快照](https://docs.univer.ai/guides/sheets/model/workbook-data) · [导入导出](https://docs.univer.ai/guides/sheets/features/import-export) · [IronCalc](https://github.com/ironcalc/IronCalc) |
| pdf.js / @cantoo/pdf-lib | 仓库已有渲染 Worker、字体、写表单和页面操作链路。PDFium 会新增原生动态库和平台打包。 | 沿用 D3。原生表单、可重开的独立标注和烧录标注各以输出实际能力显示命令。保留原签名语义，签名文件采用只读入口。 [PDF.js](https://github.com/mozilla/pdf.js) · [@cantoo/pdf-lib](https://www.npmjs.com/package/@cantoo/pdf-lib) |
| 核心 zip | crates.io 当天最新非撤回版为 9.9.0，声明 Rust 1.89。公开记录分别给出 9.0.5 与 9.0.0 的修复线。当前锁文件同时含 4.6.1、9.8.2，以及构建/传递依赖的 2.4.2。 | 以 9.9.0 为本轮直接依赖候选，按实际依赖树和功能开关复核锁文件。测试覆盖读取、提取、备份、模块验证及已支持的编解码。AES 作为后续单项功能启用。 [crate 发布](https://crates.io/crates/zip/9.9.0) · [CVE-2026-115905](https://osv.dev/vulnerability/CVE-2026-115905) · [CVE-2026-115906](https://osv.dev/vulnerability/CVE-2026-115906) · [锁文件](../src-tauri/Cargo.lock) |

DOCX 的发布说明区分解析模型整包 `repackDocx` 和以原包为基线的编辑会话保存。PPTX 工作线程入口的 minor 兼容性由上游显式保留，公开绘制接口还需要可用的 Canvas、字体与媒体解析器。两者分别通过固定版本、薄模块适配和保存校验落地。既有 Office Oxide 转换、XLSX Rust 补丁和 PPTX 预览各继续承担已验证的数据通路。[DOCX 接口](https://github.com/openooxml/betteroffice/blob/45e96dc3df6c1ec800822d584763fec6cd1f7981/packages/docx/README.md) · [PPTX 接口](https://github.com/openooxml/betteroffice/blob/45e96dc3df6c1ec800822d584763fec6cd1f7981/packages/pptx/README.md)

## 4. 前后端契约

### 4.1 模块运行边界

~~~mermaid
flowchart LR
    A["资源管理器 / 最近文件"] --> B["核心 ModuleDocumentPane"]
    B --> C["模块 React 界面"]
    C --> D["Word / PPT：模块内 WASM 编辑会话"]
    C --> E["Excel：签名 Rust 宿主"]
    D --> F["模块生成 OPC 补丁并校验"]
    E --> F
    F --> G["核心选择目标、暂存和提交"]
    G --> H["磁盘确认、更新保存基线"]
    C --> I["核心关闭守卫、窗口命令和草稿入口"]
~~~

`ModuleDocumentPane` 继续是文档读取、另存、系统打开和生命周期的宿主。模块通过现有签名协议加载 React、Worker、WASM 与相对资源，复用宿主 React、共享 `Button/SectionTabs/IconButton/ConfirmDialog`、应用主题和当前窗口的 Portal。核心处理窗口、文件存取及平台差异，DOCX/PPTX 模型和 XLSX 计算留在各自模块。模块间只共享不含格式依赖的会话和 UI 契约，任何共享 OPC 工具放在 `src-tauri/crates/` 下按需引用。[模块前端契约](taomni-modular-frontend-contract.md) · [共享控件](../src-tauri/crates/taomni-plugin-api/frontend/ui)

每个活跃编辑器由 `docSessionId + epoch` 标识，单调 `revision` 表示已应用的操作，`savedRevision` 表示最后确认写入的编辑位置。加载、提交编辑、刷新布局、保存和恢复均绑定会话。跨标签、关闭、升级或撤销模块会递增 epoch 并释放 Worker、端口、图片 URL、文档租约及 Excel 宿主会话。输入中的撤销用格式引擎原生历史或 Taomni 的批次逆操作，文档层只维护一份历史，使用保存位置或状态身份判定撤销后的脏状态。

| 接口或状态 | 输入与输出 | 生效、失败和并发 |
| --- | --- | --- |
| 模块内部 `apply`，拟新增 | `{sessionId, baseRevision, operationId, actions}` → `{revision, selection, affectedTargets}` | 同一个 `operationId` 重试返回同一结果，版本过期则丢弃并重新请求。一次批次全成功或全拒绝，输入组合只在组词完成后提交。格式模块定义自己的 action 和锚点。 |
| 模块内部 `serialize`，拟新增 | `{sessionId, revision}` → `{bytes, changedParts, diagnosticCodes}` | 每会话一次飞行的保存。基于调用时快照生成输出，收到磁盘确认仅标记该次保存位置，晚到修改仍显示未保存。输出校验失败则保留草稿和兼容回退。 |
| 已有 `document.saveCopy(bytes, options?)` | 文档会话受限回调 → 实际目标路径或取消时的 `null` | §2 已有原生命令完成系统选择与禁止覆盖。区分取消、实际写入、格式/大小和 I/O 错误。按会话能力更新副本位置，见 §1.1。浏览器用 stub 验证 UI 状态。 |
| 拟新增可选 `document.saveOriginal?` | `{requestId, revision, bytes}` → `saved` 含新基线摘要，或 `conflict / read_only / busy / too_large / revoked / io / uncertain` | 核心闭包持有原生租约，模块侧参数没有路径。旧核心缺少该字段时继续提供 `saveCopy`。请求幂等记录受会话与大小预算约束。适用入口见 §4.3。 |
| 拟新增可选草稿回收能力 | `{formatVersion, baseDigest, revision, operations}` → `persisted`，恢复时读回草稿头与变化 | 核心持有按 profile 和模块绑定的存储句柄，模块提供可迁移的版本化描述。截断、旧版本或基线变更进入恢复或另存流程，源文件只在显式保存成功时更新。 |

### 4.2 手术式保存和兼容模式

1. 打开时在原始文件字节上识别 OPC 内容类型、包关系和保护状态，记录可编辑锚点。拒绝超限数据，外部链接只保留其包描述。宏、嵌入对象和远程关系留在内容的保留边界。Word 与 PPT 保留现有旧格式转换流程，转换目标走明确的 DOCX/PPTX 另存。
2. 按操作列出允许变动的 OPC 部件及关系更新。Word 正文改文只改命中的正文 part。修改现有段落样式只更新适用属性。PPT 普通对象移动只改所属 slide XML。Excel 值及公式允许修改所在 sheet、实际受影响公式缓存和必要的计算链/关系。新部件或删除部件必须对应用户发起的结构操作和完整关系清单。
3. 输出以源包为基线。校验 ZIP 成员集、每个未改部件的未压缩字节、所有内部关系目标，以及已改 XML 部件中与操作无关的子树。比对锚点、公式和不透明对象。该约束允许 ZIP 重压缩、条目顺序变化以及明确记录的派生部件更新。无操作保存直接返回原始字节或保持磁盘不写入。
4. 引擎生成的部件与允许范围一致才可用于常规保存。若引擎把无关部件也改写，已有局部 XML 编辑路径能完整表达这次操作时用原包做补丁。仍无法保留时明确拒绝该操作或该文件的增强保存，保留草稿并让用户可复制编辑内容或打开兼容模式。用户主动转换旧格式时明确目标和保真边界。增强会话失败时保留最后确认的操作日志或可恢复文本，避免直接用旧引擎打开后丢掉待保存编辑。
5. 发布验收的可编辑样本同时验证「无需修复提示」「读回目标值」「未改部分及版面保留」。视觉截图与包字节各有证明范围。带签名的文件用只读方式打开，结构编辑保护策略依据各格式的实际保护标记。

### 4.3 原路径保存与本地恢复

该能力由核心增量提供，核心与模块可分别发布。仅向当前用户打开、证实可写的普通本地 DOCX、XLSX、PPTX 文档暴露。临时提供方继续以只读会话显示，兼容模式以会话声明的保存能力为准。PDF、Visio、Project 等保留其格式对应的「另存副本／导出」入口。

- **授权**。拟在本地打开入口登记原生 `documentLease`，固化 profile、窗口、模块 slug/版本、源 canonical 位置、文件和父目录身份及源字节 SHA-256。文件身份、摘要和模块初始读取来自同一打开的句柄。核心从当前查看器的本地来源建立租约，只有持有此租约且原生模组状态匹配的文档会话可以发布。直接传路径的读取/另存命令按原契约运行，不能冒用成原路径保存。应用数据保护、临时来源、符号链接/reparse point、多别名以及不支持安全替换的文件系统须有拒绝或副本回退。
- **提交**。复用 `workspace/atomic_write.rs` 的有界原子写和提交前摘要复查，补充文件/目录身份检查与同一文件的进程内串行化。覆盖前持久化原件备份及事务记录，记录旧、预期的新摘要和请求 ID。目标同目录暂存、同步，经过最后一次源校验再原子替换。Windows 的共享锁占用返回可重试状态。Unix 以提交前复查、原子替换及提交后读回界定保障范围，非协作的外部写入仍可能发生在边界内。结果不确定或进程中途退出后，比对这笔事务的旧、新摘要及实际磁盘摘要，再提供确认、重试或恢复。
- **恢复**。模块数据路径 `plugins/<slug>/data/` 内备份按文档、schema 版本和摘要管理，核心有界写入并向模块备份声明和迁移夹具同步。不同 profile 的恢复数据相互隔离。沿用最近三份原件的初始保留策略，清理只针对通过事务确认的历史项。「恢复上一版本」展示文件名、当前版本、备份时间和将恢复的版本，经相同冲突校验和原子提交写回。首批保存用事务记录恢复确认中的磁盘版本。文档操作日志的崩溃草稿恢复可用独立记录增量交付，恢复后可保存副本或继续编辑。
- **窗口与大小**。系统另存期间切换标签或处理关闭时，写入对象始终绑定发起窗口和保存快照。模块分离窗口按相同所有者检查，撤销租约后中断尚未进入提交的操作。首批服从现有 32 MiB 输出预算及各格式更小的输入限制，以最小受支持预算作为会话能力显示。未来超限处理先测二进制传输，再考虑既有二进制引用或有界分块 API。

### 4.4 Excel 的操作和计算

- `useWorkbookEdits` 改用版本化的可撤销批次与范围选择。第一批支持 `set/clear/paste`，单元格动作带工作表、坐标、输入类型及原始文本。现有单批 128 单元格作为回归起点。超过单帧预算的粘贴在宿主中分块暂存，到提交才完成一笔事务。最大区域受工作簿与会话的明确资源预算限制。矩形粘贴先检查尺寸、锁定/合并、表头/合计行和本地类型规则，失败则整个区域保持原样。文档内复制记录源区域和单元格输入类型。粘贴在宿主按源/目标坐标转换相对引用，保留绝对引用并正确处理混合及跨表引用。系统纯文本仍提供矩形 TSV；Excel 公式与值的处理遵循输入语义。
- 新版 Excel 宿主增加 `workbook/apply` 和 `workbook/view`，声明在同包 `module.json.commands`，保留旧 `workbook/sheet` 和 `copy*` 行为。`apply` 把批次送入会话工作模型。`view` 接收工作簿 ID、修订号、工作表和有界矩形，返回值、公式显示状态及能力位。宿主复用或增量更新 IronCalc 模型，用户移动选区和输入草稿避免生成临时 XLSX。正式保存只对快照执行 `workbook_copy` 和公式缓存/计算链更新。
- 显示明确区分源缓存、宿主计算中、已计算、需要 Excel 重算。宿主对不支持的公式和外部链接保留原内容，避免把空缓存误判成零。晚到旧版本计算结果不覆盖新选择或新修订。冻结、筛选、排序、验证规则按能解释和保存其实际 OOXML 关系逐项交付。排序扩展涉及表格区域、引用和合计行，需独立验证。
- Univer 适配仅存当前与相邻视口的投影，重度操作以块从宿主读取。投影收到计算结果和展示所需类型及样式，公式文本由 Taomni 的公式栏和单元格输入层按当前锚点持有。只允许映射到已验收 `apply` 的网格操作，原生数据编辑子命令、自动计算及 Univer 快照导出不得成为第二个数据源。用一个两个引擎预期有差异的工作簿证明输入、重算、undo、滚动、切表和另存都读取同一个 Rust 结果。适配的发布条件及回退见 DEC-02。


Excel 以 Microsoft 365 桌面 Excel 为主参照，WPS Sheets 补充中文界面与操作对照。逐项核对「在哪里找到命令 → 选什么、按什么 → 当场结果 → 保存后重开」。对照用例同时记录功能结果、功能区和右键菜单位置、适用快捷键，以及按平台实测的差异。

| 增量 | 对照工作流 | 可验收结果 |
| --- | --- | --- |
| 首批核心编辑 | 名称框定位、方向键与 Shift 扩展选区、F2、公式栏、区域复制粘贴、清空、撤销、切表和保存 | 行列标题与范围同步，选区和编辑焦点按原应用行为移动。工作簿内复制公式正确处理相对、绝对、混合与跨表引用。 |
| 常用表格管理 | 基础日期/数字格式、行高列宽、行列插入删除、冻结、筛选和排序、验证、条件格式 | 各命令按选区和数据类型进入上下文。先实现普通范围，再扩展结构化表和合并单元格等对象，保存后核对公式引用、表格关系和规则。 |
| 分析及复杂文件 | 图表、透视表、更多公式、命名范围、打印布局 | 先验证已有对象的保存保留。按数据分析工作流单独交付新建、修改、刷新、重开能力，受跨平台包体、离线数据契约和许可约束。 |

[Microsoft 公式引用](https://support.microsoft.com/en-us/excel/switch-between-relative-absolute-and-mixed-references) · [冻结窗格](https://support.microsoft.com/en-us/excel/get-started/freeze-panes-to-lock-rows-and-columns) · [筛选](https://support.microsoft.com/en-us/excel/get-started/filter-data-in-a-range-or-table-in-excel) · [数据透视表](https://support.microsoft.com/en-us/excel/get-started/create-a-pivottable-to-analyze-worksheet-data) · [Univer 区域与选择](https://docs.univer.ai/guides/sheets/features/core/range-selection) · [Univer 粘贴](https://docs.univer.ai/guides/sheets/features/core/clipboard)

### 4.5 Word 和 PPT 的编辑会话

- **Word**。利用 BetterOffice `createYrsSession/openDocx/saveYrsDocx`，按输入文件保存 package part、原有段落 ID 和会话锚点。界面保留 QName 边界内的段落、run 与表格单元格映射，ID 缺失时使用会话锚点并校验源 XML 对象。渲染页与编辑使用同一布局结果，Taomni 管理选区、IME、光标、滚动和可访问文字。将编辑会话放到模块 Worker，使用必要的本地字体、异步首屏和可见页布局。若 DOCX Worker 绘制受 `OffscreenCanvas` 限制，主窗口只处理受控的布局绘制。字段、嵌套表格及带修订的部分按对象能力决定编辑与只读状态。
- **PPT**。采用 BetterOffice WASM 的 `openPresentation/save` 与版本化编辑，幻灯片、形状、文本范围从会话稳定 ID 映射到相应 OPC 部件。保持当前隔离 iframe `sandbox=allow-scripts` 的加载方式，对 BetterOffice 使用同模块签名入口。固定脚本和 WASM 资源由模块交付。需要时由窗口读取已验签的 WASM 字节，经只接收指定 iframe 的 `MessagePort` 传入，隔离端只启用受哈希约束的脚本和局部 WASM 所需的 CSP 权限，网络、弹窗、应用 IPC 继续隔离。视图取得有界的位图与文本框几何，使用 Taomni 输入层捕获选区、键盘和 IME。画布坐标绑定页面、缩放、CSS 像素与设备像素比，拖拽直到释放才形成一条事务。校验同一 Worker/iframe 在 WebView2、WKWebView 与 WebKitGTK 的实际加载和 CSP，在旧核心或失败设备上回退既有预览与编辑。
- **签名资源与字体**。Vite 构建复制并登记本地 Worker、WASM、字体、许可证和内容散列，避免从原网站动态预加载额外字体。包内仅分发许可明确且对实测语料有用的区域/字重，缺字和字体替代需要在首屏与打印版式中可检测。对齐同字体环境的页数、文本与几何。以实际包大小、标签退出资源回收、内存及交互延迟共同控制上线。

## 5. 归档及其它模块

| 工作包 | 可交付范围 | 格式和风险边界 |
| --- | --- | --- |
| 归档依赖升级 | 独立 CORE 变更。锁定经审核的 zip 9.x，先延续原 deflate 能力，验证 core viewer、插件包验签读取、备份恢复、DeepSeek、LSP。Windows updater 的传递版本与调用路径单独核查，按上游可升级性记录。 | 以实际 `cargo tree` 和产品路径记录依赖处置结果。安全回归断言拒绝无效归档、错误时无发布、合法归档仍可读。 [Cargo 配置](../src-tauri/Cargo.toml) · [回归基线](taomni-modular-frontend-contract.md) |
| 归档功能 | 原有列表/解压之外，先交付 ZIP 新建和独立副本，随后交付 7z 新建及在副本增删成员。AES 为独立功能，默认关闭，启用时校验密码、读取回验、关闭后的任务清理与失败恢复。复用归档状态、暂存和取消契约。 | RAR 保持读取和提取能力。优先放通 APK/JAR 到 ZIP 查看，再独立加入 CAB/LZH 和 ISO 读取。按库的实际编码支持显示可读范围。现有 256 MiB 展开量和 4,096 条目作为可配置默认值，保留输入、单条目及资源安全边界。 [归档实现](../src-tauri/src/viewer/archive.rs) · [cab](https://crates.io/crates/cab) · [delharc](https://crates.io/crates/delharc) · [hadris-iso](https://crates.io/crates/hadris-iso) |
| PDF | 用现有 pdf.js 和 `@cantoo/pdf-lib` 验证旋转页标注坐标、多选页重排、合并/拆分、表单与密码的保存边界。签名保护提示进入插件页面。 | 用户打开原应用可读回表单和标注，区分独立 PDF 标注与绘入页面的结果。使用当前 WASM/Worker 分发方式。 [PDF 页面操作](../src-tauri/plugins/taoffice-pdf/renderer/pdfPageEdits.js) |
| Image | 用 `image-rs + photon-rs` 的可用子集做旋转、裁剪及像素标注。首批导出 PNG/JPEG，从可完整解码的像素源建立撤销历史。 | PSD/RAW 的图层与原始传感器数据用于预览。HEIC 以现有解码入口为主，编码在完成专利和分发核查后单列。常用位图目前由核心路由，若扩展到 PNG/JPEG 的编辑入口，保留核心默认预览，通过显式模块动作或设置启用。 [图像查看器](../src-tauri/plugins/taoffice-image/renderer/ImageViewer.jsx) |
| Project | 保留 mpxj-rs 导入 MPP/MPX/MSPDI 和现有调度，先补多日历例外、手动任务边界及依赖变化时的明确反馈。 | 以 MSPDI XML 输出，在 Microsoft Project 核对日期、关键路径、前置、资源和原有基线。当前 COM 激活环境缺口保留在互操作台账。 [调度实现](../src-tauri/plugins/taoffice-project/renderer/projectSchedule.js) · [历史回执](taoffice-m4-verification.md#project-交换格式语料) |
| Visio | libvisio WASM 依语料改进现有 SVG 渲染与简单形状写入。增加复杂 Master、连接器或 EMF 的保留与保真提示。 | 显示可编辑对象范围和系统应用/SVG/PDF 出口。 [Visio 查看器](../src-tauri/plugins/taoffice-visio/renderer/VisioViewer.jsx) |
| Video | 以原生播放器和 ffmpeg-next 的现有组合继续交付播放、裁剪及兼容转码。字幕轨和多音轨是可独立排期的增强。 | 继续记录 Wayland/AVI 的平台缺口。发行时对应 LGPL 与 H.264 编码分发义务。 [媒体回执](taoffice-media-corpus-verification.md) |

## 6. 实施顺序

开发完成可以按工作包验收。首批 Office 增强版在同一候选版本验收核心编辑、原路径保存、同格式往返和实际签名包。原路径写入的核心契约是首批三个模块生产启用的共同依赖，语料与交互实现可先使用已有副本发布通路验证。zip 升级作为独立的核心变更优先推进，PDF 和后续模块按自身包边界落地。

| 任务 | 代码所有者与直接交付 | 依赖和验收 |
| --- | --- | --- |
| TASK-01 归档版本 | `src-tauri/Cargo.toml/Cargo.lock`、`viewer/archive.rs` 及其它实际 zip 消费者。输出锁定依赖、受影响路径和 XZ/ZIP 等已支持格式的前后对照。 | 可开始。AC-07、V-01/V-06。 |
| TASK-02 编辑会话及基线 | `taomni-plugin-api/frontend/documentDraft.js`、核心 `closeGuard.ts/viewerCommands.ts/ViewerDialogs.tsx`。建立快照和关闭语义、焦点与提交命令，整理 `qa-ui-auto-tests/fixtures/taoffice` 和目标应用对照。 | 可开始。AC-01/02/03/04/05、V-01/V-02/V-04。 |
| TASK-03 核心保存 | `src-tauri/src/commands/viewer.rs`、`viewer/document_access.rs`、拟新增 `viewer/document_commit.rs`、`ModuleDocumentPane.tsx` 与 `mediaStream.ts`。加入当前窗口文档租约、受限原路径写入、备份、外部修改冲突和恢复。命令规划为 `viewer_document_open_edit / viewer_document_commit / viewer_document_close_edit`。核心在可选 SDK 方法里持有租约，模块提交不接受用户路径。同步 Tauri 命令许可、兼容契约和 core-only 回归。 | 与 TASK-02 先落共同接口。AC-01/02、V-01/V-02/V-03/V-06。是首批 Office 发布前置。 |
| TASK-04 Excel | `taoffice-excel/renderer/`、`src/sessions.rs`、`workbook_copy/` 与模块清单。阶段一覆盖区域导航、输入/粘贴、公式、撤销，阶段二增量实现编辑已登记的表格能力；本轮新增 XLSM 只读查看，复用现有只读预览通道，不新增写入入口。Univer 适配和宿主 RPC 代码拆开，前端与宿主分别测。 | TASK-02 的修订号契约。候选包集成依赖 TASK-03。AC-03/AC-09、V-01/V-02/V-03/V-04/V-05。 |
| TASK-05 Word | `taoffice-word/renderer/`、`vite.config.ts` 和清单。将选区、IME、格式和布局接入 0.6.1 的编辑会话，保留兼容编辑；本轮新增文本框的查看与编辑，复用 0.6.1 的锚点与对象选择能力接入框内文字提交。 | TASK-02，生产启用依赖 TASK-03。AC-04、V-01 至 V-05。 |
| TASK-06 PPT | `taoffice-ppt/renderer/`、`vite.config.ts` 和清单。接入文本/普通形状编辑与签名隔离渲染，保持缩略图和现有兼容模式；本轮新增备注编辑、独立新增文本框、基于已知版式新增页、复制与重排页。母版、动画、切换、连接器的查看与编辑作为同批次扩展，启动前先对 BetterOffice PPTX 做专项上游能力复核（spike），确认版式继承、动画时间线、切换参数及连接器几何的读写接口；复核不通过的子集降级为保留性验收并反馈设计调整。 | TASK-02，生产启用依赖 TASK-03。AC-05、V-01 至 V-05。专项复核结论影响本任务工作量与排期。 |
| TASK-07 PDF 和后续模块 | §5 各模块独立制定变更和案例。PDF 的语料补齐可先开始。ZIP/7z 创建及加密在 TASK-01 后独立发布。 | AC-06/07/08、V-02/V-03/V-04/V-06。 |
| TASK-08 联调及发版 | 变更模块的 `module.json`、签名前端资产清单、四平台包、数据/备份/迁移夹具、feature-list、testid 目录、Browser/Native 用例和核心兼容契约。 | 首批 03–06 均就绪后集成，按 §8 上传回执并更新发布记录。V-02 至 V-06。 |

## 7. 决策记录

| 本轮编号 | v2.1 记录与本轮结论 | 状态及依据 | 追踪 |
| --- | --- | --- | --- |
| DEC-01 引擎和自研界面 | D1 的 BetterOffice 主路径直接进入正式实现。采用框架无关 core 和 Taomni 编辑命令、布局与控件。基线包、可验证格式操作及兼容回退属于同一个交付任务。 | D1 用户已定，接入边界为本轮设计决定。 [BetterOffice 证据](#3-上游复核与选型) | AC-04/05，TASK-05/06，V-02/04/05 |
| DEC-02 Excel 网格 | 延续 D2 的混合模式。优先使用 Univer 的网格与可复用的交互能力，Taomni 自研窗口、功能区、公式栏和命令语义。备选现有 React 网格成本较低，可先建相同命令契约，但持续扩展要自研同等交互。IronCalc 计算及 OPC 补丁统一由宿主管理。 | 2026-11-29 用户明确 Excel 的功能与界面操作均以 Office 一致为目标，技术组合交由本轮设计确定。网格通过同一套实际交互和公式隔离用例才启用，兼容入口亦按相同标准判定覆盖度。 | AC-03，TASK-04，V-01/02/03/04/05 |
| DEC-03 首批保存 | v2.1 已提出原件备份并保护只读来源。线框 v1 对照了 A 先发同格式副本和 B 同批交付原路径保存。选定 B，普通本地 DOCX/XLSX/PPTX 的 Ctrl/⌘+S 写回当前路径，另存副本始终为独立命令。核心冲突检查、失败恢复和原件备份是交付组成部分。 | 2026-11-29 用户选择 B。对照线框为 1320×660、Excel 本地工作簿，§1.1/§4.3 为当前行为。 | AC-01/02，TASK-02/03/04/05/06，V-01/02/03/04 |
| DEC-04 归档 | 保留 D7 的先升级再启用 ZIP/7z 创建和加密，RAR 用于提取，配置默认值延续现有。原来把安全依赖和全部归档功能塞进同一阶段，本轮拆成可单独交付的批次。 | D7 用户已定，发布批次为本轮设计决定。 [版本证据](#3-上游复核与选型) | AC-07，TASK-01/07，V-01/06 |
| DEC-05 其它格式 | D3 PDF 沿用 pdf.js；D4 Visio 沿用 libvisio WASM；D5 图像像素编辑、HEIC 编码单列；D6 Project 用 mpxj-rs 读、MSPDI 写；D9 视频及可选轨道增强。 | D3/D6 用户已定，D4/D5/D9 沿用 v2.1 的推荐。 | AC-06/08，TASK-07，V-02/03/04 |
| DEC-06 协同和发布 | D8 的 Loro 只跟踪。D10 沿用 `media` 与候选状态，正式目录提升独立验收。D11 逐个签名包称重，100 MB 门禁继续沿用。 | 沿用 v2.1 推荐，按当前 schema、目录及回执要求细化。 | TASK-08，V-05/06 |
| DEC-07 首批范围扩展 | 新增决策，不替换 v2.1 记录。用户要求将 Word 文本框编辑、Excel XLSM 只读查看，以及 PowerPoint 备注编辑/独立新增文本框/基于已知版式新增页/复制重排页/母版/动画/切换/连接器编辑纳入首批；PowerPoint 嵌入对象仍为保留性验收。 | 2026-11-29 用户决定纳入当前实现。PowerPoint 母版、动画、切换、连接器编辑的上游能力尚未复核，需先完成 TASK-06 专项 spike，结论可能要求调整技术方案；其余项按现有技术路线可直接实现。 | AC-04/05/09，TASK-04/05/06，V-01/02/03/04/05 |

### 7.1 回退与历史变更

- BetterOffice 或 Univer 的失败按输入和操作进入明确的兼容模式，并保留可恢复草稿。已保存文件按格式互操作回归验证，回退模块可以继续预览常规输出。模块新版草稿先经过 schema 兼容读，旧版无法读时由核心保留并提示恢复途径。
- 已安装模块优先走注册表 `rollback` 和 `active.json` 中允许的上一版本，当前有效期为七天。发行端重新签名并提高 `modules.json.sequence`，提交经复验的修复包或按发布规则调整受影响条目。已发布的目录水位保持单调。模块数据按原保留策略处理。 [安装回退](../src-tauri/src/plugin/installation.rs) · [序号校验](../src-tauri/src/plugin/verify/catalog.rs) · [发布增量](../scripts/verify-module-catalog-delta.mjs)
- 改动可能损失格式时，兼容编辑、显式转换与系统应用入口分别对应 §4.2 的语义。办公文件的常规保存以包部件校验为发布条件。v2.1 的自动全量重存回退移出常规保存流程。
- v2.1 对 RAR、MPP、Visio 和 PDF 能力的边界以 §3、§5 和本节为准。依赖判断以锁定版本、许可证、实际入口和语料回执复核。原稿完整文字可由 Git 基线 `a8858804b` 取回。

## 8. 验收和证据

| ID | 操作与可观察结果 | 工作包及验证 |
| --- | --- | --- |
| AC-01 原路径和副本 | 对三个干净的本地样本分别编辑、按 Ctrl/⌘+S。重开同一路径读到编辑值，未改 OPC 部件摘要一致，备份摘要等于保存前文件。继续编辑再点「另存副本」，取消后选区与状态正确，成功时得到新路径且原文件仍显示待保存。远程、归档、附件和签名样本保持适用的只读操作。 | TASK-02/03/04/05/06 · V-01/02/03/04 |
| AC-02 事务与恢复 | 两个窗口编辑同一文件，在一次保存后第二个提交返回冲突。外部修改、版本切换、锁定、提交前失败和超限均保留草稿与当时的磁盘版本。替换后中断则在重启时依据实际摘要核对事务结果。可用同一受限写入机制恢复指定备份。 | TASK-02/03 · V-01/02/03 |
| AC-03 Excel | 输入公式和类型明确的值，Shift 扩展选区，F2 后通过公式栏定位，跨范围粘贴，Enter 完成并移动，撤销/重做后选择与值一致。相对、绝对、混合引用及跨表结果在 Rust、界面和原应用一致。超边界、损坏或受保护区域拒绝整批改动。 | TASK-02/04 · V-01/02/03/04/05 |
| AC-04 Word | 在有同段多 run、页眉、表格、图片和文本框的样本中选区输入中文、拆分段落、设粗体、改现有表格单元格并按 Ctrl/⌘+Z 回退；另选中已有文本框编辑框内文字并保存重开。保存后 Word/WPS 读到最终正文、格式及文本框内容，未涉及的部件及复杂对象保持原值。 | TASK-02/05 · V-01/02/03/04/05 |
| AC-05 PowerPoint | 选择第二页，在画布定位文本框并提交中文；编辑备注、独立新增文本框、基于已知版式新增一页，并对已有页做复制与重排。移动可编辑形状后撤销和重做，切页及缩放后命中位置正确。对样本中的母版版式、动画、切换效果和连接器分别做一次只读校验加一次编辑操作，确认几何、时间线和参数按预期更新。PowerPoint/WPS 重开同一路径，读到文字、位置、备注、新增页及母版/动画/切换/连接器的改动，未涉及的嵌入对象保持原值可读。 | TASK-02/06 · V-01/02/03/04/05 |
| AC-06 PDF | 修改表单，在旋转页标注并重排 PDF，再重开核对控件值、位置、页序。密码错误与不支持结构显示原因，已打开页仍可恢复查阅。 | TASK-07 · V-02/03/04 |
| AC-07 归档 | ZIP 更新后已合法的 ZIP/7z/RAR/TAR 等仍可预览和提取，归档异常时留下可理解的错误与可恢复暂存。启用新功能后，创建的 ZIP/7z 能用原应用核对成员与摘要，取消、密码失败及目标碰撞均不会发布不完整文件。 | TASK-01/07 · V-01/02/03/06 |
| AC-08 其它模块 | Image 导出后核对像素转向/裁剪。Project 重开 MSPDI 核对关键路径和时间。Visio 核对页、形状及未改 part。媒体保留可播放、定位和导出证据。 | TASK-07 · V-02/03/04 |
| AC-09 Excel XLSM 查看 | 打开 XLSM 样本，核对工作表、单元格值与公式结果渲染正确，宏模块按原样保留且不可编辑，不出现写入或另存入口。 | TASK-04 · V-01/02/04 |

### 8.1 验证层与三端运行

| ID | 执行方式及验收信号 | 基线或状态 |
| --- | --- | --- |
| V-01 本地单元、契约、构建 | `pnpm check:refactor`，对应 `pnpm exec vitest run <受影响文件>`，`cargo fmt --manifest-path src-tauri/Cargo.toml -- --check`，从 `src-tauri/` 运行核心 viewer、workspace 原子写和各原生宿主的目标 `cargo test`。使用各模块生产 Vite 配置构建，查签名资源输入、旧核心可选字段和 no-op/脏状态/重试。 | 接续 `closeGuard.test.ts`、`workbookEdits.test.js`、`wordXml.test.js`、`presentationPackage.test.js`、`workspace/tests/atomic_writes.rs`。新实现待执行。 |
| V-02 GitHub 浏览器 | `TC-TAOFFICE-019/021/039/051` 继续验证原有导航、工作区内容和显式另存。为增强网格、Word/PPT 编辑面、冲突及草稿新增规则映射用例，拟用 `TC-TAOFFICE-061` 至 `TC-TAOFFICE-068`，提交前核对编号。另测只读、未安装、停用和失败回退。`ModuleDocumentPane` stub 只用于操作状态，系统对话、权限与磁盘结果交给 V-03。 | 新行为待执行。 |
| V-03 GitHub Native / 签名候选 | `qa-ui-auto-platforms.yml` 选影响用例、`ui-contract` 和完整 `crash-regression`，首次回执同时验证 `assert_no_runtime_errors`。`head` 固定提交，`scope=selected`，`modes=browser,native`，`native_release=true`，候选模块在签名完整安装环境运行。覆盖 Windows WebView2 锁定/替换，macOS WKWebView 原生菜单及实际键盘输入，Linux WebKitGTK 的 X11 与适用 Wayland。macOS x86_64 与 arm64 的构建和签名分别记录，桌面证据按实测架构注明。 | 现有副本 `020/022/040`，重算 `035/036`，PDF `017/018/033/034`，旧格式 `049/050、053/054、059/060`。各新场景待执行。 |
| V-04 格式互操作语料 | DOCX/XLSX/PPTX 各沿用或补足 20–50 份许可明确的真实样本，按普通、复杂保留、只读/拒绝、CJK/字体、旧格式分组。每份先验证原件能打开，再执行目标编辑。记录操作、输入/输出 SHA-256、允许变动部件、所有未改 part 哈希、Word/Excel/PowerPoint 与 WPS 应用版本、重开/修复提示、实际值与关键截图。签名 Windows QA 产物用具备 Office/WPS 的环境核对，其他系统原生结果单独记录。 | 前一批的 reopen 记录可复用做基线。历史 WPS PPT 五份提取差异保留，可分别作模型读回与 PDF 导出对照。新增强会话待验证。 |
| V-05 性能与大小 | 固定基线与候选各自的 SHA，使用同一硬件、字体、样本和采样方式比较首次打开到可编辑、按键/滚动到首帧、公式结果完成、序列化到持久提交、连续开关标签后的内存。记录 p50/p95 和原始样本。Excel 含跨窗口的大稀疏表、8×16 区域和超过单次 RPC 的批量操作、跨表重算。Word/PPT 含多页、多图和混合 CJK 内容。四平台包的签名身份和字节数一同归档。 | 100,000,000 字节包门已存在，Office 增强性能基线待实测。 [采样机制](../qa-ui-auto-tests/ci/file-open-responsiveness.md) |
| V-06 发布和核心边界 | 核心-only 无 Office 引擎和独立模块依赖进入，归档、文本 viewer、备份、模块生命周期按受影响路径验证。改动模块运行四目标生产包与签名资源校验。使用 `qa-modular-gates.yml` 及其子工作流收齐源 SHA 匹配的 G1–G11；保存签名身份、runner image、build identity、case digest、模块包摘要、选择、原始回执和报告。 | 核心变更和候选产品回执均待执行。 [GitHub QA](../.github/workflows/qa-ui-auto-platforms.yml) · [G1–G11](../.github/workflows/qa-modular-gates.yml) · [崩溃回归](../qa-ui-auto-tests/ci/crash-regressions.md) |

V-03 的保存与恢复按以下顺序验收。用指定签名版本启动隔离 profile，在文件管理器打开夹具并记录基线摘要。覆盖选区、中文输入、快捷键、菜单保存、同路径重开、原件备份、两窗冲突、外部修改、系统另存取消、提交阶段强制退出后的磁盘核对。支持持久草稿后再验收可恢复到最后确认的修订。每个场景读回实际文件及 UI 可见值，关闭后核对 Worker/host 会话及暂存清理。原生证据由 GitHub 工作流执行，失败或跳过在台账保留原因。运行中下载已完成的 shard，原样保存回执路径和摘要。Project 原应用读回需独立记录可用安装和 COM 状态。

### 8.2 UI-STANDARD 用例映射

| 控件和入口 | 规则 | 可观察结果 |
| --- | --- | --- |
| 功能区、工作表标签和工具栏 | UI-TAB-02、UI-BTN-03、UI-TIP-02、UI-FND-03a、UI-FND-13 | 键盘可到达、禁用原因可见、提示显示有效键位。浅色、深色、跟随系统与字号两端在当前和分离窗口均可用。 |
| Word 纸张、Excel 网格/公式栏、PPT 缩略图与画布 | UI-INP-06、UI-FOC-02、UI-LST-05、UI-KEY-05/07、UI-PAT-15 | 纯键盘编辑可完成。IME 组词期间保持选区及未提交文本，退出后焦点返回。缩略图位置和选择区有视觉及可访问反馈，命令一次生效。 |
| 原路径提交、另存、冲突及关闭 | UI-DLG-12、UI-FBK-03/04、UI-DST-05、UI-FOC-02 | 状态和可执行动作可见，系统对话属于发起窗口，取消后不会丢弃草稿或改变当前文件，恢复时结果可读回。 |
| 导航栏缩放、面板和内容 | UI-ZOOM-02/03、UI-FND-04、UI-PNL-02 | 字号不改变文档原有样式。缩放时保留内容锚点、焦点和未保存输入。若新增可调整分隔条，键盘调整、默认尺寸和恢复均进入用例。 |

改动用例为每条规则填写 `ui_standard`、requirement、step 与可观察断言，更新 `qa-ui-auto-tests/feature-list.md` 及对应 testid 条目。优先沿用现有 `taoffice-excel-edit-cell`、`taoffice-excel-save-copy`、`file-viewer`，计划为当前原路径按钮和冲突入口补 `taoffice-document-save`、`taoffice-document-save-conflict`。用户文档表面使用现有内容样式作用域。若实现产生新例外，在规范 §9 登记表面、范围和验证。 [验收规范](ui-standard/ENFORCEMENT.md)

### 8.3 发布边界

核心-only zip 修复走核心安装包和 `latest.json`，带入最后验证的模块目录。仅模块变化发布各平台 `.taomni-plugin`、`.minisig`、`SHA256SUMS`、签名目录与原 `legacyUpgrade` 名册。首批原路径保存同时涉及核心与模块，使用同源候选包验证，依据各自签名门发布两个清单。发布后仍应兼容旧核心上的副本模式。稳定提升单独核对 `TC-TAOFFICE-005`、各模块签名包用例和目录规则。 [发布规则](../AGENTS.md) · [模块发布](../.github/workflows/release-modules.yml)

本轮实查了仓库源码与锁文件、历史回执、Office/WPS 官方说明、发行包元数据及上游 API。布局线框用于确定首次保存语义。BetterOffice 的模块内实际保存、Univer 的三端交互隔离、原路径事务及本节的新增产品验收属于后续任务。

## 9. 后续规划

本节登记当前仍在"后续增量"之外、尚无 TASK/AC 绑定的功能缺口，供下一轮设计或独立 backlog 排期参考。除 §7 DEC-07 纳入首批的项目外，以下内容维持延后状态，暂不分配代码所有者与验收编号。

| 模块 | 延后项 | 当前处理方式 | 备注 |
| --- | --- | --- | --- |
| Word | 列表、表格增删行、图片插入 | 保存/重开只验证原值保留，不提供编辑入口 | 可在 TASK-05 后续迭代中按 §1 首批体验的延伸逐项排期 |
| Word | 修订、批注、复杂域、SmartArt、嵌入对象 | 优先做保留性验收（确保不丢失/不损坏），不做编辑 | 涉及协作与版式语义，需要独立评估工作量 |
| Excel | 常用数字格式与列宽、冻结、按区域筛选和排序 | 分别交付，具体顺序未定 | 建议在 TASK-04 阶段二中逐项拆分 |
| Excel | 验证规则、条件格式 | 需进一步扩展验证 | 依赖 TASK-04 阶段二完成后评估 |
| Excel | 图表、透视表 | 进入后续工作流，首批只验证未编辑对象随原包保留 | 需要独立的渲染与交互方案评估，不与 §1 首批共用排期 |
| Excel | XLS / XLSB / ODS 写入；XLSM 写入 | 现状为只读预览（XLSM 另有首批只读查看，见 §1、TASK-04），均无写入入口 | 写入需额外的格式兼容评估，当前无时间线 |
| PowerPoint | 嵌入对象 | 优先做保留性验收 | 与 Word 嵌入对象同类缺口，可合并评估 |
| PDF | 数字签名、PDF/A | 另立范围，不属于本轮设计 | 需单独立项，当前文档不覆盖其技术路线 |

以上各项均未分配 TASK 编号、代码所有者或验收标准，也没有对应的决策记录（DEC）。如需推进，建议先补充独立的技术复核或 spike，确认上游依赖的实际能力边界，再决定是在本设计文档追加新版本（如 v2.4）承载，还是另开独立的 backlog/路线图文档跟踪。
