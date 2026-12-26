# Taomni 桌面浏览器安全整改与多身份实施设计

2026-12-19 原设计交接稿（当时产品未改动）；D1–D38 已定。2026-12-22 交付本地实现候选，当天未运行三平台验收。2026-12-23 已发起 Windows / macOS / Linux 托管矩阵，逐项区分原始 browser/native 回执、构建阻断和未执行。见[逐项交付与限制](tao-browser-security/implementation-status.md)和[各固定 SHA 的实际托管验收](tao-browser-security/hosted-qa-closure.md)；未据此整体签收原生能力。

**交付目标**　用户可并行使用不同账户，始终知道当前身份、网络出口、网页来源和授权对象。按 P0–P7 分批交付。P0 先确定身份与窗口归属、存储和平台能力契约，P1 优先保护现有入口。每个阶段连同界面、回归用例和证据一起交付。

[决策原文](../docs-issue/tao-browser-security-decisions-20261219.md) · [常规窗口](tao-browser-security/identity-v1.drawio.png) · [窄窗补图](tao-browser-security/identity-compact.drawio.png) · [实施任务](#tasks) · [验收用例](#test-cases) · [49 项追踪表](#audit-map)

## 1. 范围与保留行为

- 以 [桌面浏览器原设计](desktop-browser-design.md) 和 [本地 HTML 设计](desktop-browser/html-migration.md) 为起点。本稿更新单身份、网站权限、历史备份选项及远控策略。保留主工作区、独立窗口、原生网页表面、浏览器偏好入口、关闭保护、系统浏览器选择和终端操作习惯。
- 一个 Taomni 资料空间内提供多个普通身份、独立的持久远控环境和临时无痕环境。保持不同应用资料空间隔离。保持用户主动访问开发站点、内网服务和离线项目的能力。
- D35 优先于任何旧版自动转换假设。新模型建立独立的空白默认身份，保留旧环境。用户未选择导入时不读取旧会话启动、不搬动或删除旧数据。当前不安排批量迁移工程。D7 的密钥管理和 D23 的主动备份恢复分别处理。
- 不重做 Taomni 工作区布局，不接入额外的第三方在线信誉服务，不新增自定义 CA 管理器，不以版本低为由禁用可正常运行的引擎。D17 的 Linux 沙箱提示独立处理。

## 2. 审核依据与证据边界

基线为 `security/browser-audit-20261219 @ 641e13b61`，与 `2cda7afb1` 的提交差异仅为 [审计 A](../docs-issue/tao-browser-security-audit-20261219.md) 和 [审计 B](../docs-issue/browser-security-audit-20261219.md)。[综合复审 C](../docs-issue/tao-browser-security-reaudit-20261219.md) 来自工作区。三份均为静态材料。本文复用报告和代码中的产品接口，不增加新的漏洞结论或运行时结论。

- 按讨论清单保留 01–49。每项的原编号、证据强度、预期结果及验证编号见 §15。多个编号可共用一个行为契约。平台缺口、产品增强和已报告故障分开验收。
- C 对 V12 的更正优先。已有逐跳策略，最终地址比对还承担续传一致性职责。M4/V14 的站点清除与 V13 的代理切换分别验收。
- V2 的共享登录态、H1 的实际显示、H3 的运行时影响、H4 的有效沙箱、V5 的平台覆盖、V10 的建议名与最终路径、V16 的证书默认行为仍有条件或分歧。逐平台保留基线和结果，不根据配置项推断实际生效。
- §15 中待核项先核对已有行为及平台支持。仅在未达验收结果时安排对应修正。符合预期也要记录平台、版本和证据。D9、D12 等有意保留的产品选择单列剩余限制。

## 3. 已决范围与追溯

[六轮记录](../docs-issue/tao-browser-security-decisions-20261219.md) 中的 D 编号沿用为用户决定的稳定 ID。下表按实施依赖归组，每个编号的首要验收见右列。§13–14 定义同号 AC、V 和负责的 TASK。

| 决定 | 用户可观察的结果 | 验收 |
|---|---|---|
| D1、D25 | 用户主动访问内网，导航与地址栏一致，证书错误可理解且严格处理 | AC-02 |
| D2、D13 | 远控保留独立登录态，与普通身份执行相同安全规则 | AC-12 |
| D3、D26 | 本地项目能加载关联资源，目录和联网分别授权 | AC-11 |
| D4、D6、D10、D12 | 新身份默认直连，WebRTC 默认禁用，系统引擎保护状态可见 | AC-04、AC-13 |
| D5、D15、D27 | 下载确认、限额、续传及重名处理 | AC-05、AC-06 |
| D7、D22、D23 | 保护本机数据，分类清除并可选择备份内容 | AC-10 |
| D8、D11、D16、D24 | 独立无痕、按站点和期限授权、外部应用确认 | AC-09 |
| D9、D17、D37 | 版本仅提示，Linux 沙箱例外明示，平台能力据实呈现 | AC-13 |
| D14、D20、D32 | 插件按能力授权，升级继承，授权集合不扩张 | AC-03 |
| D18、D28、D34、D35 | 多身份创建、停用及删除，旧环境保留 | AC-01、AC-07 |
| D21、D29、D30、D31、D33 | 选身份、移窗、规则优先级及恢复 | AC-08 |
| D19、D38 | 站点快捷入口、全局设置和窄窗头像按钮 | AC-14 |
| D36 | 分阶段提交，三端回归和审核结果逐项留痕 | AC-15 |

**设计建议与用户决定的边界。** 以下接口和存储划分由设计稿提出。下载配额先按应用资料空间统一计算，避免切换身份后重复占用预算。最后一个无痕窗口有未完成下载时建议先提示，允许取消关窗；确认结束后清理临时任务。两项是待实施验证的细节，未作为用户新增决策。

## 4. 所有权与共享契约

### 4.1 既有接口与改动位置

| 路径 | 职责与保留点 |
|---|---|
| `src/lib/browser/openWebLink.ts`、`openBrowser.ts`、`openLocalHtml.ts` | 从模块选择系统或内置浏览器。保留指定系统打开、OAuth 外部流程和一次性覆盖。仅在目标为内置时解析身份。 |
| `src/components/browser/BrowserWorkspace.tsx`、`BrowserDetachedWindow.tsx`、`BrowserSurface.tsx` | 主窗与独立窗共享宿主布局，按窗口管理原生表面、焦点及遮挡。 |
| `src/stores/browserStore.ts`、`src/lib/browser/browserChangeReducer.ts`、`src/lib/ipc/browser.ts` | 窗口局部投影、协议编解码、订阅和清理。保留 `BROWSER_PROTOCOL = 1` 的既有消息语义和 `browser://change`。 |
| `src-tauri/src/browser/commands.rs`、`service.rs`、`session*.rs` | Core 确认调用来源及窗口、管理租约、应用动作、发布快照。维持 `browser_request_open`、`browser_open`、`browser_apply`、`browser_snapshot`、`browser_release`。 |
| `src-tauri/src/browser/platform/{windows,macos,linux}/` | 拥有原生视图、存储与网络环境。实际出口、身份隔离、系统对话框、进程与 OS 输入以原生结果为准。 |
| `src/stubs/commands/browser*.ts` | 同步状态、错误和事件顺序，供界面测试。模拟状态不能证明原生隔离、磁盘清理或请求行为。 |

### 4.2 拟新增契约（设计选择 DEC-01）

由 Core 持有身份目录和每个环境的运行状态。选择稳定 ID，避免重命名或同名身份改变授权。下表字段为拟新增的跨端约定，TS 使用 camelCase，Rust 使用 snake_case 并按 camelCase 序列化。

| 对象 | 字段与约束 |
|---|---|
| `BrowserContext` | `kind = regular / private / remote`、`contextId`、`generation`。普通环境另有稳定 `identityId`。应用 profile 及其代次由 Core 取得。无痕 ID 仅在本次会话有效。 |
| `IdentitySummary` | `id, name, avatarRef?, color?, state, isDefault, revision`。列表不附站点数据、登录信息、下载路径或代理密码。 |
| `BrowserBinding` | 将已有 `mountId, leaseId, epoch` 绑定到窗口、上下文、页组及代次。每页只有一个窗口所有者。同一窗口切换后旧请求失效。 |
| `CapabilityState` | 在现有 `BrowserCaps` 和 `limitations` 上扩展能力名、`available / limited / unavailable / unknown`、`detailId`、实际生效值和是否需重建。未探测时不显示成功。 |
| `AccessDecision` | 将请求号、原窗口、操作主体、能力、身份集合、有效期和决定绑定。普通站点主体为源，插件主体为 Core 注册的模块身份，二者分开持久化。 |

拟在 `src/lib/ipc/browserIdentity.ts` 和 `src-tauri/src/browser/identity/` 定义下列接口。旧客户端只解析已有操作，未指定身份的打开请求依 D31 路由。若现有消费方不能兼容新增字段，先做协议协商及契约测试，不静默改变旧载荷含义。

- `browser_identity_list()` 返回普通身份摘要、默认 ID 和目录修订号。`browser_identity_apply({requestId, expectedRevision, action})` 覆盖创建、编辑、设默认、停用、启用、删除。修改成功返回最新目录，重复请求返回同一结果，冲突要求重读。
- `browser_identity_activate({requestId, identityId, mountId})` 在目标可用后才提交切换，返回绑定和首份快照。失败保留原页组、焦点和下载。跨窗交接仍走现有 take/ack，超时退还原所有者。
- `browser_decision_resolve({requestId, choice, scope?})` 只处理 Core 已发出的待决项。目标关闭、授权过期、身份更换或重复提交时丢弃过期决定，返回原因和重试入口。站点和插件授权不可相互转换。
- 拟增 `browser://identity-change` 仅投递目录修订号。现有窗口事件限制在匹配租约内。重复或过期事件不写入状态，序号跳跃时重读快照。卸载、失效、退出时取消监听和待决 UI，释放视图引用，持久下载由后台任务持有。
- 错误统一提供可翻译原因、是否可重试和原请求号。权限拒绝不循环弹窗，平台不可用显示原因，版本冲突提供刷新，部分清理失败返回分项状态。错误、截图和日志隐藏敏感值。

## 5. 身份、窗口与生命周期

1. 首次使用建立一个可用的普通身份。创建时校验名称，头像与颜色可选，默认直连。可勾选复制搜索、代理配置、收藏、下载或 HTML 偏好，形成独立副本。凭据引用必须在目标范围可用，否则要求重新配置。目录授权、站点权限及插件许可不随偏好复制。
2. 主窗口一次显示一个身份的整组标签，切换保留各自选中页、草稿和页面状态。独立窗绑定单个身份，可并行登录。同身份移动沿用 `transferCoordinator.ts`、`transferHandoff.ts` 和原生交接。独立窗口关闭并回所属身份，在后台并回不得替换另一身份的活动页。
3. 跨身份操作只在目标身份重新打开可导航网址，保留原标签；不转交表单提交、历史栈、本地文件授权或登录状态。用户取消或目标停用时原页不变。
4. 应用或插件发起的普通链接按明确选择、域名、模块、默认身份依次匹配。规范化主机后精确主机和端口优先，子域名取最长匹配，重复同优先级规则在保存时提示解决。网页内部跳转保持身份。命中停用或已删除目标时提示另选，不自动用其他身份登录。
5. 重启保留上次活动普通身份，默认先询问该身份是否恢复。暂不恢复保留入口，不自动激活其余身份。可选新标签、自动恢复当前身份、启动时选身份。自动恢复也要等待 Vault、站点隔离和代理准备就绪。
6. 停用前列出窗口、草稿和任务，取消则不改变任何对象。提交后暂停下载、禁用关联规则与授权，保留资料。重新启用恢复可用性，下载仍由用户显式恢复。永久删除须选好替代默认身份、处理未完成任务和绑定规则，至少保留一个普通身份。清理失败记录待重试项，不复用其 ID，不删除下载成品。
7. 无痕窗口共享本次独立临时环境，可选独立代理。最后一个无痕窗口关闭前说明未完成任务，允许取消关闭；确认结束时终止未完成任务并清理临时资料。无痕不写普通历史、检查点、持久授权或备份。远控持久化规则见 §9。

## 6. IPC 与插件权限

**DEC-02 · 授权的持久化单位。** D14、D20、D32 已定。由 Core 将「现有全部普通身份」展开为授权时的身份 ID 集合。以模块注册身份、能力 ID、授权身份 ID 和所属应用资料空间为键，版本仅作记录。这样同一插件正常升级保留授权，新能力和以后新增身份分别询问。不得使用未来自动匹配的通配符。

**2026-12-20 P1 信任边界确认。** 用户确认既有签名模块（`src/lib/pluginLoader.ts` 动态 import、`PluginTabPane.tsx` 同 realm 渲染）视为完全可信；当前仅保护独立窗口身份和真实来源，不宣称同一 JS 上下文内插件间强隔离。独立插件窗保留普通网页打开和链接路由读取，以及已登记的 Mail HTML 临时副本只读交接，不直接管理浏览器身份、设置、授权或数据。附件交接绑定原始调用窗口、文件身份、profile generation 和 requestId，只允许浏览器 shell 领取一次性新 token；不宣称在完全可信的签名插件间证明模块身份。若后续要求对同 realm 中受损签名模块实施独立强制授权，须先另行批准 renderer 隔离方案。DEC-02 现有 Mail 只读 HTML 附件契约使用 Core 登记模块、能力、普通身份与应用资料键的授权矩阵。已登记的现有身份在批准时展开；无痕和远控不继承。TC-BROWSER-053 与本地真实附件/策略用例区分已实现检查和待执行的三端验收。

- 模块可直接请求打开普通网页，遵循链接偏好与 D31。权限由 Core 的模块注册、来源和实际窗口上下文确认。网页没有宿主 IPC，模块通过既有插件 API 和批准的共享契约请求能力，不依赖核心 crate 或相互调用。
- 其余已提供的浏览器能力在首次使用时显示插件、动作、目标身份和范围，默认当前身份。决定前不得返回数据。对同一待决请求只展示和提交一次。拒绝或关闭不产生授权，权限管理页可查看及撤销；撤销后未完成的读取不得继续回传。新增模块契约同步 manifest、权限、注册表和兼容测试。
- 从身份 A 查看下载记录或执行定位、取消、保存、覆盖时，后端按身份和窗口归属确认实际任务。跨窗并回使用既有交接流程；同一请求保留请求号和原目标。仍存活的任务只向继任宿主投递一次，已失效的目标取消请求。
- IPC 中的代理信息只含模式、脱敏地址、凭据是否可用及错误状态。原生网络客户端经受限 Vault 服务解析凭据。更新服务、设置、浏览器、下载的调用方分别保留功能，界面和日志不接收密码 URL。

## 7. 导航、网络与网站权限

### 导航及站点身份

将输入、页内跳转、重定向、新窗口、事件提交与失败页统一到同一套规范化和校验规则。顶层文档提交时才更新地址、站点信息和历史。子框架、前一次导航或已经移交的标签事件不得替换当前顶层地址。无法确认已显示页面的地址时停止展示该内容，显示错误和返回入口，禁止旧站点标识覆盖新页面。保留草稿与已提交地址的区分、中文输入法确认及后退前进。

用户主动访问本地开发站点与网页发起的网络动作分别处理。Core 统一描述来源、目标地址类别、动作和授权状态，导航、子资源、下载、本地 HTML 和远控采用同一基础策略。按实际网络出口判断地址范围，保持代理端解析语义。需要站点授权时在发出请求前完成决定；无法保证强制限制时不开放对应操作并解释平台原因。不得依赖网页脚本实现宿主承诺。

保留显式 HTTP 的可见提示和裸域名默认 HTTPS。证书错误页提供真实原因、证书详情、返回、重试、系统信任说明与显式系统浏览器入口，说明外部环境可能不同。不可自动转出或在内置浏览器忽略错误。

### 网络与权限的实际生效

- 已实现的来源判定：主动地址可访问开发站点；本次 Core 请求只预准完整目标；顶层提交后仅保留同一物理视图、相同协议/主机/端口的开发来源。原生页面不能仅凭手势、重定向或当前地址栏取得其他本地来源；WK 使用实际发起 frame 的 securityOrigin，GTK/WebView2 缺少 frame 身份时仅接受原生请求的 [same-origin Fetch Metadata](https://www.w3.org/TR/fetch-metadata/) 或原始 Core 目标。不同地址族的本机别名仍受应用保留端口保护。已配对的手机用户原有主动地址入口保留；网页并不因此获得远控或桌面批准权。TC-BROWSER-069 仅编写。URL-only 处理不证明 DNS 实际出口或全部子资源/WebSocket 已拦截：后者须逐平台独立取证，不做本机额外 DNS 探测。
- 新建身份使用 `none` 直连，显式绕过系统及环境代理。`app` 使用设置代理，`custom` 按身份保存独立配置。复用设置表单与后端解析。界面区分已保存值与当前生效出口。代理变更需要重建时先做离开保护，取消保留原配置，重建失败不标记成功。代理失败阻止相关网络活动，检查或修复后由用户重试。
- 下载记录绑定身份和发起时的网络配置修订号，恢复前发现配置变化时明确说明并重新确认出口。WebRTC 在所有模式默认关闭；站点获准后仍需满足实际出口约束。摄像头、麦克风、定位、通知、剪贴板、弹窗、连续下载、本地网络和自动播放分别管理。系统拒绝优先，展示系统设置指引。
- 每个决定由身份、站点来源、能力和有效期限定。一次仅消费当前请求；会话授权在身份运行会话结束或主动撤销时失效；持久决定仅在对应身份有效。无痕不落盘。系统引擎的第三方 Cookie 和跟踪设置保持默认；自带反钓鱼能力在可用时优先启用，说明系统联网及控制范围。
- 外部协议确认展示发起网站、应用与可展开的目标，敏感字段默认遮盖。仅允许一次、按网站与协议记住、拒绝都绑定当前目标。普通网页弹窗显示目标站点并与外部应用授权分开管理。

## 8. 下载生命周期

`BrowserDownloadsPanel.tsx` 展示 `src-tauri/src/browser/download/` 中由原生端持有的任务。保留引擎管理与托管下载两种路径。请求需要站点会话、一次性语义或响应身份不明确时，保留原生响应或明确提示不可继续。

1. **确认前**　展示来源、文件名、已知类型和风险提示。统一处理建议名与最终路径，防止不可见格式字符造成误读。危险类型或内容和扩展名不一致时二次确认。沿用 D15 初始参数（总并发 5、单站 3、待确认 10、待确认临时空间共 256 MB、低于 1 GB 警告），先按应用资料空间统一计量。每次只显示一个保存对话框，关闭或过期释放预留。
2. **保存**　用户确认后不设单文件大小上限。默认自动重命名，保留两份、另选路径、取消、确认覆盖都考虑在途及等待恢复的预留。由原生端记住用户确认的目标和当时文件身份，发布前变化时再次询问。保持去重，同一资源不得因切换窗口重复创建任务。
3. **传输**　显示连接、下载、校验、发布和最终状态，始终显示收到的字节数，已知总量显示比例，否则使用不定进度。下载重定向继续逐跳校验，拒绝不安全降级。暂停或取消须停止网络 I/O，视图关闭不隐式取消。中断时隔离安全分片，明确取消后按用户选择处理分片。
4. **恢复与发布**　检查最终资源身份、Range、Content-Range 和强校验信息。无法证明连续性时不追加，明确提示重新开始。完整响应不得覆盖既有的可信摘要要求。校验可用摘要、文件身份与平台来源标记后原子发布。标记失败时保留未发布状态，说明原因和可执行的重试步骤。完成后不自动执行。清除记录、删除身份不删除用户保存的成品。

### P1-DL-ORIGIN-v2（2026-12-21，用户确认）：下载来源分级与顺畅确认
替代 §13 Round 5/6 对 E5「所有首次下载回调必须确定具体文档/导航 ID」的要求，仅调整下载归因；§7 顶层导航/旧事件校验及其他安全边界不变。三端原生回调并不总是暴露可验证的文档 ID。**不猜来源、不重复请求、不让正常下载因文档 ID 缺失而无故失败。** 既有下载确认、路由、限额及恢复契约保留，不为每次导航或每次下载重建视图、不为单纯文档归因缺失额外弹窗。

| 原生证据 | 处理及用户选择 |
|---|---|
| 实际原生下载对象/可信 Core 发起入口与请求、响应、物理 view、owner（现行 profile/driver、tab 与合法窗口归属）、生效出口修订、方法、Cookie/凭据、最终 URL、重定向链均可按既有契约核验，明确匿名安全 GET | `ManagedGet`；按原确认/保存与续传流程处理，不额外提示。必须能证明同一次请求与重放安全，不以回调时 current nav/URI、相同 URL、时窗或观察队列唯一命中推断。 |
| 真实原生 operation 与活跃物理 view、owner、配置出口可验证，但具体文档/请求重放证据缺失或会话/一次性 URL/非 GET 等不能重放 | `EngineManaged`：仅保存原生单次响应，沿用私有临时文件、原保存确认、风险提示与限额；禁止构造 GET、跨请求借用 headers/validator/redirect/方法、取消后再请求。文档未知则内部标明未知，不冒认当前 B 页面；来源 UI 用真实下载目标的脱敏域名/已证事实，不把 B 的地址、标题或站点身份当发起来源。正常安全原生响应不加二次确认；当重放/续传受限或有实际可管理风险时在原确认/错误提示内解释，可选择继续保存当前原生响应（仅满足门禁时）、取消、返回原站由用户主动重新发起。 |
| 物理 view/operation、owner/profile/窗口移交、有效路由或权限无法证明，视图已退役/隔离/崩溃，Vault/网络阻断，或 URL/响应违反硬性安全策略 | 拒绝当前未成立下载并精确取消自身、释放 deferral/intent/capture/私有临时文件；不建立 offer/task、不得归到新 view/窗口/身份或用当前 route 补写。若有可信当前用户归属，可给脱敏原因和明确可操作选项（取消、返回原站、检查/修复网络或权限后主动重试，或原设计允许的显式系统浏览器入口并说明出口差异）；不自动转出、不允许以确认绕过身份/授权/Vault/禁用地址/网络门禁，不将不可信 URL/私有数据投递给继任者。 |

**具体契约。** 入站时从平台实际 sender/download.web_view/受保留的确切 policy action/response/download 对象证明原生 operation 的物理视图身份（独立 incarnation，不能用 tabId/当前 epoch 假造）；用所属 driver/profile 与该 view 实际配置的生效出口的不可变标识、tab 及有效 owner 绑定，复用已有 Core 路由修订/会话生命周期，不提前实施 P2 多身份储存。document/navigation 为可选且只有因果证据才赋值。Windows 资源观察及 DownloadStarting 不自带 NavigationId、Linux 同 view 页面导航缺 document ID、macOS policy response 不自带 WKNavigation 时不补写当前导航；必要时丢弃未经证明的 observations，仅在 exact operation/native 单次响应及安全准入证据足够时降级 EngineManaged。跨导航 A→B **仍是同一个有效物理 view/同 owner/profile/同有效出口时**，允许原生 operation 以原生响应归到该标签/所有者而不归到 B 文档；这是用户批准的有限调整。开始后异步 Cookie/probe/deferral、offer 前以及 Core 接收队列中重新核验不可变 binding；禁止晚到事件凭当前 tabId 或 `MAIN_WINDOW` /当前 route fallback 授权。发生 owner/driver/view/route 变化时，仅在已证明的原有合法转移协议下保持原 owner 任务或精确迁移（不能以现 owner 猜测）；未建立、不明归属的请求拒绝/清理，已建立 transfer 独立于导航、依既有关闭/移窗/路由/Vault 规则继续或暂停。不能保证 native 响应/逐跳地址约束时拒绝并说明。内部 route key/凭证、header 内容、敏感 URL 查询不进提示或日志。最小改动复用 `ViewOrigin`/平台 guard、`DownloadRequested`、`download/session_events.rs`、`ObservationQueues`、`plan_interception` 与现有 offer/notice/选择保存流程；确需新增可选原因字段时保持兼容、翻译与测试，不新增复杂权限 UI。

**2026-12-21 补充决策（用户确认）：** 原始 URL 与最终 URL 相同不能证明完整中间重定向链。Windows、Linux、macOS 当前 native 下载入口均先保存原生单次响应；只在以后具备完整可信链与其他匿名重放证据时启用 ManagedGet。正常下载仍沿用一次保存选择，不追加确认；任务面板在实际原生下载进行中说明无法暂停/续传、中断后须回原站重新发起。保留 ManagedGet、校验器、断点续传实现和原有用例断言，TC-BROWSER-013 的依赖独立 GET 的部分暂时不能通过，后续专门恢复，不以降低既有断言掩盖能力缺口。新增 TC-BROWSER-036 计划验证三端公开 GET、一次性 GET、POST、认证下载确切单次原生请求和成品摘要；仍需逐跳地址硬门禁实证。

**2026-12-26 Linux 实现补充，待评审。** 在已经提交的回环开发站点，独立 WebKit 脚本世界只处理主框架真实、未取消的同源链接点击。来源取自实际窗口安全源，目标取自浏览器解析后的链接。每次提交轮换仅供扩展与视图使用的令牌，Core 复核页面、代次和已有授权。普通无修饰键的 `target="_blank"` 链接取消网站默认动作后，由 Core 创建无 opener 标签。脚本弹窗、表单和跨来源请求仍需经过原有拒绝策略。

Linux 用户按住 Shift 单击同源的 `<a download>` 链接可明确选择 Core 匿名下载。当前只支持已经核实的直连回环出口。首次 GET 前查原视图的站点 Cookie，拒绝登录和一次性地址。独立客户端禁止环境代理、凭据和重定向，实际响应须为 200 附件，复核 Cookie、视图归属和出口后才允许进入原保存流程。后续传输、续传和重试继续禁止重定向及设置 Cookie 的响应。失败时不再发起原生请求。普通点击继续保存单次原生响应。TC-BROWSER-013、052 用真实 Shift 单击覆盖此入口，TC-BROWSER-036 保留普通点击的单次请求检查。

**AC-DL1–DL6（P1 下载入口，必须）：**
- DL1 可信匿名 GET 及完整请求证明走原 ManagedGet 正常路径；缺 document ID、方法/重定向/凭据事实时绝不误升级，合法明确 EngineManaged 单次响应可保存，服务端计数证明不重放。
- DL2 A→B 同 live view/owner/profile/route 的首次 request/response/Starting 晚到及同 URL 时，不用 B 的导航/站点归因或借用 B 的观察证据；仅按已证明 native operation 持有原生响应；已绑定等待中的下载同条件可继续，无额外 modal。实际三端可用 API 与生产路径测试正反例。
- DL3 view 重建、关闭、移窗/合法移交、profile generation 或生效出口变化（包括相同配置名的 revision 变化）、Vault 锁定、无实际原生 operation/source、未知 owner、旧回调在 Core 队列抵达时，不能建立错误 owner/route offer/capture；精确释放私有临时文件且不取消已成立任务。拒绝无秘密泄漏，不把 old A 提示显示给无关 B。
- DL4 用户正常保存/取消流、真实认证/POST/一次性下载保留；可管理风险复用原确认（仅一次、必要提示和可用选择）；硬性拒绝给安全恢复指引而非越权“仍然下载”。风险提示/确认不等于来源证据。
- DL5 决策/观察/intent/redirect evidence 容量严格有界，按已证 origin 生命周期回收且不误放宽；对缺失、跨 origin、冲突及溢出作为 Unknown；不污染真实独立 native operation，不因长时间使用永远降级后续正常来源。
- DL6 真正从平台入口到 Core offer/拒绝的 tests，含 pending/probe/异步入队、跨 view/route/owner、同 URL/不同 URL、正常合法下载以及关闭/移窗后已成立任务；保留旧 AC-R1/R2/R3（除本处明确调整的 E5 文档级下载归因约束）、TC-BROWSER-003 真实验收。mock/纯模型不是原生平台通过证明。

## 9. 本地 HTML 和远控

**本地项目。** 在 `src/components/browser/local/`、`src/lib/browser/openLocalHtml.ts` 与 `src-tauri/src/browser/local/` 保留编辑草稿、控制台、设备预览及移窗。脚本和正常关联资源可用，目录读取与外部联网分开授权。原生层限制文档可加载的资源和导航，网络关闭时对所有外部通信使用同一限制。展示实际读取范围、脚本和联网状态。不能满足断网条件时给出受限预览说明，不显示虚假保证。

选择目录时展示规范化路径、子目录范围和当前身份。允许仅本次或记住项目，在设置中可预先添加、撤销。持久记录只保存批准的范围及平台授权引用，重开时重新核实目录身份；运行期令牌随窗口和文档生命周期更新。临时文件保持单文件范围。网络开启仍遵守 §7 和本地 HTML 独立代理偏好。撤销后刷新已打开预览的实际状态，保留未保存编辑。

**远控。** `src-tauri/src/mobile/desktop/browser.rs` 沿用既有远控调用与窗口生命周期，由 Core 分配独立持久上下文，复用普通浏览器的 URL、网络、下载、弹窗和权限规则。远端请求不代替桌面授权。用户在远控环境中登录后，下次远控可恢复站点允许持久化的登录态。远控不可借用主壳、普通或无痕存储。独立持久存储不可用时准确报告限制，不承诺登录保留。

## 10. 存储、备份与清除

| 内容 | 持久化和恢复约定 |
|---|---|
| 身份目录、默认选择、规则、偏好、收藏 | 在应用资料空间内按身份分区。目录变更和规则变更在同一事务内提交。备份保存可移植设置及身份关系，恢复后验证关联 ID。 |
| Cookie、缓存、站点存储 | 每个普通身份及远控独立使用引擎存储，无痕临时存储。无论本次是否打开过视图都能定位对应清理目标。不纳入备份。 |
| 浏览历史、检查点、最近关闭 | 复用 Vault 和系统存储保护每身份的敏感数据。普通历史沿用 30 天保留，备份默认排除历史，可选加入。会话恢复数据保持本机范围，无痕不写入。 |
| 权限、密钥与凭据 | 密钥不随密文目录一起导出。代理凭据由 Vault 策略管理。备份恢复后重新询问插件和网站授权，不恢复运行期租约或临时文件授权。Vault 不可用时提示解锁或恢复，禁止生成新密钥覆盖原数据。 |
| 下载任务及诊断 | 下载任务日志、分片和成品不随浏览器备份。日志只记录必要的匿名请求标识、阶段、状态和原因码，避免完整 URL、私有路径和凭据。 |

清除从当前身份开始，可多选普通身份。默认勾选历史、Cookie 和网站数据、缓存。下载记录、站点授权、会话恢复、外部应用和目录授权单独选择。支持最近 1 小时、24 小时、7 天、30 天或全部。引擎只支持更大范围时，事先展示差异，未经确认不得扩大删除。

提交前固定目标身份、类别、截止时间、受影响窗口及任务。取消无副作用。按身份和类别记录完成、未完成及失败原因，重试仅处理未完成项。删除代次阻止迟到事件回填。必须在实际存储清理完成后报告成功，不能依赖活动视图。明确普通清除的语义，不承诺取证级擦除。清理站点数据不改变当前代理配置或掩盖重建要求。

## 11. 界面与交互

**DEC-03 · D19、D29、D38，用户已定。** 保留浏览器工具栏中的身份入口与地址栏站点入口。常规图展示信息层次，窄窗补图按用户看图后的选择更新，优先于常规图的文字按钮。两图为拟议界面，均可用 draw.io 编辑。

![主窗 1280×800 中的浏览器局部、站点权限和授权范围示意](tao-browser-security/identity-v1.drawio.png)

![640×360 独立窗口收起和展开状态](tao-browser-security/identity-compact.drawio.png)

- **宽度适配**　常规宽度显示身份名。工具栏可用宽度不足时，身份按钮只显示头像，保留按钮位置及操作面积，不显示截短名称。展开后显示完整名称、当前标记和管理动作，长名换行、菜单可滚动。可访问名称包含完整身份，不能只靠颜色区分。窄窗仍在窗口标题保留身份，确保独立窗口可辨识。
- **导航与权限**　`BrowserToolbar.tsx`、`BrowserAddressBar.tsx` 和 `BrowserTabStrip.tsx` 保留原来的浏览入口。站点弹层说明真实来源、连接、出口和权限。无痕标识持续可见。弹层在发起窗口内展示，处理原生视图遮挡，关闭后恢复网页可见性。
- **全局设置**　扩展 `src/components/settings/BrowserSettingsPanel.tsx` 及 `settings/browser/`，提供常规、身份与规则、网络与代理、隐私与安全、下载、本地 HTML、关于浏览器。支持设置搜索、改动标记和恢复默认。列表为空提供添加入口。偏好即时生效并显示失败原因，复杂表单在独立编辑层保存，可取消，失败保留草稿。
- **错误与恢复**　复用 `BrowserErrorView.tsx`、`BrowserNotice.tsx`、`PopupConsent.tsx`。错误显示原因与下一步。忙时防重复提交，允许取消可中止操作。平台不支持时禁用且给出原因。清除、删除和覆盖说明对象、范围和后果，初始焦点落在安全动作。失效请求不自动落到切换后的身份。
- **输入**　头像按钮 Enter/Space 展开，上下键选择，Enter 切换，Esc 关闭并回到头像。弹层逐层关闭。中文输入法合成期间不提交。保留地址栏 Ctrl+L / ⌘L、查找 Ctrl+F / ⌘F 和当前终端的 Control 信号，按聚焦窗口分发一次。原生窗口菜单与 WebView 结果分开核对。

遵循 [UI-STANDARD](ui-standard/UI-STANDARD.md) 和 [ENFORCEMENT](ui-standard/ENFORCEMENT.md)。使用 `src/components/ui/`、MenuSurface、主题变量、翻译及窗口本地 `src/lib/appDialogs.tsx`。网页内容保持自身样式，Settings 字号与主题作用到宿主。§9 只沿用 EXC-NATIVE 涉及的系统选择器与原生装饰，不增例外。

| 表面 | 必须落实到用例步骤的规则举例 |
|---|---|
| 身份、站点弹层和标签 | UI-MNU-01、UI-MNU-02、UI-MNU-05、UI-POP-01、UI-POP-03、UI-TAB-02、UI-TAB-05 |
| 授权、编辑、删除、跨窗并回 | UI-DLG-04、UI-DLG-06、UI-DLG-07、UI-DLG-10、UI-DLG-12、UI-DLG-15、UI-WIN-01、UI-WIN-05 |
| 设置、错误与下载 | UI-FRM-04、UI-FRM-05、UI-FRM-07、UI-FRM-08、UI-FBK-03、UI-FBK-04、UI-SRF-04 |

## 12. 三平台能力矩阵

以下是各端需要证明的目标，均未实测。按运行时版本和环境分别记录可用性。不能保证身份或基础网络隔离时，仅阻止受影响的操作并保留本地资料入口。可选功能独立开放，其他平台不必等待。版本偏旧本身仅提示更新。

| 验收面 | Windows · WebView2 | macOS · WKWebView | Linux · WebKitGTK |
|---|---|---|---|
| 存储与并行身份 | 独立用户数据目录、环境和临时模式；重建后查实际出口 | 按系统能力使用独立持久存储或临时存储；冷启动清除、不借主壳存储 | 按身份分配数据与缓存目录，验证临时上下文清理 |
| 防护状态 | 核实系统信誉服务、认证与证书提示、网络切换 | 核实欺诈警告、认证挑战、主框架状态与代理切换 | 检查实际沙箱状态、跨站隔离能力、全屏退出与脚本交互。沙箱不可用按 D17 明示并允许用户决定 |
| 下载 | 保留系统来源标记、系统保存确认和最终文件身份 | 验证系统隔离标记和原生响应保存 | 验证来源元数据支持情况、文件权限与原子发布 |
| 窗口与输入 | DPI、窗口移交、原生菜单和输入法 | AppKit 应用菜单、原生红绿灯、Command 快捷键、焦点返回 | GTK 窗口、输入法、模态回收及全屏切换 |
| 共同边界 | 逐项记录网站权限、WebRTC 和请求前限制 | 同左，明确系统版本限制 | 同左，明确发行版及运行时限制 |

<a id="tasks"></a>
## 13. 实施任务与交付顺序

TASK 编号对应 D36 阶段。各阶段均要提交用户入口、失败恢复、对应 AC/V、保留行为回归与实际交付记录。§14 的每个 V 与同号 AC 配对。阶段退出条件是有证据满足所列验收，或将确实不支持的可选能力按 D37 展示、记录和验收。缺少证据不能按“不支持”处理。

| 任务 | 依赖 | 交付边界与落点 | AC / V 同号 | 状态 |
|---|---|---|---|---|
| TASK-P0 基础架构 | 现有基线 | Core 新建 identity、权限与能力类型，前端同步 IPC、store 和 stub，建立分区存储，保留旧环境。先测接口兼容、跨窗事件和清理顺序 | 01 | ✅ 已完成（2026-12-19，第 3 轮通过复核并提交）。identity/权限/能力类型与前端 IPC/store/stub 契约已落地，Vitest、`check:refactor`、`build` 均通过；身份管理 UI、P1–P7 内容不在本阶段范围。 |
| TASK-P1 基础安全 | P0 | `policy.rs`、`session_driver.rs`、`commands.rs`、代理服务与插件权限。先保护现有导航、窗口和凭据调用者；多身份开放后重跑授权矩阵 | 02、03 | 本轮 Review 必修项的代码修复及本地定向复验已完成（2026-12-20，修复候选随本记录提交）；独立复审、最终组合广域测试、三平台 native、签名 Mail、真实更新和授权矩阵仍待验收，AC-02/03 与 TASK-P1 均未关闭。应用、网页和本地 HTML 的设置及租约读写只发送脱敏配置和限时编辑标识；已存用户名、Vault 引用、真实会话 ID 以及认证 URL 不返回代理面板。实际测试目标由 Core 指定；手机代理继承仍在 Core 解析。TC-BROWSER-061 覆盖保存和重新打开后的隐藏状态，三端真实 Vault/出口未执行。 |
| TASK-P2 网络与下载 | P0、P1 | `network.rs`、`platform/`、`download/`、下载面板和代理设置。交付出口状态、权限基础控制、确认、续传和发布 | 04、05、06 | 本地候选已接入保存队列、来源和风险、目标身份绑定、在途/并发配额及释放、保留两份、摘要、来源标记和仅重试发布；代理资源预算、三端认证实现及失败不直连已有本地回归。真实出口/发布、未获可信原生重放的续传，以及 D6 WebRTC 全部保障未签收。 |
| TASK-P3 多身份 | P0–P2 | 身份目录、路由、标签、移窗、后台任务、停用和删除；新增身份后复验 V-03。多身份在本批完整交付 | 07、08 | 本地候选（不代表原生通过）：私有数据库、密钥、下载分片、三端引擎存储/缓存支持独立分区，并拒绝链接路径；主窗工具栏创建和切换独立服务，保留各自标签、收藏、下载及 Cookie，引擎隔离有 TC-BROWSER-040/041 用例。规则按精确主机/端口、最长子域、已验签模块和默认身份匹配，失效目标不回落，跨身份只打开已确认 GET 地址（TC-BROWSER-042/043）。停用与删除经 Core 短时影响确认、暂停及落盘，清理失败留下可重试墓碑；遇到未知文件时保留。主窗可编辑身份、设置默认、停用/启用/删除（TC-BROWSER-044）。创建可勾选当前普通身份的搜索、代理、收藏、下载展示和 HTML 偏好，凭据与许可不随副本复制（TC-BROWSER-045）。应用级代理更改前按稳定顺序校验所有存活身份的影响快照，后台只提供计数而不泄露浏览地址（TC-BROWSER-046）。启动可询问恢复、保留新页、安全就绪后仅恢复当前普通身份或启动时选身份（TC-BROWSER-047）。应用退出统一冻结普通、后台与无痕身份的原始窗口，按各自租约、修订号和一次回执整体确认；任一拒绝或变化均不提交。无痕未完成项只向主窗说明数量。三端真实退出与重启验收未执行。 |
| TASK-P4 隐私与网站权限 | P1–P3 | `preferences.rs`、`service_prefs.rs`、`history/`、`checkpoint/`、备份协调及站点面板。覆盖无痕、清除与恢复 | 09、10 | 本地候选（不代表原生通过）：普通身份的配置备份只输出白名单结构；历史须单独选择、解锁 Vault 且使用有密码的归档。浏览器引擎、下载和授权不入归档。恢复以全新本地身份重映射目录和规则，通过有界临时区构建完成后再一次替换目录，不继承旧站点、租约或授权。TC-BROWSER-048/049 已编写。无痕窗口使用独立共享临时上下文，GTK/WK 显式非持久存储、WebView2 强制 InPrivate，普通历史、数据库、会话恢复和任务日志不被复用。临时设置仅在内存；最后一窗有未完成工作须确认。TC-BROWSER-050/051 分别覆盖原生入口和浏览器预览能力边界。网站决定按物理身份、精确来源及能力保存，五种期限独立；无痕仅用内存。Windows 既有原生弹窗延迟接入，站点面板可重置当前来源决定。TC-BROWSER-056 已编写；WebView2 可将真实用户手势触发的定位、通知、读剪贴板、连续下载及自动播放绑定原生请求；无来源/无持久化控制/非手势/API 不支持则拒绝，不存引擎二份授权。Linux 设备回调无法证明发起来源，macOS/Windows 未核实独立的 WebRTC 传输约束，均不因此开放媒体。TC-BROWSER-057 已编写，未做原生验证。设置的清除审核冻结普通身份、类别与时间；历史、恢复、下载完成记录、站点与外部决定独立处理。扩大原生站点存储的范围需另行勾选，只重试失败组合；未挂载的 macOS 按身份定位持久 store。P5 已接入目录授权按范围清除并刷新活动文档。TC-BROWSER-058/059 已编写，原生范围验收尚未执行。外部处理程序只接受白名单协议、真实手势和同一已提交前台来源；WebView2 原操作保持延迟、确认实际应用或显示未知，展开时隐藏私密参数。只有原生、简单的邮件/电话目标且可确认系统处理程序才提供按站点+协议记住允许；复杂链接和旧引擎的可证新窗交接仍是逐次处理。TC-BROWSER-062 已写。未跑 browser/native。 |
| TASK-P5 本地 HTML 与远控 | P1–P4 | `local/`、远控入口、本地预览和授权设置，保护原有编辑和独立登录生命周期 | 11、12 | 本地候选（不代表原生通过）：普通文档默认仅加载原生端从已授权 HTML/CSS 中发现的有界关联资源；临时副本仍为单文件。界面明确区分原生加载器与未核实的 WebView 全面断网。系统目录选择和二次确认绑定实际身份与当前文档；支持仅此预览、记住、设置预置和撤销。记住的根按 OS 目录对象重验；撤销轮换令牌，保留文稿和原联网策略。TC-BROWSER-008、032、060 已编写。既有远控打开转入独立 Core 原生网站视图，壳只允许无脚本本地状态页；不授予远端管理/审批接口，不借用普通、无痕或主壳站点存储。Mobile Web 对持久可用、不可用、旧端未知分别说明。TC-MOBILE-020/021 已扩充。未执行原生或浏览器验收。 |
| TASK-P6 设置与交互 | P0–P5 各阶段已具备界面 | 统一 §11 设置搜索、交互、图标、翻译、能力状态与窄窗适配。重跑涉及的平台能力和所有权断言 | 13、14 | 本地候选（不代表原生通过）：地址栏站点信息只读取对应窗口当前已提交文档的来源与实际出口；Linux/macOS 原生证书能力按真实句柄查询，未提供数据时不作验证成功断言。TC-BROWSER-055 已编写，真实引擎与证书验收未执行。设置现分为七组，保留旧搜索锚点，新增身份管理/规则、当前身份下载展示及关于浏览器。读写下载展示校验身份、代次和前值；读取实际引擎、WebKitGTK 上下文和 API 设置与“未知/系统管理”区分。网页预览不合成桌面能力；TC-BROWSER-063 仅编写未执行。错误页只显示当前失败来源；证书校验失败不提供忽略或协议降级。只有已知 GET 的原始允许目标可显式交给系统浏览器，取消不外发。Linux 读取本次失败的证书字段，Windows/macOS 按真实回调原因映射，不补造缺失细节。TC-BROWSER-064 仅编写未执行。D17：WebKitGTK 默认请求启用沙箱。只有引擎明确报告不可用时，普通主窗才可为当前上下文在原生警示中作决定；默认保持阻止，批准本身不发请求，需手动重试，锁定或结束上下文即失效。未知、无痕和远控不开放例外。TC-BROWSER-065/066 已写，不能为测试关闭系统沙箱。Windows 从当前原生视图读取跟踪级别与 [SmartScreen 请求设置](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2settings8)，macOS 从已加载的 WebKit 框架读取版本，并读取 [WKPreferences 欺诈警告设置](https://developer.apple.com/documentation/webkit/wkpreferences/isfraudulentwebsitewarningenabled)。两端只请求启用内置信誉警告，不额外联网，不宣称 OS 服务实际生效。TC-BROWSER-063/067 已写，未作原生验收。工具栏按实际可用宽度与文字测量决定显示全名或仅头像；上下键切换候选、组合期间不提交，Esc 逐层返回。独立普通窗口的标题保留完整身份，只能查看当前绑定。TC-BROWSER-068 及两个 UI 契约已编写。 |
| TASK-P7 综合验收 | P0–P6 | 归并三端证据、重跑关联流程、核对 §15 和性能基线，回填未覆盖范围 | 15 及 01–14 | 已实现[离线证据索引及配对比较](tao-browser-security/release-evidence.md)，包含 49 项审核、15 项验收、三端四项原始指标。仅已执行的本地单测/静态门禁可单独计数；没有完整真实证据，阶段未关闭。 |

**P1 候选验证记录（2026-12-20）**：基线 `ee8d38c34d35693335d29bdc89271f13592f856d`。AC-02：统一 HTTP(S) 原生准入与提交校验，无法验证的顶层内容进入失败状态并释放视图；增加纯规则、会话状态及 TC-BROWSER-003 受控链接回归。仍需三平台确认旧导航/移窗的事件归属、证书详情和真实出错恢复。AC-03：独立插件窗仅保留普通网页及链接偏好入口，敏感浏览器命令要求本地浏览器 shell，应用代理读取/修改受来源限制；更新器由 Core 解析 Vault 代理并持有 Update 资源，不再将认证 URL 发往 JS。跨身份持久授权、撤销与在途读取的完整矩阵尚待实施；原有签名 Mail/本地附件和原生更新下载需复验。

候选本地证据：4 个 Vitest 文件 55/55、`pnpm exec tsc -b --pretty false`、`pnpm check:refactor` 和 `pnpm build` 通过。Rustup 无任何已安装工具链，`cargo test`、`cargo fmt -- --check` 未执行成功。QA 审计及选例被未改动的 TC-BROWSER-023/024/025 六项结果映射校验阻断，P1 新用例目录审计未产生新增错误；所有 native case 及签名环境仍未运行。不以这些记录关闭 P1 或声称跨平台已验收。

**P1 Review 修复记录（2026-12-20）**：Claude 审查原候选 `188108840de95be01d633e25ba48b948e7593633`（task `119f4d56-64e6-4786-99d0-982bf50805e0` round 1）。逐项修复：
- AC-02：原生拒绝先隐藏并停止实际视图，Core 在 UI 线程按当前拒绝 token 核对并销毁，不再按 Failed/error 文本去重；后继导航/视图不会匹配旧 token。清理历史能力，拒绝后旧 HistoryChanged 不再覆盖；初始化 blank 与后续顶层 blank 区分，macOS 无目标 frame 单独路由。新增 `browser/tests/security.rs` 可观测 MockTransport 回归和 DocumentGuard 单元测试，未以 mock 冒充 native。原生线程调度超时只记录清理未确认并失败关闭，禁止无条件销毁新视图。后续复核将发起原生调用的 `prepare_web` 与引擎实际开始导航的 `begin_web` 分开：调用失败或没有开始导航时保留拒绝 token，只有已准入的引擎导航才使旧 token 失效；增加相应回归。用户入口不变，保留 TC-BROWSER-003/R3、V-02-P1 的拒绝及恢复断言；该用例未模拟原生 API 调用失败，不能替代新状态机回归。
- AC-03：Mail 独立插件窗仅可为注册的 HTML 附件临时副本颁发只读、owner/request 绑定 grant。Core 原子轮换 token，保留路径/文件身份/期限/generation，由浏览器 shell 消费，重复请求返回原操作。其他插件控制权限不开放。更新器不传 target 时保留上游安装包选择；显式 candidate 校验。移除共享 `updater:default`，只给 main 的既有 Update resource download/install 权限，检查仍走 Core。上游认证代理 debug 日志加固是可选项，当前默认 Info；真实下载安装和代理出口未验证。
- 本地 MCP Rust 环境已有效，使用 `cargo +1.94.0 test --manifest-path src-tauri/Cargo.toml --locked --offline --lib` 按过滤器执行并用同一 Windows test executable 复验：browser::tests 121/121、document_guard_tests 2/2、platform::decide::tests 11/11、commands::origin_tests 2/2、session::tests 7/7、update::tests 6/6、proxy::tests 16/16（合计 165）。广域 `browser::` 匹配 473 项（含 filebrowser）：最终 445 通过 / 28 失败；主要为 download 网络/Windows 路径及 local/filebrowser 路径断言，不能认定本次回归已全部消除。Claude 同一任务 round 2 复验的是原候选 `188108840de95be01d633e25ba48b948e7593633` 的旧二进制（470 项）：默认并行 435/35、单线程 458/12（通过/失败）。稳定失败包括 Windows 路径/目录重命名语义，偶发失败包括下载 loopback HTTP 与 identity 毫秒时钟竞态；失败模块在 `ee8d38c..188108840` 无差异。该报告说明相关失败类别已存在，不能等同于 473 项修复候选的逐项新回归验收，也未重新构建候选；不在 P1 Review 修复中扩大范围修复这些独立基线问题。
- 前端 Vitest 19 文件 226/226，更新清单 14/14，TS typecheck、`check:refactor` 通过。修复 TC-BROWSER-023/024/025 六项错误动作/结果编号（未改实际断言、执行步骤或要求）；全量 QA audit --gate 与 TC-BROWSER-003 CI plan 均通过；native 三端计划已生成但未执行。新增 Rust 代码已 rustfmt，整库 fmt 仍有旧文件格式差异。P1 保持未关闭，需三平台 native 验证实际拒绝并释放视图、后续安全导航、blank/subframe/new-window 单独行为、签名 Mail 和 updater 实装与代理出口，以及完整授权矩阵。

- 本轮恢复复核（同分支未提交工作区，`prepare_web` 修复后）：重新编译的 Windows Rust 1.94.0 二进制按七组过滤器实测 `document_guard_tests` 3/3（含新增失败发起保留 token）、`browser::tests` 121/121、`platform::decide::tests` 11/11、`commands::origin_tests` 2/2、`session::tests` 7/7、`update::tests` 6/6、`proxy::tests` 16/16，合计 166/166、退出码 0。`openLocalHtml`、`updateService`、`updateStore` Vitest 46/46，五个本轮 Rust 源文件 rustfmt check、`pnpm check:refactor`、QA audit gate 与 TC-BROWSER-003 CI plan 均退出码 0。未重跑广域 `browser::` 或真实 native、签名 Mail、安装更新，不能以定向测试关闭 AC-02/03。

### P1 修复候选完成状态与下一轮审核

- **完成边界**：本次仅完成原候选的 Review 修复实现和本地定向复验，不等同于 TASK-P1 或 AC-02/03 已验收。原评审任务 `119f4d56-64e6-4786-99d0-982bf50805e0` round 1 为原候选代码评审，round 2 为旧二进制基线复验；后者不是对本次修复候选的复审。原始 round 1 日志尾部有截断，须在下一轮审核中恢复剩余发现并逐项裁决。
- **版本与范围**：分支 `feature/browser-security-p1`，原候选/本次提交的父提交为 `188108840de95be01d633e25ba48b948e7593633`。下一次审核应使用包含本节及全部修复的实际提交 SHA（先核对完整 HEAD，固定审核输入）；对比父提交与修复提交的完整差异，必要时对比 `ee8d38c34d35693335d29bdc89271f13592f856d` 至修复提交的 P1 全量差异。不得以旧任务副本或未提交工作区替代该版本。
- **下一次代码审核（待执行）**：使用独立 Claude 评审任务，按实际任务 ID、base、round 和证据记录结果，不直接沿用旧 round 2 的通过/失败数。优先复核以下必审项；逐项给出通过/不通过/证据不足、文件:行号、真实触发条件及修复建议，区分必须修复与建议，核对回归断言未被弱化。重新取得原评审完整发现；如无法取得，明确缺口并独立复核剩余 P1 范围。

| 审核项 | 回归与验收重点 | 当前状态 |
|---|---|---|
| P1-R1 / AC-02 | `session_driver.rs`、`driver.rs` 及三端原生适配：同错误先发生仍实际清理；拒绝 token 不误伤后继安全 view；原生调用失败/未开始不提前解除拒绝；隐藏、停止、条件销毁、超时与恢复全链路 | 实现与定向测试通过；待独立审查及三端 native |
| P1-R2 / AC-02 | 导航失败后的历史能力与迟到事件；初始化 blank、顶层/子 frame、macOS 新窗口和外部协议隔离；移窗及重建不污染后继页面 | 实现与定向测试通过；待独立审查及三端 native |
| P1-R3 / AC-03 | `update.rs`、updater capability 与前端：未显式 target 保留 DEB/RPM/MSI/NSIS 等包型选择，显式架构校验；合法 main resource 生命周期、代理配置/锁定/失败不直连回退；认证字段不泄露 | 实现与定向测试通过；待独立审查及真实安装/代理验证 |
| P1-R4 / AC-03 | `commands.rs`、`local/session.rs`、`session_open.rs` 及 `openLocalHtml.ts`：签名 Mail 独立窗口附件只读、源/owner/request/file identity/profile generation/期限绑定、单次 token 轮换、重放幂等、错误路径及合法网页打开保留；不得放开其他敏感 IPC | 实现与定向测试通过；待独立审查及签名 Mail native |
| P1-R5 / AC-02、03 | 保留行为、测试质量和完整基线对照：以新提交重新编译，复跑七组 Rust、相关 Vitest、静态与格式检查；广域 `browser::` 默认并行和单线程逐项与原基线比较，不按汇总失败数量推断回归；TC-BROWSER-023/024/025 映射修正未放宽要求 | 定向 166/166、46/46 与静态门禁已通过；广域及独立复审待验证 |

- **原生验收门禁（审核通过后仍必须执行）**：对确切提交组织 Linux/Windows/macOS 的 TC-BROWSER-003 等 AC-02/V-02 相关用例；补齐真实原生销毁/恢复、signed Mail 附件与 updater 的下载安装和出口证据，按 §14 逐阶段补齐 AC-03/V-03 的跨身份授权、撤销及在途读取矩阵。QA audit/CI plan 仅证明静态门禁与选例，必须记录实际运行的 SHA、case、平台、结果和证据链接；不能把未执行或独立基线失败当作候选通过。若审核发现必须修复项，先修复并重新审核该版本；关键证据不足时不得关闭 P1 或声称完整 AC 已通过。

### P1 第二次独立复核检查点（2026-12-20）

本次按用户要求由 ChatGPT 负责独立代码审核、验收及二次判定，Claude 本地代理负责必修项实现。复核输入为 `feature/browser-security-p1` 的干净提交 `312c8665a167cc87cb50e2c457f2ce16e1f5f882`；完整对照父提交 `188108840de95be01d633e25ba48b948e7593633`（39 个文件）及 P0 基线 `ee8d38c34d35693335d29bdc89271f13592f856d`（45 个文件）。原评审 task `119f4d56-64e6-4786-99d0-982bf50805e0` round 1 报告在第 6 项截断，未能恢复尾部；本次以实际代码、差异和测试独立复核，不将旧报告当作通过证明。

| 发现/验收 | 结论与依据（上述 HEAD 的行号） | 下一步 |
|---|---|---|
| F1 / AC-R1 / AC-02 | 必修：`src-tauri/src/browser/driver.rs:194-257` 的 begin_web 清除拒绝 token 但尚处隔离；macOS `platform/macos/delegates.rs:451-468` 在准入/下载路径调用，`delegates/document.rs:101-110` 的 URL KVO 可能提前恢复；三端 ensure_view 同 URL/pending 可以复用隔离视图，清理超时后仍隐藏的旧 view 可能存活。 | 拒绝隔离保持至明确销毁/安全重建，不因开始、取消、失败、下载、迟到 URL 解除；新 view 不受旧 token 影响。 |
| F2 / AC-R2 / AC-02 | 必修：macOS `platform/macos/delegates.rs:121-149,259-272,337-345,514-549,667-675`、Windows `platform/windows/handlers.rs:475-493`、Linux 的旧 runtime 回调需要生命周期验证；`session_driver.rs:216-237,308-351` 仅 tabId/Loading 无法排除旧加载成功/失败。 | 退役及隔离 view 的迟到状态、历史、标题、popup/process 事件不得影响继任 view；支持导航 ID 的平台匹配实际 ID，明确 Linux 无 native ID 限制，防止同步销毁回调重入。 |
| F3 / AC-R3 / AC-03 | 必修契约：`session_open.rs:96-129` 仅 caller + requestId 的重放缓存早于资源/grant 校验，冲突输入可错误返回旧操作；`service/checkpointing.rs:71-74` 的代次变化也需核对。 | 精确重复仍幂等；不同资源或 grant 的同 ID 请求拒绝、无副作用，核对调用窗口闭合及 profile generation 生命周期。保留受信任签名 Mail 的注册只读附件，不声称同 JS realm 模块隔离。 |
| F4 / Updater（用户确认延后） | `src/lib/updateService.ts:129-152,217-235`、`src-tauri/src/update.rs:81-97`：检查更新后缓存的原生 Update resource 可能继续使用当时的路由。若期间启用/更换代理或锁定 Vault，下载安装可能仍沿旧出口。 | **后续待办；用户明确要求保持当前缓存行为，不纳入本轮 P1 修复。** 后续单独设计路由/Vault 代次变更后的缓存重检、失效与非直连回退策略，并验证真实安装和实际出口。 |

本轮独立基线复验（在上述 HEAD、Windows 本地 MCP 环境执行）：七组定向 Rust 过滤器全部退出码 0；相关前端 Vitest 46/46；`pnpm check:refactor`、QA audit gate、TC-BROWSER-003 三端 CI plan 均退出码 0（仅选例计划）。同一 HEAD 广域 `browser::` 474 项：默认并行 442 通过 / 32 失败，单线程 465 通过 / 9 失败。已知失败集中于 download 网络/Windows 路径与 local/filebrowser 路径语义；必须以修复候选的逐项失败对比识别新增回归，不能以总数下降或旧二进制代替。三平台 native、签名 Mail、真实下载安装及实际代理出口、跨身份授权矩阵仍未验证。

实现交接：Claude task `27d12c56-b000-442f-bc31-45b1aefef797`，设计 P1-REVIEW-2，base `312c8665a167cc87cb50e2c457f2ce16e1f5f882`，round 1，范围为 F1/F2/F3 和对应测试，不改 Updater 缓存、不扩大到 P2 或独立基线问题。读取本记录时须先核对任务实际状态、round/base 与目标分支；本检查点创建时任务仍 running，尚无已验收补丁或本轮产品代码提交。代理结束后由 ChatGPT 完整分页评审对应轮次补丁、逐条裁决 AC-R1/R2/R3；必要时打回，核对回归、实际测试和跨平台缺口后再整合。P1 及 AC-02/03 继续保持未关闭。

### P1-REVIEW-2 实现提交候选 Round 1 复核结果（2026-12-21）

Claude task `27d12c56-b000-442f-bc31-45b1aefef797` round 1 在原 base `312c8665a167cc87cb50e2c457f2ce16e1f5f882` 已 succeeded；ChatGPT 固定 task/base/round 独立完整取得 42 页、52 个文件的补丁，按语义去除行尾噪声（12 个路径仅 LF→CRLF，无语义变更），逐项审查。**Round 1 不通过，不合入。** 以下为候选新行号（路径均相对于 src-tauri/src/browser，另注明的除外），不是当前目标工作区行号。

| 发现 / 验收 | 阻塞原因与修复验收 |
|---|---|
| B1 / P1 / AC-R1 | `session_driver.rs:111-119,45-79` 先按 epoch 丢弃陈旧 DocumentRejected，若 `session_tabs.rs:296-320` 已推进 epoch 而原生导航/路由派发失败，原 token 仍匹配且隔离 view 存活，却不再执行条件清理。分离 token 原子清理与 Core 状态代次检查，旧 token 不误伤继任者；补迟到 rejection、失败派发、超时/重试和真实 successor 回归。 |
| B2 / P1 / AC-R2 | Windows `platform/windows/view.rs:318-344,516-526` 更新 epoch 但保留旧 navigation ID，`handlers.rs:305-357,430-496` 可将 A 的完成/URI 事件标为 B；`view_guard.rs:46-48` 接受 None==None。macOS `platform/macos/view.rs:209-235,340-349`、`state.rs:86-93`、`delegates.rs:125-138,241-272` 同类，且 blocked_nav 绕过身份匹配。绑定真实导航身份与原代次，补 A→B（含同 URL）开始前/后迟到、取消、失败与正常恢复序列；检查 same-URL ensure 与同步重入。Linux 无 per-navigation ID 的限制继续如实记录。 |
| B3 / P1 / 编译 | `platform/macos/delegates/ui.rs:35,74-84,130,201-209` 的类型及构造函数仅 pub(super)，`delegates.rs:30` 重导出到更宽范围供 sibling 使用；Rust 可见性不成立。调整最小可见性并以实际 macOS 类型检查/CI 验证；此次为静态发现，未运行 macOS 编译。 |
| B4 / P2 / AC-R3 必修契约 | `session_window.rs:232-236` 只按 target_window 清重放缓存；caller label 可复用（`src/lib/pluginTabWindow.ts:14-18`、`src-tauri/src/windowing/mod.rs:41-47,90-98,172-179`）。源 plugin 窗关闭而目标 browser 窗仍存活时，重建同 label 继承旧请求冲突/结果。补 caller 生命周期清理及重建用例，保持精确重放、冲突无副作用、签名 Mail 只读授权。 |
| B5 / P1 / AC-R1/R2 | `platform/macos/delegates.rs:461-478` 的 didBecomeDownload 忽略 origin view，`delegates/ui.rs:87-114`、`downloads.rs:139-229,296-342` 按 tabId 发初次下载请求；隔离/退役后迟到的新 intake 仍可能归入继任页面。新入口绑定 origin/lifetime，拒绝退役来源而保留合法已建立的在途下载。 |

本轮通过/部分通过：sticky DocumentGuard 及三端隔离 view 重建方向合理；原生视图 origin/retired 守卫、精确 source/resource/grant fingerprint、profile generation 清理以及冲突无副作用等已有实现和针对性断言，但 B1/B2/B4/B5 使 AC-R1/R2/R3 的整体验收仍不通过；macOS 编译门禁 B3 阻塞。候选的 3 项新增 Core 回归未覆盖上述关键次序及 caller 销毁。代理报告 Windows 定向 Rust 通过（含 document_guard 3、security 5、browser::tests 124、Windows tests 4），Vitest 16/16、rustfmt/refactor/QA audit/plan 通过，local::tests 38/39（既有 Windows canonical path 失败）；未完成 Linux/macOS 类型检查/原生 QA、签名 Mail、真实安装/出口及广域基线逐项对比。以上为代理报告，不是目标提交复验。

已用 `continue_agent_task(expected_round=1)` 将 B1–B5、回归验收、原行尾恢复及去除无关改动交给同一 Claude 独立副本；服务器已确认 round 2，末次核对为 running，同 base。F4 Updater 仍按用户决定延期、保持缓存行为。后续：轮询 round 2，完成后重新从 offset=0 取得全补丁并按所有 AC 独立复审；错误/阻塞先分析；不得应用未审轮次。仅在必修通过后核对目标工作区/HEAD、整合确切轮次并在目标提交重新运行试验，比较单线程/并行失败清单，按原门禁完成三端 native、签名 Mail、实际更新/代理出口以及 AC-03 授权矩阵后才可关闭 P1。当前本轮无产品代码合入或提交。

**环境中断恢复检查点（2026-12-21）。** 用户报告本地 Claude 环境重启，MCP 确认上述 task 的 round 2 为 failed，原因 `Service restarted during the previous round`，并非代码审核失败；未交付可验收的最终结果。独立 worktree 仍可用，实际 diff/status 显示保留了导航状态机、拒绝清理及窗口生命周期相关开发（含 `platform/navigation.rs`、`platform/macos/navigation.rs`、`platform/windows/navigation.rs`、`session_reject.rs`、`tests/open_replay_lifecycle.rs`、`tests/view_epoch_lifecycle.rs` 等），不代表各项已正确实现或测试通过。目标工作区仍是原 base 与分支，仅本设计文档存在未提交修改。Claude CLI 探测可用；已通过 `continue_agent_task(expected_round=2)` 以完整 B1–B5 及原 handoff 在同一任务、原副本续接，要求保留有效修改、检查中断遗留、完成剩余修复、重新验证并消除噪声。MCP 已确认 round 3 为 running（北京时间 09:30:03 开始），base 不变。此轮编号增加为环境恢复，不是第二轮代码复核打回；后续重新取得 round 3 完整最终补丁独立验收，之前的未完成结果不得合入，F4 仍延期。

### P1-REVIEW-2 Round 3 独立复核（2026-12-21）

任务 `27d12c56-b000-442f-bc31-45b1aefef797` round 3 succeeded，原 base `312c8665a167cc87cb50e2c457f2ce16e1f5f882` 不变；ChatGPT 固定 task/base/round 取全 11 页、49 文件、329447 字符，4805 新增 / 1181 删除，CRLF 噪声已移除，代理未修改本设计文档。**独立复核不通过，不合入。** Round 2 环境中断不计代码审核打回；本次为第二次实际评审打回。以下为 round 3 候选新行号（路径相对于 src-tauri/src/browser）。

| 发现 / 验收 | 本轮阻塞及复验要求 |
|---|---|
| C1 / P1 / B3 | 原 UI delegate 可见性已改，但 `platform/macos/navigation.rs:4,26,84` PlatformInner 路径错误、按值参数传 &start；`platform/macos/view.rs:202-233,411` 非嵌套 Option.flatten()/未导入 webview_url；`platform/macos/state.rs:147-150` String 用于 and_then，静态类型错误。修复全部 macOS 编译阻塞，实际目标编译仍待验证。 |
| C2 / P1 / B2 | `platform/navigation.rs:131-144,266-310` 不匹配原 active ID 即重绑 redirect；policy 布尔标志仍可放行任意陌生 failure。调用路径 `platform/windows/navigation.rs:114-124`、`platform/macos/delegates.rs:285-307,119-145`，Mac issuing 期间仍需校验实际返回身份。要求旧 A redirect/failure 不抢占 B，含 B policy后、原生 issue返回前和同URL场景。 |
| C3 / P1 / B2 | `platform/navigation.rs:109-125,212-246`、`platform/windows/handlers.rs:292-305,325-334`：Windows 刷新同URL时未触发 SourceChanged，成功 completion 未将 active 标记 committed，后续合法新ID页内导航被拒。用匹配实际 ID 的完成转换状态，补无 SourceChanged 的真实序列及正常后继。官方 [Navigation events](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/navigation-events) 说明重定向保留同 ID；[ICoreWebView2 SourceChanged](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2?view=webview2-1.0.4191.47) 说明刷新不触发该事件（2026-12-21核对）。 |
| C4 / P1 / B1/AC-R1 | `platform/windows/handlers.rs:168-215,292-309`、`platform/macos/delegates/document.rs:149-176`、`platform/linux/view/network.rs:419-474,636-646` 对当前 view 的非法顶层文档先做事件归属门控，未匹配时跳过实际 URL 验证和拒绝，削弱原防御。将当前原生文档实际非法观察的隔离处理与业务事件身份过滤分开，严格保留初始化 blank/合法子 frame 和 token 不误伤。 |
| C5 / P1 / B1 | `session_reject.rs:28-44` 陈旧 token 成功销毁旧 view 后仍直接返回，`session_tabs.rs:289-316` 原调用派发失败并未清 view_ready，后续 Navigate/Reload 可仍尝试不存在的 native view，无法重建。保留 B 的目标，区分实际持有 native view 与请求状态、确保 retry 路径及超时恢复；现 `tests/security_regressions.rs:591-781` headless 方式未真正注入 driver navigate 失败，手工 hold 新 view 掩盖此状态。 |
| C6 / P1 / B5 | `platform/macos/delegates.rs:471-489` 与 `downloads.rs:59-107` 在迟到 didBecomeDownload 时读取现 epoch，未从 A policy 绑定原 intake；origin_valid 也仅检查 view_epoch，不核对 admitted navigation。另 `downloads.rs:252-308` 创建 native capture 后异步 emit_view，`session_driver.rs:74-86` 可因 B 新 epoch 丢弃 event，绕过原 `download/session_events.rs:73-80,127-135` 的取消/清理（base 行号），遗留无 offer 私有 temp/capture。补真实入口来源绑定、stale transfer-id 条件清理、正常既有传输保留及回归。 |

B4 / AC-R3 代码级通过原 caller cache 清理关注点：`session_open.rs:65-67`、`session_window.rs:232-237`、`src-tauri/src/windowing/thread_delivery.rs:207-213`、`tests/open_replay_lifecycle.rs:7-194`，仍需实际窗口重建及 UI-thread 并发/native 签名 Mail 证据。B1 sticky guard 与 token 条件销毁、B2 ID/epoch 状态机、原 B3 UI delegate visibility、B5 intake 后续检查有进展，但 C1–C6 阻塞 AC-R1/R2；AC-R3 方法级已有证据，不等同 AC-03 原生验收。

代理报告（非目标提交独立复验）：Windows document_guard 3/3、security 6/6、navigation 12/12、browser::tests 127/127、Windows tests 4/4；相关 Vitest 46/46，refactor/rustfmt/QA audit/plan 退出 0。Broad browser:: 493 项，并行 463/30、串行 483/10（exit 101），base 474 项并行442/32、串行465/9。串行失败多 1 项；不能据总数或模块未改就判定均为基线故障，待确切提交复验逐项失败名称/根因对比。Linux/macOS 类型检查仍缺 std/SDK/C工具链，原生三端、签名 Mail、真实安装/代理出口与 AC-03 授权矩阵未执行。静态源审/模拟测试不代替 native 验收。

已 `continue_agent_task(expected_round=3)` 同一 task 同 base 进入 round 4，MCP 确认 running（北京时间 10:55:04），交接上述 C1–C6 及全部原验收，限制范围、不放宽断言、不改 F4 Updater 缓存、不提交/推送。待完成后固定 round4 全量补丁独立再审；必须项和关键证据通过前不合入，不关闭 P1。目标分支仍无候选产品代码合入；本检查点为未提交设计记录。

### P1-REVIEW-2 Round 4 独立复核及 Round 5 续接（2026-12-21）

任务 `27d12c56-b000-442f-bc31-45b1aefef797` round 4 于北京时间 12:05:39 succeeded，base `312c8665a167cc87cb50e2c457f2ce16e1f5f882` 不变。ChatGPT 固定 task/base/round 取得完整 13 页、56 文件、400749 字符，6423 新增 / 1308 删除的候选补丁，逐文件复核并沿基线调用链核对。**Round 4 独立复核不通过，不合入。** 此为第三次实际评审打回，round 2 环境中断不计入。以下路径相对于 `src-tauri/src/browser/`，行号为 round 4 候选（标明基线除外）；原生触发频率及回调顺序尚未真实复现，按静态可观察缺陷/证据不足阻塞验收。

| 发现 / 验收 | 阻塞及 Round 5 验收 |
|---|---|
| D1 / P1 / C2 / AC-R2 | `platform/navigation.rs:471-514` policy pending 仍接受未绑定的未知 native failure ID，`platform/navigation/tests.rs:280-314` 将此写为预期断言。只有匹配真实 admitted/issued 身份的失败可改写当前 B；policy 的明确取消应直接产生相应可观察结果，而非授权任意后续 failure。补未绑定/退休 A、B allowed/cancelled、同期 issue、同 URL 及合法 B 完成/失败。 |
| D2 / P1 / C2 | `platform/macos/state.rs:103-116` 存 WKNavigation 对象裸地址后释放 Retained，`platform/navigation.rs:75-93,189-201` 保留退休地址可能误拒地址被复用的合法对象。区分真实对象所有权/有效生命周期与逻辑 ID，有界回收，旧对象不可复活且新对象不被错误拒绝。 |
| D3 / P1 / C5 / AC-R1 | `session_reject.rs:34-40` stale timeout 后 readiness 仍真；三端基线的 main-thread 派发 recv_timeout 不取消已入队销毁。迟到实际销毁 A 后 `session_tabs.rs:313-334` 再 Navigate 仍指向缺失 view，真实 UI Retry 是 Navigate（`src/components/browser/BrowserSurface.tsx:97-109` 基线）。补超时未知状态、迟到销毁、保留 B 目标与安全 GET rebuild/幂等重试；旧 token 不误伤 successor，禁止自动 POST/unknown 重放。 |
| D4 / P1 / C4 | `platform/linux/view/network.rs:109-122` frame-agnostic policy 以非重定向 URL 不等于顶层 pending 即取消，可能误拦合法子框架；不能以子框架行动冒充顶层身份。保留合法 HTTP/blank 子 frame、阻断非法目标、实际非法顶层隔离独立于业务 gate；如实记录无 native navigation ID 的限制。 |
| D5 / P1 / C6 | `platform/macos/delegates.rs:727-774`、`platform/macos/downloads.rs:60-80,133-155` 对迟到 A response policy 仍可能读取 B 当前身份。补从发起/可信准入至 policy、didBecomeDownload、destination、cookie probe 的真实一致归属；未知来源不得冒认 B，保留合法正常下载和已经接受的 transfer。 |
| D6 / P1 / AC-R2/C6 | Windows `platform/windows/downloads.rs:625-698`、Linux `platform/linux/view/download.rs:533-603`（未改基线）异步首次 download 事件只按 tabId、无 epoch，`session_driver.rs:95-118` 对同 tab 的继任 view 不可区分。补 pending 的 immutable origin、完成前重验/精确 abort 无 offer Capture 和 temp、保持已建立传输及正常下载分类，不扩张无关 download 重构。 |

C1 原列 macOS 静态错误已修正但目标编译未验证；C3 Windows completion 同 URL 机制、B4/AC-R3 replay 生命周期代码级通过，sticky guard/非法顶层观测和 stale token 条件清理有进展，不得回退。C2/C4/C5/C6 仍有 D1–D6 阻塞，AC-R1/R2 未通过；AC-R3 仍需真实签名 Mail 等 native 证据。代理报告而非目标提交独立复验：Windows 非 test check OK、定向 Rust 178/178、Vitest 46/46、refactor/rustfmt/QA audit/plan OK；广域 505 项并行 469/36、串行495/10（exit 101），base 并行442/32、串行465/9，失败身份对照不足，不能仅依据计数认定均为基线问题。macOS/Linux 缺目标 std/SDK/C工具链，真实三端 native、签名 Mail、安装/升级与实际代理出口及 AC-03 授权矩阵继续未验证。

用户明确要求继续启动 Claude 下一轮修复，**本任务不预设必须在几轮内完成**，仍须复盘重复失败、冻结范围、保留行为、完整独立评审及实测验收。已核对目标 HEAD/分支 `feature/browser-security-p1`、工作区仅本设计文档 dirty、Claude 2.1.353 CLI 可用；已通过 `continue_agent_task(expected_round=4)` 将 D1–D6 的整体生命周期/身份设计、回归反例/正例、真实 Retry、三端 pending 下载归属、原验收及验证缺口交接同一独立 worktree，MCP 确认 round 5 running（北京时间 12:18:18），base 未变。契约冲突/原生 API 无法可信关联需报告阻塞和设计备选，不自行扩大范围或取消合法功能。F4 Updater 缓存保持用户确认的后续待办。结束后固定 round 5 全量补丁独立复核；必须项和关键证据未通过前不得合入、关闭 P1 或声明完整验收。当前无候选产品代码合入、提交或推送；此检查点未提交。

### P1-REVIEW-2 Round 5 独立复核及 Round 6 续接（2026-12-21）

任务 `27d12c56-b000-442f-bc31-45b1aefef797` round 5 于北京时间 13:15:33 succeeded，base `312c8665a167cc87cb50e2c457f2ce16e1f5f882` 不变。ChatGPT 固定该轮取得完整 16 页、67 文件（8118 新增 / 1817 删除）补丁，独立核查关键候选代码、调用链及回归证据。**Round 5 复核不通过，不合入。** 此为第四次实际评审打回；原生触发频率、回调顺序未实测。以下路径相对于 `src-tauri/src/browser/`，行号为 round 5 候选（明确 base 除外）。

| 发现 / 验收 | Round 6 必修方案与门禁 |
|---|---|
| E1 / P0 / D1–D5 | `platform/macos/delegates.rs:15,30,283,293` policy 名称重复、子模块入口私有；`delegates/policy.rs:8-15,102,128-129,269` 缺导入/可见性。修复模块与 objc2 真实类型检查；Windows check/rustfmt 非 macOS 编译证明。 |
| E2 / P1 / D4 / AC-R1/R2 | `platform/linux/view/network.rs:117-129,319-340` 丢弃 HTTP method；`session/tab.rs:280-282`、base:353-390 的 checkpoint 与 history 将 unknown 当 GET 风险。可信顶层方法（不可 URL/frame 猜测），未知一致禁止重放、历史可恢复项/checkpoint/restore，保留明确 GET 的 Retry、合法 iframe/blank/srcdoc 与非 GET 安全行为。 |
| E3 / P1 / D1/D5 | `platform/navigation/ids.rs:220-262`、`macos/delegates/policy.rs:350-378` response 歧义也取消正常 HTML；`macos/navigation.rs:63-79` issue 中旧 terminal 丢清理。显示准入与下载归属分开，旧 terminal 仅清自身状态，迟到同 URL policy 不得误取消当前导航，长期歧义有可观察安全恢复；禁止自动重放 POST/unknown。 |
| E4 / P1 / D2/D5 | `platform/navigation/ids.rs:67-94,230-235`、`macos/state.rs:217-232` 记录淘汰可能使存活旧对象重获新 ID、歧义无终止证据却消失；全 protected 时可能突破上限。保留可证生命周期/tombstone、有界饱和 fail-closed，必要时先退役再重建物理 view；验证超容量、真实旧对象回调、新对象地址复用和合法后继恢复。 |
| E5 / P1 / D5/D6 / AC-R2 | `platform/windows/downloads/observe.rs:23-25,69-71`、`downloads.rs:171`、`view_guard.rs:67-87` 首次回调读取当前导航会把迟到 A 归 B；Linux `view/download.rs:200-239` 同 view/epoch 限制、macOS `delegates/policy.rs:66-80,142-149,183-194` 当前 committed 快照仍非 causal proof。以真实原生 initiating ID/可信入口绑定不可变 origin，不能用 URL、时间或当前快照猜测；来源不可证明不生成 offer/capture，已确认归属但 replay facts 不足才可保守 engine-owned。保留合法下载及已成立 transfer；API 无力同时满足时呈报真实证据、正例缺口和设计备选，不擅自取消合法功能。 |
| E6 / P2 | `download/observation.rs:310-318`、`platform/windows/downloads.rs:479-485` redirect evidence 改用 response queue，淘汰后可放宽 ManagedGet 分类。按可信 origin 独立有界记录；溢出/不全 fail-closed，不把无记录当未重定向；测 >64 普通响应、redirect 上限、同 URL 跨 origin、正常分类正例。 |

D3 真实 Retry/迟到清理代码层面通过；D1/D6 部分通过；D2/D4/D5 未通过。保留 sticky quarantine、view incarnation/epoch、Windows 同 URL completion、AC-R3 open replay/owner 绑定等已有有效改动，不回退。代理报告：Windows check OK、定向 Rust 189/189、Vitest 46/46、refactor/rustfmt/QA audit/plan OK；browser 全量 512 项并行 478/34、串行 505/7（exit 101），base 474 并行 442/32、串行 465/9，exact failures 不全不能证明无回归。macOS/Linux target std/C toolchain/SDK 阻塞目标编译，三端真实 native、签名 Mail、安装升级、代理出口、AC-03 授权矩阵尚未独立验证。

用户要求本轮尽可能全部修复并通过。已复核同 base、目标分支 `feature/browser-security-p1`、主工作区仅本设计文档 dirty、Claude CLI 可用；`continue_agent_task(expected_round=5)` 将 E1–E6 详细方案、AC-E1–E6 正反例、原 AC-R1/R2/R3、范围及测试门禁交接到同一副本，MCP 确认 round 6 running（北京时间 13:48:04）。要求避免虚假归属、无界状态、全量拒绝正常功能、削弱断言及重复基线问题；如重大平台契约矛盾，具体说明实证与备选供主审裁决。F4 Updater cache 用户决定仍延期；DEC-02 不变。后续先核对 round 6 终态，再从 offset=0 分页审完整累计补丁和新旧测试；必修通过前不合入、不关闭 P1；仅整合确切已审轮次并在目标提交独立复验，通过真实原生和原安全门禁才算交付。无产品代码合入、提交、推送；检查点未提交。

**Claude 后续任务的固定交接偏好（用户确认，2026-12-21）：** 每次新派或续接任务均要求先阅读 `docs-feature/tao-browser-security-design.md`，另传未提交的最新设计决策与验收要求；同时附以下原文：尽量减少思考令牌。仅进行必要的推理。不要循环、重新评估正确的想法，或生成冗长的理论讨论。优先采取行动和验证，而非无休止的斟酌。思考和最终回复都要简洁。此偏好不降低必要安全分析、编译/测试、可验证证据和独立验收标准；有新证据或契约冲突仍须复核并报告。Round 6 已启动，不为此重启。

### P1-REVIEW-3 Round 6 独立复核及 Round 7 计划（2026-12-21）

Round 6 已于北京时间 14:42:39 succeeded（任务 `27d12c56-b000-442f-bc31-45b1aefef797`，base `312c8665a167cc87cb50e2c457f2ce16e1f5f882`）。ChatGPT 获取完整 18 页、71 文件（9018 新增 / 1865 删除）累计候选补丁；**独立复核不通过，未合入。** 以下均是 round 6 候选行号，相对于 `src-tauri/src/browser/`。原 macOS 名称冲突等静态修复有效，普通 displayable response 不再因下载歧义取消；unknown method 的 Core history/checkpoint 门禁、sticky 容量与 redirect 独立证据有进展，不得回退。

| 发现 / 新验收 | Round 7 必修方案 |
|---|---|
| F1 / P1 / E4 | `platform/navigation/ids.rs:87-115` 16 identity 后饱和；`platform/macos/navigation.rs:140-161` 忽略 bind 异常仍返回 OK；`platform/macos/view.rs:191-248,338-385,401-405` ensure/navigate 没有饱和重建路径，`session_tabs.rs:325-339` 仅 tab/quarantined 可恢复。正常连续导航不应卡死或展示未登记新文档；显式 safe GET Navigate/Retry 可真实重建，Reload 仅原已知 GET，页面主动触发溢出须可观察错误与恢复，不能盲目重放 POST/unknown；物理 view 先退役再 teardown，防旧回调。测试生产入口 >16 导航、容量前后及恢复，不只创建新模型。 |
| F2 / P1 / E3 | `platform/macos/state.rs:214-226` begin_issue 返回 None(previous 无对象) 经 ? 提前退出，未设置 issuing，显式 navigate 常触发；`delegates/policy.rs:28-83` 仅按 current provisional 检查，同步 issue 无 active 时旧同 URL action 仍可能直接清 pending/伪造 terminal。区分成功无 previous 与失败；同步 callback 只对返回的真实 native ID 发 terminal，旧 A 仅清自身表；未知拒绝可观察但不能取消 B；初次/同 URL 失败、cancel 无 callback、正常后继恢复需测试。 |
| F3 / P1 / E2 | `platform/linux/view/network.rs:344-366`、`platform/navigation.rs:531-541`、`platform/navigation/tests.rs:580-584` 明确在 pending GET 与 native POST 冲突时认 GET。冲突≠未知/可信，不能写成可重放 GET；可信顶层资源与当前 load 因果关联、旧 resource/同 URL frame 不得污染；Core same_pending 原 known method 不能掩盖真正冲突。涵盖 GET/POST/unknown、frame、redirect、history/checkpoint/restore/Retry。 |
| F4 / P0 待 Linux 编译 | `platform/linux/view/resource_methods.rs:9-15,40-41` 缺 GLib 0.18.5 `ObjectType` trait（as_ptr）；静态核对导入、跨目标实际编译，macOS 同样不能以 Windows check 证明。 |
| F5 / P1 / E5 | 本轮是明确设计变更：用户批准 §8 P1-DL-ORIGIN-v2 / AC-DL1–6。不要再强行证明三端均有精确 nav ID；强制可证原生 operation、物理 view、owner/profile/生效出口/有效权限；按高可信 replay vs native single-response 分级；保留正常原生下载及既有确认，提示实际风险并给安全选择，拒绝不明 owner 或硬性安全问题而非盲目接受。 |
| F6 / P2 / E6 | `download/observation.rs:102-114,334-371` per-tab 32 origins 累积，仅 prune_tab 清空，活跃标签长时间使用新来源可能持续 Unknown；按可证 origin 生命周期回收，并禁止淘汰后错误升级，测试 >32 导航、队列溢出、正常后继 ManagedGet（有完整可信证明）及 native response 降级。 |

Claude 报告 Windows check、定向 Rust 199/199、Vitest 46/46、refactor/rustfmt/QA audit/plan 通过；browser 522 项并行 485/37、串行 510/12（exit 101），比 round 5 的 478/34、505/7 失败数增加。缺基线逐用例对照仍不足；Linux/macOS 目标编译缺 std/SDK/cc，三端 native、真实签名 Mail、更新安装/实际出口、AC-03 仍未验证。E5 上轮明确未完成；新契约是用户确认后收敛范围，不是豁免硬性安全规则。用户已要求同一 Claude 副本继续 Round 7；交接必须先读基线设计文档、传 §8 新设计全文、F1–F6 及 AC-DL1–DL6，并附固定节省令牌偏好。保持 DEC-02、F4 Updater 延期不变。已通过 `continue_agent_task(expected_round=6)` 向同一 Claude 副本发送最新 §8 全文、F1–F6、AC-DL1–DL6、保留门禁和用户节省令牌原文；MCP 确认 round 7 running，启动于北京时间 15:03:38，base 未变。结束后按同一 task/round/base 从 offset=0 完整复审；验收前不应用补丁。无产品代码合入/提交/推送。

### P1-REVIEW-4 Round 7 checkpoint 与主审自行开发（2026-12-21）

Claude round 7（同一 task `27d12c56-b000-442f-bc31-45b1aefef797`、base `312c8665a167cc87cb50e2c457f2ce16e1f5f882`）北京时间 15:27:39 succeeded，用时约 24 分 01 秒，累计 72 文件、9209 新增/1872 删除。主审已取得并核对全部 18 页候选补丁；F2 静态修复有效，F1/F3 有残留，F5 明确仅部分实现，F6 淘汰仍有缺口。代理报告 Windows check、定向 202/202、Vitest 46/46、QA/refactor 通过；广域 525 项并行 490/35、串行 510/15（exit 101），不能代替独立验收。

按用户新决定，先将确切已审 round 7 应用至现有功能分支 `feature/browser-security-p1`，checkpoint **`cf1a62a1e484df31528966436f94d103c59e4f7f`**（父提交为上述 base，标题 `chore(browser): checkpoint Claude round 7 before independent fixes`）；主工作区原有设计文档改动保留，不覆盖。此提交仅保存开发进度，**不是 P1 验收通过**。本轮由 ChatGPT 自行开发和复核，未再派发 Claude。

| Round 7 发现与本轮处理 | 独立复核 |
|---|---|
| G1 / AC-DL2、DL3、DL6：旧实现仅依赖事件 epoch 和当前 route。新增 `download/origin.rs:20-76` 的不可变物理 view、driver、tab、owner、生效 route 绑定；`driver.rs:246-327` 管理隔离/退役/合法移交时撤销；三端创建时持有真实配置出口，事件进入 `session_driver.rs:65-75` 与 `download/session_events.rs:54-103` 再核对 Vault、route、owner、driver、live binding。生产 raw DownloadRequested 不再准入。 | Core 单元正反例与重复/已成立 capture 保留通过；真实三端异步入队、移窗、route 阻断与私有 temp 清理需托管 native 验证。 |
| G2 / AC-DL1、DL2、DL4：Windows 下载回调无可用因果 request ID，不可用同 URL/时间观察事实推断方法、身份或重放。改为 `platform/windows/downloads.rs` 实际 sender/operation 保持单次原生响应，未知方法/状态不伪造，不再启动下载相关资源观察；保留已有地址 guard 和保存流程；macOS 精确 retained policy action/response/operation，Linux exact download.web_view 在 probe 及事件前复验同一绑定。 | Windows 仅静态/单元证据；新增 `TC-BROWSER-036` 用三端真实 OS chooser、独立站点请求计数、公开 GET/一次性 GET/POST/认证下载、实文件 SHA-256 和完成任务状态验证。原 007/013 断言保留，未实测。未引用的旧 Windows observation/attachment 源文件保留（未编译进 adapter），后续可按清理范围删除。 |
| G3 / AC-R1/R2：macOS 16 identity 容量预检、safe Navigate/Reload 真实物理重建、owner 验证先于重建，nil 原生导航与 bind 失败不再报告成功，已返回但无法准入的实际 native load 隔离；保留普通 displayable response、旧 terminal 清自身。 | `platform/navigation/ids.rs`、`macos/navigation.rs`、`macos/view.rs`、`macos/delegates/document.rs` 候选静态检查与容量/失败恢复单元通过；仍需 macOS SDK/runner 验证实际 >16 导航、同步回调、合法后继与 POST/unknown 不重放。 |
| G4 / AC-DL5：`download/observation.rs` redirect tombstones 溢出不再将 Unknown 变回 NotTarget，prune_origin 清关联队列，新增超过 110 origins、重现和物理 tab 退役回归；Windows adapter 不再依赖该非因果观察队列。macOS intake 保留确切 WKDownload、限定 64，Linux pending probe 限定 64。 | 定向单元通过；native 临时捕获/队列高并发、超限恢复尚未实测。 |
| G5 / AC-R2：Linux `view/resource_methods.rs` 仅 Started→Commit 内的 exact main resource，保留上一 load 的对象负证据，不用旧 URI/时间替代；Core 收 actual commit 的可选方法，未知明确清除先前 known GET；pending-only true GET 的 transfer replayability 保留。 | 新增 `tests/method_known.rs` actual commit unknown 回归通过；Linux 真实资源事件先后、页内 GET/POST/redirect/frame 仍需目标编译及 native 测试。 |

**剩余必须门禁（本轮明确未验收）**：① 用户已确认先采用安全降级：`download/classify.rs` 增加显式完整 chain evidence 门禁，三个平台目前均传未验证，合法原生响应不会再触发独立 GET；保留已知错误/登录 HTML 拒绝，取消无必要 Cookie probe，Linux 仍等待实际响应并二次验证 lease。保留完整证明时的 ManagedGet 正例，实际平台的完整链证明、应用级 pause/resume 和 TC-BROWSER-013 原独立 GET/validator 断言暂未恢复；前端活跃原生下载任务内提示限制，不加 modal。DL1 的三端真实非重放与后续可信重放能力仍须验收。② Linux/macOS 目标编译及三端 native 逐跳地址硬门禁、实际 egress/Vault 变化、认证/POST/一次性及保存/取消流，不能以 Rust 单元/QA plan 替代。③ 广域失败需在相同基线和环境逐项复验，不按失败数断言无回归；真实 signed Mail、安装升级/实际代理出口及完整 AC-03 授权矩阵仍未验证。④ F4 Updater 缓存行为按用户此前决定仅列后续待办，不擅改；DEC-02 不变。

**独立复验证据（本轮候选）**：Windows Rust 1.94.0 已实际重编译最新 Windows 可达源和共享分类器，`cargo +1.94.0 test --manifest-path src-tauri/Cargo.toml --locked --offline --lib browser::download::tests::classify -- --test-threads=1` 后在同一二进制复核：分类 16/16、Core browser::tests 139/139、导航 29/29、观察 9/9、DocumentGuard 3/3、Windows adapter 纯规则 5/5，共 201/201，exit 0。其中新增长链未知不重放且保留完整证明正例、真实 commit unknown、容量边界、binding stale/duplicate 和 tombstones 回归。前端 `BrowserPanels.test.tsx` 13/13（原生限制提示与无额外弹窗），TS typecheck、refactor（913 native commands / 274 facade exports / 29 literal events）、全部本轮 Rust 源 rustfmt check 与 git diff --check、QA audit --gate 和 TC-BROWSER-003/007/013/036 三平台 plan 均退出 0。第一次自行开发候选广域串行 529 项：518 通过 / 11 失败（exit 101，包括 download loopback 网络、路径/发布、local/filebrowser Windows 路径对照）；完整 checkpoint 广域基线因超时未取得原始失败清单，因此不能认定无回归。最终增加 chain regression 后复跑广域 530 项：**521 通过 / 9 失败（exit 101，65.88s）**。与第一次候选有 7 项共同失败：target_resolution_rejects_relative_traversal_and_links、persisted_roundtrip_preserves_sensitive_fields_inside_payload_only、transfer_ids_are_opaque_and_reject_path_text、replaced_parent_directory_is_detected_before_publish、grant_accepts_real_html_and_htm_files_only_with_canonical_identity、canonical_entry_path_resolves_files_symlinks_and_directories、move_same_volume_moves_and_same_folder_cut_is_noop；本次其余 2 项为 same_url_login_html_200_is_rejected_before_overwriting 和 resume_200_with_changed_etag_restarts_and_drops_stale_digest。首次候选另有 4 项网络/身份下载失败，本次未失败。上述本次新增的两项失败分别使用同一最新 Windows 测试二进制独立精确过滤复跑，均 1/1 通过（job `bc90133d-a14d-43a2-a900-9b8f73a7664b`，exit 0，2.06s / 0.22s）。失败集合非稳定，尚不能确定根因；不得据此认定完全没有回归。Rustup 1.94.0 实际只有 `x86_64-pc-windows-msvc`，macOS/Linux 源 rustfmt 与静态阅读不代表目标编译。当前工作区只保留本轮修复和设计记录，未推送、未合并 PR、未关闭 AC-02/03 或 P1。

**失败和回退。** 每个阶段保持已有调用方可用，兼容字段先加后用，跨模块同步权限和备份契约。独立拆分新增状态机、界面、平台适配和测试，遵守仓库文件上限。失败先停用受影响入口，不切换到不受保护的网络或主壳环境。保留原数据与可重试状态，旧版运行时不能直接打开新模型存储。未经用户决定不执行不可逆数据转换。

<a id="test-cases"></a>
### 2026-12-22 本地实现和证据边界

- AC-03：同一授权请求不允许重发替换绑定；按窗口筛选下载快照、投递及操作。未将本地回归当作签名 Mail 或多平台复验。
- AC-05/06：普通下载仍只打开一次原生系统保存框；危险文件或已知 MIME 不匹配需要 Core 一次性决定。建议名和最终名分别按安全规则处理，重新选名、保留两份、取消和覆盖路径互不混用。文件或目录身份变化使既有同意无效。
- 应用资料空间限额由 Core 统一准入，待确认 10、活动保存 5、同站点 3；三个引擎在未确认前不提供可写目标，应用持有的响应正文为 0 字节（严于 256 MiB）。Linux 需要 WebKitGTK 2.40 的异步目标接口；旧引擎明确提示升级/改用系统浏览器。磁盘可用空间低于 1 GiB 时须明确确认，已批准下载不按文件大小拒绝。真实平台计量及对话框生命周期仍待验收。
- 托管下载恢复、重试时先对比任务绑定的实际出口版本；变化时只显示去密的出口标签并等待一次确认。答复前再次变更则废弃旧答复，排队期间变化也不发请求。原生单次响应不重放，已接纳的原响应允许重试本地导入。TC-BROWSER-039 和本地真实回环代理断言分别覆盖界面与请求边界。
- 请求方提供的可信摘要不能被完整新响应替换。操作系统来源标记写入已校验分片后才能发布；标记失败保留可重试状态。TC-BROWSER-036 的所有四类真实下载均须验证最终文件的对应系统标记。
- 无痕下载写出内容前为外部临时文件生成仅会话可用的加密清理凭据，只绑定目录及文件身份和随机标记，不记录来源 URL、最终文件名、授权或下载日志。末窗关闭与下次启动仅删除仍受证明的临时文件，存储离线时可在普通身份菜单重试。不会搜索外部卷或删除未认证文件；进程若在创建空临时文件与记录凭据之间中断，可能保留无内容的占位文件。三端实机异常退出验收待执行。
- P2 发布目标在校验后变化时，重试不会再次下载；Core 对当前文件、目录、任务版本和归属签发新的限时确认。用户可保留两份、替换、取消或通过系统另选目录；新位置重新核对风险并且仅从已校验临时文件复制。TC-BROWSER-052 与本地单测覆盖这些分支，平台实机验收待执行。
- 新用例 TC-BROWSER-037（真实来源/危险命名的取消、一次同意与最终文件）和 TC-BROWSER-038（同名、保留两份）已编写。用例计划、静态门禁及本地单测与三端实际执行分开记录；目前无本轮 browser/native 验收结论。

## 14. 验收条件、用例与证据

以下均为计划。现有编号指 [cases 目录](../qa-ui-auto-tests/cases/) 的 `TC-BROWSER-NNN`，保留原 YAML 模式和断言。023–035 是拟新增编号，实施前复核占用。B 为浏览器渲染用例，N 为 GitHub 托管的隔离原生 QA，U 为本地单元或契约测试。编号 01–15 与 §15 的讨论序号分开。新增用例使用 `F-BROWSER-1` 及实际涉及的其他功能，基础夹具为隔离资料和 `browser_site`，额外夹具按下表准备。

| 验收与验证 | 用例及层级 | 前置、动作、可观察结果与恢复 |
|---|---|---|
| AC-01 / V-01 | 保留 001、003、004；新增 023 U/B/N | 空白资料和带旧环境的两组样本启动，均创建独立默认身份，旧数据未改。切换时延迟返回原快照，目标内容不回退；让目标初始化失败，原窗口仍可操作。 |
| AC-02 / V-02 | 扩展 002、003、018 U/B/N | 从地址栏及页内链接正常导航，检查地址、标题、历史和返回。拒绝目标及测试证书错误显示对应错误页，原站身份不误示，取消和重试只影响当前页。显式本地开发页仍能打开。 |
| AC-03 / V-03 | 保留 009、012；新增 024 B/N | 测试模块可直接打开网页。A、B 已存在时首次申请受控能力，取消无数据。授权现有全部，升级同一模块不再询问；新能力、新身份 C 仍询问，撤销 A 不影响 B。核对无痕、远控不继承，代理 UI 只有脱敏值。 |
| AC-04 / V-04 | 扩展 006、019、020；新增 025 N | 应用已启用代理，新身份仍直连。切换三种出口，清站点数据后再切换，核对实际路由、失败阻止与显式恢复。WebRTC 初始关闭，按站点同意后验证出口和撤销。对照各平台导航、子资源与下载限制。 |
| AC-05 / V-05 | 扩展 007、013；新增 026 B/N | 同时提交多个已知来源的下载，验证确认排队、类型提示、配额与取消释放。已存在同名成品和在途预留，默认改名，取消覆盖时原文件不变。保存后核实内容、来源标记及未自动启动。 |
| AC-06 / V-06 | 新增 027 U/N | 使用可控大小与响应的测试文件，测未知总量、取消停止传输、重启续传、资源变化及完整响应重启。对照摘要、进度和最终成品。切窗不重复下载，失败不发布，修复后能重试。 |
| AC-07 / V-07 | 新增 028 B/N | 新建并选择性复制个人设置到公司，修改副本不影响原件，未复制登录态。停用后任务暂停、规则失效，启用后可恢复。删除前取消保留原对象；替换默认并确认删除后保留成品，最后一个可用身份不能删。 |
| AC-08 / V-08 | 保留 004、005、009、014–017；新增 029 B/N | 两身份在同一测试站独立登录。建立域名与模块冲突，核对 D31 四级选择和页内跳转。并行移窗、并回、取消关闭、切换后台下载及重启，检查草稿和登录不串用，跨身份只重开网址。 |
| AC-09 / V-09 | 保留 021、022；新增 030 B/N | 逐次验证五种权限选择、系统拒绝、外部应用目标展示、撤销与仅一次。两个无痕窗先关一个再关最后一个，验证临时数据清理、无恢复入口及用户保存文件仍在。 |
| AC-10 / V-10 | 扩展 010；新增 031 N | 给 A、B 准备不同数据。重启未打开页面即清 A，实际站点登录失效，B 保留。模拟部分失败后仅重试失败项。对照历史可选备份、恢复重授权及 Vault 锁定后解锁重试。 |
| AC-11 / V-11 | 扩展 008；新增 032 B/N | 打开离线项目及临时文件，确认关联资源、目录授权期限、联网状态与实际请求一致。撤销后即时显示新状态。保留编辑、未保存提示、移窗与设备预览。 |
| AC-12 / V-12 | 新增 033 N（复用 TC-MOBILE-021 的真实入口）；TC-MOBILE-022 B/N 仅核对本机监听状态与端口草稿前置，不证明远控隔离或真实连接 | 通过测试远控入口打开站点，分别在普通、远控环境登录。重启远控只恢复自己的持久登录，比较权限、下载、网络选择和不可用提示，关闭普通页不销毁远控。 |
| AC-13 / V-13 | 扩展 003；新增 034 U/N | 对照 §12 能力报告和实际运行状态。版本偏旧仅提示。Linux 沙箱不可用时测试取消和用户选择继续；可选项受限时显示真实原因。测试框架模拟只能证明状态映射。 |
| AC-14 / V-14 | 保留 001、011、014、017；新增 035 B/N | 常规和窄窗执行下述交互清单，身份、站点、下载、设置、错误与授权路径均验证取消、焦点、忙态和重试。 |
| AC-15 / V-15 | 汇总 V-01–14 及关联回归 | 相同构建与夹具核对三端结果和未覆盖项。记录首次进入、双身份切换到目标首帧、并发下载及末窗关闭后的资源回收。按相同数据量比较基线与候选的耗时、内存和失败数，保留原始样本，不预设无依据的性能数值。 |

### 分批交付时的补充断言

- P1 先用受控身份夹具验证 V-03 的授权集合、重复请求和撤销，并走单身份的真实插件入口。P3 增加真实多身份流程后再测升级、新建和撤销，P4 补验证无痕，P5 补远控。完整结果在 P7 汇总，不提前标记跨阶段断言通过。
- V-04 补测代理复用、取消、并发及超时回收。用隔离测试服务记录请求结果、连接数量和返回空闲的时刻，比较路由预期与实际出口，不采集认证值。V-06 补测发布前目标已变更，原文件与记录均保持正确。
- V-10 检查备份内容清单、历史索引及诊断输出，分别验证包含与排除历史的恢复结果，清除后重新打开并检查异常记录保留策略。V-11 在长时间浏览本地项目后关闭预览，核对授权、队列和资源均被释放。
- V-13、V-14 对 §15 的 42、45、46、48、49 逐平台分项记录。用测试站点展示认证、脚本对话框、全屏、媒体、文件选择和拖放入口，核对可取消、返回原窗口、操作未重复、平台限制如实显示。检查链接来源和主机显示，退出全屏后工具栏恢复。原生生命周期数据纳入 V-15。

### V-14 的真实入口与键盘检查

1. 从 `side-tab-browser` 和独立窗口进入，常规主窗 1280×800、窄主窗 800×600、独立窗 640×360，明暗主题、10/18 字号及长名称各测。窄窗确认工具栏只有头像，读屏仍可获得完整身份。Tab 到头像，Enter/Space 展开，核对完整名称和当前标识。Esc 返回头像，重开用方向键切换，检查页组和可见焦点。窗口宽度恢复后显示名称。
2. 从地址栏打开站点权限，切到另一窗再返回，确认目标未变。通过设置搜索打开代理表单，验证取消后焦点返回、失败保留输入、成功显示实际出口。删除或清除时取消，核对原对象仍在。组合输入 Enter 只完成输入。
3. 各平台记录快捷键、焦点、菜单加速键和一次可见结果。按 [macOS 矩阵](../.agents/skills/qa-ui-auto/references/macos-ui-compatibility.md) 分别观察 AppKit、原生按钮、实际系统按键和 WebView 回调。窗口并回时未决请求只处理一次，终端 Control 信号不被占用。

### 执行与证据

- 初版只交付文档和图稿。本分支已有产品实现与可执行用例，当前映射见 P7。产品改动前先记录同一入口的基线；报告中的问题若未确认，保留可观察结果及原断言。改后同时验证目标与保留行为。现有 001–022 为选例依据，编号存在不代表已执行。
- 实施期根目录运行 `pnpm exec vitest run src/stores/browserStore.test.ts src/components/settings/BrowserSettingsPanel.test.tsx`，按改动增加相邻测试，执行 `pnpm check:refactor`、`pnpm build`，受影响模块单独生产构建。在 `src-tauri/` 运行 `cargo test --lib browser::`、`cargo fmt -- --check`。集成、真实网络、OS 与跨进程验证走 CI。
- 同批更新 YAML 的 `id/covers/fixtures/modes` 和需求步骤、`ui_standard`、[功能清单](../qa-ui-auto-tests/feature-list.md)、[策略](../qa-ui-auto-tests/ci/policy.yaml)、[依赖](../qa-ui-auto-tests/ci/dependencies.yaml)。新增对话框登记 UI 契约，控件变更再生成目录。提交后相对实际 PR 基线做开发契约检查，另查工作区、目录审计和选例计划。
- 按 [托管流程](../qa-ui-auto-tests/ci/README.md) 三平台执行，使用独立 `com.taomni.app.qa` 和一次性资料，环境内 native 串行。UI 改动带 ui-contract，新增功能与 UI 重构另跑完整 browser/native crash-regression 并匹配 QA release。签名依赖如 012 在受信任来源补跑。无匹配能力时保留缺口。
- 按阶段保存 `selection.json`、`ci-summary.json`、分片 `summary.json`、`runner_receipt.json`、脱敏前后截图与必要系统结果。核对 SHA、用例摘要、runner、平台、模式和构建身份。列明通过、失败、跳过和未执行，失败保留原证据并重跑。缺失的必需证据阻止对应阶段关闭。

<a id="audit-map"></a>
## 15. 审核问题与验收追踪

沿用六轮讨论前归并的 49 项。A 后的数字为审计 A 行号，B §2 为审计 B 的本地预览补充。**静态**表示 C 记载代码事实，**部分**表示结论需拆开、依赖平台或存在分歧，**待核**表示 C 未独立确认。表中「静态/部分/待核」是原始审核分类，不是当前通过状态。实际实现记录见 §13；每项真实验收保持待执行直至具备匹配记录。[当前实际用例映射与证据规则](tao-browser-security/release-evidence.md) 优先于历史提议编号。右列关联 §14 的 V，按同号 AC 在 §13 找到交付阶段。

| 序号 | 原编号 | 报告证据 | 处置与验收结果要求 | 验证 |
|---|---|---|---|---|
| 01 | V2 | 部分 | 远控独立登录且执行统一策略，既有共享状态推断不作前提 | V-12 |
| 02 | M5 | 静态 | 命令、窗口及模块授权与声明一致 | V-03 |
| 03 | V1 | 静态 | 代理偏好与错误不回传明文凭据 | V-03 |
| 04 | H4 / V6 | 部分 | 分别记录 Linux 实际沙箱与跨站隔离，落实 D17 | V-13 |
| 05 | A84 | 待核 | 应用壳保持本地，普通网页由独立网页表面承载 | V-02 |
| 06 | A89 | 待核 | 下载列表、路径及操作遵循任务归属和并回结果 | V-03、V-05 |
| 07 | H1 / V11 | 部分 | 顶层内容与地址、站点身份一致，拒绝时显示明确结果 | V-02 |
| 08 | H2 / V4 | 静态 | 保留用户开发访问，站点访问依来源与目标分类决定 | V-04 |
| 09 | H2 / V5 | 部分 | 各平台记录实际子资源覆盖，WebSocket 单列 | V-04、V-13 |
| 10 | M3 / V12 | 部分 | 采用 C 的逐跳说明，分别核对下载降级和最终资源一致性 | V-06 |
| 11 | M2 / V16 / V18 | 待核 | WebRTC 默认关闭，授权后核实实际出口 | V-04 |
| 12 | A75 | 待核 | HTTP 明示、证书详情和错误恢复符合 D25 | V-02 |
| 13 | H3 | 部分 | 禁网的实际效果与预览提示一致 | V-11 |
| 14 | M6 | 静态 | 关联资源可用，扩大至项目目录经过明确授权 | V-11 |
| 15 | M7 | 静态 | 开启联网仍执行本地网络策略 | V-11、V-04 |
| 16 | H3 / M6 | 部分 | 横幅、设置和实际范围使用同一状态 | V-11 |
| 17 | B §2 | 待核 | 预览桥消息不替代宿主确认 | V-11 |
| 18 | A88 / B §2 | 待核 | 原生预览授权随关闭和撤销失效 | V-11 |
| 19 | A88 | 待核 | 资源预算和消息队列有界，关闭后回收，界面仍可操作 | V-11、V-15 |
| 20 | M1 / V7 | 静态 | 展示平台信誉服务的可用性和实际状态 | V-13 |
| 21 | M1 / V8 | 静态 | 对照最终成品的系统来源信息 | V-05 |
| 22 | M1 / V9 | 待核 | 风险类型及类型不一致需要明确确认 | V-05 |
| 23 | V9 / A79 | 待核 | 待确认、并发、磁盘预算生效，取消释放空间 | V-05 |
| 24 | V10 / A76 | 部分 | 分别验证建议名显示与用户最终选择的路径 | V-05 |
| 25 | A77 | 待核 | 显示来源，保存对话框有序且目标稳定 | V-05 |
| 26 | A78 | 待核 | 确认覆盖时绑定实际目标，取消不改旧文件 | V-05 |
| 27 | V22 / A80 | 待核 | 临时文件身份和发布目标变化时停止并提示 | V-06 |
| 28 | A81 | 待核 | 一次性及会话下载保留正确响应语义 | V-06 |
| 29 | V23 / A82 | 待核 | 无可靠续传依据时重新开始，保留已有完整性要求 | V-06 |
| 30 | V3 | 待核 | Linux 代理连接复用时各请求策略和凭据归属一致 | V-04 |
| 31 | V15 | 待核 | 代理校验与实际请求使用一致的规范化目标 | V-04 |
| 32 | V20 | 待核 | 连接并发、总时限和空闲回收有界，可取消和恢复 | V-04、V-15 |
| 33 | V24 | 待核 | 确认代理认证要求与凭据释放，运行参数和诊断不显示秘密 | V-03、V-04 |
| 34 | A72 | 待核 | D4 保留默认直连并显示出口，不承诺额外加密 DNS 能力 | V-04 |
| 35 | M4 / V14 | 静态 | macOS 未开视图时实际清除持久站点资料 | V-10 |
| 36 | V13 | 待核 | Windows 清除后仍正确识别代理重建状态 | V-04 |
| 37 | V21 / A73 | 静态 | 密钥保护落在 Vault 和系统安全存储，验证锁定与恢复 | V-10 |
| 38 | V21 / A73 | 部分 | 核对本机访问权限、历史索引、备份范围及诊断脱敏 | V-10 |
| 39 | V21 / A74 | 待核 | 核对清除范围、异常记录保留和旧数据回填，不承诺物理擦除 | V-10 |
| 40 | A70 / V19 | 待核 | D12 保留系统默认，明确各端差异 | V-13 |
| 41 | A71 | 待核 | 无痕不进入普通历史、备份和会话恢复 | V-09 |
| 42 | V16 | 部分 | Windows 认证、证书、消息、脚本对话框与代理设置按实际能力记录 | V-02、V-13 |
| 43 | V17 / A83 | 静态 | 确认目标可查看，敏感字段默认遮盖 | V-09 |
| 44 | V17 | 部分 | 核对外部应用支持范围、弹窗所属页和授权有效期 | V-09 |
| 45 | V18 | 待核 | macOS 认证、主框架、出口变化及原生资源回收分别记录 | V-02、V-13、V-15 |
| 46 | V19 | 待核 | Linux 对话框、全屏退出、认证和存储策略有平台结论 | V-13 |
| 47 | A86 | 待核 | D9 提供版本及更新建议，保留旧版本运行选择 | V-13 |
| 48 | A85 | 待核 | 链接、主机、全屏退出、脚本提示与自动播放状态可辨识 | V-14 |
| 49 | A87 | 待核 | 文件选择、拖放、设置失败和站点控制反映各端能力 | V-13、V-14 |

实施回填以序号和平台为单位，记录基线、原因或差异、关联提交、实际 case ID、运行链接、结果、剩余限制。复审未确认的子项保留原编号单独记录。已有能力可凭匹配证据标记符合，用户接受的差异写明对应 D 编号和未覆盖范围，不能直接记为已修复。

### 本地项目授权 IPC（AC-11）
- `browser_project_pick({subject,remember,language})` 不接受目录路径。`subject` 为当前 `leaseId/epoch/tabId/token`；设置预置使用 `null`，仅普通主窗口可用。取消返回 `false`；系统选择后须在原窗口确认规范目录、身份、递归只读和期限。过期的文档、窗口、身份或已锁定的资料空间不生效。
- `browser_project_list()`/`browser_project_revoke({id})` 仅管理当前普通身份；`LocalPreview.project` 存在时展示 `id,path,since,remembered`。无痕仅可为当前预览临时批准，临时附件不能扩大。授权不进可移植备份；撤销、按时段清除和标签关闭不改写源文件。
- 未授权项目时脚本与样式仍可使用真实源文档/样式声明的受限类型相对依赖；动态数据和未声明邻近文件需要另行授权。网络许可与文件范围互不替代。

### 本地预览开发来源（AC-04/11）
- 通用联网许可不自动授权本地 IP 或 LAN。普通本地文件可由当前宿主窗口另行向系统确认一个具体开发来源，仅这个预览、协议、主机、端口生效。临时附件不能扩大；关闭、阻止网络、变换项目或撤销会结束该许可。撤销更换令牌并取消原传输。
- 直连资源在实际连接前只解析一次，逐个验证候选地址并把连接固定到核准地址，保留原 HTTP Host/TLS SNI；每次跳转重复校验。代理保留远端解析语义，不在本地预查域名。当前没有可信代理端的地址证明，因此只接受已允许的 IP 目标，域名资源受限且会解释原因，不改用直连。以上是宿主资源加载器的边界，不等于三端 WebView 全面网络隔离。
- TC-BROWSER-070/071 已编写。三端真实系统确认、WebView 与网络出口均未执行。


<a id="native-security-capabilities"></a>

### 实际原生交互设置与宿主规则（AC-03/13/14；42、45、46、48、49）

“关于浏览器 → 原生网页交互”分别列出链接目标、音视频手势、网页全屏、脚本弹窗、文件选择、外部拖入和站点认证。适配器必须来自当前实际视图及代次，平台名称、引擎版本和预览数据不能代替它。WebKitGTK/WKWebView 请求音视频用户手势并读取真实设置；WebKitGTK 由原生命中提供链接来源（不含路径、参数），WebView2 启用并读取原生状态栏，也读取脚本弹窗和外部拖入设置。WebView2 创建远程视图前禁用并回读网页宿主消息及宿主对象；失败不导航，并释放此次创建的控制器和容器。独立环境不再同时传入与系统信誉请求相冲突的关闭开关。没有对应 getter 时显示未知或系统管理，不由“禁止网页文件选择”推断“系统禁止拖入”。

TC-BROWSER-072 的离线夹具只显示选择/拖入计数，从不读取文件内容或上传。受控认证入口仅供取消，不需输入任何凭据。三端操作系统行为必须分别复验，尤其是对话框能否取消、是否回到原窗口、退出全屏后工具栏是否恢复，以及实际媒体播放/网络出口。设置读回不能解除 AC-04 或 AC-13 的真实环境门禁。

WebKitGTK 只会给当前视图绑定、路由修订、实际回环监听地址和端口均匹配的首次 Basic 代理挑战提供本地临时凭据；引擎不保存该凭据。失败、重复、普通站点认证和旧上下文都取消，绝不改用直连。TC-BROWSER-006 补充受控换路验证，不收集认证头；实机未执行。

代理转发器每条路由最多同时服务 64 个连接，整个进程最多 256 个；满额不排入无界队列。请求头从开始读取起有绝对期限；活动隧道按双向合计流量判断 5 分钟空闲，单连接最多 8 小时。换路/关窗时取消当前路由的任务并回收配额。长时间单向传输不是空闲；未承诺操作系统或引擎一定自动恢复中断的连接。TC-BROWSER-006 保留真实流式回归，V-15 的现场数值仍待执行。

代理普通 HTTP 请求通过项目锁定的标准 HTTP/1 实现解码请求与响应；每次普通交换结束即关闭，不把首个请求的许可借给同一连接上的后续消息。HTTP 上游使用经过校验的规范化绝对地址；SOCKS 使用同一地址推导的目的主机、端口、Host 和路径。只有与本次 WebSocket 握手匹配的原生 101 响应才进入同一连接的数据阶段；正常 POST、分块上传和流式响应保留。CONNECT 同样使用已校验的规范化主机和端口。代理认证不作为网页认证提示外发。TC-BROWSER-006 保留实机路线、流式和 WebSocket 确认；本地 HTTP 库的内存双工测试不是浏览器验收。

“关于浏览器 → 网络和进程防护覆盖”分别说明各引擎的子资源地址回调、WebSocket、原生 DNS 实际对端、跨站进程隔离与 WebRTC 例外。无原生视图或过期视图均不推断。Windows/macOS 锁定的公共 SDK 没有本实现可回读的独立 WebRTC 通道总开关；拒绝设备、设置代理、可用的 WebView2 地址过滤均不能证明数据通道关闭。WebKitGTK 可回读视图禁用状态，但没有可同时满足原始发起站点和实际强制出口的按站点放行，因此不签发此类许可。D6 的完整三端保障仍不可声称。普通原生引擎没有独立对端 DNS 或完整 WebSocket 观测，不与直接本地 HTML 加载器的逐跳校验混为一谈。

核对依据：[Apple WKPreferences 公共接口](https://developer.apple.com/documentation/webkit/wkpreferences)；[Microsoft WebRtcLocalhostIpHandling](https://learn.microsoft.com/en-us/deployedge/microsoft-edge-policies/webrtclocalhostiphandling) 中限制非代理 UDP 的设置仍可使用 TCP，不能当作通道已整体禁用。此背景说明不代替任何平台实测。

macOS 14+ 的独立 WebKit 存储对已认证 HTTP/SOCKS5 出口使用有界的本机转发租约。上游用户信息只在宿主网络层；系统配置收到一次性本机凭据，显式禁止直连故障转移并回读配置数量。地址与端口分开，包括 IPv6 和 HTTP 80。换路回收旧租约；系统旧版本仍拒绝而不直连。原生 API：[配置认证](https://developer.apple.com/documentation/network/nw_proxy_config_set_username_and_password%28_%3A_%3A_%3A%29)、[禁止故障转移](https://developer.apple.com/documentation/network/nw_proxy_config_set_failover_allowed%28_%3A_%3A%29)。数量回读不是实际出口证明；TC-BROWSER-006 的 macOS 双代理、失败和撤销观察未执行。

WebView2 在选择已认证出口时同样只接收本地监听地址，不将上游用户信息放入进程参数。创建原生视图时必须成功注册 [BasicAuthenticationRequested](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2basicauthenticationrequestedeventargs)，认证事件须来自当前物理视图、路由代次、本机监听 URI 和独立随机 realm；失败或旧视图不释放令牌，普通网站认证不代填。WebKitGTK 也核对本次监听的随机 realm。旧 WebView2 缺少事件时只拒绝对应已认证操作，不禁用引擎。TC-BROWSER-006 Windows 实机凭据、代理计数与失败路径未执行。

代理上游拒绝认证、连接或握手失败时，本机转发器关闭已选通道，不返回伪装为原站的 502 页面，也不尝试直连。原站**实际**返回的 HTTP 错误（含正文）则仍原样作为该站响应。原生引擎据此可走已有传输失败 → 宿主“检查代理/重试”路径；不同引擎实际显示与焦点仍需 TC-BROWSER-073–076 在目标系统验证。

托管 QA 的 Linux 首航修复（V-13，待固定版本实跑）：仅凭 WebKitGTK 上下文的沙箱偏好不能证明 sandbox 进程能启动。使用有界的独立、固定离线文档启动观察；若启动资格未确认，在交给真实站点或打开资料前阻断，不提供本次例外。TC-BROWSER-077 同时检查独立临时引擎、原业务窗口和真实请求数；保留 TC-BROWSER-066 的自然限制与取消条件。没有放宽主机防护或更新 D6/AC-04 的验收结论。

### QA48：普通历史操作的回执边界

TC-BROWSER-002 的 Back/Forward 只在原平台客户端受理后回报“已请求”；文档提交仍须观察原生页，不能自动重放或放宽地址准入。QA39 的固定版本完整结果及 QA48 候选说明见[托管验收记录](tao-browser-security/hosted-qa-closure.md)。未据此提升 AC 状态。

### QA49：路由规则披露快捷键的验收方式

TC-BROWSER-042 的隔离 macOS WKWebView 用例区分“摘要收到键”与“原规则控件确实收起或展开”，同时核对原规则数量和焦点。它不能代替 macOS 硬件按键验证，也不改变规则或身份安全策略。详见[托管验收记录](tao-browser-security/hosted-qa-closure.md)。

### QA50：换路影响确认绑定原请求

TASK-P2/P3 的连接方式审阅只显示本次请求的有限模式及原有影响，不显示认证信息。已安装 WK 视图的真实出口更换须走原重建确认；GTK 的完整实时更新仍不得伪造警告。固定 QA39 的实际证据、确认与流量的区别见[托管验收记录](tao-browser-security/hosted-qa-closure.md)，不提升未经实跑的 AC。

- QA51（本地候选）：Windows 普通应用退出/重启在确切的原站点环境等待有界的正常资源释放回执。它不证明 cookie 落盘；TC-BROWSER-010 继续要求真实原站独立验证，AC 状态未提升。详见[分平台证据](tao-browser-security/hosted-qa-closure.md)。
- QA52（本地候选）：TASK-P2 浏览器保护启动的可用性结果拆分为系统明确拒绝、缺图形会话或原因未证实，三者一律不开站、不提供绕行入口。TC-BROWSER-065 仅扩展预览，TC-BROWSER-066 保留真实原生要求；本地真实 GTK 的缺显示负例不是受保护浏览成功，不提升 AC。见[实测边界](tao-browser-security/hosted-qa-closure.md)。
- QA53（本地候选）：V-12 监听设置区分启停请求和实际结果，不再公布已停止的任务地址或不再有效的配对展示；新增不触及远程输入的独立回环原生用例 TC-MOBILE-023。见[实测与边界](tao-browser-security/hosted-qa-closure.md)，尚未计入托管通过。
- QA54（本地候选）：保护性地址拒绝按当前已知导航归并显示次数，不能把两个不同目标、操作或文档误作同一授权。固定 QA47 的完整实跑、未分配宿主和原始下载边界已写入[证据记录](tao-browser-security/hosted-qa-closure.md)，未提升未经实跑的 AC。
- QA57 固定回执与 QA58–62 本地候选见[分平台验收记录](tao-browser-security/hosted-qa-closure.md)。macOS 的 WKWebsiteDataStore 对象读回只能证明配置已装入。对已观察到直连的 HTTP 代理加明文 HTTP 回环导航组合，在交给 WebKit 前拒绝。该限制不满足 075/076 对真实认证的要求。GTK 宿主拒绝、Windows 构建中断、D6 及未执行项均保留原验收边界。
