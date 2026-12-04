# TaOffice 重设计方案 v2.25

| 文档版本 | 原型版本 | 产品代码基线 | 修订日期 |
| --- | --- | --- | --- |
| v2.25 | Word / PPT v2.3，Excel v2.4，PDF v2.6 | `feat/taoffice-document-modules @ 69ac13e2f` 起 | 2026-12-03 |

- TASK-19 工作表状态栏显示选区地址、非空单元格计数、数值平均值及求和。整行整列包括屏外单元格。采用 WPS 实测计数口径，其中公式结果参与计算，文本参与非空计数。TC-169 校验普通选区与标题选区，以及清除、撤销后的实时结果，对应 UI-A11Y-03 和 UI-KEY-04。
- TASK-19 行列标题菜单「清除内容」及 Delete 对整条选区执行一次可撤销操作，含隐藏单元格与其他分页的内容。选区含受保护表头时整批拒绝。对应 UI-POP-01、UI-KEY-04 和 TC-TAOFFICE-168。[WPS 行标题菜单](taoffice-research/wps-linux-20261203/sheets/context-row-header.webp)
- TASK-19 工作表标签末端增加「新建工作表」加号。即使起点是第一张表，WPS 也在最后追加并选中新表。TaOffice 复用工作簿插表与撤销事务，新表从 A1 开始编辑。图标名称、提示、键盘激活与新建焦点对应 UI-ICO-05、UI-TIP-02、UI-PAT-15、UI-FOC-02。[WPS 实机对照](taoffice-research/wps-linux-20261203/sheets/add-worksheet.png)
- TASK-19 表签双击对齐 WPS 实机。可写工作表在原位全选名称，Enter 确认，Esc 取消并返回表签，重复表名在原位纠正。Native TC-TAOFFICE-157 验证焦点、直接读回工作簿和重开，关联 UI-INP-07、UI-INP-09、UI-FOC-02。[WPS 对照](taoffice-research/wps-linux-20261203/sheets/tab-rename.png)
- v2.25 将八个 TaOffice 工作区与 Tao Notepad 的主菜单统一为工具栏最左侧的三横线按钮。文件和窗口命令由工作区负责，文档模块按当前文档状态提供编辑、格式、视图、放映等子菜单。Notepad 保留九类菜单及最近文件、宏和窗口列表。上下方向键选择，右键进入下一级，左键或 Esc 逐级退回，Enter 执行。对应 UI-BTN-03、UI-TIP-02、UI-POP-01 和 UI-FOC-02，用例 TC-TAOFFICE-124/125、TC-UIC-011。
- v2.23 增加本机 WPS 桌面逐命令采集、对象右键菜单、逐项实现和 Native 文件读回。实施顺序见 §6.2。
- v2.22 记录 Word 阅读视图长段落换页与跨页查找、PPT 段落列表及待补原生证据，对应 TASK-05、TASK-06、TASK-15、AC-04、AC-05、AC-18。
- v2.21 补齐 Excel 边框的线条颜色和样式、色样与线样、范围复用及 XLSX 读回。同步 Excel 原型和 TASK-04、TASK-15、AC-03、AC-18。
- v2.20 补齐 Word 分节页码、Excel 单元格边框、PPT 选区字体与主题色、PDF 阅读工具与标注焦点，对应 TASK-04 至 TASK-07、TASK-15、AC-03 至 AC-06 和 AC-18。
- v2.19 增加 Word 分节页眉页脚、Excel 下划线与垂直对齐、PPT 字符与段落命令、PDF 文本标记的实现和验收入口，追踪 TASK-04 至 TASK-07、TASK-15。
- v2.18 明确本机 WPS 高保真对照、本机优先验证和 GitHub 批量复验。
- v2.17 补齐 Word 的连续节与节级页面方向，对应 TASK-05、TASK-15、AC-04 和 AC-18。
- v2.16 补齐 PowerPoint 的幻灯片浏览与备注页视图，对应 TASK-06、TASK-15、AC-05 和 AC-18。
- v2.15 补齐 PDF 原型的缩略图和大纲页签、独立查找栏与状态栏缩放滑块，对应 TASK-15 和 AC-18。
- v2.14 增加 Word 混合格式编辑、Excel 选区外观、PPT 紧凑备注和 PDF 连续阅读，对应 TASK-15 和 AC-18。
- v2.13 补充 Office 365 与本机 WPS 对照后的功能区、字体与段落、公式栏、幻灯片缩放及备注布局。参见 §1.2、TASK-15 和 AC-18。
- v2.12 增加 diagrams.net 经典编辑器与 `.drawio` 默认保存规则。参见 TASK-14、DEC-16 和 AC-17。
- v2.11 增加 Explorer 新建 TaOffice 文件及配套核验。参见 TASK-13 和 AC-16。
- v2.10 收录会话新增的独立工作区、旧版与宏文件、Project 工作簿与 MPP、Visio 双向 draw.io 交换。§6 的实施表和追踪表共同作为开发入口，§8 逐项验收。
- v2.8 确认的六项验收调整继续按 DEC-09 执行。v2.9 将后续评审采纳的草稿、保存传输、Microsoft 365 分批工作流、编辑器验证及其它格式交付决策写入 DEC-10 和 TASK-02 至 TASK-09。[四份原型评审与确认记录](taoffice-redesign-v2.6-review.md) · [全系列技术选型评审](taoffice-redesign-selection-review.md)
- 四份产品原型为 [Word](taoffice-prototype-word.html)、[Excel](taoffice-prototype-excel.html)、[PPT](taoffice-prototype-ppt.html) 和 [PDF](taoffice-prototype-pdf.html)。[恢复与草稿状态原型](taoffice-prototype-recovery.html) 单独演示跨模块流程。
- 交付对象为 Windows、macOS、Linux 的 Taomni 桌面端。模块可分项实施。PDF 宿主的依赖闭包、Excel 表筛选与排序、MPP 的原应用互操作等证据缺口见全系列选型评审。核心原路径保存与 Office 三件套同期交付，Excel 的功能和界面操作以桌面 Excel 为对齐参照。
- 设计目标是在 Taomni 中完成 Office 365 / WPS 的常用桌面工作流。打开文件，在页面、网格或画布中修改内容，撤销或重做，保存成原格式，再用原应用继续工作。Office 三件套是体验主线，PDF、图像、Project、Visio、媒体和核心归档按各自的工作流交付。
- 程序沿用 Taomni 官方模块生命周期和离线处理方式。允许现有模块原生宿主及随签名包交付的 Worker/WASM。运行时依赖限于模块及其签名资源，项目原有的 JVM、.NET、独立转换服务和外部 sidecar 约束继续适用。文档模块包上限按现有发布器的 100,000,000 字节执行。[模块前端契约](taomni-modular-frontend-contract.md) · [包体积检查](../scripts/compose-modules-manifest.mjs)

## 1. 用户体验和首批范围

Word、Excel、PPT、PDF 以四份高保真原型为布局和交互参照。功能区保持紧凑的命令分组与选中标签。窄工作区通过「更多」访问收合分组，保留输入和当前选区，Escape 返回触发按钮。PDF 的填写控件按当前页的实际表单坐标放置。字段列表可查看其它页面的字段。主窗口的文档标签与应用导航沿用 §5.3，具体功能按本节范围与 §8 验收。

下表首批列出的每一项都要求保存后在原应用读回；读回失败即该项不验收。

| 场景 | Office 365 / WPS 参照 | TaOffice 首批可验收体验 | 后续增量 |
| --- | --- | --- | --- |
| Word 改合同、通知和表格 | 页面内选区、直接输入、段落和字符格式、撤销、查找、文本框、页面设置 | 在页面内跨行选择并输入中文，拆分或合并普通正文段落，在已有表格单元格编辑，切换粗体和内置段落样式。一次粘贴或一次 IME 提交可一次撤销，查找定位到正文。选中现有文本框后双击或按 Enter 进入文字编辑，改字后保留原锚点和文字宽度，Esc 退出不改动正文选区。改纸张方向、1.5 倍行距和段落缩进后页面即时重排。以上各保存一次，用 Word 或 WPS 重开同一路径读到新正文、新文本框文字和新的版面参数，未编辑的图形、表格和文本框保持原样。首批同时保留已有批注及其锚点、修订、复杂域、SmartArt、嵌入对象、艺术字、页眉页脚和符号。 | 第二批提供合同批注、跟踪插入与删除、接受或拒绝修订（AC-11）。其余增量包括列表、表格增删行、图片与形状插入、拼写检查、限制编辑。 |
| Excel 更新业务台账 | 活动单元格、公式栏、区域复制粘贴、撤销、冻结、筛选、排序、数字格式与查找替换 | 工作表标签、行列标题和公式栏同步。支持区域选择、键盘移动、F2/双击、矩形纯文本粘贴、清空范围及批量撤销。基本值类型和公式分开处理，复制公式时遵守相对、绝对和混合引用规则，跨表依赖结果在编辑后可见。对所选区域应用货币或百分比数字格式、调整所选列宽、冻结首行首列、按列启用自动筛选并按该列升降序排序、用查找替换改单元格文本。筛选后隐藏行与筛选条件一致，排序后表格区域、引用与合计行仍指向正确单元格。以上各保存一次，用 Excel 或 WPS 重开同一个 XLSX 读到格式、列宽、冻结位置、筛选条件与排序结果。从选区创建基础柱形图，修改数据后重开可见新图值。保留原表、既有透视表、条件格式、图表与合并单元格。 | 第二批从台账区域建表并创建、刷新数据透视表（AC-11）。其余增量包括切片器、迷你图、行高、行列插入删除、更多格式与验证规则、查找替换的格式与公式匹配。 |
| PowerPoint 修改现成演示稿 | 普通视图的缩略图、画布、选区、备注、母版、切换、动画和撤销 | 在画布双击定位已有文本框，输入、撤销并保留格式，对受支持的普通形状做移动和缩放。左侧选页、主画布与状态栏同步，键盘可编辑选中对象。缩略图拖拽重排页、Ctrl/⌘+D 复制页、Delete 删除页；基于已登记版式新增页并写标题与正文；从「插入」新增独立文本框并输入；为页设切换效果、为对象设动画；在两个形状之间画连接器；在备注区写演讲备注；把已有母版版式套用到当前页。以上各保存一次，用 PowerPoint 或 WPS 重开同一路径，读到文字、位置、页序、备注、新增文本框、切换与动画标记，连接器两端仍附着，母版引用仍指向原母版部件。从当前页开始放映，按次播放两个对象动画，退出后返回该页。保留嵌入对象、SmartArt、批注文本、符号、图片与媒体。 | 第二批提供本地插图、缩放、对齐与叠放次序（AC-11）。其余增量包括表格、形状快速样式、媒体插入、查找替换、放映导出与节管理。 |
| PDF 查阅并整理 | 搜索定位、表单、高亮/批注、旋转或重排页面 | 巩固当前文本搜索、原生表单、标注、合并拆分和页面操作。对表单值、页面顺序及标注坐标做读回验收。加密文件解密后可编辑并写回；普通表单和批注可增量或完整保存，永久涂黑与清理须完整重写并移除指定的敏感内容和旧修订。按 Ctrl/⌘+S 写回原路径。 | 数字签名及 PDF/A 另立范围。正文重排属于 Word 工作流。中文扫描件的 OCR 文字层单列后续评估，用真实扫描件的识别效果和随包模型体积确定范围。 |

参照已核对官方键盘和使用说明。Word 的编辑单位是当前选区，Excel 的 F2、Enter 与 Shift+Enter 都取决于单元格和编辑状态，PowerPoint 的普通视图区分缩略图与画布焦点，WPS 在 Windows 用 Ctrl+S、在 macOS 用 ⌘S。Microsoft 365 的 AutoSave 面向 OneDrive/SharePoint，TaOffice 的本地手动保存与崩溃草稿恢复采用分开的状态和命令。[Word 键盘](https://support.microsoft.com/en-us/accessibility/word/keyboard-shortcuts-in-word) · [Excel 键盘](https://support.microsoft.com/en-us/accessibility/excel/keyboard-shortcuts-in-excel) · [PowerPoint 普通视图](https://support.microsoft.com/en-us/powerpoint/training/choose-the-right-view-for-the-task-in-powerpoint) · [PowerPoint 键盘](https://support.microsoft.com/en-us/accessibility/powerpoint/use-keyboard-shortcuts-to-create-powerpoint-presentations) · [WPS Docs](https://help.wps.com/c/wps-docs) · [WPS Sheets 粘贴](https://help.wps.com/c/wps-sheets-quick-start/2101962058915512321-wps-sheets-copy-paste-and-cut-feature-guide) · [WPS Slides 保存](https://help.wps.com/c/wps-slides-quick-start/2104502262621130753-wps-slides-save-and-save-as-feature-guide) · [Microsoft AutoSave](https://support.microsoft.com/en-us/office/collab-files/what-is-autosave)

首批采用各格式已有的工作区构图。顶部使用可折叠的分组命令，常用命令可从菜单和键盘调用。Word 保留纸面和缩放，Excel 保留公式栏和工作表标签，PPT 保留左侧缩略图和中央画布，PDF 保留工具栏与缩略图/大纲。底部显示当前选择、页或工作表，以及与该模块有关的缩放。窄窗先合并次要命令到「更多」，缩略图和大纲可收合，内容区焦点保持。界面主题随 Taomni 设置，内容颜色、样式和字号随文档，控件使用仓库令牌和应用图标，产品标识使用 Taomni 的资产。[现有 Windows 编辑界面](taoffice-research/office-windows-editing-f6388728b.jpg) · [UI-STANDARD](ui-standard/UI-STANDARD.md)

### 1.1 保存、撤销和焦点

1. 从资源管理器或最近文件打开到同一查看器。当前文件范围有保存能力时显示对应命令，已签名、保护或解析边界之外的内容显示原因和「用系统应用打开」入口。可编辑锚点和只读内容由每个格式会话检测。
2. 编辑后把标签记为未保存。正文/网格/画布先处理选区和输入。快捷键、菜单和工具栏调用同一命令，IME 组词期间暂缓提交。一次粘贴、一次段落格式或一次拖拽完成作为一个撤销单位。系统保存对话框取消后回到原选区或触发器。
3. 普通本地 DOCX/XLSX/PPTX/PDF 按 Ctrl/⌘+S 原路径保存。保存成功更新当前文档基线，检测到磁盘版本变化时保留当前草稿，只提供「查看磁盘版本」「另存副本」两个出口。「仍然覆盖保存」不在首批，强制覆盖会绕过提交前摘要复查，属后续增量，首批不得实现。另存成功后显示副本名和「打开副本」。当前本地文档的原路径、基线和未保存状态继续以原件为准。只支持副本的会话用最后一次成功副本记录保存位置。
4. 关闭或退出统一进入查看器的未保存确认。确认当前修订已写回，或用户明确丢弃该修订后关闭。已启用可恢复草稿的模块还提供「保留草稿」，核心确认该草稿的当前修订已完整落盘后关闭。停用或切换版本时由核心在撤销文档会话前完成同一决策。

| 操作及焦点 | Windows/Linux | macOS | 菜单与结果 |
| --- | --- | --- | --- |
| 保存当前文档，焦点在其编辑区或工具栏 | Ctrl+S | ⌘S | 文件菜单显示实际目标「保存」或「另存副本」，一次投递，等待实际的磁盘写入结果后更新状态。 |
| 撤销、重做，焦点在内容区 | Ctrl+Z / Ctrl+Y | ⌘Z / ⌘⇧Z | 编辑菜单和工具栏作用于当前文档的同一历史。文本输入尚未提交时先由输入控件处理本地历史。 |
| Excel 活动单元格编辑 | F2 或双击进入单元格，Enter/Shift+Enter 提交并上下移动，编辑中的 Tab/Shift+Tab 横移，Esc 取消 | 同样的工作表局部按键，系统键盘可能需要 Fn+F2 | 单击或用 Tab 进入公式栏即可编辑。公式栏的勾号提交并留在原单元格，叉号取消并回到原单元格。浏览状态的 Tab 可离开网格。 |
| 查找、关闭当前标签 | Ctrl+F / Ctrl+W | ⌘F / ⌘W | 查找后 Esc 恢复触发焦点。关闭复用窗口自己的草稿对话框及原生菜单分发。 |

键盘句柄只在活跃窗口与选中文档生效，遵从有效键位映射。Excel 和 Word 的输入控件、PPT 画布编辑入口都检查 `isComposing` 和键码 229。正文文档 Tab 与功能区 Tabs 各自处理导航。跨窗口切换、弹窗忙碌期间的重复保存及系统菜单重复投递列入三端验证。[macOS 验证准则](../.agents/skills/qa-ui-auto/references/macos-ui-compatibility.md)

### 1.2 Office 桌面体验对齐

TaOffice 系列以本机 WPS 桌面版作为高保真对照。对 WPS 支持的格式，在相同窗口尺寸、字体和缩放下打开同一份实际文件，逐项核对布局、按钮与命令分组、文档呈现、编辑时的选区和焦点、撤销以及保存后重开。Word、Excel、PPT、PDF 同时按四份已评审原型实施，外围控件遵循 UI-STANDARD。Microsoft 365、Microsoft Project、Microsoft Visio 和 diagrams.net 的原应用读回沿用各验收项要求。记录应用版本、输入摘要、操作步骤、对应画面与实际读回值。[Word 原型](taoffice-prototype-word.html) · [Excel 原型](taoffice-prototype-excel.html) · [PPT 原型](taoffice-prototype-ppt.html) · [PDF 原型](taoffice-prototype-pdf.html)

- Word 在「开始」保留紧凑的字体、段落、样式和查找命令。字体、字号和字符样式以当前文本范围为目标，段落对齐以当前段落为目标。标题和正文从 DOCX 样式及主题取有效格式。用同一份含多 run、标题、表格与中文的文档检查编辑态显示、撤销和原路径重开。[Word 选区功能区](../src-tauri/plugins/taoffice-word/renderer/WordFormatRibbon.jsx)
- Excel 的名称框、取消、提交、公式标记和可编辑输入由左至右组成公式栏。选择公式格时，网格显示结果，公式栏显示原始表达式。编辑时两个入口同步当前输入，提交后按工作簿会话重算。行列标题与行高使用紧凑尺寸，与深浅主题及用户字号一起验收。[Excel 工作表](../src-tauri/plugins/taoffice-excel/renderer/Worksheet.jsx) · [Excel 桌面快捷键](https://support.microsoft.com/en-us/accessibility/excel/keyboard-shortcuts-in-excel)
- PPT 的缩略图栏贯穿画布和备注区域，备注位于当前页画布下方。状态栏提供缩放滑块、步进按钮、可编辑的百分比与「适应窗口」。画布位图和可编辑对象共用缩放坐标。自动适应、手动缩放、滚动和切页后核对同一形状命中及可编辑性。[PPT 画布视口](../src-tauri/plugins/taoffice-ppt/renderer/SlideViewport.jsx)
- Word、Excel 与 PPT 的功能区按当前工作区可用宽度和每组控件的实际占宽排布，空间不足的整组命令按顺序进入「更多」。展开后可直接操作表单和按钮。Escape 关闭当前对话框并回到原命令，后续 Escape 依次收起已显示的工具提示和「更多」。[共用功能区](../src-tauri/crates/taomni-plugin-api/frontend/ui/DocumentRibbon.jsx)
- Word 的编辑段落按 DOCX run 绘制字体、字号和字符样式。浏览器和 WebView 在可编辑段落内执行点选、拖选和键盘选区。文本位置继续使用 UTF-16 偏移，与文档模型、查找命中、批注锚点和重新分页后恢复的选区相对应。输入法保留组合期间的原生光标与格式，结束后按一次编辑提交。 [Word 段落编辑](../src-tauri/plugins/taoffice-word/renderer/WordParagraphEditor.jsx)
- Word 打开有连续节的 DOCX 时按节定义和纸张大小安排页面。相同纸型的连续节可共用一页。改变当前节方向后，从目标节起按该纸型重新布局。撤销恢复原节方向和分页。保存只更新目标节的纸张属性。 [Word 纸张布局](../src-tauri/plugins/taoffice-word/renderer/wordPageLayout.js)
- Word 在阅读与编辑中按实际页序处理 DOCX 的奇数页、偶数页分节。补页沿用上一页的纸型，正文和页眉页脚留空。阅读器补页后选择该节的首页、偶数页或默认页眉页脚，并按同类型继承上节的定义。编辑视图用相同规则定位已识别的页眉文本框。TC-TAOFFICE-139/140 核对实体页序、补页、选区编辑和保存后的原有关系。阅读模式识别页眉页脚中普通和复合 PAGE、NUMPAGES 域，按节重启页码并遵循罗马数字和十进制格式，编辑模式支持独立的页眉页脚字段段落。 [阅读分页](../src-tauri/plugins/taoffice-word/renderer/wordPreviewSections.js) · [页眉页脚选择](../src-tauri/plugins/taoffice-word/renderer/wordPageDecorations.js)
- Word 阅读视图按纸张正文区域测量普通段落，跨页时保留行内格式。连续节和手动分页符参与同一页序，查找将自然换页的片段视为同一段落，缩放保留分页结果。TC-TAOFFICE-149/150 核对七张实际纸页、查找、页码重启与源文件摘要。本机 WPS 使用同一 DOCX 导出七页，正文第 15 行从第 2 页开始，第 4 页为空白，附录页脚显示 Page 9 of 7。签名 Native、多栏、脚注、复杂表格跨页、复杂编辑装饰与实际打印按 AC-04 接续。 [阅读长段落排版](../src-tauri/plugins/taoffice-word/renderer/wordPreviewFlow.js)
- Excel 在「开始」提供字体、字号、粗体、斜体、单下划线、删除线、字体色、背景填充、水平与垂直对齐和自动换行。工作表获焦时 Ctrl/⌘+U 切换整块选区的单下划线。上、中、下对齐在现有行高内排版。混合状态按选区显示，色板主按钮复用上次颜色，关闭色板后焦点回到触发按钮。单下划线和垂直对齐写入 XLSX 样式及目标单元格，保留已有公式、表格、主题字体及上下标。每次格式操作是一个撤销步骤，两项命令沿用工作簿快照历史的容量限制。 [Excel 外观命令](../src-tauri/plugins/taoffice-excel/renderer/WorkbookFormatRibbon.jsx) · [工作簿样式写入](../src-tauri/plugins/taoffice-excel/renderer/workbookAppearanceParts.js)
- Excel「开始 → 字体」的边框分裂按钮按原型提供所有边框、外侧边框、下边框和无边框。下方的「线条颜色」和「线条样式」采用本机 WPS 的两级菜单布局。颜色可选自动和八种固定色，样式可选细实线、虚线、点线和双线。线型样本使用当前线色。打开子菜单时标记当前值，方向键可返回父菜单，Escape 逐层关闭，选定后焦点回到边框菜单按钮。设定线条仅更新当前工作簿的工具栏选项。选中边框预设才写入当前选区并产生一次撤销。主按钮将最近应用的预设及当前线型和线色用于所选区域。重开 XLSX 时读取各边的真实样式，保留已有公式、填充和表结构。 [Excel 原型](taoffice-prototype-excel.html) · [边框命令](../src-tauri/plugins/taoffice-excel/renderer/WorkbookFormatRibbon.jsx)
- Excel 在公式栏或单元格编辑公式时，可点选单元格、拖选范围或切换到其它工作表插入引用。方向键可跨越已加载行列，Shift 扩选保留起点。行列加载期间保留公式所属工作表和单元格，切换工作表或取消后丢弃旧的选取请求。F4（macOS 也可用 ⌘T）和公式栏的引用按钮按顺序切换绝对引用、行固定、列固定和相对引用。提交后重算，取消则回到原单元格和原公式。TC-TAOFFICE-137/138、143/144 覆盖引用选择、跨网格、保存和重开。 [Excel 公式引用](../src-tauri/plugins/taoffice-excel/renderer/useWorkbookFormulaPoint.js)
- PPT 在缩放旁提供备注开关。收起后释放备注区全部高度，展开后用紧凑输入行显示当前页备注。普通视图在适应窗口时重新计算可见面积，手动缩放时保留观看点。保存提示由状态栏承载。 [PPT 备注](../src-tauri/plugins/taoffice-ppt/renderer/SpeakerNotes.jsx)
- PPT 在「视图」功能区与状态栏提供普通视图、幻灯片浏览和备注页。幻灯片浏览使用独立渲染的真实缩略图。方向键移动选中页，拖放或功能区按钮重排，双击或 Enter 回到该页的普通视图。备注页显示当前幻灯片和该页可编辑的演讲备注。三种视图共享当前页、撤销和文件提交。 [PPT 视图](../src-tauri/plugins/taoffice-ppt/renderer/PresentationViewTabs.jsx) · [PPT 备注页](../src-tauri/plugins/taoffice-ppt/renderer/PresentationNotesPage.jsx)
- PPT「开始 → 字体」对选定文字提供粗体、斜体、下划线、删除线、字号、常用字体和当前选区字体。字体颜色面板先显示文稿主题色，再显示原型中的标准色，主按钮可重复应用上次选择。选择主题色写入 DrawingML 主题引用，使后续修改文稿主题时文字颜色随主题更新。「开始 → 段落」的左对齐、居中、右对齐作用于光标或选区所在的整段，使用 Ctrl/⌘+L、E、R，保留文字选区。编辑画布和渲染预览同步更新，段落对齐写入对应 DrawingML 段落属性。TC-TAOFFICE-141/142 核对选区、历史和保存重开。 [PPT 文字命令](../src-tauri/plugins/taoffice-ppt/renderer/SlideTextCommands.jsx)
- PDF 采用原型的纵向连续纸面。同一视口保留实际页尺寸、旋转和页间间距。滚动、PageUp、PageDown、页码、缩略图、大纲和查找使用同一当前页。缩放及页面几何变化按原始页标识保留阅读位置。只绘制阅读窗口附近的完整页面。 [PDF 连续阅读](../src-tauri/plugins/taoffice-pdf/renderer/usePdfPageStrip.js)
- PDF 打开可填写表单时，在纸面标出可编辑字段。从「开始」直接选中字段即切换「表单」页签并保留编辑焦点。Tab 可进入已渲染相邻页的字段。缩放或折叠功能区后可继续输入。状态栏可关闭填写模式，恢复文本选择。用 TC-TAOFFICE-017/018 验证跨页填写、另存及重新打开。 [PDF 页内字段](../src-tauri/plugins/taoffice-pdf/renderer/PdfPageFields.jsx)
- PDF 的左侧导航使用「缩略图」和「大纲」页签。查找栏独立开合，保留左侧所选页签。Esc 关闭当前导航或查找并返回其触发控件。状态栏右侧显示缩放滑块、步进命令和实际百分比，滑块方向键移动一个百分点，Home/End 到达 20%/400%。「适应宽度」继续应用当前视口的自动缩放。调整缩放后仍可在同一页继续阅读。 [PDF 导航](../src-tauri/plugins/taoffice-pdf/renderer/PdfNavigationRail.jsx) · [PDF 状态栏](../src-tauri/plugins/taoffice-pdf/renderer/PdfReadingBar.jsx)
- PDF「开始」提供原型中的「选择文字」和本机 WPS 阅读工具中的「手形拖阅」。手形启用后拖动纸面即可双向滚动，松开鼠标或切走时释放拖动。拖阅期间 PageUp、PageDown 与页码继续同步，重新选择文字或进入表单填写即可继续编辑。将焦点从所选文字移入功能区或高亮色板时，标注仍针对原文档的同页范围。换页、开始新选择或离开工作区后丢弃缓存选区。 [阅读工具](../src-tauri/plugins/taoffice-pdf/renderer/PdfReadingTools.jsx) · [选区所有权](../src-tauri/plugins/taoffice-pdf/renderer/usePdfTextSelection.js)
- PDF「注释」提供选中文本的高亮、下划线及删除线。高亮色板采用原型中的黄、绿、蓝、粉四种颜色，从键盘选色后焦点回到触发器。同页多行选择按文字区域生成独立四边形，换页、旋转和缩放使用原页面坐标。范围标记按一次动作撤销。签名宿主写入 PDF 标准批注，Browser 副本保留可独立读取的批注类型、颜色、位置和外观流。当前文字标记的范围为同页水平或直角旋转文字。 [PDF 标记命令](../src-tauri/plugins/taoffice-pdf/renderer/PdfTextMarkupCommands.jsx)

- PPT「开始 → 段落」提供默认圆点和十进制编号。命令作用于当前光标或选区所在的段落，再次激活已选命令清除列表。键盘激活按钮后光标和文字范围回到原段落，每次应用或清除对应一次撤销。编辑画布和预览按段落对齐方式同时定位标记和文字。可保留已有层级和常用数字、字母、罗马编号；多段落选择、列表样式菜单及列表层级编辑继续交由 TASK-15。 [PPT 原型](taoffice-prototype-ppt.html) · [段落列表](../src-tauri/plugins/taoffice-ppt/renderer/slideParagraphList.js) · [预览引擎修正](../patches/pptxviewjs@1.1.9.patch)

## 2. 当前 Taomni 基线

八个模块的清单状态为 `provisional`，产品分类是 `media`，文件路由靠 `document.fileKinds/extensions`。Excel、Project、Video 使用独立原生模块宿主，Word、PPT、PDF、Visio、Image 由模块前端运行。商店在清单现有 `media` 分类下通过文档声明组织入口。正式发布状态和分类是不同的发布变更。[清单 schema](../src-tauri/crates/taomni-plugin-api/schema/module.schema.json) · [Excel 清单](../src-tauri/plugins/taoffice-excel/module.json) · [Word 清单](../src-tauri/plugins/taoffice-word/module.json)

| 现有入口和所有者 | 已核对行为 | 可复用与工程缺口 |
| --- | --- | --- |
| 前端路由 `openFile` → `documentProvider` → `ModuleDocumentPane` / `PluginTabPane` | 依据扩展名、内容探测和模块声明路由，签名商店可以发现缺失模块。`ModuleDocumentPane` 绑定当前路径、slug、版本和 epoch，传入 `read/openMedia/saveCopy/trackDraft`。远程、归档、附件临时来源沿用只读。 | 继续作为打开、权限提示和生命周期入口。文档内容、编辑操作与格式序列化分别归所属模块。 [打开入口](../src/lib/openFile/index.ts) · [查看器适配](../src/components/viewer/ModuleDocumentPane.tsx) |
| Rust `viewer_document_read / viewer_document_save_copy` | 检查当前清单、文档扩展名和 profile 目录。调用系统另存选择器后重新校验，目标扩展名受限，源路径和已有目的地受保护。目标目录内暂存、同步再 `persist_noclobber`。前端二进制转为 IPC 数组，现有副本限 32 MiB。 | 同格式副本继续使用这一链路。原路径保存需要绑定文档身份和快照的新操作，文本查看器的条件原子写可提供基础实现。 [核心命令](../src-tauri/src/commands/viewer.rs) · [副本写入](../src-tauri/src/viewer/document_copy.rs) · [原子写](../src-tauri/src/workspace/atomic_write.rs) |
| 前端 `documentDraft.js`、`closeGuard.ts`、`documentStore.ts` | 模块草稿注册的是窗口内存中的保存和丢弃回调，Word/PPT 共用 `useDocumentDraft`。Excel/PDF 各自持有草稿、异步计算和保存状态。 | 扩展已有关闭/保存入口，显式处理保存快照、成功后的修订号与草稿恢复。文本查看器的草稿持久化是另一套契约。 [模块草稿 Hook](../src-tauri/crates/taomni-plugin-api/frontend/documentDraft.js) · [窗口关闭守卫](../src/lib/openFile/closeGuard.ts) |
| Word 0.4.0 | `wordXml.js` 负责定位、补丁和保留混合格式 run，页面模式可改正文和表格单元格。DOC 走 Office Oxide WASM，ODT/RTF 走离线转换 Worker。 | 保留已验证的 OPC 编辑路径作为兼容模式。新增完整选区、输入法和段落结构需要编辑会话和分页引擎。原型已演示的文本框编辑与页面设置超出当前 0.4.0 实现，需要按 §6 的 TASK-05 扩展。 [Word 模块](../src-tauri/plugins/taoffice-word/renderer/WordViewer.jsx) |
| Excel 0.3.1 | Calamine 0.38.0、IronCalc 0.9.1 和 zip/XML 补丁。宿主以工作簿 ID 分块读写，`workbook/sheet` 返回 32×12 窗口，原有保存入口上限 128 单元格改动，输入 16 MiB、宿主副本 24 MiB。编辑集合变更时，当前宿主先生成并重开一份 XLSX 才投影公式结果。XLS/XLSB/ODS 走只读预览，XLSM 也没有写入入口。 | v2.4 起主路线改走 BetterOffice XLSX 会话（Worker 内 WASM），calamine + IronCalc + `workbook/copy` 保留作兼容回退。TASK-04 逐操作接入数字格式、列宽、冻结、筛选、排序与查找替换。条件筛选及结构化表、排序的具体写入路径待验证。 [前端网格](../src-tauri/plugins/taoffice-excel/renderer/Worksheet.jsx) · [会话](../src-tauri/plugins/taoffice-excel/src/sessions.rs) · [保存补丁](../src-tauri/plugins/taoffice-excel/src/workbook_copy.rs) |
| PPT 0.1.4 | `pptxviewjs` 在签名隔离文档内渲染，`MessagePort` 传选中页和缩略图 PNG。`presentationPackage.js` 修改受支持文本并保留未改部件。已有新建以及 PPT/ODP 导入。 | 沿用签名隔离和旧预览回退。新增画布命中、选区和编辑锚点。记录裁剪/缩放坐标与源页面坐标的映射。原型已演示的备注、页操作、母版套用、切换、动画与连接器超出当前 0.1.4 实现，需要按 §6 的 TASK-06 扩展。 [构建与 CSP](../src-tauri/plugins/taoffice-ppt/vite.config.ts) · [隔离预览](../src-tauri/plugins/taoffice-ppt/renderer/SlidePreview.jsx) |
| PDF 0.2.0 | `pdfjs-dist` 6.5.438 渲染、查找和大纲，`@cantoo/pdf-lib` 2.11.1 写表单、标注及页面结构。 | v2.5 起主路线改走 PdfCraft（新增签名 Rust 宿主，代码级集成），沿用 pdf.js 主渲染，@cantoo/pdf-lib 保留作普通文件的兼容写入。先补字体、密码、坐标和保存后重开的语料。 [PDF 草稿](../src-tauri/plugins/taoffice-pdf/renderer/usePdfForms.js) |
| Visio 0.1.2、Project 0.5.1、Image 0.1.1、Video 0.3.2 | libvisio WASM 转 SVG 及有限形状编辑。mpxj-rs 加自研调度，编辑并导出 MSPDI。位图/HEIF/PSD/RAW 预览。WebView 媒体元素结合 ffmpeg-next 转码及导出。 | 按 §5 独立收口，继续走各模块四平台构建。 [M4 回执](taoffice-m4-verification.md) |
| 核心归档 | `archive.rs` 支持 ZIP/CBZ、RAR、7z、TAR 及压缩流。限值为输入 64 MiB、条目 32 MiB、展开 256 MiB、数量 4,096。任务支持暂存、取消、恢复和禁止覆盖发布。核心直接依赖 zip 4.6.1。 | 先交付依赖升级并核对核心其它消费者，创建/编辑/加密分开进入产品。 [归档处理](../src-tauri/src/viewer/archive.rs) · [任务管理](../src-tauri/src/viewer/archive/jobs.rs) |

历史回执是较窄编辑能力的基线。Apache POI 公开语料各 30 份，生成 20 份 DOCX 和 22 份 PPTX，LibreOffice 均读回预期文本。Linux WPS PDF 文本提取分别为 20/20 和 17/22，后五份在 Windows PowerPoint 形状模型和导出中均读回完整文本。Excel 的签名模块原生另存件经 Microsoft Excel 读回工作表、结构化表和公式结果。每次变更保留应用版本、文件摘要和具体验证范围。[Office 往返](taoffice-m4-verification.md#word-与-powerpoint-语料往返) · [Excel 回执](taoffice-candidate-verification.md)

## 3. 上游复核与选型

| 引擎 | 2026-11-29 核查结果 | TaOffice 集成结论 |
| --- | --- | --- |
| BetterOffice DOCX / PPTX | npm `@betteroffice/docx`、`@betteroffice/pptx` 均为 0.6.1 / Apache-2.0，JS core 支持框架无关的 WASM 接入。DOCX 发布了 `createYrsSession/openDocx/saveYrsDocx`、版本化命令和锚点。PPTX 发布了 `initWasm/openPresentation`、版本化命令、布局绘制和 `save`，另有 Worker API。公开导出和发布说明已核对，未改部件保留以实际模块保存结果验收。 | D1 的正式集成使用框架无关的 core，Taomni 控制页面交互、剪贴板命令、生命周期和写入权限。已有格式补丁继续为兼容模式提供独立保存能力。按输入与操作逐项启用增强编辑。 [DOCX 0.6.1](https://registry.npmjs.org/@betteroffice%2Fdocx/0.6.1) · [PPTX 0.6.1](https://registry.npmjs.org/@betteroffice%2Fpptx/0.6.1) · [固定源码快照](https://github.com/openooxml/betteroffice/tree/45e96dc3df6c1ec800822d584763fec6cd1f7981) |
| BetterOffice XLSX | npm `@betteroffice/xlsx` 0.6.1 / Apache-2.0，JS core 支持框架无关的 WASM 接入。发布了 `initWasm/openWorkbook/openWorkbookSession`、单元格编辑（`editCell/editCells`）、版本化编辑批次（`readCells/validateEdits/applyEdits`）、Canvas 绘制（`displayList/paintDisplayList`）、打印与 PNG 导出、编辑提案（`propose`）与结构化导出。公式编辑后重算其依赖项；图表可移动/缩放、条件格式、自动筛选、冻结窗格、合并单元格、超链接、定义名称均在引擎能力内；透视表编辑深度未在公开接口中证实，待核实。自报 XLSX SSIM 0.7661、重算准确率 99.60%，以实际回归语料为准。 | D2 主路线。Taomni 控制网格交互、公式栏、剪贴板命令、生命周期和写入权限；UI 自研，React 组件在实施中评估是否可用，不默认采用。calamine + IronCalc + 手术式保存降为兼容回退。 [XLSX 0.6.1](https://registry.npmjs.org/@betteroffice%2Fxlsx/0.6.1) · [XLSX 接口](https://github.com/openooxml/betteroffice/blob/45e96dc3df6c1ec800822d584763fec6cd1f7981/packages/xlsx/README.md) · [XLSX React](https://registry.npmjs.org/@betteroffice%2Fxlsx-react/0.6.1) |
| BetterOffice 的 React、字体及基准 | React 组件另行发布，含第三方 UI 依赖。DOCX、PPTX npm tarball 分别约 13.68、5.66 MB，解包分别 37.31、14.69 MB。基础字体包依赖 Latin，CJK 完整可选包解包约 57.63 MB。上游 SSIM 测的是特定字体与文档上的渲染，保存、IME、WebView 资源加载需要自己的证据。 | 在 Vite 中只引用运行时所需的导出，字体、WASM 和许可进入模块签名 inventory。可分发的 CJK 字体按实际覆盖和排版测量选取。禁止运行时 CDN。最终大小以每个目标签名 `.taomni-plugin` 文件为准。 [DOCX React](https://registry.npmjs.org/@betteroffice%2Fdocx-react/0.6.1) · [PPTX React](https://registry.npmjs.org/@betteroffice%2Fpptx-react/0.6.1) · [字体包](https://registry.npmjs.org/@betteroffice%2Ffonts/0.5.0) · [CJK 包](https://registry.npmjs.org/@betteroffice%2Ffonts-cjk/0.5.0) · [基准方法](https://github.com/openooxml/betteroffice/blob/45e96dc3df6c1ec800822d584763fec6cd1f7981/scripts/office-quality/README.md) |
| Univer Sheets 1.6.2 / IronCalc（回退） | Univer Apache-2.0，IronCalc MIT OR Apache-2.0。v2.2 前为 D2 主路线，v2.4 起退出主路线，仅作兼容回退：calamine 0.38.0、IronCalc 0.9.1 与手术式保存保留已验证的数据通路。 | BetterOffice XLSX 回归不通过或输入超出其能力时，降级到 calamine + IronCalc + 手术式保存的兼容模式；Univer UI 不再接入。 [IronCalc](https://github.com/ironcalc/IronCalc) |
| PdfCraft | 纯 Rust PDF 工作台，MIT OR Apache-2.0，alpha，v0.21.1（2026-09-30 创建，未上 crates.io，只能 git pin）。页面整理、合并/拆分、批注、表单（含沙箱 JS）、加密（RC4～AES-256）、涂黑、清理、数字签名、OCR（内置 ocrs）、增量保存与原子写强；983 个 pdf.js 测试文件 963 个干净、0 崩溃、往返 958 个成功（上游自述 + CI 证据）。正文编辑弱，尤其 CJK/RTL；OCR 拉丁文以外薄弱；渲染目前借用 hayro（hayro 主 crate 亦为 MIT OR Apache-2.0；hayro 不支持加密 PDF 的渲染）。 | D3 主路线。v0.21.1 的上游构建基线为 Rust 1.95。以 `pdfcraft-engine` 完整会话为集成起点，PDF 宿主独立固定 Rust 1.100.1，构建和提交职责见 §4.1。代码级集成：taoffice-pdf 新增签名 Rust 宿主，PdfCraft 作依赖；OCR 只用内置 ocrs，tesseract 外接路径关闭（触 sidecar 红线）；首批由 pdf.js 渲染，表单、页序、标注及涂黑以同一 PdfCraft 会话修订为准。taoffice 各模块为独立插件，PDF 模块自带宿主不影响其他模块。原路径保存按 DEC-03（v2.6 扩展），前端仍用当前 taomni 技术栈实现，与宿主通过模块命令配合。 [PdfCraft](https://github.com/storytold/pdfcraft) |
| pdf.js / @cantoo/pdf-lib（回退） | 仓库已有渲染 Worker、字体、写表单和页面操作链路。pdf-lib 无法编辑加密文件（加载即拒，写侧也无加密），且不能改页面正文。 | PdfCraft 回归不通过或输入超出其能力时，降级到现有 pdf.js + @cantoo/pdf-lib 的兼容模式；渲染仍以 pdf.js 为准。保留原签名语义，签名文件采用只读入口。 [PDF.js](https://github.com/mozilla/pdf.js) · [@cantoo/pdf-lib](https://www.npmjs.com/package/@cantoo/pdf-lib) |
| 核心 zip | crates.io 当天最新非撤回版为 9.9.0，声明 Rust 1.89。公开记录分别给出 9.0.5 与 9.0.0 的修复线。当前锁文件同时含 4.6.1、9.8.2，以及构建/传递依赖的 2.4.2。 | 以 9.9.0 为本轮直接依赖候选，按实际依赖树和功能开关复核锁文件。测试覆盖读取、提取、备份、模块验证及已支持的编解码。AES 作为后续单项功能启用。 [crate 发布](https://crates.io/crates/zip/9.9.0) · [CVE-2026-115905](https://osv.dev/vulnerability/CVE-2026-115905) · [CVE-2026-115906](https://osv.dev/vulnerability/CVE-2026-115906) · [锁文件](../src-tauri/Cargo.lock) |

DOCX 的发布说明区分解析模型整包 `repackDocx` 和以原包为基线的编辑会话保存。PPTX 工作线程入口的 minor 兼容性由上游显式保留，公开绘制接口还需要可用的 Canvas、字体与媒体解析器。两者分别通过固定版本、薄模块适配和保存校验落地。既有 Office Oxide 转换、XLSX Rust 补丁（现为 Excel 兼容回退）和 PPTX 预览各继续承担已验证的数据通路。[DOCX 接口](https://github.com/openooxml/betteroffice/blob/45e96dc3df6c1ec800822d584763fec6cd1f7981/packages/docx/README.md) · [PPTX 接口](https://github.com/openooxml/betteroffice/blob/45e96dc3df6c1ec800822d584763fec6cd1f7981/packages/pptx/README.md)

## 4. 前后端契约

### 4.1 模块运行边界

~~~mermaid
flowchart LR
    A["资源管理器 / 最近文件"] --> B["核心 ModuleDocumentPane"]
    B --> C["模块 React 界面"]
    C --> D["Word / PPT / Excel：模块内 WASM 编辑会话"]
    C --> E["Excel 兼容回退：签名 Rust 宿主（calamine + IronCalc）"]
    D --> F["模块生成 OPC 补丁并校验"]
    E --> F
    F --> G["核心选择目标、暂存和提交"]
    G --> H["磁盘确认、更新保存基线"]
    C --> I["核心关闭守卫、窗口命令和草稿入口"]
~~~

`ModuleDocumentPane` 继续是文档读取、另存、系统打开和生命周期的宿主。模块通过现有签名协议加载 React、Worker、WASM 与相对资源，复用宿主 React、共享 `Button/SectionTabs/IconButton/ConfirmDialog`、应用主题和当前窗口的 Portal。核心处理窗口、文件存取及平台差异，DOCX/PPTX/XLSX 模型与计算留在各自模块；Excel 兼容回退时 XLSX 计算仍走签名 Rust 宿主。PDF 的文档操作和候选字节生成走新增的签名 Rust 宿主（PdfCraft），核心持有原路径租约并完成提交。pdf.js 按宿主的页标识与修订渲染，坐标与保存确认见 §5。模块间只共享不含格式依赖的会话和 UI 契约，任何共享 OPC 工具放在 `src-tauri/crates/` 下按需引用。[模块前端契约](taomni-modular-frontend-contract.md) · [共享控件](../src-tauri/crates/taomni-plugin-api/frontend/ui)

**PDF 宿主工具链。** `taoffice-pdf` 的签名宿主在独立进程中运行，使用标准输入输出的 JSON-RPC 与核心通信。PDF 模块单独选择编译器和依赖版本。PdfCraft v0.21.1 声明构建需要 Rust 1.95 或以上，本轮设计为 PDF 模块的开发、QA 和发布固定 Rust **1.100.1**（2026-11-27 发布的稳定版）。TASK-07 注册宿主后，在模块构建入口显式选择该工具链、目标平台与锁文件，例如使用 `cargo +1.100.1 build … --locked`，回执记录 `rustc -Vv`。核心在自身构建中使用其声明的 Rust 1.94 最低版本与自身发布工具链。PDF 功能和依赖按产品范围、互操作与实际包体积决定。[模块通信协议](../src-tauri/crates/taomni-plugin-api/src/lib.rs) · [PdfCraft 构建说明](https://github.com/storytold/pdfcraft/blob/v0.21.1/README.md) · [Rust 1.100.1 官方发行清单](https://static.rust-lang.org/dist/channel-rust-1.100.1.toml)

每个活跃编辑器由 `docSessionId + epoch` 标识，单调 `revision` 表示已应用的操作，`savedRevision` 表示最后确认写入的编辑位置。加载、提交编辑、刷新布局、保存和恢复均绑定会话。切换标签仅转移焦点与活动命令。关闭、停用、卸载或切换模块版本时先完成未保存决策，再撤销租约、递增 epoch 并释放 Worker、端口、图片 URL 与宿主会话。输入中的撤销用格式引擎原生历史或 Taomni 的批次逆操作，文档层只维护一份历史，使用保存位置或状态身份判定撤销后的脏状态。

| 接口或状态 | 输入与输出 | 生效、失败和并发 |
| --- | --- | --- |
| 模块内部 `apply`，拟新增 | `{sessionId, baseRevision, operationId, actions}` → `{revision, selection, affectedTargets}` | 同一个 `operationId` 重试返回同一结果，版本过期则丢弃并重新请求。一次批次全成功或全拒绝，输入组合只在组词完成后提交。格式模块定义自己的 action 和锚点。 |
| 模块内部 `serialize`，拟新增 | `{sessionId, revision}` → `{bytes, changedParts, diagnosticCodes}` | 每会话一次飞行的保存。基于调用时快照生成输出，收到磁盘确认仅标记该次保存位置，晚到修改仍显示未保存。输出校验失败则保留草稿和兼容回退。 |
| 已有 `document.saveCopy(bytes, options?)` | 文档会话受限回调 → 实际目标路径或取消时的 `null` | §2 已有原生命令完成系统选择与禁止覆盖。区分取消、实际写入、格式/大小和 I/O 错误。按会话能力更新副本位置，见 §1.1。浏览器用 stub 验证 UI 状态。 |
| 拟新增可选 `document.saveOriginal?` | `{requestId, revision, bytes}` → `saved` 含新基线摘要，或 `conflict / read_only / busy / too_large / revoked / io / uncertain` | 核心闭包持有原生租约，模块侧参数没有路径。旧核心缺少该字段时继续提供 `saveCopy`。请求幂等记录受会话与大小预算约束。`bytes` 是首选传输，按 §4.3 的实测定稿，输出仍受 32 MiB 约束。 |
| 拟新增可选草稿持久化与发现 | 核心分配 `draftId`，模块提交 `{draftId, formatVersion, baseDigest, revision, operations}` 或等价检查点，回执含 `{draftId, revision, checksum}`。打开路径返回有权访问的草稿头列表。 | 核心按 profile、模块及编辑会话绑定句柄。同一草稿只确认完整且单调的修订，恢复从该记录绑定的基线开始。清理须比较 `draftId` 和修订，保护规则见 §4.3.2。 |

### 4.2 手术式保存和兼容模式

1. 打开时在原始文件字节上识别 OPC 内容类型、包关系和保护状态，记录可编辑锚点。拒绝超限数据，外部链接只保留其包描述。宏、嵌入对象和远程关系留在内容的保留边界。Word 与 PPT 保留现有旧格式转换流程，转换目标走明确的 DOCX/PPTX 另存。
2. 按操作列出预期语义变化及其 OPC 部件和关系。下文的修改范围指内容与引用。Word 正文改文只改命中的正文 part。修改现有段落样式只更新适用属性。PPT 普通对象移动只改所属 slide XML。Excel 值及公式允许修改所在 sheet、实际受影响公式缓存和必要的计算链/关系。新部件或删除部件必须对应用户发起的结构操作和完整关系清单，逐项授权见 §4.2.1。
3. DOCX、XLSX、PPTX 均以原应用中的内容、行为和版式核验保存结果。ZIP 重压缩、条目重排、XML 声明后的换行或属性次序等差异，经解析确认等价即可接受。比较时保留有意义的空白、命名空间语义、对象顺序、关系目标及引用。无法解释的嵌入对象保留原始载荷。部件摘要用于定位变化。无操作保存直接返回原始字节或保持磁盘不写入。
4. 模块提交前按对应格式校验。发现操作范围外的内容变化、对象丢失、引用或版式损坏，或无法确认重写等价时，已有局部 XML 路径能完整表达这次操作就用原包做补丁。仍无法保留时拒绝该次增强保存，保留草稿并让用户可复制编辑内容或打开兼容模式。用户主动转换旧格式时明确目标和保真边界。增强会话失败时保留最后确认的操作日志或可恢复文本。
5. 发布验收的可编辑样本同时验证「无需修复提示」「读回目标值」「未改部分及版面保留」。视觉截图与包字节各有证明范围。带签名的文件用只读方式打开，结构编辑保护策略依据各格式的实际保护标记。
6. Word 的 DOC 通过离线转换预览，可另存为 DOCX。Excel 的 XLS、XLSB 和 ODS 以只读方式显示工作表和已有缓存值。Word 的 DOCM 和 Excel 的 XLSM 读取文档和工作表内容，并显示只读原因。宏部件保留在原件中，预览不加载 VBA 运行时。

### 4.2.1 v2.3 新增操作的部件授权

下表列出各操作预期修改的内容。三种格式都允许表外 XML 的等价序列化。对表外关系和内容类型核对解析后的实际目标与含义，对复杂对象按 §4.2 核对其内容、锚点和行为。派生变动包括 `docProps/core.xml` 的 `dcterms:modified` 更新时间，以及 PPT 增删页与 Word 新增部件时 `docProps/app.xml` 的页数、标题清单和 heading pairs 更新。

| v2.3 新增操作 | 允许变动的部件与子树 | 关系、id 与限制 |
| --- | --- | --- |
| Word 页面设置 | 目标节 `w:sectPr/w:pgSz` 的 `w:orient`、`w:w`、`w:h` 和适用的 `w:pgMar`。行距和缩进写入命中段落的 `w:pPr/w:spacing`、`w:ind`。 | 保留节结构、其它节的页面设置、样式与编号定义。允许后续段落及其锚定对象随文字自然重排，分页以 Word 对同一原件执行同一操作的结果为参照。 |
| Word 文本框查看与修改 | 仅命中文本框所在的 header 或正文 part 及其 `wps`/`v:shape` 子树 | 保留未改文本框、`w:drawing` 锚点与图形关系；不重排 drawing 顺序 |
| Word 批注 | `word/document.xml` 中目标选区的 `w:commentRangeStart`、`w:commentRangeEnd` 与 `w:commentReference`。写入批注部件。首次创建时登记在文档关系与 `[Content_Types].xml` 中。 | 批注复用已有关系，分配独立 ID。保留原有正文、其它批注、页眉页脚与附件部件。 |
| Word 修订 | 仅改 `word/document.xml` 中命中的 `w:ins` 或 `w:del`，删除文本使用 `w:delText`。 | 每条修订有独立 ID。恢复删除时还原原 run 及格式。保留其它修订和部件。 |
| PPT 段落列表与对齐 | 在所属 slide XML 的目标 `a:pPr` 写入 `algn`、`marL`、`indent` 与 `a:buChar`、`a:buAutoNum` 或 `a:buNone`。 | 标记是可编辑的段落属性。保留同段文字、run、列表级别、非列表属性、图表、备注和其他部件。 |
| PPT 切换与动画 | 仅所属 `ppt/slides/slideN.xml` 的 `p:transition`、`p:timing` 子树 | 不触碰其它页；只改文字时不得新增 `p:timing` |
| PPT 连接器与普通形状新增 | 仅所属 slide XML 的 `p:cxnSp`/`p:sp` 子树及其必要关系 | `p:cNvPr/@id` 在页内合法且唯一，连接器的 `stCxn`/`endCxn` 指向页内现有形状 |
| PPT 新增页与复制页 | 新增 `ppt/slides/slideN.xml`、`ppt/slides/_rels/slideN.xml.rels`，改 `ppt/presentation.xml` 的 `p:sldIdLst` 与 `[Content_Types].xml`；复制页另按源页重建其引用到的 notesSlide、媒体与 rels | 关系清单：新 slide 的 rels 至少引用所属 `slideLayout`，`presentation.xml.rels` 只追加新 slide 关系；`p:sldId/@id` 符合 OOXML 取值范围且在演示文稿内唯一，slide 部件名在包内唯一，`r:id` 在所属关系文件内唯一并可解析到正确目标 |
| PPT 删除页 | 删除 `ppt/slides/slideN.xml`、其 rels、`p:sldIdLst` 条目与 `[Content_Types].xml` 覆盖项；回收仅被该页引用的 notesSlide 与媒体 | 必须重写全包内指向该页的关系；至少保留一页；删除后 `p:sldIdLst` 顺序与剩余页一致 |
| PPT 母版套用 | 仅改命中页 `ppt/slides/_rels/slideN.xml.rels` 中 `slideLayout` 关系的目标，必要时改该页占位符的 `p:ph/@type`、`@idx`；只引用已有 `ppt/slideLayouts/*`、`ppt/slideMasters/*` | 不得新建或改写母版与版式部件，不改 `ppt/presentation.xml` 的母版清单 |
| PPT 备注 | 编辑既有备注只改目标正文。首建备注页时补所属 slide 到 notesSlide 的关系、notesSlide 回到 slide 和 notesMaster 的关系，以及新增部件的内容类型。 | 复用已有备注母版。没有母版时从随包模板建立第一个 notesMaster，登记 `presentation.xml` 的 `notesMasterIdLst`、相应 rel 和所需主题关系。两类样本均须在 PowerPoint 备注区读回，既有母版和其它页的备注保真。 |
| Excel 数字格式、列宽、冻结、筛选、排序 | 工作表 XML 的 `sheetPr`/`cols`/`sheetViews`/`pane`/`autoFilter`/`sortState`/`dimension` 与数据变更所在单元格区域，筛选排除行的 `row/@hidden`，操作实际涉及的结构化表 `xl/tables/tableN.xml` 中的范围与筛选定义；数字格式允许追加 `xl/styles.xml` 的 `numFmts` 与 `cellXfs/xf` 条目；派生变动：`xl/workbook.xml` 的 `calcPr`、`xl/calcChain.xml` 的删除与 `xl/_rels/workbook.xml.rels`、`[Content_Types].xml` 的对应条目清理、公式缓存所在工作表 XML 的 `<v>` 重写 | 不改写既有样式索引含义与其它工作表；排序只移动命中区域的行并重写其引用，表外引用与合计行按引用重算；保留筛选依赖的表头行 |
| Excel 从选区创建图表 | 写入 chart part、绘图锚点、工作表到 drawing 和 drawing 到 chart 的关系，登记必要内容类型及源区域、系列引用。 | 复用已有 drawing，保留原图及其锚点。改源值后重开能核对系列、类别与值。 |
| Excel 建表和透视分析 | 建立表部件、工作表引用和内容类型。透视定义、缓存定义、缓存记录与工作簿和工作表的关系一同写入，并更新计算结果区域。 | 建表沿用首行标题。透视表按一列分组并汇总数值列，结果写入当前工作表内用户确认的空白区域。刷新重写独立缓存及该透视表的结果。 |

**实测基线（2026-11-29）**。对 `qa-ui-auto-tests/fixtures/taoffice/planning-notes.docx` 用 `@betteroffice/docx@0.6.1` 实测：首次 `saveYrsDocx` 后 19 个 ZIP 部件中 15 个字节不变、4 个变化——`word/document.xml`（属性序重排，2845→2817 字节）、`word/header1.xml`（重新序列化并补命名空间，1334→1800）、`word/footer1.xml`（1330→1796）、`docProps/core.xml`（`dcterms:modified` 被改写为保存时刻，745→749）；紧接着第二次保存时 18/19 部件与首次保存字节一致，唯一差异仍是 `docProps/core.xml` 时间戳；`attemptSelectiveSave` 在无段落 ID 时返回 `null`（不安全），在 `structuralChange`/`hasUntrackedChanges` 为真时也返回 `null`；`saveYrsDocx` 返回的 `keptUnchanged` 为 `null`，引擎自身的保留计数在该路径不可用。模块用摘要定位差异，再核对正文、页眉页脚的实际内容、样式与锚点。首次保存与后续保存执行同一保真标准。[探针与记录](taoffice-research/spike-office-save/results-2026-11-29.md)

**实测基线（2026-11-29，PPTX）**。对 `qa-ui-auto-tests/fixtures/taoffice/ppt-review.pptx` 用 `@betteroffice/pptx@0.6.1` 实测：`save()` 在零编辑时 27 个文件部件全部字节不变，只有原件中 19 个零长度目录条目被丢弃，压缩包从 82,082 字节变为 80,082 字节；连续两次保存字节一致；对第二页插入一个汉字后，仅 `ppt/slides/slide2.xml` 变化（2441→2619 字节），其余 26 个部件不变；`exportStructured` 自报的 `partSha256` 与源部件摘要一致。此样本可用部件摘要快速定位编辑范围。目录记录和压缩布局的变化符合 §4.2。

**实现与实测基线（2026-11-29，XLSX）**。Rust 兼容宿主用 `raw_copy_file` 复制未改条目，单元测试覆盖该实现的逐部件保留行为。BetterOffice 0.6.1 打开 `quarterly.xlsx` 后无编辑保存得到原件字节。将 Totals!B2 从 12 改为 13 后，C2 的公式仍为 `B2*2`，缓存从 24 变为 26。包内仍有 14 个文件，工作表以外三份 XML 各减少了声明后的 CRLF，解析所得内容类型与关系完全一致。这一差异符合 §4.2。完整验收还须执行 V-04 的桌面重开和版面对照。[Rust 兼容路径核验](taoffice-research/spike-office-save/xlsx-save-contract.md) · [BetterOffice 实验记录](taoffice-redesign-v2.6-review.md#xlsx-保存实验)

### 4.3 原路径保存与本地恢复

该能力由核心增量提供，核心与模块可分别发布。仅向当前用户打开、证实可写的普通本地 DOCX、XLSX、PPTX、PDF 文档暴露。临时提供方继续以只读会话显示，兼容模式以会话声明的保存能力为准。Visio、Project 等保留其格式对应的「另存副本／导出」入口。

- **授权**。拟在本地打开入口登记原生 `documentLease`，固化 profile、窗口、模块 slug/版本、源 canonical 位置、文件和父目录身份及源字节 SHA-256。文件身份、摘要和模块初始读取来自同一打开的句柄。核心从当前查看器的本地来源建立租约，只有持有此租约且原生模组状态匹配的文档会话可以发布。直接传路径的读取/另存命令按原契约运行，不能冒用成原路径保存。应用数据保护、临时来源、符号链接/reparse point、多别名以及不支持安全替换的文件系统须有拒绝或副本回退。
- **提交**。复用 `workspace/atomic_write.rs` 的有界原子写和提交前摘要复查，补充文件/目录身份检查与同一文件的进程内串行化。覆盖前持久化原件备份及事务记录，记录旧、预期的新摘要和请求 ID。目标同目录暂存、同步，经过最后一次源校验再原子替换。Windows 的共享锁占用返回可重试状态。Unix 以提交前复查、原子替换及提交后读回界定保障范围，非协作的外部写入仍可能发生在边界内。结果不确定或进程中途退出后，比对这笔事务的旧、新摘要及实际磁盘摘要，再提供确认、重试或恢复。
- **恢复**。模块数据路径 `plugins/<slug>/data/` 内备份按文档、schema 版本和摘要管理，核心有界写入并向模块备份声明和迁移夹具同步。不同 profile 的恢复数据相互隔离。沿用最近三份原件的初始保留策略，清理只针对通过事务确认的历史项。「恢复上一版本」展示文件名、当前版本、备份时间和将恢复的版本，经相同冲突校验和原子提交写回。首批保存用事务记录恢复确认中的磁盘版本。文档操作日志的崩溃草稿恢复可用独立记录增量交付，恢复后可保存副本或继续编辑。
- **窗口与大小**。系统另存期间切换标签或处理关闭时，写入对象始终绑定发起窗口和保存快照。模块分离窗口按相同所有者检查，撤销租约后中断尚未进入提交的操作。首批服从现有 32 MiB 输出预算及各格式更小的输入限制，以最小受支持预算作为会话能力显示。在 TASK-03 定稿前，用接近 32 MiB 的多图 PPTX 和加密 PDF 完整重写候选件，以及刚超限的输出，实测宿主、渲染器和核心的峰值内存、端到端时延、取消和重试。样本输入遵守各格式限额。字节 API 满足预算及取消语义时沿用。若复制开销或消息限额妨碍交付，采用核心分配的有界 `BinaryRef` 或分块句柄，绑定租约、requestId、修订、长度和摘要，验证总量及完整性后由核心提交。模块只能提交句柄或字节。取消、超时、撤销与重启回收暂存，进入替换后的请求按事务结果核对。
- **状态与界面**。备份与恢复的完整状态、对话框规格与失败边界见 §4.3.1；崩溃草稿的落盘、恢复提示与清理见 §4.3.2。

### 4.3.1 原件备份与恢复

原路径保存是首批唯一直接改写用户唯一文件的操作。备份、事务记录与恢复共用 `workspace/atomic_write.rs` 的有界原子写：写入前记录目标摘要，暂存并同步后、替换前再次复查目标摘要，成功返回 `old_hash` 与 `written_hash`，替换前失败保证目标字节不变并清理本次暂存文件。保存侧与恢复侧的状态固定如下，新增入口不得绕过。

```mermaid
stateDiagram-v2
    [*] --> 已打开基线A
    已打开基线A --> 编辑中脏: 首次编辑
    编辑中脏 --> 保存中提交事务: 保存
    保存中提交事务 --> 已提交基线B: 摘要复查通过并替换
    保存中提交事务 --> 冲突: 提交前磁盘摘要变化
    保存中提交事务 --> 编辑中脏: 用户取消系统对话框
    保存中提交事务 --> 草稿保留可重试: 读写失败
    保存中提交事务 --> 事务待核对: 进程中断
    冲突 --> 编辑中脏: 取消并保留选区
    草稿保留可重试 --> 编辑中脏: 重试
    事务待核对 --> 已提交基线B: 旧新摘要与实际磁盘一致
    事务待核对 --> 草稿保留可重试: 摘要不符或无法判定
    已提交基线B --> 编辑中脏: 继续编辑
    state 恢复流程 {
        [*] --> 备份列表至多三份
        备份列表至多三份 --> 预检: 选择恢复上一版本
        预检 --> 二次确认: 目标可写且摘要未变
        预检 --> 恢复失败保留现状: 只读或占用或外部修改
        二次确认 --> 原子提交: 用户确认
        二次确认 --> 备份列表至多三份: 取消
        原子提交 --> 恢复完成重新打开校验: 写入并读回
        原子提交 --> 恢复失败保留现状: 读写失败或中断
        恢复失败保留现状 --> 备份列表至多三份: 原文件未改动
    }
```

保存流程中若弹出系统对话框（另存副本或平台权限提示）并被取消，不产生磁盘写入，回到编辑中并恢复原选区与触发焦点。「恢复上一版本」只从已由事务确认的备份中选择，恢复写回备份字节本身，不重新序列化包。

| 项目 | 规格 |
| --- | --- |
| 标题与文件名 | 标题「恢复上一版本」。显示原始文件名；完整路径以可聚焦的只读文本展开，不在标题中拼接。 |
| 当前版本 | 当前磁盘文件的修改时间（精确到秒）与 SHA-256 前 8 位；摘要取打开时基线与恢复前的重新读取值，不把未保存草稿算作当前版本。 |
| 备份选择与时间 | 列出最近三份已确认备份，默认选中最近一份；每项显示备份写入时间与备份摘要前 8 位，未通过事务确认的项不进入列表。 |
| 将恢复的版本 | 所选备份对应的事务旧摘要前 8 位与提交时间；事务记录缺失或摘要不一致的项不进入列表。 |
| 预计影响 | 固定显示「覆盖当前磁盘文件；本窗口重新打开并校验；未保存草稿保留为草稿；其它窗口的旧基线转为冲突。」 |
| 可执行动作 | 「恢复」「另存该备份」「取消」。「另存该备份」走系统另存对话框与同格式副本写入，不改变当前文件。 |
| 默认焦点与 Esc | 默认焦点在「取消」；Esc 等同取消，焦点返回触发按钮或菜单项，当前文件、备份选择与草稿均不变。 |
| 禁用与原因 | 目标只读、被外部修改、被其它进程占用、摘要与列表不一致、备份超出 32 MiB 输出预算或租约失效时禁用「恢复」，行内显示具体原因；「另存该备份」与「取消」保持可用，另存超出副本上限时同样给出原因。 |
| 二次确认 | 点「恢复」后就地展开确认区，文案固定为「恢复会覆盖当前磁盘文件，当前未保存草稿保留为草稿。」，确认按钮为「恢复并重新打开」。 |
| 键盘与读屏 | Tab 顺序为备份列表 → 另存该备份 → 取消 → 恢复；备份项可聚焦并朗读时间、摘要与来源；禁用控件的理由由关联文字和可聚焦上下文提供。 |

备份生命周期如下。`dataSchemaVersion` 与 `backupPaths` 取模块清单，备份内容仍由核心在受限写入中生成；首批四个模块需在清单登记该路径，并同步迁移与备份夹具。

| 项目 | 规则 |
| --- | --- |
| 生成时机 | 每次原路径提交在替换目标前生成：先把当前磁盘字节写入备份并同步，再持久化事务记录，最后原子替换。备份或事务记录未成功时不进入替换。 |
| 命名与归属 | 文件名由「文档标识 + `dataSchemaVersion` + 摘要」组成，文档标识取源 canonical 路径的稳定摘要；存放于模块 `plugins/<slug>/data/`，由模块清单 `backupPaths` 声明，核心只写声明范围内的路径。 |
| 保留策略 | 每个文档保留最近三份已确认备份；新备份登记成功后才删除最旧一份，清理只针对事务确认过且不属于待核对事务的项。 |
| 跨 profile 隔离 | 备份目录、事务记录与恢复列表按 profile 分区，索引不跨 profile 复用；切换 profile 不显示也不清理其它 profile 的备份。 |
| 崩溃后发现 | 启动或打开文档时，核心读取未完成事务记录，把记录的旧、新摘要与实际磁盘摘要比对：等于新摘要记为已提交，等于旧摘要记为未开始，两者都不等记为结果不确定且不自动写回。 |
| 恢复写入 | 与保存共用同一受限写入：以当前磁盘摘要为前置条件，暂存、同步、替换前再次复查，替换后读回摘要；恢复不新增第二条写入路径。 |
| 入口范围 | 只对当前用户打开、证实可写的普通本地 DOCX/XLSX/PPTX/PDF 提供；只读、签名、临时来源、符号链接/reparse point 与租约失效的会话不显示入口。 |

失败与边界：

| 情形 | 结果与用户可见反馈 |
| --- | --- |
| 备份写入失败 | 阻止提交，磁盘文件不改动。模块保持未保存并保留选区与草稿，提示「保存未完成：原件备份写入失败，当前文件未改动。可重试保存或另存副本。」备份失败期间不登记事务记录。 |
| 恢复目标被外部修改 | 预检发现摘要与「当前版本」不一致时禁用「恢复」并提示重新读取；确认后复查失败返回冲突，磁盘文件与备份均不动，只保留「重新读取」「另存该备份」「取消」。 |
| 恢复过程再次中断 | 事务记录在替换前已落盘；重启后按旧、新和实际摘要判定，等于备份摘要记为恢复完成，等于恢复前摘要记为未开始，其余记为结果不确定，不自动重试写入。 |
| 只读、签名与临时来源 | 不显示「恢复上一版本」入口；签名文件保持只读语义，临时来源继续按只读会话关闭。 |

恢复完成后本窗口重新打开并校验，写回的是备份字节本身，未改部件与备份一致；恢复成功不自动更新其它窗口的基线，它们继续按冲突处理。

### 4.3.2 崩溃草稿恢复

核心为每个独立编辑会话分配可跨重启发现的 `draftId`。以 profile、模块和文档身份查找同一路径的全部草稿，以 `draftId` 区分和恢复。记录含 `formatVersion`、`baseDigest`、`revision`、更新时间、操作数、字节数与校验和。操作日志引用同一 profile、模块及文档下按摘要保存的不可变原件，也可使用能独立生成同格式副本的完整检查点。首次确认以前须已持久化该基线或检查点。基线按引用保留，原件备份的三份轮换独立计算。磁盘后来被替换时仍可重放原操作。

核心写入暂存、同步并校验整份草稿，再原子切换该 `draftId` 的索引。同修订同内容的重试返回原回执，拒绝同修订不同内容、迟到的旧修订及已撤销会话的写入。「已确认」指索引所列修订可完整回放。恢复同一记录只授予一个写句柄，在另一窗口独立编辑时分配新 `draftId`。

```mermaid
stateDiagram-v2
    [*] --> 无草稿
    无草稿 --> 待确认修订: 模块提交草稿描述
    待确认修订 --> 已确认对应修订: 核心校验完整记录并发布索引
    已确认对应修订 --> 待确认修订: 新操作递增修订
    已确认对应修订 --> 可恢复提示: 重启或重新打开同一文件
    可恢复提示 --> 恢复中: 用户选择恢复
    恢复中 --> 已恢复可继续编辑或另存: 摘要匹配且版本可读
    恢复中 --> 基线已变化只能另存: 摘要不匹配
    恢复中 --> 不可恢复版本或截断: 版本过旧或读取失败
    已恢复可继续编辑或另存 --> 待确认修订: 新操作提交草稿
    基线已变化只能另存 --> 可恢复提示: 普通另存或取消
    基线已变化只能另存 --> 放弃并清理: 选中修订已导出且用户确认结束恢复
    不可恢复版本或截断 --> 放弃并清理: 用户确认
    可恢复提示 --> 放弃并清理: 用户丢弃
    放弃并清理 --> 无草稿: 删除草稿记录
```

现有 `useDocumentDraft` 只注册窗口内存中的保存与丢弃回调，`closeGuard.ts` 的「保留草稿」当前只覆盖文本查看器；Office 模块的草稿持久化属于 §4.1 的拟新增可选能力。旧核心或未声明该能力的模块不出现恢复提示，关闭时仍按未保存确认处理，恢复入口也不伪造成功。

| 出现条件 | 展示内容 | 动作与结果 |
| --- | --- | --- |
| 同一路径存在一个或多个草稿，所选项的 `baseDigest` 匹配磁盘 | 各行显示文件名、草稿时间、基线时间及摘要前 8 位、修订、操作数与大小。可从详情区分会话。 | 对所选项提供「恢复」「只读查看」「另存副本」「丢弃」。恢复为未保存编辑，`savedRevision` 指向磁盘基线。 |
| 所选项的基线与磁盘不同 | 并列显示基线与磁盘摘要，标记「磁盘版本已变化」 | 从所选草稿的旧基线或检查点只读查看、另存副本或显式丢弃。另存成功后可选择「结束此草稿恢复」，清理条件见下表。 |
| 版本不兼容、草稿头校验失败或操作截断 | 原始文件名、草稿时间、可理解的原因（版本高于当前核心、校验和不符、记录不完整）、仍可读取的操作数 | 只读查看可读详情，或明确丢弃。完整内容可读且通过权限检查时才可预览。 |
| 恢复执行失败 | 失败原因、原文件未被改动的说明、草稿仍在模块数据目录中的提示、重试与另存入口 | 保留草稿与索引，提供重试。能完整重放且已获授权时允许另存副本。 |

- 默认焦点在「只读查看」。Esc 关闭提示并保留记录，下次打开同一路径再次列出。丢弃前确认所选草稿及修订。
- 恢复中显示当前阶段与已回放操作数；超过两秒的可中断回放提供取消，取消只放弃本次载入，草稿保留。
- 恢复只改变当前编辑会话。基线仍匹配时可以继续编辑并保存，基线已变时从旧基线导出副本。
- 恢复失败时显示原因、逻辑位置 `plugins/<slug>/data/` 和草稿 ID，提供「复制详情」。记录保留至满足下表清理条件。

**与 §1.1 第 4 点的衔接**：

- 关闭标签或退出应用沿用 `ViewerDialogs.tsx` 的未保存确认。「保留草稿」等待持久化回执，比较 `draftId`、当前编辑修订与完整记录的校验结果。期间若有新输入，重新刷新到当前修订后才能关闭。写入失败、配额耗尽或只剩旧检查点时显示最后可恢复修订，保留编辑窗口和重试入口。
- 停用或切换模块版本时，核心在撤销 `docSessionId + epoch` 前完成同一决策；选择保留时先写完草稿再释放会话与租约，旧版本草稿仍保留并由新版本按 schema 兼容读，读不了时只读展示，不自动升级写入。
- 未声明该能力的模块不显示「保留草稿」，关闭语义与 §1.1 第 4 点一致；不得用内存回调冒充已落盘。

**模块能力矩阵**。当前 Word/PPT 共用 `useDocumentDraft`，Excel/PDF 各自持有草稿与保存状态；首批把 Word、Excel、PPT、PDF 统一到同一草稿日志。

| 模块 | 首批可恢复草稿 | 依据与差异 |
| --- | --- | --- |
| Word | 提供 | 模块前端已用 `useDocumentDraft` 注册保存与丢弃；新增版本化操作日志即可复用关闭守卫，`formatVersion` 由模块定义并随模块版本迁移。 |
| Excel | 提供 | 主会话或兼容宿主按 `revision` 导出批次。核心持有绑定的基线及日志，恢复时用对应版本的工作模型回放。 |
| PPT | 提供 | 与 Word 共用 `useDocumentDraft`；隔离 iframe 只提供选中页、形状与文本的稳定 ID，草稿记录操作，不保存渲染位图或页面截图。 |
| PDF | 提供 | PdfCraft 会话提供表单等全部操作与修订。加密 PDF 保留加密原件作旧基线，草稿操作或检查点由核心用 profile 和模块作用域的 Vault 密钥加密后再落盘，包括暂存和备份；模块界面只持草稿句柄。密码仅在解锁过程中使用，草稿索引、日志与持久存储均不含密码或明文内容。恢复、预览或导出时先解锁 Vault，再用用户提供的凭据打开绑定的加密基线并校验相应权限。取消或失败保留原草稿，锁定期间仅显示记录元数据。 |

首批四个模块统一提供可恢复草稿；差异只在草稿记录的生成方（Word/PPT 在模块前端，Excel 在 BetterOffice 会话，兼容回退时在签名宿主，PDF 在 PdfCraft 宿主会话）与回放失败时的降级（只读查看）。

**清理与配额**：

| 项目 | 规则 |
| --- | --- |
| 单份上限 | 操作日志或完整检查点压缩后上限为 16 MiB。按摘要复用的不可变原件另按格式输入上限计量。超限先尝试能完整覆盖当前修订的检查点。仍超限时保留上次确认版本并提示当前修订尚未落盘，可重试、保存或另存。 |
| 保留份数 | 每个有修改的独立会话各占一个草稿。每个 profile 每模块最多 20 份。达到上限时可更新已有记录，创建新记录提示用户处理列出的旧草稿或另存当前文件。清理须针对用户所选记录。 |
| profile 隔离 | 索引、操作体与清理都按 profile 与模块 slug 分区；切换 profile 不读取、不提示、不清理其它 profile 的草稿。 |
| 删除时机 | 原路径确认保存修订 R 时，只回收本 `draftId` 已被 R 覆盖的操作。保存期间的新操作在已提交的新基线上重新绑定锚点，验证重放结果后原子切换记录，成功前保留原基线及日志。普通「另存副本」只确认副本内容，原件的未保存状态和恢复记录继续保留。用户明确丢弃，或在恢复副本已成功导出后选择「结束此草稿恢复」，才可比较并删除所选 `draftId` 的该修订。修订已更新时保留新记录。仅在最后一份引用释放后回收基线，删除失败保留索引供重试。 |

### 4.4 Excel 的操作和计算

- `useWorkbookEdits` 改用版本化的可撤销批次与范围选择。第一批支持 `set/clear/paste`，单元格动作带工作表、坐标、输入类型及原始文本。现有单批 128 单元格作为回归起点。超过单帧预算的粘贴在宿主中分块暂存，到提交才完成一笔事务。最大区域受工作簿与会话的明确资源预算限制。矩形粘贴先检查尺寸、锁定/合并、表头/合计行和本地类型规则，失败则整个区域保持原样。文档内复制记录源区域和单元格输入类型。粘贴在宿主按源/目标坐标转换相对引用，保留绝对引用并正确处理混合及跨表引用。系统纯文本仍提供矩形 TSV；Excel 公式与值的处理遵循输入语义。首批还包含数字格式、列宽、冻结、按区域筛选与排序、清空范围和查找替换。数字格式只追加 `numFmts`（自定义格式时）与 `cellXfs` 条目，不改既有样式索引；列宽写 `cols/col` 并同步 `dimension`；筛选写 `autoFilter` 以及被条件排除行的 `@hidden`；排序写 `sortState` 并移动区域行。
- Excel 主路线采用 BetterOffice XLSX 会话（`openWorkbook` / `openWorkbookSession`），放在模块 Worker 内。单元格编辑（`editCell/editCells`）后引擎重算依赖项；版本化编辑批次（`readCells/validateEdits/applyEdits`）保证一批全成功或全拒绝；显示用 `displayList` + `paintDisplayList` 在 Canvas 上绘制，`cellAtPoint/cellRect/rangeRect` 做命中测试，`toTsv/fromTsv` 做剪贴板文本。数字格式、列宽和冻结复用对应编辑操作。普通范围筛选、表筛选和排序分别验证：0.6.1 实测 `setAutoFilter` 可写普通区域，遇到已有表会拒绝重叠区域，`applyOps` 拒绝 `sortRange`。TASK-04 要在同一会话补足条件、可见行与排序引用语义，按 §4.2.1 验证重开结果。正式保存走会话 `save()`，按 §4.2 做部件校验。兼容回退时才启用旧宿主的 `workbook/apply`、`workbook/view` 与 `workbook_copy`（calamine + IronCalc），保留旧 `workbook/sheet` 和 `copy*` 行为。
- 显示明确区分源缓存、引擎计算中、已计算、需要 Excel 重算。引擎对不支持的公式和外部链接保留原内容，避免把空缓存误判成零。晚到旧版本计算结果不覆盖新选择或新修订。冻结、筛选、排序、验证规则、条件格式、图表按能解释和保存其实际 OOXML 关系逐项验收。筛选与排序依据 §4.2.1 解释区域、表头、行可见性和表定义的实际变化，按 §4.2 校验未涉及内容的保真。排序涉及表格区域、引用和合计行，需独立验证：移动行后重算区域内引用，表外引用与合计行按引用重写，结构化表的 `table` 范围与 `autoFilter` 同步更新。查找替换只改命中的可编辑文本。先用带合计行、不同样式的明细行、表旁独立区域及表外跨表公式的 XLSX，在签名模块运行筛选、排序、撤销和重开。与 Excel 执行相同操作后的行序、行可见性、样式归属和公式结果逐项对照，再选定上游操作或模块适配。
- BetterOffice XLSX 会话是 Excel 唯一的计算与保存数据源；公式文本由 Taomni 的公式栏和单元格输入层按当前锚点持有，计算值由引擎返回。Univer 不再接入。回退到 calamine + IronCalc 时，用一个两个引擎预期有差异的工作簿证明输入、重算、undo、滚动、切表和另存都读取同一个结果；回退的发布条件见 DEC-02。


Excel 以 Microsoft 365 桌面 Excel 为主参照，WPS Sheets 补充中文界面与操作对照。逐项核对「在哪里找到命令 → 选什么、按什么 → 当场结果 → 保存后重开」。对照用例同时记录功能结果、功能区和右键菜单位置、适用快捷键，以及按平台实测的差异。

| 增量 | 对照工作流 | 可验收结果 |
| --- | --- | --- |
| 首批核心编辑 | 名称框定位、方向键与 Shift 扩展选区、F2、公式栏、区域复制粘贴、清空、撤销、切表和保存 | 行列标题与范围同步，选区和编辑焦点按原应用行为移动。工作簿内复制公式正确处理相对、绝对、混合与跨表引用。 |
| 首批格式与表格操作 | 货币/百分比数字格式、所选列列宽、冻结首行首列、按区域自动筛选、按列排序、查找替换 | 各命令按选区和数据类型进入上下文，只读工作表拒绝并给出原因。保存后重开时格式、列宽、冻结位置、筛选条件与隐藏行、排序结果一致；排序后引用与合计行仍指向正确单元格。 |
| 常用表格管理 | 行高、行列插入删除、数据验证、条件格式、结构化表扩展 | 先实现普通范围，再扩展结构化表和合并单元格等对象，保存后核对公式引用、表格关系和规则。 |
| 首批图表、第二批透视分析 | 首批从类别和数值区域创建柱形图，分别验证新增图表、移动/缩放已有图表。第二批从台账区域建表、创建按类别汇总的透视表、改明细并刷新。 | Excel 重开可选中图表并看到系列来源与更新值。第二批核对表范围、透视字段、缓存、刷新结果及既有对象，缺少的引擎写操作由 TASK-09 在同一会话适配。更多公式、命名范围与打印布局按后续增量交付。 |

[Microsoft 公式引用](https://support.microsoft.com/en-us/excel/switch-between-relative-absolute-and-mixed-references) · [冻结窗格](https://support.microsoft.com/en-us/excel/get-started/freeze-panes-to-lock-rows-and-columns) · [筛选](https://support.microsoft.com/en-us/excel/get-started/filter-data-in-a-range-or-table-in-excel) · [数据透视表](https://support.microsoft.com/en-us/excel/get-started/create-a-pivottable-to-analyze-worksheet-data)

### 4.5 Word 和 PPT 的编辑会话

- **Word**。利用 BetterOffice `createYrsSession/openDocx/saveYrsDocx`，按输入文件保存 package part、原有段落 ID 和会话锚点。界面保留 QName 边界内的段落、run 与表格单元格映射，ID 缺失时使用会话锚点并校验源 XML 对象。渲染页与编辑使用同一布局结果，Taomni 管理选区、IME、光标、滚动和可访问文字。将编辑会话放到模块 Worker，使用必要的本地字体、异步首屏和可见页布局。若 DOCX Worker 绘制受 `OffscreenCanvas` 限制，主窗口只处理受控的布局绘制。文本框单独维护选区与编辑锚点：双击或 Enter 进入 `w:txbxContent` 的文字编辑，Esc 退出并回到正文原选区，IME 组词、光标和撤销沿用正文同一套规则，拖拽缩放手柄在释放时才提交一条事务并生成一次撤销，删除文本框后焦点移动到相邻对象。页面设置以当前 section 或当前段落选区为目标，纸张方向、行距、缩进各为一条撤销单位，换向同步调整目标节的宽高，行距和缩进作用于目标段落。允许内容和锚定对象连带重排，保持锚定关系，以同环境 Word 的正常分页和对象位置为参照。字段、嵌套表格及带修订的部分按对象能力决定编辑与只读状态。
- **PPT**。采用 BetterOffice WASM 的 `openPresentation/save` 与版本化编辑，幻灯片、形状、文本范围从会话稳定 ID 映射到相应 OPC 部件。保持当前隔离 iframe `sandbox=allow-scripts` 的加载方式，对 BetterOffice 使用同模块签名入口。固定脚本和 WASM 资源由模块交付。需要时由窗口读取已验签的 WASM 字节，经只接收指定 iframe 的 `MessagePort` 传入，隔离端只启用受哈希约束的脚本和局部 WASM 所需的 CSP 权限，网络、弹窗、应用 IPC 继续隔离。视图取得有界的位图与文本框几何，使用 Taomni 输入层捕获选区、键盘和 IME。画布坐标绑定页面、缩放、CSS 像素与设备像素比，拖拽直到释放才形成一条事务。备注面板与画布共享当前页：备注正文是独立文本域，IME 组词期间不提交，切页前先提交当前备注，备注与页内文字同属该页事务。缩略图焦点与画布焦点各自独立，方向键在缩略图内切页、在画布内移动所选对象。新增页走版式选择，复制页保留源页对象、备注与关系，删除页至少保留一页，重排以拖拽释放时的目标位置为提交点；新增页后焦点到新页，删除后到相邻页，重排后保持当前选中页。母版套用只改该页的版式关系并重排占位符，切换作用于当前页，动画作用于当前选中对象，连接器在释放时确定两端形状、端点未落在形状上则取消本次操作。切换、动画、连接器与备注的语义变化依 §4.2.1 登记。校验同一 Worker/iframe 在 WebView2、WKWebView 与 WebKitGTK 的实际加载和 CSP，在旧核心或失败设备上回退既有预览与编辑。
- **结构操作**。新增页、复制页、备注页、连接器、文本框等新部件只由用户发起的结构命令创建，并立即登记为待保存操作；打开、翻页、缩略图渲染、自动布局和保存重试都不得新建或删除部件。结构命令先做能力与限额检查，失败时整条命令回滚，不留下空页或孤儿关系。
- **签名资源与字体**。Vite 构建复制并登记本地 Worker、WASM、字体、许可证和内容散列，避免从原网站动态预加载额外字体。包内仅分发许可明确且对实测语料有用的区域/字重，缺字和字体替代需要在首屏与打印版式中可检测。对齐同字体环境的页数、文本与几何。以实际包大小、标签退出资源回收、内存及交互延迟共同控制上线。
- **编辑适配验证时点**。TASK-05/06 先用各自的签名模块在 WebView2、WKWebView 和 WebKitGTK 验证同一份布局到屏幕、输入层与源锚点的映射，再铺开编辑命令。用多页中文合同跨行选字、组词、滚动并切换两个缩放档；用演示稿双击标题输入中文，缩放后选中三个形状中的第二、第三个并连线。记录光标、选区、IME 提交位置与端点，撤销、重开后核对同一对象。失败时定位字体测量、坐标变换或输入层的偏差。

## 5. 归档及其它模块

| 工作包 | 可交付范围 | 格式和风险边界 |
| --- | --- | --- |
| 归档依赖升级 | 独立 CORE 变更。锁定经审核的 zip 9.x，先延续原 deflate 能力，验证 core viewer、插件包验签读取、备份恢复、DeepSeek、LSP。Windows 目标的依赖树同时从核心和 updater 2.11.0 到达 zip 4.6.1，分别记录升级结果。 | 以实际 `cargo tree` 和产品路径记录依赖处置结果。安全回归断言拒绝无效归档、错误时无发布、合法归档仍可读。 [Cargo 配置](../src-tauri/Cargo.toml) · [回归基线](taomni-modular-frontend-contract.md) |
| 归档功能 | 原有列表/解压之外，先交付 ZIP 新建和独立副本，随后为 sevenz-rust2 的生产构建启用 `compress`，交付 7z 新建及在副本增删成员。AES 为独立功能，默认关闭，启用时校验密码、读取回验、关闭后的任务清理与失败恢复。复用归档状态、暂存和取消契约。 | RAR 保持读取和提取能力。APK/JAR 首批只读，接入 ZIP 浏览和提取路由，再独立加入 CAB/LZH 和 ISO 读取。按库的实际编码支持显示可读范围。现有 256 MiB 展开量和 4,096 条目作为可配置默认值，保留输入、单条目及资源安全边界。 [归档实现](../src-tauri/src/viewer/archive.rs) · [cab](https://crates.io/crates/cab) · [delharc](https://crates.io/crates/delharc) · [hadris-iso](https://crates.io/crates/hadris-iso) |
| PDF | 签名 Rust 宿主以完整 PdfCraft 会话作为编辑模型，负责页面整理、合并/拆分、表单（含沙箱 JS）、批注、加密、涂黑与清理。pdf.js 主渲染按 `{sessionId, revision, pageId}` 获取该修订的页面和表单值，使用相应修订的只读字节快照或经验证的页面投影更新视图。页重排沿用稳定页 ID，裁剪和旋转后，命中与绘制共用 CropBox、页面旋转和视口缩放变换。迟到的旧页渲染或表单回包作废。 | 宿主按修订用 `save_bytes` 或永久涂黑/清理的 `save_full_bytes` 生成候选并 `check_save`。核心确认提交成功后，宿主才在与该快照匹配的引擎状态上调用 `mark_saved`。若当前修订已前移，则以提交快照作新基线接续后续操作；界面保持未保存。标记涂黑可撤销，应用后按实际处理对象反馈，完整重写件的分发验收见 AC-06。中文 OCR 单列后续，用中文扫描样本记录识别错误、文字层定位、模型来源与四目标包体再定可交付范围。使用内置 ocrs，关闭外接 tesseract。 [PDF 页面操作](../src-tauri/plugins/taoffice-pdf/renderer/pdfPageEdits.js) |
| Image | 首批采用 image-rs 的 `image` 实现旋转、裁剪、像素标注及 PNG/JPEG 导出。在核心 PNG/JPEG 预览中提供显式模块编辑动作。滤镜或标注遇到经样本证实的缺口时再评估 photon-rs 及其第二套 image 依赖。 | 显示解码来源和实际像素尺寸，完整解码才标为原图编辑。RAW 内嵌预览、PSD 合成图或缩略图的可用尺寸须明确。HEIC 沿用现有解码，编码在专利和分发核查后单列。 [图像查看器](../src-tauri/plugins/taoffice-image/renderer/ImageViewer.jsx) |
| Project | 独立插件读取 MPX 和 MSPDI，保留 MSPDI 另存。支持包含任务表、前置表和动态甘特图的 XLSX 往返。MPP 仅导出，由 Windows 上已激活的 Microsoft Project 桌面版生成。 | 按任务 UID 对照日历例外、工期、日期、前置、分配、基线编号与日期。用 Excel 修改后重算并导回插件。Windows 用 Microsoft Project 重开导出的 MPP，记录实际应用版本和排程。 [调度实现](../src-tauri/plugins/taoffice-project/renderer/projectSchedule.js) · [历史回执](taoffice-m4-verification.md#project-交换格式语料) |
| Visio | libvisio WASM 渲染 VSD/VSDX，VSD 只读。VSDX 简单形状由模块现有 OPC 补丁按源对象 ID 修改已验证的文字、坐标或颜色。VSD 与 VSDX 可导出当前页或全部页面为可编辑的 `.drawio`。 | 在 Visio 重开核对命中形状。在 draw.io 重开导出文件，核对页面、形状、文字、颜色、分组、连接点及折线，并验证编辑后可保存。记录复杂 Master、连接器、EMF 的渲染和编辑边界。 [Visio 查看器](../src-tauri/plugins/taoffice-visio/renderer/VisioViewer.jsx) |

Visio 导出使用同一已解码页面及已完成的编辑预览。独立插件生成 diagrams.net 的页面和可编辑图形、文字与连接线。VSDX 按 OPC 形状关系恢复分组，按源 ID 和连接记录绑定形状或组的端点，并保留未粘连端点。VSD 使用 libvisio 可见几何推断距离足够接近且唯一的端点。复杂路径作为可移动、可变形的矢量形状，位图作为独立图形。曲线连接线可用密集折点编辑，部分渐变、图案和效果会简化。可导出最多 10,000 个图形单元，文件上限 20 MiB。工具栏和共享模态应用 UI-DLG-03/04/06/07/09、UI-FOC-02 和 UI-OTH-03，独立保存副本，浏览器提供下载。 [导出控件](../src-tauri/plugins/taoffice-visio/renderer/VisioDrawioExport.jsx)
| Video | 系统 WebView 直播放、兼容处理后播放、签名 FFmpeg 宿主转码导出分别声明平台与格式。转换输入和输出各限 32 MiB，直播放按设备解码能力。首批有视频时选一个主视频流，有音频时选一个主音频流，导出前显示选轨与目标格式。 | 输出用独立解码器核对时长、轨道、声道与尺寸，原生窗口验证首帧、定位、音画推进和切走暂停，Wayland/AVI 分列。WebM（VP8/Opus）独立验收。对外开放 MP4 编码前须核实实际随包分发的 vcpkg 自建 OpenH264 的授权依据，记录二进制来源、平台、适用条件与结论。 [媒体回执](taoffice-media-corpus-verification.md) · [Cisco 分发说明](https://www.openh264.org/faq.html) |

Image 的独立工作区从 Tools、Explorer 的「打开方式」或 Core 预览的「在 TaOffice Image 中编辑」进入。常规打开 PNG/JPEG 进入 Core 预览。模块从源文件解码像素和 EXIF 方向，在有界 Worker 会话中按完整像素坐标提交旋转、裁剪和矩形标注，工具栏显示尺寸并提供撤销和重做。另存使用当前窗口的系统文件对话框，允许生成 PNG 或 JPEG 副本。第一个可编辑版本为 0.2.0，两类输入的验收见 TC-TAOFFICE-126/127，裁剪模态的浏览器和签名桌面用例见 TC-UIC-DLG-taoffice-image-crop-browser/native。相关规则为 UI-BTN-03/04、UI-DLG-03/04/06/07、UI-INP-05、UI-FOC-02 和 UI-PAT-15。

### 5.1 Project 工作簿交换

从已打开的 Project 窗格导出整个当前排程。Tasks 表的蓝色单元格供编辑任务名称、小时工期和起止日期，计算列显示排程。单独填写开始或结束日期保留工期，同时填写两者则根据工作时间计算工期。Dependencies 表支持 FS、SS、FF、SF 和有符号的工时、经过时间或工期百分比滞后，每个任务预留两条可编辑依赖。甘特表随最早和最晚排程日期自动调整坐标，每列的天数由跨度决定。日期和工时公式基于有效工作日历的累计时间，包含班次、日期例外与资源日历。

Excel 2021 或更高版本可执行工作簿公式。首批支持从开始日期排程且最多 192 项任务的项目，工作区间覆盖原排程前后各 366 天。日期、重复前置及依赖环错误在工作簿中提示。导回时只读取 TaOffice Project 所生成结构的可编辑值，重新计算而不依赖公式缓存。源 MSPDI 为保真基线，保留原日历、资源、分配和基线。用户检查选中文件后应用为当前窗格草稿，再用另存提交。任务增删在 Project 中完成。

MPP 导出由 Windows 插件宿主把当前 MSPDI 交给本机 Microsoft Project，再经文档另存协议发布新文件。安装和模块生命周期继续由原清单管理，Workbooks 不引入模块自有数据。MPX 仍由锁定的 mpxj-rs 转换，其签名包随附库源码和重链接说明。 [FileOpenEx](https://learn.microsoft.com/en-us/office/vba/api/project.application.fileopenex) · [FileSaveAs](https://learn.microsoft.com/en-us/office/vba/api/project.application.filesaveas)

### 5.2 Visio 与 draw.io 双向交换

从文件资源管理器、最近文件或「打开方式 → TaOffice」打开本地 `.drawio` 文件，进入独立 Visio 工作区。以 diagrams.net 经典编辑界面为参照，提供形状库及搜索、拖放与连接器、右侧格式面板、样式与富文本、对齐和分布、分组和层叠、图层、页面管理、查找、缩放、剪贴板、撤销与重做。整份图纸在同一会话中编辑，保留多页、稳定 ID、连线端点、嵌入图片和自定义对象数据。VSD/VSDX 的页范围导出可编辑 `.drawio` 后，从同一工作区打开编辑。沿用 AC-14 的双向交换与独立应用读回。

Visio 签名插件随包提供锁定版本的 diagrams.net 编辑器和离线资源，保留独立 iframe 的不透明来源。编辑器资源由签名模块宿主验证。宿主通过专用 MessagePort 收发图纸、状态和有限命令，文件读取与发布由 Core 授权。应用依赖同一文档快照做原路径提交、草稿、关闭确认及导出。离线工作区提供本地编辑和导出，网站的云盘、分享、联机协作和外部插件属于在线服务范围。外部图像引用保留在图纸中，画布只加载本地资源和嵌入图像。沿用 20 MiB、100 页和 10,000 个图形单元的输入及写出限额。

「保存」和 Ctrl/Cmd+S 提交到该文件的原 `.drawio` 路径，沿用 §4.1 的原路径租约、备份、版本冲突及恢复。仅有副本权限的本地会话将「保存」交给 `.drawio` 另存流程。每次进入「另存为」默认使用 `.drawio` 格式与后缀。明确指定 VSDX 后生成独立、可编辑的 OPC 图纸，保留可转换对象和连接拓扑。转换结果报告简化项。明确指定 SVG 后生成当前页图像。取消选择位置、转换失败或发布其它格式时，保留当前 `.drawio` 草稿及文件关联。

经典编辑器的「文件 → 另存为」与宿主工具栏共用同一个格式选择器。「文件 → 导出为」可明确选择 VSDX 或当前页 SVG。系统选择器从所选格式生成建议后缀，缺少后缀时补齐。混用其它后缀时界面提示对应的格式要求。每次重新打开「另存为」回到 `.drawio`。编辑中的主题和字号变更保留会话及撤销记录，界面语言在重新打开图纸时应用。 [编辑器接入](../src-tauri/plugins/taoffice-visio/editor/frame.js) · [另存对话框](../src-tauri/plugins/taoffice-visio/renderer/DrawioSaveAs.jsx)

宿主的保存按钮、格式选择、结果反馈和关闭确认遵循 UI-BTN-03/04、UI-DLG-03/04/06/07/09、UI-FOC-02、UI-INP-06、UI-KEY-02/07、UI-OTH-03 和 UI-PAT-15。图形编辑采用 UI Standard §9 的 EXC-DRAWIO-CANVAS，保留 diagrams.net 操作布局，随应用主题、语言和有效字号适配。

### 5.3 独立工作区和文件路由

主窗口左轨顺序为 Home、Workspaces、Sessions、File Explorer、Tao Notepad、TaOffice、Tools。Tao Notepad 进入独立大视图，独立保留文字文档标签、打开/新建、选区、滚动、未保存内容和关闭状态。File Explorer 保持文件浏览、预览及文件菜单职责。从文件资源管理器、最近文件和其它入口选择「用 Tao Notepad 打开」时，激活该工作区的对应文档。普通源码按已有的 Code Workspace 规则路由，显式 Notepad 选择优先。

TaOffice 按钮展开靠近左轨的抽屉，含 Word、Excel、PPT、PDF、Visio、Project 六个项目。选中即关闭并进入该项目的独立大视图，各视图有独立文件标签和本地文件打开入口。点击抽屉按钮、Escape 或点击外部可收起，键盘可打开并选择任一项。返回某个模块时恢复该模块上次激活的文件，切换保留其它工作区的编辑会话。未安装或禁用时使用现有模块状态、安装入口及「用系统应用打开」反馈。图像和视频入口放在 Tools。File Explorer 和其它位置显式「用 TaOffice 打开」时按文件提供者跳到对应视图。临时只读来源继续使用绑定的文档权限，未保存对话框由窗口的统一关闭保护处理。

对应 UI-STANDARD 为 UI-PNL-03/08、UI-POP-01/03、UI-TAB-02/03、UI-FOC-02、UI-PAT-15、UI-SRF-01。以截图的红点位置为插入基准，沿用左轨的紧凑与带名称样式。

### 5.4 File Explorer 新建 TaOffice 文件

File Explorer 的「新建」菜单和目录空白处菜单提供「TaOffice 文件…」。入口复用现有新建对话框。选择文件类型时填入建议文件名，用户可以改名，扩展名须和所选格式匹配。创建成功后刷新 Explorer，在原目录选中新文件，并打开对应的独立 TaOffice 工作区。返回 Explorer 时仍选中该文件。

新建类型为 Word `.docx`、Excel `.xlsx`、PowerPoint `.pptx`、PDF `.pdf`、Visio `.vsdx` 与 `.drawio`、Project `.mppx`、Image `.png` 与 `.jpg`。初始文档分别包含可输入段落、空白工作表、空白幻灯片、空白页、空白图页、带工作日历的空项目或空白位图。Video 从媒体文件打开和导出。旧格式、含宏格式和 MPP 适用各自的导入或导出约定。

各签名插件在自己的前端入口提供可选 `createDocument(extension)`。回调只接收扩展名并返回规范文件字节。Core 使用当前启用的签名模块和现有文件关联，模块版本或创建会话变化时重新核对调用归属。缺少生成器时在对话框提示安装、启用或更新插件。模板与格式依赖随模块交付，沿用 `coreApiVersion` 1。

Core 将字节交给现有 `local_create_entry`。可选 `content` 表示带内容的精确文件名创建，内容限制为 4 MiB。原生在目标目录暂存完整内容后原子发布。目标已经存在、格式生成失败或写入失败时保留输入，用户可改名或重试。创建期间显示进度并防重复提交。对话框的标签、错误、Esc、焦点返回和 IME 按 UI-BTN-04、UI-SEL-01、UI-INP-02/06/07、UI-DLG-03/04/06/07、UI-FOC-02 和 UI-PAT-15 验收。

## 6. 实施顺序

开发完成可以按工作包验收。首批 Office 增强版在同一候选版本验收核心编辑、原路径保存、同格式往返和实际签名包。原路径写入的核心契约是首批四个模块生产启用的共同依赖，语料与交互实现可先使用已有副本发布通路验证。zip 升级作为独立的核心变更优先推进，后续模块按自身包边界落地。

| 任务 | 代码所有者与直接交付 | 依赖和验收 |
| --- | --- | --- |
| TASK-01 归档版本 | `src-tauri/Cargo.toml/Cargo.lock`、`viewer/archive.rs` 及其它实际 zip 消费者。输出锁定依赖、受影响路径和 XZ/ZIP 等已支持格式的前后对照。 | 可开始。AC-07、V-01/V-06。 |
| TASK-02 编辑会话及基线 | `taomni-plugin-api/frontend/documentDraft.js`、核心 `closeGuard.ts/viewerCommands.ts/ViewerDialogs.tsx`，拟新增 `src/components/viewer/RecoveryDialogs.tsx`（「恢复上一版本」与草稿恢复提示，`ViewerDialogs.tsx` 保持未保存确认）与 `src/lib/openFile/recoveryDraft.ts`（模块草稿日志的读取、回读校验、恢复与丢弃入口，避免继续增大已超 500 行的 `documentStore.ts`）。实现按 `draftId` 发现、选择和恢复，关闭前核对当前修订，显示配额、解锁和迟到回执状态，在 `qa-ui-auto-tests/fixtures/taoffice` 建立 V-04 的工作流、样本、原应用读回结果对照。 | 可开始。AC-01/02/03/04/05/09/10、V-01/V-02/V-04。 |
| TASK-03 核心保存 | `src-tauri/src/commands/viewer.rs`、`viewer/document_access.rs`、拟新增 `viewer/document_commit.rs`、`viewer/document_backup.rs`（备份与恢复会话、备份生成与命名、三份保留、恢复预检、事务记录与启动核对，复用 `workspace/atomic_write.rs` 的有界写入与 `old_hash/written_hash`）、`viewer/document_draft_store.rs`（按 profile 与模块持久化草稿头与操作体、回读校验、配额和清理）、`ModuleDocumentPane.tsx` 与 `mediaStream.ts`。先执行 §4.3 的候选传输测量，再固定有界接口。持久化草稿的基线引用、分会话索引与修订，通过核心 Vault 保护加密 PDF 草稿。加入当前窗口文档租约、受限原路径写入、备份、外部修改冲突和恢复。命令规划为 `viewer_document_open_edit / viewer_document_commit / viewer_document_close_edit`，核心在可选 SDK 方法里持有租约，模块提交不接受用户路径；恢复与草稿命令复用同一租约族。同步 Tauri 命令许可、兼容契约和 core-only 回归。 | 与 TASK-02 先落共同接口。AC-01/02/09/10、V-01/V-02/V-03/V-06。是首批 Office 发布前置。 |
| TASK-04 Excel | `taoffice-excel/renderer/`（`Worksheet.jsx`、`useWorkbookEdits.js`、`CellEdit.jsx`）与 `module.json`。接入 BetterOffice XLSX 0.6.1 会话（Worker 内 WASM）：阶段一覆盖区域导航、输入/粘贴、公式和撤销；阶段二实现数字格式、列宽、冻结、按区域筛选与排序、清空范围、查找替换及其 `autoFilter`/`sortState`/`cols` 写入，先用 §4.4 的结构化表样本定筛选/排序适配。首批从选区建基础柱形图，已有图表调整和条件格式分别回归，第二批透视分析见 TASK-09。calamine + IronCalc（`src/sessions.rs`、`src/workbook_copy/`）保留作兼容回退，前端与回退宿主分别测。 | TASK-02 的修订号契约。可先接入引擎并采样。候选包集成依赖 TASK-03，发布前按 V-05 锁定阈值并复测。AC-01/03、V-01/V-02/V-03/V-04/V-05。 |
| TASK-05 Word | `taoffice-word/renderer/`（`WordViewer.jsx`、`wordXml.js`、`wordPageLayout.js`、`useWordPreview.js`）、`vite.config.ts` 和 `module.json`。先完成 §4.5 的签名中文选区和缩放验证。将选区、IME、格式和布局接入 0.6.1 的编辑会话，增加文本框编辑与可撤销的页面设置，用同原件在 Word 的分页核对自然重排，保留兼容编辑。 | TASK-02，生产启用依赖 TASK-03。AC-01/04、V-01 至 V-05。 |
| TASK-06 PPT | `taoffice-ppt/renderer/`（`PresentationViewer.jsx`、`presentationPackage.js`、`SlidePreview.jsx`、`SlideNavigation.jsx`）、`vite.config.ts` 和 `module.json`。先完成 §4.5 的签名画布命中与 IME 验证，按 §4.2.1 实现有无备注母版两种首建路径并验证对象动画放映。接入文本/普通形状编辑与签名隔离渲染，增加备注、新增/复制/删除/重排页、母版套用、切换、动画和连接器，按 OOXML 唯一性和引用关系分配编号，保持缩略图和现有兼容模式。 | TASK-02，生产启用依赖 TASK-03。AC-01/05、V-01 至 V-05。 |
| TASK-07 PDF 和后续模块 | §5 各模块独立制定变更和案例。PDF 接入 PdfCraft（新增独立 Rust 1.100.1 签名宿主，锁定 `pdfcraft-engine` 的 git 提交，核对 craft-libs 与 hayro 补丁并称重），并接入原路径保存（DEC-03 扩展，前端仍用当前技术栈，与宿主通过模块命令配合）；对齐 pdf.js 的页标识、修订和坐标，永久涂黑及清理走完整重写，按 AC-06 读回加密组合样本。Project、Visio、Image 和 Video 的交付文件与各自独立读回见 §5、AC-08。语料补齐可先开始。ZIP/7z 创建及加密在 TASK-01 后独立发布。 | AC-01/02/06/07/08、V-02/V-03/V-04/V-06。 |
| TASK-08 联调及发版 | 变更模块的 `module.json`、签名前端资产清单、四平台包、数据/备份/迁移夹具、feature-list、testid 目录、Browser/Native 用例和核心兼容契约。 | 首批集成须包含 TASK-03–06 以及 TASK-07 中的首批 PDF 工作流、原路径保存与恢复，按 §8 上传回执并更新发布记录。V-02 至 V-06。 |
| TASK-09 Office 第二批 | 在 TASK-05 的 Word 会话接入批注锚点、批注部件与 `w:ins`/`w:del` 的接受/拒绝。在 TASK-04 的 Excel 会话补建表、透视定义/缓存、源范围与刷新事务。在 TASK-06 的 PPT 会话增加本地图片部件、关系、锚点、对齐和叠放顺序。三者接入既有撤销、恢复和序列化。 | 各自依赖对应的首批格式会话，按模块独立交付。用 AC-11 的三份工作文档在 Microsoft 365 桌面应用重开，再按 TASK-08 验证签名模块。V-01/02/03/04/06。 |
| TASK-10 旧格式与 Project 交换 | Word/Excel 增补 `.doc`、`.xls`、`.docm`、`.xlsm` 打开与原件保护。Project 插件负责 XLSX 导入导出、工作日历公式、甘特和 MPP 导出。 | AC-12/13，§5.1，V-01 至 V-04。 |
| TASK-11 Visio draw.io 双向交换 | Visio 的原格式导出、`.drawio` 识别、隔离画布与文件编辑由签名插件负责。核心扩展文档路由，共享解析和渲染资产由插件 API 持有。 | AC-14，§5.2，V-01 至 V-04、V-06。 |
| TASK-12 独立工作区 | 主导航、Tao Notepad 视图、TaOffice 抽屉、六类独立工作区、Tools 入口及打开方式统一路由。复用当前窗口的多标签、关闭保护及模块状态。 | AC-15，§5.3，V-01 至 V-03、V-06。 |
| TASK-13 Explorer 新建 TaOffice 文件 | Explorer 菜单、对话框、创建操作、Core 文件写入及签名模块的空白文档生成器。更新模块清单、生产构建和用例目录。 | AC-16，§5.4，V-01 至 V-04、V-06。 |
| TASK-14 Visio diagrams.net 编辑与原格式保存 | 签名编辑器、形状资源、文档会话、Core `.drawio` 编辑租约及显式 VSDX 输出。替换简化画布的属性面板与历史实现，更新签名资产和用例。 | TASK-03/11，AC-17，§5.2，V-01 至 V-04、V-06。 |
| TASK-15 Office 桌面体验对齐 | 对照 §1.2 核验共用功能区、Word 混合字符格式、Excel 公式和单元格外观、PPT 备注及画布和 PDF 连续阅读。用现有保存、重开和撤销路径验证渲染与编辑结果。分别构建受影响的签名插件。 | TASK-04/05/06/07，AC-18，V-01 至 V-04、V-06。 |

### 6.1 开发与验收追踪

任务以本表的代码入口和验收条目作检查点。更新规则映射的用例与对应源码一起提交。原应用互操作、性能和生产包签名分别按 V-04、V-05、V-06 补齐实测回执。 [2026-12-02 开发交接](taoffice-redesign-v2-handoff-2026-12-02.txt)

| 任务 | 实现锚点 | 验收与证据入口 |
| --- | --- | --- |
| TASK-01 | 核心归档依赖及查看器 | AC-07，TC-TAOFFICE-006/009/115–118，锁定依赖及独立解压器读回 |
| TASK-02 | 插件 API 文档修订、窗口关闭保护 | AC-01/02/09/10，TC-TAOFFICE-061/062/065/066/090 |
| TASK-03 | 核心 viewer 文档租约、原路径提交、备份和草稿 | AC-02/09/10，TC-TAOFFICE-081/082、Rust viewer 单元测试 |
| TASK-04 | TaOffice Excel 网格、公式、引用选择、单元格边框和格式、筛选、排序及图表 | AC-03，TC-TAOFFICE-063/064/073/094/098/137/138/143/144/151/152 |
| TASK-05 | TaOffice Word 纸面、选区、文本框、节级布局、阅读溢出分页和查找 | AC-04，TC-TAOFFICE-061/062/071/072/112/118/119/139/140/149/150 |
| TASK-06 | TaOffice PPT 缩略图、选区、结构、备注和放映 | AC-05，TC-TAOFFICE-067/068/069/078/086/141/142 |
| TASK-07 | PDF 独立宿主、图像、媒体、归档模块 | AC-06/07/08，TC-TAOFFICE-074/082/085/100/126/127，独立工具读回 |
| TASK-08 | 签名包、模块注册和 QA 平台工作流 | TC-TAOFFICE-005、`qa-ui-auto-platforms.yml` 原始分片，V-06 的发布回执单独核对 |
| TASK-09 | Word 审阅、Excel 表和透视、PPT 图片 | AC-11，TC-TAOFFICE-095/096/101–106 |
| TASK-10 | 旧格式预览、Project 模块工作簿和 Windows MPP 宿主 | AC-12/13，TC-TAOFFICE-029/030/049/050/053/054/107–110，MPP 写出和重开待实机验证 |
| TASK-11 | VSD/VSDX → draw.io 导出、draw.io 文档编辑 | AC-14，TC-TAOFFICE-120/121，TC-TAOFFICE-122/123 |
| TASK-12 | 主导航、工作区标签、文件路由和关闭保护 | AC-15，TC-TAOFFICE-124/125，并迁移受影响的现有入口用例 |
| TASK-13 | Explorer 创建、模块模板及打开路由 | AC-16，TC-TAOFFICE-128/129、文件写入单测及原应用读回 |
| TASK-14 | Visio 隔离的 diagrams.net 编辑器、同格式提交与显式转换 | AC-17，TC-TAOFFICE-122/123、文档会话单测和独立格式读回 |
| TASK-15 | `DocumentRibbon.jsx`、`WordParagraphEditor.jsx`、`wordPageDecorations.js`、`wordPreviewFlow.js`、`WorkbookFormatRibbon.jsx`、`SlideViewport.jsx`、`SlideTextCommands.jsx`、`PdfPageFields.jsx`、`PdfTextMarkupCommands.jsx`、`PdfReadingTools.jsx` | AC-18，TC-TAOFFICE-007/008/017/018/019/020/039/063/064/078/101/102/113/114/133/134/139–152，按模块保留原应用画面和可编辑文件 |

### 6.2 WPS 命令、上下文菜单与 Native 工作包

本机基准为 Linux WPS Office 12.1.2.29183 的中文界面，窗口 1440×900。Writer 打开微软项目成本表、表格打开微软销售模板、演示打开 Apache POI 的裁剪图片演示稿。PDF 打开两页采购表单。四个应用均从原始文件进入。Writer 改首列表头后读到 `Budget phase `，表格修改 Output!C5 后读到数值 5200，演示按 Ctrl+M 并保存后页数从 1 增至 2，PDF 改联系人后独立读到 `Contact=TaOffice PDF review`。每份输入的来源和许可见夹具目录。[WPS 实机采集与命令索引](taoffice-research/wps-linux-20261203/README.md) · [原始文件](../qa-ui-auto-tests/fixtures/taoffice/README.md)

用户要求采集所有操作入口。保留每个命令所在页签、组、菜单路径、顺序、适用对象、可用条件和键盘入口。同一命令在功能区、右键和键盘的目标与撤销单位应一致。安装资源提供静态入口清单，真机逐对象展开菜单补动态项、中文文案、图标、选区以及执行结果。菜单中的动态字体、颜色、样式、文件历史等记录生成规则、空集边界和展开样本。会员、云服务、平台专属与版本不可用的项目也登记其真实入口和前置条件。产品范围有待裁定的项目保留在清单。验收逐项关联 Native 用例、实际结果和回执。

| 工作包 | 对照条件与实现职责 | Native 完成条件和已有入口 |
|---|---|---|
| TASK-16 逐控件取证 | 核对资源清单中的每个入口与实机截图；补右键、二级菜单、对话框、禁用/只读和对象工具页。列出仅声明、已看到、已执行并读回的条目。先补文字/表格/演示，再补 PDF 及有参照原应用的其它模块。 | AC-19、V-07。四个应用已核查 38 个页签、4 个文件菜单及 17 个对象右键入口，逐项转录 861 条可见条目，含重复入口。截图和执行状态随表保存。 |
| TASK-17 演示页操作 | `SlideNavigation.jsx`、`SlideCanvas.jsx`、`SlideCanvasMenu.jsx`、`SlideThumbnailMenu.jsx` 负责缩略图、图片、文本框/形状与页背景的对象命中与键盘菜单。`useSlideStructure.js` 负责新增、复制、删除和隐藏事务。选择对象或缩略图后打开右键，隐藏状态与层叠/版式/动画命令与功能区共享事务。 | AC-05/19、V-03/07。PPT 0.3.28 已交付图片叠放（上移/下移一层、置于顶层/底层）、文本框编辑/复制与动画窗格入口、页背景右键（版式、插入文本框/矩形、新建/隐藏页、从当前页放映）及缩略图版式入口，通过 17 组 75 项前端单测、Browser 155（`run-20261203-152358-588954960`）、本机签名 Native 159（`9f2f1aa3c` / `run-20261203-163608-479361673`，166 步全通过并读回隐藏页 `show="0"` 及 `Canvas menu note`）与本机 WPS 演示重开/插页保存读回。 |
| TASK-18 文字编辑 | `WordEditingPage.jsx`、`WordParagraphEditor.jsx`、`WordContextMenu.jsx`、`useWordContextMenu.jsx` 处理正文、表格和图片选区及上下文菜单。首先保证插段、格式、剪切/复制/粘贴和查找的对象与焦点，再实现表格、图片、审阅等上下文入口。复用段落/批注命令及已有草稿历史。 | AC-04/11/18/19。Word 0.6.18 已交付正文、表格单元格、列表项与内嵌图片右键及 `Shift+F10` 菜单（复制/剪切/粘贴、全选段落/单元格、加粗/斜体/下划线勾选态、对齐子菜单、列表增减缩进、插入批注与记录修订、图片插入题注与另存为图片、`Escape` 回焦与选区保留），通过 19 组 67 项前端单测、Browser 153（`run-20261203-151526-350102945`）、本机签名 Native 154（`run-20261203-160905-680467373`）与 158（`run-20261203-164332-634877712`，验证加粗 `Scope review` 与 `word/comments.xml`）及本机 WPS 文字重开保存读回。 |
| TASK-19 表格编辑 | `Worksheet.jsx`、`WorkbookWorkspace.jsx`、`WorksheetCellMenu.jsx`、`WorksheetHeaderMenu.jsx`、`WorksheetTabMenu.jsx`、`WorksheetDialogs.jsx`、`workbookStructure.js` 负责单格、范围、行列标题与工作表标签命中及右键菜单。沿用当前工作表选区与工作簿事务，覆盖行列插删/隐显/行高列宽与工作表增删改移。 | AC-03/11/19。Excel 0.4.25 已补齐行/列标题右键（复制/剪切/粘贴、上下/左右插删行列、隐藏与取消隐藏行列、行高/列宽弹窗、清空）及工作表标签右键（插入/重命名/删除/左移/右移工作表，均支持单步撤销重做与包保真校验），通过 12 组 61 项前端单测、17 项宿主单测、Browser 162（`run-20261203-153753-924837731`）、本机签名 Native 157（`run-20261203-161426-743394332`）与 160（`9f2f1aa3c` / `run-20261203-163608-479361673`，146 步全通过并读回 `Summary` 标签与 `row 5 ht=28`）及本机 WPS 表格重开保存读回。 |
| TASK-20 PDF 与其余工作区 | PDF 按页面、文字、标注、表单和缩略图分别采集；复用页面、注释、涂黑和恢复命令。图像、视频、Project、Visio 分别按 §5 使用能执行相应操作的桌面参照，记录适用与缺失入口。 | AC-06/08/13/14/17/19。PDF 0.3.18 已交付选中文字右键（复制、高亮、下划线、删除线，保留选区且下划线/删除线不向 PdfCraft 宿主传递高亮色）、页面右键（左右旋转 90°、选择/手型工具单选、适应宽度、查找文字、隐藏/显示导航窗格）与缩略图右键（左右旋转、上移/下移/删除页，尊重权限与 `Shift+F10`/`Escape` 回焦），通过 14 组 39 项前端单测、7 项 Rust 宿主单测、Browser 017/079/145/147（`run-20261203-155230-585296732`、`run-20261203-155523-563260623`）、本机签名 Native 018/080/148（`run-20261203-161426-743394332`）与 146（`9f2f1aa3c` / `run-20261203-163608-479361673`）及本机 WPS PDF 实机显示三类标注与独立 `/QuadPoints` 读回。 |
| TASK-21 逐项合批 | 功能区和右键复用活动文档命令；命中未选中对象时先依照基准调整选区。Esc、点击外部、切换标签、禁用状态和异步菜单都检查原目标。采用 UI-POP-01、UI-FOC-02 和 UI-KEY-04，具体用例按实际控件补充规则。 | V-03/05/06/07。每个变更批先验 Linux 已签名插件，保留输入/输出及回执。累计完成后再跑 Windows/macOS 的原生菜单、键盘与文件读回以及完整回归。 |

TASK-18 本批补充普通正文和同一单元格内连续纯文字段落的跨段选区。Shift+方向键沿实际文字和折行移动，跨段替换采用一次结构编辑，保留首段前缀、末段后缀及其字符格式。跨单元格、带节属性、修订、批注锚点和含图的段落拒绝合并。UI-FOC-02、UI-KEY-04 对应 TC-TAOFFICE-163/164。

Word「开始 → 样式」对照 WPS 文字开始页的横向样式预览与 Microsoft Word 支持文档中的当前样式边框。前三个预览读取当前 DOCX 的样式定义，更多段落样式来自同一文件。TC-TAOFFICE-114 用同一文档检查选中态、键盘应用、撤销、保存和重开。[WPS 开始页](taoffice-research/wps-linux-20261203/writer/tab-home.webp) · [Microsoft Word 样式库截图](https://support.microsoft.com/en-us/word/media/word-2016-highlighted-style.png)

**AC-19** 每个对象和命令可从索引追溯到原应用版本、可复现输入、展示位置及状态。对承诺交付的动作，分别从实际可用的功能区、右键和快捷键触发，对比焦点、选区、撤销、重做和结果。修改文件的命令重开同一路径，独立检查 OOXML/PDF 的对应内容及未涉及的关联对象。视图和导航命令核对页、缩放、像素或焦点。只读及无选区的用例确认操作边界和磁盘原件。


独立工作区首次进入时显示一排顶部快捷操作。TaOffice 的打开按钮使用文件夹图标、无障碍名称和悬停提示；文档载入后同一个入口随插件功能区显示。移除空页下方的占位命令区。Tao Notepad 从 Explorer 或编辑器自己的文件菜单打开文件，独立视图移除左上角的打开按钮。Browser 124 和 Native 125 核对八个工作区入口、文件选择器取消后焦点、实际 Word 文件打开后的唯一图标及可编辑状态。050/051 覆盖 Notepad 空视图的草稿恢复。

普通 DOCX 在 WPS 正文输入后按 Esc，插入点继续接受文字；复现文件保存后读回 `Body paragraph after Escape`。TaOffice 通过功能区的「阅读视图」切换显示，保持正文 Esc 后继续键入。153/154 在 Apache POI 五图文件验证题注焦点、继续输入、保存和媒体读回。

**V-07** 实机参考、产品执行与文件读回分别记录。新用例在 `qa-ui-auto-tests/cases/` 登记并纳入策略、依赖和功能目录。每项回填样本摘要、菜单路径、可观察检查点、执行平台、插件版本、候选 SHA 和回执。首次先完成一条由参考到落盘的纵向流程，再对同一对象扩充命令。磁盘结果和签名模块用 Native 验收。发布沿用 V-05、V-06 及已有原应用互操作要求。

## 7. 决策记录

| 本轮编号 | 历史记录与本轮结论 | 状态及依据 | 追踪 |
| --- | --- | --- | --- |
| DEC-01 引擎和自研界面 | D1 的 BetterOffice 主路径直接进入正式实现。采用框架无关 core 和 Taomni 编辑命令、布局与控件。基线包、可验证格式操作及兼容回退属于同一个交付任务。 | D1 用户已定，接入边界为本轮设计决定。 [BetterOffice 证据](#3-上游复核与选型) | AC-04/05，TASK-05/06，V-02/04/05 |
| DEC-02 Excel | D2 改为 BetterOffice XLSX 作主路线，保留其全部 Excel 功能（公式计算、图表、条件格式、筛选、冻结、验证规则等，以回归语料为准；透视表编辑深度待核实），不只限于网格编辑。Taomni 自研窗口、功能区、公式栏和命令语义；React 组件在实施中评估是否可用，不默认采用。calamine + IronCalc + 手术式保存降为兼容回退，Univer 退出 D2。 | 2026-11-29 用户定案采用 BetterOffice，保留全部 Excel 功能。XLSX 保存以原应用正常工作、内容无损和版式保真验收。 | AC-03，TASK-04，V-01/02/03/04/05 |
| DEC-03 首批保存 | v2.1 已提出原件备份并保护只读来源。线框 v1 对照了 A 先发同格式副本和 B 同批交付原路径保存。选定 B，普通本地 DOCX/XLSX/PPTX/PDF 的 Ctrl/⌘+S 写回当前路径，另存副本始终为独立命令。核心冲突检查、失败恢复和原件备份是交付组成部分。 | 2026-11-29 用户选择 B；同日用户决定 PDF 纳入原路径保存（v2.6 扩展），前端与 PdfCraft 宿主配合，仍用当前 taomni 前端技术栈实现。对照线框为 1320×660、Excel 本地工作簿，§1.1/§4.3 为当前行为。 | AC-01/02，TASK-02/03/04/05/06/07，V-01/02/03/04 |
| DEC-04 归档 | 保留 D7 的先升级再启用 ZIP/7z 创建和加密，RAR 用于提取，配置默认值延续现有。原来把安全依赖和全部归档功能塞进同一阶段，本轮拆成可单独交付的批次。 | D7 用户已定，发布批次为本轮设计决定。 [版本证据](#3-上游复核与选型) | AC-07，TASK-01/07，V-01/06 |
| DEC-05 其它格式 | D3 PDF 改为 PdfCraft 代码级集成（taoffice-pdf 新增独立编译的签名宿主，本轮固定 Rust 1.100.1），pdf.js 作主渲染，@cantoo/pdf-lib 保留为兼容写入。D4 Visio 沿用 libvisio WASM。D5 图像像素编辑、HEIC 编码单列。D6 Project 保留 MPX/MSPDI，增加 XLSX 往返与 MPP 导出。D9 视频及可选轨道增强。 | D3 用户已定（2026-11-29，代码级使用，TaOffice 各模块为独立插件），2026-11-30 补充 D6，D4/D5/D9 沿用 v2.1 的推荐。 | AC-06/08，TASK-07，V-02/03/04 |
| DEC-06 协同和发布 | D8 的 Loro 只跟踪。D10 沿用 `media` 与候选状态，正式目录提升独立验收。D11 逐个签名包称重，100 MB 门禁继续沿用。 | 沿用 v2.1 推荐，按当前 schema、目录及回执要求细化。 | TASK-08，V-05/06 |
| DEC-07 v2.3 首批范围 | 三份 v2.3 原型演示的能力并入首批：Word 文本框查看与修改、页面设置；Excel 数字格式、列宽、冻结、按区域筛选与排序、查找替换、清空范围；PPT 备注编辑、独立新增文本框、基于已知版式新增页、复制/删除/重排页、母版套用、切换、动画、连接器。部件授权见 §4.2.1，任务见 §6，验收见 §8。 | 2026-11-29 用户决定，不做延后。原型只作设计产物，能力以本文列出的可观察结果和原应用读回为准。 | §1、§4.2.1、§6，AC-01/03/04/05 |
| DEC-08 冲突覆盖保存 | 「仍然覆盖保存」降级为后续增量，首批冲突对话框只有「查看磁盘版本」与「另存副本」两个出口。 | 2026-11-29 用户决定。强制覆盖会绕过 §4.3 的提交前摘要复查与原件备份，冲突后写入的磁盘内容不可追溯，因此不得在首批实现。 | AC-02 |
| DEC-09 保存保真与验收 | Office 接受语义等价的 XML 写出，Word 允许自然重排，PPT 接受合法唯一编号。PDF 永久涂黑与清理完整重写。Office 语料按覆盖验收，性能在候选发布前锁定并复测。 | 2026-11-29 用户确认全部六项。[确认记录](taoffice-redesign-v2.6-review.md#已确认的六项验收调整) | §4.2、§4.5、§5、AC-01/04/05/06、V-04/05 |
| DEC-10 v2.9 实施安排 | 独立会话草稿绑定可重放基线，加密 PDF 草稿由 Vault 保护。原路径由核心提交，先测 32 MiB 边界再固定传输。Office 主要工作流分两批，签名编辑适配提前验证。PDF、Project、归档、Visio、图像和视频按 §5 的实际产物及读回结果交付。 | 2026-11-29 用户采纳全系列评审建议。具体批次与验证样本按本轮授权安排，技术实验和发行授权按对应任务取证。[评审与实施对应](taoffice-redesign-selection-review.md#已采纳的实施安排) | §1、§4、§5，AC-02 至 AC-11，TASK-02 至 TASK-09，V-01 至 V-06 |
| DEC-11 旧版与宏文件 | Word 打开 `.doc`、`.docm`。Excel 打开 `.xls`、`.xlsm`。旧版和宏文件满足预览，宏保持禁用，原路径保存范围见 §4.3。 | 本会话用户已定。 | TASK-10，AC-12 |
| DEC-12 Project 交换 | Excel 表能编辑工期、起止和前置，自动重算和刷新甘特，导回保存日历及排程。MPP 用 Windows 已激活的 Microsoft Project 生成，范围为导出。 | 本会话用户已定 XLSX 往返和 MPP 仅导出。MPP 平台实现依据 §5.1。 | TASK-10，AC-13 |
| DEC-13 Visio 交换 | VSD/VSDX 导出可编辑 draw.io。打开 draw.io 在独立 Visio 工作区编辑，另存继续保留 draw.io 对象与样式。 | 本会话用户已定双向交换和编辑保真。后续扩展见 DEC-16。 | TASK-11，AC-14 |
| DEC-16 diagrams.net 对齐 | Visio 默认保存为 `.drawio`，显式选择才转换。复用 diagrams.net 完整离线编辑器，提交由 Core 处理。 | 格式和参照由用户确定。签名随包作为部署方案。 | TASK-14，AC-17 |
| DEC-14 主导航 | 截图红点位置加入独立 Tao Notepad，TaOffice 抽屉紧随其后。抽屉六个模块各自进入独立大视图。图像和视频归 Tools。「打开方式」进入相同工作区。 | 本会话用户已定布局和路由。 | TASK-12，AC-15 |
| DEC-15 Explorer 新建 | 从「新建」对话框选择格式，当前插件生成文件，Core 发布到当前目录并打开工作区。 | 本会话用户指定 File Explorer 入口。格式和对话框根据各插件的编辑能力及现有 Explorer 流程确定。 | TASK-13，AC-16 |
| DEC-17 Office 桌面体验 | 将按钮、工作区构图、文档展示及编辑过程对照 Microsoft 365，并用本机桌面 WPS 复测同一文档。功能区依据整组实测宽度安排可见命令。 | 本会话用户明确要求高保真对齐，并授权根据代码完善设计。测量方式与第一批走查顺序依据 §1.2。 | TASK-15，AC-18，V-01 至 V-04 |
| DEC-18 本机验证与批量复验 | 各功能先在本机完成单测、构建检查和 WPS 对照。Browser 和 Native 用例按当前仓库验证策略在 GitHub 批量执行，平台安排见 §8.1。 | 本会话用户确定分批验证和 WPS 参照。执行层级依据当前 AGENTS.md。 | §1.2、§8.1，V-01 至 V-04 |
| DEC-19 PPT 段落对齐 | 沿用原型「开始 → 段落」的三个按钮布局，命令按 Office 365 的键位作用于整段文字。原型演示中的形状移动对应独立的形状对齐功能。 | 实现决定，依据 Microsoft 的段落快捷键与本机 WPS 读回。 [PowerPoint 键盘](https://support.microsoft.com/en-us/accessibility/powerpoint/keyboard-shortcuts-to-create-powerpoint-presentations) | TASK-06/15，AC-05/18 |
| DEC-20 Excel 边框线条 | 选择颜色或线型后，使用四种原型预设之一提交边框。首批线型与 BetterOffice XLSX 0.6.1 可写入的四种笔划一致，固定色复用字体色板。画笔绘制、更多线型、主题色与自定义色属于后续高保真工作。 | 实现决定。用本机 WPS 的线条颜色与线条样式菜单核对入口、色样及线样。 | TASK-04/15，AC-03/18，V-01 至 V-04 |

### 7.1 回退与历史变更

- BetterOffice（Word/PPT/Excel）与 PdfCraft 的失败按输入和操作进入明确的兼容模式，并保留可恢复草稿：Word/PPT 回退自研手术式补丁，Excel 回退 calamine + IronCalc + 手术式保存，PDF 回退 pdf.js + @cantoo/pdf-lib。已保存文件按格式互操作回归验证，回退模块可以继续预览常规输出。模块新版草稿先经过 schema 兼容读，旧版无法读时由核心保留并提示恢复途径。
- 已安装模块优先走注册表 `rollback` 和 `active.json` 中允许的上一版本，当前有效期为七天。发行端重新签名并提高 `modules.json.sequence`，提交经复验的修复包或按发布规则调整受影响条目。已发布的目录水位保持单调。模块数据按原保留策略处理。 [安装回退](../src-tauri/src/plugin/installation.rs) · [序号校验](../src-tauri/src/plugin/verify/catalog.rs) · [发布增量](../scripts/verify-module-catalog-delta.mjs)
- 改动可能损失格式时，兼容编辑、显式转换与系统应用入口分别对应 §4.2 的语义。办公文件的常规保存按 §4.2 的格式保真和 V-04 的原应用读回验收。v2.1 的自动全量重存回退移出常规保存流程。
- v2.1 对 RAR、MPP、Visio 和 PDF 能力的边界以 §3、§5 和本节为准。依赖判断以锁定版本、许可证、实际入口和语料回执复核。原稿完整文字可由 Git 基线 `a8858804b` 取回。

## 8. 验收和证据

| ID | 操作与可观察结果 | 工作包及验证 |
| --- | --- | --- |
| AC-01 原路径和副本 | 对四个干净的本地样本（DOCX、XLSX、PPTX、PDF）分别执行 §1 首批的各项操作，再按 Ctrl/⌘+S。重开同一路径读到编辑值。XLSX 在 Excel/WPS 中正常打开，无修复提示。目标值与公式正确，样本中的其它数据、公式引用、格式、表和图表可继续使用，同环境下未编辑区域的布局与打印预览符合原件。经核对等价的 XML 重写可通过。DOCX/PPTX 同样接受可证明等价的 XML 重写，分别以 AC-04/05 的读回、打印或放映结果验收。PDF 普通表单和批注可增量或完整保存，永久涂黑和清理按 AC-06 验收。备份摘要等于保存前文件。继续编辑再点「另存副本」，取消后选区与状态正确，成功时得到新路径且原文件仍显示待保存。远程、归档、附件和签名样本保持适用的只读操作。 | TASK-02/03/04/05/06/07 · V-01/02/03/04 |
| AC-02 事务与恢复 | 两个窗口编辑同一文件，在一次保存后第二个提交返回冲突。冲突对话框只有「查看磁盘版本」与「另存副本」两个出口，强制覆盖不在首批、不得写入原路径。外部修改、版本切换、锁定、提交前失败和超限均保留草稿与当时的磁盘版本。替换后中断则在重启时依据实际摘要核对事务结果。指定备份的恢复流程、失败边界与入口范围见 AC-09。 | TASK-02/03 · V-01/02/03 |
| AC-03 Excel | 输入公式和类型明确的值，Shift 扩展选区，F2 后通过公式栏定位，跨范围粘贴，Enter 完成并移动，撤销/重做后选择与值一致。相对、绝对、混合引用及跨表结果在引擎、界面和原应用一致。对区域设货币与百分比格式、调列宽、冻结首行首列、按列筛选并升降序排序、查找替换、清空范围；保存后重开，格式、列宽、冻结位置、筛选条件与隐藏行、排序结果均可读，合计行与跨表引用仍指向正确单元格。另取有合计行、行样式、表外区域及跨表公式的真实结构化表，核对筛选条件对应的隐藏行、排序与撤销后的样式和公式。单格将 0.25 格式化为 25% 时，相邻单元格保留格式。按选区建柱形图，改源值后在 Excel 重开并核对类别、系列与数值，同时检查已有图表、条件格式与透视表。超边界、损坏或受保护区域拒绝整批改动。 | TASK-02/04 · V-01/02/03/04/05 |
| AC-04 Word | 在有同段多 run、页眉、表格、图片和文本框的样本中选区输入中文、拆分段落、设粗体、改现有表格单元格并按 Ctrl/⌘+Z 回退。双击文本框改字、Esc 回正文原选区；改纸张方向、行距与缩进后页面重排，撤销按一次操作回退。保存后 Word/WPS 读到最终正文、文本框文字和版面参数，原有批注文本及范围、修订、锚点、复杂对象及其载荷保留。用双节长文档，在同字体、纸张和打印设置的 Word 上对同一原件执行同一改动，核对节、段落次序、对象锚定、打印预览与实际分页。奇偶分节样本核对普通和复合 PAGE、NUMPAGES 域、节内页码与物理页数。 | TASK-02/05 · V-01/02/03/04/05 |
| AC-05 PowerPoint | 选择第二页，在画布定位文本框并提交中文。移动可编辑形状后撤销和重做，切页及缩放后命中位置正确。基于已知版式新增页、复制第二页、拖拽重排、删除一页，页序与缩略图一致；新增独立文本框、写演讲备注、套用已有母版版式、设切换与对象动画、在两个形状之间画连接器。PowerPoint/WPS 重开同一路径，读到文字、位置、页序、备注、切换与动画，模块从当前页放映并按次播放两个对象，Esc 返回原页。PowerPoint 放映按相同顺序播放。在有、无备注母版的样本中分别首建备注，重开后备注区显示对应页的新文字。含编号空洞的样本复制、删除和重排后，页与形状 ID 在各自作用域内合法唯一，版式、备注及连接器指向正确对象，页数、未改页、主题及嵌入对象可读。 | TASK-02/06 · V-01/02/03/04/05 |
| AC-06 PDF | 在同一份含表单、旋转裁剪页、唯一文字及敏感图像的加密 PDF 填字段、加批注、重排页并缩放。页面与字段跟随其页 ID，旧修订回包不会移回选区。标记并应用永久涂黑，完整重写后用独立工具检查文本、图像、对象流及旧修订。正确密码可读回其它页面、字段值及标注坐标，错误密码被拒，原权限继续生效。普通表单和批注另验增量或完整保存。写回前提示本机原件备份仍含涂黑前内容，用「恢复上一版本」读回原字段和原摘要。 | TASK-02/03/07 · V-02/03/04 |
| AC-07 归档 | ZIP 更新后已合法的 ZIP/7z/RAR/TAR 等仍可预览和提取，归档异常时留下可理解的错误与可恢复暂存。启用新功能后，用生产签名构建创建普通 ZIP/7z 及已启用的加密副本，用另一解压器提取并核对成员及字节摘要。APK/JAR 从文件路由只读打开并保留原包签名。取消、密码失败及目标碰撞均不会发布不完整文件。 | TASK-01/07 · V-01/02/03/06 |
| AC-08 其它模块 | Image 用带 EXIF 方向的 JPEG 与透明 PNG 核对旋转/裁剪后的尺寸、像素、透明度和颜色，区分原图与低分辨率预览。Project 在 Excel 改动工期、两端日期及前置并核对甘特条，导回后核对任务、排程、依赖和日历。Windows 在 Microsoft Project 重开由插件导出的 MPP。Visio 在原应用重开修改的 VSDX，核对形状 ID、母版、连接器与 EMF。Video 用原生播放器验证首帧、五秒定位与切走暂停，再独立完整解码主轨导出件。超转换上限的样本按设备直播放能力记录，MP4 编码按 §5 核实分发条件。 | TASK-07 · V-02/03/04/06 |
| AC-09 备份与恢复 | 两个窗口编辑同一文件，先提交者在替换前生成备份，备份摘要等于提交前磁盘摘要。用「恢复上一版本」选中该备份并确认，磁盘文件写回上一次保存内容，重开读到恢复后的值；写回备份原始字节，恢复后的整文件摘要与所选备份一致。恢复提交阶段强制退出后重启，界面按事务记录与实际摘要给出「已恢复」「未开始」或「结果不确定」，不确定时不自动写回。只读、签名与临时来源不出现该入口。 | TASK-02/03 · V-01/V-02/V-03 |
| AC-10 草稿恢复 | 两窗口编辑同一路径。A 另存修订 A1 期间输入 A2，B 写回 B1 后输入 B2。两份最新草稿确认后强退重启，磁盘读到 B1、副本读到 A1。按两条记录分别从旧基线导出 A2、从当前基线恢复 B2，清理任一条后另一条仍可读。另测原路径提交期间的新输入、迟到回执、截断与超限，关闭只接受当前完整修订。加密 PDF 测锁定、错密、取消和再次授权恢复，检查持久文件及日志只有受保护的草稿内容。 | TASK-02/03/07 · V-01/02/03 |
| AC-11 Office 第二批 | **Word** 用双节合同对一段添加批注并跟踪两处插入/删除，接受一处、拒绝另一处，再留一处待审。Word 重开读到最终正文、批注作者/范围和剩余修订。**Excel** 将销售明细区域建成表，创建按地区汇总金额的透视表，改源值并刷新，Excel 重开可见新汇总且能再次刷新。**PPT** 向现成汇报页插入本地图片、等比缩放、对齐现有形状并调整前后次序，PowerPoint 重开核对图片、位置、层级及实际放映。三组编辑都通过模块撤销、重做、保存和原应用继续编辑验证。 | TASK-09 · V-01/02/03/04/06 |
| AC-12 旧版与宏文件 | 从 Explorer 打开 .doc/.docm/.xls/.xlsm，核对正文、单元格及工作表。带真实 VBA 部件的样本只读预览，宏处于禁用状态，原件摘要相同。 | TASK-10 · V-01/02/03/04 |
| AC-13 Project 交换 | 导出含工作时间和假日例外的项目。在 Excel 修改任务工期、开始、结束及前置，核对受影响任务、动态甘特和其它任务。修改后导回核对任务 ID、排程、资源、依赖、基线与日历。对循环与不合法日期给出反馈。适用工作簿边界见 §5.1。Windows 用激活的 Microsoft Project 导出并重开 MPP，核对任务、前置和日历。 | TASK-10 · V-01/02/03/04 |
| AC-14 Visio 与 draw.io | 从两页 VSD/VSDX 导出，独立读回样式、连接器、分组并在 draw.io Desktop 编辑保存。再把含压缩页、富文本、连接线、嵌入图片和不同形状的 .drawio 从 Explorer 打开。移动并缩放形状、编辑标签和填充、撤销重做，切页后另存副本。重开核对页、几何、边、未涉及对象样式及源摘要。坏文件给出反馈，退出或取消保存按窗口焦点规则处理。 | TASK-11 · V-01/02/03/04 |
| AC-15 独立工作区 | 紧凑或带名称左轨按 §5.3 显示。键盘打开 TaOffice 抽屉，按 Escape 核对焦点，选择六项逐个进入独立视图。用 Explorer 的「打开方式」和最近文件打开 Notepad、Word、Excel、PPT、PDF、Visio、Project，核对每个标签只出现在所属视图。跨视图往返保持草稿、选区和激活页。Tools 上可访问图像与视频。用退出与关闭对话框核对未保存保护和原窗口。 | TASK-12 · V-01/02/03/06 |
| AC-16 Explorer 新建 | 从菜单用键盘选择格式和文件名。每种格式由插件生成可重开的文件，创建后进入对应独立工作区，返回 Explorer 可定位文件。验证原应用读回、重名保护、取消、停用恢复、路径归属、IME 和主题。 | TASK-13 · V-01/02/03/04/06 |
| AC-17 draw.io 编辑与格式 | 在经典编辑器用形状库、连线、格式面板、编组、图层和多页编辑真实样本。检查剪贴板、撤销重做、应用主题、键盘和 IME。原路径保存后独立重开并核对物理文件、后缀和旧版备份。另存默认为 `.drawio`，显式选择 VSDX 才产生新格式。取消、冲突和转换失败保留图纸。对比独立编辑器的页面、对象、拓扑与样式。 | TASK-14 · V-01/02/03/04/06 |
| AC-18 Office 桌面交互 | Word 在同段两种字号和字体间跨 run 选择，编辑、组合输入、撤销并重开原件核对格式。Excel 完成公式栏取消和提交，给数值与公式格的选区设置对齐、颜色及边框。用子菜单选颜色和线型时保留选区及保存状态，再应用、清除、撤销重做，并在重开后核对边线、颜色、公式和填充。PPT 在普通视图切换备注、调整缩放及切页，按最终绘制几何选中对象。给右对齐的段落应用圆点、编号和清除，核对焦点、撤销、重做以及编辑和放映的标记位置。保存重开后继续编辑列表。PDF 在多页间连续滚动、用 PageUp 和 PageDown 导航，核对页码、缩略图和像素。用方向键切到大纲，打开查找后保留大纲，从状态栏调整缩放后同一页重新绘制。手形在最大缩放下双向拖阅，切回选择文字后将两行选区交给注释功能区。再核对页面编辑及只读文件。窄窗中的查找和色板验证逐层 Escape 的焦点及宽窗还原。核对应用深浅主题和字号两端。 | TASK-15 · V-01/02/03/04/06 |

### 8.1 验证层与三端运行

| ID | 执行方式及验收信号 | 基线或状态 |
| --- | --- | --- |
| V-01 本地单元、契约、构建 | `pnpm check:refactor`，对应 `pnpm exec vitest run <受影响文件>`，`cargo fmt --manifest-path src-tauri/Cargo.toml -- --check`，从 `src-tauri/` 运行核心 viewer、workspace 原子写和各原生宿主的目标 `cargo test`。使用各模块生产 Vite 配置构建，查签名资源输入、旧核心可选字段和 no-op/脏状态/重试。 | 接续 `closeGuard.test.ts`、`workbookEdits.test.js`、`wordXml.test.js`、`presentationPackage.test.js`、`workspace/tests/atomic_writes.rs`。新实现待执行。 |
| V-02 浏览器 | 在 GitHub 批次中跑本次变更及受影响入口，覆盖编辑、导航、保存状态、只读、未安装、停用和失败回退。`ModuleDocumentPane` stub 用于核对界面交互，系统对话、权限与磁盘结果交给 V-03。 | `TC-TAOFFICE-019/021/039/051` 及 §6.1 各任务的规则映射用例。 |
| V-03 Native 与签名候选 | GitHub 使用匹配源码的 QA release 构建和签名模块验证受影响场景。批次包含受影响用例、`ui-contract` 和完整 `crash-regression`，核对 `assert_no_runtime_errors`。记录实际系统、WebView、架构、模块和构建身份。macOS x86_64 与 arm64 的构建和签名分别记录。 | 副本 `020/022/040`、重算 `035/036`、PDF `017/018/033/034`、旧格式 `049/050、053/054、059/060`。新场景对应 §6.1。 |
| V-04 格式互操作语料 | DOCX/XLSX/PPTX 各积累 20–50 份许可明确的真实样本作为建设目标。首批为每个承诺工作流、复杂保留对象、只读/拒绝、CJK/字体、已支持的旧格式及已知回归建立对应样本，记录覆盖项、编辑操作、输入/输出 SHA-256、原应用版本、修复提示、实际值与关键截图。缺少覆盖的场景补样本。先在原应用打开原件，再以同应用版本、字体和打印设置核对修改后的结果，按 AC-03/04/05 及第二批 AC-11 核对工作簿、文档和放映。哈希差异用于定位包内变化。PDF 永久涂黑和清理按 AC-06 独立复查。 | 前一批 reopen 记录可作基线。历史 WPS PPT 五份提取差异分别作模型读回与 PDF 导出对照。新的签名候选与新增场景待验证。 |
| V-05 性能与大小 | 固定基线与候选各自的 SHA，使用同一硬件、字体、样本和采样方式比较首次打开到可编辑、按键/滚动到首帧、公式结果完成、序列化到持久提交、连续开关标签后的内存。记录 p50/p95 和原始样本。Excel 含跨窗口的大稀疏表、8×16 区域和超过单次 RPC 的批量操作、跨表重算。Word/PPT 含多页、多图和混合 CJK 内容。按 §4.3 测近限及超限候选件，记录三个进程的峰值内存、从生成到落盘的时延、替换前取消后的清理、替换后的结果核对与重复请求的磁盘结果。800 ms 初始目标仅适用于 ≤10 MB 文档。四平台包的签名身份和字节数一同归档。 | 100,000,000 字节包门已存在，Office 增强性能的初始目标见下表。接入期间采样，候选发布前完成校准与复测。 [采样机制](../qa-ui-auto-tests/ci/file-open-responsiveness.md) |
| V-06 发布和核心边界 | 核心-only 无 Office 引擎和独立模块依赖进入，归档、文本 viewer、备份、模块生命周期按受影响路径验证。改动模块运行四目标生产包与签名资源校验。使用 `qa-modular-gates.yml` 及其子工作流收齐源 SHA 匹配的 G1–G11；保存签名身份、runner image、build identity、case digest、模块包摘要、选择、原始回执和报告。 | 核心变更和候选产品回执均待执行。 [GitHub QA](../.github/workflows/qa-ui-auto-platforms.yml) · [G1–G11](../.github/workflows/qa-modular-gates.yml) · [崩溃回归](../qa-ui-auto-tests/ci/crash-regressions.md) |

V-05 以下列数值作为性能采样的初始目标。

| 指标 | 初始目标 | 采样与说明 |
| --- | --- | --- |
| 首次打开到可编辑 p95 | 不高于同文档现有查看器首屏 + 200 ms | 同一硬件、字体与样本，现有查看器取当前比较基线 |
| 按键到首帧 p95 | ≤ 33 ms | 编辑态连续输入，含 IME 提交与滚动 |
| RPC 往返 p95 | ≤ 120 ms | Excel BetterOffice 会话调用（兼容回退时为 `workbook/apply`、`workbook/view`）与 PPT 隔离端消息 |
| 序列化到落盘提交 p95 | ≤ 800 ms（≤10 MB 文档） | 从点击保存到核心确认写入，含部件校验 |
| 连续开关标签 20 次后常驻内存增幅 | ≤ 15% | 同一文档，会话、Worker 与图片 URL 完全释放后 |

在同一硬件、字体和样本上测量基线及接入后的表现。候选发布前登记最终阈值与校准依据，按锁定值复测候选并保存 p50、p95 和原始数据。

开发时先在本机完成单元、静态、构建、契约和依赖边界检查，并用本机 WPS 桌面版对照操作与文件读回。通过后做检查点提交。本机按当前操作系统运行。GitHub Native 使用 `com.taomni.app.qa` 的独立数据、配置和缓存目录。X11 runner 使用 Xvfb 和独立 D-Bus 会话。缺少 SSH/SFTP 服务或测试账号时记录跳过的用例。

累计多个已通过本机检查的功能后，用 GitHub 的 `qa-ui-auto-platforms.yml` 统一执行 Browser 与 Native 用例。常规批次覆盖 Linux 和 Windows。集成和发布阶段补齐 macOS 桌面验证及 V-06 回执。工作流固定候选 `head`，使用 `scope=selected`、`modes=browser,native` 和 `native_release=true`。分片完成即下载结果，修复与本次变更有关的失败并复跑。保留选集、源提交、构建身份、用例摘要和原始回执，及时清理重复产出。

V-03 的保存与恢复按以下顺序验收。用指定签名版本启动隔离 profile，在文件管理器打开夹具并记录基线摘要。覆盖选区、中文输入、快捷键、菜单保存、同路径重开、原件备份、两窗冲突、外部修改、系统另存取消、提交阶段强制退出后的磁盘核对。用 AC-10 的两窗口时序验收重启后各自可恢复的修订。每个场景读回实际文件及 UI 可见值，关闭后核对 Worker/host 会话及暂存清理。失败或跳过在台账保留原因。Project 原应用读回需独立记录可用安装和 COM 状态。

### 8.2 UI-STANDARD 用例映射

| 控件和入口 | 规则 | 可观察结果 |
| --- | --- | --- |
| 功能区、工作表标签和工具栏 | UI-TAB-02、UI-BTN-03、UI-TIP-02、UI-FND-03a、UI-FND-13 | 键盘可到达、禁用原因可见、提示显示有效键位。浅色、深色、跟随系统与字号两端在当前和分离窗口均可用。 |
| Word、Excel、PPT、PDF 功能区页签 | UI-TAB-01、UI-TAB-02、UI-FND-03a、UI-FND-03c | 复用分区标签。选中项使用原型的下划线与强调色，失焦后仍可辨认。键盘焦点单独描边，颜色和字号跟随应用设置。 |
| Word、Excel、PPT 功能区溢出 | UI-PNL-04、UI-POP-01、UI-FOC-02、UI-BTN-07、UI-TIP-01 | 按实际宽度保留完整命令组。溢出面板中的按钮和字段可操作。对话框关闭后回到发起控件，Esc 依次收起工具提示和面板，焦点回到「更多」。TC-TAOFFICE-063 测量命令几何并检查焦点及宽度变化。 |
| Excel 单元格边框 | UI-BTN-08、UI-FOC-02、UI-KEY-02、UI-MNU-01/02/04 | TC-TAOFFICE-133/134 核对四种预设和范围共用边线。TC-TAOFFICE-151 核对线条颜色、线型、两级菜单的键盘与焦点、工具栏设定和应用状态、撤销重做及分裂按钮复用。TC-TAOFFICE-152 用签名模块保存并重开蓝色双线及原公式。 |
| Excel 公式引用 | UI-BTN-07、UI-FOC-02、UI-INP-06/07、UI-KEY-02/03/05、UI-LST-05、UI-TAB-02 | 点选和键盘选择引用时保留原公式的编辑焦点。TC-TAOFFICE-137/138 检查切表引用、F4、取消和提交。TC-TAOFFICE-143/144 检查跨网格的键盘扩选、返回原单元格及写回重开。 |
| Word 纸张、Excel 网格/公式栏、PPT 缩略图与画布 | UI-INP-06、UI-FOC-02、UI-LST-05、UI-KEY-05/07、UI-PAT-15 | 纯键盘编辑可完成。IME 组词期间保持选区及未提交文本，退出后焦点返回。缩略图位置和选择区有视觉及可访问反馈，命令一次生效。 |
| Word 正文查找和替换 | UI-INP-01/03/06、UI-FOC-02、UI-KEY-01/02/03、UI-PAT-05/15 | 「开始」功能区及 Ctrl/⌘+F 打开当前文档的查找栏。输入停顿后高亮正文与表格的匹配，显示计数，方向键和 Enter 定位。Esc 清空查找，再关闭并回到来源。编辑态可替换当前匹配或整批替换可编辑文本，整批作为一次撤销。 |
| Word 字体和段落样式 | UI-BTN-03、UI-INP-06、UI-FOC-02、UI-KEY-01/02/06、UI-TIP-02、UI-PAT-15 | 「开始」中的字体按钮按正文选区应用字符格式，按钮反馈混合状态。样式选择器将内置段落样式应用于该段。Ctrl/⌘+B、I、U 在正文选区内调用同一命令。每次操作保留选区并形成一个撤销单位。 |
| Word 分页和页数 | UI-INP-06、UI-FOC-02、UI-ZOOM-02、UI-PAT-15 | Word 插件使用签名的本地字体和 BetterOffice 页映射更新编辑页。页映射与原始段落或表格对应，组词结束后应用当前修订结果并保留选区，底部显示页数。 |
| Word 连续节和页面方向 | UI-LST-05、UI-FOC-02、UI-PAT-15 | 同纸型连续节共页，第二节改为横向时保留第一节纸张。TC-TAOFFICE-118/119 核对实际纸张尺寸、撤销、当前节及保存重开。 |
| Word 奇偶页分节 | UI-FOC-02、UI-KEY-02、UI-PAT-15、UI-ZOOM-02 | TC-TAOFFICE-139/140 核对六个实际页面、补页尺寸、空白内容、节内页码、物理页总数、键盘缩放、撤销和保存重开。以同一份 DOCX 的 WPS PDF 导出页序、纸型和字段结果为参照。 |
| Word 阅读分页与查找 | UI-FOC-02、UI-PAT-15、UI-ZOOM-02 | TC-TAOFFICE-149/150 核对段落续页、连续节、手动分页、七张实际纸页、页眉页脚、缩放、查找返回焦点和源文件摘要。 |
| Project 工作簿交换 | UI-BTN-04、UI-DLG-04/07/16、UI-FOC-02、UI-PAT-07/15 | 导出确认范围并选择目标，导入验证工作簿后显示任务数。取消和完成返回触发按钮。原生同窗口选择及写入由 TC-TAOFFICE-030 覆盖，浏览器流程由 TC-TAOFFICE-029 覆盖。 |
| 原路径提交、另存、冲突及关闭 | UI-DLG-12、UI-FBK-03/04、UI-DST-05、UI-FOC-02 | 状态和可执行动作可见，系统对话属于发起窗口，取消后不会丢弃草稿或改变当前文件，恢复时结果可读回。 |
| 导航栏缩放、面板和内容 | UI-ZOOM-02/03、UI-FND-04、UI-PNL-02 | 字号不改变文档原有样式。缩放时保留内容锚点、焦点和未保存输入。若新增可调整分隔条，键盘调整、默认尺寸和恢复均进入用例。 |
| PDF 导航栏与状态栏 | UI-TAB-01/02、UI-INP-01/05/06、UI-FOC-02/03、UI-PAT-15 | 左右键切换缩略图和大纲，查找和导航关闭各自返回触发控件。滑块键盘和指针操作显示同一百分比，有界缩放保留当前页。TC-TAOFFICE-007/008 核对目的页、查找焦点、滑块和实际绘制比例。 |
| APK 与 JAR 归档预览 | UI-FBK-03、UI-PAT-15 | 通过现有 ZIP 查看器键盘浏览、提取和只读预览条目。提取成功显示目标，源包摘要及签名文件保持一致。 |
| ZIP 和 7z 新建与副本 | UI-SEL-01、UI-DLG-03/04/06、UI-FOC-02、UI-FBK-03、UI-PAT-15 | 新建归档选择格式和文件，归档工作区通过另存副本增删成员。目标已存在时保留原件及目标。进度、取消、重试和清理从发起的 Explorer 目录或归档视图重新打开。 |
| PPT 字体与文字颜色 | UI-SEL-01、UI-INP-01、UI-BTN-03/08、UI-TIP-02、UI-FOC-02、UI-MNU-02 | TC-TAOFFICE-141/142 核对字体选择、文稿主题色、主按钮复用颜色、Esc 回焦、选区与其它 run 保留、撤销和原路径重开。 |
| PPT 项目符号与编号 | UI-BTN-03/07、UI-TIP-02、UI-FOC-02、UI-KEY-02/06、UI-PAT-15 | TC-TAOFFICE-141/142 核对按钮尺寸和选态、禁用说明、同段选区回焦、撤销与重做、右对齐标记几何、预览像素及原路径重开。 |
| PPT 设计/切换/动画页签与母版视图 | UI-TAB-02、UI-BTN-03、UI-FOC-02 | 左右键在页签间移动并激活，Tab 只进入当前页签；切入、退出母版视图后焦点回到进入前的页面对象或触发按钮；禁用项的原因可由键盘发现。 |
| Word 页面设置下拉、Excel 冻结/筛选/排序 | UI-TIP-02、UI-BTN-03、UI-LST-05 | 纯图标按钮有名称与快捷键提示，只读或不可用原因可见。筛选项与排序列的悬停、选中、聚焦和禁用状态可分辨且不只靠颜色。 |
| 文本框、形状与连接器选中及拖拽 handle | UI-LST-05、UI-FOC-02、UI-PAT-15 | 选中态与焦点态分离，拖拽目标可辨。删除对象后焦点移到相邻对象，选中、移动、缩放和删除可用纯键盘完成。 |
| PPT 备注编辑与页结构命令 | UI-INP-06、UI-FOC-02、UI-DST-05 | 组词期间不提交备注，切页前提交当前备注。新增页后焦点到新页、删除后到相邻页。关闭时的未保存提示说明后果并提供保留草稿。 |
| PPT 幻灯片浏览和备注页 | UI-TAB-01/02、UI-LST-03/05、UI-KEY-06、UI-DND-01/05、UI-INP-06、UI-FOC-02、UI-PAT-15 | 状态栏和视图功能区同步选中状态。浏览模式可键盘选页和重排，回普通视图聚焦当前页缩略图。备注页切换时保留各页备注，组词完成后应用到所属页。TC-TAOFFICE-039/078 核对缩略图、顺序、焦点、撤销和保存重开。 |
| 「恢复上一版本」对话框 | UI-DLG-12、UI-BTN-03、UI-FBK-03/04、UI-FOC-02、UI-DST-05 | 文件名、当前版本与备份时间、将恢复的版本和预计影响可读；恢复在只读、冲突、超限时禁用并显示原因；恢复中的阶段与取消可见；取消后当前文件与草稿均不变，焦点返回触发按钮，全流程可用键盘完成。 |
| 草稿恢复提示 | UI-DLG-12、UI-FBK-03/04、UI-FOC-02、UI-DST-05 | 摘要匹配、摘要不匹配与版本不兼容三种条件各自显示原因；恢复、只读查看、另存副本、丢弃的后果明确；恢复失败显示原因、草稿保留提示与重试入口，错误详情可复制。 |

改动用例为每条规则填写 `ui_standard`、requirement、step 与可观察断言，更新 `qa-ui-auto-tests/feature-list.md` 及对应 testid 条目。优先沿用现有 `taoffice-excel-edit-cell`、`taoffice-excel-save-copy`、`file-viewer`，计划为当前原路径按钮和冲突入口补 `taoffice-document-save`、`taoffice-document-save-conflict`。用户文档表面使用现有内容样式作用域。若实现产生新例外，在规范 §9 登记表面、范围和验证。 [验收规范](ui-standard/ENFORCEMENT.md)

PPT 新建、复制与删除页对应 UI-BTN-03、UI-TIP-02、UI-LST-05、UI-FOC-02 和 UI-PAT-15。版式选择器在发起窗口内显示演示文稿登记的版式，Escape 回到触发按钮。页操作由缩略图焦点或功能区按钮发起，完成后选择新页或删除位置前的页。操作完成前用户改变焦点时保留其焦点。复制页保留源页的正文、备注与图表关系，备注使用独立部件。

PPT 画布中受支持的普通文本框按原文件坐标命中，双击或 Enter 编辑，Escape 返回文本框。功能区「插入」创建有独立 ID 的文本框。UI-LST-05、UI-FOC-02、UI-INP-06 和 UI-PAT-15 用例核对命中、组合输入、撤销与重开读回。

PPT 画布中的普通形状可拖动位置或拖动右下角手柄缩放。形状焦点下用 Alt／Option 和方向键移动，Tab 进入缩放手柄后用方向键调节，Shift 增加步幅，Escape 回到形状。一次手势写入一个可撤销操作，保存修改目标页的 DrawingML 位置及范围。旋转、翻转及连接器已附着的形状保留原位置。TC-TAOFFICE-077/078 映射 UI-DND-01、UI-DND-05、UI-LST-05、UI-FOC-02、UI-TIP-02、UI-PAT-15 和 UI-FBK-03。

PPT「切换」功能区可为当前页选择无、淡入淡出或推入，并从同一画布预览。保存只编辑所属 slide 的切换效果，保留点击或定时换页设置。预览尊重系统减少动效设置。用例映射 UI-TAB-02、UI-SEL-01、UI-BTN-03、UI-FOC-02、UI-FND-11、UI-PAT-15 和 UI-FBK-03。

PPT「设计」和「视图」均可进入幻灯片母版工作区。版式列表来自演示文稿已登记的母版和版式关系。应用后返回同一张幻灯片并恢复触发器焦点。兼容的占位符按类型和索引重新绑定，原有版式部件、其他关系及幻灯片内容可继续使用。TC-TAOFFICE-081/082 映射 UI-TAB-02、UI-SEL-01、UI-BTN-03、UI-FOC-02、UI-PAT-15 和 UI-FBK-03。

PPT「插入 → 插图」的连接器依次选择同页的两个支持连接点的形状。方向键移动焦点，Enter 或 Space 选择，Esc 取消。起点呈现选中样式。完成一次连接只生成一条撤销记录。写回的连接器保存两个形状 ID 及连接点索引。TC-TAOFFICE-085/086 映射 UI-BTN-03、UI-FOC-02、UI-KEY-06、UI-LST-05、UI-PAT-15 和 UI-FBK-03。

同一组中的「插入矩形」使用 BetterOffice 工作线程创建带独立 ID 的矩形。保存前对照原始包，校验只有当前页新增形状。新形状可选中、移动、缩放和连接，完成后焦点落在新对象。TC-TAOFFICE-085/086 核对浏览器画布及签名模块写回后的对象。

PPT「动画」的侧栏按当前页绘图 ID 保存出现、淡入、飞入或缩放效果，列表顺序对应放映中的逐次触发。已有高级触发器和段落序列进入兼容查看。放映可用功能区按钮或焦点位于演示文稿时的 F5／Shift+F5 启动，方向键逐步切换，Esc 关闭并返回发起控件与原页。放映副本按步骤隐藏未触发对象，原 PPTX 仅写入当前页的 `p:timing`。TC-TAOFFICE-087/088 读取放映像素并核对原路径往返，放映对话框另有焦点循环用例。适用 UI-BTN-03、UI-CHK-01、UI-KEY-06、UI-FOC-02、UI-PAT-15、UI-PNL-01 和 UI-DLG-04/07。

PPT「开始」中的恢复命令使用核心窗口的草稿与备份对话框。与 Word 共用版本化草稿租约，落盘内容为压缩且可独立重开的 PPTX 检查点，包含当前文件的结构、文字和备注。TC-TAOFFICE-083/084 核对已保存原件、恢复焦点、未保存状态及原路径写回，映射 UI-FBK-03、UI-DLG-04/06 和 UI-FOC-02。

Excel 主工作簿会话使用版本化 XLSX 检查点。确认关闭时等待当前修订完成并校验落盘回执。恢复后单元格与公式值直接从检查点读取，保存前保持未保存状态。TC-TAOFFICE-089/090 核对原件摘要、恢复焦点、公式值、重启、保存和备份恢复，映射 UI-FBK-03、UI-DLG-04/06、UI-FOC-02 和 UI-PAT-15。

Excel「插入」功能区从带表头的类别和数值选区创建柱形图。图表随源单元格刷新，插入参与撤销、重做和草稿。保存时生成带区域引用及当前缓存的图表部件并复用工作表已有绘图部件。TC-TAOFFICE-093/094 核对键盘选区、功能区、图表读数及重新打开，映射 UI-BTN-03、UI-TAB-02 和 UI-PAT-15。

PPT「插入」中的「图像」组选择本地 PNG 或 JPEG。新增图片绑定发起页及修订，保留位图部件和已有幻灯片关系。画布按图像比例缩放并参与撤销、重做和写回。TC-TAOFFICE-095/096 核对键盘焦点、系统选择器、等比缩放和保存后重开，映射 UI-BTN-03、UI-TIP-02、UI-FOC-02 和 UI-PAT-15。

选中图片后，「图片格式」可选择当前页的参照形状和对齐边缘，并可在相邻对象间上移或下移一层。对齐和叠放顺序各是一条可撤销操作。TC-TAOFFICE-095/096 覆盖对齐焦点、页内边界、实际层级和重开。对齐对话框按 UI-DLG-04/06/07、UI-SEL-01、UI-FOC-02 和 UI-PAT-15 验证。

PDF 原生草稿由 PdfCraft 生成当前修订的 PDF 检查点。核心使用该 profile 的 Vault 密钥保护加密文档的检查点，普通 PDF 可直接保留草稿。暂存文件与最终文件使用同一份已认证密文，认证范围包含文档身份及版本头。备份加密草稿时一并保存 Vault 数据库。恢复加密 PDF 时先解锁 Vault，再输入文档密码。TC-TAOFFICE-091/092 覆盖恢复入口、Vault 锁定提示、取消和重试密码以及签名插件原路径写回。适用 UI-FBK-03、UI-DLG-04/06、UI-FOC-02 和 UI-PAT-15。

Excel 普通区域自动筛选从「数据」功能区启用。列标题上的筛选按钮在同一窗口锚定值列表，Space 切换复选框，Escape 关闭并返回触发器。筛选按原始行号隐藏整行，保存时写入工作表筛选条件和隐藏行。用例映射 UI-TAB-02、UI-BTN-03、UI-TIP-02、UI-CHK-01、UI-FOC-02、UI-LST-05、UI-PAT-15、UI-POP-01/03 和 UI-FBK-03。

已有关联表的标题行沿用同一筛选控件。保存工作表行可见性及关联表的 `autoFilter` 条件，保留表头、合计和关系。现有筛选涉及重叠的行范围时保留原条件，并在按钮提示中说明只读状态。TC-TAOFFICE-072/073 核对表内焦点、整行隐藏、保存和重开。

Excel「数据」中的排序面板按选区或现有表提供列和方向。保存记录 `sortState`，移动目标范围的单元格与样式，重映射当前工作表及跨表直接引用，并重算值。风险边界包括不能重映射的非连续引用、合并单元格、整行样式和数组公式。排序可撤销或重做，历史保留受工作簿会话内存限制。TC-TAOFFICE-097/098 映射 UI-TAB-02、UI-BTN-03、UI-SEL-01、UI-POP-01/03、UI-FOC-02 和 UI-PAT-15。

PDF 页面管理按当前页和已重排的顺序显示拆分范围。提取和拆分从发起时的修订生成独立副本，系统另存取消时保留当前页和草稿。副本保存后，移出的页面可以在提交原文档前合并回来。签名宿主按稳定页 ID 提取，并完整重写提交后的剩余页面。加密源文档保留现有保护，提取对话框提前说明获授权的独立副本无需密码。TC-TAOFFICE-099/100 核对页数、范围、焦点、原件摘要以及副本表单的实际读回，映射 UI-BTN-03/04、UI-DLG-06、UI-FOC-02 和 UI-PAT-15。拆分对话框另验 UI-DLG-03/04/07。

PDF 功能区按原型排列「开始、页面、注释、表单、保护」。方向键和 Home／End 切换标签，折叠后保留活动标签和文档阅读区。页码、缩放及加密状态置于底栏。不可编辑的页面和表单保留对应入口，让用户查看权限原因。TC-TAOFFICE-033/034、079/080 核对键盘焦点、分组、折叠和签名模块写回，映射 UI-BTN-03、UI-TAB-02、UI-FOC-02 和 UI-PAT-15。

TC-TAOFFICE-145/146 覆盖 PDF 文字选择、色板键盘导航和焦点恢复、选区命令的可用状态、撤销、原路径保存与重开，映射 UI-BTN-03、UI-MNU-02、UI-FOC-02 和 UI-KEY-02/06。TC-TAOFFICE-147/148 核对 400% 下的双向拖阅、焦点、翻页和适应宽度，切回选择文字后在注释页签为两行添加下划线，并检查原件摘要，映射 UI-BTN-03、UI-FOC-03、UI-PAT-15 和 UI-ZOOM-02。V-04 使用独立读回核对批注类型、颜色及每行四边形。

PDF 使用原有密码解锁后按权限提供表单、批注或页面操作。状态栏显示加密会话状态。Ctrl/⌘+S 经签名宿主产生快照，验收时重开并核对同一密码、权限和编辑内容。用例映射 UI-BTN-03、UI-FOC-02、UI-FND-04 和 UI-FBK-03。

PDF「保护」使用窗口内确认提示。键盘在页面上依次标记矩形的两个角，保存时签名宿主移除矩形覆盖的内容，执行完整重写。清理移除指定的隐藏内容、元数据、链接、脚本及附件，保留可用表单和未命中的批注。确认提示说明原件备份仍含操作前内容。TC-TAOFFICE-079/080 映射 UI-BTN-03、UI-DLG-04、UI-DLG-06、UI-DST-05、UI-FOC-02、UI-FBK-03 和 UI-PAT-15。

Word 的页内文本框对应 UI-INP-06、UI-LST-05、UI-FOC-02 和 UI-PAT-15。编辑路径在已识别的正文或当前页所用的页眉锚点显示文本框，双击或 Enter 编辑，Escape 恢复先前的正文选区。同一对象的现代绘图与旧格式回退文本一致时同时更新两处文字，保留几何、run 属性和关系。

Word 正文中的 Enter 从选区拆分段落，段首 Backspace 合并相邻的普通正文段落，两项命令均进入同一撤销历史。拆分保留两侧混合字符格式，合并后焦点回到接合处。节边界、批注锚点及表格保留原有结构。TC-TAOFFICE-101/102 核对 IME、焦点、撤销，以及原路径重开后的独立段落与未改表格，映射 UI-KEY-06、UI-INP-06、UI-FOC-02、UI-FBK-03 和 UI-PAT-15。

Word 第二批的「审阅」功能区可对单段文字选区添加批注。窗口内对话框引用所选文字，显示作者并在取消时归还焦点。批注列表可回到锚点选区。记录修订支持在普通正文插入文字、删除选区或替换选区。替换产生可独立审阅的插入和删除。带待审修订的正文显示当前文字，可从侧栏接受或拒绝对应条目。添加、接受、拒绝、撤销、重做和保存使用同一文档草稿。TC-TAOFFICE-103/104 核对 UI-BTN-03、UI-DLG-04/06、UI-FOC-02 和 UI-PAT-15，以及签名插件原件重开的批注、作者和待审修订。

Excel 第二批的「插入」功能区从选区建表，并从结构化表选择用于分组的列、金额列和透视结果位置。结果范围可在「数据」中刷新。TC-TAOFFICE-105/106 对应 UI-BTN-03、UI-DLG-04/06、UI-FOC-02、UI-SEL-01 和 UI-PAT-15，核对地址、错误、焦点、撤销、重做、缓存部件及原件重开后再次刷新。

TC-TAOFFICE-107/108/109/110 对应 UI-FBK-02、UI-FND-13 和 UI-PAT-15。用带 `vbaProject.bin` 的 DOCM 和 XLSM 样本从文件管理器打开，核对只读提示、正文或单元格、键盘缩放或切换工作表和原件摘要。DOC 和 XLS 继续由 TC-TAOFFICE-049/050/053/054 验证。

### 8.3 发布边界

核心-only zip 修复走核心安装包和 `latest.json`，带入最后验证的模块目录。仅模块变化发布各平台 `.taomni-plugin`、`.minisig`、`SHA256SUMS`、签名目录与原 `legacyUpgrade` 名册。首批原路径保存同时涉及核心与模块，使用同源候选包验证，依据各自签名门发布两个清单。发布后仍应兼容旧核心上的副本模式。稳定提升单独核对 `TC-TAOFFICE-005`、各模块签名包用例和目录规则。 [发布规则](../AGENTS.md) · [模块发布](../.github/workflows/release-modules.yml)

四份产品原型用于实施对齐。以当前提交的用例结果、原应用读回和包部件校验记录验收状态。§6.1 给出全部任务的实现及证据入口。

### 8.4 Visio 编辑与文件交换回执

Linux 验证产品提交 `68dfb2f6be64b090b3fc4ce2eed61405b3ea9868`。Visio 0.4.0 QA 包使用本机隔离签名身份，包 SHA-256 为 `41f3498e69738c7e03ba2c191629dba9279416f539014eef52b432e46eae372d`。Native 使用 `com.taomni.app.qa` release 构建，二进制 SHA-256 为 `334427511651a08eb8630593a8195890a5a30a912a297009346a55625aa5cace`。执行期间使用独立 Xvfb、D-Bus 和应用数据目录。 [签名资源范围](../src-tauri/plugins/taoffice-visio/editor/README.md)

| 验证 | 实测结果 | 收据 |
| --- | --- | --- |
| TC-TAOFFICE-122、格式对话框 Browser | 修改标签、切页、撤销重做及主题切换通过。默认 `.drawio` 副本保留两页、连接器和对象属性。明确选择 VSDX 生成可编辑的副本。 | `receipt-run-20261201-180747-095290749` |
| TC-TAOFFICE-123 Native | 从签名编辑器插入矩形后，分别验证取消、原路径保存、`.drawio` 副本和显式 VSDX。写出两页和两个连接端点，TaOffice Visio 重新打开了转换后的文件。 | `receipt-run-20261201-184100-266526205` |
| TC-TAOFFICE-042/058/121、格式对话框 Native | VSD/VSDX 查看、形状修改、导出及另存焦点通过。VSD 和 VSDX 导出的 `.drawio` 经独立解析检查。 | `receipt-run-20261201-184333-821764221` |
| TC-TAOFFICE-127/129 Native | 更换正确的 Image WASM 后，签名 Image 的 JPEG 编辑和 Explorer 新建通过。 | `receipt-run-20261201-190007-624830774` |

Linux Browser 的 TaOffice、归档、`ui-contract` 和 `crash-regression` 选集执行 142 项，140 项通过，TC-FILE-OPEN-008 缺少 SSH 夹具而跳过，TC-TAOFFICE-010 首轮失败后单跑通过。对应收据为 `receipt-run-20261201-181051-442537936` 和 `receipt-run-20261201-181941-801545808`。

Linux Native 的 Visio、`ui-contract` 和 `crash-regression` 选集执行 123 项，121 项通过，含全部 Visio 用例。TC-FILE-OPEN-008 缺少 SSH 夹具而跳过，TC-MOBILE-013 首轮缺少 Playwright 可执行文件缓存路径，补齐后单跑通过。对应收据为 `receipt-run-20261201-190754-985067748` 和 `receipt-run-20261201-202349-897949970`。

独立 draw.io Desktop 重开 `.drawio` 副本时显示两张图页，第二页保留组内的便笺样式。VSDX 经 OPC 校验后在 TaOffice Visio 和 LibreOffice Draw 重开，后者读回两页和图形标签。Microsoft Visio 真机读回待执行。

测试提交 `815281af90e26d3f53796055d18d6a7a5076b31e` 修订签名资产样本并加入篡改检查。`8a0f76fd2441063c2d57c47fc085c7c927c2d54f` 将固定 macOS 证书参数传给 Calculator 签名任务，恢复原生崩溃回归选集依赖的签名包。Visio 相关 Vitest 64 项、Rust 查看器和备份契约 24 项、CI 签名规划契约 128 项通过。TypeScript、源码边界检查和用例目录门禁通过。 [首次规划失败](https://github.com/engcapa/taomni/actions/runs/46631804059) · [Browser 与签名验证](https://github.com/engcapa/taomni/actions/runs/46633113943) · [Native 复跑](https://github.com/engcapa/taomni/actions/runs/46638859068)

Windows 和 macOS 的主 Browser 分片各通过 117 项。平台使用 Windows 2025 x64 和 macOS 15 ARM64。选集摘要为 `cf65a219711ad87f359da912a3498d8e3c6a0236ccb634640519308a87761b95`。另两个分片在 TC-FILE-OPEN-008 第 15 步报错，Notepad 文件内容已经符合预期，失败发生在固定聊天抽屉的关闭断言。该路径由聊天抽屉与 Notepad 路由处理。四份原始分片均在运行期间下载并核对回执和用例摘要。 [Browser 选集](https://github.com/engcapa/taomni/actions/runs/46633113943/artifacts/15480996169)

首次执行到 Native 用例时，两端的 TC-TAOFFICE-123 都在第 23 步遇到同一问题。紧凑桌面折叠了形状库，用例仍点击展开时的位置。1024 像素宽的 Xvfb 会话复现了失败。相同宽度的 Browser 诊断验证了「View → Shapes」可以展开形状库。测试提交 `d34f2126b` 改为先通过原生指针让画布取得焦点，再发送 diagrams.net 的 `D` 快捷键插入矩形。Linux 的 1024×768 和 1920×1080 会话均通过落盘和重开断言，收据为 `receipt-run-20261201-205935-734763054` 和 `receipt-run-20261201-210039-921901254`。 [两端 Native 初次执行](https://github.com/engcapa/taomni/actions/runs/46638859068) · [画布快捷键复跑](https://github.com/engcapa/taomni/actions/runs/46652292090)

画布快捷键复跑的联合矩阵中，GitHub 取消了 macOS Video 和 Word 的模块构建，两个平台的 Native 执行入口均被跳过。分平台调度时，macOS 首轮规划因 Windows/Linux 专用的 TC-UIC-028-about-keyboard 失败。`abdd15d92` 将标签选集中的跨平台声明记为不适用，明确指定用例的校验仍然严格。核对分平台选集，Windows 为 123 项，macOS 为 122 项。每项摘要及产品源码摘要与联合矩阵一致。 [Windows 复跑](https://github.com/engcapa/taomni/actions/runs/46655938236) · [macOS 规划失败](https://github.com/engcapa/taomni/actions/runs/46655974171) · [macOS 复跑](https://github.com/engcapa/taomni/actions/runs/46658400155)

TC-TAOFFICE-123 在 Windows 2025 x64 和 macOS 15 ARM64 的签名包复跑中均通过。用例 SHA-256 为 `ce2b39e57b8c7059367609c58e36ace30fd2a878990b593494fe1e891e59be25`。原始分片内含 `build-identity.json`、用例输出、`runner_receipt.json` 和 `summary.json`。

| 平台 | 选集 SHA-256 | 原生 QA release SHA-256 | 用例回执和模块包 SHA-256 |
| --- | --- | --- | --- |
| Windows x64 | `ad82d83ab9095d0b2a86909d0686c96c14f9c7efa297c4bc2196493489b603cd` | `e088b4bf278c8feee4a0402fd8c9a75a859f22b318c7b49071cc7899096c3c83` | `receipt-run-20261201-134042-300409200`，`d491bd321335915618fdb24deeae415c73618bbebab4511b27635440b5ca07dd`。 [用例分片](https://github.com/engcapa/taomni/actions/runs/46655938236/artifacts/15494077560) |
| macOS ARM64 | `1283d297107456adb0df3dc1898a683e3c125da2d99379be81726b3c38a16610` | `c02d17b58cfa532732b420aca999e4d3ed35ca8c67a61074969e3b9f58b926a7` | `receipt-run-20261201-135306-719625000`，`797bbbba0849da074e633a82786c30dc2d6f6565921735f3169e412739b96824`。 [用例分片](https://github.com/engcapa/taomni/actions/runs/46658400155/artifacts/15494883277) |

Windows Native 的 4 个分片收齐，118 项通过，5 项失败。失败项涉及固定聊天抽屉、Word 查找替换与段落样式、Excel 查找及恢复焦点。macOS 本轮收齐第 2、3 分片，GitHub 取消了仍在排队的第 1、4 分片。将已完成分片与较早用同一 QA release 构建运行的第 1、4 分片逐项核对，122 项的用例摘要全部与本轮选集一致。对应结果为 113 项通过、9 项失败，Visio 用例全部通过。各分片的原始状态保留在各自回执中。macOS 两分片复跑的 Video、Calculator 和 Image 构建被 GitHub 取消，该次运行没有用例回执。 [Windows 汇总](https://github.com/engcapa/taomni/actions/runs/46655938236/artifacts/15495665605) · [macOS 较早全选集汇总](https://github.com/engcapa/taomni/actions/runs/46638859068) · [macOS 修正用例汇总](https://github.com/engcapa/taomni/actions/runs/46658400155/artifacts/15496376442) · [macOS 两分片复跑汇总](https://github.com/engcapa/taomni/actions/runs/46663932947/artifacts/15500370085)

本机回执、用例摘要和可编辑样本保存在 `qa-ui-auto-report/taoffice-visio/linux-68dfb2f6b/`。

### 8.5 真实文件编辑与读回（2026-12-02）

Word 0.6.12、PPT 0.3.24 从 Explorer 打开可写 DOCX/PPTX 后可直接在纸面或普通画布输入。TC-153 至 TC-156 核对图片实际像素、焦点、撤销重做、保存和重开。Word 样本覆盖行内、页眉页脚、WMF/EMF、浮动 GIF 和含内容控件的表格。PPT 样本覆盖带转义字符的图片关系及嵌套旋转、裁剪的图片组。Excel 0.4.20 的 TC-157 在微软销售模板的 Output 工作表修改 C5，保留合并标题和原有销售表。夹具、版本和许可见 [TaOffice 语料目录](../qa-ui-auto-tests/fixtures/taoffice/README.md)。

V-04 当前记录如下。

| 实测范围 | 结果 |
|---|---|
| Apache POI 真实文件，Linux Browser 的 Explorer 打开入口 | 首轮 30 份 DOCX 中 29 份打开，30 份 PPTX 均生成画面。深层嵌套样本 deep-table-cell.docx 达到解析深度上限。此项只统计打开。 |
| 独立格式读回 | 首轮通过包编辑器修改并保存的 42 个样本全部在 LibreOffice 文档模型中读回新增内容。|
| WPS Office 12.1.2.29183 | WPS 重开经 TaOffice 界面修改保存的 4 份 DOCX 与 3 份 PPTX，四份 Word 文件在 WPS 再输入、保存后读回两次编辑。销售模板、项目成本表和 Bug66263-table.docx 均从原件取得 WPS 参照。 |
| 微软公开样本回归 | project-costs.docx 使用 7920 twip 表宽和 1260、2880、1260、1260、1260 twip 五列，WPS 显示红色边框和粉色交替填充。该项的包读回核对列宽比例、合并合计格及改过的单元格。SalesTemplate.xlsx 的 Rust 宿主读回 C5，并逐字节比较两个销售表定义和未修改的模板工作表。 |

Microsoft 365 原应用、复杂环绕及跨页表格、跨段选择、系统输入法、四平台签名和 V-05/V-06 仍按 §8.1 单独验收。历史回执与本次候选的托管结果分别记录。


### 8.6 隐藏幻灯片增量（2026-12-03）

WPS Linux 采集确认「幻灯片放映 → 隐藏幻灯片」和缩略图右键是同一状态入口。TaOffice PPT 0.3.27 以 slide path 保存状态，功能区按钮和缩略图菜单共享事务，缩略图和排序视图显示 Hidden，放映从头或当前页都跳过隐藏页。保存时只修改目标 slide XML 的 `show` 属性，取消隐藏会移除该属性。

验收入口为 Browser `TC-TAOFFICE-155` 和 Native `TC-TAOFFICE-159`。前者检查右键、功能区、放映跳过、保存状态，后者在原始 PPTX 上用独立解析器读取 `ppt/slides/slide1.xml` 的 `show=0` 并重开确认。单元测试覆盖隐藏、取消隐藏及原始 DrawingML 保持。模块生产构建需使用隔离的离线 PPT WASM 物料，之后再提交匹配签名包和 Linux 回执。

Excel 在行列标题菜单和网格复制快捷键上读取所选行列的工作簿数据。粘贴时按对应行号或列号对齐，空白覆盖目标中的旧值，复制平移相对公式，同表剪切将引用一起移动并支持一次撤销。TC-TAOFFICE-170 对照 WPS 的 quarterly.xlsx，覆盖屏外内容、依赖公式、保存和重开，映射 UI-POP-01、UI-KEY-04。

WPS 实测把 M 列剪切到 O 列时，指向空白 M99 的公式也随之变为 LEN(O99)。Excel 的同表整列、整行移动范围同时覆盖已有内容和直接 A1 引用。TC-170 保存后读回 P35、P36，分别指向 O99 和 O100。

TASK-19 对照 WPS Linux「开始 → 合并」实机截图。Excel 0.4.36 在工具栏提供合并居中、合并单元格、按行合并和取消合并，也可从「三 → 格式 → 合并」操作。工作表焦点支持 Ctrl+M。按行合并保留每行首格，覆盖其他非空格前拒绝整次变更。TC-TAOFFICE-172 覆盖 UI-POP-01、UI-KEY-04、UI-ICO-05、撤销重做与原件读回。合并内容、跨列居中、拆分并填充、设置默认方式继续按原型验收。

Excel 0.4.37 在「合并」两处入口增加合并内容、拆分并填充内容。Linux WPS 保存实测：空白格跳过，多个非空显示值按行换行连接，单个数值保留类型。拆分将完整值复制到每格。含公式时提供常规合并／拆分确认；取消保留原数据，确认保留左上格公式。TC-173 验证 UI-POP-01、UI-KEY-04 和 UI-DLG-04、逐格文本、撤销和公式读回。
