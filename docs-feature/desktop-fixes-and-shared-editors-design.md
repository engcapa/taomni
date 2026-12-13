# Taomni 桌面回归修复与 Code Workspace 共享编辑器开发计划

**2026-12-13 · 方案与开发计划**　基线为 `main@7e28d24fba7858e7cafe247c410bdc36e0f1b36a`。覆盖 Windows、macOS、Linux 桌面应用。工作区方案已定，修复任务可按下表启动。文中的复现记录来自审查阶段，所有修复、产品验收及发布证据均待执行。

[审查清单](#review) · [实施顺序](#delivery) · [工作区体验](#experience) · [打开规则](#routing) · [共享契约](#architecture) · [布局迁移](#migration) · [工作区任务](#plan) · [工作区验收](#test-cases) · [数据与会话保护](#safety-fixes) · [CI](#t16) · [编辑与窗口](#desktop-fixes) · [稳定性与桌面工作流](#stability-fixes) · [整体验收](#integration)

**两条工作线**　优先处理误写原件、漏备份、跨会话发送、敏感日志等风险。与此同时，Code Workspace 让同一组里的代码、配置、Markdown 和 TaOffice 文档复用各自编辑器，支持任意嵌套的左右和上下分屏。紧急修复能独立交付，无须等混合编辑器改造完成。

<a id="review"></a>
## 审查清单与证据边界

原审查区间 `ec66983bc..dfa9d6ea3` 覆盖 #967–#973。#974 合并后的基线与区间终点 Git 树相同。保留报告原编号 H1–H13、M1–M9 以便追踪。排期按风险和依赖调整。复合问题按子项分配，H5 采用已确认的共享编辑器方案。

| 原编号 | 核实结果与实际边界 | 实施任务 | 验收与验证 |
|---|---|---|---|
| H1 | 已复现导出失败后点重试请求写原件。只读横幅已有关闭按钮 | [TASK-12](#t12) | AC-12 / V-12 |
| H2 | 已复现两个不同建议名生成同样的桌面元数据。重用已存在目标时才会冲突 | [TASK-12](#t12) | AC-12 / V-12 |
| H3 | 锁定上游会切回原文档执行删页。提取结果可能没有宿主保存回执，需验证最终文件和页数 | [TASK-12](#t12) | AC-12 / V-12 |
| H4 | 已复现清理后漏写、迟到完成污染缓存。内存保留有代码依据，实际丢失范围取决于其他恢复渠道 | [TASK-13](#t13) | AC-13 / V-13 |
| H5 | 有效工作区 ID 下打开内部查看器，无 ID 时可能转独立 Notepad。统一各入口和编辑器组，保留文本分流 | [TASK-02、04、05](#plan) | AC-01、02、05 / V-01、02、05 |
| H6 | 已复现相对键查不到反向链接、子目录拒绝访问中止扫描。大仓卡顿程度待测 | [TASK-17](#t17)、TASK-06 | AC-17 / V-17 |
| H7 | 非空白 URL 放行、子窗配置和重载清理缺口已确认。正常退出会调用 `app.exit(0)`，遗留窗口需按路径实测 | [TASK-20](#t20) | AC-20 / V-20 |
| H8 | 真实协议库配虚拟时钟确认断线后仍发帧，重连到真实 SSH 后的表现待验证 | [TASK-14](#t14) | AC-14 / V-14 |
| H9 | 已复现拒绝对象明文进入 IPC、部分路径和 URL 未遮蔽。标准正斜杠 `/Users/` 已命中 | [TASK-15](#t15) | AC-15 / V-15 |
| H10 | 已复现从 Tools 选择工具卡返回 Sessions，起点为 Sessions 时能进入 Tools。媒体保存命令空缺已复现 | [TASK-21](#t21) | AC-21 / V-21 |
| H11 | 原始按键过滤缺少焦点检查。Backstage 持续累积步数尚未证实 | [TASK-23](#t23) | AC-23 / V-23 |
| H12 | 已复现删除重试期间输入吞告警、UNC 越根和错误编码异常。非 Markdown 及松散文件导航另有路径缺口 | [TASK-17](#t17)、[TASK-18](#t18) | AC-17、18 / V-17、18 |
| H13 | 工作流矩阵、runner 和汇总缺口成立。`test:tools` 已含帧测试通配符 | [TASK-16](#t16) | AC-16 / V-16 |
| M1 | 已复现驱逐后编辑权转移，解锁、恢复弹窗、导出及激活顺序需专测 | [TASK-22](#t22)、TASK-07 | AC-22 / V-22 |
| M2 | 已复现同账号多标签跨秒重写和同秒字段漏检。两个记录入口仍在 | [TASK-24](#t24) | AC-24 / V-24 |
| M3 | Linux 测试进程误关 FD、已删除字体和旧内核回退有代码依据，发生率和耗时待测 | [TASK-25](#t25) | AC-25 / V-25 |
| M4 | DeckCraft 重复请求已复现。GridCraft 焦点与广播错误、PDF 队列取消分别处理 | [TASK-23](#t23)、[TASK-12](#t12) | AC-23、12 / V-23、12 |
| M5 | 双层分离、样式重建及跨窗 Portal 有代码依据。实际遮挡、闪屏和异常资源泄漏待测 | [TASK-20](#t20)、TASK-04 | AC-20 / V-20 |
| M6 | 已复现 URL 过滤和部分文件名误判。重名、图片与 PDF 容量边界需加固 | [TASK-19](#t19) | AC-19 / V-19 |
| M7 | 已复现复制工具占位项串台和空 Sessions 恢复旧折叠值。隐藏项关闭按命令和真实键位分别核实 | [TASK-21](#t21) | AC-21 / V-21 |
| M8 | 已复现 Explorer 覆盖系统默认。终端回调、Git、文件链接及冲突框生命周期分开验收 | [TASK-26](#t26)、[TASK-14](#t14) | AC-26、14 / V-26、14 |
| M9 | 路径比较、Notes 跳转序号和 `.mdown` 漏处理有源码依据 | [TASK-17](#t17) | AC-17 / V-17 |

**改前记录**　Windows，Node 22.22.0、pnpm 10.30.1。审查时执行变更涉及的 26 个 Vitest 文件共 175 例通过，四组 Python 单元测试 57 通过、2 跳过（Windows 符号链接权限、X11 激活）。`node --test scripts/zmodem-frames.test.mjs` 在已应用补丁的依赖上通过。24 个临时 Vitest 断言和 5 个抽取 Rust 脱敏函数的检查用于判别当前行为，临时文件已清理。没有全量 Rust、浏览器、原生或真实 SSH 验收结论。各任务先将失败场景转成仓库内的永久回归测试，在基线记录失败，再按目标行为验证修复。未复现的影响先测量，保留反证。

<a id="delivery"></a>
## 实施顺序和交接

| 批次 | 可交付内容 | 依赖及退出条件 |
|---|---|---|
| 先行 | TASK-01 建立工作区基线，TASK-16 修 CI。TASK-12 至 15、18 可同时开始 | 先隔离测试数据、补失败断言。PDF、备份、传输、诊断和删除告警按各自改动独立提交。真实传输结果需由修正后的 CI 汇总。 |
| 第二批 | TASK-17、19 负责 Markdown，TASK-20、21 负责窗口和导航，TASK-22、23 负责 Craft | 可先在现有宿主上修复。共享文件一处改动只交一个任务维护。TASK-22 接入 TASK-12 的导出忙碌状态，TASK-20 将窗口边界提供给 TASK-04。 |
| 第三批 | TASK-24、25、26 负责告警、Linux 和 Explorer / Terminal | 可以独立提前。TASK-26 与 TASK-02 共同维护打开策略测试，TASK-14 独占 ZMODEM 会话改动。 |
| 工作区集成 | 按 [§5](#plan) 推进 TASK-02 至 11 | TASK-03 复用 13、18，TASK-06 复用 17、19，TASK-07 复用 12、22、23，TASK-08 复用 20、21。前置接口可用后即可开发，删除旧路径前须通过对应回归。 |
| 收尾 | [TASK-27](#integration) 汇总受影响范围、回退演练和各平台证据 | 每批变更单独验收，合并后的同一源提交再做集成验证。保留向前兼容能力，禁止依靠回退到已知会误写或泄露的路径恢复服务。 |

§1–6 保留共享编辑器原有编号。§7–9 说明各修复的触发条件、改动文件、状态所有者、失败路径和回归动作。§10 适用于两条工作线。所有 TASK 均为计划，修复交付须有对应 AC 结果及 V 证据。

<a id="experience"></a>
## 1. 最终体验与决策

在项目 `atlas` 中，用户先打开 `main.ts` 和 `CHANGELOG.md`，在右侧打开 `package.json`，再把两个组分别上下拆分，放入 `README.md` 和 `docs/guide.pdf`。四个窗格同时可见。编辑 JSON 后，从 PDF 回到 JSON，光标、选择、撤销历史和未保存标记都还在。此时按保存只写入 `package.json`。

![混合编辑器组示意。左上为代码与 Markdown 标签，右上为活动的 Tao Notepad，左下为 Markdown 预览，右下为 TaOffice PDF。](code-workspace-shared-editors/mixed-groups-v1.drawio.png)

[打开或用 draw.io 编辑示意图 v1](code-workspace-shared-editors/mixed-groups-v1.drawio.png)。图中窗口为 1440 × 900，蓝框标出当前组，圆点表示修改尚未保存。四格仅为一个布局实例。该图记录已选定的分组和嵌入方式，具体外观遵循现有主题与控件规范。

### 1.1 决策记录

| ID | 决定、理由和代价 | 状态与来源 | 追踪 |
|---|---|---|---|
| DEC-01 | 采用方案 B。复用完整编辑能力，由宿主裁剪菜单、工具栏、状态栏。完整嵌入独立窗口会重复导航，只共享引擎又会重复实现文件操作。 | 用户已定，12 月 13 日方案 B 答复 | AC-03 · TASK-05 · V-03 |
| DEC-02 | `text` 默认交给 Tao Notepad。配置文件可显式用 Code Editor 打开，格式化、校验、补全按格式逐步提供，避免为每种配置维护专用编辑器。 | 用户已定，同日接受配置文件建议 | AC-01、AC-05 · TASK-02、TASK-05、TASK-10 · V-01、V-05、V-10 |
| DEC-03 | 代码、文本、Markdown、TaOffice 可进同一组，也可向四个方向拆分后混排。各类型共用标签操作，宿主需协调多个编辑器的焦点和生命周期。 | 用户已定，同日确认同组、左右、上下和任意组合，见图 v1 | AC-02、AC-07 · TASK-04、TASK-07 · V-02、V-07 |
| DEC-04 | 复用已有递归布局树。平台保留工作区及非文档页，组内文档只维护一份标签顺序。旧平台文件条目保留兼容投影，增加迁移工作，避免两处独立排序和关闭。 | 工程设计，依据现有树和平台同步关系 | AC-02、AC-09 · TASK-04、TASK-09 · V-02、V-09 |
| DEC-05 | 编辑权跟随文档会话。多视图能力由编辑器声明，无法安全共享的模块提供只读副本或定位原视图。移动标签保留原编辑权。 | 工程设计，依据模块租约、草稿与沙箱限制 | AC-04、AC-07、AC-08 · TASK-03、TASK-07、TASK-08 · V-04、V-07、V-08 |
| DEC-06 | PDF 导出按批次确认。取消、失败或离开该文档后停止后续选择框，保留已导出部分。仅完整落盘且原版本未变时允许自动删页。 | 工程建议，优先保护原件。需修改旧队列测试，缺少成功回执时只提供纯导出 | [TASK-12](#t12) · AC-12 / V-12 |
| DEC-07 | 反向链接按需建索引并按变更更新。无法完整读取时显示覆盖范围和刷新入口，避免定时全仓遍历。 | 工程建议，无变更通知的目录需手动刷新 | [TASK-17](#t17) · AC-17 / V-17 |
| DEC-08 | 仅允许可追溯到主窗的分离请求创建子窗，原生层负责异常回收。 | 工程建议，须在三个 WebView 上核验关闭和还原路径 | [TASK-20](#t20) · AC-20 / V-20 |
| DEC-09 | Explorer 遵守用户的默认打开方式，工作区内按文档类型嵌入。终端本地路径保留右键打开。 | 工程建议，沿用文件打开设计中的用户偏好，按入口区分宿主 | [TASK-26](#t26) · AC-26 / V-26 |

本方案修订 #972 审查中 H5 的处理方向。保留文件树向共享编辑器分流的意图，消除不同入口创建不同编辑状态的问题。H6、H12 的导航与磁盘变化保护先在原入口修复，再由混合组复用。独立 Office 导出和 Explorer 打开偏好分别见 [TASK-12](#t12) 与 [TASK-26](#t26)。

### 1.2 现状与需要收敛的路径

以下为基线源码事实。后文标注“拟新增”的接口、任务和测试均为实现目标。

| 基线位置 | 当前行为及影响 |
|---|---|
| [文件树](../src/components/editor/workspace/hooks/useWorkspaceTreeOpening.ts#L96)、[外部文件](../src/components/editor/workspace/useWorkspaceFileActions.ts#L205)、[打开服务](../src/lib/openFile/index.ts#L146) | 非 `source` 转交共享服务，在有效工作区创建 `viewer`。缺少宿主 ID 时普通文本可能进入独立 Notepad。分流早于 IDE 的预览、目标组及拆分处理。 |
| [Go to File](../src/components/editor/workspace/useWorkspaceNavigation.ts#L179)、[搜索](../src/components/editor/workspace/hooks/useWorkspaceSearchNavigation.ts)、[Git 与查看器](../src/components/workspace/WorkspaceMainPanel.tsx#L133) | 前两者调用 IDE 的 `openFile(ref)`，Git 也能直接进入平台文件路径。相同路径存在绕过分类、另建缓冲区的机会。 |
| [平台同步](../src/components/workspace/useWorkspaceCodeHost.ts)、[平台标签](../src/stores/workspacePlatformTabActions.ts)、[布局节点](../src/components/editor/workspace/layoutTree/types.ts) | 平台区分 `file/code/viewer`，IDE 另有递归分组、预览和固定项。`openViewerTab` 只查找平台查看器，无法表达目标组。 |
| [ViewerShell](../src/components/viewer/ViewerShell.tsx)、[Notepad 宿主](../src/lib/notepad/host/viewerTabHost.ts)、[共享文档](../src/stores/documentStore.ts) | 已接入 Notepad、Markdown 和模块文档，Notepad 已认识 workspace。当前窗口包装、最后一个宿主释放、文档列表与保存仍依赖旧标签结构。 |
| [IDE 预览](../src/components/editor/workspace/MarkdownPreview.tsx#L152)、[共享 Markdown](../src/components/viewer/markdown/MarkdownEditor.tsx)、[索引](../src/lib/markdownIndex.ts#L50) | IDE 把根相对路径传给按绝对路径查询的反向链接组件。独立预览、链接跳转和搜索适配存在两条维护路径。 |
| [模块编辑权](../src/components/viewer/useModuleDocumentEditOwner.ts)、[沙箱驱逐](../src/components/viewer/craftSandboxEviction.ts)、[PDF 画布](../src-tauri/plugins/taoffice-pdf/renderer/pdfWorkspace.js) | 当前编辑权与挂载次序相关。PDF 的同一共享画布一次选中一个文档。分屏实现必须验证多个可见文档同时呈现，避免后台卸载改变编辑权。 |

§1–6 聚焦 Code Workspace 的文档展示、命令和生命周期，沿用[文件打开与预览](file-open-preview-design.md)、[Tao Notepad 详细设计](notepad-2plus/taomni-notepad-detailed-design.md) 和[工作区平台设计](workspace-platform-redesign-design.md) 的数据保护约定。跨宿主的修复和回归范围见 §7–9。

<a id="routing"></a>
## 2. 统一打开规则

### 2.1 分类与显式选择

复用 [classifyFile](../src/lib/openFile/classifyFile.ts)、[documentProvider](../src/lib/openFile/documentProvider.ts) 及现有文件格式清单。下表列代表样本。新增文件格式只在公共分类和提供方注册处维护。

| 文件或条件 | 默认处理 | 例外和验证重点 |
|---|---|---|
| `source`，如 TS、Java、Rust、Python、Makefile | Code Editor | 保留 LSP、诊断、补全、重构、断点、书签和历史。库源码继续走原只读路径。 |
| `text`，如 TXT、LOG、INI、JSON/JSONC、YAML、TOML、普通 XML、.env、.gitignore、无扩展名 README/LICENSE | Tao Notepad | `package.json`、`Cargo.toml`、`pom.xml` 等可选“用 Code Editor 打开”。保留编码、BOM、换行与大文件策略。 |
| `.md`、`.markdown`、`.mdown` | 共享 MarkdownEditor | 保留源码、实时、分栏、预览、搜索、导出、图表、标题和反向链接。源码展示仍由 Markdown 编辑器管理。 |
| CSV、TSV | 延续现有表格预览 | 原始文本编辑用 Tao Notepad。检测到文本草稿或脏编辑时优先恢复文本，禁止预览覆盖。 |
| Word、Excel、PPT、PDF、Visio、Project 及已支持的图片/视频 | 由格式、内容识别和可用模块选择 TaOffice 提供方 | 只把识别出的 Project XML 交给 Project。遵守只读、大小、转换另存和模块启用条件。模块缺失时给出安装或启用入口并可重试。 |
| HTML、SVG、无模块接管的受支持图片、归档 | 共享专用查看器 | 延用隔离、只读和打开源码规则。无法识别的二进制给出原因和允许的打开方式，禁止送入可写文本编辑器。 |

1. 先确定请求来源、宿主、根目录、路径和读写权限。工作区身份找不到时留在原窗口提示“工作区已关闭或不可用”，并取消过期请求。主动从 Explorer、Notes、独立文档页打开仍遵循各自宿主约定。
2. 先查现有会话和待恢复草稿，再应用本次明确选择、有效的会话内选择、默认分类。普通工作区打开保留项目上下文。“用系统应用打开”只响应显式请求，禁止将不受支持的格式静默转给系统。
3. “打开方式 → Code Editor”只对能安全读为文本的文件开放。选择仅影响当前文档会话，恢复相应标签时保留，不改全局扩展名关联。已有的 `mode: "source"` 在打开服务表示以文本查看源码，不能借此表示 IDE。新增内部 `editor` 字段区分两者。
4. 切换编辑器优先接入同一文本模型。无法无损移交时，先提示保存并切换、另存为或取消。仅在保存成功、版本仍匹配、新视图准备好后切换，失败保留原视图和修改。另存副本不能自动清除原文档的脏标。没有编辑权、超限或受保护的源不能借切换提升权限。

### 2.2 各入口如何落到同一组

| 来源 | 打开意图与定位 | 必须保留的行为 |
|---|---|---|
| 项目树单击、双击、回车、新建、拖入、打开外部文件 | 单击按既有策略预览，双击、回车及新建落正式标签。指定目标组时在该组打开 | 每组最多一个预览。编辑、固定、双击转正式。只替换干净且无进行中操作的预览。 |
| Go to File、最近文件、导航前进后退、重新打开关闭项 | Go to File 用正式标签，历史恢复记录的组和位置，原组已消失才回退到当前组 | 保留原来的正式/预览语义。跳转不重复压入相同历史，不重新打开已存在的同组标签。 |
| 全局搜索、查找结果、终端路径、Git 工作树文件 | 传递文件身份、行列、选区和预览意图，等待编辑器可定位 | 搜索中的未保存内容来自当前会话。Git 历史版本、Diff、库源码以带版本的独立只读身份展示。 |
| Markdown 相对链接、反向链接、失效链接列表 | 标题或行定位到目标文件，普通相对文件同样走公共路由 | 外链沿用现有受控入口。Notes 内部 ID 交给 Notes。失效链接能回到引用所在行。 |
| 平台初始文件、重启恢复、模块“打开” | 恢复原工作区和目标组，模块创建或打开的新文件也在当前组登记 | 后台恢复不能覆盖用户后续选择。单独的 Explorer、独立 Notepad 和 TaOffice 窗口继续使用原宿主。 |

一次普通打开优先复用目标组已有视图。未指定目标组时，先查当前组，再查工作区内最近激活的已有视图。用户明确要求新分屏或复制视图时才建立第二个视图。重复点击进行中的同一打开请求合并读取，最终定位服从最新有效意图。

<a id="architecture"></a>
## 3. 技术方案

### 3.1 一次打开、一个内容状态、多个视图

以 `src/lib/openFile/` 的公共分类器和宿主适配器为入口。在 `src/components/editor/workspace/` 维护混合编辑器组。公共库只接收类型和回调，避免从公共库反向导入工作区 UI。所有契约均为拟新增的前端内部契约，复用已有 IPC、模块注册、编辑租约和写入校验。

| 层 | 权威状态与职责 | 禁止出现的第二份状态 |
|---|---|---|
| 平台工作区 | `workspaceId`、项目根、当前工作区、工具和会话页。用 `workspaceEditorInstanceId` 找到 IDE 实例 | 平台文件项只投影组内文档及最近使用的视图。文档只显示一层可交互标签，禁止再渲染同路径的独立 `viewer` 面板。 |
| 编辑器组 | `layoutTreeV2`、`editorGroups`、活动组。各组有顺序、活动项、固定项和预览项 | 平台同步和工作区内部标签切换通过同一事务更新。非文档页选中期间后台事件不得夺回平台焦点。 |
| 文档会话 | 按 `docKey` 登记当前内容所有者、版本、磁盘基线、编辑权、保存队列、草稿和视图引用 | 代码复用现有 IDE 缓冲区，普通文本和 Markdown 复用 `documentStore`，Office 由模块和原生租约管理。注册表只保存引用、能力和订阅，不复制大文本或二进制。 |
| 组内视图 | `viewId`、`groupId`、渲染器、选区、滚动、折叠、预览模式、页码和焦点返回点 | 同文档多视图共享修改、脏标和内容撤销历史。每个视图独立定位，关闭或移动一个视图不丢失其他视图的状态。 |

**身份约定**　根内文件保留 `CodeWorkspaceFileRef` 和根相对路径供树、LSP 和现有历史使用。先根据真实根解析绝对路径，再经 `explorerCanonicalPath` 和 `documentPathKey` 得到本地内容键。保留大小写原文用于显示。Windows 处理盘符、UNC、长路径，Unix 保留路径大小写。根重叠、符号链接和松散文件按解析后身份合并。路径暂不可解析时保留原引用及错误，重试前禁止另建可写会话。路径规范化不能判定硬链接或跨进程所有权，写入仍须依赖原生基线和租约校验。未命名文档沿用 `untitled:`，Notes、历史版本、临时附件按提供方与来源隔离，保留只读和清理约束。

**组内键**　既有 `fileKey(ref)` 继续服务代码组件。混合组元数据通过 `entryKey → { ref, docKey, editor, provider? }` 找到会话。相同文档在同一组只有一个条目。跨组复用内容键，以 `groupId + entryKey` 查当前视图，移动时保持稳定的 `viewId`。保留 `openOrder/activeKey/previewKey/pinnedKeys`，树叶的 `openFileKeys/activeKey` 与组一起提交。需要代码的命令显式取代码适配器，禁止给 PDF 等格式制造空的 `OpenFileState`。

### 3.2 打开与编辑契约

拟在 `src/lib/openFile/editorRouting.ts` 定义请求与解析结果，在工作区 `documents/` 下实现分发。现有全局 `openFile` 签名和返回值由适配层保留。类型节选用于明确接口边界。

```ts
type EditorKind = "code" | "notepad" | "markdown" | "module" | "table" | "image" | "html" | "archive";
type Location =
  | { kind: "text"; line: number; column: number; endLine?: number; endColumn?: number }
  | { kind: "heading"; fragment: string }
  | { kind: "page"; page: number };

interface WorkspaceOpenRequest {
  workspaceId: string;
  workspaceInstanceId: string;
  target: CodeWorkspaceFileRef | { kind: "absolute"; path: string };
  origin: "tree" | "new" | "picker" | "drop" | "goto" | "search" | "git" | "terminal"
    | "link" | "history" | "restore" | "module" | "initial";
  editor?: EditorKind;
  groupId?: string;
  split?: "left" | "right" | "up" | "down";
  preview?: boolean;
  location?: Location;
  readOnlyReason?: string;
  signal?: AbortSignal;
}

type OpenOutcome =
  | { kind: "opened" | "reused"; docKey: string; viewId: string; groupId: string }
  | { kind: "cancelled" | "stale" }
  | { kind: "failed"; code: string; detail: string; retryable: boolean };
```

- `resolveEditor` 接收公共文件信息、显式选择、格式探测结果及提供方状态，返回 `editor`、可选 `slug`、只读原因和可用动作。默认正式打开，无拆分。行列从 1 起，列以 UTF-16 计，选区末端不含，页码从 1 起。来源适配器只转换一次 LSP 的零基坐标。位置越界裁到有效范围并提示，目标不支持定位时仍可查看文档。
- `openWorkspaceDocument(request)` 执行身份校验、会话认领、准备视图、提交布局、定位。每个目标组维护递增请求序号，异步边界校验工作区实例、目标组存活和序号。已提交的正式标签可在后台完成加载，过期响应不能抢焦点、替换预览或写入后来选中的文档。关闭取消当前订阅，最后一名消费者离开后取消底层读取。
- `DocumentSession` 提供 `getSnapshot/subscribe/save/keepDraft/discard/close`，快照含 `revision, dirty, readOnlyReason, saving, conflict, capabilities`。保存动作明确区分原件、另存、导出，结果区分成功、取消、冲突、失败。采用原编辑器的请求 ID 和基线检查，不把副本或导出回执当作原件保存成功。
- `EditorViewAdapter` 提供 `ready/focus/reveal/captureState/restoreState/commands/dispose`。能力声明包含支持的定位类型、能否编辑、是否多视图和能否安全卸载。不可用动作说明原因。视图释放只解绑视图资源和命令，最后一次关闭由会话协调。
- `EditorHost` 提供当前窗口和 Portal 根、文档列表、打开、关闭、选择、另存后改名、状态及命令注册。Explorer、独立窗口、Notes 和 Workspace 各自注入。异步弹窗和保存固定原始 `window + docKey + viewId + revision`，在异步返回后重新确认对象。

### 3.3 混合分屏与方案 B

1. 复用 [布局渲染器](../src/components/editor/workspace/views/createWorkspaceLayoutRenderer.tsx) 和 `layoutTree/` 的增删、合并、比例及一致性校验。竖分隔线表示左右，横分隔线表示上下，沿用现有 `orientation` 映射。允许对任意叶再次拆分。代码、Markdown、Office 均可作首个或最后一个标签，纯文档项目无需预开代码页。
2. 向组中部放置以移动或重新排序，向四边放置以拆分。默认移动，Windows/Linux 按 Ctrl、macOS 按 Option 复制视图。菜单提供同等的拆分、移到组和复制到组。Esc 取消后布局还原。放置目标已有同文档时复用并聚焦，移动源在目标成功接管后移除。拆分失败保留原布局和内容，不留下空组。
3. 使用 `react-resizable-panels`，分隔条支持键盘调整与双击复位。组太窄时工具进入溢出菜单，低于已有最小尺寸时禁用继续拆分并说明原因。关闭空叶后合并单子节点并归一化比例，最后一个组保留空状态、打开文件和新建入口。
4. 从 `ViewerShell` 提取可嵌入的文档内容组件。独立宿主保留完整外壳。工作区统一提供项目树、每组标签、公共命令、底部状态和一次工作区分离入口。组内禁止再次套 `LiveWindow`。正文对齐、编码与换行、Markdown 模式、批注及 Office 专属菜单应保留可访问入口。
5. Tao Notepad 在嵌入模式下通过 `viewerTabHost` 读取本工作区文档。新建、最近文件、另存、重命名、查找结果均回到原宿主。其独立分屏命令委托工作区布局，避免同时出现两套分屏控制。独立 Notepad 与 Explorer 的原有能力继续保留。
6. 代码专属语言服务只订阅适用文档。可选配置增强先提供本地 JSON 格式化和语法诊断，后续按已有本地能力接入 Schema 校验、补全和其他格式。增强请求绑定文本版本，失败不影响编辑或保存。禁止静默联网拉取 Schema，需网络能力时另按仓库代理与下载规范设计。

### 3.4 保存、关闭与恢复保护

| 事件 | 会话处理与可见结果 | 失败及竞争处理 |
|---|---|---|
| 修改和撤销 | 编辑器产生带版本的事务，更新同文档所有标签和搜索源。撤销到基线后撤销脏标 | 不让多个视图各自启动备份或外部变化轮询。恢复状态独立于 DOM 挂载。 |
| 保存、全部保存 | 同文档串行写入，重复保存同一版本共享结果。全部保存按内容键去重，汇总失败项 | 只确认实际落盘版本。保存中再次编辑保持脏标，旧响应不得清除后续草稿。失败可重试，冲突提供比较、保留和另存。 |
| 关闭一个视图 | 有其他共享可写视图时只释放视图。关闭非活动项保持当前项，关闭活动项按原组策略选择相邻项 | 若关闭的是唯一可写视图，即使还存在只读副本也要走最后写者保护。 |
| 关闭最后写者、批量关闭、应用退出 | 先固定目标并按内容键去重。Notepad 本地及未命名文档按 `EXC-NOTEPAD-DRAFT` 确保草稿已持久化再关。代码、Markdown、Office 各沿用其保存、保留草稿、放弃和取消能力 | 任意取消或失败时保留未完成项、原内容和焦点。已保存项不得重复写入。批量操作先取得决定再提交布局，禁止快照过期后关闭新的视图。 |
| 外部写入、删除或原子替换 | 同会话只保留一个磁盘检查来源，按身份、磁盘基线及检查序号判断。清洁文档遵循重载偏好，脏文档保留本地版本并呈现冲突 | 短暂缺失允许重读。重试期间输入不能吞掉删除告警，重新打开或另存后迟到的结果不得污染新会话。 |
| 重命名、另存为并切换 | 成功后一次更新内容键、树引用、各组、导航、草稿与宿主投影。目标有未保存会话时先阻止覆盖 | 写入失败、对话框取消或目标冲突保留旧身份。导出、另存副本不触发改名。 |

沿用 [closeGuard](../src/lib/openFile/closeGuard.ts)、[Notepad 备份协调器](../src/lib/notepad/persistence/sharedBackupCoordinator.ts) 和代码工作区保存路径。文档的最后写者负责备份。备份写入、清理和文档重新绑定按内容键排序，失效代数不得更新新状态。关闭后释放定时器、内容缓存和订阅，保留用户选择保留的磁盘草稿。限制范围为共享会话所需的接入与回归。

### 3.5 Markdown 和模块边界

**Markdown**　共用 `MarkdownEditor`、链接解析和标题定位。工作区传入项目根、绝对文档路径、受控打开回调和定位完成回执。索引、匹配、跳转使用同一规范键，显示用根相对路径。每个请求绑定目标视图和序号，跨根、松散文件及相同文件名不串台。支持带空格路径、合法百分号、Windows 大小写和 `.mdown`。解码异常给出就地提示。根内路径禁止越出选定根，UNC 及长路径不得改变共享根或设备前缀。非 Markdown 文件链接进入公共路由。

反向链接扫描按根共享，仅在有消费者时运行。以现有工作区搜索的忽略规则和后台遍历能力筛选候选，沿用 Markdown 解析器处理正文与未保存覆盖层。禁止长期每 5 秒全量遍历。首次打开和手动刷新可建索引，文件变更按路径失效。限制候选数、深度和读取预算，沿用可复用的搜索上限，缺项在 TASK-01 按大仓基线确定并覆盖超限用例。跳过无法读取的目录并标记部分结果，停止订阅时取消无主作业。扩展原生搜索前需证明现有接口不足，保留旧调用兼容。

**TaOffice**　组内沿用 `ModuleDocumentPane` 及模块渲染入口。宿主只处理定位、可见性、编辑权、草稿、菜单与关闭。两份不同 PDF 同时可见时，为每个可见组提供独立的 `pdfSurface` 和文档映射，同组后台 PDF 可复用本组运行时。相同 PDF 的第二视图优先复用模块已支持的多视图能力，否则提供明确标识的只读副本并说明内容版本。若连只读副本也无法可靠呈现，禁用复制并提供“定位原视图”。不同文件同时可见是必须通过的验收条件。

- 同一组切换、跨组移动时保持稳定的文档宿主。含 iframe 的编辑器优先固定挂载点并调整显示区域，避免 DOM 迁移重载。若需重建，先完成可验证的状态移交，失败保持原视图，禁止以静默重开磁盘版本完成移动。
- `visible` 决定是否绘制，`focused` 决定谁接收输入。所有可见组均受保护。禁止驱逐脏文档、唯一编辑权持有者仍有副本时的主视图、已解锁但不可恢复的文档、进行中的保存或导出。批量更新可见性后统一计算驱逐，防止选中之前被卸载。
- 模块离线、禁用、版本不符、启动超时或崩溃时仅当前视图显示原因及重试。保留现有恢复和版本冲突链路。子窗口和原窗口共享同一会话，使用所在窗口的菜单、弹窗、焦点管理和主题。关闭分离工作区返回原布局，避免重复窗口按钮。

### 3.6 命令与交互规范

按“发起窗口 → 当前模态或输入法 → 焦点控件 → 当前组活动视图 → 工作区 → 应用”路由。菜单打开时记录所属组，异步动作仍绑定原文档。代码专有命令仅在有相应能力时启用。工作区快捷键与实际键位方案一致，保留原有 IDEA 专用绑定和终端 Control 信号。

| 动作 | Windows / Linux | macOS | 菜单与可见结果 |
|---|---|---|---|
| 保存 | Ctrl+S | Cmd+S | 文件菜单复用编辑器保存动作。仅当前文档有一次写入，忙碌时防重复，成功清除匹配版本的脏标。 |
| 关闭当前标签 | Ctrl+W | Cmd+W | 组标签菜单与关闭按钮共享关闭路径。取消保留原对象。工作区无活动文档时不关闭隐藏会话。 |
| 查找 | Ctrl+F | Cmd+F | 编辑菜单打开当前视图查找，Enter / Shift+Enter 前后匹配，Esc 逐层退出并归还焦点。 |
| 撤销、重做 | Ctrl+Z，Ctrl+Y 或 Ctrl+Shift+Z | Cmd+Z，Cmd+Shift+Z | 当前输入框优先，其次当前文档。未获得编辑权时说明原因。 |
| 分屏与移动 | 标签菜单及既有有效键位 | 同左，按 macOS 格式展示 | 提供左、右、上、下和目标组选择，可纯键盘完成。无额外全局快捷键。 |

以上是标准动作默认值。读取实际键位和菜单注册，检查被用户重映射的上下文。macOS 能力启用时 AppKit 菜单采用对应有效加速键，同一事件只派发一次，已有系统编辑项保留原响应链。输入法组合中不得抢占候选确认或退出。普通操作失败给出当前文件名、原因、重试和可复制详情。

| 适用控件 | 规则与落实 |
|---|---|
| 标签、菜单、分隔条、拖放 | UI-TAB-01 至 UI-TAB-06、UI-MNU-01、UI-PNL-02、UI-PNL-04、UI-PNL-05、UI-PNL-08、UI-DND-01 至 UI-DND-05。覆盖方向键、Home/End、固定、移组、取消、溢出及键盘替代。 |
| 焦点、快捷键、富内容表面 | UI-FOC-01 至 UI-FOC-03、UI-KEY-01 至 UI-KEY-07、UI-SRF-01、UI-SRF-02、UI-SRF-04、UI-SRF-05、UI-PLAT-01、UI-PLAT-02。编辑器、iframe、弹层与终端间能转移焦点。 |
| 反馈、关闭与外观 | UI-BTN-03、UI-BTN-04、UI-DLG-10、UI-DST-05、UI-WIN-01、UI-WIN-02、UI-FND-13、UI-FND-14、UI-I18N-01、UI-I18N-04。验证主题、字号、原对象、只读、禁用、忙碌和错误。 |

遵守 [UI-STANDARD](ui-standard/UI-STANDARD.md) 与 [执行要求](ui-standard/ENFORCEMENT.md)。已有例外限 §9 的 EXC-IDEA、EXC-NOTEPAD-DRAFT、EXC-CRAFT-CANVAS、EXC-DRAWIO-CANVAS、EXC-SYNTAX、EXC-REMOTE 各自范围。宿主标签和对话框仍使用共享控件。本方案不新增例外。

<a id="migration"></a>
## 4. 旧布局迁移与重复代码删除

### 4.1 无损升级和回退

- 继续读取 [workspaceLayoutPersistence.ts](../src/components/editor/workspace/workspaceLayoutPersistence.ts) 的 v1/v2，并复用既有校验器。拟增加 `taomni.codeWorkspace.layout.v3.<workspaceInstanceId>`，保留原树的方向和比例、组顺序、活动项、固定及预览状态。新增 `entries[entryKey]` 保存文件引用、编辑器种类、显式覆盖和可选模块标识，`views[groupId][entryKey]` 保存位置及有限的可恢复状态。保留现有恢复上限、代码折叠与选区边界。布局禁止写入正文、二进制、密码和临时授权。
- 首次加载先在内存转换。合并旧平台 `viewer` 与 IDE 的 `file` 条目，保留已有组位置和组内顺序，只有平台记录的文件按旧顺序追加到原活动组。保留跨组多视图，同组重复路径合并。旧平台活动标签映射回对应组。显式来源与只读状态优先，旧默认文本和 Markdown 重新分类。旧会话存在不同未保存版本时保留两份恢复候选，要求用户比较后决定，禁止最后写入者直接覆盖。
- 校验每个引用、唯一键、活动组与树叶对应、比例和视图版本后再写入新键，回读成功才使用新布局。同步期间暂停旧的双向标签回写，完成后只输出一次平台投影。重启重复执行结果一致。缺失文件、模块或根目录保留可重试占位，单项失败不丢弃健康组。超过恢复上限时告知被省略项，草稿仍可单独找回。
- 渐进接入期间按工作区使用内部开关，单个工作区同一时刻只有一种布局写入者。v3 损坏或存储失败时保留原快照、提示失败并回退最近有效布局。回退版本通过保留的 v2 和原平台快照重新打开，先完成新增修改的草稿保护。旧版本不能还原 v3 独有的混排位置，禁止承诺完全还原。新版本成功恢复前不删除旧快照。
- [工作区文件命令](../src-tauri/src/workspace/file_commands.rs)、[查看器命令](../src-tauri/src/commands/viewer.rs) 维持权限、保存冲突及 IPC 名称。核心通过既有插件 API 和渲染宿主访问模块，不直接导入模块实现。兼容改动维持 `coreApiVersion`。模块变更按所属模块更新清单、迁移与备份夹具、浏览器和原生用例、目录、平台构建及签名输入。无数据迁移时明确记录兼容性。

### 4.2 删除清单与退出条件

| 待收敛的代码 | 唯一保留路径 | 删除前证据 |
|---|---|---|
| `useWorkspaceTreeOpening.ts`、`useWorkspaceFileActions.ts` 和导航入口各自判断类型 | 统一解析及工作区打开服务。保留代码文件的 `createOpenFile` 作为代码适配器内部步骤 | 从 §2.2 全部入口打开同一文件，验证宿主、编辑器、位置、内容和失败回退一致。 |
| IDE 内 `MarkdownPreview.tsx`、`useMarkdownPreviewSearch.tsx` 及 `useWorkspaceLibrarySources.ts` 的重复 Markdown 打开逻辑 | 共享 `MarkdownEditor`、链接服务和工作区导航回调 | 迁移原预览查找、滚动、标题、链接和图表能力，移植测试断言，确认无剩余调用者再删。保留 Java 库源码职责。 |
| 工作区内层 `LiveWindow`、平台 `viewer` 与组内重复渲染、两套关闭或保存监听 | 一个工作区窗口、一个组内文档宿主、一条命令和关闭路径 | 关闭、分离还原、重启、平台历史都已切换，保存只写一次。保留外部宿主的 ViewerShell 包装及旧快照读取。 |
| Notepad 嵌入时的独立标签、分屏、重复状态栏与重复文档监听 | 注入工作区宿主，编辑器提供格式专属功能 | 两种宿主均能完成编辑、查找、另存、草稿恢复，独立 Notepad 的分屏继续可用。 |

禁止先删除旧入口再补等价能力。清理提交附调用者搜索结果、保留项及原因、迁移前后用例对照。按职责拆分，手写源文件以 200–500 行为目标，新文件不超过 800 行。大型既有文件中的行为先连同状态、订阅与清理提取。

<a id="plan"></a>
## 5. 开发计划

任务均待开始。各任务以本节文件、对应章节及 V 用例为输入。先完成 **TASK-01**，再冻结公共契约。每一阶段合并前更新受影响用例，最终清理与运行证据统一归档。

| 任务与依赖 | 负责人范围、主要落点及实施内容 | 完成条件 |
|---|---|---|
| TASK-01 基线与风险验证，无依赖 | 集成与 QA。用 §6 固定项目复查 §1.2 的入口，清点旧测试和保存所有者。验证不同 PDF 同屏、iframe 移动、Notepad 多视图、旧快照冲突，记录性能基线和可复用限制 | 给出改前行为、故障复现和不可安全重挂载的组件清单。AC-01、AC-07、AC-09、AC-11 · V-01、V-07、V-09、V-11 |
| TASK-02 公共路由，依赖 01 | 打开服务。拥有 `src/lib/openFile/index.ts` 及拟新增 `editorRouting.ts`，落地 §2 和 §3.2。适配文件树、松散文件、Go to File、搜索、Git、终端、初始文件和历史，保留非工作区宿主规则 | 表驱动测试覆盖类型、来源、明确选择、过期和丢失工作区。AC-01、AC-05 · V-01、V-05 |
| TASK-03 文档会话，依赖 02 | 文档层。拟增 `src/components/editor/workspace/documents/` 适配器和 `src/lib/openFile/documentSessions.ts` 注册表，连接 IDE buffer、`documentStore`、`closeGuard` 和模块租约。落实 §3.1、§3.4 | 共享编辑、单次写入、并发失败恢复和最后引用释放通过。AC-04、AC-08 · V-04、V-08 |
| TASK-04 混合分组，依赖 02，接入 03 | 工作区 UI。拥有 `EditorGroup.tsx`、`group/EditorGroupTabs.tsx`、`layoutTree/`、`src/stores/codeWorkspace/`、`useWorkspaceCodeHost.ts` 和 `WorkspaceMainPanel.tsx`。实现 §3.3 与平台单向投影 | 首个标签可为任意类型，叶内混排、四向拆分、移动及失败撤销通过。AC-02、AC-03 · V-02、V-03 |
| TASK-05 Tao Notepad 与通用查看器，依赖 03、04 | 文本宿主。拥有 `ViewerShell.tsx` 内容提取、`NotepadEditor.tsx`、`viewerTabHost.ts`、`useNotepadActions.ts`。接入嵌入模式、显式 Code Editor、光标定位与普通查看器 | 无重复外壳，配置文件可安全切换，独立宿主行为保留。AC-01、AC-03、AC-04、AC-05 · V-01、V-03、V-04、V-05 |
| TASK-06 Markdown，依赖 03、04 | Markdown 编辑器。接入 `MarkdownEditor.tsx`、`useMarkdownLinks.ts`、`markdownIndex.ts`、`markdownLinks.ts` 和工作区搜索导航。落实 §3.5，移植 IDE 预览测试 | 同一实现覆盖 IDE、Explorer 与 Notes，链接及预览搜索定位正确。AC-06、AC-11 · V-06、V-11 |
| TASK-07 TaOffice，依赖 03、04 | 模块宿主。接入 `ModuleDocumentPane.tsx`、`useModuleDocumentEditOwner.ts`、`craftSandboxEviction.ts` 和 PDF 每组画布。按需在插件 API 与对应模块实现兼容适配 | 两份 PDF 和其他模块可并排，切换不夺权，关闭、恢复与失败隔离通过。AC-04、AC-07 · V-04、V-07 |
| TASK-08 命令与生命周期，依赖 05–07 | 主壳层。拥有 `useMainMenuBridge.ts`、`commandActions.ts`、`viewerCommands.ts`、`workspacePlatformTabActions.ts` 和窗口焦点。统一保存、查找、批关、退出、分离 | 原生菜单和前端只分发一次，操作目标明确。AC-03、AC-08 · V-03、V-08 |
| TASK-09 恢复与迁移，依赖 04、08 | 持久化。拥有 `workspaceLayoutPersistence.ts`、`useWorkspaceLayoutHydration.ts`、`workspacePlatformPersistence.ts`。实现 §4.1、升级与回退夹具 | v1、v2、旧 viewer、脏草稿和损坏数据均有可重放用例。AC-09 · V-09 |
| TASK-10 配置增强，依赖 05 | Tao Notepad。以可选扩展接入本地 JSON 格式化、语法诊断，统一版本检查和撤销。Schema、补全和其他格式按提供方能力逐步追加 | 首批 JSON 能力可验证，缺能力时正常编辑，显式切换入口可用。AC-05、AC-10 · V-05、V-10 |
| TASK-11 收敛与交付，依赖 06–10 | 集成与 QA。执行 §4.2 删除清单，消除过渡路由，更新核心兼容契约、回归选集和受影响模块资料。完成 §6 各项验证并回填证据 | AC-01 至 AC-11 全部有对应结果。V-01 至 V-11、未覆盖项、清理记录与回退演练一并交付 |

**建议交付顺序**　第一阶段交付 01–04 的路由、会话与混合容器。第二阶段在共同接口上分别接入 05、06、07，10 可随 05 后续开展。第三阶段完成 08、09 的系统集成与升级，最后由 11 清理旧实现。共享文件由表内责任方统一修改，各编辑器贡献适配器和契约测试。没有要求同时重写代码编辑器、Office 引擎或独立文档工作区。

<a id="test-cases"></a>
## 6. 验收标准与验证计划

**状态**　全部 V 项待执行。TASK-01 先在基线运行相关保留场景和能区分缺陷的最小用例。用相同夹具和步骤复测实施提交，分别记录预期改变、保留行为和已存在的缺陷。以下的单元、浏览器、原生分别表示契约测试、GitHub browser 和 GitHub Tauri native。

**共用夹具**　拟建隔离项目 `atlas`，包含图 v1 的文件、第二个同名根中的 `src/main.ts`、`Cargo.toml`、普通和 Project XML、CSV、含中文与空格的标题和相对链接、两份内容不同的 PDF、可编辑工作簿、只读附件。准备 LF 与带 BOM 的 CRLF 样本、一个缺失目标和含旧草稿的 v1/v2 快照。记录原始字节摘要、编码和草稿版本，禁止使用开发者真实文档。

| 验收 / 验证 | 前置和操作 | 通过条件与证据 | 层级 |
|---|---|---|---|
| AC-01 / V-01 路由一致 | 轮流从 §2.2 各入口打开 `package.json`，从搜索命中跳至第 5 行。逐类打开 §2.1 样本，制造迟到的路径解析和无效工作区 | 同组同文件仅一项，显示真实 Notepad 内容和目标位置。无意外侧栏跳转，迟到结果不抢焦点，无效宿主不写入全局。记录分类表和实际活动组 | 单元、浏览器、原生 |
| AC-02 / V-02 同组与拆分 | 在空项目先打开 PDF，再在同组打开代码、文本和 Markdown。构造图 v1，额外嵌套一次并跨组移动、复制、取消、调比例和合并 | 每步核对组树、比例、活动项、内容、光标及脏标。预览不覆盖脏项，最后一个组不消失，键盘能走完整流程 | 单元、浏览器、原生 |
| AC-03 / V-03 方案 B 和焦点 | 在最窄受支持窗口、浅深主题、字号 10/18、中英文下切组，测试菜单、查找、IME、Esc、分离和还原 | 各组仅一条文档标签栏，窗口仅一个工作区分离入口，工具可达。焦点返回原对象，另一个窗口没有弹窗。保存命令只触发一次 | 浏览器、原生 |
| AC-04 / V-04 同文件多视图 | 从另一个组、Explorer 和独立宿主打开同一文件。编辑、切换、撤销、移动，关闭其中一组，模拟后台驱逐 | 同一内容版本或明确标识的只读副本，独立滚动，保留唯一写者。磁盘只发生一次目标写入，最后关闭才释放会话。记录会话引用与磁盘摘要 | 单元、原生 |
| AC-05 / V-05 打开方式 | 在已修改的 JSON 和 YAML 上显式切换编辑器，覆盖取消、保存失败、重试、重启和新文件默认值 | 保留修改或完整取消，显式选择可恢复，新配置文件默认 Notepad。代码文件的补全、重构和断点仍可用 | 单元、浏览器、原生 |
| AC-06 / V-06 Markdown | 从 `README.md` 跳到另一文件标题、返回引用行、打开 TOML 链接、搜索预览。覆盖 `.mdown`、失效链接、根边界、快速双跳和 Notes | 反向链接计数正确，定位到正确组和行。损坏链接有反馈，越界目标未打开。另一目录读取失败仍有部分结果，旧跳转不覆盖新跳转 | 单元、浏览器、原生 |
| AC-07 / V-07 模块并排 | 两个组各开一份 PDF，设置不同页码和缩放，切换并移动，再与 Excel 混排。模拟模块缺失、初始化失败、导出中切组和加密文件解锁 | 两个画布同步可见且内容独立，各自命令、保存回执、草稿只对应原文档。失败可重试，其他组可用。重开真实产物核对页码内容或工作簿修改 | 浏览器验证宿主，原生验证模块 |
| AC-08 / V-08 安全关闭 | 未保存时依次单关、批关、退出。注入草稿写失败、保存中再编辑、删除后重试时输入、清理后再输入相同内容 | 失败或取消留在原对象，原文件字节未被意外改写。恢复最新版本，删除告警可见，旧写入不复活已清理草稿。核对实际文件、备份和错误提示 | 单元、原生 |
| AC-09 / V-09 升级恢复 | 加载旧布局与平台 viewer，再运行两次恢复，分别模拟丢根、损坏快照、写入失败、应用重启和回退 | 无重复项，组顺序、活动项、固定状态、比例及可恢复内容一致。旧快照可读，故障项可重试，无敏感数据进入布局 | 单元、原生 |
| AC-10 / V-10 配置增强 | 对合法及不合法 JSON 执行格式化、撤销和快速修改，关闭增强后重新打开 | 合法格式化可一步撤销，错误有位置，迟到诊断被丢弃。增强不可用时仍可编辑和保存，不发起网络请求 | 单元、浏览器 |
| AC-11 / V-11 收敛与回归 | 重放原工作区、独立宿主和 Notes 流程。对同一大型仓库反复开关面板，并在混合组循环移动和关闭文档 | 原有内容与交互断言保留，无双重监听、残留写者或固定周期全量扫盘。记录每轮耗时、峰值内存、存活 iframe、监听及索引任务数，与 TASK-01 同机基线比较 | 静态、单元、浏览器、原生 |

### 6.1 自动化落点

- 单元优先扩展 `src/lib/openFile/openFile.test.ts`、`src/lib/notepad/host/viewerTabHost.test.ts`、`src/stores/__tests__/workspacePlatformStore.test.ts`、`src/components/editor/workspace/{recursiveLayoutTree,workspaceLayoutPersistence}.test.ts`、`src/components/viewer/craftSandboxEviction.test.tsx`。为路由、会话、组内适配器新增同目录测试。把相同文档跨组、迟到回执、切换失败、存储写失败做成确定性单测。
- 复用 [功能目录](../qa-ui-auto-tests/feature-list.md) 的 `F25.1`、`F-WS-2`、`F-FILEOPEN-1` 及 `F-NOTEPAD-1` 等实际受影响项。保留 `code-workspace-editor-tab-strip`、`markdown-backlinks`、`markdown-backlinks-list`。拟新增 `workspace-editor-view`，用 `data-group-id`、`data-view-id`、`data-editor-kind` 区分可见视图，不将原始路径或正文写进日志。
- [现有用例](../qa-ui-auto-tests/cases/) 至少复查 `TC-064`、`TC-IDE-PARITY-011-02`、`TC-IDE-PARITY-003`、`TC-IDE-CW-LAYOUT-01-resize-and-split-browser`、`TC-IDE-AUDIT-009-split-close-reopen-native`、`TC-IDE-IMPROVE-007-view-state-restore-native`、`TC-MD-911`、`TC-FILE-OPEN-001/047/050/051`、`TC-TAOFFICE-124/125`。按 YAML 实际模式选入，不从用例名推定覆盖。
- 拟新增 `TC-WS-ED-001` 浏览器覆盖 V-01/02/03/05，`TC-WS-ED-002` 原生覆盖 V-03/04/07/08，`TC-WS-ED-003` 原生覆盖 V-06/09/11，`TC-WS-ED-004` 浏览器覆盖 V-06/07/10/11。实施时按运行时间拆分并登记稳定 ID。对应开发任务同时提交 YAML、夹具、功能和 testid 目录。各用例顶层声明 `ui_standard`，在 `verification.requirements` 将 §3.6 实际适用的每个 ID 映射到动作与可观察结果。检查真实窗格和内容，并执行 `assert_no_runtime_errors`。
- TASK-01 以同一仓库快照记录文件数、冷启动到首个可编辑帧、点击到视图就绪、索引耗时、空闲扫描次数与关闭后残留。复测使用同配置和相同数据。必须证明空闲时不重复全扫、无主任务归零。其他延迟和内存变化给出基线、观测值和差异解释，不预填性能结论。

### 6.2 实施时的命令与三端证据

仓库根目录使用 Node 22、pnpm 10。本地仅执行单元、契约、静态、格式、依赖边界或构建检查。按改动选取对应文件，以下为现有入口。

```sh
pnpm exec vitest run src/lib/openFile/openFile.test.ts src/lib/notepad/host/viewerTabHost.test.ts src/stores/__tests__/workspacePlatformStore.test.ts
pnpm exec vitest run src/components/editor/workspace/recursiveLayoutTree.test.ts src/components/editor/workspace/workspaceLayoutPersistence.test.ts src/components/viewer/craftSandboxEviction.test.tsx
pnpm check:refactor
pnpm build
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
```

变更 Rust 时补充针对性 Rust 单测。涉及独立模块时用各自生产 Vite 配置构建，核对共享 UI、样式和签名输入。浏览器、原生、真实升级及系统权限验证通过 [GitHub 平台工作流](../.github/workflows/qa-ui-auto-platforms.yml) 进行。每次产品运行选受影响用例及完整 `crash-regression`，UI 改动同时运行 `ui-contract`。使用与源码匹配的 QA release 和已验证的模块包。

| 系统与运行时 | 真实边界与步骤 | 状态 |
|---|---|---|
| Windows x64 · WebView2（当前开发端） | 在隔离目录用大小写别名、含空格及中文路径打开同一项目，执行图 v1 → 编辑 → 原生另存 → 取消关闭 → 外部替换 → 重启。检查磁盘字节、焦点和草稿。UNC 边界使用受控夹具。 | 待执行 |
| macOS · WKWebView，记录 Intel / Apple Silicon 实际覆盖 | 执行相同流程，核验 AppKit 菜单、交通灯、Cmd 快捷键、Option 拖放、IME 和分离还原。按 [macOS 兼容清单](../.agents/skills/qa-ui-auto/references/macos-ui-compatibility.md) 区分 WebView 按键、菜单调用与 OS 实际输入证据。 | 待执行 |
| Linux x64 · WebKitGTK | 运行相同流程，增加大小写不同文件、符号链接、无读取权限目录、多个沙箱重排和销毁。核验显示、焦点、磁盘及释放，记录实际显示协议。 | 待执行 |

每个完成的分片及时下载，并在 `qa-ui-auto-report/` 留存源码 SHA、选集、平台与模式、runner 镜像、WebView 版本、构建及模块身份、用例摘要值、receipt、原始路径和汇总。退出后只清理隔离夹具。逐项记录通过、失败、阻塞或未验证，未运行的平台或真实输入方式保持未验证。仅有浏览器结果不能证明磁盘、原生输入或模块行为。实现交付须回填 AC/V 结果和相邻行为回归证据。

<a id="safety-fixes"></a>
## 7. 原件、备份、传输、诊断与 CI

<a id="t12"></a>
### TASK-12 · H1、H2、H3、M4 的 PDF 导出

**触发与修复边界**　打开支持写回的 PDF，先添加未保存标注，再让某一段导出失败。[pdfWorkspace.js](../src-tauri/plugins/taoffice-pdf/renderer/pdfWorkspace.js#L286) 把错误写入 `saveError`，[错误横幅](../src-tauri/plugins/taoffice-pdf/renderer/PdfWorkspaceDocument.jsx#L79) 的重试会走 `save(entry)`，随后可能调用 `saveOriginal`。另一个独立路径是提取后删页。[补丁](../scripts/taoffice-craft/patches/pdfcraft.patch#L1203) 只处理未勾选删除的单文件导出。[锁定版本的 files.rs](https://github.com/storytold/pdfcraft/blob/1955e5635f37405e001a086eb00f06762d3296a7/crates/ui-egui/src/workflows/files.rs#L523-L566) 在单文件分支切回原文档后删页，在逐页分支收到同步下载返回值就可能删页。两者都需要等待宿主完成实际保存。

1. 独立 `exportError` 和导出中状态，沿用现有提示控件提供详情、复制和关闭。导出失败不得触发源文件重试、保存确认或丢弃草稿。原件保存失败仍可按原目标重试。只读或无复制权限时在入口说明原因，后端仍校验权限。
2. [mediaStream.ts](../src/lib/openFile/mediaStream.ts#L48) 的 `x-document-copy` 增加可选 `pdfExportName`。在 [CopyRequest](../src-tauri/src/commands/viewer.rs#L251) 接收 `pdf_export_name: Option<String>`，传至 [select_destination](../src-tauri/src/viewer/document_copy.rs#L82)。两层均限制为 PDF 模块、无格式转换、合法单一文件名、非源文件同名、扩展名为 PDF。拒绝分隔符、控制字符、设备名等非法输入。仅用作建议名，最终路径仍由用户选择并执行原保护路径、扩展名、临时文件和禁止覆盖校验。旧请求沿用原建议名。
3. 在补丁与 [pdfWorkspaceFrame.js](../src-tauri/crates/taomni-plugin-api/frontend/craft/pdfWorkspaceFrame.js#L101) 之间按批次传递 `batchId, key, doc, revision, index, count, name, bytes`。由宿主按序打开选择框，每段返回成功、取消或失败。开始每段和接收回执均复核运行时、文档、活动标签和批次。切走、关闭或取消后停止后续弹窗，迟到回执只记录已生成文件。已完成的分段保留并显示完成数量。失败不得自动覆盖或重新保存已成功段。
4. 单文件、逐页和拆分统一走宿主文件服务，禁止创建宿主未登记的结果标签。只有全部输出获得实际成功回执、原文档及编辑版本仍匹配时才执行一次可撤销删页，保持原件为未保存状态。部分成功、用户取消、超时、切页后版本变化均不删。浏览器下载事件与旧协议无法证明落盘，允许纯导出并明确禁用自动删页。兼容旧模块时缺失批次信息不得推断整批成功。

**AC-12 / V-12**　扩展 `pdfWorkspace.test.js`、`mediaStream.test.ts`、Rust `document_copy` 测试及 TC-TAOFFICE-099/100、065、074。用三页含标识的原件覆盖重试、同名、只读、取消第 1/2 段、选择框打开时切换文档、确认前修改原文档、重复回执。原生读取系统选择框初始名，验证两个不同建议名；只指定测试保存路径不足以证明默认名。独立解析产物页序、核对原件摘要和内存页数。更新当前测试中“取消仍继续、错误写入 saveError”的旧断言，保留串行、原件保存与冲突重试断言。

<a id="t13"></a>
### TASK-13 · H4 备份顺序、清理和内存

**触发**　草稿 A 成功后放弃，再编辑为同一 A。直接删盘绕过 [backupManager.ts](../src/lib/notepad/persistence/backupManager.ts#L48) 的去重与定时状态。旧请求完成还可能覆盖较新请求的状态。[后端](../src-tauri/src/notepad/backup.rs#L52) 按时间记录快照，前端回调乱序不能直接证明每次都会覆盖同一文件。

- [共享协调器](../src/lib/notepad/persistence/sharedBackupCoordinator.ts) 统一管理每个 docId 的代数、队列、定时器、待写快照和最后成功指纹。将不依赖 store 的队列独立出来，避免循环引用。`documentStore` 的 save、discard、release、rekey，`SessionBackupDialogs`、`useNotepadActions` 和编辑器卸载按同一接口处理。改名需清理旧键并转移当前草稿，不能假设 `handleRename` 已直接清盘。
- 同文档写入与 prune 串行，清理先失效旧代数并取消定时，再等待运行中的写入结束后清盘。之后产生的新编辑排到清理后。只合并连续、同版本的重复任务，A → B → A 必须保留最后意图。过期完成和失败都不得发布状态或清掉新指纹。显式保留草稿等待真实写入结果。
- 只缓存内容长度、强摘要和完整元数据，摘要不可用或状态可疑时允许重写。最后引用释放后清掉队列、定时器、全文和指纹，保留已提交的恢复数据。清理失败标记待处理并允许重试。Rust 的 `notepad_backup_write/prune` 在同一文档桶内协调并防止同毫秒命名冲突，保留既有备份读取格式。

**AC-13 / V-13**　扩展 `sharedBackupCoordinator.test.ts`、`persistence.test.ts` 与 Rust 备份单测。可控延时覆盖 V1 晚成功和失败、清理中插入新写、重复 A、重命名、两标签关一、最后释放和未命名文档。TC-FILE-OPEN-047/050/051 增加重启后读取最新实际内容、放弃后不复活、保留后可恢复。重复打开关闭接近 20 MiB 的合规样本，核对空闲后管理器不保留已关闭全文或活动定时器。

<a id="t14"></a>
### TASK-14 · H8、M8 的 ZMODEM 会话与冲突框

在 [zmodem.ts](../src/lib/zmodem.ts#L75) 中，发送端已确认但读取文件流仍等待时调用 `cancel(true)`，旧会话每 5 秒仍调用发送器。[sessionTransfer.ts](../src/components/terminal/panel/sessionTransfer.ts#L35) 读取当前连接 ID，[backendConnection.ts](../src/components/terminal/panel/backendConnection.ts#L118) 会将同一传输控制器接回新连接。

- 用连接代数、sentry 实例和传输会话绑定发送回调。入队、真正写入及完成时分别核对归属，让旧队列失效。正常主动取消只向原连接发必要终止信号，断线走无网络写入的本地释放。清理定时器、待决请求和读取句柄必须幂等。
- 扩展 [依赖补丁](../patches/zmodem.js@0.1.10.patch)，为 Send 提供停止 keepalive 的本地清理入口，统一 `_keepalive_promise` 拼写。已排队的微任务也要检查停止标记，禁止自行重启。更新补丁哈希及锁文件，保留原 ZCRCW 确认逻辑。
- 检查文件、选目录、冲突选择、生成新名称、重发 offer 及每次异步返回后复核会话。冲突框绑定操作 ID，断线、取消或卸载时关闭原框并结算等待者。旧框不得覆盖新会话、复用“全部应用”或操作新连接文件。

**AC-14 / V-14**　用真实 `zmodem.js` 和假时钟，暂停 `onOpenReadStream` 后断线并复用控制器，推进 5、10、15 秒，旧帧、错误回调和计时器均不增长。模拟收发两种冲突异步返回和断线后立即发起新传输。扩展 `zmodem.test.ts`，运行原帧回归。经 TASK-16 在 GitHub 隔离 SSH 夹具上验证重连后空闲输出、首条正常终端输入、双向文件摘要与中断清理。真实外部 SSH 仅按仓库明确授权和凭据规则使用。

<a id="t15"></a>
### TASK-15 · H9 发布版诊断最小化

[前端错误采集](../src/lib/frontendDiagnostics.ts#L29) 遇到无 message 的拒绝对象会序列化全部字段。[Rust 脱敏](../src-tauri/src/webview_recovery/frontend_diagnostics.rs#L99) 遇到空用户名段会停止扫描同一前缀。保留错误定位能力，限制持久化内容。

- 前端停止对任意对象做 JSON 或字符串回退。只读受限类型、限定字符与长度的错误类别、代码、状态；读取属性异常时使用固定占位。普通错误的 message 和 stack 也要脱敏。去重键使用处理后字段，保留现有速率和容量上限。
- Rust 对所有写盘入口重新清洗。用前进游标跳过空匹配，覆盖 Linux、macOS 和任意盘符的 Windows 主目录、混合分隔符、大小写、带空格用户名和文件 URL。去除 URL 凭据、查询敏感值、认证头和 Bearer 值。无法可靠解析的敏感段整体遮蔽。先清洗再按 UTF-8 边界截断，继续处理控制字符、日志轮换和写失败。
- 新逻辑只保证后续写入。历史日志保留现有轮换规则，采集故障资料前还需脱敏，禁止上传原始敏感样本。

**AC-15 / V-15**　扩展 `frontendDiagnostics.test.ts` 和 Rust 模块单测。以合成标记验证 IPC、正常日志、轮换文件中均无敏感值。覆盖同一行空前缀后再出现真实路径、非 C 盘、空格、中文、标准正斜杠、长字符串截断、循环对象和异常属性。保留阶段、模块及非敏感栈位置，损坏日志目录不影响 AppCrash 恢复。原生隔离 QA 配置核对实际日志目录，报告只记录标记命中数。

<a id="t16"></a>
### TASK-16 · H13 ZMODEM CI 选择与汇总

修改 [qa-ui-auto-platforms.yml](../.github/workflows/qa-ui-auto-platforms.yml#L177)。保持既有手动触发范围和 TC-EXPLORER-005、TC-105 选集，用精确 case ID 解析。平台列表去空白、去重，按允许值验证。未选该任务明确跳过，明确请求却无合法平台时在选择阶段给出错误，禁止把空数组交给矩阵。复用已有 `inputs.macos_runner` 和默认值。

让 `summarize` 显式依赖选择和执行任务，核验请求平台集合与实际回执集合。选择失败、应跑却跳过、取消、缺回执或任一分片失败均不得显示通过。未请求 ZMODEM 时不影响其他汇总。依赖安装并应用补丁后在前端契约任务显式执行 [帧单测](../scripts/zmodem-frames.test.mjs)，保留 `package.json` 已有的 `test:tools`。

**AC-16 / V-16**　增加工作流契约单测。覆盖逗号后空格、重复平台、无效输入、仅 macOS、自定义 runner、普通 PR、不相关选集以及模拟分片缺失和失败。通过 GitHub 定向运行对照计划、各平台运行器、提交、传输结果与汇总状态。禁止仅凭整个工作流绿色判定真实传输已执行。

<a id="desktop-fixes"></a>
## 8. 编辑、导航和窗口生命周期

<a id="t17"></a>
### TASK-17 · H6、H12、M9 的 Markdown 索引和跳转

[IDE 预览](../src/components/editor/workspace/MarkdownPreview.tsx#L152) 传入根相对路径，[反向链接面板](../src/components/viewer/markdown/MarkdownBacklinks.tsx#L11) 却用绝对路径匹配。面板展开时每轮结束 5 秒后重扫。[索引器](../src/lib/markdownIndex.ts#L50) 即使命中正文缓存仍会遍历目录，逐目录调用[同步命令](../src-tauri/src/filebrowser/mod.rs#L142)。先在现有入口统一契约，TASK-06 迁移时沿用同一套测试。

1. 依照 §3.1 生成文档键，预览先解析所属根与绝对路径。反向引用、断链、编辑中内容与标题定位共用该键。修正 [MarkdownEditor](../src/components/viewer/markdown/MarkdownEditor.tsx#L101) 的目录判断和 `relativeHref`，按路径段判断同根及大小写，显示保留原文。未覆盖的目录标为“未检查”，不能把未知目标列成确定断链。
2. 在 [workspace_search.rs](../src-tauri/src/workspace_search.rs#L167) 复用 `spawn_blocking`、`ignore::WalkBuilder` 和取消机制。把 `markdown_only` 与索引的扩展名筛选合并，补齐 `.mdown`，保留搜索接口。按根限制深度、文件数、单文件及累计字节，禁止跟随符号链接。默认跳过构建及依赖目录，尊重忽略文件。用分批候选和局部错误支持 §3.5 的按需更新，最后一个订阅释放时取消遍历和读取。移除固定轮询，保留刷新按钮。
3. [链接解析](../src/lib/markdownLinks.ts#L8) 区分页内锚点、相对文件、已许可外链和无效输入。路径、片段分别解码一次，非法编码返回可显示错误。解码后重新检查绝对路径、控制字符和路径段。固定盘根、UNC 服务器及共享名、长路径前缀和工作区根，禁止越界或换根。由原生端在访问前校验真实目标，禁止链接跳转越过授权范围。
4. [工作区导航](../src/components/editor/workspace/hooks/useWorkspaceLibrarySources.ts#L68) 对普通相对文件调用公共打开服务，支持当前组内定位。松散文件等待实际打开后用目标编辑器返回的键请求跳转。给 [openOwned](../src/components/viewer/markdown/useMarkdownLinks.ts#L41) 和工作区导航增加按视图递增的序号，异步返回、消费跳转及报错前复核目标。关闭、换组或新跳转使旧请求失效。[Notes](../src/components/notes/NotesWorkspaceDocument.tsx#L116) 复用扩展名识别和自己的文档身份。

**AC-17 / V-17**　扩展 `markdownIndex.test.ts`、`markdownLinks.test.ts`、工作区与 Notes 组件测试和 Rust 遍历测试。用 A 引用 B，验证两个入口显示相同计数、返回 A 的引用行，修改未保存正文后更新计数。覆盖 TOML、松散文件、中文锚点、合法与非法百分号、盘符大小写、UNC 与长路径、相似目录前缀、快速 A→B→C。越界请求不得发起目标读取。大仓夹具含忽略目录、拒绝访问、符号链接环和超限样本，验证部分结果、空闲跨三个旧轮询周期无全扫、关闭后无活动作业。记录三端耗时与 UI 响应。

<a id="t18"></a>
### TASK-18 · H12 的外部删除与并发输入

[externalFileChanges.ts](../src/components/editor/workspace/controller/externalFileChanges.ts#L63) 在 150 ms 延迟后和读取失败后比较对象引用。输入会换掉对象，磁盘删除事件随之丢失。

- 为同一打开实例保存检查序号和已接受的磁盘基线，包含路径、hash、mtime 和 `savedText` 版本。两次读取及最终更新都核对实例与基线。仅修改内存文本时继续处理最新缓冲区。保存、关闭重开、重命名或较新检查已接管时丢弃旧结果，必要时在保存结束后重检。
- 保留原子替换的短暂重试及恢复回声抑制。确认缺失后，脏文档按最新内容只排入一次恢复决策，干净文档显示删除横幅。权限错误和其他读取失败给出可重试提示。文件重新出现后重新比对内容，仅清除与本次删除关联的警告。

**AC-18 / V-18**　扩展 `externalFileChanges.test.ts`。分别暂停第一次读、重试延迟和第二次读并输入字符，验证警告仍出现且字符可恢复。对照重试内原子替换、另存、同路径重开、撤销、保存回声、权限错误及旧检查晚到。原生以真实文件删除和原子重命名验证最终字节、编码和告警次数。

<a id="t19"></a>
### TASK-19 · M6 的 Markdown 导入与 PDF 提取上限

[导入器](../src/components/viewer/markdown/importDocuments.ts#L10) 按首个文件推导固定目标名。[创建服务](../src-tauri/src/filebrowser/local_ops/transfer.rs#L354) 禁止覆盖，且新文档上限为 4 MiB。[viewer_import_pdf](../src-tauri/src/commands/viewer.rs#L395) 已限制输入为 32 MiB，当前提取方法会先生成整份文本。

- 只对基名解析有效后缀，排除无后缀及仅含扩展名的点文件。保留现有首次建议名。重名时按序追加编号，继续原子创建，只对明确的重名错误有限重试。耗尽时允许改名或取消。仅打开实际返回的路径，既有文件保持不变。
- HTML 转换先规范化属性，拒绝嵌入控制字符的协议，再按用途许可相对地址及安全协议。内联数据仅允许受支持的图片，须验证编码、解码大小、声明类型及文件签名。对链接和替代文字做 Markdown 转义，不合法的地址仅保留文字。图片文件导入应用同一校验，禁止隐式联网。
- 按最终 UTF-8 字节累计标题、分隔符、正文及 Base64 膨胀。生成新文件时提前拦截超出创建上限的输入。PDF 在原生工作线程中限制单页、总输出及资源消耗，超限立即中止。若当前库无法约束解压或整页分配，改用支持限制的提取器或受资源限制的独立进程。禁止把完整提取后的截断当作内存保护。取消、失败或超限不落半份文件。

**AC-19 / V-19**　扩展 `importDocuments.test.ts` 和原生导入单测。同源连续导入、并发抢名、无后缀、点文件、大小写扩展名、混有空白及制表符的 URL、伪造图片、合并后恰好达到或超出字节限制均有明确结果。用受控压缩样本检查失败时资源释放、进程可继续工作。原生核对已有文件摘要、生成路径和重新打开的内容。

<a id="t20"></a>
### TASK-20 · H7、M5 的分离窗口

[原生建窗](../src-tauri/src/lib.rs#L249) 对非空白地址返回 `Allow`。[LiveWindow](../src/components/detached/LiveWindow.tsx#L23) 负责移动容器，缺少主页面重载时的完整收尾。正常退出已有 [app.exit(0)](../src-tauri/src/runtime/shutdown.rs#L54) 路径。分别验证关闭子窗、还原、主窗隐藏、退出及崩溃恢复重载。

- 默认拒绝新 WebView。仅允许受信任的分离请求在所属主窗创建登记过的空白子窗。限制子窗后续导航与再开窗，外部链接只由已有、经过校验的系统打开入口处理。子窗共享主窗适用的[资源配置](../src-tauri/src/webview_environment.rs)、剪贴板和代理环境，权限按需授予。保留 QA 配置，禁止给任意网页同等权限。
- 主窗维护子窗标识和所属页面实例。主动还原时先把容器放回原处，再释放对应原生窗口。子窗自行关闭时只归还内容，避免二次销毁。将挂载中途失败、关闭、卸载与重复回调汇入一次清理，释放监听、观察器及定时器。主页面 `beforeunload` 准备清理，确认卸载、`pagehide`、恢复重载或原生主窗销毁时兜底回收本实例所有子窗。退出被取消、主窗最小化或隐藏时保留会话。
- [WorkspaceMainPanel](../src/components/workspace/WorkspaceMainPanel.tsx#L55) 提供唯一分离入口，[ViewerShell](../src/components/viewer/ViewerShell.tsx#L39) 接收嵌入上下文。通过所属 `ownerDocument/defaultView` 放置菜单、模态框、提示和快捷键监听。同步主题时处理属性删除，仅增量更新变动的样式节点，替换的外部样式加载完成后再移除旧节点。

**AC-20 / V-20**　扩展 `LiveWindow.test.tsx` 和建窗策略单测。覆盖弹窗被拒、初始化中途异常、重复还原、分离窗口关闭及主窗重载。三端原生逐步检查窗口清单、插件资源、剪贴板、焦点、键盘、主题和样式加载次数。工作区内只有一个分离按钮，独立查看器仍可分离。外链无额外 WebView，子窗内右键菜单和确认框只在子窗显示。反复还原保留编辑内容，主窗销毁后无归属该实例的子窗或回调。

<a id="t21"></a>
### TASK-21 · H10、M7 的标签归属、命令与恢复

[TabOverview](../src/components/tabbar/TabOverview.tsx#L57) 把普通标签统一记为 Sessions。当前已经在 Tools 时，选择工具卡后可能再次切到 Sessions。另有筛选计数、菜单、恢复和关闭动作各自推断目标的问题。

1. 由 [tabSurface.ts](../src/stores/app/tabSurface.ts#L37) 提供面板归属。概览的“全部”按真实归属分组，“当前”只列活动面板。选择卡片一次提交面板和目标标签。保留工作区及 Explorer 的专有标签列表，避免重复列出工具占位和其文档。
2. [SessionTabFilters](../src/components/tabbar/SessionTabFilters.tsx#L11) 的计数、匹配和自动激活只使用 Sessions 候选。[菜单桥](../src/layouts/main/useMainMenuBridge.ts#L123) 在 macOS 以本面板可见顺序执行 Cmd+1 至 Cmd+8，Cmd+9 定位最后一项。保留当前编辑器和工作区已声明的键位优先级。没有标签栏的面板不回落到 Sessions。
3. 拟新增 `activeDocumentWorkspace(app)`，同时识别独立文档区和 Tools 下的 Image、Video。有活动媒体文件时，[保存命令](../src/lib/openFile/viewerCommands.ts#L18)、关闭与[重启恢复](../src/lib/explorer/useExplorerTabRecovery.ts#L76) 均从该工具的实际文档列表取目标。同时订阅 Tools 内活动 ID 的变化，恢复时等待工具及文档就绪。
4. [close-active](../src/layouts/main/commandActions.ts#L127) 核对所在面板与当前可关闭项。Home、Agents 无前台文档时禁止关闭后台标签。对 `network-tools`、`taoffice-image`、`taoffice-video` 等单例占位项在[标签菜单](../src/components/tabbar/TabBar.tsx#L392)与 store 同时禁用复制。离开空 Sessions 也要记录侧栏折叠值，保留已有分组偏好。

**AC-21 / V-21**　扩展 `TabOverview.test.tsx`、`SessionTabFilters.test.tsx`、store、恢复、菜单单测与 TC-SURFACE-001。从 Sessions、Tools、Mail 分别打开概览，跨面板及同面板选择，核对活动卡、计数、顺序和返回位置。验证媒体文件保存一次并恢复前台，禁用复制不生成 `dup-*`，空 Sessions 来回切换保持展开或折叠。按 §3.6 分开记录直接命令、实际快捷键、原生菜单及工作区抢占。Home、Agents 操作后隐藏标签数和内容不变。

<a id="t22"></a>
### TASK-22 · M1 的 Craft 驱逐和编辑权

[驱逐器](../src/components/viewer/craftSandboxEviction.ts#L116) 在每个 effect 登记后立即计算淘汰对象。[编辑权](../src/components/viewer/useModuleDocumentEditOwner.ts#L6) 跟随组件挂载，卸载首个编辑器可能让只读副本获得写权。

- 把编辑权、草稿处置版本和正在进行的保存或导出交给文档会话。先在现有宿主实现，再由 TASK-07 复用。区分隐藏、卸载渲染器、关闭文档。只有关闭最后写者并完成保存决策，或显式成功交接，才能释放编辑权。忽略恢复只作用于已确认的草稿版本，新版本仍可提示。
- 将同轮登记、激活和注销合并到一次 `queueMicrotask`，执行前重查实例、可见性和操作状态。所有可见窗格、脏文档、编辑权尚未安全分离的重复标签、无法无提示恢复的解锁态以及保存和导出中的实例均受保护。禁止持久化解锁密码。其余干净后台实例继续按空闲超时和数量上限驱逐，受保护时允许暂时超过上限，保护解除后重算。

**AC-22 / V-22**　扩展 `craftSandboxEviction.test.tsx` 和编辑权单测。阈值设为零后从前排切到最旧的后排标签，核对激活项未重新挂载。双开同文档并驱逐、切回、关闭主视图，核对唯一编辑权和实际保存目标。原生验证解锁、忽略草稿、导出等待、同时可见及正常空闲驱逐，最后释放后无遗留订阅、定时器或沙箱。

<a id="t23"></a>
### TASK-23 · H11、M4 的 GridCraft 与 DeckCraft 交互

| 触发位置 | 拟修改的行为 | 必须保留 |
|---|---|---|
| [GridCraft 原始键盘事件](../scripts/taoffice-craft/patches/gridcraft.patch#L481) 和[对话框遍历](../scripts/taoffice-craft/patches/gridcraft.patch#L540) | 首次打开和点击控件时记录当前遍历起点。仅在查找控件拥有焦点或本次对话框内有可确认的短暂失焦时消费 Tab / Shift+Tab。焦点移至工作表、编辑器、文本框、公式栏、Ribbon 或 Backstage 时交还按键。消息框、遮挡、关闭和失效时清掉待处理步数，禁止下一帧补跳 | 查找与替换模式各自按可用控件顺序正反循环。保留输入法、组合键、表格和单元格编辑的默认行为 |
| [DeckCraft 图片选择器](../src-tauri/crates/taomni-plugin-api/frontend/craft/craftDocumentOpen.js#L45) | 桌面接管时隐藏当前 rfd 遮罩并阻止默认选择器。按输入节点及请求 ID 去重，结算后到节点移除仍标记已处理。选中或取消只派发一次，错误可恢复。断开时释放观察器、事件和等待请求，焦点回画布 | 浏览器及其他类型继续使用 rfd。新节点可再次打开，旧回执不影响新请求 |
| [craftFrame.js](../src-tauri/crates/taomni-plugin-api/frontend/craft/craftFrame.js#L109) 和 [CraftViewer.jsx](../src-tauri/crates/taomni-plugin-api/frontend/craft/CraftViewer.jsx#L510) | 首次打开失败保留明确错误。就绪后的文档列表广播按版本处理，失败保留上次有效列表，报告可恢复错误并重试最新版本。丢弃过期及已卸载实例响应 | 不重置已打开工作簿，不中断实际保存、草稿和版本回执。若目标身份已无法确认，仅阻止相关操作并提示 |

**AC-23 / V-23**　扩展 `craftFrame.test.js`、补丁行为测试和 TC-TAOFFICE-192/193、095/096。验证查找框内正反遍历、首次点击后短暂失焦、F2 编辑、工作表、公式栏、消息框及 Backstage 前后 Tab 的实际焦点。模拟失去用户激活、取消后 body 变动、重入和迟到选择，确认每次只有一个图片选择器，成功后重开核对图片。注入初始及后续广播失败，验证可重试、已修改内容保留和保存产物。PDF 取消见 [TASK-12](#t12)。

<a id="stability-fixes"></a>
## 9. 告警持久化、Linux 与桌面工作流

<a id="t24"></a>
### TASK-24 · M2 的告警历史写入

[告警历史](../src/stores/taoAlertStore.ts#L139) 逐条替换同一账号的多条提醒。即使最终内容相同，下一秒也可能更新 `lastSeenAt`。[ribbon](../src/components/chat/drawer/ribbon.tsx#L62) 和 [alerts](../src/components/chat/drawer/alerts.ts#L35) 都有记录入口。

- 由共享告警来源统一提交一次快照，移除重复 effect。维持抽屉未展开时也能记录。先按原有账号、标签、告警 ID 回退顺序分组，再按触发时间和稳定 ID 确定代表项。不能把同一账号的未读数重复相加。不同账号和非邮件告警继续独立记录。
- 统一内容比较，覆盖 `id`、`threadId`、`noteId`、`mailTabId`、`mailAccountId` 及现有字段，规范化空值。只有真实内容变化才更新最近时间。最终结果无变化时复用原状态且不写存储。保留首次时间、历史上限、旧快照读取、清空及存储不可用时的降级。

**AC-24 / V-24**　扩展 `taoAlertStore.test.ts`，用假时钟和写入计数验证同账号两标签交换顺序、跨秒重复推送及重复挂载均无额外写入。同秒单独变更每个定位字段应正确落盘并跳转。覆盖代表标签关闭、两个账号、30/300 条切换、旧数据去重和存储拒绝。组件测试验证抽屉关闭期间的提醒仍可从历史打开。

<a id="t25"></a>
### TASK-25 · M3 的 Linux 文件描述符清理

[启动清理测试](../src-tauri/src/linux_startup.rs#L226) 在并行测试进程中关闭真实描述符。[插件宿主](../src-tauri/src/plugin/host/containment_linux.rs#L66) 与[看门狗](../src-tauri/src/plugin/host/containment_linux.rs#L173) 在快速路径不可用时都可能按很大的 `RLIMIT_NOFILE` 遍历。

- 拆开目标识别、枚举与关闭操作，单测注入虚拟描述符。只在独立测试进程中执行真实关闭。字体匹配先移除内核追加的 ` (deleted)` 后缀，再检查原目录和后缀白名单，覆盖相似目录、非字体和当前进程文件。保留主程序在线程启动前清理的顺序及用户覆盖的 JSC 设置。
- 优先保留 `close_range`。区分内核缺少调用、不支持标志和权限限制。不可用时以固定缓冲区枚举实际打开的 FD，跳过枚举句柄。fork 与 exec 之间只使用异步信号安全操作，禁止分配或获取进程锁。插件只设置继承限制，保留 Rust 传递 exec 错误的通道。看门狗保留所有权管道并按原约定重定向标准流。
- 高编号 FD 也须覆盖。枚举受限时仅在可证明能完整检查的小范围内逐个处理，无法保证隔离时快速返回可诊断错误并回收相关进程，禁止静默泄漏或按任意阈值截尾。

**AC-25 / V-25**　本地 Rust 纯单测覆盖匹配、稀疏高编号、快速路径失败和错误传播。GitHub Linux 隔离进程验证真实关闭、并行无误关、禁用快速路径、高软限制、受限文件系统、正常与失败的 exec、宿主异常退出。报告内核、容器限制、实际 FD 集合、启动耗时与现有超时阈值，确认无多余继承或残留进程。故障注入和真实旧内核证据分别标记。

<a id="t26"></a>
### TASK-26 · M8 的 Explorer、终端与 Git 侧栏

1. [文件打开服务](../src/lib/openFile/index.ts#L162) 对 Explorer 按“本次明确方式 → 扩展名关联 → 全局默认”选择，再处理用户要求的反向打开。移除无关联时强制内部打开的分支。保留初始默认 Taomni、显式内部预览及工作区专用 §2 策略。参见[原文件打开设计](file-open-preview-design.md) 的 Explorer 双击决定。
2. [ExplorerShell](../src/components/explorer/ExplorerShell.tsx#L30) 接受并使用宿主传入的 `onOpenTerminal`，工作区在指定路径打开工作区终端。没有回调的独立 Explorer 仍用自身终端面板。命令栏、导航树和右键菜单共用同一路径和错误反馈。
3. [TerminalPanel](../src/components/terminal/TerminalPanel.tsx#L151) 将本地终端目录变化接入可订阅状态。常规会话沿用已有仓库探测，补齐无 `initialCwd` 的内嵌场景。按目录版本丢弃旧探测结果。Explorer 或工作区已提供 Git 侧栏时由父级渲染，逐层传递当前目录，同一窗格只保留一个侧栏所有者。
4. [文件路径链接](../src/components/terminal/panel/fileLinks.ts#L12) 的本地文件识别和菜单只用于本地终端。沿用右键“使用 Taomni 打开”，取消空点击动作对应的指针和下划线。保留文本选择、普通 URL、中文宽字符、行号与原宿主定位。终端释放时注销提供方并清空悬停状态。远程终端保留原有远程功能。ZMODEM 冲突框另见 [TASK-14](#t14)。

**AC-26 / V-26**　扩展 `openFile.test.ts`、`ExplorerShell.actions.test.tsx`、`fileLinks.test.ts` 与 Git 侧栏组件测试。对无关联、有专属关联、显式选择、反向打开逐项核对内部和系统调用次数。验证嵌入与独立入口各开一次终端。在没有初始目录时切入仓库 A、仓库 B、非仓库，延迟 A 的响应，核对侧栏数量和目标。结合 TC-EXPLORER-005、TC-FILE-OPEN-011 验证本地右键定位，SSH 不出现本地文件操作或误导样式。

<a id="integration"></a>
## 10. TASK-27 · 集成、回退和交付

由集成负责人按[审查清单](#review)逐项核对。每个修复提交附原编号、子项、复现条件、测试文件、改前与改后结果、实际影响和剩余限制。对于 H3、H7、H11 等部分推断，先用锁定依赖或原生场景确定真实路径。原推断不成立时保留反例，仍需验证同项内已确认的缺陷。单项通过不能代替复合问题中其他子项的结果。

### 10.1 每批的验证顺序

1. 开发负责人与 QA 用隔离数据将 §7–9 的场景固化到对应测试。保留原有正常路径断言。产品代码提交前执行 §6.2 的静态、格式、构建和受影响单测。下列命令用于补充回归，按批次选取。Rust 单测用 `cargo test --manifest-path src-tauri/Cargo.toml --lib <过滤词>` 选择受影响的纯单测。
2. 对照[用例目录](../qa-ui-auto-tests/cases/)、[功能列表](../qa-ui-auto-tests/feature-list.md)和 [testid 目录](../.agents/skills/qa-ui-auto/references/testid-catalog.md)，补齐浏览器与原生动作及可观察结果。变更的 UI 用例按 §3.6 和实际控件映射规则，覆盖主题、字号、IME、焦点、禁用和失败。每轮产品验证在 GitHub 运行受影响场景与完整 [crash-regression](../qa-ui-auto-tests/ci/crash-regressions.md)，涉及 UI 时加入 `ui-contract`。
3. 用合并后的同一提交在 §6.2 三端矩阵复测。平台相关风险另跑专用任务，包含 Windows 路径和焦点、macOS 应用菜单、Linux FD、真实插件进程及隔离 SSH。及时下载分片，并核对实际执行集。超时、缺证据和未执行单列，只有证明确与本次改动无关的旧失败才能隔离。

```sh
pnpm exec vitest run src/lib/openFile/mediaStream.test.ts src-tauri/plugins/taoffice-pdf/renderer/pdfWorkspace.test.js src-tauri/crates/taomni-plugin-api/frontend/craft/craftFrame.test.js
pnpm exec vitest run src/lib/notepad/persistence/sharedBackupCoordinator.test.ts src/lib/notepad/persistence/persistence.test.ts src/lib/zmodem.test.ts src/lib/frontendDiagnostics.test.ts
pnpm exec vitest run src/lib/markdownIndex.test.ts src/lib/markdownLinks.test.ts src/components/viewer/markdown/importDocuments.test.ts src/components/editor/workspace/controller/externalFileChanges.test.ts
pnpm exec vitest run src/components/detached/LiveWindow.test.tsx src/components/tabbar/TabOverview.test.tsx src/components/tabbar/SessionTabFilters.test.tsx src/stores/taoAlertStore.test.ts src/components/explorer/ExplorerShell.actions.test.tsx src/components/terminal/panel/fileLinks.test.ts
node --test scripts/zmodem-frames.test.mjs
cd .agents/skills/qa-ui-auto/scripts
python -m unittest test_craft_canvas_text test_native_isolation test_office_package test_pdfcraft_steps
```

### 10.2 合并后重点重放的组合场景

| 涉及任务 | 连续操作 | 交付证据 |
|---|---|---|
| 03、05、13、18 | 两个组打开同一配置文件，修改后清理备份，再输入相同内容。删除磁盘文件并在重试期间继续输入，保留草稿后重启 | 同一写者、最新字符、一次删除决策、可恢复内容与磁盘摘要 |
| 06、17、19、26 | 从 Explorer 连续导入两次，工作区打开结果，从反向链接回到引用行并打开 TOML。切换系统默认后重复 Explorer 双击 | 唯一文件名、原文件未变、正确目标组和处理程序。无权限目录未中断其余索引 |
| 07、12、20、22、23 | PDF 与表格并排，分离工作区，开始分段导出后取消。切换标签触发后台回收，在表格用 Tab 遍历并返回主窗 | 无多余弹窗、原件未写入、页数和编辑权正确、焦点及子窗数量正确 |
| 08、21、24、26 | 两个同账号邮件标签、Tools 媒体文档及终端共存。选择概览、筛选、保存、切面板并重启 | 历史写入次数、实际保存路径、活动媒体文档、后台会话及 Git 侧栏数量 |
| 14、15、16、25 | 在隔离环境运行断线与重连、发布版异常采集和 Linux 宿主异常清理，核对 CI 计划与实际回执 | 旧协议帧计数、敏感标记计数、子进程及继承 FD 清单、各平台传输摘要和失败传播 |

### 10.3 发布边界与失败回退

- 核心维护打开、权限、会话、备份、窗口和兼容契约，更新仅核心回归选集。模块实现保留在各自插件目录，共享协议放在插件 API。新增可选字段先验证新旧组合，兼容变更保持 `coreApiVersion`。只有破坏兼容时才升级并制定迁移。模块修改同步清单、迁移和备份夹具、浏览器与原生用例、功能及 testid 目录、构建和签名矩阵。
- 核心和模块分开构建、验证及发布。模块改动核验生产 Vite 构建与签名来源，按实际改动归属更新清单。涉及模块化发布时，依照[仓库规则](../AGENTS.md)核对 G1–G11 同源平台回执，禁止以汇总成功代替。本文档提交不触发产品发布。
- 出现误写、草稿复活、跨会话操作、敏感数据泄露或权限边界失效时停止相关功能交付。按最小变更单元回退，保留安全检查。PDF 缺成功确认时禁用自动删页，备份去重异常时允许重复写，索引异常时保留手动刷新，分离失败时返回原窗，混合组迁移失败按 §4.1 恢复。回退前保存恢复候选，回退后复查磁盘摘要、草稿、旧布局及写者数量。

**AC-27 / V-27**　逐项回填 H1–H13、M1–M9 及 AC-01 至 AC-26 的结果。每条包含源 SHA、平台和模式、构建及模块身份、用例摘要、原始证据路径、回执、结果和剩余风险。跨任务场景和回退演练各自附记录。缺少平台证据的项目保持“未验证”。当前仅交付设计与开发计划，产品修复及本节验收尚未执行。
