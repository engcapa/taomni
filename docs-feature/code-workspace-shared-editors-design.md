# Code Workspace 共享编辑器与混合分屏设计及开发计划

**定稿 · 可实施 · 2026-12-13**　设计基线为 `main@7e28d24fba7858e7cafe247c410bdc36e0f1b36a`。适用 Windows、macOS、Linux 的 Tauri 桌面应用。本文交付方案与任务划分，产品实现和验收均待执行。

**目标**　用户在同一个项目中编辑代码、配置、说明文档和 Office 文件。文件类型决定由谁编辑，工作区决定在哪里展示。每种格式维护一套实现，同一文件只有一个可写的内容状态。用户可以混排标签、任意嵌套左右和上下分屏，保存、搜索、跳转和恢复都能找到正确的文档。

[使用场景](#experience) · [打开规则](#routing) · [技术方案](#architecture) · [迁移与删除](#migration) · [开发顺序](#plan) · [验收与证据](#test-cases)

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

本方案修订 #972 审查中 H5 的处理方向。保留文件树向共享编辑器分流的意图，消除不同入口创建不同编辑状态的问题。H6、H12 涉及的工作区 Markdown 跳转和外部变化保护纳入本次范围。独立 Office 的导出算法、其他模块的功能修复及全局默认打开偏好改版另行管理。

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

延续 [文件打开与预览](file-open-preview-design.md)、[Tao Notepad 详细设计](notepad-2plus/taomni-notepad-detailed-design.md) 和 [工作区平台设计](workspace-platform-redesign-design.md) 的非工作区入口及数据保护约定。此次变更聚焦 Code Workspace 的文档展示、命令和生命周期。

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
