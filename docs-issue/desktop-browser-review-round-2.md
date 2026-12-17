# 内置桌面浏览器第二轮评审与修复交接

**建议暂缓合并，重新打开 R01、R02、R03、R05、R08、R09 及 QA。** 目前最紧急的是取消操作仍然丢失 HTML 草稿。两条临时回归均已复现。另有原生关闭、代理切换和请求重放风险。修复任务按可能丢失用户数据或改变请求语义列为 P0，其余列为 P1。

评审范围为 `feat/desktop-browser-design` 上的 `6e76aaf5f..54903d04179297c78401e52f3db81d73b346e186`，共 183 个文件。评审时工作区干净，GitHub 分支也指向该提交。下文行号对应这个版本。沿用[主设计](../docs-feature/desktop-browser-design.md)、[本地 HTML 迁移](../docs-feature/desktop-browser/html-migration.md)、[验收计划](../docs-feature/desktop-browser/verification.md)和[首轮 R01–R10](desktop-browser-review-design.md)的产品决策。

| 编号 | 优先级 | 首轮对应 | 需要交付的结果 | 当前证据 |
|---|---|---|---|---|
| [S01](#s01) | P0 | R02、R05 | 取消批量关闭或移窗后，前面选放弃的草稿仍可编辑 | 两条新增临时单测失败 |
| [S02](#s02) | P0 | R01、R02 | 离开探测获得明确答复前不能销毁网页 | 上游引擎及本仓源码 |
| [S03](#s03) | P0 | R02、R05 | 退出覆盖所有窗口，预检超时不视为同意 | 退出、超时及并回调用链 |
| [S04](#s04) | P0 | R03、R02 | 切代理和锁定时阻断旧网络，保护未保存表单与待加载页 | 三条生命周期路径及驱动 |
| [S05](#s05) | P0 | R01、R08 | Windows 和 macOS 仅对已确认可重放的公开 GET 发第二次请求 | 适配器与 Core 调用链 |
| [S06](#s06) | P1 | R09 | 遇到更高版本检查点时保留可读的待恢复记录 | 现有 Rust 测试明确断言删除 |
| [S07](#s07) | P1 | R05、R06 | 主窗并回后不多出占位页，保留用户主动建立的空白页 | 009 原生失败快照和请求日志 |
| [S08](#s08) | P1 | R08、QA | 按任务显示重下提示，并让 013 真正覆盖续传时校验器改变 | 013 原生失败快照、请求序列、夹具及产品代码 |

建议先把 S01 的失败测试留在仓库。S01–S03 共享关闭协议，S04 复用已经验证的离开保护。S05、S06、S07、S08 的夹具修复可分开推进。每项都应保留改前证据，在同一修复中补齐对应测试和用例。以下静态发现均列出验证步骤，尚无相应真机实测的地方不计为已复现。

<a id="s01"></a>
## S01　取消批量操作后，前面选放弃的 HTML 已丢失编辑

**复现结果**　两份未保存的 HTML，A 选择放弃，B 选择取消。`closeAll` 和 `prepareBrowserTransfer` 均返回 `cancelled`，均未调用 `close.commit`。A 从 `<h1>draft</h1>`、`dirty=true`、版本 3 变为 `<h1>saved</h1>`、`dirty=false`、版本 4。已在现有 Vitest 替身下独立复现。真实磁盘草稿清理为源码确认。

**定位**　[关闭协调器 L350–377](../src/lib/browser/closeCoordinator.ts#L350) 和[移窗协调器 L227–254](../src/lib/browser/transferCoordinator.ts#L227) 都在逐项询问期间执行 `discard`。[DocumentStore L465–472](../src/stores/documentStore.ts#L465) 还会刷新草稿和清理磁盘备份。后续取消、提交冲突、目标窗口创建失败都无法撤销它。[已有测试 L469](../src/lib/browser/closeCoordinator.test.ts#L469) 覆盖了先保存再取消。

**改前失败测试**　在 [closeCoordinator.test.ts](../src/lib/browser/closeCoordinator.test.ts) 的测试环境中执行下段。评审时用临时副本运行，已清理。原文件已有 785 行，落地时应抽取共用测试辅助代码，单列回归文件。

```ts
it.each(["closeAll", "transfer"] as const)("review keeps draft after discard then cancel in %s", async (mode) => {
  readyTabs([localTab("a", 0, "/docs/a.html"), localTab("b", 1, "/docs/b.html")]);
  seedDoc("/docs/a.html", { revision: 3 });
  seedDoc("/docs/b.html", { revision: 4 });
  const before = useDocumentStore.getState().documents["/docs/a.html"];
  const run = mode === "closeAll" ? requestBrowserClose("closeAll") : prepareBrowserTransfer(["a", "b"], "detached");
  await waitForPrompt(0);
  submitBrowserCloseDecision("discard");
  await waitForPrompt(1);
  submitBrowserCloseDecision("cancel");
  await expect(run).resolves.toMatchObject({ reason: "cancelled" });
  expect(actionsOfType("close.commit")).toHaveLength(0);
  expect(useDocumentStore.getState().documents["/docs/a.html"]).toEqual(before);
});
```

**修复与验收**

1. 把放弃意图绑定到规范路径、版本、所有者和操作 ID。准备期间保留原文、编码、BOM、换行和草稿。保留显式保存与冲突流程。收集全部决定后复核文档版本，过期时撤销操作并重新询问。
2. 仅在关闭或移窗最终成功，且相同版本的文档允许释放时执行放弃。移窗需以实际移交成功为准。若提交事件会先卸载组件，先为本批文档保留引用，再按结果释放。避免把旧快照覆盖回已有新编辑的文档。
3. 覆盖第二项取消、网页拒绝离开、保存失败、提交失败、移窗回滚和应用退出后续弹窗取消。检查所有未放弃的原文、草稿、版本及临时附件。成功路径按规范路径只处理一次，其他持有者仍可用。扩展 TC-BROWSER-004/008/011。

<a id="s02"></a>
## S02　原生离开探测过早返回，单页缺少保守处理

**Linux**　[leave_probe.rs L37–48](../src-tauri/src/browser/platform/linux/leave_probe.rs#L37) 仅在 `probing` 为真时拦截确认。[L101–119](../src-tauri/src/browser/platform/linux/leave_probe.rs#L101) 调用 `try_close()` 后立即清除该标志并同步读结果，缺少探测对象也直接跳过。已核对 WebKitGTK 2.52.6 的 [GLib 入口](https://github.com/WebKit/WebKit/blob/webkitgtk-2.52.6/Source/WebKit/UIProcess/API/glib/WebKitWebView.cpp#L3452-L3457) 和 [WebPageProxy::tryClose](https://github.com/WebKit/WebKit/blob/webkitgtk-2.52.6/Source/WebKit/UIProcess/WebPageProxy.cpp#L1956-L1983)。需要询问页面时走 `sendWithAsyncReply`。因此延迟回来的确认无法进入探测分支，Core 可能拿到“支持，列表为空”并通过[提交检查](../src-tauri/src/browser/close_coordinator.rs#L255)。

**Windows 与 macOS**　[WebView2](../src-tauri/src/browser/platform/windows/mod.rs#L448) 和 [WKWebView](../src-tauri/src/browser/platform/macos/mod.rs#L395) 均返回探测不可用。[前端 L268–274](../src/lib/browser/closeCoordinator.ts#L268) 把通用确认限定为批量或窗口关闭，单个已加载网页通过关闭按钮、中键或快捷键关闭时没有这层保护。Core 对不支持且没有已知保护项的情况也放行。

**修复与验收**

- 明确区分允许离开、需确认、无法判断。按操作 ID、标签、导航代次和视图实例接收异步结果。GTK 主线程保持可处理信号，不持 Core 锁跨线程等待。延迟结果、探测丢失、视图更换及超时不能作为放行依据。
- 若引擎无法保证探测无损，先降级为显式影响确认，覆盖已加载网页的破坏性单关、批量、退出及重建。将确认结果绑定本次操作，提交时复核。空白页、未加载页和无损移动不应产生多余提示。
- 用延迟回调替身测准备及提交，包含确认后导航、探测失效和超时。托管原生用例要求真实用户输入触发受保护表单，取消后检查内容、焦点、页数和请求次数，确认后只关闭一次。现有 [014](../qa-ui-auto-tests/cases/TC-BROWSER-014-leave-and-reload-confirmation-dialogs.testcase.yaml#L11) 只执行 browser 模式。

<a id="s03"></a>
## S03　退出只检查当前挂载的主窗，独立窗预检超时会自动并回

**退出路径**　[useApplicationExit L55](../src/layouts/main/useApplicationExit.ts#L55) 调用[主窗守卫 L743–749](../src/lib/browser/closeCoordinator.ts#L743)。主窗切走后 [releaseBrowser L488–508](../src/stores/browserStore.ts#L488) 清空快照，守卫直接返回成功。主窗仍挂载时，[Core 只冻结该组](../src-tauri/src/browser/close_coordinator.rs#L80)，[主窗提交只返回 confirmed](../src-tauri/src/browser/close_coordinator.rs#L293)。[退出清理](../src-tauri/src/browser/service/lifecycle.rs#L392) 暂停下载并写检查点，未向其他窗口征求离开或源码决定。独立窗内的未保存编辑和受保护表单可能在应用退出时消失。

**独立窗系统关闭**　[等待时限](../src-tauri/src/browser/close_guard.rs#L31) 为 1500 ms。若窗口仍有租约但尚未发出 `close.prepare`，[超时处理](../src-tauri/src/browser/session_window.rs#L106) 直接传入空上下文并回。[transfer_merge.rs L559–568](../src-tauri/src/browser/transfer_merge.rs#L559) 为此构造空文档列表并设置 `confirmed_reload=true`。渲染进程忙碌或 IPC 延迟时，没有用户确认也可能开始破坏性移交。

**修复与验收**

1. 退出时由 Core 枚举主窗、所有独立窗及隐藏组。原窗口负责收集本地编辑决定，原生页面由 Core 核实。所有窗口同意后再退出。任何窗口取消、失联、版本变化或后续退出步骤取消，都要释放守卫并保留未提交的编辑。
2. 仅对确定为空或已证明无需编辑决策且可无损移交的窗口允许自动并回。其他超时保留原窗并允许重试。保留系统强制销毁后的恢复路径，区分超时和用户确认。
3. 在 [close_window.rs](../src-tauri/src/browser/tests/close_window.rs#L143) 补齐有编辑和无编辑两组超时测试。TC-BROWSER-004/011 加入主窗切 Explorer 后退出、仅独立窗有编辑、两窗一方取消、延迟超过 1500 ms、第二次关闭成功。记录每个标签归属及磁盘内容。

<a id="s04"></a>
## S04　网络策略切换会静默销毁网页，回滚配置也无法还原表单

**触发**　在已填写表单的 A 页和恢复后尚未选中的 B 页共存时，切换浏览器专属代理。再分别模拟新路由应用失败、偏好落盘失败、跟随应用代理变更和 Vault 锁定。

**定位**

- [service_prefs.rs L229–265](../src-tauri/src/browser/service_prefs.rs#L229) 在驱动接受新路由和偏好保存之前关闭旧出口并销毁视图。失败时恢复旧路由，无法恢复页面内容。[锁定](../src-tauri/src/browser/service/lifecycle.rs#L30)及[全局代理变更](../src-tauri/src/browser/service/lifecycle.rs#L253) 也使用这一路径。
- [gate.rs L491–518](../src-tauri/src/browser/service/gate.rs#L491) 把带待访问地址的 Deferred 页也改为 Failed。[L160–191](../src-tauri/src/browser/service/gate.rs#L160) 调用网络阻断和视图销毁。[Linux 驱动](../src-tauri/src/browser/platform/linux/state.rs#L508) 终止网页进程，[Windows 驱动](../src-tauri/src/browser/platform/windows/ops.rs#L443) 关闭控制器。两者都会绕过 S02。原生阻断失败在此仅记日志，后续仍可继续应用新路由。
- 重试目标来自原待访问地址或已提交地址，未判断方法。[BrowserSurface L97–106](../src/components/browser/BrowserSurface.tsx#L97) 会对失败页的 `pendingUrl` 发起全新导航。需要覆盖 POST 和未知方法，避免给用户提供改变原请求语义的重试。

**修复与验收**

1. 对用户主动修改的专属代理，先验证、识别需要重建的实际视图，在改变路由前完成保护和确认。取消继续使用原配置，页面和下载不变。区分阻断网络与销毁视图，路由回滚时给出准确状态。
2. Vault 锁定或全局策略生效时必须立即停止旧出口，遮挡页面，撤销适用的授权并暂停传输。不得为等待用户选择而延长旧连接。优先冻结并保留隔离中的视图。平台无法做到时明确说明限制，为可预见的破坏性操作提前确认，保持锁定和网络阻断优先。阻断失败需确认旧视图和隧道已终止，否则保持失败状态并提示。
3. 待加载页保持 Deferred 与原有按需加载语义。仅可安全重放的 GET 提供重试，其余提示回原站处理。TC-BROWSER-005/006/008 配合驱动故障注入，核对 A 的内容和滚动、B 选中前请求数为零、旧出口无新增流量、旧连接停止、下载和本地授权状态，以及解锁后不自动重访。

<a id="s05"></a>
## S05　Windows 与 macOS 下载绕过身份分类，Windows 还推断新窗为 GET

**定位**　[Windows 下载处理 L497–536](../src-tauri/src/browser/platform/windows/handlers.rs#L497) 取消原操作后只取 URI、文件名及长度，固定发送 `method="GET"` 和 `ManagedGet`，缺最终地址、响应类型及校验器。[新窗分类 L95–112](../src-tauri/src/browser/platform/windows/admission.rs#L95) 也把用户手势视作 GET 链接，无法据此排除跨窗表单。后续 [Core 方法检查](../src-tauri/src/browser/session_driver.rs#L401) 已无法还原原请求。

[macOS 下载处理 L533–570](../src-tauri/src/browser/platform/macos/delegates.rs#L533) 能传递已知方法，但仍统一使用 `ManagedGet`，缺失方法时[默认为 GET](../src-tauri/src/browser/platform/macos/delegates.rs#L58)。两个平台都没有经过 [Linux 使用的分类逻辑](../src-tauri/src/browser/download/classify.rs#L260)。[Core](../src-tauri/src/browser/download/session_events.rs#L36) 可拒绝已知非 GET，但 [offers.rs L140–175](../src-tauri/src/browser/download/offers.rs#L140) 允许缺少最终地址的 GET 进入重放。身份下载可能收到匿名响应，即使返回了相同长度的不同文件也不能仅凭长度确认。

**修复与验收**

1. 跨平台统一传递已知方法或未知状态、最终地址、响应特征、站点身份是否存在和一次性来源等必要事实，Core 复核。手势只证明用户动作。缺少方法、身份或重定向证据时禁止猜测为公开 GET。
2. 身份、一次性及 POST 只允许使用原生单次响应。暂不支持时明确拒绝并保留回到原站的动作，不能创建匿名替代任务。保留已证实的公开 GET 和安全另存流程。不得向渲染端或日志暴露凭据。
3. 在 Windows x64、macOS arm64/x64 运行 TC-BROWSER-007/013 和跨窗表单测试。核对受控站点实际方法、请求次数、身份是否有效及成品摘要。加入同长度匿名文件、无 Content-Length、跳转登录页和已有同名成品。不可重放来源的第二次请求为零，旧文件始终完整。

<a id="s06"></a>
## S06　新版本 working 与旧版 pending 并存时，恢复会删除唯一可读记录

**证据**　[启动处理](../src-tauri/src/browser/checkpoint/io.rs#L98) 保留新版 working，并允许已有可读 pending 进入提示。[commit_restore L389–435](../src-tauri/src/browser/checkpoint/txn.rs#L389) 在 working 的 schema 过高时跳过写入，仍删除匹配的 pending，返回 `Committed { working_saved: false }`。[会话层 L132–160](../src-tauri/src/browser/session_restore.rs#L132) 替换内存、清空提示并继续加载。后续[常规保存](../src-tauri/src/browser/checkpoint/txn.rs#L603) 仍保留新版记录。此时退出或崩溃，本版本可能再也读不到原待恢复页。

[已有测试 L467–495](../src-tauri/src/browser/checkpoint/tests/txn.rs#L467) 构造 schema 9 和 generation 4，明确要求 working 未保存且 pending 已删除。该断言与首轮 AC-R09 的持久化要求冲突。

**修复与验收**　无法安全写入 working 时返回可识别的版本冲突，事务保留两行及全部密文，保留内存提示和现有页面，不派发加载。只在新工作集已可靠写入或用户明确丢弃对应代时才消耗 pending。修改上述测试，增加服务层断言，重开临时库核对 generation、载荷和请求数。恢复正常写入后重试，只加载活动页一次。继续保留故障注入、旧点击和密钥失效测试。

<a id="s07"></a>
## S07　009 并回主窗多出一张 New tab

**已有原生证据**　[009 的 R4](../qa-ui-auto-tests/cases/TC-BROWSER-009-web-link-preference.testcase.yaml#L137) 第 114 步预期 5 页，实际 6 页。最后一次失败 HTML 中顺序是 `New tab → Page error → Page error → Page B → browser-link.html → Page error`，末页活动。独立窗接收 Markdown 链接后已是 3 页。受控 `/b` 计数从 0 到 1，静默期和回主窗后的检查仍为 1。此次多页现象没有证据表明是重复请求。

**定位与修复**　[session_ops.rs L230–246](../src-tauri/src/browser/session_ops.rs#L230) 已对迁移目标做了空组保护，但普通挂载和 [Home 请求](../src-tauri/src/browser/session_open.rs#L278) 都可建立空白页。[并回 L305–312](../src-tauri/src/browser/transfer_merge.rs#L305) 直接追加全部移入页。最终快照不足以断定是哪次调用建立空白页。

1. 在整组移出、主窗卸载和重新挂载、并回提交前后记录组 ID、标签 ID、创建原因和迁移 ID。对主窗已挂载与未挂载两种顺序复现，确定首次出现额外页的位置。
2. 仅在来源明确且未被用户使用时消费自动占位，或在主窗接收移交时避免创建它。不能按标题、空 URL 或 Blank 状态删除用户主动新建、已输入地址、已固定或随组迁入的空白页。失败回滚保留原页集。
3. TC-BROWSER-004/009 分段检查移出 2 页、接收链接 3 页、并回仍 3 页、打开本地 HTML 后 4 页、内置链接后 5 页。记录 ID、顺序、活动页、请求次数。补已有主窗内容、手动空白页和系统关闭并回的对照。

<a id="s08"></a>
## S08　013 点击了其他任务的重试，重下标记也被清除

**原生证据纠正了初步归因。** 第 44 步等不到 `browser-download-restarted`。失败页面中三个文件都已完成。对照站点的 `browser-site.jsonl`，本次点击重试的是 `changed.bin`。没有观察到 `slow-changed.bin` 在续传时切换校验器。

| 源站请求序号 | 对应任务 | 观察 |
|---|---|---|
| 2、3 | changed.bin | 两次访问 `/download/changing`，进入 restartRequired。用例关闭面板时仍保留该任务 |
| 5、6、7 | slow.bin | 普通慢下载已使用三次 `/download/slow` 计数，最后一次返回 206 |
| 9、10、11 | slow-changed.bin | 从第一个请求起即为 v2。第 11 次带 `Range: bytes=2344-` 和 v2 的 If-Range，返回 206。用例在点击重试前已经校验完该文件 |
| 12 | changed.bin | 重试后访问的是 `/download/changing`，返回 200。随后等待全局重下提示失败 |

**S08a 修夹具与用例**　[夹具 L759–767](../.agents/skills/qa-ui-auto/scripts/qa_ui_auto/fixtures/browser_http.py#L759) 对普通模式和 changed 模式共用路径计数，导致后者首次访问时计数已为 4。[013 L112–140](../qa-ui-auto-tests/cases/TC-BROWSER-013-native-authenticated-and-engine-downloads.testcase.yaml#L112) 先等 slow-changed 成品，再点击任一 restartRequired 行。两次场景使用独立计数和任务标识。普通续传验证 206 且无重下提示。changed 慢下载应从 v1 开始，续传才改 v2，断言旧 If-Range、完整 200、该行提示和 v2 摘要。另对 changed.bin 单独执行明确重试，先检查旧成品，后检查正确行和最终摘要。保持单独运行和连续运行的结果一致。

**S08b 修产品**　[重试分支](../src-tauri/src/browser/download/mod.rs#L440) 选择 ResetAll，[L497–514](../src-tauri/src/browser/download/mod.rs#L497) 将 `restarted` 设为 false 并清零字节。[无偏移的 200](../src-tauri/src/browser/download/plan.rs#L237) 也返回 false，[传输更新](../src-tauri/src/browser/download/transfer.rs#L394) 只在 true 时设置标志，[面板](../src/components/browser/BrowserDownloadsPanel.tsx#L144) 因此没有显示依据。

显式从头重试和 Range 被忽略后从头重下都应保留本次重下事实，直到完成且可在重开面板后查看。增加两种重下的任务快照和面板回归。首次下载、正常 206 和仅重试本地发布不应误报。保留原文件校验、取消、旧成品保护。第 44 步后的身份、POST、一次性来源等路径需在修复后完整执行。

## 已有改进与验证范围

| 首轮任务 | 建议保留的实现 | 仍需取得的证据 |
|---|---|---|
| R04 | [Linux CookieManager](../src-tauri/src/browser/platform/linux/state.rs#L457) 已接持久存储，并在活跃数据管理器上发起清理 | 三端跨进程登录、会话 Cookie 边界、清理失败重试及备份隔离 |
| R06 | [Core 加载调度](../src-tauri/src/browser/session_load.rs#L256) 与已挂载窗口的请求去重，009 的受控请求计数支持这一路径 | 单独验证原生正文、窗口切换、过期和签名 Mail 分派。S07 仍阻塞 009 全案 |
| R07 | [挂载和释放](../src/stores/browserStore.ts#L488) 先解除旧租约，首轮[原始失败用例](../src/stores/browserStore.test.ts#L367)及新增竞态测试本轮通过 | 真机连续切换下的订阅与焦点 |
| R10 | [偏好读取失败](../src-tauri/src/browser/service/lifecycle.rs#L177) 在离开状态锁作用域后执行阻断和刷新，原重复获取锁路径已移除 | 保留限时回归，结合 S04 复测故障后恢复 |

**本轮独立执行**　Linux 上用 Node 22 跑前端定向套件，22 个文件，294 项通过。Rust 浏览器单测 400 项通过。另行运行 S01 的两条临时单测均失败，未计入已有套件。开发契约、目录检查、覆盖率门禁及选例规划通过，F-BROWSER-1 为 126/131。对原提交范围执行 `git diff --check 6e76aaf5f HEAD` 另报 `browser_http.py:1065` 与首轮文档第 304 行末尾空行，属低优先级格式问题。

```bash
pnpm exec vitest run src/stores/browserStore.test.ts src/lib/browser src/components/browser src/stubs/commands/browser.test.ts
(cd src-tauri && cargo test --offline --lib browser:: --quiet)
export PYTHONPATH=.agents/skills/qa-ui-auto/scripts
python3 -m qa_ui_auto.dev_contract --base origin/main --head HEAD
python3 -m qa_ui_auto.gen_testid_catalog --check
python3 -m qa_ui_auto.audit --gate
python3 -m qa_ui_auto.ci plan --scope selected --case-ids "$(printf 'TC-BROWSER-%03d,' {1..14})TC-FILE-OPEN-006,TC-FILE-OPEN-009,TC-FILE-OPEN-023" --native-release
```

**已有证据**　开发报告的 browser 13/13 和 Linux native 多批次汇总 14/16 仅作参考。评审核对了补跑日志 `/tmp/browser-review/rerun-native-final4.log` 及 `/tmp/qa-browser-run/reports/native/run-20261216-223345-660854622/` 下的 009、013 失败 HTML、站点记录和摘要。该临时目录会轮转，关键观察已写入 S07 和 S08。013 只声明 native，014 只声明 browser。构建、全量前端测试、Windows 交叉检查及 macOS 独立类型探针本轮未重跑。

**合并前**　用 `gh` 查询本次提交时 GitHub Actions 运行数为 0。本轮没有启动 UI 或原生工作流。按[仓库验证规范](../AGENTS.md)和[工作流说明](../qa-ui-auto-tests/ci/README.md)，在修复后的同一 SHA 上运行相关 browser、native release、ui-contract 和完整 crash-regression，补 Windows x64、macOS 双架构与 Linux 的原生结果。TC-BROWSER-012 需可信签名 Mail 调度。补齐真实 beforeunload、锁定及系统代理、异常退出恢复、安装包增量和原设计要求的输入与窗口检查。按每个编号记录修复提交、失败复现、改后断言、平台、源 SHA、二进制指纹、用例摘要及分片回执。单独列明未执行、跳过与失败项。
