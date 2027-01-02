# Tao Browser 从 V2 延续至 V3 的浏览器能力限制审查

2027-01-02 · 分支 `feat/browser-v3` · [V2 基线 09d56900f](https://github.com/engcapa/taomni/tree/09d56900f/src-tauri/plugins/tao-browser) · [审查版本 5bdcde116](https://github.com/engcapa/taomni/tree/5bdcde116/src-tauri/plugins/tao-browser) · [兼容设计](../tao-browser-chrome-compat-design.md) · [资格矩阵](chrome-compat-qualification.md)

> 以下审查固定在 `5bdcde116`，供追溯原有限制。后续开发范围、普通网页的默认能力、分平台约束与回归要求见 [V3 已确认决策](../tao-browser-chrome-compat-design.md#2027-01-02-补充决策--普通浏览范围)。实施状态与实际测试结果分别记录。

## 结论与范围

**影响面最大的是全平台传输限制、Windows 图形准入和单页错误向整组会话传播。** 此外，选文件、站点认证、网页确认框等常用操作仍被宿主直接拒绝。普通网页放开公网和本地 HTTP(S) 访问已经生效到请求策略层，仍有多道相互独立的检查决定能否启动、连接、绘制和交互。

按 V2 的 Windows x64 安装版追踪到当前 Windows、Linux、macOS 的 x64 和 ARM64 构建分支。V2 已有代码与 V3 新增适配分开归因。表中“确定”表示代码明确选择该行为，“风险”表示可达的故障路径或缺少接线，仍需实际触发。历史回执单列，不推定用户安装的包或当前提交已经复现。P0 表示优先处理的发布或可用性问题，P1 表示常用流程受影响，P2 表示应测量后再取舍。优先级是本次审查建议。

| 用户看到的现象 | 可确认的限制 | 首先要区分的情况 |
|---|---|---|
| 选了直连，实时通信或 HTTP/3 仍不可用 | 三端发行配置都强制认证转发，并改写 Chromium 参数和渲染器接口 | 用户选择的上游、CEF 实际路径、站点协商结果是三项证据 |
| Windows 在网页出现前便失败 | Tao Browser 禁 WARP 并拒绝加载相关 DLL 的 GPU 进程 | 模块加载、实际渲染适配器、页面首帧应分别证明 |
| 开几个页面后无法继续、关掉再开仍被挡 | 一个页面操作失败可能停止同引擎所有页。资料根退场会影响其他身份的准入 | 先区分模块装载、引擎启动、资料退场和隔离。不能凭提示语定因 |
| 超链接、新窗口或附件没反应 | 普通链接已有修复。新窗口被改为独立 GET，鼠标状态有损，文件对话框全部取消 | 分别测同页、手势开页、延迟赋址、表单 POST 和原生文件框 |
| 允许相机后仍不能开会 | 本地采集授权、设备启动、WebRTC 传输及单轨撤销各自有条件 | 成功录制不证明对端能收到数据，真实设备缺失不能解释受控用例失败 |

### 先分清版本和入口

1. [V2 模块 0.1.0](https://github.com/engcapa/taomni/blob/09d56900f/src-tauri/plugins/tao-browser/module.json#L6)要求 Core 0.6.15 及以上，安装目标只有 Windows x64。[审查版本 0.2.0](../../src-tauri/plugins/tao-browser/module.json#L6)要求 Core 0.6.16 及以上，声明六个目标。排查用户现场先记录实际启用版本、运行时摘要、Core 版本和平台，不能以当前分支替代安装版本。
2. [左栏指南针](../../src/components/sidebar/PrimaryNavigationRail.tsx#L92)取决于[已启用的前端注册](../../src/lib/useBrowserModule.ts#L8)。[Markdown 链接](../../src/lib/webLinks/openWebLink.ts#L342)在未指定系统浏览器、无警告、可交给插件时优先打开 Tao Browser。Core 另核对[激活对象](../../src-tauri/src/links/browser.rs#L12)和[插件版本至少 0.2.0](../../src-tauri/src/plugin/frontend.rs#L80)，指定的 QA 对照包有单独的摘要判断。因此侧栏入口可见不能证明旧包具备新交接能力。文档链接和网页内的弹窗走两条不同路径。
3. [Core 链接](../../src-tauri/src/links.rs#L11)允许 16,384 字节，而[插件地址](../../src-tauri/plugins/tao-browser/src/profile.rs#L160)最多 8,192 字节。长链接可能在交接途中失败。[插件收件箱](../../src-tauri/plugins/tao-browser/src/links.rs#L51)和[前端交接](../../src/lib/webLinks/browserHandoff.ts#L39)限制 30 秒及 32 条待处理请求。过期、代次变化、领取失败可能没有页面级反馈。应向原窗口显示失败原因和显式重试，保留一次性领取和禁止跨代重放。
4. [移动到独立窗口](../../src-tauri/plugins/tao-browser/renderer/draftMoves.ts#L31)限未提交的普通草稿。已加载、无痕、含源码或采集状态的标签不能随窗口转移。若要支持移动活动页，应保留原会话及文档归属，不能仅复制地址并重发请求。

## 1. P0 · 发行构建的网络路径

### 从构建参数追到实际请求

[发行打包入口](../../.github/actions/tao-browser-runtime/action.yml#L48)选择 `windows-cef-release` 或 `posix-cef-release`。沿 [CEF 代理设置](../../src-tauri/plugins/tao-browser/native/context.cc#L114) 核对，三端当前发行配置的普通网页使用 `fixed_servers` 指向认证中继，正常就绪后的策略值为 `restrictedFixture`。选择“直连”时由转发器直达目标，无需用户配置外部代理。选择代理时使用指定上游，显式移除回环自动绕过。不能据“直连”标签推断 CEF 直接连接了站点。

| 平台 | 普通发行配置的确定行为 | 独立比较构建与边界 |
|---|---|---|
| Windows | [Peers::installed](../../src-tauri/plugins/tao-browser/src/pages/windows/installed/filter.rs#L66) 在 release 返回空。[出口选择](../../src-tauri/plugins/tao-browser/src/pages/windows/installed.rs#L523) 和 [启动报文](../../src-tauri/plugins/tao-browser/src/pages/windows/installed/wire.rs#L57) 因而进入认证转发及 restricted 分支。V2 已用转发 | [受控比较](../../qa-ui-auto-tests/native/browser-v2/compat/campaign.py#L94) 使用 WFP 及编译时指定的 HTTP/3、ICE、TURN 端点。公网比较为 TCP-only。不能把 WFP 权限列为发行普通浏览的通用前提，也不能用这两种比较证明正式版 UDP 可用 |
| Linux | [安装宿主](../../src-tauri/plugins/tao-browser/src/pages/posix.rs#L52)、[监督器](../../src-tauri/plugins/tao-browser/src/pages/posix/supervisor.rs#L124)、[原生入口](../../src-tauri/plugins/tao-browser/native/posix/entry.cc#L92) 和 [引擎](../../src-tauri/plugins/tao-browser/native/engine.cc#L246) 要求经私有网关的认证转发 | [构建互斥规则](../../src-tauri/plugins/tao-browser/native/CMakeLists.txt#L65) 将独立 namespace SDK 与正式公共 SDK 分开。比较环境中获得的原生路径不能外推 |
| macOS | [宿主](../../src-tauri/plugins/tao-browser/src/pages/posix.rs#L55) 固定受限，[原生入口](../../src-tauri/plugins/tao-browser/native/posix/entry.cc#L123) 要求已配置中继，Intel 和 Apple Silicon 共用该逻辑 | 当前普通比较包同样受限。预置测试 CA 只解决对应 HTTPS 信任。签名、屏幕录制许可、Helper 身份和传输仍需分别验证 |

**传输限制有三层，V2 已有，V3 在正式路径仍保留。**

1. [引擎开关](../../src-tauri/plugins/tao-browser/native/engine.cc#L183)及 [POSIX 分支](../../src-tauri/plugins/tao-browser/native/engine.cc#L233)设置 `disable-quic`、`disable_non_proxied_udp` 和主机解析规则。HTTP(S) 页面能通过转发加载，不能由此认定已允许 HTTP/3 协商。
2. [渲染器代码](../../src-tauri/plugins/tao-browser/native/windows_renderer.h#L19)在文档脚本前锁定 `RTCPeerConnection`、带前缀的同名接口、ICE、DTLS、SCTP 及主窗口 `WebTransport` 为不可改写的空值。安全子框架中尚未安装的 WebTransport 绑定有例外，Worker 还受网络边界约束。脚本校验失败会退出。文件虽名为 Windows，[Linux](../../src-tauri/plugins/tao-browser/native/linux/main.cc#L19) 与 [macOS](../../src-tauri/plugins/tao-browser/native/macos/helper.cc#L31) 也接入此处理器。
3. 进程出口和代理本身限定实际可到达的端点。开放 JS 属性、只删一个参数或切换无沙箱均不能解决三层差异。[设计 DEC-C01、02、05](../tao-browser-chrome-compat-design.md#L29) 已确定普通会话目标。现状属于实现缺口。

建议按平台为普通发行配置接通有进程归属证明的 CEF 原生直连及显式代理路径，同时撤出普通页面的全局属性改写及强制 UDP 限制。先验证进程归属、权限和实际出口，再报告有效能力。保留代理故障禁止网页回退直连，单独观察 ICE 独立选路。用同版本、同网络、同出口的 Chrome 对照直连、代理、故障、H3 协商和回落、WebTransport 双向收发、ICE 与 TURN。故障时不能用诊断模式或 QA 名单替代产品修复。

### 普通网页、控制组与本地 HTML 的边界

| 范围 | 当前结论与依据 |
|---|---|
| 普通网页，已放开 | [V2 安装路径](https://github.com/engcapa/taomni/blob/09d56900f/src-tauri/plugins/tao-browser/src/pages/windows/installed.rs#L445) 使用带站点名单的 `public_web`。当前 [Core](../../src-tauri/src/links/page.rs#L258)、[插件](../../src-tauri/plugins/tao-browser/src/profile.rs#L156)、[分支选择](../../src-tauri/plugins/tao-browser/src/pages/bootstrap.rs#L163)、[CEF](../../src-tauri/plugins/tao-browser/native/page.cc#L632) 和 [中继](../../src-tauri/crates/taomni-egress-forwarder/src/lib.rs#L243) 已区分普通浏览。允许 Google、YouTube、内网、回环、本机开发端口及带明确协议的单标签站点。裸的单词仍可能按搜索处理，见[地址栏解析](../../src-tauri/plugins/tao-browser/src/profile.rs#L203) |
| 应保留的防护 | [普通网页目标检查](../../src-tauri/crates/taomni-browser-routing/src/browser_web.rs#L10) 保留危险端口、无效地址、元数据服务、宿主 IPC 名称及回环控制端口（含 1980）保护。经 DNS 解析后也要检查实际端点。不要把这些防护当成禁止用户访问内网 |
| 非普通导航 | [旧名单](../../src-tauri/crates/taomni-browser-routing/src/public_web.rs#L68) 在限定对照、[诊断](../../src-tauri/plugins/tao-browser/native/diagnostic_window.cc#L126)、[恢复建议](../../src-tauri/plugins/tao-browser/src/recovery.rs#L23) 与 [续传](../../src-tauri/plugins/tao-browser/src/downloads/live/replay.rs#L55) 仍有作用。应将历史品牌筛选与私网、秘密 URL 和后台重放防护分离 |
| 本地 HTML，单独配置 | [设置 → 文件与打开方式 → 本地 HTML](../../src/components/settings/LocalDocumentAccess.tsx#L13) 的联网、脚本、关联资源对主动打开的本地文件[默认开启](../../src-tauri/src/viewer/local_html_policy/local_access.rs#L26)，已有明确选择继续有效。[来源与权限](../../src-tauri/src/viewer/local_html/owner/permissions.rs#L15) 和 [文档沙箱](../../src-tauri/src/viewer/local_html/document.rs#L20) 继续隔离工作区、邮件、临时副本和宿主。三个开关不控制普通网页 |

## 2. P0 · 图形准入与绘制

- **Windows 确定。** [V2 引擎](https://github.com/engcapa/taomni/blob/09d56900f/src-tauri/plugins/tao-browser/native/engine.cc#L118) 已禁止 D3D11 WARP。当前[引擎](../../src-tauri/plugins/tao-browser/native/engine.cc#L225)仍加该参数，[GPU 启动检查](../../src-tauri/plugins/tao-browser/native/windows_graphics.h#L32)要求指定后端且不接受再次启动。[宿主检查](../../src-tauri/plugins/tao-browser/src/pages/windows/installed/census.rs#L454)只要枚举出 `d3d10warp.dll` 或 `d3d12warp.dll` 就返回 `gpu-warp`，同时要求 D3D11、DXGI 模块。此项拒绝由 Tao Browser 实施。DLL 在进程中出现本身不能证明 CEF 正使用哪个适配器。正式环境若满足同一判定也会被挡。
- **三端确定。** [公共参数](../../src-tauri/plugins/tao-browser/native/engine.cc#L207)延续 V2 的 WebGL、WebGL2 和软件光栅器禁用。Windows 另禁 DirectComposition、Skia Graphite，macOS 指定 Metal。Linux 正式配置另禁 GL、3D API、GPU 合成及 GPU 光栅化，采用软件合成。2D 页面能显示、视频有帧、WebGL 能渲染是独立结论。不能用地图未启动推断地图代码或 WebGL 失败。
- **修复与验收。** 将[硬件专项](windows-signed-qualification.md#L16)保留为单独严格结果。为普通浏览验证系统软件后端，检查模块来源、实际 CEF 适配器与真实帧，区分硬件、已核实软件及未知后端。未知或异常来源仍拒绝。保留 GPU 沙箱，禁止用不安全的 SwiftShader 开关规避。分测实体 GPU、WARP、远程桌面、驱动重建、Linux 各显示后端和 macOS 双架构。分别验证滚动、视频、WebGL 绘制与读回及退出，不把软件结果计作硬件通过。

## 3. P0 · 多页会话及重新进入

### 一条可导致整组退出的问题路径

1. 旧页面仍显示可后退，连续点击或历史变动后 CEF 已无上一项。[Page::Execute](../../src-tauri/plugins/tao-browser/native/page.cc#L224)返回 false。前进同理。
2. [Channel::Dispatch](../../src-tauri/plugins/tao-browser/native/channel.cc#L256)直接转交这个返回值。[Receive](../../src-tauri/plugins/tao-browser/native/channel.cc#L188)将其作为协议失败，关闭页面并返回 false。
3. [Session::Dispatch](../../src-tauri/plugins/tao-browser/native/session.cc#L92)将失败向上传递。[Tick 和 Stop](../../src-tauri/plugins/tao-browser/native/session.cc#L118)关闭这个引擎的**全部页面**。这是 [V2 已有的失败处理](https://github.com/engcapa/taomni/blob/09d56900f/src-tauri/plugins/tao-browser/native/session.cc#L101)，真实点击能否触发这条竞态仍需复现。

建议把“已合法送达但当前无法执行”返回为可恢复结果并刷新导航状态。在同身份三页快速连点、切页和关闭竞争中，断言其他页能继续交互、原进程仍存活。对非法消息、越权目标、错误序列、所有者不匹配保留严格拒绝与必要的整体退出。

| 其他路径 | 影响和证据 | 修复与反向验证 |
|---|---|---|
| V2 单页崩溃，V3 三端沿用 | [渲染进程终止](../../src-tauri/plugins/tao-browser/native/page.cc#L586) 发送失败信号，见 [Windows](../../src-tauri/plugins/tao-browser/native/windows/entry.cc#L111)、[POSIX](../../src-tauri/plugins/tao-browser/native/posix/entry.cc#L275)。[Windows 监督器](../../src-tauri/plugins/tao-browser/src/pages/windows/installed.rs#L320) 和 [POSIX 监督器](../../src-tauri/plugins/tao-browser/src/pages/posix/supervisor.rs#L463) 可将其升级为整组失败 | 区分受影响的渲染进程、共享该进程的页面、网络服务和整个引擎。能证明边界仍完整时允许只重载受影响页，正常加载错误保留页内提示 |
| V3 新标签争用 | [已计入的 worker](../../src-tauri/plugins/tao-browser/src/pages.rs#L507) 可能仍在配对或退出。[启动复用](../../src-tauri/plugins/tao-browser/src/pages/launch.rs#L132)要求此时拿到活动页，[尝试加锁](../../src-tauri/plugins/tao-browser/src/pages/connected.rs#L120)失败也可能变成 stale。风险是合法新页偶发拒绝 | 区分配对中、可用、退场中及已失效。对同一有效请求限时等待并重新核对代次，取消和切换身份后不得重放 |
| 退出失败与资料隔离 | [连接回收](../../src-tauri/plugins/tao-browser/src/pages/connected.rs#L319)和异常析构遇到回收错误即隔离。[POSIX 退场](../../src-tauri/plugins/tao-browser/src/pages/posix/supervisor.rs#L331)可同时出现已核实清理和非零退出。[资料根](../../src-tauri/plugins/tao-browser/src/pages/contexts.rs#L233)、[所有者集合](../../src-tauri/plugins/tao-browser/src/pages/owners.rs#L77)及[整体准入](../../src-tauri/plugins/tao-browser/src/pages.rs#L305)使一个未完成或被隔离的根影响其他身份 | 分开记录是否干净退出和是否仍占用资料。只有核实进程树、凭据、文件归属、网络边界和清理都安全，才允许恢复对应独立根。归属不明仍隔离，保留异常退出失败证据 |
| Preview only 与模块加载失败 | [工作台](../../src-tauri/plugins/tao-browser/renderer/BrowserView.tsx#L73)对退场每 500 毫秒复核，最多 20 次，并[区分隔离与通用阻止](../../src-tauri/plugins/tao-browser/renderer/BrowserView.tsx#L161)。若重启后连模块都未装载，可能尚未进入该组件 | 记录模块版本及验签、宿主代次、引擎启动阶段、退场原因和可重试动作。先确定错误发生层次。现有资料无法把用户两次现象归为同一原因 |

### 进程策略容易放大故障的地方

- [子进程角色](../../src-tauri/plugins/tao-browser/native/child_policy.h#L9)只放行核准的渲染、GPU、网络、存储及条件式音视频、Linux zygote。[启动拒绝](../../src-tauri/plugins/tao-browser/native/engine.cc#L277)对部分可选服务可单独阻断，其他未知角色可能让整个引擎以 76 退出。应记录被拒的角色、请求阶段并隔离已知可选功能，不能笼统放行 utility。
- [Linux](../../src-tauri/plugins/tao-browser/src/pages/linux.rs#L189)要求非 root、可用用户命名空间、TUN 和显示服务。新进程意图会[暂停引擎出口并限时复核](../../src-tauri/plugins/tao-browser/src/pages/linux.rs#L269)，存在 750 毫秒的重试窗口。应在重负载、多站点和设备启动时测量耗时，等待期间仍需阻止未经核验的流量。
- [macOS](../../src-tauri/plugins/tao-browser/src/pages/macos/census.rs#L126)持续核对浏览器、GPU、网络角色和进程身份。[Windows](../../src-tauri/plugins/tao-browser/src/pages/windows/installed.rs#L277)持续检查 Job、令牌和图形证据。测试子进程重建必须同时确认旧进程已退出、接替者已重新验收。
- [引擎收尾](../../src-tauri/plugins/tao-browser/native/engine.cc#L506)中 78 是退出验收失败的汇总结果。需保留首个未满足的条件、时间线和脱敏错误码。仅凭 78 无法定位到设备、网页、网络或沙箱。

## 4. P1 · 高频交互、登录和网页自身的操作

对照 [V2 页面客户端](https://github.com/engcapa/taomni/blob/09d56900f/src-tauri/plugins/tao-browser/native/page.cc#L225)、[输入层](https://github.com/engcapa/taomni/blob/09d56900f/src-tauri/plugins/tao-browser/renderer/PageSurface.tsx#L201)与[工作台](https://github.com/engcapa/taomni/blob/09d56900f/src-tauri/plugins/tao-browser/renderer/Workbench.tsx#L210)，站点认证、文件选择、网页对话框、鼠标事件信息缺失和只同步来源均能追溯到 V2。V3 的手势开页、光标和工具菜单解决了其中一部分操作。

| 使用场景 | 代码确定的行为或风险 | 优先验证和改进 |
|---|---|---|
| 页内导航、地址栏、收藏 | [状态通道](../../src-tauri/plugins/tao-browser/native/channel.cc#L106)只发送 origin。[工作台](../../src-tauri/plugins/tao-browser/renderer/Workbench.tsx#L346)在同源路径变化后可能仍保留旧地址和旧预览，跨源只能显示站点。收藏使用 [preview.address](../../src-tauri/plugins/tao-browser/renderer/Workbench.tsx#L375)，可能存错页面。最近站点只保留八个来源 | 只给拥有页面的可信地址栏提供已提交主框架地址，区分编辑草稿。测重定向、前后退、pushState、片段、复制与收藏。禁止把完整 URL 写入普通日志或无痕历史 |
| 超链接及新窗口 | [V2](https://github.com/engcapa/taomni/blob/09d56900f/src-tauri/plugins/tao-browser/native/page.cc#L199)直接取消。现[同页导航](../../src-tauri/plugins/tao-browser/native/page.cc#L435)可继续，[新窗口](../../src-tauri/plugins/tao-browser/native/page.cc#L615)只接手当前可交互文档的可信手势、指定打开方式及可用地址。原生窗口仍被取消，传给新标签的只有目标地址 | 普通 `_blank` 已有覆盖。另测空白窗口再赋址、命名窗口复用、需要 opener 的 OAuth 回调和 POST 到新窗口。保留请求方法和窗口隔离政策，不凭 URL 重放支付或表单 |
| 鼠标、按键与焦点 | [输入层](../../src-tauri/plugins/tao-browser/renderer/PageSurface.tsx#L270)丢弃额外鼠标键，指针未传修饰键、按下状态和点击次数。[CEF 通道](../../src-tauri/plugins/tao-browser/native/channel.cc#L282)点击次数固定为 1。Tab 留给宿主。V3 已有[悬停光标回调](../../src-tauri/plugins/tao-browser/native/page.cc#L121) | 测链接手形、文本光标及移出复位，Ctrl/⌘ 点按、中键、双击选词、拖选、侧键、Tab/Shift+Tab 表单遍历、IME 及焦点返回。保留从页面退出焦点的键盘路径 |
| 右键、剪贴板与拖放 | [CEF 菜单被清空](../../src-tauri/plugins/tao-browser/native/page.cc#L558)，[现有菜单](../../src-tauri/plugins/tao-browser/renderer/PageContextMenu.tsx#L42)以网页工具为主。[JS 剪贴板与 DOM 粘贴](../../src-tauri/plugins/tao-browser/native/page.cc#L62)禁用，[输入层](../../src-tauri/plugins/tao-browser/renderer/PageSurface.tsx#L341)阻止 drop 和 paste 默认动作 | 补链接打开、复制链接、选区编辑及用户拖入附件。分别测系统快捷键、网页 API 和宿主输入，不推断所有 Ctrl/⌘+V 都会失败。禁止网页静默读剪贴板 |
| 上传附件 | [OnFileDialog](../../src-tauri/plugins/tao-browser/native/page.cc#L551)对所有模式直接 Cancel。普通表单通过这个回调选择本地文件会失败 | 仅将前台有效文档的用户选择交给所属原生窗口。测单选、多选、取消、上传字节和切页取消，禁止暴露未选目录、任意路径或将权限带到诊断与工具窗口 |
| 网站弹框、未保存表单 | [JS 对话框](../../src-tauri/plugins/tao-browser/native/page.cc#L562)压制 alert、confirm 和 prompt。有效页面的 beforeunload 需要回调同意，[通道](../../src-tauri/plugins/tao-browser/native/channel.cc#L130)只包装回调，未找到产品处理器，触发时默认否决 | 绑定当前站点、原窗口和文档，限制连环弹框。测取消留页、确认离开、刷新、关闭、后台页、窗口销毁与强制撤销。无提示拒绝会让用户误以为按钮失效 |
| 登录与站点授权 | [认证](../../src-tauri/plugins/tao-browser/native/page.cc#L519)只回答受绑定的代理挑战，源站 Basic/Digest 缺少登录交互，客户端证书恒选空。到达[通用权限回调](../../src-tauri/plugins/tao-browser/native/page.cc#L547)的请求统一拒绝。媒体有独立路径 | 区分 401 与 407，验证凭据不交叉。提供受信证书选择及逐站点、逐能力的授权。保留坏证书拒绝，不把 JS 登录表单等同 HTTP 认证 |
| 显示与原生控件 | [离屏绘制](../../src-tauri/plugins/tao-browser/native/page.cc#L51)设置 30 fps，[视口](../../src-tauri/plugins/tao-browser/native/page.cc#L257)单轴至多 4096，[绘制处理](../../src-tauri/plugins/tao-browser/native/page.cc#L351)只交付 PET_VIEW。依赖 PET_POPUP 的下拉浮层有风险 | 测 select、日期控件、高 DPI、全屏视频、打印、辅助技术和大屏。尚未验证原生弹层、window.print 或全部全屏路径，不能一律判为禁用 |

## 5. P0 · 采集撤销与 P1 · 视频会议兼容性

[V2 的媒体回调](https://github.com/engcapa/taomni/blob/09d56900f/src-tauri/plugins/tao-browser/native/page.cc#L237)直接拒绝。V3 已有逐项确认、指示和停止，仍有以下限制。

| 阶段 | 确定行为与需要验证的后果 |
|---|---|
| 来源判断 | [Secure 与 Current](../../src-tauri/plugins/tao-browser/native/media_access.cc#L26)检查请求源、当前文档、顶层及祖先的 HTTPS 地址，排除 HTTP localhost 及部分继承来源。允许访问本地网页不代表已授权访问本机摄像头。建议核对引擎对可信本地开发来源的判断并保留逐站确认 |
| 多路请求 | [请求掩码及并发规则](../../src-tauri/plugins/tao-browser/native/media_access.cc#L79)只处理麦克风、摄像头、两者组合或桌面视频。桌面音频被剔除。单页不能同时持有相机和屏幕共享，已有组合授权时不允许叠加。视频会议中开着摄像头再分享屏幕可能被直接取消 |
| 逐轨停止 | [组合授权](../../src-tauri/plugins/tao-browser/native/media_access.cc#L50)依赖进程内唯一性。[单轨停止观察](../../src-tauri/plugins/tao-browser/native/stop_capture.cc#L39)要求可归属的原生事件。多页并发、跨框架或跟踪失败时，无法可靠证明只停止一路。[安全收尾](../../src-tauri/plugins/tao-browser/native/media_access.cc#L256)可能撤销整组，1.5 秒后仍无法确认则强制关页。授权等待 60 秒，启动等待 30 秒 |
| 系统边界 | [Windows 与 Linux](../../src-tauri/plugins/tao-browser/native/system_capture.cc#L23)尊重系统隐私拒绝和 Wayland 门户条件。[macOS](../../src-tauri/plugins/tao-browser/native/macos/system_capture.mm)另有 TCC。模拟设备构建只提供媒体源，不能代替站点确认、系统选择器、真实传感器或实际共享范围 |

先建立按文档和设备可归属的启停证据，再支持相机与共享并行及独立撤销。必须覆盖两个页签同时采集、相反撤销顺序、切页、导航、设备拔除、超时和最终退出。检查另一轨真实可用、目标轨停止、指示最终收敛。页面声称已停止或提前隐藏图标都不能充当停止证明。硬件解码、容器格式和编解码器另测，不能将 VP8、VP9 播放结果扩展至 H.264、AAC、DRM 或对端实时通信。

## 6. 其余网络、下载和资源限制

| 优先级与范围 | 限制和建议 |
|---|---|
| P1 请求及对象 URL | [普通请求策略](../../src-tauri/plugins/tao-browser/native/web_policy.cc#L119)延续 GET、POST、HEAD、OPTIONS、PUT、DELETE、PATCH 七种方法。WebDAV 的 PROPFIND、REPORT 等被拒。普通 URL 至多 8192 字节，顶层地址只收 HTTP(S)，WS(S) 限非导航 GET。子资源和子框架有条件接收 data（至多 2 MiB）、内层 HTTP(S) 的 blob 等。顶层 Blob 预览、导出和超长签名链接会受阻。应利用已有文档和分区处理站点生成的对象，禁止将其转成任意文件读取或外部重取 |
| P1 外部协议 | [OnProtocolExecution](../../src-tauri/plugins/tao-browser/native/page.cc#L433)不交给系统。mailto、会议客户端等没有页面内放行通道。可为允许的协议提供显式、逐次、带来源确认，继续禁止静默唤起命令和宿主协议 |
| P1 无框架请求 | [Worker 策略](../../src-tauri/plugins/tao-browser/native/context.cc#L136)要求活跃、已验收的上下文、已知发起者和限定资源类型。后台同步、离线应用及不同 Worker 发起的请求要单独验证。不能简单认定 Worker 全部被禁或都可用 |
| P1 域名、连接和长会话 | [直达连接器](../../src-tauri/crates/taomni-egress-forwarder/src/public_connect.rs#L10)校验地址组，最多 16 个，IPv4 优先串行尝试，单地址 3 秒、总计 10 秒。[中继预算](../../src-tauri/crates/taomni-egress-forwarder/src/limits.rs#L9)每实例 64、进程 256 个连接，空闲 5 分钟、总时长 8 小时，满载[返回 503](../../src-tauri/crates/taomni-egress-forwarder/src/lib.rs#L627)。测多资源、双栈慢网、WSS 和长下载。可对已核验地址并行竞速，区分限流、代理错误和站点错误 |
| P1 无痕与后台新页 | [无痕每页新临时身份并直连](../../src-tauri/plugins/tao-browser/src/pages.rs#L137)，代理身份有[单独提示](../../src-tauri/plugins/tao-browser/renderer/Workbench.tsx#L409)。这会改变出口和会话共享。新无痕页可能[需要复核](../../src-tauri/plugins/tao-browser/src/lib.rs#L281)，而[后台确认总返回 false](../../src-tauri/plugins/tao-browser/renderer/Workbench.tsx#L319)，[导航](../../src-tauri/plugins/tao-browser/renderer/navigateTab.ts#L38)可能只留草稿。应转到前台确认或明确提示待处理，不代替用户授权 |
| P1 下载与续传 | [原生下载](../../src-tauri/plugins/tao-browser/native/downloads.cc#L73)只收 GET/POST，每页最多四项，单项上限 8 GiB。[绑定条件](../../src-tauri/plugins/tao-browser/src/pages.rs#L459)排除无痕。[来源检查](../../src-tauri/plugins/tao-browser/src/downloads/live/replay.rs#L42)限制涉及私网的跨源重定向。恢复请求另需未重定向的公开 HTTPS GET、明确长度、强 ETag、摘要、精确缓存条件及无敏感参数等。普通下载与允许后台续传分开验收，保留中断、校验、来源标记和原子发布 |
| P2 标签与资料 | [工作台](../../src-tauri/plugins/tao-browser/renderer/Workbench.tsx#L111)、[宿主](../../src-tauri/plugins/tao-browser/src/pages.rs#L367)、[单个引擎](../../src-tauri/plugins/tao-browser/native/session.cc#L19)各有 32 上限，计数范围不同，多窗口可能提前触发。历史和恢复建议也有独立预算。应明确超限原因并核对释放，不能据此解释打开少数网页后即失败 |
| P2 后台服务 | [引擎](../../src-tauri/plugins/tao-browser/native/engine.cc#L198)和[请求上下文](../../src-tauri/plugins/tao-browser/native/context.cc#L28)关闭扩展、部分默认服务、后台联网、组件更新、预测性联网和替代错误服务。macOS 另禁通知。V3 设计未要求引入账号同步或后台服务。组件更新与插件升级回退分别验收 |

## 7. 保留的安全边界与需单独确定的产品行为

- **保留。** 安装和运行时验签、QA 与生产信任隔离、身份及资料目录所有权、TLS 校验、沙箱、IPC 与密钥隔离、显式代理失败禁止网页回退直连、进程树和实际连接监管、异常恢复及升级回退。常规浏览的放开不得扩散到宿主、后台或诊断。
- **保留。** 普通浏览始终启用沙箱。无沙箱诊断每次经原生确认并使用独立临时资料，不能自动降级。诊断窗口不继承网页凭据、设备、下载和工具。普通网页开关与本地 HTML 的[不透明来源、表单、Worker 和顶层导航隔离](../../src-tauri/src/viewer/local_html/context.rs#L47)互相独立。
- **已定。** [DevTools 客户端](../../src-tauri/plugins/tao-browser/native/devtools.cc#L12)限定内置前端和允许的命令，独立窗口保留，右侧停靠仍为[单独原型](../../src-tauri/plugins/tao-browser/native/CMakeLists.txt#L30)。[源码](../../src-tauri/plugins/tao-browser/native/source_capture.cc#L125)默认原始响应、可切当前快照，限完整合格 HTML，[每文档 4 MiB、每引擎 16 MiB](../../src-tauri/plugins/tao-browser/native/source_text.h#L13)。无痕、诊断及 no-store 不留存原始响应，不为查看源码重发请求。
- **另行决策，互不阻塞。** 无痕是否继承所选代理、是否在同一无痕窗口共享会话，跨窗口登录允许何种 opener 关系，外部协议和客户端证书如何确认，是否支持共享系统音频。这些涉及身份、凭据或共享范围。不能从“公网和本地地址默认放开”推导出自动授权。

## 8. 证据缺口与复验顺序

### QA 目标与产品路径存在冲突

[宿主传输状态](../../src-tauri/plugins/tao-browser/src/network_status.rs#L190)进入[设置控件](../../src-tauri/plugins/tao-browser/renderer/Policy.tsx#L225)。逐个解析 `TC-BV2-COMPAT-001` 至 `019` 的 Native YAML 后，**16 项含有明确等待 chromeDefault 的步骤**，包括 001～006、008～012、014～018。003 和 004 还要求先完成受限对照。007、013、019 没有该等待，不能仅据此认定其余前提已满足。

- [分组](../../qa-ui-auto-tests/native/browser-v2/compat/campaign.py#L31)中的受控组和媒体组都会遇到这项差异。[018](../../qa-ui-auto-tests/cases/TC-BV2-COMPAT-018-media-recording.testcase.yaml#L26)在访问录制页面前就要求 Chrome 默认策略。当前 macOS 普通包确定报告受限或不可用。测试失败时须先看实际步骤，不能把启动前的阻止归因于摄像头、麦克风或 HTTPS。
- [019](../../qa-ui-auto-tests/cases/TC-BV2-COMPAT-019-installed-relay-desktop.testcase.yaml#L1)明确覆盖 Linux 和 macOS 的受限转发浏览，未覆盖 Windows 发行路径。Windows 公网比较和 Linux 专用 SDK 都不能补齐这项空白。
- 建议保留全部原有 Chrome 默认、硬件及失败保护断言。另加和发行特性一致、使用隔离 QA 身份与专用密钥的基础操作组，明确断言该包实际传输、页面内容、行为及退场。不能把 `chromeDefault` 改成任意策略、放宽超时或用跳过掩盖功能失败。QA 包不得进入生产目录，正式签名仍由 GitHub 发布流程完成。

### 已有证据能回答什么

| 证据与版本 | 结果 | 不能推出的结论 |
|---|---|---|
| 本次 Linux 本地策略探针，`5bdcde116` | 使用独立小程序链接同版 libcef，调用 CEF API 15800 的 URL 解析及仓库 [web_policy.cc](../../src-tauri/plugins/tao-browser/native/web_policy.cc#L119)，150 项判断符合预期。包含允许和拒绝两类断言，覆盖公网与局域网、保留目标、WebSocket、子框架、7 种普通方法、扩展方法、8192 字节及 2 MiB 两侧边界 | 没有访问网站或启动安装包。方法被拒也能符合当前实现预期，不能当作 150 项浏览器功能通过 |
| [Windows 公网运行](https://github.com/engcapa/taomni/actions/runs/53237424484/job/164864622059)，`ddf77bc38` | 4 项均失败。Bing 恢复、高德和阿里云记录 gpu-warp，另一个用例在 museum 后未能释放页面 | 不能将四项归成同一原因，不能判定网站不可访问或实际使用了 WARP |
| Linux 历史 Native 回执，`910cafbeb`、`bab68463a` | 前者 015 Markdown 交接通过。后者 014 链接、光标及重进通过，016 在查找滚动失败，017 通过 VP8、VP9 播放后在关页失败 | 独立查找探针和 `d557ed202` 的关页修正仍需同版本整体验证 |
| Linux 历史媒体回执，`c4a6db95f` | 005 在操作点对应的实时帧校验失败。018 受控录制与回放后，撤销时预期一个指示、实际两个，其中一个仍在停止中 | 不能据计数证明设备泄漏，也不能忽略停止与最终退出。只有明确缺失的实物设备项可单列 ignore |
| macOS Intel 与 Apple Silicon | 本次查明两种架构共享的产品条件和用例冲突，未完成同提交发行特性的端到端复验 | 未取得完整回执不能推断浏览、录制、退出或发布资格通过 |

### 建议按用户影响安排实施

1. **先消除整组不可用。** 并行处理 Windows 图形准入和跨页失败传播，补快速连点、跨身份、多页关闭重开、异常退出再启动、信任异常仍拒绝。保留 008、012、013、014、016、019 的生命周期与回退断言。
2. **同时推进三端原生传输。** 以 001～004 的正式目标为准，先测浏览、入口和代理失败，再以同一构建验收 DNS、WSS、H3、WebTransport、WebRTC，分开记录受限对照、公网、诊断。不能把不同 SHA 或不同构建的成功项拼接。
3. **验证完整日常流程。** 从侧栏和 Markdown 打开，站内跳转、前后退、地址与收藏、手势新页、表单、认证、附件、右键和粘贴逐项断言实际页面结果。覆盖 014～016 之外的缺口，另保留 ACCESS-001 和 LINK-MARKDOWN-001。
4. **验证媒体与工具。** 005、017、018 需覆盖站点决定、系统拒绝、模拟音视频录制与回放、单设备及整组停止、屏幕范围和退出。009～011 验证工具与网页隔离。006、007 独立验证诊断和清理。三端均保留完整的崩溃回归、UI 契约、安装验签、升级与回退检查。

本次仅新增审查记录并更正资格矩阵。产品、配置、工作流、用例及断言未改动，不产生新的 Native 执行结论。以上新增场景为待实施建议，后续应随行为变更同步可执行用例、CI 注册和依赖。
