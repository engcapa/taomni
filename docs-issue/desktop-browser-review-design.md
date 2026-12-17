# 内置桌面浏览器 Review 与修复交接

**建议暂缓合并。** 分支 `feat/desktop-browser-design` 的实现提交 `6e76aaf5f30b59e9f284edfb175cf66506f510c4` 有 3 项 P0、7 项 P1。本文保留评审顺序，R01 至 R10 对应原问题 1 至 10。**可开始修复，尚未修复或验收。**

[任务索引](#tasks) · [P0](#p0) · [P1](#p1) · [可直接加入的失败测试](#r07) · [QA 补齐清单](#qa) · [执行与交付](#handoff)

## 1. 接手前先确认基线

- 产品要求以 `a7482ee603ecc629b4bb9039fe06d42684ba8616` 的 [主设计](../docs-feature/desktop-browser-design.md)、[本地 HTML 迁移](../docs-feature/desktop-browser/html-migration.md) 和 [验收计划](../docs-feature/desktop-browser/verification.md) 为准。评审比较这两个提交，涉及 388 个文件。本文的源码行号固定在 `6e76aaf5f`，后续优先按符号定位。
- 评审时本地工作区干净，开发分支领先远端一个提交。GitHub 分支当时指向 `a7482ee60`，按实现 SHA 查询到 0 次 Actions 运行。另一工作副本接手先确认包含实现提交，如果只有设计提交，需取得开发提交再开始修改。后续进展以实际仓库为准，保留其他人的未提交工作。
- 当前环境为 Linux Mint 22.3 x86_64。评审独立执行的 Vitest 范围见 §6，17 个文件共 227 项通过。补充的 R07 临时回归测试失败，实测返回旧租约、最终状态变为 `idle`。临时文件已清理，§4 给出可复用测试。其余问题来自源码检查和 API 约束，文中触发步骤供改前复现，未声称已经在三端复现。
- 开发者报告 Rust 306 项通过、定向 Vitest 311 项通过及 3 项跳过、browser QA 13/13、Linux native QA 10/10、构建与目录检查通过。上述数字与评审抽查范围分开记录。当前缺少与实现 SHA 对应的托管分片回执。`F-BROWSER-1` 的 107/111 为所报覆盖统计，不能证明未执行的交互和原生边界。
- 此次只交付修复说明。所有改后断言、真实网络与重启、原生输入、安装包增量、Windows/macOS 结果均待执行。没有新增产品决策。修复实现沿用 [工程规范](../AGENTS.md)。

```bash
git status --short --branch
git log -3 --oneline
git merge-base --is-ancestor 6e76aaf5f HEAD
git diff --stat a7482ee60..6e76aaf5f
```

<a id="tasks"></a>
## 2. 任务索引与实施顺序

每行对应一个工作包。文中 `AC-Rxx` 和 `V-Rxx` 指本次修复的验收和验证，末列指向原设计。建议先复现 R07，优先消除 R10 对 R03 的阻碍。R01 的两端最小驱动验证、R02 的关闭保护及 R09 的事务测试可独立开始。

| 任务 | 优先级与内容 | 依赖及完成条件 | 原设计验收 |
|---|---|---|---|
| [TASK-R01](#r01) | P0 · Windows 和 macOS 原生驱动 | 可直接启动，联调 R02/R03/R04/R05/R08。AC-R01、V-R01 | AC-02、03、06、12 |
| [TASK-R02](#r02) | P0 · 未保存内容和批量关闭 | 先定义关闭前检查，与 R05 共用文档移交约束。AC-R02、V-R02 | AC-02、04、08、11 |
| [TASK-R03](#r03) | P0 · 代理失败和锁定后的网络 | 先修 R10，统一 R01/R06/R08 的网络准入。AC-R03、V-R03 | AC-03、06、07 |
| [TASK-R04](#r04) | P1 · 网站登录态 | 可直接启动，清理和分区与 R01/R08 联调。AC-R04、V-R04 | AC-10 |
| [TASK-R05](#r05) | P1 · 混合标签跨窗 | 先写混合页组回归，接入 R02 的未保存保护。AC-R05、V-R05 | AC-04、05、08 |
| [TASK-R06](#r06) | P1 · 已挂载窗口接收新链接 | 先写分派回归，联调 R03/R07。AC-R06、V-R06 | AC-02、09 |
| [TASK-R07](#r07) | P1 · 快速切回的租约竞态 | 可直接复制失败测试。AC-R07、V-R07 | AC-01、04、11 |
| [TASK-R08](#r08) | P1 · 有身份的下载 | 可先扩夹具，原生传输与 R01/R03/R04 联调。AC-R08、V-R08 | AC-06、07 |
| [TASK-R09](#r09) | P1 · 恢复记录非原子迁移 | 可直接用临时 SQLite 测试，恢复加载与 R03 联调。AC-R09、V-R09 | AC-05、10 |
| [TASK-R10](#r10) | P1 · 代理错误处理重复加锁 | 可直接启动，与 R03 共用生命周期文件。AC-R10、V-R10 | AC-06、11 |
| [TASK-QA](#qa) | 集成 · 原有回归与证据 | 各任务同批补用例，最后汇总 `AC-R01` 至 `AC-R10` 及原设计 V-12 包体差值 | AC-01 至 AC-12 |

### 2.1 已定决策与共享代码责任

| 决策 | 来源与边界 | 影响 |
|---|---|---|
| DEC-R1 | 用户已定，沿用原 DEC-01 至 DEC-04。Core 内置系统 WebView，左栏入口在 Explorer 上方，默认整组切换，支持单页移出。用户确认恢复后才访问旧网站。特定系统缺能力时明确说明，禁止静默切换系统浏览器或网络出口。 | R01、R03、R05、R06、R07、R09 |
| DEC-R2 | 用户已定，沿用原 DEC-05 至 DEC-07。保留 1A 本地工具和隔离、2C 内置默认与单次改选、3A 本机登录态、收藏与 30 天历史。避免重新引入旧 HTML 查看器、专用 IPC 或插件安装提示。 | R02、R04、R06、R08、R09 |
| DEC-R3 | 技术建议，依据现有调用链。保留 Core 的唯一页组归属、原生权限和下载任务所有权。每个异步操作绑定原窗口、原标签及版本，确认或回调过期时保留原数据。业务锁只保护短时间状态变更。 | R02、R03、R05 至 R10 |

- **接口协调**　R01 维护 [Driver](../src-tauri/src/browser/driver.rs) 的跨平台边界，R02/R03/R05/R08 先约定各自需要的能力。R10 和 R03 顺序修改 `service/lifecycle.rs`。R07 负责 `browserStore.ts` 挂载生命周期，R06 负责 Core 分派。R09 负责检查点读写与故障测试。避免多个改动同时重写同一入口。
- **兼容**　保持 `browser_request_open / browser_open / browser_apply / browser_release` 和 `browser://change / browser://open-request` 的现有调用方向。确需新增动作时同步 Rust 枚举、[TS 类型](../src/lib/ipc/browser.ts)、[stub](../src/stubs/commands/browser.ts)、权限与契约。保持其他模块的 `coreApiVersion` 和 Core-only 可用性。
- **拆分**　基线 `browserStore.ts` 已 783 行、`session_tabs.rs` 已 752 行。将新增的生命周期或关闭协调职责提取到独立文件，保留原有导出与调用方向。遵守 800 行上限。修复及测试按问题组织，避免为修单个问题重排无关代码。

<a id="p0"></a>
## 3. P0 修复工作包

<a id="r01"></a>
### R01　Windows 和 macOS 仅有占位驱动

**源码事实**　[platform/mod.rs L25–33](../src-tauri/src/browser/platform/mod.rs#L25) 将所有非 Linux 目标指向 [unsupported.rs L42–69](../src-tauri/src/browser/platform/unsupported.rs#L42)。该实现返回 `Caps::limited`，`set_proxy / ensure_view / navigate` 均失败。[默认偏好](../src-tauri/src/browser/model/state.rs#L229) 已改为 `internal`，影响原先可从工作区、终端和文档打开的链接。

**改前触发**　在 Windows、macOS 的干净 QA profile 中首次使用内置浏览器，分别从地址栏和 Markdown 打开受控 HTTPS 页面。记录能力、错误码、站点请求与窗口结果。当前驱动没有加载远程网页的实现，三端编译通过也无法补足此能力。

**建议修改**

1. 在 `src-tauri/src/browser/platform/` 拟增 Windows WebView2、macOS WKWebView 适配，调整 `mod.rs` 的 `cfg` 与 Cargo 目标依赖。先做每端一个主窗、一个受控站的可加载闭环。原生对象归 UI 线程，Core 透过现有 Driver 发送命令、接收事件。网页不继承 Tauri 壳的初始化脚本、IPC、协议权限或数据目录。
2. Windows 建独立 Environment、profile 与子视图，处理 DPI、父窗口变更和输入。macOS 使用独立配置、网站存储与 delegate，区分系统版本的持久存储及代理能力，主线程处理裁切、焦点和 NSView 迁移。保留最低系统部署目标，按运行时能力报告限制。
3. 依次接入地址、标题、导航历史、查找、停止、进程失败、权限、新窗、下载拦截、代理与切窗。无法满足隔离或当前路由时禁止请求，保留用户可复制的原目标和经验证的「在系统浏览器打开」动作。保留用户选择系统默认、单次改选及外部服务授权。不得用平台判断改写用户偏好。

**AC-R01 / V-R01**　Windows x64、macOS arm64/x64、Linux x64 分别在托管原生 QA 上用 `TC-BROWSER-001/002/003/004/006/007/009/011` 核对两种入口、实际页面内容、唯一请求、真实焦点与站点隔离。确认不支持的单项能力有具体原因，支持基线必须成功加载。保存每端引擎版本、能力表、窗口图与网络记录。Core-only 无模块时本地 HTML 仍能打开。

<a id="r02"></a>
### R02　关闭前未保护 HTML 源码和网页表单

**源码事实**　[BrowserTabStrip.tsx L106–155](../src/components/browser/BrowserTabStrip.tsx#L106) 的单关与批量操作分别进入命令和直接 action。[act_close 及批量分支](../src-tauri/src/browser/session_tabs.rs#L535) 先记入最近关闭并销毁资源。[LocalHtmlPane 清理](../src/components/browser/local/LocalHtmlPane.tsx#L144) 在卸载后调用 [DocumentStore.release](../src/stores/documentStore.ts#L488)。草稿落盘不提供保存、放弃、取消选择。Linux [destroy_view](../src-tauri/src/browser/platform/linux/window_ops.rs#L243) 直接移除视图。实际数据损失及各端离开保护待复测。

**改前触发**　打开一个本地 HTML，分栏输入未保存文字并切至另一页。另开带离开保护且已编辑的测试表单。分别尝试中键、关闭按钮、Ctrl/⌘+W、关闭其他、关闭右侧和全部关闭。关注非活动页、保存冲突以及批量操作中第二项取消时第一项是否已销毁。

**建议修改**

1. 在 [browserCommands.ts](../src/lib/browser/browserCommands.ts#L247) 及标签菜单共用拟新增的关闭协调函数。Core 先固定实际待关的 `tabId[]`、所有者、页组版本和操作 ID。结合活动与后台本地文档的规范路径、编辑版本和只读信息核对脏状态。关闭协调要覆盖未渲染的后台标签。
2. 先收集本窗文档决定和平台离开保护。复用文档保存及冲突处理，保存失败或任何一项取消时不销毁标签、修改最近关闭或释放临时文件。平台只有破坏性关闭 API 时不得在准备阶段直接调用，按主设计 §3.2 提前说明影响并允许取消。确认期间阻止同一批次重复提交，交互和 I/O 期间释放业务锁。
3. 提交前复核标签、所有权、文档版本和导航代次，状态变化则取消或重新收集决定。统一处理后继、最近关闭和资源释放。主窗退出、独立窗并回及 R05 的破坏性重建共用保护，普通切页、切侧栏和无损迁移不触发关闭。临时文件只在最后一个所有者真正释放时删。

**AC-R02 / V-R02**　扩展 [本地组件测试](../src/components/browser/local/LocalHtmlPane.test.tsx)、[会话测试](../src-tauri/src/browser/tests/session.rs)、`TC-BROWSER-002/004/008/011`。取消后核对原表单、源码、页数、顺序、活动焦点和临时文件。保存成功核对内容、编码、BOM 与换行，放弃不改磁盘，冲突保留草稿。批量全同意后每项只释放一次，后台下载继续。保留 SFTP 与 Mail 的只读和重试所有权。

<a id="r03"></a>
### R03　代理切换失败和 Vault 锁定时，原生网络未同步停用

**源码事实与待验证风险**　[应用代理刷新](../src-tauri/src/browser/service/lifecycle.rs#L132) 在解析失败时写入 `RouteState::Failed`，现有引擎配置没有随之撤销。[专用代理保存](../src-tauri/src/browser/service_prefs.rs#L99) 允许不完整配置进入失败状态，[引擎初始化](../src-tauri/src/browser/service/engine.rs#L38) 忽略首次 `set_proxy` 错误。[锁定处理](../src-tauri/src/browser/service/lifecycle.rs#L9) 隐藏网页并撤销本地预览，隐藏不会停止正在执行的网络请求。需用独立观测区分已打开页面沿用旧出口与新导航被拦截。

**改前触发**　跟随应用设置，先让直连页面周期性读取带序号的受控资源，保持后台页和长连接。将应用代理改为解析失败的会话配置或使凭据不可用。分别记录已有页面、后台资源、新导航、下载和本地 HTML。另测使用带凭据代理时锁定 Vault。仅测试一个关闭端口的新导航不足以覆盖此问题。

**建议修改**

1. 先修 R10。统一网络状态变更入口，区分尚未提交的浏览器专属配置与已经改变的全局策略。前者保存失败可保留上次已确认配置，后者失效后立即关闭旧出口的准入。增加单调路由版本，阻止旧的成功回调覆盖新的失败或锁定状态。
2. 将原生暂停或阻断、终止旧代理连接、下载暂停和本地授权失效接入同一切换流程。直接出口也必须处理。单纯停止顶层加载无法覆盖子资源、定时器及 WebSocket。若引擎必须重建才能隔离，先处理 R02 的未保存保护，同时保持网络阻断。不得将空代理地址解释为阻断，[当前空值表示直连](../src-tauri/src/browser/platform/linux/state.rs#L466)。
3. 只有引擎确认成功才标记 Ready。核对首次初始化、已挂载链接、待加载标签、会话恢复、下载重试与续传全部执行同一准入。Vault 锁定时遮挡网页，终止凭据依赖工作并撤销本地授权。解锁后复核策略，由用户主动重试，避免静默重放。保留独立 HTML 代理作用域。

**AC-R03 / V-R03**　扩展 [TC-BROWSER-006](../qa-ui-auto-tests/cases/TC-BROWSER-006-native-proxy-routes.testcase.yaml)、`TC-BROWSER-005/007/008` 与 `TC-FILE-OPEN-009`。以策略切换时间和请求序号为界，检查源站、代理 A/B、系统代理 C 和直连计数。生效后旧出口无新请求，旧流停止，失败时无旁路，恢复重试只经过新出口。另测一开始驱动拒绝配置、快速连续切换、取消编辑和单独选择直连。证据中去除代理凭据及 URL 敏感参数。

<a id="p1"></a>
## 4. P1 修复工作包

<a id="r04"></a>
### R04　Linux 声明支持持久登录，实际未配置 Cookie 持久化

**源码与 API 事实**　[ensure_context](../src-tauri/src/browser/platform/linux/state.rs#L440) 仅设置数据和缓存目录，[caps](../src-tauri/src/browser/platform/linux/mod.rs#L217) 却固定声明 `persistent_sites: true`。WebKitGTK 的 `webkit_cookie_manager_set_persistent_storage` 接口说明默认不持久保存 Cookie。可对照 [vendored Wry 的初始化](../src-tauri/vendor/wry/src/webkitgtk/web_context.rs#L41)。仅查 localStorage 或历史记录无法验证此项。

**改前触发**　受控站同时设置一个有效期跨重启的测试 Cookie 和一个会话 Cookie。正常退出后用同一 profile 启动，确认前不请求，确认后手动访问由服务器判定登录状态的页面。再次用另一个 profile 打开同一站点对照。只记录测试标记是否存在。

**建议修改**　创建非临时 `WebsiteDataManager` 后、首次请求前取得 CookieManager，使用 profile 专用私有目录下的持久存储，优先 SQLite。核对所用 WebKitGTK API 与版本，无法安全初始化时报告限制造成的登录影响。不得借用主壳或系统浏览器的数据。同步调整 [清站点数据](../src-tauri/src/browser/platform/linux/site_ops.rs#L17) 与 [清理失败标记](../src-tauri/src/browser/service_prefs.rs#L311)，避免正在使用的存储被删除后又写回旧状态。清理不触及其他 profile，Cookie 文件不随备份迁移。

**AC-R04 / V-R04**　扩展 [TC-BROWSER-010](../qa-ui-auto-tests/cases/TC-BROWSER-010-library-data-and-clear.testcase.yaml)。受控站持久 Cookie 跨进程保留，过期、撤销和会话 Cookie 不被强制延长，跨 profile 不共享。清历史保留登录，清站点数据后重新访问必须重新登录，再次重启也不得复活。备份恢复到空 profile 后仅还原允许的收藏和偏好。另做 30 天边界前、边界上及边界后的访问记录、分页、联想与清理测试。

<a id="r05"></a>
### R05　空白页、本地 HTML 或待加载页会使整组移窗回滚

**源码事实**　[moveTabs](../src/lib/browser/browserCommands.ts#L338) 按设计提交整组逻辑 ID。[commit_transfer](../src-tauri/src/browser/session_transfer.rs#L394) 把同一集合交给 [Linux move_views](../src-tauri/src/browser/platform/linux/window_ops.rs#L159)，后者在 `state.views` 中逐一查找。空白页、本地 HTML 和尚未访问的恢复页通常没有原生视图，任一缺失会使整组回滚。只测三个已加载网页会漏掉该分支。

**改前触发**　依次准备已加载网页 A、本地文件 B、空白页 C、恢复后未选中的 D。点 `browser-move-group`，再用 `browser-reattach` 并回。另测纯空白组、单独移出 B 和移动非活动页。

**建议修改**

1. Core 准备阶段冻结有序的逻辑集合，另列确有原生视图的子集。核对 `view_ready` 与驱动实际持有的视图。只对后者调用 `move_views`，空子集可以直接执行逻辑交接。区分预期无视图和应有视图丢失，后者必须失败回退，避免简单忽略全部缺失 ID。
2. 迁移成功后按完整逻辑集合一次提交归属、顺序、活动页和焦点。只在提交成功后撤销旧本地授权。移交本地源文件的文档引用、设备和分栏状态，保持待授权、默认离线，禁止复制旧令牌。临时副本在交接中保持引用。未保存源码无法安全接管时按 R02 保存或取消。
3. 目标先关、加载超时、迁移中途失败时逆序恢复原生父窗与焦点，不清原页、不误删临时副本。不能活迁移时，先告知重载影响，仅在用户确认后重放安全 GET，POST 和未知方法留在原窗。严禁为凑齐视图提前加载 D。

**AC-R05 / V-R05**　扩展 [transfer.rs 测试](../src-tauri/src/browser/tests/transfer.rs) 和 [TC-BROWSER-004](../qa-ui-auto-tests/cases/TC-BROWSER-004-detached-window-transfer.testcase.yaml)。用可观测的驱动替身验证只移出 A 的原生视图，原生模式核对四个逻辑页仅各有一个所有者，A 的表单与滚动保留，B 不继承联网授权，D 在选中前请求数为零。核对主窗已有页保留、关闭独立窗并回、拖出与右键等价、失败后能继续编辑。

<a id="r06"></a>
### R06　已有浏览器窗口收到应用链接后，新标签可能停在加载中

**静态因果链**　[request_open](../src-tauri/src/browser/session_open.rs#L287) 插入 Loading 标签并设置 `load_web`，函数尾 [丢弃该值](../src-tauri/src/browser/session_open.rs#L372)。[start_pending_loads](../src-tauri/src/browser/session_tab_support.rs#L168) 由 [browser_open 挂载阶段](../src-tauri/src/browser/session_ops.rs#L355) 调用。[前端监听器](../src/stores/browserStore.ts#L259) 只为本地 grant 执行接管。已挂载窗口不会保证发生下一次挂载。

**改前触发**　把全部页面移到独立窗并保持可见，主窗打开 Markdown 后点击新的受控目标 B。观察目标窗是否仅出现新标签，比较 B 的服务器请求计数及页面内容。另在已挂载的浏览器本地 HTML 中确认进入内置浏览器。对照从未打开过浏览器时的首次访问。

**建议修改**　由 Core 统一负责网页导航。`browser_request_open` 在创建标签后检查目标活动租约和引擎状态。已就绪的窗口经 R03 准入后立即调度该标签，未就绪的窗口保留原挂载补载。两条路径按 `requestId / operationId / tabId / navId` 去重，认领动作在同一状态变更中完成，执行前复核页组、租约和导航代次。关闭、转移、锁定或请求过期后不得迟到加载。加载失败保留可重试目标并提示，不能把分派成功当页面成功。前端继续只处理呈现、焦点和本地 grant，避免再发第二次导航。

**AC-R06 / V-R06**　补 [session.rs 测试](../src-tauri/src/browser/tests/session.rs)、[openWebLink 测试](../src/lib/browser/openWebLink.test.tsx) 和 `TC-BROWSER-009/012`。首次打开、已挂载目标、切窗中收到链接和同一请求重发，分别核对唯一活动标签、对无跳转受控目标恰好一次请求、正确正文及原文档仍可返回。单次系统打开、外部登录、邮件撰写、文件路径和取消确认均不得产生内置页面请求。

<a id="r07"></a>
### R07　快速切回浏览器复用了正在释放的租约

**已用 Vitest 复现**　[BrowserChrome](../src/components/browser/BrowserChrome.tsx#L60) 在卸载时异步释放。[releaseBrowser](../src/stores/browserStore.ts#L481) 等待 IPC 后才清状态。在此期间 [mountBrowser](../src/stores/browserStore.ts#L424) 返回旧 ready 租约。旧调用完成后把当前状态置为 idle。评审复现返回 `lease-1`，最终 `leaseId = null` 且 `status = idle`。这项测试验证 store 时序，实际 OS 切窗结果仍需 native 核对。

**先加入失败测试**　把下列 `it` 放进 [browserStore.test.ts](../src/stores/browserStore.test.ts#L153) 现有 `describe("browserStore")` 内，复用其 `beforeEach`、`harness`、`mount()` 和 IPC mock。它允许实现等待旧释放后再挂载，也允许立即开始下一次挂载。

```ts
it("keeps the new mount when the previous release finishes late", async () => {
  const { browserRelease } = await import("../lib/ipc/browser");
  await mountBrowser();
  let finishRelease!: () => void;
  vi.mocked(browserRelease).mockImplementationOnce(
    () => new Promise<void>((resolve) => { finishRelease = resolve; }),
  );
  const leave = releaseBrowser();
  harness.state.mount = { ...mount(), leaseId: "lease-2", epoch: 8 };
  const enter = mountBrowser();
  finishRelease();
  await leave;
  const next = await enter;
  const current = useBrowserStore.getState();
  expect({
    returned: next?.leaseId,
    current: current.leaseId,
    status: current.status,
  }).toEqual({ returned: "lease-2", current: "lease-2", status: "ready" });
});
```

**建议修改**　释放开始时同步摘除旧租约的可复用状态，捕获旧 listener、布局与代次的清理句柄。旧释放只能清自己的订阅，禁止在 await 后无条件 `clearListeners()` 或重置共享状态。同时修复 `browserOpen` 迟到返回时清掉新监听器的分支。若串行等待释放，确保等待中的重新进入最终真正调用新挂载，不让状态永久停在 mounting。单独保留标签和下载的 Core 生命周期。

**AC-R07 / V-R07**　运行 `pnpm exec vitest run src/stores/browserStore.test.ts`。追加旧挂载迟到、旧释放拒绝、连续退出再进入、旧 epoch 事件被丢弃及新 epoch 事件仍能更新内容。扩展 `TC-BROWSER-001/011` 快速执行浏览器 → Explorer → 浏览器，核对地址栏可输入、网页恢复、原会话未被关闭、下载未重复。禁止以延时或增加重试次数掩盖竞态。

<a id="r08"></a>
### R08　取消引擎响应后重新 GET，未保留原下载身份

**源码事实与待验证风险**　[WebKitGTK 下载拦截](../src-tauri/src/browser/platform/linux/view/download.rs#L28) 立即取消下载，缺失方法时按 GET 处理。随后 [transfer.rs](../src-tauri/src/browser/download/transfer.rs#L240) 通过 [独立 reqwest 客户端](../src-tauri/src/browser/download/http.rs#L54) 重发，未继承原站点身份。[plan_full](../src-tauri/src/browser/download/plan.rs#L186) 主要比较长度与摘要。若原响应缺这些信息，重定向后的 200 登录页有机会被当成成品。需由原生站点证明。

**改前触发**　扩展 [browser_site 夹具](../.agents/skills/qa-ui-auto/scripts/qa_ui_auto/fixtures/browser_site.py)，用测试身份依次触发公开 GET、登录后 GET、失效后跳转到 200 登录页、一次性地址和 POST 导出。记录原站收到的请求次数、方法、是否具备测试身份和成品摘要。覆盖没有 Content-Length、无摘要和同长度不同内容。

**建议修改**

1. 在 `DriverEvent::DownloadRequested` 和 [offer 管理](../src-tauri/src/browser/download/offers.rs#L170) 中保留原生响应的受控引用或明确的传输类型。将请求与发起标签、窗口、站点分区、路由版本及有效期绑定。仅确认可安全重放的公开 GET 进入独立客户端，未知方法保留未知，不猜测为 GET。
2. 认证、一次性和不可重放来源优先由原引擎分区受管保存至任务分片，用户选路径之前不得向最终目标写入。无法安全接管时明确说明并回到原站授权或重新生成。避免把 Cookie、Authorization 或凭据传给 renderer、任务日志、其他 profile 或重定向后的其他站点。
3. 接管后只有一个传输所有者。校验来源身份、原目标和最终响应的表示、重定向、长度、验证器及可用摘要。不能仅凭 200 判成功，也不能一刀切禁止用户有意下载的 HTML。无法证明同一资源时进入 `needsSource / restartRequired`，保留旧成品和安全分片。续传沿用 Range、If-Range、Content-Range 及原子替换约束。

**AC-R08 / V-R08**　扩展 [计划测试](../src-tauri/src/browser/download/tests/plan.rs)、[续传测试](../src-tauri/src/browser/download/tests/resume.rs) 和 `TC-BROWSER-007`。登录后下载必须得到夹具文件的实际字节与 SHA-256，失效不得用登录页面覆盖原文件。取消选择路径没有任务或成品，传输中取消由服务器观察断连。测试已知和未知长度的进度、切窗后同一任务、暂停退出、重启待用户继续、正确 206、错范围、200 重下、416 与校验失败。不可重放来源不得产生第二次请求。

<a id="r09"></a>
### R09　恢复记录转换存在先删后写窗口

**源码事实**　启动时 [load_startup](../src-tauri/src/browser/checkpoint/io.rs#L176) 在保存合并后的 pending 前删 working。用户恢复时 [act_session_restore](../src-tauri/src/browser/session_restore.rs#L51) 先清空内存与磁盘 pending，再合并、保存新 working。[persist_checkpoint](../src-tauri/src/browser/service/checkpointing.rs#L31) 的写失败以通知反馈。进程在中间退出或写入失败时可能丢失唯一可恢复记录。`act_session_discard` 也需检查删除失败后的内存状态。

**改前触发**　临时库中创建可区分的 working 和 pending，两者含重叠 ID 及独立页面。在启动转换、确认恢复、明确丢弃各阶段注入一次存储错误。关闭连接后用新服务重读，核对原页面及代次。另在原生 QA 测试恢复时进程异常退出。

**建议修改**

| 阶段 | 同一 SQLite 事务的内容 | 成功和失败时序 |
|---|---|---|
| 启动装载 | 校验代次，写入合并去重的 pending，删除已被该代覆盖的 working | 提交成功后发布恢复提示。失败保留旧行并允许重试，避免随后空工作集覆盖原数据 |
| 用户确认恢复 | 在独立临时结构中计算新页组和工作检查点，保存 working，并仅删除与请求 generation 匹配的 pending | 提交后替换内存状态并按 R03 只加载活动页。失败保留提示、原页和原 generation，禁止提前联网 |
| 暂不恢复或丢弃 | 延后选择保留 pending，丢弃只删指定一代 | 删除成功才更新内存。旧点击不能消耗新一代，不影响已新建页面 |

把 [merge_restored](../src-tauri/src/browser/session_restore.rs#L134) 中组装数据与 [触发原生加载](../src-tauri/src/browser/session_restore.rs#L373) 分开。事务中不打开 WebView 或等待 UI。保留原加密、敏感地址过滤、损坏记录隔离、较新 schema 不覆盖、POST 不重放及本地文件逐项授权。密钥不可用或降级写入缺失必要条目时不能提前丢弃唯一完整记录。

**AC-R09 / V-R09**　扩展 [checkpoint/tests.rs](../src-tauri/src/browser/checkpoint/tests.rs)、[tests/restore.rs](../src-tauri/src/browser/tests/restore.rs) 和 [TC-BROWSER-005](../qa-ui-auto-tests/cases/TC-BROWSER-005-native-restart-restore.testcase.yaml)。在写入、删除和提交边界注入失败、重开、重试，至少一代完整记录可读，成功后每个标签只出现一次。启动前开始记录全部旧站、图标与下载请求，确认前为零。暂不恢复后再重启仍有提示，确认只访问上次活动页，手动打开的新页不丢。异常退出和正常重启分别保留证据。

<a id="r10"></a>
### R10　读取浏览器偏好失败后重复获取互斥锁

**源码事实**　[on_app_proxy_changed L142–148](../src-tauri/src/browser/service/lifecycle.rs#L142) 在读取错误分支持有 `inner = self.lock()` 时调用 [flush L220–232](../src-tauri/src/browser/service/events.rs#L220)。后者再次调用 [同一非重入锁](../src-tauri/src/browser/service.rs#L276)。[保存应用代理](../src-tauri/src/proxy/mod.rs#L351) 的调用方此时还可能持有主库锁，卡住会影响其他数据库操作。

**改前触发**　用测试库和已初始化的浏览器服务触发代理更新。可用测试替身令偏好读取失败，或在一次性库中准备 [高于支持版本的偏好记录](../src-tauri/src/browser/preferences.rs#L94)。验证错误路径在有界时间内返回并仍能读写偏好。使用受控测试进程或可检测锁占用的替身，避免让整套测试无限挂起。不得修改真实用户库。

**建议修改**　把状态变更及事件入队限制在明确的锁作用域内，退出作用域后执行 `flush()`。将读取偏好失败、代理解析失败和 driver 应用失败统一交给 R03 的阻断路径。复核持锁期间的同步 UI 调用、回调和其他 flush 入口。将读取配置和提交状态与需要等待的原生操作分开，以版本校验保护并发结果，避免吞掉报错。

**AC-R10 / V-R10**　增加服务层故障测试，错误路径可在测试期限内返回，后续可重新取得服务锁与 DB 锁。修复测试配置后再次保存、接收一次有效更新并通过正确出口访问。针对已打开和未打开过浏览器、跟随应用和专用代理分别断言，后者不被全局设置覆盖。`TC-BROWSER-006` 增加受控故障后的恢复步骤。

<a id="qa"></a>
## 5. TASK-QA　修订失效用例并补充原生证据

在修改产品的同一变更中维护用例。按现有 ID 优先原位修改，保留原始业务断言、负例、取消和相邻流程。每项改前记录真实失败点，改后对照同一输入验证。只修选择器不能证明缺陷已修。以下文件是本轮核对出的重点。

| 用例 | 必做调整 | 不能丢失的证明 |
|---|---|---|
| [TC-FILE-OPEN-006 L85](../qa-ui-auto-tests/cases/TC-FILE-OPEN-006-workspace-settings-temp.testcase.yaml#L85) | 从 [file-open-local-html-settings](../src/components/settings/FileOpenSettings.tsx#L197) 前往「设置 → 浏览器 → 本地 HTML」，使用 [browser-local-html-network、browser-local-html-scripts、browser-local-html-proxy-mode](../src/components/settings/browser/LocalHtmlSection.tsx#L160)。旧 localStorage 键仅作升级输入 | 保存并重开设置后读回用户实际选择，确认旧值只迁移一次，工作区、Markdown 代理和临时文件行为不变 |
| [TC-FILE-OPEN-009 L85](../qa-ui-auto-tests/cases/TC-FILE-OPEN-009-html-native-proxy-security.testcase.yaml#L85) | 旧内联 `html-preview-custom-proxy-panel` 改为 `browser-local-html-custom`、`browser-local-proxy-modal` 和 `browser-local-proxy-save`。参照 [本地代理对话框用例](../qa-ui-auto-tests/cases/TC-UIC-DLG-browser-local-proxy.testcase.yaml)。逐段检查旧文件标签关闭路径 | 使用 `html_network_test` 验证真实代理、阻止直连、脚本隔离、越界拒绝、关页断连和无崩溃。保留原 IPC 隔离和链接检查 |
| [TC-FILE-OPEN-023 L50](../qa-ui-auto-tests/cases/TC-FILE-OPEN-023-native-export-open-tao.testcase.yaml#L50) | Markdown 导出后核对 `[data-testid="browser-tab"][data-active="true"]`、`[data-testid="browser-content"][data-tab-kind="local"]` 和 `[data-testid="html-preview"][data-loaded="true"]`。关闭新标签后切回 Explorer 核对原 Markdown | 核对实际导出文件、预览正文和原文档，保留后续 Word 导出与打开 |
| [TC-BROWSER-007 L34](../qa-ui-auto-tests/cases/TC-BROWSER-007-downloads-and-save.testcase.yaml#L34) | browser 模式可使用模拟链接和输入框。native 分开执行，使用受控网页可定位的真实 OS 输入与原生保存对话框。补齐 [观测器](../.agents/skills/qa-ui-auto/scripts/qa_ui_auto/steps/browser_obs.py) 所缺能力，不能依赖壳 DOM 查找独立原生 WebView 内的链接 | 关联来源请求、用户保存或取消、任务、真实成品长度和 SHA-256。依 R08 增加身份、取消、暂停和重启续传 |
| [TC-BROWSER-010](../qa-ui-auto-tests/cases/TC-BROWSER-010-library-data-and-clear.testcase.yaml) | 增加 R04 的跨进程登录、清站点、保留边界、清理失败重试与恢复备份到空 profile | 后端实际收到的测试身份状态及备份内容，不能仅检查「30 天」文案 |
| [TC-BROWSER-012](../qa-ui-auto-tests/cases/TC-BROWSER-012-signed-mail-link-compat.testcase.yaml) | 用受信签名 Mail 和受控邮件站点验证新旧组合。PR 排除签名能力时另行可信调度 | 新宿主与适配版 Mail 遵从默认设置及右键改选。旧签名包保留原外部行为，邮件加载不触发链接 |

**补充要求**

- 核对 `TC-FILE-OPEN-005/010/038/039/049` 的本地尺寸、网络授权、Markdown 图片、draw.io 及临时附件，`TC-WS-002` 的精确左栏顺序，`TC-EXPLORER-012` 的单轨布局和 `TC-MAC-001/002/003` 的菜单与装饰。同步验证现有四个 `TC-UIC-DLG-browser-*` 对话框。保留终端 Control 信号、文档编辑、系统外部授权、其他模块下载及移动远控隔离。
- [UI-STANDARD](../docs-feature/ui-standard/UI-STANDARD.md) 与 [ENFORCEMENT](../docs-feature/ui-standard/ENFORCEMENT.md) 适用于修改的壳控件。R02/R05 对应 UI-TAB-03/05、UI-DLG-04/10、UI-DST-02、UI-WIN-02。R06/R07 对应 UI-MNU-08/10、UI-FOC-02、UI-KEY-05/07、UI-INP-06。R03/R08 对应 UI-FBK-03/04、UI-PAT-09、UI-OTH-03。每个用例将规则映射至可观察步骤，记录首焦点、Esc 后原对象、真实单次按键和结果。沿用 §9 适用的 EXC-NATIVE 与 EXC-REMOTE，未引入新例外。
- 更改控件后更新 [F-BROWSER-1](../qa-ui-auto-tests/feature-list.md#L21348)、[policy](../qa-ui-auto-tests/ci/policy.yaml)、[dependencies](../qa-ui-auto-tests/ci/dependencies.yaml)、[私有对话框注册](../qa-ui-auto-tests/fixtures/ui-contract-registry.yaml) 与 testid 目录。缺失的 runner 操作、夹具及条件分支由对应任务补齐。新增用例须分配未占用的精确 ID，并标注 `covers / fixtures / modes`，同步 Core-only 回归选择。不得以跳过、放宽断言或伪造事件替代原生执行。


<a id="handoff"></a>
## 6. 执行、回退与交付

### 6.1 开发阶段

每项先证明改前失败或记录无法复现的原因，再补对应修复。若证据否定某条推断，记录真实路径并按同一验收目标修复，不为满足原推断改写测试。用例中的 `browser` 模式使用模拟引擎，不能证明 GTK、WebView2、WKWebView、OS 输入、原生保存、真实网络或磁盘结果。

从仓库根目录使用 Node 22、pnpm 10、Rust 1.94+。评审时定向 Vitest 实际选中 17 个文件和 227 项测试。下列命令已去掉没有独立测试文件的筛选项。文档编写时将 R07 片段临时插入现有测试文件的副本，用 `-t "keeps the new mount"` 单独运行，1 项按预期失败，其他 12 项被过滤。正式回归请把测试加入源文件并执行完整相关套件。

```bash
pnpm exec vitest run src/lib/browser src/components/browser src/stores/browserStore.test.ts
pnpm exec vitest run src/lib/openFile src/components/sidebar/__tests__/PrimaryNavigationRail.test.tsx
(
  cd src-tauri || exit 1
  cargo test --lib browser::
  cargo fmt -- --check
)
pnpm test:tools
pnpm check:refactor
pnpm build
```

- 改动 Mail renderer 时另执行 `pnpm exec vite build --config src-tauri/plugins/mail/vite.config.ts`，同步签名输入和兼容范围。Rust 格式检查如有旧差异，保存基线与当前结果逐文件对照，修正本次引入的差异，不要顺带重排全库。
- 更改控件后在提交前生成目录。以下开发契约检查用已提交的候选和实际 PR 基线，未提交及未跟踪文件另查。示例包含浏览器和直接失效的文件用例，实际选择须并入 §5 的受影响相邻用例及新注册项。

```bash
export PYTHONPATH=.agents/skills/qa-ui-auto/scripts
python -m qa_ui_auto.gen_testid_catalog
git status --short
git diff --check
```

```bash
export PYTHONPATH=.agents/skills/qa-ui-auto/scripts
python .agents/skills/qa-ui-auto/scripts/qa_ui_auto/dev_contract.py --base origin/main --head HEAD
python -m qa_ui_auto.gen_testid_catalog --check
python -m qa_ui_auto.audit --gate
python -m qa_ui_auto.ci plan --scope selected --case-ids TC-BROWSER-001,TC-BROWSER-002,TC-BROWSER-003,TC-BROWSER-004,TC-BROWSER-005,TC-BROWSER-006,TC-BROWSER-007,TC-BROWSER-008,TC-BROWSER-009,TC-BROWSER-010,TC-BROWSER-011,TC-BROWSER-012,TC-FILE-OPEN-006,TC-FILE-OPEN-009,TC-FILE-OPEN-023 --native-release
```

### 6.2 托管验证与交付证据

真实交互、跨进程、安装升级、签名和原生网络按 [CI 说明](../qa-ui-auto-tests/ci/README.md) 经 [Platforms 工作流](../.github/workflows/qa-ui-auto-platforms.yml) 运行。选中修复后的准确 SHA，使用 `scope=selected`、精确 `case_ids`、`modes=browser,native`、`native_release=true`。使用 `com.taomni.app.qa` 和一次性数据，每个环境内 native 串行。使用受控服务、独立代理、测试凭据和临时下载目录。清理仅限本轮 QA 资源。

| 环境 | 验证重点与必要证据 |
|---|---|
| Linux x64 · WebKitGTK | 首先验证 R04 的真实 Cookie、R05 混合页移窗、R06 页面访问及 R08 下载。另在 X11、Wayland 记录焦点与输入，核对锁定、代理失败和重启后的网络记录 |
| Windows x64 · WebView2 | 核对独立 Environment 与资料目录、子窗口重挂与 DPI、系统按钮和 IME、原生下载选择器、链接与 junction 回归。记录运行时版本 |
| macOS arm64 / x64 · WKWebView | 按 [macOS 矩阵](../.agents/skills/qa-ui-auto/references/macos-ui-compatibility.md) 验证 AppKit、红绿灯、Command 快捷键、辅助点按及焦点。记录系统版本、持久 store 与代理限制，复测本地 HTML 回环服务 |

- 实际执行完整 `ui-contract` 和 [crash-regression](../qa-ui-auto-tests/ci/crash-regressions.md)。若精确选择排除了默认套件，另行运行。签名 Mail 等 `signed-*` 案例及其依赖者由可信调度补齐。涉及模块发版时遵循同一 SHA 的 Core-only 与 full 配置要求。核对 [原设计 V-12](../docs-feature/desktop-browser/verification.md) 的同目标、同打包参数安装包净增量，保留前后 bytes、SHA-256 和工具链，不把 1–5 MiB 估算当实测。
- 逐分片核对 `selection.json`、`ci-summary.json`、`summary.json` 和 `runner_receipt.json` 中的实际 SHA、用例摘要、二进制指纹、runner、平台与模式。为每个 R 编号回填改前结果、修复提交、测试 ID、执行时间、改后观察、证据路径和缺口。分别标明通过、失败、跳过、未执行及环境受阻。保留原失败，修复后采用最新匹配结果。目录审计、规划或其他平台结果均不能替代真实执行。
- **回退边界**　优先逐问题回退代码及匹配的协议变更。保留上一代可恢复记录、未保存文档、用户成品及安全分片。新版本已写出的私有存储和较新 schema 不得由旧版清空或覆盖。原生能力不可用时保留本地 HTML 和显式系统打开入口，禁止自动直连、擅自加载旧站点或恢复旧 HTML 双实现。

### 6.3 开发 agent 的交付格式

每个问题用一行记录，直接附到修复 PR 或交付报告中。以下是 R07 当前的已知状态，修复后应替换为实测结果，其他问题按相同字段填写。

| 问题与断言 | 改前证据 | 修复提交与改动 | 改后结果与证据 | 剩余缺口 |
|---|---|---|---|---|
| R07 · AC-R07 · V-R07 | `6e76aaf5f`，§4 的 Vitest 实际返回旧租约，最终为 `null / idle` | 待修复 | 待执行完整 Store 回归、TC-BROWSER-001/011 | 新旧订阅隔离、实际桌面快速切换 |

当前即可从 R07 的失败测试、R10 的错误路径和 R01 的平台验证开始。关闭每项前，应同时证明原缺陷消失及相关正常行为仍有效。P0 未解决或必需的回归缺少证据时，保留暂缓合并结论。

