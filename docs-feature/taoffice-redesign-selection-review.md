# TaOffice 全系列技术选型与决策评审

2026-11-29，评审 `feat/taoffice-document-modules @ 670e424f6` 的产品代码、锁文件、已有互操作回执及固定版本的上游源码。本文覆盖 D1–D11、DEC-01–09 以及跨模块保存事务。六项验收调整已经确认。PDF 宿主的编译器已在设计中独立定版。后续建议已获用户采纳，实施安排与 v2.9 的对应关系见末节。[当前设计](taoffice-redesign-v2.md) · [原型评审和六项确认](taoffice-redesign-v2.6-review.md#已确认的六项验收调整)

## 先处理的决策

| 优先级 | 结论 | 对开发与发布的影响 |
| --- | --- | --- |
| P1 · PDF 宿主与保存 | PdfCraft 完整会话提供生成和验证保存字节的接口。PDF 宿主独立固定 Rust 1.100.1，包含 OCR 的引擎依赖可正常纳入选型。 | 从完整引擎接入，按实际四目标包核对依赖、模型和体积。原路径提交归核心，按 AC-06 独立核验永久涂黑。 |
| P1 · Excel 数据操作 | BetterOffice 适合担任工作簿会话。0.6.1 能设置普通区域的筛选范围，但结构化表筛选走另一条路径，常用的区域排序也缺少现成操作的证据。 | TASK-04 把条件筛选、表筛选、排序和图表创建分别估工。需要补操作时写入同一个会话及撤销记录，避免 UI 与实际文件出现两种结果。 |
| P1 · 原路径、草稿与恢复 | 核心掌握租约、备份和原子提交的方向合适。两窗口各自编辑同一路径时，按路径只保留一份草稿会产生覆盖。另存副本后直接清草稿也可能丢掉保存期间的后续输入。 | 草稿应带独立会话或草稿 ID、基线及修订号。用两个窗口和一次保存期间的继续输入，验证发现、恢复与清理各自对应的版本。 |
| P1 · Project 与视频 | 两者的中心库都能复用。Project 的 MPX 导出有统计证据，MPP 与 Microsoft Project 的实际往返仍需单验。视频有独立解码回执，发布仍受平台播放、主轨选择和 H.264 分发方式影响。 | Project 以 MSPDI 交换交付，视频按直播放、兼容转换、导出分别声明支持范围。 |
| P2 · 归档、Visio、图像 | ZIP 核心直依赖可先升。Visio 的渲染和 VSDX 修改、图像的预览和全分辨率导出各自需要不同实现。 | 单独安排 7z 写入能力。图像旋转和裁剪优先复用一个像素库，按实际功能再选滤镜依赖。 |

## Project：保留 MPP/MPX 导入和 MSPDI 输出

**D6 / DEC-05 适合本地编辑和 XML 交换。** mpxj-rs 0.1.1 的签名 Rust 宿主读取 MPP/MPX，分别经过 MPPReader 和 MPXReader。已有 MSPDI 则直接交给前端 XML 解析器。两条路径的保真边界不同。XML 编辑会保留原文并修改对应字段，二进制导入要根据 mpxj 模型重新写一份 XML。仓库锁定 LGPL-2.1-or-later 的库，并已提供对应源码和重新链接说明，与离线、无 JVM 的约束相容。[导入分流](../src-tauri/plugins/taoffice-project/renderer/projectImport.js) · [宿主转换](../src-tauri/plugins/taoffice-project/src/import.rs) · [重建说明](../src-tauri/plugins/taoffice-project/packaging/RELINK.md) · [crate 0.1.1](https://crates.io/crates/mpxj-rs/0.1.1)

**限制在字段投影和调度语义。** MPP 读取显式跳过 presentation data。任务基线 0–10 写出编号、开始、结束和工期，不能据此承诺基线成本、工时或全部展示设置。调度器已有前置关系、正负滞后、资源日历、约束及手动/已开工任务处理。建议对导入语义不足以重算的项目保留原日期并显示原因。样例至少区分原 MSPDI 的小改动、MPP 转 XML、MPX 转 XML，并核对任务 UID、日历例外、资源分配及修改前后的关键路径。[调度实现](../src-tauri/plugins/taoffice-project/renderer/projectSchedule.js) · [XML 修改](../src-tauri/plugins/taoffice-project/renderer/projectXml.js)

历史的 19 份样本全部是 MPX，独立解析器读回 305 项任务、23 条前置关系、16 项资源、6 项分配和 39 份日历。Microsoft Project 的 COM 激活记录为 `0x80080005`，当次没有打开输出文件。MPP 的原应用验收应选择一份带基线和多日历的真实 MPP，先由 Project 打开原件建立对照，再重开模块输出的 MSPDI，记录字段、日期和关键路径。已有 MPX 回执可直接复用到其对应分组。[逐件记录](taoffice-research/project-exchange-63cdc4e.csv) · [原应用记录](taoffice-m4-verification.md#project-交换格式语料)

## 归档：升级 ZIP，单独交付格式写入

**D7 / DEC-04 先升级核心直依赖合适。** zip 9.9.0 声明 Rust 1.89，高于两个已引用公告的修复版本 9.0.5 和 9.0.0。Windows 目标执行 `cargo tree --locked --offline -p taomni -i zip@4.6.1 --target x86_64-pc-windows-msvc --depth 2`，得到核心直依赖和 `tauri-plugin-updater 2.11.0` 两条路径。锁文件另有 Excel、calamine、IronCalc 使用的 9.8.2，以及 sherpa-onnx-sys 使用的 2.4.2。按各自消费者、平台和构建阶段处理，升级核心一条边无法覆盖其余版本。[核心依赖](../src-tauri/Cargo.toml) · [锁文件](../src-tauri/Cargo.lock) · [zip 9.9.0](https://crates.io/crates/zip/9.9.0) · [公告一](https://osv.dev/vulnerability/CVE-2026-115905) · [公告二](https://osv.dev/vulnerability/CVE-2026-115906)

本轮用 Windows rustc 1.96.0 编译一个隔离样例，采用与核心相同的 `default-features = false`、`deflate-flate2` 和 `flate2 = "1"`，完成 DEFLATE 写入、`by_index_raw` 列目录、名称及条目属性读取、解压和内容比对。产品迁移还涉及签名插件包读取、备份读写、DeepSeek 内嵌文件和 LSP 解包。实际产品路径各用一个已有成功样本和相应拒绝路径核验。Windows updater 单独记录版本处置。[归档读取](../src-tauri/src/viewer/archive.rs) · [插件包验证](../src-tauri/src/plugin/verify/archive.rs) · [备份写入](../src-tauri/src/backup/archive_writer.rs)

**7z、RAR 与扩展格式走各自的库。** sevenz-rust2 0.25.0 的生产特性为 `aes256,deflate`，用于编码的 `compress` 只在 dev-dependencies 中出现。应在生产配置启用写入后，用签名产物创建普通及按需加密的副本，由另一解压器读回成员和字节。现有 rars 读取/提取可沿用。APK/JAR 的 ZIP 浏览需要接通扩展名路由，首批只读有助保留原包签名。CAB、LZH、ISO 分别评估，尤其 delharc 0.8.0 要求 Rust 1.95，0.7.0 声明 1.93。选定解码器和版本后再声明支持的压缩方法或镜像变体。[7z 读取](../src-tauri/src/viewer/archive/seven_zip.rs) · [路由](../src/lib/openFile/archiveFormats.ts) · [7z 特性](https://crates.io/crates/sevenz-rust2/0.25.0/features) · [delharc 0.8.0](https://crates.io/crates/delharc/0.8.0) · [0.7.0](https://crates.io/crates/delharc/0.7.0)

## 视频：保留 WebView 播放与 FFmpeg 转码

**D9 / DEC-05 的组合适合预览、裁剪和兼容导出。** 播放终端是系统 WebView 的 HTML 媒体元素。可流式播放的文件走 `source.openMedia`，准备失败或容器不适用时可走兼容处理或签名转码宿主。转换受 32 MiB 输入与输出预算限制。一个超过预算的文件仍可能直播放，遇到设备缺少解码器时却无法走同样的转码回退。界面和验收应分别说明直播放、准备播放及导出的结果。[播放路由](../src-tauri/plugins/taoffice-video/frontend/mediaResource.js) · [转换限额](../src-tauri/plugins/taoffice-video/frontend/nativeConversion.js)

宿主使用 ffmpeg-next 9.1.0 和 FFmpeg 9.1 的共享库，选一个主视频流和一个主音频流。Linux 历史语料 35 份，28 份通过尺寸、音轨、时长和独立完整解码，2 份可解码但短于请求，4 份宿主报错，另 1 份空流已有后续修复记录。多音轨样本只导出一条主音轨，六声道样本转换成立体声。建议导出前显示选中轨道和目标格式，并分别验收输出文件的独立解码，以及原生窗口的首帧、五秒定位、音画推进、切走暂停。Wayland 已记录的 AVI 设备解码差异继续单列。[宿主选轨](../src-tauri/plugins/taoffice-video/src/transcode.rs) · [公开语料及回执](taoffice-media-corpus-verification.md) · [平台回执](taoffice-m4-verification.md)

**H.264 分发方式需单独定案。** 现有打包脚本经 vcpkg 构建 OpenH264，MP4 导出显式选择 `libopenh264`。Cisco FAQ 将其承担的相关许可费限于 Cisco 分发的二进制。FFmpeg 的 LGPL 源码和重建材料解决的是另一项分发义务。建议在对外承诺 MP4 编码前核对实际发布包的授权路径。WebM 的 VP8/Opus 导出可以独立评估。[编码器选择](../src-tauri/plugins/taoffice-video/src/transcode/video.rs) · [打包来源](../src-tauri/plugins/taoffice-video/packaging/SOURCE.md) · [Cisco 官方说明](https://www.openh264.org/faq.html)

## Word、PowerPoint 与 Excel

**D1 / DEC-01 保留 BetterOffice 0.6.1、Taomni 自研编辑界面和格式回退。** 真实 DOCX 样本首次保存会重写正文及页眉页脚，PPTX 单页改字只改变目标页。这支持优先采用保留源包的会话。复杂页结构、CJK 字体测量和 IME 仍缺签名 WebView 中的结果。Word 以多节合同的修订、分页和锚点验收。PPT 以有无备注母版两类演示稿验收，首建备注时需补 slide 到 notesSlide 的关系，真实放映检查对象动画和切换。某增强命令无法无损重放时，保留操作与草稿，由旧路径处理能完整表达的编辑。[固定上游源码](https://github.com/openooxml/betteroffice/tree/45e96dc3df6c1ec800822d584763fec6cd1f7981) · [DOCX/PPTX 探针](taoffice-research/spike-office-save/results-2026-11-29.md) · [PPT 隔离预览](../src-tauri/plugins/taoffice-ppt/renderer/SlidePreview.jsx)

**D2 / DEC-02 主引擎可保留，写入能力须按操作确认。** 对 0.6.1 实际保存普通公式后缓存正确。追加实验在同一 `quarterly.xlsx` 上调用 `applyOps`：`setAutoFilter` 对 E1:F3 成功，生成只有 `ref` 的工作表筛选节点。对 A1:C3 返回与结构化表重叠、筛选属于 table part 的错误。传入 `sortRange` 返回未知操作。上游 `Op` 有冻结、列宽、条件格式及图表相关操作，通用排序辅助函数本身不能证明有带公式和合计行的工作表排序命令。分别验证普通范围与结构化表的条件/隐藏行、公式/合计行排序、现有图表移动与新建图表。缺口由模块整批操作和保真检查补足。保留单一计算源和 calamine/IronCalc 兼容回退，避免同页采用两种计算语义。[XLSX 固定包](https://registry.npmjs.org/@betteroffice%2Fxlsx/0.6.1) · [操作枚举](https://github.com/openooxml/betteroffice/blob/45e96dc3df6c1ec800822d584763fec6cd1f7981/crates/xlsx-ops/src/op.rs) · [保存实验](taoffice-redesign-v2.6-review.md#xlsx-保存实验)

## PDF 宿主独立编译，显示以 pdf.js 为基线

**D3 / DEC-05 代码级集成有明确的接口落点。** v0.21.1 对应提交 `b503b2e62dfeec5598f344e4e287d9c9cbdb34fa`。引擎提供 `save_bytes`、`save_full_bytes`、`check_save`、`mark_saved`。宿主按修订生成并校验候选字节，核心按租约确认提交后再推进保存基线。上游会区分增量与须重写的改动。已应用永久涂黑/清理时走完整重写，按 AC-06 独立检查文本、图像、对象及旧修订。受保护文档按解锁身份和编辑权限启用写入，输出加密状态也要读回。[固定发布](https://github.com/storytold/pdfcraft/releases/tag/v0.21.1) · [保存与解锁实现](https://github.com/storytold/pdfcraft/blob/v0.21.1/crates/engine/src/session/save.rs)

**PDF 工具链按模块定版。** `pdfcraft-engine` 完整会话作为接入起点，宿主使用固定的 Rust 1.100.1。PdfCraft v0.21.1 声明 Rust 1.95 起，OCR crate 继承这一最低版本。官方 1.100.1 清单包含 Windows x64、macOS arm64/x64 及 Linux x64 的编译器、Cargo 和标准库。核心通过进程间 JSON-RPC 调用宿主，其 Rust 1.94 最低版本适用于核心自身。现有 PDF 0.2.0 仅有前端，模块发布工作流通用步骤安装 `stable`，TASK-07 新增宿主时需在 PDF 的本地、QA 与发布入口显式指定版本。引入上游时核对锁文件实际采用的 hayro 补丁、OCR 模型来源和四目标签名包体积，依实际结果处理。[完整引擎依赖](https://github.com/storytold/pdfcraft/blob/v0.21.1/crates/engine/Cargo.toml) · [上游根配置](https://github.com/storytold/pdfcraft/blob/v0.21.1/Cargo.toml) · [固定工具链](https://static.rust-lang.org/dist/channel-rust-1.100.1.toml) · [现行发布工作流](../.github/workflows/release-modules.yml)

## Visio 与图像

**D4 / DEC-05 沿用 libvisio 0.1.12 的 WASM 读图，并由本地 OPC 补丁写有限的 VSDX 字段。** 现有写路径排除了母版、组合、外部内容等复杂形状。Microsoft Visio 曾实际重开一份两页 Native 副本，读到目标文字、PinX 和颜色。较广的历史语料对照对象是 LibreOffice Draw，曾出现合法命名空间前缀变体渲染为空、主题填充和换行差异。VSD 作为预览输入，修改 VSDX 时按源对象 ID 核对，只对已验证的字段启用编辑。复杂母版/连接器/EMF 分开验证「显示」「保留」「可改」，避免将 SVG 导出当成原图可继续编辑的依据。[固定版本构建](../src-tauri/plugins/taoffice-visio/wasm/build.sh) · [VSDX 补丁](../src-tauri/plugins/taoffice-visio/renderer/visioPackage.js) · [Visio 读回与对照](taoffice-m4-verification.md)

**D5 / DEC-05 保留同格式预览与 PNG/JPEG 像素导出分工。建议首批从 image-rs 单库开始。** 旋转、裁剪及 PNG/JPEG 编解码可以由 image 完成。photon-rs 0.3.3 依赖 image 0.24.8 兼容线及 imageproc 0.23，与单独使用 image 0.25.x 会产生双版本。等有明确缺失的滤镜或标注操作再决定是否引入。测试用带方向标记的原图、透明 PNG、彩色 JPEG 核对尺寸、像素、透明度及颜色处理。当前 RAW 可能只有嵌入预览，PSD 可能只得到合成图或缩略图，模块应标明编辑所用像素的尺寸和来源。HEIC 现有解码夹具覆盖主图和 10-bit 网格样本，编码继续单独评估。PNG/JPEG 编辑还需接通核心现有图片预览的模块动作。[现有解码入口](../src-tauri/plugins/taoffice-image/renderer/imagePreview.js) · [图像语料](taoffice-research/image-preview-corpus.csv) · [HEIF 样本](../qa-ui-auto-tests/fixtures/taoffice/heif-sources.md) · [image](https://crates.io/crates/image/0.25.10) · [photon 依赖清单](https://crates.io/api/v1/crates/photon-rs/0.3.3/dependencies)

## 核心保存、协同和发布

- **DEC-03、DEC-08 可保留。** 核心已具备摘要复查和原子替换的基础，原路径租约、备份与磁盘冲突也应由核心统一负责。按路径只保留一个草稿与设计的两窗口冲突场景相撞。建议给同一源文件保留每个有未保存修改的会话版本，删除时比较实际持久化修订。另存 A 期间输入 B、在第二窗口保存 C、重启后仍能找回 B，是一条可区分三者的验收路径。对仅切换标签与真正关闭/停用也应分别定义会话寿命。[原子写](../src-tauri/src/workspace/atomic_write.rs) · [查看器绑定](../src/components/viewer/ModuleDocumentPane.tsx) · [设计 §4.3](taoffice-redesign-v2.md#43-原路径保存与本地恢复)
- **DEC-07、DEC-09 可保留。** 首批已承诺的文档操作继续按格式读回。六项调整解决了无损 XML 重写、自然分页、合法编号被误拒等问题。PDF 涂黑需要的永久移除与原件备份的精确恢复分别验收。复杂格式应使用真实包含这些对象的样本，并将仅保留、可编辑和原应用已验证写清。[六项决定](taoffice-redesign-v2.6-review.md#已确认的六项验收调整)
- **D8 / DEC-06 继续跟踪 Loro 合适。** 当前目标是离线单机编辑、跨窗口冲突和本地恢复。引入 CRDT 还需要格式对象映射、多人撤销和跨副本合并语义。当前的操作日志与幂等修订足够支撑本轮目标。待有明确协同工作流再比较 Loro 与各引擎现有会话协议。[Loro 上游](https://github.com/loro-dev/loro) · [当前会话设计](taoffice-redesign-v2.md#41-模块运行边界)
- **D10、D11 / DEC-06 保留候选状态和逐个签名包称重。** 发布器对带 document 声明的单个包实际执行 100,000,000 字节门限，`media` 是当前模块分类。合计 npm 解包量无法推导任一目标的发布包体积。DOCX 字体、PDF 的 OCR/渲染依赖、Video 的共享库和源码要分别计入相应包。TASK-08 的首批集成依赖要包含 TASK-07 的 PDF 保存部分，其余后续格式可独立发版。[发布器](../scripts/compose-modules-manifest.mjs) · [PDF 现行清单](../src-tauri/plugins/taoffice-pdf/module.json) · [模块发布工作流](../.github/workflows/release-modules.yml)

本轮新执行了 ZIP 9.9.0 的隔离编译及读写、Windows 核心的锁定依赖反查、BetterOffice 0.6.1 的筛选与排序接口实验。Project、Visio、图像和视频的样本结果引用仓库既有回执。新增 PdfCraft 宿主的四平台构建、最新产品签名包的完整互操作和实际发布授权仍待相应实现或发行工作验证。

## 已采纳的实施安排

2026-11-29 用户确认将以下建议全部纳入 v2.9。每项的实现和发布结论由相应任务取得证据后回填。[主设计决策记录](taoffice-redesign-v2.md#7-决策记录)

| 时点 | 已确定的行为或实施顺序 | 对应任务与证据 |
| --- | --- | --- |
| 核心草稿接口定稿前 | 每个编辑会话有独立草稿，保留旧基线或完整检查点。普通另存后保留原件草稿。加密 PDF 的操作体由核心 Vault 保护，恢复时重新授权。 | TASK-02/03/07、AC-10。两窗口分别保存、继续输入，重启后分别恢复。 |
| 核心保存接口定稿前 | 核心持租约提交，先用近 32 MiB 的多图 PPTX、加密 PDF 和超限输出测字节通路，再按结果决定是否改用受限引用或分块。 | TASK-03、V-03/05。记录分进程峰值内存、时延、取消、重试和实际磁盘结果。[现有副本通路](../src-tauri/src/viewer/document_copy.rs) · [协议与 BinaryRef](../src-tauri/crates/taomni-plugin-api/src/lib.rs) |
| Office 功能分批 | 首批保留 Word 既有批注与修订，交付 Excel 基础图表和 PPT 对象动画放映。第二批交付 Word 批注与修订编辑、Excel 建表和透视分析、PPT 插图排版。 | TASK-04/05/06/09、AC-03/04/05/11。按合同、台账和汇报稿在 Microsoft 365 桌面版读回。[原型工作流评审](taoffice-redesign-v2.6-review.md#microsoft-365-主要工作流的覆盖) |
| 编辑适配展开前 | 用真实结构化表核对筛选条件、行可见性、排序、样式、引用及合计。三端签名 WebView 先验证 Word/PPT 中文输入、缩放后的选区与对象命中。 | TASK-04/05/06、V-03/04。在同一引擎会话补足缺少的操作，按原应用读回和撤销结果验收。 |
| PDF 功能联调 | pdf.js 主渲染与 PdfCraft 编辑宿主共享页标识和修订。对加密组合样本验证表单、旋转批注、重排、永久涂黑及完整重写。中文 OCR 随代表扫描件和模型另行评估。 | TASK-07、AC-06、V-03/04/05。读取独立工具的解析结果，并核对四目标实际签名包的字节数。 |
| Project 与视频发布 | MPP 用同一份真实项目在 Microsoft Project 对照 MSPDI 的字段和排程。视频分别声明直播放、兼容处理和导出能力。WebM 独立验收，发布 MP4 编码前核实实际 OpenH264 分发授权。 | TASK-07、AC-08、V-03/04/06。MPP 与 MPX 证据分列，按实际二进制记录编码器来源与适用条件。 |
