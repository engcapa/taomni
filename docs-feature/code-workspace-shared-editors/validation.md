# 桌面修复与共享编辑器验证记录

对应[设计与验收清单](../desktop-fixes-and-shared-editors-design.md)。按设计中的 H、M、AC 编号追溯。单测、平台回执、未覆盖场景分别记录。以下编号指向用例或源文件，完整记录以运行批次中的用例摘要和结果为准。

## AC-27 验证范围与证据索引

2026-12-14 完成 main 合并。分支在 `05084c8b4` 纳入 `617050f5b`，后续快进至 `0e9d20132` 时文件树与 `c9362be4c` 相同。修复前的产品源摘要为 `522b7d2fd7d866ea990fa91b53eae2d5e89753425b95acb1aeb74c001f475365`。记事本修复后的产品源摘要为 `6eaf27c968b45ca1b57d75d4b14533216838309248bfde844e408758016521d3`。不同提交间的测试脚本、用例、运行器和签名包分别记录。

- [运行与回执](validation-runs.csv) 按 run 标识记录完整提交、平台、模式、运行器、原生二进制、回执及摘要。GitHub 的 origin 接在 `https://github.com/engcapa/taomni/actions/runs/` 后得到分片链接。本机 origin 是留存目录下的相对路径。分片及本机均按 `<run>/summary.json` 和 `<run>/runner_receipt.json` 核对。浏览器没有原生二进制。
- [用例与结果](validation-cases.csv) 按用例 ID 和 SHA-256 列出每次执行，使用 run 关联各平台的原始记录。合并统计按平台、模式、用例 ID 取最后一次执行。保留失败和修订前的记录。
- [签名模块](validation-modules.csv) 按构建提交和平台汇总原生安装记录中的包名、版本与 SHA-256。每个包的原始记录在用例目录下的 `*-package.json`。核心 API 版本为 1。
- §10.1 的补充回归在 `c69710c3e` 通过。四组 Vitest 分别为 31、31、33、48 项，Node ZMODEM 帧测试 1 项，Python 55 项。单测和下表的复查入口只证明其断言覆盖的行为。未关联平台回执的操作仍为未验证。

## 本机原生构建

Linux x86_64 使用 Release QA 应用 `com.taomni.app.qa`，隔离 Xvfb、Openbox、WebKitGTK 和软件 GL，设置 `WEBKIT_FORCE_COMPOSITING_MODE=1`。禁用 DMABUF 的对照环境无法读取 Office 画布。私有挂载命名空间排除未响应的外部 NTFS 挂载。SSH 仅监听回环地址。

| 运行目录 | 选择 | 通过数 | 失败记录 |
|---|---|---|---|
| run-20261214-131905-489494216 | 分组双 PDF | 0/1 | WS-ED-005 |
| run-20261214-132026-776446577 | ui-contract | 100/102 | TAOFFICE-065、100 |
| run-20261214-141330-912848631 | crash-regression | 44/45 | TAOFFICE-071 |
| run-20261214-144515-696370614 | 工作区、布局和文件打开 | 6/6 | 无 |
| run-20261214-144833-934927620 | OCR 调整及失败重放 | 4/5 | WS-ED-005 |
| run-20261214-145822-049745504 | 二次重放 | 2/2 | 无 |
| run-20261214-170813-085227935 | PDF 撤销、工作区及 Office | 4/5 | WS-ED-005 |
| run-20261214-171958-036519209 | 分组双 PDF | 1/1 | 无 |

前六批构建源为 `bf50b95af`，包含 main 的 QA 调整，后两批为 `c9362be4c` 加入待提交的 QA 调整。全部批次身份稳定，无跳过，去重后 154/154 有通过回执。WS-ED-005 在本机分屏期间多次出现 WebDriver 会话失效，错误提示页面崩溃或挂起。独立重跑核对两帧的组标识、屏幕位置和原文件摘要，Windows 和 macOS 原生分片也都通过。尚未定位本机会话中断原因。

### 记事本修复后

以下批次以 `c69710c3e` 为构建基线和签名模块来源，工作树包含随后提交为 `762099374` 的修复及用例。原生二进制 SHA-256 为 `b166cd403c4644a93f73f4eb2abb14cc916ea7430643f8a571771a7790fa8b2c`。记事本 57 项单测、类型检查、开发用例契约、用例审计及 `pnpm check:refactor` 均通过。

| 运行目录 | 选择 | 通过数 | 失败记录 |
|---|---|---|---|
| run-20261214-182016-237289691 | 分组双 PDF | 1/1 | 无 |
| run-20261214-182142-440087714 | ui-contract | 101/102 | TAOFFICE-188 第 64 步 WebDriver 会话失效 |
| run-20261214-191532-228270611 | crash-regression | 45/45 | 无 |
| run-20261214-194802-874433719 | 工作区、布局和文件打开 | 6/6 | 无 |
| run-20261214-195108-677421589 | TAOFFICE-188 PDF 草稿恢复 | 1/1 | 无 |

5 批均身份稳定，无跳过，154 个独立用例全部有通过记录。TAOFFICE-188 未修改用例或产品，独立重跑通过。单次重跑无法排除本机偶发的 WebDriver 中断。

## Windows 和 macOS

[完整批次 49231742085](https://github.com/engcapa/taomni/actions/runs/49231742085) 使用 `c9362be4c`，包括受影响用例、ui-contract 和 crash-regression。14 个分片逐一核对计划与实际用例 ID，无选择缺口。两端 ZMODEM 专项回执均通过。

| 平台 | browser | native release | 失败项 |
|---|---|---|---|
| Windows x64 | 137/139 | 152/152 | 浏览器 FILE-OPEN-052、TAOFFICE-101 |
| macOS arm64 | 137/139 | 150/151 | 浏览器 FILE-OPEN-052、TAOFFICE-089，原生 TAOFFICE-178 |

[精确复测 49253439695](https://github.com/engcapa/taomni/actions/runs/49253439695) 使用 `c69710c3e`，两端各 3/4 通过。Excel 恢复、Word 拆段与 PDF 撤销通过。FILE-OPEN-052 在两端浏览器仍失败。新增异常栈指向 React 开发版渲染记录递归访问跨域窗口。记事本面板原先接收整个 CodeMirror 视图，观察器持有宿主窗口。改为文档地图点击时读取主窗格，保留工作表沙箱和运行时异常断言。

[记事本复测 49280078336](https://github.com/engcapa/taomni/actions/runs/49280078336) 使用 `762099374`。两端浏览器各 139/140，FILE-OPEN-052 均通过。新增的 NP-004 在两端均发现浮动分离按钮拦截缩放重置。macOS 计算器签名任务被取消，依赖它的两个平台原生分片均未执行。索引仅列出该批次收到的 6 个浏览器分片。

### 浮动窗口控件与缩放

`f7fca2384` 按 UI-FND-08b、UI-ZOOM-01 为浮动分离及返回按钮预留右侧空间。保留 NP-004 的点击重置与浮动面板持久化断言。本机 `run-20261214-205152-290661441` 以 `762099374` 加上该修复构建，NP-109、UIC-004、UIC-006、WS-ED-002 均通过。记事本和 LiveWindow 单测 62 项通过，用例审计、开发契约、`pnpm check:refactor` 通过。

[完整复测 49290872652](https://github.com/engcapa/taomni/actions/runs/49290872652) 使用 `f7fca2384acc07cdf2cc6a98d600ca600ac4af54`，与本机专项产品源摘要 `054d51a0e8089f845bcfea5276a967a2d61f7bb1b3f8bc1aab80af17adb91560` 一致。选择 32 个分片，Windows 和 macOS 各 140 个浏览器用例，原生分别为 152 和 151 个用例。

截至北京时间 21:47，已收到本轮 20 个完整分片。Windows 原生 152/152，浏览器首轮 114/121。macOS 浏览器 99/99，原生尚无回执。两端 NP-004 均通过。未收到的分片和补跑均不计作成功。

- Windows 浏览器 [070](https://github.com/engcapa/taomni/actions/runs/49297311780) 已收到通过回执。[081、095、113](https://github.com/engcapa/taomni/actions/runs/49297496411) 和 [093、194、UIC-003](https://github.com/engcapa/taomni/actions/runs/49297860721) 采用单工作进程复测。
- GitHub 显示部分 macOS 分片被取消，改用 macOS 26 补跑浏览器[分片 3](https://github.com/engcapa/taomni/actions/runs/49298065202)、[分片 4](https://github.com/engcapa/taomni/actions/runs/49298909932) 和[原生分片 2、5](https://github.com/engcapa/taomni/actions/runs/49300134073)。各批次保持同一产品提交，具体结果以对应分片回执为准。

## 验收与回退

| AC | 审查项 | 复查入口及观察内容 | 失败时的处置或证据限制 |
|---|---|---|---|
| 01 | H5 | editorRouting、openFile、WS-ED-002/003 验证文本、配置、Markdown 及显式方式 | 保留用户关联和原宿主，逐入口验证 |
| 02 | H5 | mixedGroups、WS-054/056 验证组内顺序、布局切换、重启和终端 | 回到原组，保留旧树。完整四向拖放矩阵仍需独立记录 |
| 03 | H5、M5 | WorkspaceDocumentView、NotepadEditor.embedded 验证嵌入与焦点目标 | 分离失败归还原窗口。主题和字号端点需实机证据 |
| 04 | H5、M1 | documentSessions、workspaceViewer 验证写者、只读视图与同版本保存去重 | 所有者变化时取消决定，保留原草稿 |
| 05 | H5 | editorSwitch、viewerTabHost.workspace 验证编辑器切换和重命名 | 写入失败保留原编辑器 |
| 06 | H6 | markdownLinks、MD-911 验证跨文档标题定位 | 保留显式代码编辑器所需的独立预览路径 |
| 07 | M1、M4 | WorkspaceDocumentView、craftSandboxEviction 验证每组 PDF 容器与可见性 | WS-ED-005 覆盖两份不同 PDF 同屏及原件摘要。拖动、导出及页码保持尚需组合演练 |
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
| 27 | H1–H13、M1–M9 | 通过上述运行与用例索引核对平台回执和失败重放 | 组合演练与版本回退按下表单列 |

## §10.2 组合验证与回退

| 组合 | 已有的分项证据 | 尚未完成的连续操作 |
|---|---|---|
| 03、05、13、18 | WS-ED-002/003、备份和磁盘删除单测 | 双组清理备份后同文重输、外部删除重试与重启恢复 |
| 06、17、19、26 | MD-911、导入和索引单测 | 连续两次导入后跨文档导航、系统关联切换和无权限目录 |
| 07、12、20、22、23 | WS-ED-005、TAOFFICE-178、分离窗口单测 | 分离窗 PDF 与表格并排、取消分段导出、驱逐和返回焦点 |
| 08、21、24、26 | WS-039、标签归属和告警持久化单测 | 同账号双邮件、媒体、终端共存并重启，核对后台会话和写入次数 |
| 14、15、16、25 | ZMODEM 平台回执、诊断及文件描述符单测 | 同一隔离环境断线重连并清点敏感标记、子进程和继承描述符 |

旧版本回退未实测。回退前留存磁盘摘要、恢复候选和旧布局。迁移失败时恢复旧快照并核对写者数量，导出回执缺失时停用自动删页，备份去重异常时允许重复写，分离失败时保留原窗。

## 验证边界

保留独立 Code Editor 使用的 MarkdownPreview 和查找逻辑，直至共享编辑器覆盖其所有调用者。工作区文档使用嵌入式内容组件，独立 ViewerShell 继续承担独立窗口生命周期。旧快照只供迁移和回退。不同文档状态、未确认的导出或失败的草稿写入均不得作为安全释放编辑权的依据。

本记录不批准产品发布。平台回执、跨任务组合演练和旧版本回退实测需分别核对。浏览器、WebView 键盘桥、系统按键和原生菜单结果不可互相替代。
