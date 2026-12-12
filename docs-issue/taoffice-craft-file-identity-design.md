# TaOffice 文档身份、新建与传统格式保存修复设计

2026-12-12 · 设计草案，未改产品。Windows 工作树，main 从 28bdb139a 快进到 6ec504548；按第一父提交审查 [#963](https://github.com/engcapa/taomni/pull/963)（分支提交 566f2a9c7），包含先前合并的 #964 作为基线。目标为 Windows / macOS / Linux 的核心及签名 Excel、Word、PPT 模块。

## 1. 证据和边界

### #963 新建

PR 将嵌入式 New 交给宿主，经文件选择、生成、独占创建、openFile 打开独立标签。保留这个方向。它没有修改旧格式保存目标或副本命名。以下行号按合并提交：

|级别|问题及可验证路径|修复|
|---|---|---|
|P1 兼容风险|scripts/taoffice-craft/patches/{gridcraft:349,wordcraft:722,deckcraft:3464}.patch 中只有委托成功才消费 New。旧核心没有 source.createDocument，旧模块没有新事件；能力缺失或 workspaceDocuments 初始化失败时可回落到原有内部 New。新旧混装未实测。没有同时升级三个模块的 manifest；不能从合并推出已安装模块生效。|TASK-4。嵌入态禁止替换已绑定内容，验证混装和发行包。|
|P2 模板|wordcraft.patch:722 一并截获 file.newFromTemplate，:954 测试传入 t.dotx 只验证委托次数。craftDocumentOpen.js:18 只发送 newDocument；createWorkspaceDocument.ts:49 只按扩展名建空白。非空模板信息无法到达生成器。|TASK-4。测试最终内容，禁止静默变空白。|
|P2 已创建但未打开|createWorkspaceDocument.ts:53 在写入后检查 current()，不再活动时返回路径但两个调用方不消费；openFile 抛错也没有区分已创建。切换期间可留下有效文件，重复 New 只会重名。带内容分支 src-tauri/src/filebrowser/local_ops/transfer.rs:354 使用 persist_noclobber，非注释所说自动编号。|TASK-4。保留实际路径与重试打开，不重复写。|
|P2 覆盖缺口|TC-TAOFFICE-205:47 在 GridCraft ready 后找宿主菜单。CraftViewer.jsx:549 挂 embedded，WorkspaceFileSlot.tsx:49 仅挂 hidden ref，DocumentWorkspacesView.tsx:83 隐藏外层工具栏。此时菜单在画布内，不是该 DOM。用例也没编辑保存回读两份文件。|V-4。不能用隐藏的其他工作区菜单代替。|

### 传统格式（早于 #963）

复现：打开传统文件，记录标签、内标题、转换提示，改一个单元格/段落/标题后分别从工具栏、快捷键、底栏转存。分开试默认名、手改正确后缀、取消重试和同名。记录原件摘要及重开结果。用户截图证明 XLS 标题与保存回执不同，未直接读取截图中的副本。用户反馈偶尔无弹窗、编辑保存失败，无当次错误文本。

- 之前对 quarterly-taoffice-border-styles.xls（20,992 B，SHA-256 9F3C40FD6334A499D813B571D54BD2E62B83267B00B107A08DF93A11CAA7AF8F）执行了 Rust 转换器内存测试，回读 2,864 B XLSX 的 Totals、Inventory、C2=B2*2/24。仅验证导入，非编辑回存、边框保真或桌面验证；样本不入库、不上传。
- f5dc6785a 将 Excel 传统预览切换为转换编辑。共享目录 src-tauri/crates/taomni-plugin-api/frontend/craft/ 下 CraftViewer.jsx:318、341 转换后将临时新后缀传给引擎，craftFrame.js 也用这个名字确认打开。它不是磁盘文件。src/lib/openFile/moduleOriginalSave.ts 不授予传统格式原写租约。
- gridcraft.patch 的 file.saveBytes 指定 xlsx；craftSave.js 的 copy 只传 bytes。src/lib/openFile/mediaStream.ts:65 和 src-tauri/src/viewer/document_copy.rs:49 均缺 Excel 映射。默认可能写出 XLSX 内容、XLS 名称；手填 .xlsx 在 Rust :127 被拒，重选已有文件在 :169 被拒。校验发生在选择之后，不能解释不弹窗。直接传 {extension:"xlsx"} 也不可行：现有三模块的显式格式白名单仅支持 PDF。
- CraftViewer.jsx:204、214 复用进行中的请求并有 30 秒序列化超时，craftFrame.js 忙时可能跳过请求，saveDocument 会先校验 name、字节、docUid/epoch；写盘后还要等 6 秒内的引擎确认。尚未证明哪一项命中。不能把超时、拒绝覆盖、用户取消合并为同一个错误。
- 本次直接用已安装 Vitest 跑 createWorkspaceDocument、DocumentWorkspacesView、CraftViewer、craftFrame、craftSave，5 文件 33 项通过。pnpm exec 被 core-js 构建策略阻止，未放开权限。未执行桌面、浏览器、签名或混装验证，不将用例存在视为通过。

## 2. 用户契约

[示意图 v1](taoffice-craft-file-identity/save-v1.png) · [可编辑源图](taoffice-craft-file-identity/save-v1.drawio)。约 940 px 宽的局部状态示意，非复现截图。小窗状态区换行，不能挤掉重试操作。

**DEC-01 已确认（2026-12-12，A+B）**：普通保存采用 B，底栏“保存副本”及显式另存副本采用 A，遵循 [既有副本约定](../docs-feature/taoffice-redesign-v2.md#L53) 的“打开副本”。两个入口共同保持源文件与新文件独立；普通 OOXML 的“保存副本”、冲突另存、PDF 导出绝不自动切换。

- A：底栏和普通保存均为“保存 XLSX 副本…”。成功显示真实副本名和“打开副本”。原标签保留导入快照；编辑后再次保存建议未占用的新名，位置沿用上次目录。显式打开后在独立标签原路径保存。
- B：传统格式普通保存命名为“另存为 XLSX 并继续编辑…”，写盘且版本确认后自动在独立标签打开，成功激活后 Ctrl/Cmd+S 保存新文件；显式“保存副本”仍为 A。关闭时的保存只完成原关闭请求，不额外开标签。打开失败显示已保存的名称，可重试打开，原标签不丢。保存期间若有新编辑或用户离开，不自动抢焦点。
- 目标路径只能来自原生已完成回执；浏览器下载只显示“已发起下载”，不声称磁盘持久化、不伪造可打开路径。两方案均不改变同名文件的禁止覆盖规则。

|AC|触发与验收|任务 / 验证|
|---|---|---|
|AC-1|XLS/XLSB/ODS → XLSX，DOC/ODT/RTF → DOCX，PPT/ODP → PPTX；标签和标题显示真实源名与兼容状态。保存建议、过滤器、回执、包格式、回读结果一致，原件不变。|1、2 / V-1、2|
|AC-2|普通保存、另存、底栏、关闭保存均针对发起文档，每次动作至多一次选择和发布。取消、失败、超时可重试，旧结果不清掉新修改。|3 / V-2、3|
|AC-3|副本按 DEC-01 处理。切换、关闭、模块变更、确认超时不能写错对象；已落盘后失败不提示重新保存同一份。|2、3 / V-3|
|AC-4|空白新建与受支持模板均独立开标签，源编辑和草稿不动；重名不覆盖；不支持的模板明确拒绝。|4 / V-4|
|AC-5|普通 OOXML 原存、受限工作簿、宏只读、临时只读、冲突、恢复、导出及其他共享消费者不退化。|1 至 5 / V-5|

## 3. 实施顺序与责任边界

### TASK-1 核心优先止损（无需等待 DEC-01）

1. 增加一份只含模块、源后缀、预期目标、是否只读的参数化测试表，Rust 和 TS 共用，先证明 XLS 路径失败。document_copy.rs 的 extension 在未显式导出时按模块和源后缀解析 AC-1；mediaStream.ts 的浏览器文件名采用相同矩阵。大小写不敏感，保留多点文件名，DOCM/XLSM 维持只读。显式 PDF 校验优先，不能允许任意模块指定写入类型。
2. 继续使用 viewer_document_save_copy_binary、x-document-copy 元数据及原有 Result<Option<String>, String>；旧模块无 outputExtension 也受益。建议名、选择器过滤和最终校验共用目标。无后缀只为这些转存补齐，错误后缀给出目标格式并可重选；同名拒绝，建议新名，选择后再次检查模块、路径、profile 保护、容量与临时文件限制。按目的目录暂存、sync、persist_noclobber，不绕行 localCreateEntry。
3. 对转换输出复用有界 OOXML 结构检查或加轻量验证：限制成员数、展开量和读取量，核对 Content_Types 与对应 xl/workbook.xml、word/document.xml、ppt/presentation.xml，不能仅凭 PK。旧错误副本不批量重命名：只在确认为错标的 OOXML 时建议复制到正确后缀再打开，不覆盖历史文件；损坏文件独立报错。无数据迁移。

### TASK-2 显示身份与副本入口（依赖 1）

- ModuleDocumentPane 继续拥有 path、原始名、workspaceId、tabId、模块 epoch 与租约。CraftViewer 的 start 消息新增可选 displayName 和兼容状态，保留 name 为引擎格式名。三个引擎 patch 只在绘制标题时用 displayName；打开完成检查改为内部身份匹配，禁止用显示名当作可写路径或变更序列化后缀。旧宿主无显示字段时沿用 name。
- CraftConversionNotice 保留转换风险，展示真实文件名、进行中、成功、取消、失败和重试。核心保存最近一次有效回执并提供可选 openLastCopy()，只接受该文档的已完成回执，不接受 iframe 路径。通过 openFile 的 document-workspace / workspace-file 路由打开实际文件，获取新编辑租约，已开文件激活对应标签。保留原件标签及其独立历史。按 DEC-01 决定是否自动调用；新标签打开失败与磁盘发布失败分开。
- 不把传统原件加入 usesOriginalSave，不给转换后内存字节授予旧格式写权限。宏、远程、临时、只读副本不提供转存写入口。普通文档另存副本保持原草稿和基线，冲突继续由 DocumentSaveConflict 处理。

### TASK-3 保存请求生命周期（诊断可与 1 并行）

1. 先在匹配构建的 QA 中按一次操作关联 trace：入口、请求 ID、来源标签代次、docUid/epoch、dirty、引擎序列化开始与终态、收到 saveDocument、校验结果、进入/退出 chooser、publish、saveAck/Confirmed、清理。只记录枚举、耗时、长度与匿名 ID，不记文档正文或绝对路径。分别测试未提交编辑、单次保存、快速双击、取消立即重试、保存期间继续输入、系统窗口失焦。
2. 没有入口事件：检查菜单启用、焦点、IME 和窗口加速键重复调度；有请求无回应：验证 serializing、引擎异常及 timeout；有回应未进 chooser：检查 revision、格式、字节数、租约和已失效模块；已进入未显示：查父窗口、原生取消与对话框所有权；已写盘未确认：保留回执并标明未确认。先在对应分支得到失败测试，再修正，不统一延长超时。
3. 从 CraftViewer 提取单文档保存协调器，统一引擎和宿主入口。状态 idle → serializing → choosing/writing → confirming → settled；现 IPC 合并选择和写入，前端只显示保存中，两段用 Rust 诊断区分。重复同意图复用，冲突意图明确忙碌；引擎忙必须回 busy 或合并，禁止静默吞消息。新桥接让 save、saveDocument、error 回传同一 requestId；引擎自发保存单独建 ID，不能让过期响应满足下一次请求。旧桥接单飞且失步时先重新同步，不用迟到响应发布。超时仅覆盖相应阶段，不给用户选路径设 30 秒截止。
4. 所有终态清理 timer、request、writing、busy 和对应的引擎待确认状态，卸载停止回调；发起后不得改绑另一标签。取消不清 dirty，不显示失败；只复用同 revision 且没有未提交输入的快照。发布后立即记录成功路径，确认失败只重试确认或打开，不自动再次发布。写入期间有新编辑保留 dirty 和关闭保护，禁止旧 ACK 清新版本。关闭保存沿用有限次 newer-edit 处理，副本已发布后要求明确选择下一次保存，取消或失败不关闭。

### TASK-4 补齐 #963（独立于 1）

- 保留宿主 New、独立标签和独占创建；显式区分启动空文档与用户 New。嵌入且已绑定原件时，能力缺失或委托失败不得在当前会话执行内部 New，应提示更新。旧模块无法补打补丁，通过兼容矩阵、升级提示和必要的版本门槛限制不安全组合；不要把可选 canNew 当成已升级证明。
- 空白与模板走不同请求。支持内置模板只传受控模板 ID，外部模板由宿主选择并验证，禁止直接信任沙盒路径。无法保留内容时明确禁用或提示，不降为空白。检查三引擎菜单、快速访问区和快捷键。新建文件候选名缺后缀补齐、冲突重选；磁盘已创建但打开失败时保留回执。解绑或切换时不抢焦点，回到所属工作区可找到已创建文件。按窗口合并重复操作，异步 openFile 真正激活前复核所属窗口、workspaceId、源标签代次。
- 保留空工作区共享入口，检查 PDF、Visio、Project、Image；缺失或禁用模块用 officeCreationUnavailable 提示，避免先让用户挑路径。新建的 4 MiB 空白文件通道不得用来转存 512 MiB 文档。

### TASK-5 集成、验证、发布（依赖 1 至 4）

|验证|失败基线与通过条件|
|---|---|
|V-1 单元/契约|Rust document_copy 和 TS mediaStream 对照三类八种转换、普通格式、大小写、无/错后缀、同名、错误包、PDF 和跨模块拒绝。修前 XLS 默认 .xls 且正确 .xlsx 被拒；修后真实 XLSX 回读成功且原件哈希不变。|
|V-2 保存闭环|扩展 TC-TAOFFICE-049/050、053/054、059/060。打开、编辑、取消、重试、接受默认名和手填正确后缀；回读 Excel 公式、值、工作表，Word 段落，PPT 两页标题；重开副本再编辑保存，确认仅目标变化。边框样式单列导入保真，不把丢失样式归因于命名。|
|V-3 状态|CraftViewer、craftFrame、craftSave、ModuleDocumentPane 单测注入忙、延迟、旧 ACK、重复投递、写盘错误、版本冲突、关闭、切换、卸载和重试；原生统计每次对话框与发布次数，核对已落盘但未确认的提示与原标签 guard。|
|V-4 新建|修 TC-TAOFFICE-205 空状态后改检查真实活动标签、画布标题和两份文件读回。先让原件 dirty，再 New、取消、模板、同名、切回、分别保存，验证内容不串写。补 Word/PPT 和浏览器对应场景，覆盖旧/新核心与旧/新签名模块组合。|
|V-5 邻近|TC-TAOFFICE-019/020、021/022、039/040、109/110 及受影响的 PDF 导出、冲突、草稿恢复、宏只读和空工作区用例；每次产品运行带完整 ui-contract、crash-regression，检查实际内容、生命周期及 assert_no_runtime_errors。|

- 控件与规则：按钮 UI-BTN-03，菜单 UI-POP-01，标签 UI-TAB-02，焦点 UI-FOC-02，键盘 UI-PAT-15，主题字号 UI-FND-13。EXC-CRAFT-CANVAS 只适用于引擎画布菜单，宿主状态条用共享 Button、主题 token 和所属窗口。检查浅/深色、字号 10/18、中英文、最小窗口、忙/禁用/错误、IME，取消返回原触发器，用户移焦后不抢焦点。Windows/Linux Ctrl+N、Ctrl+S、Ctrl+Shift+S；macOS Cmd+N、Cmd+S、Cmd+Shift+S。编辑区、工具栏和应用菜单分别验证一次投递，AppKit 实键和系统窗口行为不得用桥接结果替代。
- 实现时同步 F-FILEOPEN-1、F-Modules-1、feature-list、testid、case 依赖和 ui_standard 逐步映射。现有 taoffice-craft-conversion、taoffice-craft-save-conversion、taoffice-craft-conversion-output、taoffice-craft-status、taoffice-new-file 保留；拟加打开副本入口需登记。更新核心兼容契约及 core-only 选择，三模块版本、manifest、备份/迁移无变化夹具、签名矩阵、补丁与共享输入；兼容追加不提升 coreApiVersion。
- 本地仅单元、静态、构建与边界：pnpm exec vitest run 指定相关测试文件，cargo test --manifest-path src-tauri/Cargo.toml --lib viewer::document_copy，cargo test --manifest-path src-tauri/Cargo.toml -p taomni-plugin-taoffice-excel legacy_workbook，cargo fmt --manifest-path src-tauri/Cargo.toml -- --check，pnpm check:refactor，三模块生产 Vite 与核心构建。未执行的计划均待验证。
- GitHub 工作流使用隔离 profile、仓库脱敏 fixture，Windows x64/WebView2、macOS arm64 与 x64/WKWebView、Linux x64/WebKitGTK 的匹配签名模块和 QA 构建。各平台记录系统与 WebView 版本、source SHA、runner、选集与 digest、二进制/包身份、receipt、summary、原始产物及跳过原因；运行中下载完成分片。三端本轮均未真机验证。归档后只清理隔离夹具。
- 可先独立发布 TASK-1 核心止损，沿用已验证目录；完整交付为核心和模块联合发布，先传包和签名，再更新签名目录与核心清单，按仓库 G1–G11 校验同源凭据。失败停止发布，回退到已验证组合并保留核心后缀修复；如需回退目录按递增序列重新签名，不删除用户副本、原件或模块数据。

