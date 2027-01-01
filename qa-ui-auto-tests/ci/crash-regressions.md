# 崩溃专项回归

每次新功能开发、UI 重构和组件升级都要运行完整 `crash-regression` 集合，再运行本次功能及受影响的既有用例。专项不代替功能回归。失败、未执行、旧源码二进制和缺失报告都不能作为通过。

`qa-ui-auto-platforms.yml` 在产品 PR 上自动选择此 tag，覆盖三平台 browser/native。手动 `selected` / `impacted` 会合并此 tag；`smoke` 包含相同集合；`all` 包含全部用例。汇总检查在所有 scope 下都要求实际用例通过。GitHub 分支保护是否要求这个 check 由仓库管理员配置，workflow 自身会在失败时返回失败。

| 用例 | 保护的状态与结果 | 模式 |
| --- | --- | --- |
| TC-BV2-PUBLIC-002/003 | 高德地图与阿里云的 CEF 子框架崩溃回归。每站独立验证签名包、主文档、真实画面、关闭及租约释放。需要显式授权公网和本平台签名引擎。默认回归缺少该条件时逐平台列出缺口，点名用例时直接拒绝不可执行的计划。 | native/release |
| TC-BROWSER-008 | 本地 HTML 迁入浏览器后，验证预览、源码保存、批量关闭取消和切换代理时的草稿保留 | browser/native |
| TC-NATIVE-CORE-001 | 基座 WebView 验证 WebAssembly 字节码，真实本地 PTY 返回命令输出 | native |
| TC-WS-038 | 原始隐藏编辑器恢复崩溃路径；活动终端、草稿、Project/Documentation 及侧栏偏好保留 | browser/native |
| TC-WS-039 | 真实嵌套面板、编辑器内部分屏、隐藏／显示、resize、工具 tab 关闭及 reload；dirty 内容保留 | browser/native |
| TC-MODULES-102 | 安装 MFA 时验证 Home、Tools 与 Sessions 切换后的 MFA 标签命中和设置标签关闭 | browser/native |
| TC-TAOFFICE-001 | 缺少 Project 模块时，MPP 与 MSPDI 文件各有占位页。重复打开激活已有标签，用户可从占位页进入模块商店。 | browser/native |
| TC-TAOFFICE-033 | PDF 批注、旋转、前后移动、移除和撤销后另存副本，保留原件 | browser |
| TC-TAOFFICE-034 | 用签名 PDF 模块和系统保存对话框写入副本，重开后核对旋转、页数及已保存便笺 | native/release |
| TC-TAOFFICE-059/060 | PPT、ODP 离线导入、PPTX 副本另存和原件校验 | browser、native/release |
| TC-TAOFFICE-039/040 | 两页 PPTX 渲染、文本修改、关闭焦点、签名安装和另存重开 | browser、native/release |
| TC-TAOFFICE-068/069 | 版式选择焦点、缩略图新增、复制、删除、撤销，以及签名模块的页序和备注保存重开 | browser、native/release |
| TC-TAOFFICE-070/071 | Word 页内文本框组合输入、正文选区恢复，以及正文与页眉文本框签名包保存和重开 | browser、native/release |
| TC-TAOFFICE-057/058 | Visio 简单形状编辑、无效编辑反馈、另存与重开 | browser、native/release |
| TC-TAOFFICE-041/042 | VSDX/VSD 渲染、跨页查找、坏文件重试与 SVG 导出 | browser、native/release |
| TC-TAOFFICE-120/121 | VSDX/VSD 的可编辑 draw.io 导出，核对页面、分组、粘连端点、折点及签名模块的另存取消和磁盘回读 | browser、native/release |
| TC-TAOFFICE-122/123 | 打开并编辑普通 XML 和压缩页的 draw.io 图形，核对撤销、重做、样式、连接和另存回读 | browser、native/release |
| TC-TAOFFICE-043/044 | 视频裁剪、缩放、下载 WebM 与旧格式播放器的恢复操作 | browser |
| TC-TAOFFICE-045/046 | 签名模块转码旧格式并实际播放、裁剪输出 MP4 和通过系统对话框保存重开 | native/release |
| TC-TAOFFICE-047/048 | HEIC、PSD、DNG 缩略图，坏文件重试和签名图片模块启用、关闭与重开 | browser、native/release |
| TC-TAOFFICE-049/050 | XLS、XLSB、ODS 只读工作表、缓存公式、坏文件恢复与原始字节校验 | browser、native/release |
| TC-TAOFFICE-203 | 签名 GridCraft 冷打开与关闭重开，核对工作表画布内容、运行时错误和原件摘要 | native/release |
| TC-TAOFFICE-053/054 | DOC、ODT、RTF 离线转换、坏文件恢复、只读预览和 DOCX 保存重开 | browser、native/release |
| TC-TAOFFICE-009 | gzip TAR 的筛选焦点、只读预览、原始文件和解压字节，以及异常归档的错误反馈 | browser/native |
| TC-TAOFFICE-051/052 | 提取进度、取消、查看器重开、应用重启后恢复以及完整结果原子发布 | browser/native |
| TC-WS-045 | 空工作区从 Tools/Home 进入；折叠／展开、Sessions 导航切换；只保留一个编辑器运行时 | browser/native |
| TC-WS-051 | 工作区文件／终端混合布局及过滤；实际 PTY 输出、同一个终端、原生磁盘保存校验 | native |
| TC-WS-052 | 四个独立 dirty buffer；工具栏直接 Grid、Split/Grid/Single 连续切换；面板文件映射及跨模式返回 | browser/native |
| TC-WS-053 | 0/1/2/3 文件边界；网格关闭文件；内外两套分屏入口交替；无多余面板、dirty 保留 | browser/native |
| TC-WS-054 | QA release WebView 四真实文件布局；保存后的独立磁盘 SHA-256；冷启动及重新分屏 | native/release |
| TC-WS-055 | Sessions 空／单／四面板，关闭至空再新建；工作区混合布局及 dirty 保留；browser 本地终端不可用的错误状态也可正常操作布局 | browser |
| TC-WS-056 | 与 TC-WS-055 对应的真实 PTY：就绪后执行命令，布局后逐个检查独立输出再关闭，清空后新建执行；返回工作区原输出保留且可继续执行 | native |
| TC-WS-057 | Default Workspace 恢复 Compact 模式；Home 形状目录中浏览压缩路径与真实文件，AppData 保持折叠，导航／reload／切换视图后内容和展开状态保留；hook 回归另断言扫描范围、并发、重试及迟到响应 | browser/native |
| TC-IDE-C8-08 | 已挂载编辑器从 Actions 打开 Code Style 设置；关闭后重开仍有方案修改，dirty 正文保留且可继续输入，保护条件 Hooks 崩溃路径 | browser |
| TC-MOBILE-012 | 带登录 Cookie 的反向代理返回 HTML／不完整 JSON／登录跳转时，不保存坏配对或进入 `:undefined`；畸形会话列表不白屏，重新登录可恢复 | browser |
| TC-MOBILE-013 | 与 TC-MOBILE-012 对应的真实 Settings listener 与内嵌 mobile bundle；网关配对、真实 PTY／桌面 pane／独立磁盘 marker、释放与停止服务生命周期 | native/release |
| TC-FILE-OPEN-001 | Explorer 打开独立 Tao Notepad、标签页去重、保存字节、关闭后自动保留并恢复草稿 | browser |
| TC-FILE-OPEN-002 | 真实磁盘保存/冲突/diff/恢复、大文件分块及错误重试 | native |
| TC-FILE-OPEN-003 | SVG 净化和代码/渲染/分栏切换、原始源码保存 | browser/native |
| TC-FILE-OPEN-004 | Markdown 实时/源码/分栏、表格/图片粘贴/操作与导出生命周期 | browser |
| TC-FILE-OPEN-005 | HTML 协议与本地资源、隔离/网络策略、设备/源码/控制台生命周期 | browser/native |
| TC-FILE-OPEN-006 | 工作区文件入口去重、全局文件设置持久化与恢复默认 | browser/native |
| TC-FILE-OPEN-007 | Native Markdown 粘贴系统图片、真实导出、取消和占位符保留源码 | native |
| TC-FILE-OPEN-008 | AI 路径、Git 预览、SFTP 和终端链接走共享文件打开入口 | browser/native |
| TC-FILE-OPEN-009 | Native HTML 预览代理、路径隔离与关闭取消 | native |
| TC-FILE-OPEN-010 | HTML 沙箱外链确认和脚本策略 | browser/native |
| TC-FILE-OPEN-011 | 原生本地终端通过修饰键点击打开并去重真实文件 | native |
| TC-FILE-OPEN-012 | 光栅图像变换、剪贴板像素、相邻文件导航和大小限制 | browser/native |
| TC-FILE-OPEN-013 | Markdown Live 默认只读、显式编辑、split 实际拖拽、独立 Mermaid 主题与目录选项；切换后正文保持 | browser/native |
| TC-EXPLORER-013 | 新建 Markdown/HTML/SVG/JSON/TypeScript，进入实际编辑器、保存与关闭重开；独立文件字节和代码工作区 reload 恢复 | browser/native |
| TC-EXPLORER-024 | 系统打开文件时，主窗口激活文档并保留同目录多选，失效路径不阻塞其他文件 | browser、Linux/Windows native |
| TC-EXPLORER-026 | 应用已运行时再次通过系统打开文件，按 profile 复用已有实例并打开文档与目录标签 | Linux/Windows native |
| TC-FILE-OPEN-041 | Live 表格格式与 Split 一致，源码编辑、Tab、Undo 和 Redo 后格式及邻居保留，覆盖完整 GFM 保存重开、受控图片及 HTML 清理 | browser/native |
| TC-FILE-OPEN-049 | Mail 附件只读打开、实际文件内容、去重和最终关闭清理，依赖 Mail 模块 | browser/native |
| TC-TAO-HOME-002 | Tao Messages 原生 IPC、慢流停止后的真实网络关闭、多轮顺序、reload 历史及三种代理路径 | native/release |

模块化发布在 GitHub Runner 执行核心和完整模块两套集合。核心集合的
`not_applicable` 记录依赖外部模块的用例。Mobile 位于基座，两个集合均执行
TC-MOBILE-012 和 TC-MOBILE-013。工作流输入见 [Hosted QA](README.md#trigger-and-select)。

本地使用隔离的 QA 配置和测试桌面，不清理个人配置。保持 native 串行、全部本地测试 worker 总数不超过 2。下列命令应通过 `background_job.py` 启动，native 使用匹配当前源码的 QA release 二进制：

```sh
export PYTHONPATH=.agents/skills/qa-ui-auto/scripts
python -m qa_ui_auto run --mode browser --config /path/to/browser.yaml --tag crash-regression --workers 2 --require-pass
# browser 结束后，在独立 native 桌面运行：
python -m qa_ui_auto run --mode native --config /path/to/native-release.yaml --tag crash-regression --workers 1 --require-pass
```

检查所选 ID、每一步真实结果、`runtime-errors.jsonl`、原始 receipt、源码／runner／case／二进制身份。保留失败原件；更新 case 后必须重跑该 case。截图用于诊断，不能单独证明无崩溃或内容完整。

## 2026-10-27 四文件布局事故复盘

用户使用 QA release，工作区工具栏布局操作触发 `undefined is not an object (evaluating 'e[1].id')`。对应 `useWorkspaceHostCanvas` 在执行 Unsplit/Split 后继续读取原来的 Zustand 不可变快照。直接四文件 Grid 会访问不存在的 `pair[1]`；从已有 Split 进入 Grid 也可能使用被合并删除的 leaf ID，静默显示 3 个面板。

此前 TC-WS-039 验证的是编辑器内部 Split；TC-WS-018 只有两文件，TC-WS-051 只有一文件与一终端。它们都未进入四文件 Grid 分支，已有运行时错误监控没有被触发。用例通过只证明被执行的路径，不能证明该功能的所有状态安全。测试设计漏掉文件数量和前后布局状态的组合，验收时也没有核对实际进入的分支；这是本次遗漏的原因。

修复前以真实 store hook、browser 及匹配旧源码的 QA release 各自复现并保留失败；修复后从当前 store 读取每次布局操作的结果。新增用例验证面板数量、每个面板的实际选中文件、dirty 内容、恢复及磁盘结果，防止只检测异常文字却漏掉错误布局。

以后每个用户报告的崩溃必须留下可复现的专项用例，纳入此 tag。涉及新的状态、异步边界、入口或组件时，先扩充专项断言，再运行整组和受影响功能回归；不能通过 optional chaining、吞错、删除断言或缩减选择范围掩盖失败。
