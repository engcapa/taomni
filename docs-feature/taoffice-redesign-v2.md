# taoffice 重设计方案 v2.1（已定案）

- 日期：2026-11-29（定案）
- 基线分支：`feat/taoffice-document-modules @ 627c5b98e`
- 状态：**已定案，不做 spike，直接实施。** 本方案只改设计，不改代码。D1/D2/D3/D6/D7 由用户 2026-11-29 定案；D4/D5/D8/D9/D10/D11 用户未逐项表态，按推荐定案，有异议可再改。

## 0. 目标与现状

目标：与 Office 365 / WPS 的**主要功能**对齐，不是像素级克隆。验收口径：Office“真编辑”= 在应用内改内容、保存回原格式、只动改过的部分（手术式补丁）；Visio = 尽力渲染 + 明确提示；Project = 编辑后另存 MSPDI，不承诺存回 .mpp。红线不变：**不拉 sidecar 外部进程，不接受 JVM/.NET/独立服务进程**；单个插件包 ≤100MB；离线优先，不调云端转换。**界面自研，但视觉与交互风格与 Office 365/WPS 一致**（见 §3.1）。

现状：8 个模块全是 `provisional`、`kind: media`，Word/PPT/PDF/Visio/图像为纯前端，Excel/Project/Video 有独立宿主；已是一个能跑通的手术式补丁 MVP，有真实的原应用读回证据（WPS、Microsoft Excel、Visio 只读重开通过）。偏差集中在四处：Word/PPT/PDF 没有编辑运行时级别的引擎；能改的只是文本/单元格/简单形状；图像只有预览、压缩包只有解压；8 个模块都没进生产目录。

---

## 1. 现状基线（实查当前分支，2026-11-29）

| 模块 | 版本 / 状态 | 形态 | 当前引擎（实查） | 已验证的编辑能力 | M3/M4 证据 |
|---|---|---|---|---|---|
| taoffice-word | 0.4.0 / provisional / media | 纯前端，无 host | 自研 JS 手术式补丁（`wordXml.js`：`editableParagraphs` / `patchParagraphs`，只改段落与表格单元格文本）；office_oxide WASM 仅用于 DOC→DOCX 转换；静态分页预览 | 正文段落与表格单元格文本编辑，另存 DOCX 副本；DOC/ODT/RTF 转 DOCX | 15 个上游样本 8 个生成副本，LibreOffice 重开核对；WPS 重开 4 份 DOCX 通过 |
| taoffice-excel | 0.3.1 / provisional / media | 独立 host | calamine 0.38 + IronCalc 0.9.1 + zip 9.8.2 + quick-xml 手术式保存（删 calcChain、打开时重算）；自研网格 UI | 单元格值编辑、公式重算、XLS/XLSB/ODS 预览，另存 XLSX 副本 | Excel 16.0 只读打开副本，`Totals` 表保留，`=B2*2` 读到 31；WPS 重开 2 份 XLSX 通过 |
| taoffice-ppt | 0.1.4 / provisional / media | 纯前端，无 host | pptxviewjs 渲染；段落文本编辑 + 另存 PPTX 副本；office_oxide WASM 导入 PPT/ODP | 缩略图导航、幻灯片段落文本编辑、新建演示文稿、PPT/ODP 转 PPTX | WPS 重开 3 份 PPTX（两页）通过；Windows Native 040/060 通过 |
| taoffice-pdf | 0.2.0 / provisional / media | 纯前端，无 host | pdfjs-dist 6.5.438 渲染 + @cantoo/pdf-lib 2.11.1 编辑 | 表单填写、标注、页面操作（加/删/旋转）、合并/拆分，另存副本 | Browser/Native 表单与页面用例通过；正文重排无能力（符合格式限制） |
| taoffice-visio | 0.1.2 / provisional / media | 纯前端，无 host | C++ libvisio 0.1.12（MPL-2.0）→ Emscripten 编成 WASM，转 SVG 渲染 | 简单形状编辑（文本、PinX/PinY、填充/线色），另存 VSDX 副本，导出 SVG/PDF | Visio 16.0 只读重开原件与副本，两页、文字/坐标/RGB 一致，导出 PNG |
| taoffice-project | 0.5.1 / provisional / media | 独立 host | mpxj-rs 0.1.1（LGPL-2.1）读 MPP/MPX/MSPDI；自研调度重算（`projectSchedule.js`，含关键路径标记）；甘特 UI 自研 | 任务改名/日期/工期/完成度、前置关系、资源分配编辑，另存 MSPDI 副本 | 21 个 MPXJ 样本（2007/2013/2019）解析一致，650 条任务、64 条前置、67 份日历、629 条分配；MS Project COM 激活 `0x80080005` 环境缺口待补 |
| taoffice-video | 0.3.2 / provisional / media | 独立 host | 原生 `<video>` 播放 + ffmpeg_next 宿主转码（Tier 3 已部分落地） | 播放/暂停/5 秒跳转、裁剪/缩放导出、legacy 格式转码后播放 | 多平台 Native 媒体用例通过；Wayland AVI 解码缺口保留 |
| taoffice-image | 0.1.1 / provisional / media | 纯前端，无 host | heif-wasm 解码、psd.js 图层合成、RAW 缩略图 | **仅预览**，无旋转/裁剪/标注等编辑 | 33 份公开相机/Photoshop/HEIF 输入预览对照 |
| 压缩包（核心） | — | 核心 | zip 4.6.1（仅 deflate 特性）+ sevenz-rust2 0.25.0 + rars 0.13.1 | 查看 + 解压；安全加固（防 zip 炸弹、路径穿越、拒软链接）；上限写死 256MB / 4096 条目（`archive.rs:20-21`） | RAR/7z/TAR 回归用例通过；创建/加密无产品入口（ZipWriter 只在测试里出现） |

另：视频 `controlr` 拼写问题在当前分支**不成立**（`frontend/index.js:153` 为正确的 `controls: true`）；8 个模块的 `module.json` 均声明 `permissions: ["fs.readUserFile"]`，单包体积约束仍为 ≤100MB（核心 AppImage 在 M4 一度 133MB、重打包后 94.8MB，体积红线已吃紧，新引擎必须称重）。

---

## 2. 差距对照表（目标 vs 现状 vs 建议路线）

“目标”指 Office 365 / WPS 的主要功能（不是全部功能）；“差距”分三档：**缺口**（没有）、**弱**（有但远不够）、**持平**（基本够用）。

### 2.1 Word / DOCX

| 目标能力 | 现状 | 差距 | 建议路线（修正后） |
|---|---|---|---|
| 打开 DOCX，高保真分页渲染 | 静态分页预览，页眉页脚/表格可看 | 弱 | **BetterOffice 作编辑运行时主路线（D1 已定案，不做 spike，直接实施）**；自研预览保留作回退 |
| 编辑正文、表格、样式 | 只改段落/表格单元格纯文本，混合格式 run 有限 | 弱 | BetterOffice 为主路线；自研手术式补丁保留作回退 |
| 修订、批注、文本框、SmartArt、图表、复杂域、节格式 | 无（只读或丢失） | 缺口 | 明确列为不承诺项，进插件页；BetterOffice 能覆盖到哪一步以实施后的真实语料回归为准，不预先承诺 |
| DOC/ODT/RTF 导入 | 转 DOCX 后编辑 | 持平 | 保留 office_oxide WASM 转换路线 |
| 协同编辑 | 无 | 缺口（设计非目标） | 不做云端协同；协同层改评估 **Loro 本体**（不是已过时的 crdt-richtext），仅作技术跟踪，不进本期实施 |
| 保真度证据 | 自测 + LibreOffice/WPS 重开 | 弱 | 建立 20–50 份真实 DOCX 语料库，Word/WPS 重开 + 未动部件字节 diff 作验收门 |

**D1 定案说明**：用户决定直接采用 BetterOffice，不做 spike。风险如实记录：BetterOffice 2026-07-11 才创建、0.x、378 star，自报 SSIM 0.8519 与独立盲测 0.636 差距大（盲测原文因 429 待复核），“唯一量化、高保真”定语已删。实施中以回归语料库为唯一安全网；若真实语料回归不通过，退回自研手术式补丁 + office_oxide。jade-core（2026-10-17 创建、0 star）只作观察。

### 2.2 Excel / XLSX

| 目标能力 | 现状 | 差距 | 建议路线（修正后） |
|---|---|---|---|
| 打开 XLSX，高保真网格渲染 | 自研网格，基础样式/合并/冻结可用 | 弱 | **混合路线（D2 已定案）：Univer 只做 UI（开源核心），IO 仍走 calamine + IronCalc + 手术式保存**。用户确认 Excel 的痛点是网格编辑体验，不是文件读写。Univer 的 JSON 工作簿模型与 xlsx XML 部件之间的映射层在实施中估算工作量；**IronCalc 为公式计算的唯一权威**，Univer 自带公式引擎不作计算源，避免两套引擎结果打架 |
| 公式计算 | IronCalc 重算，打开时重算 | 持平（基础） | 保留 IronCalc；函数覆盖以真实工作簿回归为准 |
| 单元格/行列/筛选/排序/数据验证/条件格式 | 单元格编辑有，筛选/验证/条件格式部分 | 弱 | 由 Univer UI 承接（冻结/合并/筛选/验证/条件格式为其开源核心能力），以真实工作簿回归验收 |
| 图表、透视表、SmartArt | 无（图表/透视表不渲染不编辑） | 缺口 | 明确列为不承诺项；不为此买商业版 |
| XLS/XLSB/ODS 导入 | 预览有，编辑走转 XLSX | 持平 | 保留 |

**D2 定案说明**：完整迁移 Univer 已否决——开源核心不能导入/导出 XLSX，只能存 JSON 快照，导入导出与图表/透视表都在商业层（Business $99/月起），迁过去等于把已跑通的保存路线拆掉重搭。采用的混合路线只取 Univer 的 UI，IO 不动。Univer Sheets 预设约 6.9MB JS，实施时称重；商业版不采购。

### 2.3 PowerPoint / PPTX

| 目标能力 | 现状 | 差距 | 建议路线（修正后） |
|---|---|---|---|
| 打开 PPTX，幻灯片渲染 | pptxviewjs Canvas 渲染，缩略图导航 | 弱 | **BetterOffice-pptx 作编辑运行时主路线（D1 已定案，不做 spike，直接实施）**；pptxviewjs 保留作回退 |
| 文本编辑 | 段落文本编辑，另存副本 | 弱 | BetterOffice 为主路线；office_oxide `replace_text` 作格式层对照（模板化替换已证实，画布级编辑未证实） |
| 画布级自由排布、母版/版式、动画/切换、图表、SmartArt | 无 | 缺口 | 明确列为不承诺项；不承诺自研画布编辑器（多季度工作量，不在本设计内） |
| PPT/ODP 导入 | 转 PPTX 后编辑 | 持平 | 保留 office_oxide WASM 转换 |

**说明**：PptxGenJS 不能编辑已有文件（上游 issue #352 证实），只作新建；其 fork `@shbernal/pptxgenjs`（ts-pptx）的 read 子系统是独立候选，如需评估另行决定，不与上游混为一谈。

### 2.4 PDF

| 目标能力 | 现状 | 差距 | 建议路线（修正后） |
|---|---|---|---|
| 打开 PDF，高保真渲染 | pdfjs-dist 渲染，文本层/搜索/大纲可用 | 弱 | **保留 pdf.js + react-pdf（D3 已定案）；PDFium 不迁移** |
| 表单填写、标注、页面操作 | @cantoo/pdf-lib 已有 | 持平（基础） | 保留；结构操作（合并/拆分/加密）按需评估 lopdf，不预先引入 |
| 正文重排编辑 | 无 | 缺口（格式本身的结构性限制） | 不承诺；插件页明示“PDF 不是 Word”（PyMuPDF 维护者原话已核实，语境限于重排式替换） |
| 数字签名、PDF/A 校验 | 无 | 缺口 | 列为商务/后续决策，不在本期技术选型内承诺 |

**说明**：当前 PDF 用的是 pdf.js + @cantoo/pdf-lib，D3 定案为保留该路线，不迁移 PDFium。避开同名 GPL-3.0 的 `pdfium` crate 的提醒仍保留：如将来再评估 PDFium，只用 `pdfium-render`（MIT OR Apache-2.0），PDFium 本体 BSD-3-Clause，需随包分发动态库并附许可文件。

### 2.5 Visio / VSDX

| 目标能力 | 现状 | 差距 | 建议路线（修正后） |
|---|---|---|---|
| 打开 VSDX/VSD，尽力渲染 | libvisio WASM 转 SVG，基础形状/文本/填充可用 | 弱 | **保留**，不换引擎；按真实图纸扩语料库，保真度边界写进查看器 |
| 简单形状编辑 | 文本/PinX/PinY/填充/线色，另存 VSDX 副本 | 弱 | 保留现有 XML 级编辑范围，不擴大到连接器/Master/几何公式 |
| 高保真渲染（ShapeSheet、数据图形、容器/泳道、EMF 内嵌） | 无 | 缺口 | 明确列为不承诺项；提供“在 Visio 中打开 / 导出 SVG/PDF 对照”出口 |
| VSDX 原生编辑回写 | 仅简单形状 | 弱 | 不强求；betteroffice-vsdx / ooxml-core/visio 作观察，不进本期 |

**否决说明**：draw.io 不采纳为引擎——它确实能导入编辑 Visio 保存的 .vsdx（官方博客证实），但它是纯 JS 客户端编辑器，部分功能（.vsdx 导入、PDF 导出）需 draw.io 服务端端点，官方不接受外部 PR，不能当 Rust/WASM 集成对象。libvisio-rs（GPL-3.0-or-later，0.2.1）与当前用的 C++ libvisio（MPL-2.0，0.1.12）**不是同一项目**，前者只作隔离对照，不进主分发。

### 2.6 MS Project / MPP

| 目标能力 | 现状 | 差距 | 建议路线（修正后） |
|---|---|---|---|
| 打开 MPP/MPX/MSPDI | mpxj-rs 读，甘特视图 | 持平（基础） | **保持当前代码实现（D6 已定案）**：mpxj-rs 读 MPP/MPX/MSPDI；LGPL-2.1 链接合规按发布前复核 |
| 编辑任务/依赖/资源/日历 | 有，自研调度重算 | 弱 | **对照 Microsoft Project 缺失的功能自研补齐**：补齐任务日期/完成度、依赖、资源分配编辑；CPM 用**现有自研调度引擎**，不引入新库 |
| 保存回 .mpp | 无，只存 MSPDI | 缺口（有条件） | **主路线仍为 MSPDI**：读 .mpp → 编辑 → 另存为 .xml/.mppx（MSPDI），MS Project 可直接打开；.mpp 写回不做 |
| 关键路径计算 | 自研重算有关键路径标记 | 弱 | 保留自研；**删除 @korastd/critical-path-method**（检索零命中，不存在可依赖的包） |

**D6 定案说明**：保持当前代码实现（mpxj-rs，只读 MPP/MPX/MSPDI，另存为 MSPDI），其余对照 Microsoft Project 缺失的功能自研。pymppwriter/mppwriter 只作跟踪，不采用；OfficeIMO.Project 不采用。红线口径（“不跑 JVM/.NET 进程”还是“代码不含 Java/.NET 字节码”）本次不引入任何 .NET/Java 绑定，暂不裁决，留待以后如需引入时再定。

### 2.7 图像（HEIC / PSD / RAW）

| 目标能力 | 现状 | 差距 | 建议路线（修正后） |
|---|---|---|---|
| 预览 HEIC/PSD/RAW | 有（heif-wasm、psd.js 合成、RAW 缩略图） | 持平（预览） | 保留 |
| 旋转/裁剪/标注（设计 P2） | 无 | 缺口 | P2 用 image-rs（MIT OR Apache-2.0，非仅 Apache-2.0）+ photon-rs（Apache-2.0，0.3.3）做像素编辑；PSD 仍只读（chinedufn/psd 无写回证据，0.3.5，2024-01-04） |
| 图层级 PSD 编辑、RAW 非破坏性编辑、HEIC 回写 | 无 | 缺口 | 不承诺；三层组合的边界要写清：LibRaw/psd/image-rs 均越层，libvips 是超集，“无单一库覆盖”只在“图层级回写”限定下成立 |
| HEIC 编解码 | 解码有，编码无 | 缺口 + 法务项 | **HEVC 专利先过法务再定**：费率上调 25% 是 2025-07-21 公布、2026-01-01 起对新签约生效，2026-06-30 是锁旧费率截止日（无第二次上调）；Nokia 诉 Acer/ASUS 证实且已和解，InterDigital 诉 PC 厂商未证实 |

### 2.8 视频 / 音频

| 目标能力 | 现状 | 差距 | 建议路线 |
|---|---|---|---|
| 播放 mp4/webm/mov/mkv/avi/flv/wmv/rm 等 | 有（原生 `<video>` + ffmpeg_next 转码） | 持平（基础） | **维持现状，不重新设计** |
| 字幕轨道、多音轨切换 | 无 | 缺口（可选） | 列为 P3 可选增强，不构成本期必做 |
| 裁剪/转码编辑 | 有（裁剪/缩放导出） | 持平（基础） | 保留；H.264 编码走 openh264/硬件，不走 libx264（GPL） |

### 2.9 压缩包（核心）

| 目标能力 | 现状 | 差距 | 建议路线（修正后） |
|---|---|---|---|
| 查看 + 解压 ZIP/7z/RAR/TAR 及变体 | 有，安全加固齐全 | 持平 | 保留 |
| 创建/编辑/加密 ZIP、7z | 无产品入口（库能力已有） | 弱（产品层缺口，非库缺口） | **先升级 zip，再开功能**（§4 Phase 1）：zip 核心 4.6.1 → ≥9.0.5；ZIP/7z 创建/加密作产品功能启用 |
| 创建 RAR | 无 | 缺口（行业结构性限制） | **不做（D7 已定案）**；RAR 只解压不创建 |
| CAB / LZH | 无 | 缺口（低成本） | 用 `cab`（0.6.0，MIT；Quantum 不支持、LZX 仅解码）+ `delharc`（0.8.0，MIT/Apache；只解压）接入 |
| ISO 读取 | 无 | 缺口（低成本） | 用 hadris-iso（2.2.0，MIT）等读/提取；“挂载”（FUSE/OS 挂载）未证实，不承诺 |
| ARJ / SFX | 无 | 缺口 | 暂缓：ARJ 有 unarc-rs 与 newtua-dos 两个候选但均小众；通用 SFX 无单一成熟 crate（7z-SFX 有 zesven，NSIS 有 newtua-nsis） |
| APK/JAR 查看 | 无（白名单未放） | 缺口（零成本） | 放宽扩展名白名单即可，现有 zip 能力已覆盖 |
| 超大归档 / 超多条目 | 上限写死 256MB / 4096 | 弱 | 改为**可配置参数**，默认值不变（防 zip 炸弹），受信任场景可调高 |

**安全修正**：zip 升级目标从 v1.3 的 9.5.1 改为 **≥9.0.5**（以 CVE 修复为准，实施时再核最新版）。CVE-2026-115906（CVSS 6.5，≥0.6.0 <9.0.0，修于 9.0.0）**不含计时侧信道**，不要写进方案；同批 CVE-2026-115905（CVSS 10.0，Zip Cloaking）影响 ≤9.0.4，修于 9.0.5——升到 9.0.0 不够。

---

## 3. 目标架构（v2.1，不新增架构层）

- **插件形态不变**：沿用模块化 v1.4/v1.5——独立宿主进程（`entry.host`）+ stdio JSON-RPC，或纯前端 WASM/JS chunk（无 `entry.host`）；`module.json` 声明 `entry.host`、`permissions`（复用 `fs.readUserFile`）、单包 ≤100MB；不新增架构层面的例外。
- **模式分配（修正后）**：
  - 模式 A（独立宿主进程）：taoffice-excel（已是）、taoffice-project（已是）、taoffice-video（已是）。PDF 若迁移 PDFium，渲染仍在前端 chunk，PDFium 动态库随包分发，不新增宿主。
  - 模式 B（纯前端）：taoffice-word、taoffice-ppt、taoffice-pdf（现状）、taoffice-visio、taoffice-image。Word/PPT 用 BetterOffice WASM 编辑运行时，升级为 **模式 B+**（WASM 编辑运行时 + React 组件，仍在前端 chunk 内，不拉 sidecar；D1 已定案）。
  - 模式 B+ 的判定标准：WASM 体积 + 字体裁剪后单包仍 ≤100MB；CJK 字体不整包捆绑。

### 3.1 界面风格：自研代码，风格与 Office 365 / WPS 一致

代码全部自研，不复用外部编辑器的 UI；但**视觉与交互风格对齐 Office 365 / WPS**，用户打开即会用，不用重新学习。具体：

- **布局照熟**：Word 为页面视图 + 顶部功能区 + 状态栏；Excel 为网格 + 公式栏 + 工作表标签 + 状态栏；PPT 为左侧幻灯片缩略图 + 中央画布 + 下方备注区；PDF 为顶部工具栏 + 左侧缩略图/大纲；Visio 为左侧形状/模具面板 + 中央画布；Project 为左侧任务表 + 右侧甘特时间轴。
- **功能区（Ribbon 式）**：顶部用分组标签页 + 图标按钮的功能区组织命令（开始/插入/布局/审阅/视图等分组按 Office 习惯排布），常用命令常驻，少用命令收进下拉；不照搬 Office 的商标与图标资产，图标自绘、风格同系。
- **交互照熟**：右键上下文菜单、双击进入编辑、Ctrl+Z/Y 撤销重做、Ctrl+S 保存、F2 重命名单元格/任务、Tab 在单元格间移动、滚轮缩放、拖拽调整列宽行高与形状位置；快捷键与 Office 365/WPS 保持一致，冲突处按 taomni 全局快捷键规范处理并在设置里可改。
- **视觉照熟**：浅色主题为默认，深色主题跟随系统；字体、字号、行距、间距、圆角、阴影按 Office 系的克制风格，不做花哨皮肤；状态栏常驻页码/字数/缩放/视图切换。
- **能力边界可见**：当前版本做不到的功能不在界面上假装存在——不支持的命令置灰并给出一句话说明，编辑后会丢失的内容在保存前明示；不出现“点了没反应”的按钮。
- 合规底线：只对齐布局与交互范式，不复制 Office/WPS 的商标、图标源文件、字体文件与品牌资产；所有 UI 仍按 taomni UI-STANDARD 验收。
- **保存语义不变**：手术式补丁优先（只替换改过的 OPC/XML 部件，未动部件字节不变）；实测不兑现时，降级为“全量重存 + 语料库回归兜底”，插件页明示。保存前备份原文件到插件数据目录，失败可恢复；远程文件只读临时副本，不回写。
- **UI 全部自研**：不复用任何外部编辑器的 UI（Univer/BetterOffice 的 React 组件如采用，只取其编辑运行时，UI 仍按 taomni UI-STANDARD 自研并按 §3.1 对齐 Office 365/WPS 风格；BetterOffice 的 React 组件在实施中评估是否可用，不默认采用）。

---

## 4. 分阶段计划（已定案，不做 spike，直接实施；回归语料库为唯一安全网）

### Phase 1 — 安全与压缩包（先做，风险最低、收益最确定）

- zip 核心 4.6.1 → ≥9.0.5 升级回归，全量压缩包回归通过，AES 加解密回归通过，CVE-2026-115905/115906 复核关闭；ZIP/7z 创建/编辑/加密作产品功能启用（默认关加密，先升级再开）；256MB/4096 上限改为可配置（默认值不变）；CAB/LZH（cab + delharc）、ISO 读取（hadris-iso）、APK/JAR 白名单放宽接入；**RAR 创建不做**。

### Phase 2 — Excel 混合路线与 PDF 补齐

- Excel：接入 Univer 开源核心只做 UI，IO 仍走 calamine + IronCalc + 手术式保存；IronCalc 为公式唯一权威；Univer JSON 模型与 xlsx XML 部件之间的映射层在实施中估算工作量；图表/透视表/SmartArt 明确不做。
- PDF：保留 pdf.js + @cantoo/pdf-lib，补齐表单/标注/页面操作的回归语料。

### Phase 3 — Word / PPT 接入 BetterOffice（直接实施）

- Word/PPT 接入 BetterOffice WASM 编辑运行时（模式 B+），自研手术式补丁作回退；批注/修订能覆盖到哪一步以实施后的真实语料回归为准，不预先承诺；回归不通过则退回自研路线。

### Phase 4 — 图像 P2 与 Project/Visio 收尾

- 图像：旋转/裁剪/标注（image-rs + photon-rs）；HEIC 编码先过法务；PSD 仍只读；RAW 新机型滞后写进已知限制。
- Project：保持 mpxj-rs 实现，对照 Microsoft Project 缺失的功能自研补齐；.mpp 写回不做。
- Visio：扩真实图纸语料库，保真度边界写进查看器；不做画布级大改。
- 视频：维持现状；字幕/多音轨列为可选 P3。

### 每个阶段的通用门

- 回归语料库：每种类型 20–50 个真实文件，原应用（Word/Excel/PowerPoint/Project/Visio/WPS）重开不报错，未改内容逐项比对，未动部件字节 diff。
- 体积门禁：CI 对每个 `.taomni-plugin` 包称重，超 100MB 失败；核心包不含插件依赖（G9）。
- 崩溃回归：每插件查看器 tab 进 `crash-regression` 套件；三端真机验证记录；G1–G11 按模块化要求走 GitHub 流程。
- 状态升级：模块从 `provisional` → `stable`、kind 从 `media` → `document`，需另行走 TC-TAOFFICE-005 等验收，不在本方案内默认升级（见 D10）。

---

## 5. 风险与回滚（新增/改写）

| # | 风险 | 应对 |
|---|---|---|
| R1 | BetterOffice 自报保真度不可信，直接采用后真实语料回归不通过 | 回归语料库为唯一安全网；不通过即退回自研手术式补丁 + office_oxide |
| R2 | Univer 混合路线的映射层工作量未知，两个公式引擎结果打架 | IronCalc 为唯一计算权威，Univer 公式引擎不作计算源；映射层在实施中先估算再开工 |
| R3 | zip 升级引入回归，或升到 9.0.0 误以为已修 CVE | 升级目标写死 ≥9.0.5，复核 CVE-2026-115905/115906 两项；全量回归通过才开加密功能 |
| R4 | RAR 创建被用户当成承诺 | 已定案不做；插件页明示“RAR 只解压不创建” |
| R5 | .mpp 写回被用户当成承诺 | 已定案不做；插件页与保存对话框明示“编辑后另存为 MSPDI” |
| R6 | PDFium 已决定不迁移，pdf.js 渲染保真度天花板低 | 接受该上限；以表单/标注/页面操作的回归语料加厚为准 |
| R7 | HEVC 专利风险被低估，HEIC 编码上线后触发许可问题 | HEIC 编码先过法务评估再定；解码不受影响，先做解码 |
| R8 | 100MB 体积红线：新引擎（BetterOffice WASM、Univer UI）把单包顶超 | 每个实施含称重门；超限即降级，不靠“以后再瘦”蒙混 |
| R9 | Office 编辑往返丢格式，用户以为是 Word | 插件页与保存前明示能力边界；手术式补丁 + 备份；语料库回归挡静默丢失 |

回滚：单个插件出问题只回滚该插件（`modules.json` 回退 `sequence`、商店下架该版本），不重发核心；插件卸载不删用户数据（除非显式勾选）。

---

## 6. 本方案纠正的旧说法（以 2026-11-29 核实为准）

1. betteroffice 是“唯一公开量化保真度评测”——错，Oxi 也有；“无损往返”未证实，自报与独立盲测差距大。
2. Univer 迁移能解决 Excel——错，开源核心不能 IO xlsx，只能存 JSON 快照；导入导出与图表/透视表都在商业层。
3. pymppwriter/mppwriter 不存在——错，两者存在；但 alpha + 模板法，不能作主路线。
4. CVE-2026-115906 含计时侧信道——错，该 CVE 无此内容；升级到 9.0.0 不够，需 ≥9.0.5。
5. crdt-richtext 是协同层合适依赖——错，已过时且作者明言勿用于生产，改评估 Loro 本体。
6. @korastd/critical-path-method 可补 CPM——错，检索零命中。
7. Rust 在 .mpp/MSPDI 格式层完全空白——错，mpxj-rs、dpm_interchange、Open Planner Studio 均存在（早期/小众）。
8. “所有工具都只能解 RAR 不能建”——错，rars 是反例；应限定为“所有基于 UnRAR 源码的工具”。
9. newtua-formats 是 ARJ 唯一候选、ISO 无成熟方案——错，unarc-rs 亦支持 ARJ；ISO 读取有 hadris-iso 等多个方案（挂载未证实）。
10. OnlyOffice“不存在可复用子模块”——夸大，应为“没有开箱即用的可复用子模块”；“网络使用即分发”表述不准确，真正触发点是分发（AGPL 第 6 条）。
11. Collabora“不存在可嵌入库模式”——部分错，LibreOfficeKit 本身就是进程内 API；但 LOK 等于嵌整个 LibreOffice，仍越红线。
12. 视频 `controlr` 拼写问题——在当前分支不成立（已是正确的 `controls: true`）。
13. libvisio-rs 与 C++ libvisio 是同一项目——错，两者不是同一项目；当前分支用的是 MPL-2.0 的后者。
14. image-rs 许可证是 Apache-2.0——不完整，应为 MIT OR Apache-2.0；psd 的 MIT 亦有 lib.rs 标 MIT/Apache 的出入，以 LICENSE 文件为准。

---

## 7. 裁决记录（D1–D11，2026-11-29 定案）

| # | 裁决项 | 定案 |
|---|---|---|
| D1 | Word/PPT：BetterOffice | **直接采用作主路线，不做 spike**；自研手术式补丁作回退；回归不通过则退回自研路线 |
| D2 | Excel | **混合路线**：Univer 只做 UI（开源核心），IO 仍走 calamine + IronCalc + 手术式保存；IronCalc 为公式唯一权威；映射层工作量实施中估算；图表/透视表/SmartArt 明确不做，不买商业版 |
| D3 | PDF | **保留 pdf.js + @cantoo/pdf-lib**；PDFium 不迁移 |
| D4 | Visio | 保留 libvisio WASM，不采纳 draw.io 作引擎；libvisio-rs 只作隔离对照（按推荐定案，用户未逐项表态，有异议可再改） |
| D5 | 图像 P2 | 旋转/裁剪/标注用 image-rs + photon-rs；PSD 仍只读；HEIC 编码先过法务（按推荐定案，用户未逐项表态，有异议可再改） |
| D6 | Project | **保持当前代码实现**：mpxj-rs 只读 MPP/MPX/MSPDI，另存为 MSPDI；其余对照 Microsoft Project 缺失的功能自研补齐；.mpp 写回不做；红线口径暂不裁决（本次不引入任何 .NET/Java 绑定） |
| D7 | 压缩包 | **先升 zip 到 ≥9.0.5，再启用 ZIP/7z 创建/加密；RAR 创建不做**；上限改为可配置（默认值不变） |
| D8 | 协同 | 不做云端协同；Loro 本体只作技术跟踪，不进本期实施（按推荐定案，用户未逐项表态，有异议可再改） |
| D9 | 视频 | 维持现状；字幕/多音轨列为可选 P3（按推荐定案，用户未逐项表态，有异议可再改） |
| D10 | 模块状态/kind | `provisional` → `stable`、`media` → `document` 不在本方案内默认升级，另走 TC-TAOFFICE-005 等验收（按推荐定案，用户未逐项表态，有异议可再改） |
| D11 | 体积 | 每个实施都含称重门，超 100MB 即降级；不单独放宽上限（按推荐定案，用户未逐项表态，有异议可再改） |
