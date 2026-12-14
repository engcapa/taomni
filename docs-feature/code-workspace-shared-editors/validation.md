# 桌面修复与共享编辑器验证记录

对应[设计与验收清单](../desktop-fixes-and-shared-editors-design.md)。按设计中的 H、M、AC 编号追溯。单测、平台回执、未覆盖场景分别记录。以下编号指向用例或源文件，完整记录以运行批次中的用例摘要和结果为准。

## 本机原生构建

- 产品源提交为 `f6ed0c1a3a9775cf090a3b1cb3a9eabc16b74464`。用例修订独立于产品构建，逐条按 `case_sha256` 识别。
- Linux x86_64，隔离 Xvfb、Openbox、WebKitGTK、软件 GL，使用 `WEBKIT_FORCE_COMPOSITING_MODE=1`。私有挂载命名空间排除失去响应的外部 NTFS 挂载。SSH 使用仅监听回环地址的临时服务。
- Release QA 标识为 `com.taomni.app.qa`，二进制 SHA-256 为 `a504d70390c8a3695a9a4f57b6a9feb71a11559d4c1a320f7fae1a9dec7f7b63`。构建源摘要为 `c2ee934588e56b00ffc98633f119db4c4ce22fb491c6980d2b02866b2e2a95ba`。使用独立签名模块，核心 API 版本为 1。
- 运行目录下的 `summary.json` 记录选择集、每项用例摘要、结果与运行器身份，`runner_receipt.json` 记录命令、计划及签名。模块用例的 `*-package.json` 记录包名、SHA-256 和来源。临时用户目录、下载及编译缓存不属于回执。
- 仅将身份稳定且没有跳过的成功批次计为通过。对照运行中，禁用 DMABUF 的软件渲染环境下，原生窗口及 WebDriver 同时显示纯色画布。延长等待至 22.5 秒仍无法读到季度报表标题。启用合成后 TC-TAOFFICE-060 和 203 的首次打开及重开可读。后续完整批次继续用原有识别次数与原文字断言。

| 运行目录 | 选择 | 结果 |
|---|---|---|
| run-20261214-041820-810413169 | crash-regression，含远程只读副本、Office 和工作区布局 | 45/45 |
| run-20261214-045047-225095062 | FILE-OPEN-053、IDE-AUDIT-009、IDE-IMPROVE-007、WS-ED-002/003、WS-097 | 6/6 |

## 验收与回退

| AC | 审查项 | 复查入口及观察内容 | 失败时的处置或证据限制 |
|---|---|---|---|
| 01 | H5 | editorRouting、openFile、WS-ED-002/003 验证文本、配置、Markdown 及显式方式 | 保留用户关联和原宿主，逐入口验证 |
| 02 | H5 | mixedGroups、WS-054/056 验证组内顺序、布局切换、重启和终端 | 回到原组，保留旧树。完整四向拖放矩阵仍需独立记录 |
| 03 | H5、M5 | WorkspaceDocumentView、NotepadEditor.embedded 验证嵌入与焦点目标 | 分离失败归还原窗口。主题和字号端点需实机证据 |
| 04 | H5、M1 | documentSessions、workspaceViewer 验证写者、只读视图与同版本保存去重 | 所有者变化时取消决定，保留原草稿 |
| 05 | H5 | editorSwitch、viewerTabHost.workspace 验证编辑器切换和重命名 | 写入失败保留原编辑器 |
| 06 | H6 | markdownLinks、MD-911 验证跨文档标题定位 | 保留显式代码编辑器所需的独立预览路径 |
| 07 | M1、M4 | WorkspaceDocumentView、craftSandboxEviction 验证每组 PDF 容器与可见性 | 两份不同 PDF 同屏拖动、导出及页码保持尚需组合演练 |
| 08 | H5、M5 | ViewerShell、closeGuard、documentSessions 覆盖保存期间新输入和最后写者 | 新编辑阻止关闭并允许重试 |
| 09 | H5 | mixedLayout、legacyWorkspaceViewers、WS-ED-003 覆盖旧条目合并及布局恢复 | 保留 v2 和平台快照。不同来源的两份脏草稿仍需验证 |
| 10 | H5 | jsonConfigTools、NotepadJsonBar、WS-ED-002 核对格式化及实际保存结果 | 失败不改正文 |
| 11 | H5 | refactor-contracts、refactor-boundaries、生产构建、原生重启 | 未取得改前同机性能曲线。禁止将自动化等待时间当作应用延迟 |
| 12 | H1、H2、H3、M4 | pdfWorkspace、mediaStream、PdfCraft 构建核对导出回执和删页 | 只在确认成功后执行后续操作。取消及分离组合需独立证据 |
| 13 | H4 | sharedBackupCoordinator、documentStore 核对写入次序、清理及并发编辑 | 优先保留可恢复的最新草稿 |
| 14 | H8、M8 | zmodem.real 和 zmodem-frames 核对会话边界与帧 | 真正传输以平台专用回执为准 |
| 15 | H9 | frontendDiagnostics 与 Rust frontend_diagnostics 核对发布诊断 | 禁止回退到记录原始用户内容 |
| 16 | H13 | qa-zmodem-workflow 核对选择和汇总 | 缺平台回执保持未验证 |
| 17 | H6、H12、M9 | markdownIndex、markdownLinks、MarkdownBacklinks 核对路径身份、按需更新与跳转 | 取消过期任务，保留手动刷新 |
| 18 | H12 | externalFileChanges 验证重试期间输入和迟到读取 | 恢复以当前缓冲区为准，重开后不沿用旧决定 |
| 19 | M6 | importDocuments、pdf_import 核对名称冲突、大小和输出 | 保留已有文件，失败不发布部分内容 |
| 20 | H7、M5 | LiveWindow 核对还原、重复清理和主窗口卸载 | 保留原窗，系统剪贴板与窗口焦点逐平台验证 |
| 21 | H10、M7 | tabSurface、SessionTabFilters、TabOverview、WS-039 核对面板所有者 | 只在当前表面执行命令。AppKit 真实按键需独立证据 |
| 22 | M1 | craftSandboxEviction、workspaceViewer 核对可见及脏文档保护 | 无法安全重建时保持挂载 |
| 23 | H11、M4 | craftFrame、插件补丁和 TAOFFICE-096/193 验证焦点、选择器及广播 | 失败保留最近有效列表，保留文档修改 |
| 24 | M2 | taoAlertStore 核对稳定代表项与重复写入 | 保留现有持久化格式 |
| 25 | M3 | linux_startup、containment_linux 验证描述符枚举与失败路径 | 未在 GitHub 运行 Linux。旧内核和独立故障注入尚无对应回执 |
| 26 | M8 | openFile、ExplorerShell、fileLinks、FILE-OPEN-008/011、WS-097 验证宿主与终端路径 | 远程保留 SFTP，失败不越过用户显式方式 |

## 验证边界

保留独立 Code Editor 使用的 MarkdownPreview 和查找逻辑，直至共享编辑器覆盖其所有调用者。工作区文档使用嵌入式内容组件，独立 ViewerShell 继续承担独立窗口生命周期。旧快照只供迁移和回退。不同文档状态、未确认的导出或失败的草稿写入均不得作为安全释放编辑权的依据。

本记录不批准产品发布。平台回执、跨任务组合演练和旧版本回退实测需分别核对。浏览器、WebView 键盘桥、系统按键和原生菜单结果不可互相替代。
