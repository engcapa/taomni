# 在 TaOffice 中嵌入 WordCraft、GridCraft 和 DeckCraft

2026-12-04 在 Linux x86_64 的 WebKitGTK 2.52.6 中，三个上游稳定版均能离线运行完整编辑界面。宿主可以交给编辑器一份 Office 文件，再接收保存后的文件字节。2026-11-15 设计中关于只能自研 UI 的判断已过时。上游 WASM 自带 egui、文档模型、排版或计算及序列化。引入这套 UI 会同时引入它的读写行为。

| 编辑器 | 发布版 | ZIP / 展开大小（MiB） | 在桌面 WebView 中编辑并独立读回 |
| --- | --- | --- | --- |
| [WordCraft](https://github.com/storytold/wordcraft/releases/tag/v0.19.1) | 0.19.1 | 23.7 / 68.1 | 插入正文，表格和中文页眉保留。18 个原始部件中 6 个字节相同。 |
| [GridCraft](https://github.com/storytold/gridcraft/releases/tag/v0.20.0) | 0.20.0 | 13.8 / 37.3 | 在 D4 输入 `=A1*3`，保存后公式缓存为 21。原有公式和中文文本保留。9 个原始部件均改写，新增 sharedStrings。 |
| [DeckCraft](https://github.com/storytold/deckcraft/releases/tag/v0.20.0) | 0.20.0 | 13.5 / 37.1 | 添加可编辑圆角矩形，原有中文文本框保留。38 个原始部件中保留 36 个，删除缩略图和打印设置。 |

发布 ZIP 的 SHA-256 均与 GitHub 该发布资产登记的摘要一致，依次为 `4124c4979e85619f00c12129b87164c841befeffafd752ab07cfe6ddc02a051a`、`0ae1cc078775c692fcdb1f034367024d56f41cd143d9e47086f1b63796f07e4e`、`43df09982a8472b7abf3519b9018c049f3b5024e77f7983ed7fd9644860e0551`。测试使用发布件。下列源码说明取自当天逐个固定的上游修订。[Word Web 接口](https://github.com/storytold/wordcraft/blob/2d9790c3743bd565f8708f85b448b69c93a739bd/packaging/web/README.md) · [Grid Web 接口](https://github.com/storytold/gridcraft/blob/0f2589bfef85b5a6abb4feef6ec3ce2831215e40/packaging/web/README.md) · [Deck Web 接口](https://github.com/storytold/deckcraft/blob/052435f0d2fdb4822fb697efc6bb1ca1a9673b6e/packaging/web/README.md)

## 文件保真与界面

用仓库里的三份真实样本重复了修改、保存、解析 ZIP/XML 和部件比对。

- Word 的 `VariousPictures.docx` 保留全部 16 个部件，5 个图形和对应 PNG、JPEG、EMF、WMF 媒体仍可读取，正文包含新文本。7 个部件字节相同。此项没有证明 EMF、WMF 在画布上的像素效果。
- Excel 的 `SalesTemplate.xlsx` 保留三个工作表和 PNG，丢失 `docMetadata/LabelInfo.xml` 及 `xl/media/image2.svg`。在活动表的表头格 D4 输入公式，保存后该格读回 `Column3`。因此简单表格的公式用例不能代表带表头、矢量图和标签元数据的工作簿。
- PPT 的 `54542_cropped_bitmap.pptx` 保留 6 个图片对象，5 组裁剪参数在零值归一化后相同，新形状文本可读。原有 PNG 保留，文件缩略图消失。

三套界面都带多标签 Ribbon。Word 有标尺、分页纸面、页眉和表格，Grid 有单元格地址栏、公式栏和工作表标签，Deck 有缩略图、形状控制柄和备注区。在 Xvfb 的截图中 Deck 报告缺少 Calibri，简体中文字体替代和实际 IME 输入需单独验收。TaOffice 的“三”菜单、主题、窗口快捷键与触屏操作也需要逐项对照。[Word 实机截图](craft-web/wordcraft.webp) · [Excel 实机截图](craft-web/gridcraft.webp) · [PPT 实机截图](craft-web/deckcraft.webp)

## 宿主协议与写盘失败

实验先以同源 iframe 的 `?host=parent` 打开文档，再以两个不同的本地回环 origin、隔离 iframe 和每文档一个 MessagePort 重复验证。第二种方式在 iframe 自己的 canvas 上设置 `data-host="page"`，以 CustomEvent 收发文件。JS/WASM 均取自本地包，文件由父页交给编辑器。由公开的 `execute` 触发实际编辑，`file.save` 走编辑器自身序列化。使用 python-docx、openpyxl、python-pptx 和 ZIP/XML 独立检查结果。本机原始证据目录为 `/data-raw-hdd/taoffice-linux-evidence-20261204/craft-web`。

刻意让宿主第一次写盘返回 HTTP 507，三个版本都在宿主确认落盘之前发出 `dirty=false`。第二次请求保存均能重新取得完整文件。宿主应保留未落盘状态、待写字节和文档身份，收到真实写盘结果后再解除关闭保护。Grid 的 `export` 可区分导出副本，`saveAs` 值不能用来区分它的所有操作。更换文件类型、清洁状态、正在写盘时继续输入和切换多个文档都要分别验证。[Word 文件桥](https://github.com/storytold/wordcraft/blob/2d9790c3743bd565f8708f85b448b69c93a739bd/apps/wordcraft-web/src/host.rs) · [Grid 文件桥](https://github.com/storytold/gridcraft/blob/0f2589bfef85b5a6abb4feef6ec3ce2831215e40/apps/gridcraft-web/src/host.rs) · [Deck 文件桥](https://github.com/storytold/deckcraft/blob/052435f0d2fdb4822fb697efc6bb1ca1a9673b6e/apps/deckcraft-web/src/host.rs)

TaOffice 用 `.sandbox.html` 在无同源权限的帧内执行 draw.io，宿主从签名模块读取资源。Craft 的原样 `?host=parent` 要求父子同源。接入可复用受限 iframe 和 MessagePort，把 WASM 字节交给帧内的 page 模式。保留模块版本校验、宿主文件选择、独立文档生命周期和租约。普通 `.html` 在模块协议中是二进制 MIME，WASM 和 JS 已有对应 MIME。不要把完整编辑器脚本加载到持有 Tauri 接口的主页面。[资源协议](../../src-tauri/src/plugin/protocol.rs) · [draw.io 连接方式](../../src-tauri/plugins/taoffice-visio/renderer/useDrawioCanvas.js)

## 引入范围与许可

首轮适合打开 DOCX、XLSX、PPTX 并保存副本。Word 的两个样本保留了较多原始内容，适合先验证编辑、分页和中文输入。Deck 的画布收益直接，需核对母版、字体和演示行为。Grid 已出现真实工作簿部件丢失，原件写回需用公式、图表、透视、宏和标签文件单独验证。以 Linux 实测为起点，Windows WebView2、macOS WKWebView、手机触屏与中文 IME 均需相应环境的结果。现有无障碍和菜单自动化面向 DOM，Craft 画布还需配合系统按键、鼠标、可访问性树、真实截图及保存件读回。

三者项目代码均为 **MIT OR Apache-2.0**。分发时随包保留许可和 NOTICE，字体、图标、品牌使用按各自的归属清单处理。Word Web 包另带多份 OFL 字体许可。Deck 发布包有 NOTICE，完整归属清单位于源码仓。[Word 归属](https://github.com/storytold/wordcraft/blob/2d9790c3743bd565f8708f85b448b69c93a739bd/ATTRIBUTION.md) · [Grid 归属](https://github.com/storytold/gridcraft/blob/0f2589bfef85b5a6abb4feef6ec3ce2831215e40/ATTRIBUTION.md) · [Deck 归属](https://github.com/storytold/deckcraft/blob/052435f0d2fdb4822fb697efc6bb1ca1a9673b6e/ATTRIBUTION.md)

## 首轮候选构建方式（历史）

将上表三个稳定版的 `*-web-<version>.zip` 按发布文件的原名放入同一目录。设置 `TAOFFICE_CRAFT_ARCHIVES` 指向该目录，通过各模块现有的生产 Vite 配置构建。构建器先验证 ZIP 摘要，再将 wasm-bindgen 胶水及内嵌脚本合成沙盒启动页，单独打包 WASM、NOTICE 和许可证。使用现有签名工具生成模块，安装到本机 QA 配置。运行时使用 `sandbox="allow-scripts"` 和每个文档专属的 MessagePort，不依赖 HTTP 服务。可写的 DOCX、XLSX、PPTX 自动打开 Craft，旧格式、只读视图和恢复文档使用原有处理路径。通过原工程的生产 Vite 配置且不设置该环境变量，可构建常规模块。

本机签名候选验证选择 `TC-TAOFFICE-175,TC-TAOFFICE-176,TC-TAOFFICE-177`。用例通过系统保存对话框写入新文件，核对原件 SHA-256 并独立读回副本里的嵌入图片。候选尚未提供 Craft 崩溃后的自动草稿恢复，关闭保护针对仍在运行的文档。

## 首轮候选签名模块的 Linux Native 结果

产品候选 `b5cd3e04c`，本地 QA 核心、Linux x86_64、WebKitGTK。模块版本为 Word 0.6.22、Excel 0.4.39、PPT 0.3.30。从模块商店安装并启用，经过文件浏览器打开原件。最终回执 `receipt-run-20261204-180351-471254164`，源身份稳定，3 项通过、0 项失败、0 项跳过。原始报告在 `/data-raw-hdd/taoffice-linux-evidence-20261204/craft-ribbon/run-20261204-180351-471254164/`。本机 QA 签名包和对应的 .minisig 在同一证据盘的 `craft-web/signed/`。

- TC-175 在 Word 图片文档输入字符，独立读回副本中的正文变化和原 JPEG。[安装后的 Word 编辑器](craft-web/wordcraft-installed.webp)
- TC-176 在 Grid 工作簿以系统键盘输入 q 并回车，独立读回共享字符串、原 PNG、Output 工作表与 B2:F2 合并范围。[安装后的 Excel 编辑器](craft-web/gridcraft-installed.webp)
- TC-177 用实际指针点击 Deck 的 Home → New Slide。保存副本后独立读取幻灯片顺序、页数从 1 到 2、原页的 6 个图片对象及原 PNG。首轮在单击画布后注入 Ctrl+M，10 秒内未观察到新增幻灯片产生的修改状态。该快捷键仍是单独的兼容差异，见 `receipt-run-20261204-175624-858917371`。[安装后的 PPT 编辑器](craft-web/deckcraft-installed.webp)

三个用例均验证了编辑后取消系统文件选择、关闭时的未保存提示、Esc 返回、重试成功及原件 SHA-256。最初一次 QA 核心编译中断，缺少构建身份文件，当次没有执行用例。上述两份回执来自重新完成编译的候选。

## 四个独立插件的生产构建

Word 0.6.23 使用 WordCraft 0.19.1，Excel 0.4.40 使用 GridCraft 0.20.0，PowerPoint 0.3.31 使用 DeckCraft 0.20.0，PDF 0.3.20 使用 PdfCraft 0.23.2。打开文档后由 Craft 绘制工具栏。文件管理器“新建 → TaOffice”列出九种模板，选中后可以直接输入文件名。主格式的编辑结果通过系统选择器保存副本，原件保留。历史实现可以从提交 `e6fd643dd` 取回。

各插件继续使用自己的生产 Vite 配置。构建脚本从 `scripts/taoffice-craft/unpack.py` 读取版本和 SHA-256。默认在构建时下载并缓存通过校验的上游 Web ZIP。离线构建可用 `TAOFFICE_CRAFT_ARCHIVES` 指定预先下载的 ZIP 目录。Word 和 PPT 的旧格式导入器仍需先构建。更新上游时修改对应版本和摘要，检查 canvas、打开确认、保存事件和再分发许可，递增受影响的插件版本，重建签名包并在本机回归。安装后的编辑器使用包内资源，PDF 的文字识别模型也在签名包内。

旧 DOC、RTF、ODT、PPT、ODP 经过已有转换器后交给 Craft，Excel 的旧格式继续使用兼容阅读器。原有 Vault 备份和草稿目录继续由宿主管理。新编辑会话保留关闭保护，目前未实现 Craft 的自动崩溃草稿。PDF 的 OCR 使用上游支持的主线程路径。PDF 的源码补丁在已连接的宿主上启用 control 接口，签名资源协议使用固定路径。

## 单行工具栏的构建与升级

Word、Grid 和 Deck 在功能区左端使用「☰」选择分类。File 打开原有文件视图，选择编辑分类会展开相应工具，上下文分类跟随选区。PdfCraft 将原有命令树放入「☰」，保留命令快捷键和启用状态。draw.io 使用当前编辑器的菜单注册表生成分类及子菜单，原菜单所在的 CSS Grid 行高度为零。宿主文件操作放在编辑区下方。

发布 ZIP 继续提供第三方许可和 PDF OCR 模型。编辑器本体从固定 Git 提交及仓库内的源码补丁构建。构建机需安装 `wasm32-unknown-unknown` target 及与四个 Cargo.lock 匹配的 `wasm-bindgen-cli 0.2.129`。各模块的 Vite 构建调用 `scripts/taoffice-craft/compile.py`，使用同一次编译生成的 WASM 与 JS。升级时同步修改 `unpack.py` 的发布版本和摘要、`compile.py` 的源码提交，将对应的 `patches/*.patch` 重放到新源码并检查分类和宿主协议，再递增受影响的模块版本。Linux 原生用例 TC-175 至 TC-179 覆盖编辑、保存和菜单。
