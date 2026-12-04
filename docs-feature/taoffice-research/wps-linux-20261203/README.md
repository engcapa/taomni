# Linux WPS 实机对照

2026-12-03 在隔离的 1440×900 X11 桌面上运行中文 WPS Office 12.1.2.29183。文字打开 Microsoft 项目成本表和 Apache POI 五图文档，表格打开 Microsoft 销售模板，演示打开 Apache POI 裁剪图片稿，PDF 打开两页采购表单。样本来源和再分发条件见夹具目录。[原件](../../../qa-ui-auto-tests/fixtures/taoffice/README.md)

TC-TAOFFICE-114 在 Word 0.6.21 的签名 Linux 回执中，从开始页对同一个正文选区设置字体、字号、加粗、删除线和字体颜色。重开后逐项读取选中文字与相邻文字的样式。对应本地回执 `receipt-run-20261203-233725-376419049`，其用例摘要与当前 YAML 一致。[开始页原型](writer/tab-home.webp)

WPS 在 `quarterly.xlsx` 的名称框选择第 35 行并按 Delete，保存后 B35、M35 均为空。撤销后选择 M 列再按 Delete，保存后 B35 为 Next page，M35 为空。两份保存件均保留 C2 的公式 B2*2 及原表格范围 A1:C3。原件、选择截图及独立读回位于本机 `/data-raw-hdd/taoffice-linux-evidence-20261204/wps-clear/`。

WPS 对 quarterly.xlsx 的 A1:C3 显示平均值 15、计数 9、求和 60。对整列 B（含 B35 文本）显示平均值 10、计数 4、求和 20。截图上方为 A1:C3，下方为 B 列。[状态栏实测](sheets/selection-statistics.png)

## 按操作查证

用表格程序打开 UTF-8 的 visible-commands.csv，按应用、入口、对象或命令筛选。每行包含命令名、在该次转录中的次序、截图、对应开发任务，以及已有的执行或文件读回证据。Word、表格、演示和 PDF 分别有 249、255、193 和 164 条。同一命令在多个入口出现时保留多行。实机确认了 38 个页签、4 个文件菜单和 17 个对象右键入口。图标转录沿用通常名称，图集保留实际布局、禁用状态和中国版名称；展开项、图标悬停名称、许可和对象条件继续按 TASK-16 核对。[逐项清单](visible-commands.csv) · [设计及开发顺序](../../taoffice-redesign-v2.md)

| 对象 | 实机覆盖 | 截图 |
| --- | --- | --- |
| Word | 正文、表内项目符号、表格单元格、行内图片 | [正文](writer/context-body.webp) · [表格](writer/context-cell.webp) · [图片](writer/context-illustration.webp) |
| 表格 | 单格、范围、行、列、工作表标签、图片 | [单格](sheets/context-cell.webp) · [行](sheets/context-row-header.webp) · [标签](sheets/context-sheet-tab.webp) |
| 演示 | 缩略图、页背景、图片、备注文字 | [缩略图](slides/context-thumbnail.webp) · [背景](slides/context-slide.webp) · [备注](slides/context-notes.webp) |
| PDF | 页面、选中文字、缩略图。表单输入域右击后进入输入态，此次未显示弹出菜单 | [页面](pdf/context-page.webp) · [选区](pdf/context-text.webp) · [缩略图](pdf/context-thumbnail.webp) · [输入域](pdf/context-field.webp) |

Writer 的 context-page-margin 仍命中表格，未计入页边距入口。PPT 的 context-picture-group 命中组内图片，独立组合对象还需核对。截图文件名以本次采集目标命名，逐项表按实际命中对象登记。

在已另存的 SalesTemplate.xlsx 的 Summary 页选中相邻单元格，展开「开始 → 合并」右侧箭头。WPS 显示合并居中（Ctrl+M）、合并单元格、合并内容、按行合并、跨列居中、取消合并单元格、拆分并填充内容。TaOffice Excel 0.4.36 的 Linux Native 用例 TC-160/172 实测合并居中、普通合并、按行合并和取消合并，并从保存的 XLSX 检查四个范围。[WPS 合并菜单实机截图](sheets/merge-options.webp) · [TaOffice 合并菜单实机截图](sheets/taoffice-merge-options.webp)

2026-12-04 使用 TC-160 保存的销售模板，在 WPS 双击 Template 表签。表名在标签位置全选，输入 WPS Renamed 并按 Enter，保存后独立读回四张表依次为 WPS Renamed、Output、Summary、Sheet1。图中从上到下为双击前、双击后和提交后。[WPS 表签原位重命名](sheets/tab-rename.png)

TaOffice Excel 0.4.28 的 TC-157 在相同模板上双击 Template，截图可见表签内已选中的名称。用例另核对 Esc 回焦、重复名称纠正、Enter 提交、原路径保存和重开。Microsoft 365 的 Excel 官方操作说明同样提供双击表签输入名称的入口。Microsoft 参照取自支持文档，本轮在 Linux 实际运行了 WPS 与 TaOffice。[TaOffice 表签原位编辑](sheets/taoffice-tab-rename.png) · [Microsoft Excel 操作说明](https://support.microsoft.com/en-us/excel/rename-a-worksheet)

在同一销售模板上，从首张 WPS Renamed 单击最后一个表签右侧的加号。WPS 在末尾追加并选中 Sheet2。保存后解析 workbook.xml，五张表顺序为 WPS Renamed、Output、Summary、Sheet1、Sheet2，工作簿的 activeTab 为 4。[WPS 新建工作表，操作前后](sheets/add-worksheet.png)

Microsoft 365 Excel 的官方说明也把 New Sheet 加号放在工作簿底部。[Microsoft Excel 新建工作表](https://support.microsoft.com/en-us/excel/get-started/insert-or-delete-a-worksheet)

在 quarterly.xlsx 的表格右侧输入 D5 的 7 和 E5 的公式 `=D5*2`。WPS 依次从行标题在第 5 行上方、第 4 行下方插入，再删除第 5 行。从列标题在 D 左侧、D 右侧插入，再删除 E。保存后 E6 为 7，F6 为 `=E6*2`，缓存结果为 14。首屏以外的两项原文移至 B36 与 N36，源表范围仍为 A1:C3。TC-165 按相同步骤核对 TaOffice。[WPS 插删前后](sheets/header-structure.png)

## WPS 执行及磁盘回读

| 样本 | 操作及可观察结果 |
| --- | --- |
| project-costs.docx | 替换第一列表头并保存，读回首格文字 `Budget phase `。[编辑后](writer/edited.webp) |
| VariousPictures.docx | WPS 打开 TaOffice Native 保存的文件，保留题注 `Illustrated appendix`，继续输入 ` WPS verified` 并保存。独立解析正文仍有五个 drawing。另一次普通正文按 Esc 后输入成功。[互操作](writer/native-roundtrip.webp) · [Esc 后继续输入](writer/escape-edit.webp) |
| SalesTemplate.xlsx | 保存后 Output!C5 是数值 5200。另一次在 Output!C5 按 Tab、Shift+Tab，名称框依次显示 D5、C5。[起点](sheets/grid-c5.webp) · [向右](sheets/grid-tab.webp) · [返回](sheets/grid-shifttab.webp) |
| 54542_cropped_bitmap.pptx | 原稿一页。右键复制后保存读回两页，右键隐藏首页后读到该页 `show="0"`。另一份原稿右键新建、删除后分别保存，页数为 2、1。[复制](slides/duplicate-applied.webp) · [隐藏](slides/hide-applied.webp) · [新建](slides/insert-applied.webp) · [删除](slides/delete-applied.webp) |
| order-form.pdf | 从首页 Contact 域输入并保存。独立读取表单域得到 `TaOffice PDF review`，Approved 为 Off，Region 为 West。[保存后](pdf/form-saved.webp) |

原件、编辑结果的 SHA-256 和截图清单见 desktop.json。产品侧 Linux 签名用例 154、157、159 在 a8f8caa18 的回执为 `receipt-run-20261203-100519-168676858`，对应 DOCX 五图拆段、XLSX 网格 Tab 和 PPTX 缩略图菜单。隐藏幻灯片在 `deeb21112` 通过 Browser 155（`run-20261203-135327-022569847`）和签名 Native 159（`run-20261203-141706-202123839`），通过 OPC 关系解析重排后的首页与独立备注，覆盖隐藏/取消隐藏脏状态复原、撤销重做、从头/当前页放映、保存重开，并由本机 WPS 演示直接打开 Native 写出的同一路径验证跳过首页放映、追加备注、插页与保存读回。Excel 0.4.24（`697098733`）的单元格与选区右键菜单通过 Browser 162（`run-20261203-143353-134215433`）和签名 Native 157/159/160（`run-20261203-144421-580239017`），由本机 WPS 表格重开 Native 写出的 `SalesTemplate.xlsx` 验证 `C11=5100`、`G5=SUM(C5:D5)=12300` 及继续编辑保存读回。TASK-17/18/19/20 四应用上下文菜单批（Word 0.6.18 / PPT 0.3.28 / Excel 0.4.25 / PDF 0.3.18）在 `9f2f1aa3c` 完成同源签名 Native 全套 9 项（`TC-TAOFFICE-154/158/159/157/160/018/080/146/148`）与完整 Browser `crash-regression` 39/39（`run-20261203-164345-712071943`），并将 5 份 Native 落盘样本（`project-costs.docx`、`VariousPictures.docx`、`SalesTemplate.xlsx`、`54542_cropped_bitmap.pptx`、`report.pdf`）在隔离 1440×900 桌面用本机 WPS 12.1.2.29183 打开、继续保存并独立读回加粗单元格与批注、`Summary` 工作表与行高 `28`、隐藏首页与 `Canvas menu note`、以及 Highlight/Underline/StrikeOut 三类 PDF 标注。[读回记录](desktop.json)

## 已安装命令资源

在安装目录运行 `python collect_commands.py --output <目录>` 可重建四份压缩 CSV。每行包含资源路径、父菜单、同级顺序、元素类型、命令、资源标签、Office ID、快捷键和条件。241 份资源含经典与功能区布局、组、引用和对象条件。Word / Excel / PPT / PDF 分别有 153 / 116 / 130 / 99 个资源菜单根。尚未在桌面触发的入口保留资源级证据，下一批优先采子菜单、选区变化、只读和权限差异后再挂相应 Native 断言。[资源及哈希](resources.json) · [采集脚本](collect_commands.py)

同一 B 列在 TaOffice 0.4.32 的本机 Native 截图显示平均值 10、计数 4、求和 20，含屏外 B35 的文本。见 [TaOffice 状态栏](sheets/taoffice-selection-statistics.png) 与 [WPS 状态栏](sheets/selection-statistics.png)。

Excel 开始页将剪贴板放在字体组左侧。左侧粘贴按钮带文字，剪切和复制按钮纵向排列。三横线的「编辑」菜单提供相同三项操作和平台快捷键。TC-171 在本机读取系统剪贴板，再独立读取原件中 F4、H4 的数值 12。[WPS 开始页](sheets/tab-home.webp) · [TaOffice 开始页](sheets/taoffice-home-clipboard.webp) · [TaOffice 编辑菜单](sheets/taoffice-menu-clipboard.webp)
