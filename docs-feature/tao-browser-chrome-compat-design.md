# Tao Browser · Chrome 网络兼容、开发者工具、查看网页源代码与沙箱诊断设计

> 设计增补稿 · 2027-01-01 · 初始基线 `b97793c08`，三端与用例复核基线 `d1eb62ebb`，网页工具复核基线 `1d339ce7c`，用例复核基线 `09d56900f` · Windows x64、macOS arm64/x64、Linux x64
>
> 用户已确认 DEC-C07、08。分支实现、受限平台和验证入口见[开发与资格矩阵](tao-browser-v2/chrome-compat-qualification.md)。本稿保留设计时的基线、验收要求和历史结果。各组以对应提交的真实回执单独判定。正常浏览始终启用 Chromium 沙箱。
>
> [V2 至 V3 能力限制审查](tao-browser-v2/capability-review.md)记录了 `5bdcde116` 的实际发行构建路径、尚未达到设计目标的行为及分平台复验要求。

**Windows、Linux、macOS 都必须实施本设计。** 所有桌面端共用产品行为、默认值、确认流程、失败处理与验收标准。平台差异只由适配层处理。每端都要交付真实安装与启动链路、网络及设备适配、窗口和进程回收，以及本端 Browser 与 Native 证据。单端完成不可推定另两端完成。

实施入口见[网页工具和快捷键](#page-tools)、[CEF 接口与安全边界](#page-tools-engine)、[三端契约与平台差异](#platform-contract)、[本次分支复核](#case-baseline)、[现有用例调整清单](#existing-cases)、[新增 Browser 与 Native 用例](#new-cases)、[分端验收清单](#platform-evidence)和[发行配置专项检查](#release-checks)。

## 2027-01-02 补充决策 · 普通浏览范围

**普通网页尽量沿用 Chromium 的默认能力。Taomni 负责保护宿主边界、身份隔离、用户授权和用户明确选择的网络出口。** 这条已确认的决策适用于新旧身份、三端普通安装和升级路径，取代 V2 以禁用浏览能力作为常规准入条件的做法。以下要求补充本稿，历史实现与历史回执以各自提交为准。

| 工作范围 | 应有行为 | 必须保留的验证 |
|---|---|---|
| 图形、会话与恢复 | 硬件优先，允许经验证的系统软件后端。启用普通网页 WebGL。合法但已过期的后退、关闭和重开只影响对应操作。单页故障尽量限定在受影响的页面和进程 | 硬件专项仍需真实适配器和首帧。软件单列。无效报文、未知进程、未证实退出的资料根仍应隔离，不能自动绕过沙箱 |
| 网络 | 普通浏览由 Chromium 处理 HTTP(S)、WS(S)、QUIC、HTTP/3、WebTransport 和 WebRTC。包括公网、内网及本地地址。保留显式代理和代管凭据。仅对诊断与独立负对照使用相应的限制 | 验证目标、进程、实际连接和身份。网页代理失败不可直连。独立记录 ICE 的出口。禁止用 QA 编译开关或界面策略名代替实际网络回执 |
| 页面操作 | 支持原生文件选择、网站登录与对话框、已提交地址、新窗口、鼠标修饰键与多击、表单遍历、上下文菜单和用户触发的编辑命令 | 命令和迟到结果绑定窗口、身份、页面、文档和实际焦点。页面不能取得宿主 API、任意文件、凭据或静默剪贴板读取能力 |
| 设备和会议 | 允许已经单独确认的摄像头、麦克风和屏幕共享并行。录制、播放、对端收发和逐项撤销分别证明 | 共享范围每次明确确认，系统拒绝优先，不能冒用其他设备的回执。无物理设备仅忽略需要实物的检查，受控样本、拒绝与撤销、页面内容和退出仍须通过 |

工作台沿用共享模块菜单、窗口内对话框和主题，遵循 UI-MNU-01～10、UI-INP-06、UI-DLG-02～10、UI-KEY-02/03/05/07、UI-PLAT-01 与 UI-A11Y-01。页面有焦点时 Windows/Linux 用 Ctrl，macOS 用 ⌘ 执行剪切、复制、粘贴和全选。Tab 与 Shift+Tab 遍历页面，地址栏快捷键保留。菜单键、Shift+F10、鼠标右键及 macOS 辅助点按操作原目标。验证输入法组合、系统菜单与网页事件只派发一次、Esc 关闭及焦点返回。原生系统选择器保留平台交互。

本次决策不改变 Local HTML 设置的独立作用域、安装验签、升级回退、无沙箱逐次确认、无痕及 no-store 的源码保留规则。原生能力不可用时显示具体原因。按当前包实际功能报告验证范围，禁止把受限中继、对照包或裸 CEF 的结果当作发行包原生能力证明。

### 三端图形与进程约束

- Windows 普通浏览和已确认的单次诊断优先使用硬件 D3D11。在 GPU 首次启动前从系统 DXGI 枚举适配器。仅当完整枚举未发现硬件、工厂快照仍有效且系统返回 Microsoft 软件适配器时，选择 Chromium 158 的 `d3d11-warp-webgl`。验证实际 GPU 进程及系统签名映射，要求 `d3d10warp.dll`、`d3d11.dll` 与 `dxgi.dll`。加载某个 DLL 本身无法证明 WebGL 成功。硬件专项和受限对照仍排除软件路径。
- macOS 的 Metal GPU 使用当前应用包内无后缀的签名 Helper，渲染进程使用 `(Renderer)`。保留整个包及全部 Helper 的签名校验，并按运行角色验证完整路径、父进程、进程组和沙箱。两个处理器架构分别执行。
- Linux 发行配置在新网络命名空间的私有 TAP 上建立确定的地址和路由，避免第一笔查询期间改变网络。宿主网卡与 DNS 设置保持不变。退出时遇到进程刚消失，保持网络暂停并在原有 750 毫秒期限内重核完整进程树。未知角色、关键进程丢失或超时继续按异常退出处理。记录真实显示后端及渲染设备，不能用 2D 画面代替 WebGL 读回。
- Linux x64 的本地 `--namespace-kit` 对照单独使用 GPU 等待进程。Chromium 正常结束时向它发送 `SIGTERM`，过早结束会通过父进程死亡信号杀死仍在清理的 GPU。仅等待进程在创建 GPU 后阻塞 `SIGTERM`，通过固定的 pidfd 和 `WNOWAIT` 观察子进程退出，由命名空间 PID 1 校验实际状态。监管器在 F 屏障固定已验证的唯一 GPU 等待进程。CEF 完成关闭并发送 Q 后，监管器在原有截止时间内确认该进程退出，才在同一连接回复 Q。PID 1 在浏览器正常退出后继续收集剩余状态，直到内核返回 `ECHILD`。GPU 进程的信号设置、父进程死亡和超时的 `SIGKILL`、异常退出、F 与 Q 回执及资料租约校验均保留。此路径不用于公开 SDK 的普通发行包、stock 或 relay 对照，三者需要各自的退出证据。

## 1. 用户将看到什么

用户在「设置 → 浏览器 → 网络代理」继续选择直连、跟随应用代理或独立代理。新旧身份都采用 Chrome 默认传输行为。首次切换前展示网页出口和实时通信可能采用的路径，确认后才访问站点。代理故障时，网页显示可重试错误，已保存的代理配置保留。

在直连模式，允许站点协商 HTTP/3，使用 WebTransport 和 WebRTC。摄像头、麦克风及屏幕共享分别申请权限。在代理模式，网页请求走指定代理，WebRTC 按 Chromium 默认策略选择可用路径，可能让对端看到代理以外的出口 IP。普通 HTTP 代理无法承载的 HTTP/3 WebTransport 会话按引擎行为失败。

用户在「设置 → 浏览器 → 关于 → 诊断」保存启动偏好，本机所有浏览器身份共用。每次启动诊断引擎都必须重新确认，使用独立临时资料并显示持续警示。正常启动、启动失败及自动恢复均不能自动转为无沙箱运行。

在正常沙箱中打开网页后，可从「更多浏览器操作」打开当前网页的 **开发者工具（DevTools）** 或 **查看网页源代码（View Source）**，也可右键检查指定元素。两项功能都面向本机用户。无需启用无沙箱诊断、Tauri 调试模式、Agent 或远程调试服务。

### 1.1 适用范围与决定

本文的 Chrome 基线指同一操作系统、同一网络、可比 Chromium 主版本、同一显式路由、无扩展及无额外企业策略的桌面 Chrome。对齐范围是 WebRTC、WebTransport、QUIC、HTTP/3 与设备权限的行为。保留 Taomni 身份隔离、显式路由、已禁止的目标、安装验签、TLS 校验和平台监管。无需引入 Google 服务、同步或后台联网。

| 决策 | 状态与取舍 | 影响 |
|---|---|---|
| DEC-C01 新旧身份 | 用户已定。全部采用 Chrome 默认。放弃旧代理身份自动保留永久限制的方案。升级时先提示，取消不会暗中切换。 | AC-C01～03，TASK-C01～03，V-C01～04 |
| DEC-C02 代理与实时通信 | 用户已定。与 Chrome 相同，网页代理不承诺覆盖全部 WebRTC 流量。明确区分网页失败回退与 ICE 独立选路。 | AC-C02～04，TASK-C02～03，V-C02～05 |
| DEC-C03 沙箱 | 用户已定。允许保存诊断偏好，逐次确认，使用独立临时资料。放弃永久静默关闭和仅开发版本可选两种方案。 | AC-C05～06，TASK-C04，V-C06～07 |
| DEC-C04 偏好范围 | 用户已定。采用[设置示意图 V1](tao-browser-chrome-compat/settings-v1.drawio.png) 的分开入口。网络出口按身份设置，沙箱诊断偏好由本机所有浏览器身份共用。每次启动的授权仍然独立。 | AC-C01、05，TASK-C01、04，V-C01、06 |
| DEC-C05 技术边界 | 设计选择。使用 CEF 自带的传输能力和独立引擎进程，撤出基于页面全局属性的封锁。用对照实测处理 CEF 与 Chrome 的差异。 | AC-C01～06，TASK-C02～05，V-C02～08 |
| DEC-C06 三端一致性 | 用户已定。Windows、Linux、macOS 都要实施本设计，包括新增的两项网页工具。两种 macOS 架构与三种 Linux 显示路径分列。 | AC-C01～10，TASK-C01～07，V-C01～14 |
| DEC-C07 网页开发者工具 | 用户已选 [B 右侧停靠原型](#page-tools)，保留独立 CEF 窗口。先验证单个 Chrome 风格工具视图与 Alloy 目标视图在同一原生窗口的布局、缩放、输入法和回收。原型独立构建，不能替代工作台验收。 | AC-C08，TASK-C06，V-C10、12 |
| DEC-C08 查看网页源代码 | 用户已选[双视图](#page-tools)。默认显示允许保留的原始 HTML 响应，按需获取当前文档快照。原始响应不可用时标明原因。无痕、诊断和 no-store 不主动留存。禁止调用落临时文件的 CEF ViewSource()。 | AC-C09，TASK-C07，V-C11、12 |

### 1.2 对旧设计的修改

- [V2 §5.3 第 5 项](tao-browser-v2-design.md#L350)的 WebRTC 默认禁用改为 Chromium 默认。删除针对正常网页的全局非代理 UDP 禁止条件，替换为按流量类别验证。只允许经证实符合当前策略的流量，未知进程和去向仍按异常处理。
- 保留[身份三种路由及变更屏障](tao-browser-v2-design.md#L332)、DEC-07、V-09、V-14 的配置故障阻止和网页代理失败不回退。将“代理模式零直连”的证据拆为网页、实时通信与不明流量三项。受控站点与代理必须能区分协议和归属。
- [G-CEF-01](tao-browser-v2-design.md#L231)对正常运行的要求不变。诊断是新的显式例外。原有签名、沙箱、进程退出及其他资格门槛继续适用。无沙箱运行成功不能使正式插件获得平台资格。
- 与 [TASK-05B、05C](tao-browser-v2/implementation.md#L472)及权限任务合并实施。保留现有历史验证和失败记录，实施时更新主设计、任务卡、能力说明、用例和发行矩阵。此设计本身不修改旧文档或发布开关。
- 在[紧凑工作台](tao-browser-v2/compact-workbench.md)的更多菜单、页面上下文菜单和当前窗口快捷键中补充网页工具，与 TASK-04A、04B、04C 一并核对。保留 [V2 的 Agent 边界](tao-browser-v2-design.md#L411)以及[默认不注册浏览器工具的约束](tao-browser-v2/agent-default-off.md)。本机用户操作不向其他模块授予读取或执行能力。

## 2. 兼容基线

| 场景 | 期望行为 | 必须说明或测量的边界 |
|---|---|---|
| 新身份直连、明确选择直连 | CEF 原生 direct，绕过应用、系统和环境代理。允许正常 DNS、TCP、ICE 和适用的 UDP。 | 保留显式受限目标。不得因“直连”而默许任意进程、任意端口或内网访问。 |
| 跟随应用代理 | 应用代理明确关闭时，显示并按直连处理。开启时使用 Core 解析结果。 | 配置损坏、凭据失效、解析失败时显示已阻止。已启用切换到关闭要复核出口。 |
| 独立代理 | 按身份保存 HTTP CONNECT 或 SOCKS5，外部代理配置变化不影响该身份。 | 无配置、代理拒绝、超时、认证失败时网页不改用直连，代理修复后显式重试。 |
| WebRTC 数据通道 | 页面和子框架使用原生接口与默认 IP 处理。允许合法 ICE 候选对通过，支持可用的 STUN/TURN 路径。 | WebRTC 可能独立于网页代理。不得强求一定直连，也不能将未知 UDP 流量统称为 WebRTC。无需为纯数据通道额外授予摄像头或麦克风。 |
| 音视频 | 在符合安全上下文、来源、嵌入权限与系统授权的前提下单独询问摄像头和麦克风。 | 撤销后结束该能力的活动采集，独立的数据通道按自身状态处理。屏幕共享仍需明确选择。 |
| QUIC / HTTP/3 | Chrome 允许使用 QUIC。支持的站点按引擎协商。直连不可用时允许 HTTP/2 或 HTTP/1.1。 | 降级只能在当前允许的网页出口进行。普通代理下不得为争取 HTTP/3 而改用网页直连。 |
| WebTransport | 由 Blink 在支持的安全上下文安装。直连用支持的受控服务验证双向收发。 | Chromium 158 的专用 HTTP/3 客户端遇到非 direct 的代理解析结果时拒绝建连。保留 API 和原生报错，不自动换出口、伪造成功或强转 WebSocket。 |
| 沙箱 | Chrome 默认启用。本产品普通浏览也默认启用。 | 用户可选的诊断偏好是 Taomni 扩展，Chromium 将 `no-sandbox` 定位于测试。该选项不解决 V8 属性冲突。 |

**上游依据。** Chromium 158 的 [WebRTC 默认策略](https://github.com/chromium/chromium/blob/158.0.8127.108/chrome/common/extensions/api/privacy.json#L55-L59)及[接口选择语义](https://github.com/chromium/chromium/blob/158.0.8127.108/third_party/blink/public/common/peerconnection/webrtc_ip_handling_policy.h#L13-L28)区分默认策略和禁止非代理 UDP。摄像头、麦克风另见 [getUserMedia 授权](https://developer.mozilla.org/en-US/docs/Web/API/MediaDevices/getUserMedia#privacy_and_security)。

[QUIC 默认策略](https://github.com/chromium/chromium/blob/158.0.8127.108/components/policy/resources/templates/policy_definitions/Miscellaneous/QuicAllowed.yaml#L1-L5)、[Chrome 代理约束](https://github.com/chromium/chromium/blob/158.0.8127.108/net/docs/proxy.md#L160-L180)、[WebTransport 暴露条件](https://github.com/chromium/chromium/blob/158.0.8127.108/third_party/blink/renderer/modules/webtransport/web_transport.idl#L4-L9)及 [HTTP/3 代理判定](https://github.com/chromium/chromium/blob/158.0.8127.108/net/quic/dedicated_web_transport_http3_client.cc#L698-L708)适用于当前基线。引擎升级时重跑协议对照。

[Chromium 沙箱开关](https://github.com/chromium/chromium/blob/158.0.8127.108/sandbox/policy/switches.cc#L37-L39)说明该选项影响通常受沙箱约束的各类进程。[CEF 8127 的设置定义](https://github.com/chromiumembedded/cef/blob/8127/include/internal/cef_types.h#L198-L202)只证明接口存在。具体构建是否支持、哪些平台进程实际受影响，须分别核验。

## 3. 入口、确认与恢复

![网络切换和沙箱诊断设置示意图](tao-browser-chrome-compat/settings-v1.drawio.png)

[查看 V1 原图](tao-browser-chrome-compat/settings-v1.drawio.png) · [可编辑源图](tao-browser-chrome-compat/settings-v1.drawio) · 1120 × 684 设计画布。 两栏展示独立场景。左侧为当前身份的网络设置及首次提示，右侧为沙箱偏好、启动时确认及诊断中警示。实际窗口分时展示，窄窗口允许换行滚动，确认操作始终可达。

### 3.1 第一次切换网络行为

1. 打开「设置 → 浏览器 → 网络代理」。沿用 `bv2-proxy-mode`、`bv2-proxy-editor`，显示已保存出口、实际出口、传输策略和最后一次失败原因。移除无条件“联网均已阻止”的提示，根据能力和状态展示。
2. 新身份初始直连。旧身份保留原来的 none、app 或 custom 及其代理引用，无论是否启用代理，都迁移到相同的 Chrome 默认传输策略。首次发起受影响的导航前，在原窗口显示旧路径、拟生效路径、关联标签数量和活动下载。不得先发出首次 DNS、预连接、ICE 或页面请求。
3. 提示文案为“实时通信可能使用网页代理以外的网络接口，向对端暴露出口 IP。切换会断开当前身份的现有连接。”按钮为“暂不切换”和“切换并重新连接”。取消后不写入确认标记、不启动新连接。已有可用引擎保持原状态。升级后没有可复用旧引擎时停留在空页，显示重新确认入口。
4. 确认按身份、策略版本及风险类别记忆。首次从直连进入代理时再明确说明 WebRTC 风险。相同风险类别正常重启无需重复确认。代理停用、路由或凭据变更仍遵循既有变更复核。无痕只在内存中记录确认。用户切换身份、窗口关闭、插件换代或代理修订变化会令旧确认失效。
5. 后台恢复、外部链接、移动端和代理调用方不得代为同意。未确认时将请求留在原发起方，前台用户主动操作后重试。切换过程中不自动重放 POST、设备许可、下载或支付操作。

### 3.2 浏览器沙箱

「设置 → 浏览器 → 关于 → 诊断」提供两个选项，默认「始终启用沙箱」，另一个为「每次询问是否启动无沙箱诊断」。控件旁标注“本机所有浏览器身份共用，下次启动生效”，保留「立即开始诊断」入口。设置即时保存并同步到本机其他已打开的设置窗口。保存偏好不会改变正在运行的引擎或任何身份的网络出口。

新建身份、已有身份和无痕身份都读取这份偏好。切换、重命名、删除身份或重置某个身份的网络设置均不改变它。每次启动的选择只对本次请求有效，不能跨窗口、跨身份或跨重启复用。

**每次启动的含义。** 每次用户主动创建一个新的 CEF 引擎且偏好为询问时，都需要重新选择。已有正常引擎打开新标签不重复提示。诊断入口始终创建新进程和空白窗口，不复用普通身份或旧诊断资料。现有引擎不能在线切换沙箱。非交互恢复、崩溃重开、脚本、网页弹窗和远程命令不得代替用户启动诊断。

| 操作 | 结果 |
|---|---|
| 取消、Esc、关闭确认框 | 不创建新进程，不改变当前窗口或保存的偏好。初始焦点在取消。 |
| 使用沙箱启动 | 按所选身份继续正常浏览，只决定本次启动。 |
| 启动无沙箱诊断 | 在受信任的桌面确认框中明示风险，再创建独立引擎及一次性目录。空白页启动，不带入原网址、历史、Cookie、下载、凭据、设备授权及会话恢复信息。 |
| 结束诊断、关闭最后窗口或进程异常 | 先撤销通道和出口授权，再停止进程树，核对全部退出，最后清理本次临时目录。保留原设置偏好。下次启动必须重新确认。 |
| 选择始终启用沙箱 | 立即停止今后的诊断询问，显示已打开的诊断窗口和“结束诊断”入口。结束后重新打开正常窗口，不搬运网页或会话。 |
| 平台不支持、组织策略禁止、包校验失败 | 显示具体原因，诊断不可用。不允许把普通启动失败转换成免确认的无沙箱重试。 |

**应展示的风险文案**

> 仅本次关闭 Chromium 沙箱？网页一旦利用浏览器漏洞，可能读取或修改本机文件。临时资料无法提供系统级隔离。仅用于可信内容诊断。将打开新的空白窗口，关闭后清理临时资料。

诊断窗口标题和内容区上方持续显示“沙箱已关闭 · 临时诊断窗口”和“结束诊断”。警示由 Taomni 原生宿主绘制，网页无法覆盖。禁止把诊断页移入普通窗口、隐去警示进入独占全屏或作为外链默认接收窗口。普通窗口始终可与诊断窗口区分。

**诊断中的出口。** 确认框显示本次网页路由及实时通信风险。可沿用通过校验的非敏感路由类型和端点快照，不挂载普通身份资料，不把 Vault 密钥、代理口令或令牌送入诊断进程。需要凭据的代理仅由可信宿主在独立授权范围内代办，不能安全代理时明确阻止。任何不可用代理均不得自动切到直连。诊断不开放宿主文件、原生设备、外部协议、下载写入或剪贴板桥接特权。上述限制只缩小应用授权，无法抵御已在无沙箱进程内执行的任意本机代码。敏感环境应在可销毁的虚拟机内诊断。

### 3.3 权限与可访问性

普通网页按身份、准确来源、嵌入来源、能力和会话决定设备访问。显示当前使用标识与撤销入口，尊重操作系统拒绝。页面跳转、身份变更或撤销时取消迟到请求。历史 WebRTC 的“允许”不能授予摄像头、麦克风或共享屏幕。用户曾明确拒绝站点的规则保留，需可查看和清除。区分显式拒绝与过去因未验收而默认拒绝。

遵循 [UI-STANDARD](ui-standard/UI-STANDARD.md) 和 [执行规程](ui-standard/ENFORCEMENT.md)。选择项用宿主共享控件，复用现有编辑代理弹窗。网络采用即时保存加变更前复核。无沙箱的最终授权只能由持有窗口的 Core 对话框产生。错误可复制、可重试。检查明暗主题、字号两端、中文输入、焦点回到发起控件、取消无副作用及 macOS 菜单。涉及 UI-SEL-01、UI-FRM-04、UI-BTN-04、UI-DLG-02/04/06/07/10、UI-A11Y-01、UI-FBK-04、UI-SRF-04。沿用现有内容表面边界，警示属于宿主控件，无新增 §9 例外。

<a id="page-tools"></a>

### 3.4 网页开发者工具和查看网页源代码

![工作台网页工具布局比较 V1](tao-browser-chrome-compat/page-tools-v1.drawio.png)

[查看大图](tao-browser-chrome-compat/page-tools-v1.drawio.png) · [可编辑图稿](tao-browser-chrome-compat/page-tools-v1.drawio) · 1220 × 842 设计画布。图中采用 Windows / Linux 键位。A 为保留的独立窗口，B 为优先验证的右侧停靠原型。原生面板的实际界面随捆绑的 Chromium 版本和语言变化。

**图稿的适用范围。** B 原型须在三端分别证明可托管的窗口、缩放、输入法和关闭回收。禁止通过开放调试端口、引入外部前端或重设其他进程的窗口父级实现停靠。源码提供原始响应和当前快照切换。两项选择以 DEC-C07、08 为准。

在 [NavigationBar](../src-tauri/plugins/tao-browser/renderer/NavigationBar.tsx) 的 `bv2-more` 中，紧随「页内查找」增加「开发者工具」和「查看网页源代码」。网页上下文菜单增加「查看网页源代码」和「检查元素」。支持鼠标右键、macOS 辅助点按或 Control+单击、以及可用的 Menu 键或 Shift+F10。保留现有编辑行为。键盘打开菜单时若无可信命中点，只提供打开开发者工具，不猜测元素位置。

| 命令与可见入口 | Windows / Linux | macOS | 生效范围与结果 |
|---|---|---|---|
| `browser.showDevTools` · 更多 → 开发者工具 | Ctrl+Shift+I | ⌘⌥I | 打开当前 CEF 网页关联的 DevTools。已打开则聚焦已有工具，不另建目标。可切换 Elements、Console、Network。 |
| `browser.toggleDevTools` · 开发者工具菜单项的开关提示 | F12 | 系统实际送达的 F12 可用，主入口为 ⌘⌥I | 打开或关闭当前网页的工具。只在工作台拥有焦点时接收，不抢占系统功能键，也不要求用户修改键盘设置。 |
| `browser.inspectElement` · 网页右键 → 检查元素 | 在网页内容上右击 | 辅助点按或 Control+单击 | 打开或聚焦该页工具，Elements 选中鼠标命中元素。跨标签、滚动或缩放后失效的命中点需要重新选择。 |
| `browser.viewSource` · 更多或网页右键 → 查看网页源代码 | Ctrl+U | ⌘⌥U | 打开主文档对应的独立只读源码标签。焦点在子框架也取顶层页面。再次请求同一文档时聚焦既有源码标签。 |
| 源码查找、关闭 | Ctrl+F、Ctrl+W | ⌘F、⌘W | 在源码内查找，Enter / Shift+Enter 前后定位，Esc 先退出组词再关闭查找。关闭源码只影响当前标签。工具窗口自身的关闭操作只关闭工具。 |

快捷键参照 Chromium 158 的 [跨平台命令表](https://github.com/chromium/chromium/blob/158.0.8127.108/chrome/browser/ui/accelerator_table.cc#L147-L156)和 [macOS 命令表](https://github.com/chromium/chromium/blob/158.0.8127.108/chrome/browser/ui/cocoa/accelerators_cocoa.mm#L35-L54)。`ShowDevTools` 的坐标检查与直接打开 Console、交互式元素选择器是不同命令。本次从 DevTools 内切面板，不给尚未接入的面板命令分配无效快捷键。

**输入与菜单归属**

- 复用 `ModuleActionMenu`、宿主菜单组件和平台键位格式化。按钮、菜单与键盘调用同一个命令分发器。快捷键只在前台工作台的活动在线页面上生效，绑定事件发生时的目标。网页画布背后的输入用 textarea 属于网页焦点。地址编辑、宿主查找、可编辑控件的文本操作、组词、AltGr、弹窗和菜单导航优先。终端的 Ctrl+U、编辑器及远程桌面的 F12 保持原义。
- 不注册全局热键。沿用工作台局部快捷键，macOS 本次不新增全局 AppKit 加速键。分别核对系统保留键、现有菜单、宿主 WebView、页面输入和 DevTools 窗口。每次按键只执行一次，拦截已消费命令的重复按下和对应释放。宿主在调试构建中也不能误开 WebView2、WebKitGTK 或 WKWebView 检查器。无法拿到系统按键时保留菜单入口。
- 空标签、仅预览地址、离线 HTML、设置和其他插件不提供网页工具。加载中尚未提交主文档时禁用源码。无有效目标、策略不允许、页面崩溃或模块停用时给出适用的原因和重开入口。已加载文档按已提交来源定位，忽略地址栏尚未提交的输入。触发后切换标签时，迟到结果不抢焦点、不转交给新标签。
- 普通和无痕标签均按自己的身份运行。工具和源码标明所属站点与无痕状态，不含敏感查询参数。普通工具不复用诊断窗口，关闭或锁定时回收本次关联。诊断会话若启用网页工具，必须保留宿主警示与同一临时身份，不能另开无警示窗口或借用普通权限。

**源码阅读。** 在目标标签右侧打开只读标签，显示来源、内容类型、行号、查找、自动换行与复制选中内容。只允许用户主动复制，遵循剪贴板权限。源码中的脚本、链接、样式和图片均作为文本显示。保留缩进和空白。原标签的滚动位置、表单、历史和草稿不变。源码未就绪时可取消，空内容、超限、获取失败和文档已变化分别提示。源码标签不进入历史、最近站点、书签、恢复清单或下载队列。

界面遵循 UI-PLAT-01、UI-MNU-01～06/08～10、UI-TAB-02/03/05/06、UI-KEY-01～05/07、UI-FOC-02/03、UI-SRF-01/02/04/05。保留 Chromium 自有工具表面，宿主菜单、源码标签和错误状态使用 Taomni 的共享控件和翻译。新增入口不改变既有设置示意图 V1 或其已确认的偏好范围。

## 4. 代码落点和运行契约

以下 `P` 代表 `src-tauri/plugins/tao-browser/`，`R` 代表 `src-tauri/src/`，`B` 代表 `src-tauri/crates/taomni-browser-routing/src/`。路径标注“新增”的对象由实施任务创建。

| 当前入口 | 当前行为与改动 |
|---|---|
| `P/renderer/Network.tsx`、`Settings.tsx`、`control.ts` | 当前展示网络模式和固定限制文案。增加实时出口、首次复核、诊断偏好、能力状态和撤销操作。保留独立代理草稿、身份切换和取消。 |
| `P/src/profile.rs`、`store.rs`、`lib.rs` | 复用 Settings、Edit、browser/state 和 browser/edit。现有结构拒绝未知字段，新增本机偏好独立存储，避免旧版无法读 preferences.json。 |
| `R/links/page.rs`、`R/plugin/frontend.rs` | 复用页面激活、窗口和 network.egress 校验。新增可信启动复核，不从页面、URL、普通插件调用或运行时环境读取沙箱开关。 |
| `B/site_permissions.rs`、`B/public_web.rs` | 分离实时传输能力、站点拒绝和设备权限。移除对普通兼容模式的 WebRTC 无条件拒绝，保留未验证模式的拒绝。既有受限目的地策略继续执行。 |
| `P/src/pages/windows/installed.rs`、`P/native/windows/entry.cc`、`engine.cc`、`context.cc` | 当前公网启动要求固定转发器，应用直连也会进入 HTTP 代理。新增明确的原生直连与代理启动契约，协同调整当前仅接受非零转发器端口的双方。 |
| `P/native/windows_renderer.h`、`P/native/engine.cc` | 兼容模式撤出全局接口预占、关闭 QUIC 的全局开关、强制 WebRTC 非代理 UDP 限制及仅适用于固定代理的全域 DNS 封锁。保留 TLS、签名、进程权限和后台服务限制。 |
| `P/src/pages/windows/installed/sockets.rs`、`census.rs`、`security.rs` | 现有监测器会否决 UDP 和非转发器地址。新增按引擎和网络类别的核验，不得以直接删除检测或接受任意 UDP 代替。 |
| `P/src/pages.rs`、`pages/lifecycle.rs`、`session.rs`、`P/native/engine.h` | 区分正常和诊断启动的授权及资源回收。新建平台适配层消费同一版本化契约，原型 helper 不能代替已安装的正式运行链。 |

### 4.1 偏好、IPC 和生效状态

- 新增 `P/src/local_policy.rs`，在插件现有私有数据目录原子写入 `local-policy-v1.json`，与备份白名单中的 `preferences.json` 分离。顶层保存 `schema=1`、`revision` 和唯一的本机偏好 `sandboxPrompt`（`always | askEachLaunch`）。该值不以身份 ID 分组，不通过备份同步到其他设备，不保存无沙箱启动许可。
- 网络确认记录 `acceptedNetworkPolicyVersion` 和 `acceptedRiskClasses` 仍按稳定身份 ID 保存。无痕和诊断不落盘任何身份授权。删除身份时只清理该身份的关联记录，保留本机沙箱偏好。备份恢复后重新复核网络风险。
- 首次读取旧安装缺少该文件时，沙箱采用 `always`，网络确认处于待处理。损坏、未知值或迁移失败不得创建宽松模式。沙箱恢复 `always`，网络保持待确认并提示修复。重置网络不清其他身份、站点数据或应用代理。
- `browser/state` 新增只读 `networkStatus`，返回 `effectiveRoute`、`routeRevision`、`transportPolicy`、`reviewRequired`、`sandboxPreference`、`actualSandbox`、`diagnosticAvailable` 和脱敏原因。实际值来自运行时核验，未启动为 `notRunning`，未能核实为 `unknown`。禁止以保存值填充实际值。
- `browser/edit` 新动作 `setSandboxPrompt` 只能保存 `always | askEachLaunch`，使用本机策略修订号做并发校验。写入成功后通知所有设置窗口刷新。拒绝旧修订的覆盖写入，并使旧偏好下尚未消费的启动授权失效。拟新增 Core 确认流程 `reviewBrowserLaunch`，校验受信窗口、身份、权限、引擎代次及路由版本。确认框由 Core 展示，结果仅供 Core 消费。拒绝客户端传来的 `noSandbox`、任意启动参数、路径和伪造的确认状态。同步模块 API、允许列表、最小 Core 版本、前端类型和未知字段测试。
- Core 内部一次性启动授权绑定 `windowId + identityId + generation + routeRevision + policyRevision + packageDigest + launchId`，含 `normal | diagnostic` 及失效时刻。单次消费，窗口销毁、切身份、超时、升级、路由更新或取消立即作废。授权不进 URL、环境变量、普通事件、日志、备份及网页进程。重复点击只允许一个活动请求，旧回执不得覆盖新状态。
- 网络状态按“待确认 → 停止接纳 → 释放旧路由 → 创建并验证新引擎 → 生效”流转。提交前取消保留原状态。提交后失败进入已阻止，明确指出保存值和失败阶段，提供重试或恢复上次配置。旧连接、下载、共享 Worker 与服务 Worker 不得跨修订复用。不可安全中断的下载先暂停并要求复核续传。

### 4.2 网络执行

1. 在 `P/src/pages` 和 `P/native` 双方新增版本化启动协议，明确 `NativeDirect | NativeProxy | AuthenticatedRelay | Blocked`，附 `chromeDefault | restrictedFixture`、作用域、版本、所有者和代次。旧协议继续要求非零转发端口，禁止用端口 0 暗示直连。协议不匹配时阻止启动并提示升级。
2. 原生直连显式设置并读回 CEF 的 `direct`。无凭据代理优先使用 CEF 受支持的固定 HTTP 或 SOCKS5。认证或适配差异使用已验签宿主的 `taomni-egress-forwarder`，不把口令交给网页。检查代理挑战归属、DNS 解析位置、隐式旁路和无 DIRECT 备选。跟随应用代理时在入场处重读已提交配置。
3. 新直连路径不能丢失旧转发器的目的地址限制。主文档、重定向、子资源、DNS、WebSocket、Worker 和下载先过对应策略。原生解析涉及最终 IP 的限制须在实际连接处强制执行，覆盖多地址、IPv6、重绑定和 IP 字面量。无法验证特定平台的限制时，该能力显示未就绪，禁止仅凭页面 URL 检查放行。必要时保留已验证的受限浏览路径，并明确标示兼容性缺口。
4. 正常兼容模式交由 Blink 安装接口，网页正常调用 `RTCPeerConnection`、数据通道与 `WebTransport`。不修改网站脚本，在顶层、安全子框架、专用与共享 Worker 分别按原生支持情况验收。站点与设备权限独立处理。适用的代理路由失效后阻止新页面，按路由修订撤销原会话，不能利用新的实时连接代替失败的页面请求。
5. 宿主必须能区分代理连接、网页 TCP/QUIC、ICE/STUN/TURN、DNS、路由选址与未知流量。结合引擎事件、进程身份、实际对端和受控服务记录验证。仅凭进程号、UDP 端口或套接字快照无法证明协议。对需要事前拒绝的流量应使用各平台可强制的连接策略，不能在发包后依靠观测宣称已阻止。
6. 独立的受控限制用例保留旧策略，原始拒绝断言继续执行。新增兼容模式的正向收发用例。对同一个代理路由，要求网页无失败回退，同时允许有匹配证据的 WebRTC 通信。未知外连、跨身份套接字复用、未归属流量或观察器丢失事件均不能通过网络验收。

<a id="platform-contract"></a>

### 4.3 三端共用契约与沙箱

1. **产品入口一致。** 三端沿用「网络代理」与「关于 → 诊断」，不增加平台专属默认值。本机共用的范围是同一台设备、同一操作系统用户、同一 Taomni 本地配置中的所有浏览器身份。跨系统用户、跨设备、正式版与 QA 之间不共享偏好或授权。
2. **启动顺序一致。** 校验活动版本、平台包、窗口和身份 → 复核出口变化 → 根据本机偏好作本次沙箱选择 → 绑定不可复用的启动授权 → 建立独立进程与上下文 → 读回实际路由与沙箱状态 → 允许导航。合并相同启动意图，任一复核取消均不得发出新请求。无沙箱诊断始终从空白页开始。
3. **协议行为一致。** 三端都覆盖原生直连、应用代理开关、独立 HTTP 与 SOCKS5、认证适配及失败恢复。普通路径一律恢复 Chromium 的传输接口，不能在某端重新封锁全部 UDP 或用固定 HTTP 转发冒充原生直连。网页出口、WebRTC 选路和设备权限分别验收。每端都运行同环境的 Chrome 对照，记录版本和策略差异。
4. **缺失能力可见。** 平台适配器按签名包和引擎版本返回拟新增的 `capabilities`。按原生直连、代理、WebRTC、WebTransport、设备、沙箱诊断、显示和观测分别报告 `available | unsupported | denied | unknown` 及原因。硬件缺失、用户拒绝、企业限制与实现缺失必须分开。普通沙箱或路由未验证时禁止对应启动。只有某项诊断或设备能力不可用时保留其他已核验功能，不自动降级。显示不可用可以验收错误处理，不能抵扣正向功能验收。
5. **责任边界一致。** Core 负责安装验签、可信窗口、复核及一次性授权。共享路由和插件状态机决定业务语义。平台层只执行、读取和撤销系统状态。按 `launchId`、进程创建标识、身份及路由修订关联证据，禁止用“平台不同”放宽断言。Tauri 的 WebView2、WebKitGTK 或 WKWebView 承载工作台，网页必须由已安装的 CEF 引擎绘制。

| 平台 | 正常路径和适配工作 | 无沙箱诊断验证 |
|---|---|---|
| Windows x64 | 保留 CEF 158 bootstrap、签名库存、Job 生命周期和已选 AppContainer 角色核验。按路由调整原先的单端口核验。结合 ETW 和实际对端核对 TCP、UDP、DNS 与 IPv6 选址。 | 使用独立启动契约，核实该版 bootstrap 能力，记录实际子进程隔离状态。保留包验签、Job 清理和权限最小化。不得把关闭沙箱伪装为 AppContainer 验收成功。 |
| Linux x64 | 通过正式平台适配接入目标引擎，保留 zygote、namespace、seccomp、无新增特权及退出核验。X11、XWayland、原生 Wayland 分别验证窗口。 | 诊断保持非 root，不更改宿主内核设置或系统权限。不支持的发行版显示具体原因。核对独立进程和临时目录回收。 |
| macOS arm64、x64 | 核对主程序及 helper 签名、bundle 身份、沙箱和 AppKit 生命周期。验证系统设备权限及网络对端。 | 仅当已签名的 helper 支持该模式才提供，禁止更改系统信任、禁用系统安全机制或借用普通资料。核对 helper 退出与临时数据清理。 |

普通启动保持 `SafeFlags`、禁止外部透传开关、平台角色核验和沙箱失败即停止。诊断授权仅适用于独立的 CEF 引擎实例，不能影响 Core、Tauri WebView 或其他插件。若 SDK、组织策略或发行签名无法支持，显示不可用及原因，不自动改用其他构建。

诊断进程使用随机的独立用户数据根、缓存、临时身份和权限账本。进程组退出并核实所有者后删除本次资料。异常中断留下的目录以所有者标记和精确路径复核，拒绝符号链接、重解析点及未知目录，清理失败时显示重试并隔离旧目录。下一次启动不能复用残留。提示用户临时目录不保证物理擦除，也不改变操作系统对普通用户可读文件的访问权限。

### 4.4 Windows x64

- **落点与信任。** 在 `P/src/pages/windows/installed.rs`、`installed/{security,census,sockets}.rs`、`P/native/windows/entry.cc` 保留签名包清单、运行时映像、[Job Object](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects) 与子进程角色核验。分别记录标准 AppContainer 和 LPAC 的实际选择，禁止自动互换。按正常与诊断两份独立授权核对启动结果。任务管理器结束、宿主断开或 GPU 进程异常后验证整棵进程树和资料租约。
- **出口。** 将当前单个回环端口的否决逻辑限定在受控转发路径。原生直连或代理分别核对浏览器代绑定套接字、网络服务归属、DNS 与真实对端。用 [ETW](https://learn.microsoft.com/en-us/windows/win32/etw/about-event-tracing) 与受控服务回执核对数据，IPv6 选址后无发送、UDP 实际发送、事件丢失分栏。若观察器缺少权限，单列观测缺口。桌面和引擎仍按普通用户运行。
- **输入与设备。** 分开核对 Windows 10、11、远程桌面及本地显示。验证多显示器 DPI 变化、WebView2 与 OSR 画布间焦点、系统中文输入法一次提交、Alt+F4 和诊断框归属。系统隐私设置拒绝摄像头或麦克风时，显示拒绝来源，恢复后重新申请。GPU 记录 D3D11、实际适配器和首帧，软件结果单列。

### 4.5 Linux x64

- **落点与信任。** 将平台适配接入 `P/src/pages.rs` 的 `Platform`，拟新增 `P/src/pages/linux/`、`P/native/linux/`。参考 [Linux 已签名对照](tao-browser-v2/cef-linux-signed-runs.md) 和 [Iris 验证](tao-browser-v2/cef-linux-iris-dual.md)，复用可提取的进程契约。正式包独立注册并验签，禁止产品依赖 QA 控制器。分别核对 zygote、renderer、GPU、network 与 storage 的 UID、能力、命名空间、[seccomp](https://docs.kernel.org/userspace-api/seccomp_filter.html) 和父子生命周期，检查孤儿、僵尸进程及临时挂载。系统不允许所需隔离时提供明确错误，不能自动改用无沙箱。
- **出口。** 覆盖环境代理与桌面代理冲突、系统解析器代发、IPv4/IPv6、网络接口变更和代理关闭。将进程创建时间、网络命名空间、套接字归属与受控 DNS、代理、QUIC、STUN/TURN 回执关联。只观察主进程或只看某一命名空间不能得出零外连结论。系统采集权限不足时单列缺口。
- **显示与设备。** 同一构建分别记录 X11、XWayland、原生 Wayland 的实际后端、窗口缩放、首帧、输入、遮挡恢复、关闭与重开。覆盖 IBus/Fcitx 可用环境、组合输入和焦点恢复。Wayland 屏幕共享按 [XDG ScreenCast Portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.ScreenCast.html) 与 PipeWire 能力处理选择、取消、撤销和会话关闭。X11 独立验证，禁止静默切换显示后端取得通过。无可用 GPU 时记录设备缺口及软件结果。

### 4.6 macOS arm64 与 x64

- **落点与信任。** 拟新增 `P/src/pages/macos/`、`P/native/macos/`。参考 [AppKit 入口](../qa-ui-auto-tests/native/browser-v2/surface/mac_main.mm)、[Helper](../qa-ui-auto-tests/native/browser-v2/surface/mac_helper.cc) 和 [退出观察器](../qa-ui-auto-tests/native/browser-v2/surface/mac_exit.py)。分别核对实际执行架构、主程序、Framework、各角色 Helper、签名身份、权限声明与 Gatekeeper 结果。转译运行不能代替原生 Intel 或 Apple Silicon 证据。关闭 Chromium 沙箱不改变系统签名或隐私授权。
- **出口与设备。** 系统代理、PAC、网络服务切换和系统解析器均作独立对照，区分系统代发和 CEF 自行发包。由 Helper 归属、受控服务日志和可用系统观测交叉核对。审核实际申请进程的[摄像头](https://developer.apple.com/documentation/bundleresources/information-property-list/nscamerausagedescription)及[麦克风说明](https://developer.apple.com/documentation/bundleresources/information-property-list/nsmicrophoneusagedescription)，验证 TCC 拒绝、撤销及重新授权。屏幕共享核对[系统选择器和共享生命周期](https://developer.apple.com/documentation/screencapturekit)，取消后无采集。
- **窗口与退出。** 按 [macOS 菜单矩阵](../.agents/skills/qa-ui-auto/references/macos-ui-compatibility.md) 覆盖 Retina 缩放、中文输入、原生菜单和窗口按钮。⌘W 只关闭当前目标，⌘Q 走应用退出确认，Esc 先处理组词。核对 AppKit 事件、当前焦点和实际动作只触发一次。正常退出须记录最后一个浏览器关闭、消息循环结束、CEF 关闭、Helper 清零、进程退出码 0 和资料释放。保留退出码 2 的回归判定，不能只检查窗口消失。
- **既有例外。** 仅沿用 [G-CEF-01 已登记的 macOS ANGLE 设备缺口](tao-browser-v2/g-cef-01-review.md#L37)。设备不可用时标记未验证，不单独阻塞发布。该例外不涵盖有能力设备的绘制失败、崩溃、权限、沙箱、网络、退出或其他平台。

<a id="page-tools-engine"></a>

### 4.7 DevTools 及源码的 CEF 实现

**基线与接口选择。** 当前 [page.cc](../src-tauri/plugins/tao-browser/native/page.cc#L24-L38) 以 Alloy、无窗口方式绘制网页，普通弹窗被拒绝，默认上下文菜单被清空。[Workbench](../src-tauri/plugins/tao-browser/renderer/Workbench.tsx#L125-L145) 提前排除 Alt 和 Shift，[PageSurface](../src-tauri/plugins/tao-browser/renderer/PageSurface.tsx) 还会把按键发送给网页。仅添加菜单文案无法让新快捷键或 CEF 命令生效。

| CEF 8127 能力 | 接入约定 |
|---|---|
| [ShowDevTools、HasDevTools、CloseDevTools](https://github.com/chromiumembedded/cef/blob/8127/include/cef_browser.h#L535-L560) | 对目标 `CefBrowser` 的 Host 调用，统一在 CEF UI 线程执行。传专用 `CefClient`。普通打开使用空检查点，右键检查使用经过校验的视口点。重复打开聚焦已存在的工具。 |
| [工具创建机制](https://github.com/chromiumembedded/cef/blob/8127/libcef/browser/chrome/chrome_browser_delegate.cc#L50-L147) | Alloy 网页可以成为被检查对象。该版工具窗口使用 Chrome 风格，明确不支持无窗口渲染。指定父窗口也受原页面是否有外部父窗口约束。工具窗口不得照抄网页的 `SetAsWindowless`。不能把现有 OSR 画布切成两块就当作右侧停靠已实现。 |
| [权限与聚焦](https://github.com/chromiumembedded/cef/blob/8127/libcef/browser/devtools/devtools_window_runner.cc#L10-L55)及[生命周期回调](https://github.com/chromiumembedded/cef/blob/8127/include/cef_life_span_handler.h#L130-L159) | 遵守引擎和组织策略。调用本身无成功返回值。按实际创建、可见及关闭回执更新状态。普通网页弹窗维持现有策略，不能为了显示工具而普遍开放弹窗。 |
| [CefFrame::ViewSource、GetSource](https://github.com/chromiumembedded/cef/blob/8127/include/cef_frame.h#L110-L122) | 前者会将源码写到临时文件并启动系统默认查看器。根据[浏览器进程实现](https://github.com/chromiumembedded/cef/blob/8127/libcef/browser/frame_host_impl.cc#L136-L149)和[渲染进程实现](https://github.com/chromiumembedded/cef/blob/8127/libcef/renderer/frame_impl.cc#L789-L799)，后者经访问器返回文档序列化内容。脚本修改和浏览器补全的节点可能出现，不能据此声称取到了服务器原文。 |

#### 4.7.1 页面命令和目标绑定

1. 在 `P/renderer/NavigationBar.tsx`、`Workbench.tsx`、`TabStrip.tsx`、`PageSurface.tsx` 和 `channel.ts` 接入同一组页面命令，拟提取 `pageTools.ts`。在现有 Alt、Shift 提前返回和 OSR 键盘转发之前做精确匹配，先判组词、可编辑上下文、已消费事件和窗口归属。只处理命中的组合，不改变现有导航、查找或标签快捷键。
2. 扩展 [Rust 报文校验](../src-tauri/plugins/tao-browser/src/session/packets.rs#L136-L146)、`P/src/session.rs`、[C++ 分派](../src-tauri/plugins/tao-browser/native/channel.cc#L181-L191)、`P/native/page.h` 与 `page.cc`。拟新增独立类型 `pageTool`，动作仅限 `showDevTools`、`toggleDevTools`、`closeDevTools`、`inspectElement`、`viewSource`。先协商版本及可用能力，旧引擎隐藏不支持的动作。禁止把脚本、文件路径、任意 URL、协议方法或目标进程号塞进 `text` 字段。
3. 从认证页面通道取得 `hostInstance + generation + windowInstance + surfaceId + identityId + routeRevision`，再由引擎关联真实 Browser、已提交的主文档代次及本次请求 ID。工具动作仅允许可见目标，释放与撤销由生命周期通道执行。不得按当前下标、标签标题或同源地址重新寻找目标。未提交导航、取消、迟到回调、重复序号、宿主更换或失效的页面拒绝操作并给出可重试状态。
4. 网页右键在原窗口触发宿主菜单。依据本次画布矩形、视口版本、设备比例和实际 CEF 视图坐标转换命中点。拒绝越界和过期点。若 CEF 将原点解释为空点，不得误报已检查该元素。取消菜单不导航、不打开工具，不能同时弹出宿主 WebView 的检查菜单。
5. [Session::Tick](../src-tauri/plugins/tao-browser/native/session.cc#L108-L119) 将分派失败作为停止会话的条件。已验证但无法执行的用户命令应返回带请求 ID 的失败状态，保留网页及其他标签。协议损坏、伪造所有者或通道失效仍按原安全契约处理。增加 Rust、C++ 和前端契约测试，区分操作失败及协议错误。

#### 4.7.2 工具生命周期与边界

- 为每个目标 Browser 建立 `closed → opening → open → closing → closed` 状态，失败返回原因和重试入口。创建中重复请求合并。等创建结束后再发第二次焦点或检查请求，防止重入。实际窗口关闭由专用 Client 的 `OnBeforeClose` 确认。单独关闭工具不触发网页关闭或释放网页资料租约。
- 同一个 Browser 内网页前进、后退、刷新时工具继续观察这个 Browser。切换标签不改变工具目标。目标 Browser 被替换、页面关闭、用户锁定、身份或路由撤销、模块升级停用和宿主中断时，取消未完成操作，关闭关联工具与源码视图，最后释放所有者。关闭确认被取消时原页面与工具保持可用。不得把工具的关闭回调当成原页面的关闭回调。
- 保留 [SafeFlags](../src-tauri/plugins/tao-browser/native/engine.cc#L18) 和[进程检查](../src-tauri/plugins/tao-browser/src/pages/windows/installed/census.rs#L326)中对远程调试端口和管道的禁止。只使用随已验签 CEF 包交付的 DevTools 前端。网页、外链、脚本、Agent、通用插件 IPC 不能启动工具、枚举检查对象、读取源码或发送任意 CDP 命令。地址栏不开放 `devtools:`、`chrome-devtools:` 或任意 `view-source:` 导航。
- DevTools 可显示目标页面内容、请求头和站点存储，并能在所检查页面执行用户输入的代码。保留 Chromium 自身的安全提示。不能因此获得 Core、宿主 WebView、Vault、其他身份或系统文件权限。工具发起的额外请求、源映射、外链、文件选择与导出都须核对现有策略。无法绑定到正确出口或权限时拒绝相应操作。禁止隐式访问外部调试服务或上传网页内容。审计仅记录脱敏目标、动作、结果及耗时。

#### 4.7.3 源码的来源、展示和释放

| 视图 | 获取和标注 | 失败处理 |
|---|---|---|
| 当前文档快照 | 用户操作时校验 `GetMainFrame()`、`IsValid()` 和文档代次，调用 `GetSource(CefStringVisitor)`。展示时标明「当前文档快照 · 可能已由脚本修改」。 | 回调前导航、标签销毁或撤销时丢弃结果。超时允许用户重新读取当前文档。禁止通过执行页面脚本读取 DOM。 |
| 页面原始响应（仅双视图方案） | 仅从此次已提交导航的最终主文档取得脚本执行前的 HTML。使用 [GetResourceResponseFilter](https://github.com/chromiumembedded/cef/blob/8127/include/cef_resource_request_handler.h#L143-L155) 与 [CefResponseFilter](https://github.com/chromiumembedded/cef/blob/8127/include/cef_response_filter.h#L48-L92) 在加载时有界旁路复制。保留传给网页的原内容和顺序。界面展示解码后的文本，不承诺压缩数据或 TLS 线上的逐字节副本。 | 无完整响应、超限、编码无法确定、已淘汰、响应不允许留存或不支持的文档类型时显示具体原因。可明确选择当前文档快照，禁止用快照冒充原文。 |

- **请求边界。** 两种方案都不得为了查看源码新发 GET、重放 POST、重新认证、改用其他代理或重定向至外部程序。只取顶层文档。明确区分子框架、重定向中间页、下载、非文本与错误页。按引擎、Browser、导航代次、请求标识及最终提交关联。缓存命中、Service Worker、前进后退恢复等路径须有同一文档的实证，不能按 URL 复用旧结果。
- **内存和取消。** 源码获取不复制请求头、请求体、Cookie、授权字段或子资源。双视图方案仅为允许暂存的文档保留有界内存副本，无痕、诊断和 `no-store` 不做主动响应留存。先以每文档 4 MiB、每引擎 16 MiB 作为拟测预算，按实测峰值校准。达到限额立即丢弃不完整副本，不能中断、修改、限速或重新请求网页。过滤器在 IO 线程不等待 UI。按 BOM、响应字符集及页面编码核对中文、多字节边界和换行。
- **快照限制。** `GetSource` 的访问器接收完整字符串。读回后的大小检查只能限制继续持有和显示的内容，不能约束 CEF 内部首次分配。须单独测试小响应膨胀为大 DOM 的峰值、超时和引擎恢复。取消使待处理请求立即失效并释放自有缓冲。重复打开只保留一个请求。
- **只读呈现。** 拟新增独立 `source` 类型的标签和引擎内只读视图。使用受控的纯文本内容与固定排版，禁用脚本、外链、子资源、表单与递归工具。源码不插入宿主 HTML，也不通过全局事件、常规 JSON、日志或状态快照回传。沿用已认证的绑定通道传送画面、状态、查找和输入。剪贴板只处理本次用户选择，不将源码自动写入系统。标签关闭时释放该视图，原文档被新的跨文档提交替换时撤销关联，旧回调不可更新新标签。
- **清理。** 资料租约释放、进程退出、锁定、切身份及卸载时统一销毁待处理请求、工具关联及已保留内容。无痕结束后检查应用数据目录、系统临时目录和重启恢复结果。普通会话保留浏览器既有缓存规则。核对 DevTools 自身的控制台历史与偏好，不将无痕内容写入普通身份。禁止额外持久化页面源码、控制台内容或网络记录。

#### 4.7.4 三端适配重点

| 平台 | 工具窗口、快捷键和源码验收 |
|---|---|
| Windows x64 | 专用 Client 追踪 DevTools 顶层窗口的实际所属进程、焦点与关闭。验证跨屏 DPI 切换时右击仍命中正确节点。F12 不得打开 WebView2 宿主检查器，Ctrl+U 不得在终端触发浏览器操作。检验工具进程处于原有监管范围，退出后 Job 清空。 |
| Linux x64 | X11、XWayland、原生 Wayland 分测窗口归属、激活请求、分数缩放、按键和关闭。合成器拒绝前置时保留任务栏或窗口列表入口，不能重复创建窗口。覆盖 Fcitx、IBus 与系统快捷键冲突，禁止依靠 X11 句柄重设原生 Wayland 父窗。 |
| macOS arm64、x64 | 区分 Taomni 与 CEF 原生窗口的 AppKit 事件归属。验证辅助点按、⌘⌥I、⌘⌥U、输入法选词、Retina 坐标与首响应者。⌘W、红色关闭按钮仅关闭当前对象，⌘Q 走应用退出流程。核对签名 Helper、所有工具回收和最终退出码。 |

## 5. 开发与验收分工

各任务 ID 使用本增补稿的 C 前缀。前置工作可从 TASK-C01、TASK-C02 的基线采集与平台能力验证开始。

| 任务 | 依赖 | 交付和完成条件 | 追踪 |
|---|---|---|---|
| TASK-C01 偏好与提示 | DEC-C01、04 | 修改 Network、Settings、control、profile 与本机策略存储。网络按身份配置，诊断偏好在「关于」统一设置。完成升级、首次提示、取消、跨窗口同步与失效和可访问性。 | AC-C01、05 · V-C01、06 |
| TASK-C02 出口与监督 | DEC-C02 | Core 与模块共同冻结启动协议，完成原生直连、固定代理、认证适配、DNS 和目的地址保护。先在隔离环境对照 Chrome，再接入正式入口。 | AC-C02、03 · V-C02～04 |
| TASK-C03 网页与设备 | C02 的路由契约 | 修改引擎、渲染器与站点授权，移除普通路径的接口占用。验证真实数据通道、协议协商、设备拒绝与撤销，复测高德和阿里云。 | AC-C03、04 · V-C03～05、08 |
| TASK-C04 沙箱诊断 | DEC-C03、04 及 C01、C02 的授权协议 | 各身份启动时读取同一本机偏好。Core 负责逐次确认和一次性授权，插件负责进程、承载窗口、平台能力探测及清理。确认每次启动和异常退出都不会静默关闭沙箱。 | AC-C05、06 · V-C06～07 |
| TASK-C05 三端集成 | C01～04、06、07 | 通过 `P/src/pages.rs` 的 `Platform` 接入 §4.4～4.7 的系统适配。对主设计 §5.3、TASK-04A～04C、05B/05C、权限和资格矩阵做一致性修改。按 §6.3～6.6 分端交付安装、自动化与真机结果，单独验证发行工作台强退恢复及双版本升级回退，保留历史失败和回滚路径。 | AC-C01～10 · V-C01～14 |
| TASK-C06 DevTools | 现有工作台、C02 的页面绑定与撤销契约 | 在 `P/renderer` 接入菜单、焦点和快捷键。扩展 `P/src/session/packets.rs`、`P/native/channel.cc`、`page.h`，拟新增 `P/native/devtools.cc` 负责 Client、目标和窗口回收。独立验证三端实际 CEF 包中的工具资源、可见窗口、用户交互和网络约束。B 方案只在选择该方向后追加停靠原型。 | AC-C08 · V-C10、12 |
| TASK-C07 查看源码 | 与 C06 共用命令分发和目标绑定，可独立实施 | 拟新增 `P/renderer/SourceTab.tsx`、`P/native/page_source.cc`，负责只读标签、来源识别、数据预算、异步作废和清理。按选定方案接入源码获取逻辑，加载时留存响应的工作依赖 DEC-C08。同步构建清单、签名源文件清单、接口版本和三端用例。 | AC-C09 · V-C11、12 |

<a id="test-cases"></a>

## 6. 验收与回归用例

<a id="case-baseline"></a>

**本次用例复核基于 `feat/browser-v2@09d56900f`。** 与上次网页工具设计基线 `1d339ce7c` 相比，直接改动的 BV2 用例是 `TC-BV2-001` 和 `TC-BV2-WIN-005`。新增的发行验签、强退恢复和双版本回退检查主要在 Rust 测试中。下表区分现有能力和仍需补的端到端验证。

| 当前执行入口 | 已有证据及限制 | 本设计要求 |
|---|---|---|
| [正式声明](../src-tauri/plugins/tao-browser/module.json)与[首发范围](tao-browser-v2/windows-release-candidate.md#L5) | 0.1.0 已声明 `stable`，最低 Core 0.6.15，当前只列 `windows-x86_64`。首发例外见 [G-CEF-01](tao-browser-v2/g-cef-01-review.md#L5)，总门槛仍为 BLOCKED。 | 记录实际包、平台、构建特性和验签结果。声明不代表已签发、安装、启用、支持新策略或三端均可运行。 |
| [受控 QA 工作台](../src-tauri/src/plugin/verify/workbench.rs#L85)与[公网用例](tao-browser-v2/public-workbench.md) | Windows 使用安装快照和编译期固定的 QA 包。原有公网首页及受限 WebTransport 拒绝证据属于旧策略。Linux、macOS 的公网预检未运行已安装 CEF。 | 保留受限组，新增兼容组并独立取证。三端各自校验版本、实际引擎、浏览器策略及网络服务回执。 |
| [发行宿主](../src-tauri/src/plugin/verify/cef_windows_qa/public_release.rs#L109)与[升级回退](../src-tauri/src/plugin/verify/cef_windows_qa/public_release/lifecycle.rs#L58) | [w227、w228](tao-browser-v2/windows-release-candidate.md#L42) 使用临时签名和发行配置，经 Core 页面通道完成强退后重开。历史离线演练验证两版切换。两者均未走完整桌面操作。 | V-C13 从桌面工作台发起，V-C14 从插件管理入口发起。正式目录签名、最终归档以及真实发布后升级证据仍单列。 |

以下 AC 定义验收要求。分端结果以实际构建、执行回执和差距清单为准。对照时记录站点、网络、主版本、企业策略、设备权限和浏览器资料状态。

| 验收 ID | 前置、操作与预期 | 覆盖与证据 |
|---|---|---|
| AC-C01 / V-C01 | 新建、升级已有直连和代理身份，在有后台恢复请求时首次进入。取消后无新 DNS、ICE、页面请求或授权写入。确认后按原身份出口启用兼容模式。重启、换窗口、切身份和无痕复测。 | Vitest + Rust + 三端 native。核对修订、持久化、焦点以及代理、源站、实时服务端记录。 |
| AC-C02 / V-C02 | 系统和环境均配置诱导代理，依次选 none、app 开关和 custom 的 HTTP、SOCKS5。注入错误口令、断网、超时、未知模式，随后修复。 | 对照网页、重定向、DNS、WebSocket、Worker 和下载。直连时诱导端无请求，代理故障时目标没有网页直连，恢复后由用户重试。保留代理凭据隔离。 |
| AC-C03 / V-C03 | 与同平台 Chrome 访问相同可控 HTTPS 服务。先确认 HTTP/3 支持与成功协商，再阻断 UDP 检查网页降级。分别在主页面、严格模式同步 iframe、受支持的 Worker 中使用 WebTransport。 | 直连要求可用环境中的双向字节证据。普通代理的专用 HTTP/3 路径应拒绝且无对目标的额外 UDP。记录协议、ALPN、协商结果和端点。若对照也不能连接，报告环境缺口。 |
| AC-C03 / V-C04 | 使用受控信令、第二个真实对端、STUN 和 TURN。直连、HTTP、SOCKS5 下建立 WebRTC 数据通道并双向收发，分别验证允许的候选路径及代理变更期间的撤销。 | 采集脱敏候选对类型、数据摘要、包数、实际目的端和进程。对照 Chrome 的策略与结果，不能仅以构造器存在或固定 IP 相同判定。检查未知 UDP、跨身份复用和旧路径继续发送。 |
| AC-C04 / V-C05 | 拒绝麦克风时仍可收发数据。分别验证站点和系统的允许、拒绝、撤销、跨源 iframe、切身份和无痕结束。 | 使用受控设备/测试源验证采集指示、有效轨道和停止事件。确认权限不跨来源或身份，拒绝时不采集。不得保存采集内容。 |
| AC-C05 / V-C06 | 新装默认沙箱。身份 A 使用直连，身份 B 使用代理。在 A 窗口开启询问，核对 B 窗口同步更新。分别从 A、B、新建和无痕身份启动引擎。测试取消、普通启动、诊断、重复确认、过期回执、重启及并发修改。 | 每次独立询问，A 的确认不能授权 B。核对实际子进程隔离差异、警示、空白页、独立目录及原身份资料未带入。重置网络、删除 A、重启均保留询问偏好。从 B 恢复始终启用沙箱后，所有身份下次正常启动均不再询问。页面、外链、通用 IPC 均不能授权。 |
| AC-C06 / V-C07 | 在隔离测试机使用可信本地页面。模拟沙箱初始化失败、签名不符、引擎中断、清理失败和升级回退。 | 不自动降级，无普通会话串用。核对进程树退出、旧授权失效、临时目录清理或隔离、用户目录原样保留。诊断未支持的平台显示可解释的禁用状态。 |
| AC-C01～06 / V-C08 | 在同一签名构建复跑工作台、代理、受控拒绝用例和正常浏览公网用例。覆盖多标签、中文输入、下载暂停、切换、重启和关闭。 | 对高德、阿里云核对真实画面及关闭，保留 V8 崩溃检测。20 站逐站核对来源、主文档、像素、租约和进程回收。任何站点失败单列。公网只用正常沙箱，禁止以诊断窗口通过代替。 |
| AC-C07 / V-C09 | 三端分别从已安装并验签的正常插件进入工作台，冷启动、新建两标签、页面点击和滚动、中英文输入、切窗与缩放、关闭一个标签、关闭应用并重开。另起一轮模拟宿主中断。 | 输入结果精确为 `x你好`，无重复提交。非目标标签保持可用。核对平台沙箱、真实首帧、进程归属和回收。正常退出码为 0，中断单列异常原因，释放资料租约，显式恢复后仍启用沙箱。各平台追加 §4.4～4.6 的特有断言。 |
| AC-C08 / V-C10 | 在已安装的正常沙箱中打开具有不同标记的两个网页。从菜单、快捷键及右键依次打开、聚焦、检查和关闭 DevTools。 | 真实 CEF 工具只关联目标页面。Elements 命中对应节点，Console 有该页固定测试消息，Network 能看到受控请求。每个目标至多一个工具窗口，不打开宿主检查器。关闭后原页面仍可操作。 |
| AC-C09 / V-C11 | 对静态中文页、脚本改写页、POST 结果、重定向、无痕、空文档和超大文档用菜单和快捷键查看源码。查找、复制、切换和关闭。 | 只读源码与标注的来源相符。网页操作次数和网络请求计数不增加。源码里的脚本及资源不执行，错误不触发外部程序或临时文件。主页面保持原状态。 |
| AC-C08、09 / V-C12 | 两个窗口、同源的不同标签及两种身份同时使用工具。覆盖页面重载、跳转、切身份、撤销、进程失败、停用和重开。 | 无跨目标数据、过期操作、远程调试监听、额外调试管道或工具残留。正常与无痕分别核对数据、窗口、退出回执及资料租约。三端各完成 §4.7.4，保留已有关窗和沙箱断言。 |
| AC-C10 / V-C13 | 从安装并启用的发行配置工作台进入真实网页。绘制后中断该次隔离宿主，核对失联提示，再由用户重开同一身份和页面。最后正常关页并保持宿主在线。 | 首次与重开后均有实际内容和新请求。旧进程树归零，旧资料锁和本次运行副本安全回收。新宿主与新锁可辨认，偏好原样保留。正常关闭时先等锁释放并确认同一宿主仍为 ready，再关闭宿主。 |
| AC-C10 / V-C14 | 在隔离桌面用两个通过验签的兼容版本完成安装、升级、拒绝不合规降级、拒绝损坏回退包、恢复后显式回退和保留数据卸载。 | 每次核对磁盘活动指针、重启后宿主实际版本、授权边界及身份偏好。失败不切版本、不破坏现有数据，回退后不复用新版本的工具或授权，卸载后保留数据。 |

### 6.1 自动化与手工执行

- 沿用 F-BROWSER-1，涉及插件入口时兼顾 F-Modules-1。保留 `bv2-proxy-mode`、`bv2-proxy-editor`、`bv2-address`。拟新增 `bv2-route-review`、`bv2-sandbox-prompt`、`bv2-diagnostic-warning`、`bv2-diagnostic-stop`、`bv2-devtools`、`bv2-inspect-element`、`bv2-view-source` 和 `bv2-source-tab`。Core 授权窗通过真实受信入口验证，禁止测试直接写入授权值。
- §6.3 计划调整 3 项 Browser、7 项 Native。§6.4 初版新增 6 项 Browser、13 项 Native，初始范围合计 29 个 ID。后续扩展按 §6.4 和 §6.7 的分组执行。关联回归、旧入口修复和独立 Rust 演练另列。V-C08 组合执行已有公网、崩溃、受控拒绝与新增正向用例，不新建重复公网清单。已有限定平台的用例仍在原平台范围内执行。
- 实施时同步 `qa-ui-auto-tests/cases/`、`ci/policy.yaml`、`ci/dependencies.yaml`、`feature-list.md` 及控件目录。窗口与控件映射 UI 规则、操作和可见断言。正常浏览、兼容协议对照与无沙箱诊断分开授权、运行和报告，禁止普通回归套件隐式触发无沙箱或公网。
- 快速检查在仓库根目录运行 `pnpm exec vitest run src-tauri/plugins/tao-browser/renderer`、`pnpm check:refactor`、`pnpm build` 和 `pnpm exec vite build --config src-tauri/plugins/tao-browser/vite.config.ts`。从 `src-tauri/` 运行 `cargo test -p taomni-browser-routing --lib`、`cargo test -p taomni-plugin-tao-browser`、`cargo test --lib links::` 和 `cargo fmt -- --check`。浏览器模拟仅检查设置、提示与状态机。
- 真实验证按 [QA 工作流手册](../qa-ui-auto-tests/ci/README.md) 使用匹配的 `com.taomni.app.qa` Release、已验签模块、独立资料和平台 WebDriver，单机串行。每端准备同主版本 Chrome、可验证的 HTTPS/H3 服务、校准过的 UDP 监听器、受控代理、STUN/TURN 对端及明确授权的测试设备。先做协议和记录器正对照，再进行零流量断言。公网另需显式选择并按[工作台用例说明](tao-browser-v2/public-workbench.md)配置签名快照。避免第三方公共 STUN、非受控媒体和用户真实凭据。

### 6.2 三端执行顺序

| 平台 | 真实环境与操作 | 状态 |
|---|---|---|
| Windows | WebView2、x64 CEF 和已验签包。受控工作台与发行配置分开运行。分别核对 Job、子进程令牌、端点、正常退出和强退恢复。Windows 10、11 单列。 | 已有 Windows 11 发行宿主演练，新增工作台场景待验 |
| Linux | 使用 WebKitGTK 桌面、对应 CEF 与签名包，分别在 X11、XWayland 和原生 Wayland 跑主流程。核对沙箱、可见输入、网络命名空间、进程退出和资源恢复。 | 当前发行清单不含此平台。保留现有可运行项目，安装版待集成 |
| macOS | 在可用的 arm64 和 x64 平台用 WKWebView 宿主、签名 helper 和真实系统权限。核对菜单退出、焦点、设备撤销、端点归属、消息循环结束和资料清理。 | 当前发行清单不含此平台。保留现有可运行项目，安装版待集成 |

三端目标均包含 V-C01～14。按平台实际具备的签名宿主、桌面和授权分别选择。先验证设置和提示，再跑正常沙箱主路径、失败恢复和受控协议对照。公网另行授权。最后在可销毁的测试环境中独立验证诊断。结束时仅清理本次测试资料、临时服务和临时权限。缺少前置条件的项目必须单列为未执行或环境缺口。

<a id="existing-cases"></a>

### 6.3 现有 Browser 与 Native 用例的调整

以下按 `09d56900f` 的 [cases 目录](../qa-ui-auto-tests/cases/)、断言实现与 CI 注册逐项复核。分组行按实际用例 ID 计数。Browser 使用真实前端和模拟宿主检查用户操作、显示及状态变更。Native 必须经过桌面入口、IPC、磁盘和平台进程。仅有 Browser 结果不能证明网络出口、系统权限或沙箱生效。

| 现有用例 | 当前模式与范围 | 实施时修改的步骤和保留的断言 |
|---|---|---|
| [TC-BV2-018](../qa-ui-auto-tests/cases/TC-BV2-018-settings-plugin.testcase.yaml) | Browser | 保留模块不可用、启停、六个设置页、身份选择和无痕草稿。未取得资格的预览仍显示 `G-CEF-01`。在「关于」增加默认启用沙箱、询问范围、能力未知和不可用原因。切身份时网络状态变化，共用偏好不变。新增核对空白和受限预览的更多菜单，不能误开宿主开发者工具或产生源码。 |
| [TC-BV2-021](../qa-ui-auto-tests/cases/TC-BV2-021-proxy-editor.testcase.yaml) | **仅 Browser** | 保留键盘选项、草稿取消后恢复、保存和两次重置确认。补充已保存与生效值分开、应用代理关闭、失败阻止、重试、切换期间禁用及复核取消后状态还原。离线预览保留资格提示。实际连接由 COMPAT-002 验证。 |
| [TC-UIC-DLG-bv2-proxy-editor](../qa-ui-auto-tests/cases/TC-UIC-DLG-bv2-proxy-editor.testcase.yaml) | Browser | 从 [UI 注册表](../qa-ui-auto-tests/fixtures/ui-contract-registry.yaml) 更新并再生成。覆盖编辑、复核嵌套时的焦点、Esc、错误文案和窄窗。新弹窗按实际承载层登记，原生授权框单独做 Native 验证。 |
| [TC-BV2-WIN-004](../qa-ui-auto-tests/cases/TC-BV2-WIN-004-host-job-recovery.testcase.yaml) | Native · Windows · Rust 测试进程 | 保留第 8 步 `assert_windows_browser_host: jobs` 的双页失联、Job、票据、转发和终止回执检查。在 [REQUIRED](../.agents/skills/qa-ui-auto/scripts/qa_ui_auto/fixtures/browser_windows_host.py#L20) 原 13 项上增加下方 3 项恢复检查，逐个核验 `host-jobs.json`。此处 `cef=false`，实际工具回收和发行宿主强退分别交给 COMPAT-011、012。 |
| [TC-BV2-WIN-005](../qa-ui-auto-tests/cases/TC-BV2-WIN-005-installed-workbench.testcase.yaml) | Native · Windows · 已安装 QA 工作台 | 从设置启用并打开，保留原有 8 个 `assert_windows_workbench` 阶段及桌面重启。新出口复核必须在首个请求之前完成。核对真正生效的策略、双标签共享租约和重启后的新租约。系统输入仍精确为 `x你好`。工具开关与失焦复测放入 COMPAT-009，不改变本例的请求、画面和标签计数。 |
| [TC-BV2-WIN-006](../qa-ui-auto-tests/cases/TC-BV2-WIN-006-installed-routes.testcase.yaml)、[TC-BV2-WIN-007](../qa-ui-auto-tests/cases/TC-BV2-WIN-007-installed-https.testcase.yaml) | Native · Windows | `browser_windows_network` 显式绑定已验签 QA 的 `restrictedFixture`，核对实际策略。006 保留直连、代理切换、网络失败、受限接口和无意外外连。007 保留 TLS 直连与隧道、两个 Worker 和同步安全 iframe 在两条路径上的六项 WebTransport 拒绝检查、零 UDP 以及临时信任恢复。兼容模式另测，禁止把原有断言改为“允许或拒绝都通过”。 |
| [TC-BV2-PUBLIC-001](../qa-ui-auto-tests/cases/TC-BV2-PUBLIC-001-public-workbench.testcase.yaml)、[TC-BV2-PUBLIC-002](../qa-ui-auto-tests/cases/TC-BV2-PUBLIC-002-amap-renderer.testcase.yaml)、[TC-BV2-PUBLIC-003](../qa-ui-auto-tests/cases/TC-BV2-PUBLIC-003-aliyun-renderer.testcase.yaml) | Native · 三端 | 在 `reset_db + browser_public` 下从界面处理首次出口提示，确认正常沙箱与 `chromeDefault` 后再导航。保留 20 站逐站验证和高德、阿里云各自独立冷启动。原有 `assert_browser_public` 站点、关闭、完成和 `assert_no_runtime_errors` 均保留。额外核对渲染进程未重启，V8 未因全局属性冲突退出。 |

**Windows 现有断言的维护细节**

- WIN-004 的 [恢复单测](../src-tauri/plugins/tao-browser/src/pages/windows/installed/runtime/recovery/tests.rs) 增补点名 `vetoes_running_image_and_an_open_or_replaced_owner`、`rejects_foreign_marker_paths_and_nonempty_profiles`，以及[进程复查](../src-tauri/plugins/tao-browser/src/pages/windows/installed/runtime/recovery/processes.rs#L82)的 `retiring_process_requires_a_complete_census_after_access_denied`。保留运行中映像、占用或被替换的锁、硬链接、非空目录和外来标记的拒绝断言。仅进程查询遇到拒绝访问时重取快照，持续拒绝或其他错误均须停止回收。上限 630 ms 是当前重试等待总和，不作为性能指标。
- WIN-005 的 [工作台观察器](../.agents/skills/qa-ui-auto/scripts/qa_ui_auto/fixtures/browser_windows_workbench.py#L193) 已核对 `data/.cef-owner` 的文件身份。按当前步骤 13、18、20、23、24、26、37、39 保留 `first → second → restored → navigation → input → closed → reopened → finished`。首个标签取得锁，同一身份第二页、切回、导航与输入期间锁不变。返回第一页无第二次 GET。两次末页关闭均等到锁消失，重启后用新的文件身份和新 GET 证明重新取得租约。不得通过读取锁内随机值代替文件身份检查。增加步骤后重排 verification 索引，保留阶段名和 `workbench-<phase>.json`。

**关联回归维持原边界。** 以下已有断言随改动选跑，未重复计入调整或新增数量。

| 用例 | 现有范围 | 保护的行为及证据边界 |
|---|---|---|
| [TC-BV2-001](../qa-ui-auto-tests/cases/TC-BV2-001-legacy-inventory.testcase.yaml) | Native · `reset_db + browser_residue` | 已增强。未签名同名残留即使声明 stable、`network.egress`、`browser/openPage`，首次发现及重启后也只能成为禁用占位。核对第 3、7 步和三个种子文件的摘要，无前端、宿主、授权或新运行文件。有效签名包的安装、升级和回退另测。 |
| `TC-BV2-007`、`TC-FILE-OPEN-009`、`TC-FILE-OPEN-010`、`TC-BV2-AGENT-OFF-001` | 007、010 为 Browser + Native，009 为 Native，Agent 残留仅 Windows、Linux Native | 复测离线 HTML 禁网、脚本限制、外链确认、禁用插件无 Agent 授权和无新增监听。DevTools 与源码不得改变这些路径。 |
| [TC-UIC-041-core-proxy-editing](../qa-ui-auto-tests/cases/TC-UIC-041-core-proxy-editing.testcase.yaml)、`TC-MODULES-019` | Browser + Native | 保留应用代理无效端口的行内提示、取消与重开、模块下载出口独立。macOS 单列错误提示与焦点。以上用例不证明网页代理或 WebRTC 选路。 |
| `TC-BV2-004`、`TC-BV2-008`、`TC-BV2-LINK-001`、`TC-BV2-APP-PROXY-001` | 前三项 Browser + Native，末项 Browser | 应用代理与模块配置隔离、离线 HTML 设置、外链偏好、应用代理读取失败和重试。外链不得绕过首次确认。 |
| `TC-BV2-009`、`TC-BV2-027`、`TC-BV2-APP-PROXY-002`、`TC-BV2-UPGRADE-001`、`TC-BV2-UPGRADE-002` | 前两项有 Browser，五项 Native 限 Windows、Linux | Core-only、禁用调用、凭据重启与锁定、早期版本及无痕迁移。不把旧数据迁移用例计为现有 V2 出口策略升级。macOS 的 V2 迁移、凭据和启动授权由新增用例 001、002、006 另验，仍不能宣称上述旧用例已在 macOS 通过。 |
| `TC-BV2-WIN-001`、`TC-BV2-WIN-002`、`TC-BV2-WIN-003`、`TC-BV2-010`、`TC-BV2-011`、`TC-BV2-SDK-001`、`TC-BV2-012` | Native，前三项 Windows，中间三项 Linux，末项按 surface 能力 | 保留签名、沙箱角色、离屏绘制、启动退出及安装回退对照。012 的像素和输入探针不等同于三端已安装工作台的系统输入、IME 和回收。 |

**地址草稿跨窗移交。** [TC-BV2-DRAFT-002](../qa-ui-auto-tests/cases/TC-BV2-DRAFT-002-address-round-trip.testcase.yaml) 已注册 Browser 和 Windows、Linux、macOS Native。[历史失败](tao-browser-v2/windows-release-candidate.md#L11)发生在 CEF 启动前。当前用例从设置启用模块并进入工作台，保留双草稿、固定标签、跨窗往返、焦点和零导航检查。Native 仍需实际安装和单页移交回执，工作台整窗分离、COMPAT-008 和 011 均不抵扣。

[旧实施计划](tao-browser-v2/implementation.md#L461) 里的 `TC-BV2-019`、`TC-BV2-020`、`TC-BV2-022` 尚无对应 YAML，`TC-BV2-021` 也尚无 Native 模式。实施时将 05A 的身份隔离、05B/05C 的真实出口、04A 的窗口要求分别映射至下节 001、002、008，回填原任务卡。其余旧需求仍需独立核对，不能凭规划编号认定已覆盖。

<a id="new-cases"></a>

### 6.4 新增 Browser 与 Native 用例

当前共注册 38 个独立的 COMPAT 用例，其中 Browser 7 个、Native 31 个。Native 包括 001～027、030、033～035。009 在独立窗口和停靠原型中分别验证，同一个 ID 只计一次。对应的 [CI 选择规则](../qa-ui-auto-tests/ci/policy.yaml)和[测试依赖](../qa-ui-auto-tests/ci/dependencies.yaml)按 ID 注册。用例的执行结果以对应平台、提交和包的回执为准。每行独立成例，文件路径为 `qa-ui-auto-tests/cases/<ID>-<短名>.testcase.yaml`。两组均覆盖 Windows、Linux、macOS。统一用 `reset_db`，声明 `F-BROWSER-1`，涉及插件生命周期时加 `F-Modules-1`。每条用例把操作、可观察结果和清理分别映射到需求步骤，保留 `assert_no_runtime_errors`。故障注入单独校验预期错误和恢复，不屏蔽意外崩溃。

#### Browser · 7 项

沿用 [模块预览](../src/stubs/modulePreview.ts)，补充可控的能力、修订变化、延时和错误回执。用真实设置页与工作台控件驱动。模拟宿主能返回待确认或已结束等状态，不得产生真实授权。受信桌面对话框内的系统键鼠、关闭和确认由 Native 完成。

| 拟新增 ID 与短名 | 追踪 | 操作和可见结果 |
|---|---|---|
| `TC-BV2-COMPAT-UI-001` · route-review | V-C01、02 | 新旧身份分别选直连、跟随应用和独立代理。核对网页出口、WebRTC 可能绕过网页代理的风险提示和受影响标签。取消后保留原状态，保存中连点仅提交一次。切身份或代理修订改变后忽略迟到回执。无痕退出再开仍待确认。 |
| `TC-BV2-COMPAT-UI-002` · sandbox-preference | V-C06、07 | 从「关于 → 诊断」保存每次询问，切换身份、重置网络、模拟另一窗口修改和写入失败。显示范围、下次生效、待确认和冲突恢复。检查键盘操作、失焦恢复及取消不创建会话。保存内容不含一次性授权。 |
| `TC-BV2-COMPAT-UI-003` · site-capabilities | V-C03～05 | 对照直接和代理出口、设备不可用、站点拒绝、系统拒绝与撤销。区分数据通道、摄像头、麦克风、共享屏幕和协议协商状态。切来源后旧提示撤销，拒绝设备不把数据通道显示为已禁用。 |
| `TC-BV2-COMPAT-UI-004` · diagnostic-window | V-C06、07、09 | 并列展示普通与临时诊断窗口状态。切标签、缩窄窗口、尝试全屏及跨窗移动，警示和结束入口保持可见。结束时防重复提交，清理失败可重试，完成后焦点回原窗口。普通标签和身份不受影响。 |
| `TC-BV2-COMPAT-UI-005` · developer-tools | V-C10、12 | 两个标签模拟不同工具状态，操作更多菜单、页面右键、键盘菜单和快捷键。核对窗口归属、无效坐标、可用性、创建中防重、打开失败重试及关闭后焦点。组词、编辑、弹窗、非网页窗口及迟到回执不能误触发。 |
| `TC-BV2-COMPAT-UI-006` · source-tab | V-C11、12 | 用绑定的模拟页面事件验证只读标签位置、来源文字、重复打开、查找、换行、取消、空内容、超限、重试和回到原网页。切换身份或导航后旧结果失效。检查最近访问、书签、历史及地址草稿均不变。 |
| `TC-BV2-COMPAT-UI-007` · browser-rail | TC-BROWSER-001、COMPAT-014～016 | 先确认未安装时不存在入口。启用后核对左栏顺序，通过键盘、鼠标和菜单重入同一标签，切换文件管理器后恢复草稿和文档。检查取消编辑后的地址、标签数量和导航次数。 |

六项均在明暗主题、最小和最大字号下检查可达性。在 `ui_standard` 中逐步绑定 §3.3、§3.4 的规则与断言。选择及表单覆盖 UI-SEL-01、UI-FRM-04，弹窗覆盖 UI-DLG-02/04/06/07/10，异步按钮、反馈、键盘和内容表面覆盖 UI-BTN-04、UI-FBK-04、UI-A11Y-01、UI-SRF-04。网页工具另核对菜单键位、焦点与标签所有权。模拟结果只证明界面逻辑。

#### Native · 13 项

每项的目标为 `modes: [native]` 和 `native_platforms: [Windows, Linux, macOS]`。001～011 的公共前置拟新增 `browser_compat_installed`，校验签名安装快照、模块与 Core 版本，提供隔离资料和真实工作台。012、013 从空资料和独立的发行包输入开始，禁止复用预装的受控快照。表中另列拟新增 fixture。平台探针按 §4.4～4.7 采集。每轮使用唯一标识区分启动、站点请求和旧连接。

| 拟新增 ID 与短名 | 追踪与额外 fixture | 从安装版入口执行的动作和判据 |
|---|---|---|
| `TC-BV2-COMPAT-001` · policy-migration | V-C01 · `browser_compat_upgrade` | 用经核对的旧策略 V2 包创建直连和代理身份，Windows 以 0.1.0 为基线。没有对应旧包的平台单列迁移缺口。另做全新安装、无痕和备份恢复。升级后分别从恢复页、外链和普通入口触发复核。先取消，核对无新请求及无确认写入，再确认、重启和切身份。保留原代理引用，损坏数据进入待处理。 |
| `TC-BV2-COMPAT-002` · route-enforcement | V-C02 · `browser_compat_routes` | 从设置编辑直连、跟随应用开关和独立 HTTP、SOCKS5。对照系统与环境诱导代理，检查认证、Vault 锁定和重启。访问重定向、WebSocket、Worker 与下载，切路由后暂停并显式续传。核对 DNS、最终 IPv4/IPv6、禁止目标和旧连接清零。代理拒绝、错误口令和断网均无网页直连，修复后可重试。 |
| `TC-BV2-COMPAT-003` · transport-h3 | V-C03 · `browser_compat_routes`、`browser_compat_h3` | 受控 HTTPS 页面、同步安全 iframe 和受支持的 Worker 与同环境 Chrome 对照。验证 QUIC、HTTP/3 协商及 WebTransport 双向数据。阻断 UDP 后网页沿原路降级。普通代理下核对原生错误且无额外直发。无效 TLS 证书始终拒绝。 |
| `TC-BV2-COMPAT-004` · rtc-paths | V-C04 · `browser_compat_routes`、`browser_compat_rtc` | 受控第二对端、STUN、TURN 分别验证可用候选和中继路径。直连与两类代理下比对候选对、双向数据和实际对端。切换或撤销时旧通道停止，禁止未知 UDP 或跨身份复用。不得强求代理下 WebRTC 必须绕行。 |
| `TC-BV2-COMPAT-005` · device-consent | V-C05 · `browser_compat_rtc`、`browser_compat_devices` | 以授权测试源验证顶层与跨源页面、系统拒绝与恢复、站点撤权、屏幕选择取消、切身份和无痕退出。检查实际轨道、采集指示和停止事件。设备拒绝后独立数据通道仍可通信。无真实授权或设备则单列缺口。 |
| `TC-BV2-COMPAT-006` · launch-consent | V-C06 · `browser_compat_diagnostic` | 两个窗口、两个身份和无痕共用询问偏好。使用真实受信对话框分别取消、正常启动和单次诊断。检查重复点击、过期、窗口关闭及外链无法授权。核对普通进程沙箱、诊断进程实际状态、持续警示、全新空白资料、无原凭据和逐次确认。 |
| `TC-BV2-COMPAT-007` · cleanup-recovery | V-C07 · `browser_compat_diagnostic`、`browser_compat_upgrade` | 分别模拟签名失败、沙箱不可用、意外退出和临时目录占用。验证启动拒绝、无降级、旧授权作废、进程清零、隔离残留和释放后重试。升级、回退、重开后原身份完整，诊断不复用旧资料。 |
| `TC-BV2-COMPAT-008` · installed-lifecycle | V-C09 · `browser_compat_desktop` | 用系统输入完成双标签、点击、滚动、精确中文组合、焦点切换、变更缩放、单页关闭、正常退出及重开。继承 WIN-005 的同身份共享、末页释放与重启换锁断言，另测不同身份和无痕不可串用。注入受控宿主中断，检查首帧、内容、角色、退出和显式恢复。三端按各自的租约凭据观察，发行配置交给 012。 |
| `TC-BV2-COMPAT-009` · native-devtools | V-C10 · `browser_compat_desktop`、`browser_compat_tools` | 以系统键鼠和真实菜单在 A 页打开工具，切换 Elements、Console、Network。对照 A 的节点、固定日志及一次受控请求。移动、缩放和滚动后检查指定按钮，再切 B 验证目标隔离。重复打开聚焦，F12 切换或原生关闭仅影响所属工具。核对进程归属、实际窗口与页面仍可输入。 |
| `TC-BV2-COMPAT-010` · native-source | V-C11 · `browser_compat_tools`、`browser_compat_routes` | 在直连及代理下访问原文含标记 A、加载后改成 B 的页面。主文档与子框架设不同标记。快照须显示 B。双视图另核对原始响应 A，单视图检查无主动留存和无原文标签，验证 UTF-8、中文旧编码、压缩、分块、缓存、POST、超限和跳转期间取消。源码内的测试脚本不运行，网络计数不增加。核对选中复制、关闭、无临时文件或外部程序。 |
| `TC-BV2-COMPAT-011` · tools-isolation | V-C12 · `browser_compat_tools`、`browser_compat_desktop` | 两窗口、普通和无痕、同地址不同内容，注入延迟后关闭原页、换身份、切代理、锁定及停用。检查无残留工具、源码、旧回执、跨窗授权或外部调试接口。模拟工具创建失败，要求原网页和相邻标签继续可用。另测宿主中断后显式重开、原页面权限与 Agent 禁用保持不变。 |
| `TC-BV2-COMPAT-012` · release-host-recovery | V-C13 · `browser_compat_release`、`browser_compat_interruption` | 仅显式授权公网时执行。经隔离桌面安装验签，启用后从设置打开插件。先确认回环地址被拒绝，再从地址栏访问获准的 HTTPS 首页。绘制后中断本次宿主，检查旧进程树清空、页面失联及无自动重连。显式重开同一身份，核对新进程、新租约、再次绘制及偏好不变。末页关闭后按下方顺序核对释放。 |
| `TC-BV2-COMPAT-013` · release-package-rollback | V-C14 · `browser_compat_release`、`browser_compat_version_pair` | 从插件管理入口安装 A、新建第二身份、升级 B、重启。普通降级到 A 被拒绝。仅在本次可销毁版本树中模拟回退目标损坏，核对拒绝及 B 仍可用。恢复已验证的 A 后显式回退，重启核对实际版本与权限。卸载时选择保留数据，检查版本、运行目录和入口移除，偏好保留。此例不导航。 |

**012 和 013 的独立前置。** 使用与选定平台及源提交匹配的发行配置包。记录目录来源、签名来源、归档摘要和运行清单。采用测试密钥时仅允许隔离 QA 构建按固定包身份验签，须单独证明正式信任链拒绝测试签名。缺少桌面安装入口、相应签名包或授权时记录未执行。禁止把测试公钥写入正式配置或让普通 IPC 绕过验签。

- **012 强退与正常关页分栏。** 仅终止已核实属于本轮的插件宿主及受管子进程，桌面保持运行。Windows 参照[发行恢复测试](../src-tauri/src/plugin/verify/cef_windows_qa/public_release.rs#L187)使用必应中文首页或同等获准站点，记录实际来源、有效内容及两次独立请求。强退后由产品回收旧锁和已核实副本，不由测试脚本代删。正常关页须先取得页面关闭回执，再等 CEF 终止回执、进程检查与资料锁释放。Windows 沿用当前测试的 15 秒等待上限，随后核对 `hostInstance` 未变、`engine=ready`，最后才停止宿主。超时即失败，不能以强退清理补成通过。
- **013 双版本与权限。** 两个版本均须与当前 Core 兼容。离线演练的 0.1.0 → 0.1.1 → 0.1.0 仅为历史测试输入。每一步从磁盘重读 `active.json` 并通过桌面设置核对宿主实际版本和身份偏好。无迁移时比较偏好原始字节，存在迁移时按明确的迁移契约双向核对。不得自动授予旧控制包联网权限。单独记录是否使用真实已发布的前版和发行目录。

拟新增 `browser_compat_tools` 在隔离环境提供带文档代次的合成页面、可控响应延迟、固定 DOM、日志和请求计数。先在关闭工具的同一构建记录正常导航基线。打开工具后的测试只主动产生一次有标识的业务请求。另对源码查看前后独立计数，避免把工具网络面板刷新误判成源码重新加载。仅在隔离桌面以合成数据验证复制。清理前核实剪贴板仍由本次测试写入，禁止覆盖用户后续操作。取证限固定测试标记、脱敏窗口、计数和摘要，不保存真实用户源码、请求头或 Console 内容。

诊断 fixture 只能由独立选择启用，使用可销毁环境与可信本地页面。禁止把公网、个人资料或普通跑批带入诊断。拒绝路径在正常回归中也要验证。即使诊断能力不可用，普通模式的失败关闭、重新打开和回收仍必须执行。授权框不得由预置答案、环境开关或直接注入 IPC 跳过。

<a id="platform-evidence"></a>

### 6.5 分端验收清单与实施交接

三端各自提交一组 Browser、普通 Native、受控限制、独立诊断和公网结果。每端都要逐项说明 V-C01～14 的执行结果或缺口。涉及系统差异的项目按下表逐个环境复测，报告实际执行的系统、架构和显示后端。缺少平台适配与缺少测试设备分开报告。

| 分端复测 | 重点用例 | 需要看到的证据 |
|---|---|---|
| Windows 10、11 x64 | 002～004、006～008，WIN-004～007 | ETW 事件无丢失，区分 IPv6 选址与实际数据包。对照进程创建标识、Job、AppContainer 角色及对端记录。检查本地与远程桌面焦点、跨屏 DPI、D3D11 首帧、中文组合、Alt+F4 和关闭后 Job 清空。托管 Windows 镜像不能代替未运行的客户端版本。 |
| Linux x64 的 X11、XWayland、Wayland | 002～008，`TC-BV2-010` 至 `TC-BV2-012` 及 SDK-001 按原支持范围 | Xvfb 结果单列。三种后端各自保留窗口证据、输入法、分数缩放、GPU 或软件首帧、崩溃重开和退出。核对网络命名空间与实际服务回执、各角色权限及僵尸进程。原生 Wayland 另测 Portal 选择、撤销和 PipeWire 流结束。 |
| macOS Apple Silicon、Intel 原生 | 001～008，每种架构独立报告 | 核对实际运行架构、签名及 Helper、系统代理与 TCC。验证 Retina、系统输入法、原生菜单、⌘W、⌘Q 和系统窗口按钮分别作用于预期目标。保留消息循环结束至退出码与 Helper 清零的连续记录。退出码 2 仍失败。仅 §4.6 已登记的 ANGLE 设备缺口可单独标为不阻塞。 |
| 每端的受控协议与公网 | 003、004，PUBLIC-001～003 | 将真实双向收发、代理拒绝、受限策略拒绝和站点可用性分开出结论。受控站点保留协议、请求与收发摘要。公网保留逐站画面、主文档、异常和释放记录。不能从页面打开推断 WebRTC 或 HTTP/3 已生效。 |
| 每端的开发者工具与源码 | UI-005、UI-006，009～011 | 分别保存菜单可用性、系统按键投递、原生工具窗口归属、目标节点、源码类型、合成标记、网络次数与回收结果。按 §4.7.4 分环境验证。普通浏览公网用例不主动打开工具。 |
| 每端的发行配置 | 012、013 | Windows 先校验发行清单与实际宿主，保留旧锁回收和双版本握手证据。Linux、macOS 需各自具备可验签平台产物、进程监管和资料锁探针后验证，不能用 Windows 归档或站点预检替代。 |

表中纯数字和 UI 序号使用 `TC-BV2-COMPAT-` 前缀，其余简写以 `TC-BV2-` 为前缀。实际受限策略的既有拒绝用例限 Windows。Linux 与 macOS 在 003、004 中增加同服务的独立受限对照轮次，先读回 `restrictedFixture` 再验证接口拒绝和无额外发包。对照组和正常组使用不同进程及资料，分别出具结果。测试策略只能由已验签的隔离 QA 包提供。

**测试实现与执行责任**

1. **TASK-C01、C03、C04、C06、C07 的前端实施者**补齐预览数据、稳定控件和 §6.3～6.4 的 Browser 步骤。复用 `click`、`press`、`wait_for`、`assert_attribute`、`assert_focus_on`。每个 UI 规则关联实际步骤和预期，新增控件时重新生成 [testid 目录](../.agents/skills/qa-ui-auto/references/testid-catalog.md)。
2. **TASK-C02～07 的 Core、插件及平台实施者**在 [QA fixtures](../.agents/skills/qa-ui-auto/scripts/qa_ui_auto/fixtures/) 和 [Native 支持目录](../qa-ui-auto-tests/native/browser-v2/) 补服务、探针和清理。保留 `assert_windows_browser_host`、`assert_windows_workbench`、`assert_windows_network`、`assert_browser_public`，拟补 `assert_browser_route`、`assert_browser_transport`、`assert_browser_consent`、`assert_browser_lifecycle`、`assert_browser_devtools`、`assert_browser_source`、`assert_browser_release_recovery`、`assert_browser_release_version`，使用独立可核对的进程、文件和服务证据。若平台自动化暂不能操作系统授权或 IME，按 §6 的相同步骤做真机补验，记录用户动作、前后状态和失败原因，保留自动化缺口。
3. **TASK-C05 集成者**在实现同一变更内同步 [policy](../qa-ui-auto-tests/ci/policy.yaml)、[dependencies](../qa-ui-auto-tests/ci/dependencies.yaml) 和 [feature-list](../qa-ui-auto-tests/feature-list.md)，注册精确 ID、平台、fixture、签名包与显式选择条件。执行[开发契约、目录审计与选择计划](../.agents/skills/qa-ui-auto/SKILL.md#development-time-case-contract)，核对变更和计划。本文只交付设计，未改动运行行为，现阶段不在可执行目录放入空用例。
4. **平台验证者**按能力分组。在 [Platforms 工作流](../.github/workflows/qa-ui-auto-platforms.yml) 选择 `platforms=linux,windows,macos`、`modes=browser,native`、`native_release=true`。命令行选择计划对应 `--native-release`。该参数选择 QA 桌面构建。`windows-cef-release` 是插件宿主的独立编译配置，两者分别核对。按 [Linux 桌面矩阵](../qa-ui-auto-tests/ci/README.md#L517) 选择环境，补齐实际后端。macOS 分别选择 `macos-15` 和 `macos-15-intel` 并核实架构。执行受影响用例及 Browser、Native 的 `ui-contract` 和 `crash-regression`。公网须按 [public-workbench](tao-browser-v2/public-workbench.md) 单独授权并使用匹配快照。现有 [Linux、macOS 公网预检](tao-browser-v2/public-workbench.md#L43) 报告 `nativeCasesExecuted=0`，只提供站点可达性信息。
5. **交付证据**按平台、架构、显示后端、用例、模式和策略分开保存到 `qa-ui-auto-report/`。比对 `selection.json`、`ci-summary.json`、各分片的 `summary.json` 和 `runner_receipt.json`。记录源码 SHA、用例摘要、系统与 runner、包摘要、CEF/Chrome 版本、实际路由、脱敏对端、沙箱、进程回收、截图和结果路径。分别列出通过、失败、跳过、未执行与能力缺口。保留原失败与修复后同条件复跑结果，禁止用预检、计划或其他平台的成功补齐缺项。

<a id="release-checks"></a>

### 6.6 发行配置专项检查

以下是现有代码级检查与桌面用例的对应关系。带 `#[ignore]` 的演练需要单独选择，普通 `cargo test` 和工作流选择计划都不能证明已执行。按包摘要和源版本保留各层结果，避免把一次宿主演练重复记成多项 UI 通过。

| 入口 | 保留或补充的断言 | 关联用例 |
|---|---|---|
| [Core 包准入](../src-tauri/src/plugin/verify/package.rs#L348)与[签名工具](../scripts/plugin-package/src/browser.rs#L106) | 保留 `browser_candidate_rejects_extra_commands_permissions_and_backup_paths`、`browser_promotion_requires_trusted_declaration_and_exact_capabilities`。旧 provisional 控制包没有联网权限。页面工具沿用绑定通道，禁止额外开放通用调试命令。 | TC-BV2-001、COMPAT-011、013 |
| [运行清单](../src-tauri/crates/taomni-browser-routing/src/windows_release.rs)与[安装路径](../src-tauri/plugins/tao-browser/src/pages/windows/installed.rs#L35) | 当前 Windows 构建校验 236 项运行文件、240 项签名前文件和归档内额外的 SHA256SUMS。修改 CEF 客户端或工具资源后重算并复核签名工具与 Core 的受信清单，补缺件、错摘要、错平台、旧宿主和 QA 端口拒绝。不可只沿用历史摘要。 | COMPAT-009～013 |
| [受控引擎中断](../src-tauri/plugins/tao-browser/src/pages/windows/installed/qualification/interruption.rs#L85)与[恢复逻辑](../src-tauri/plugins/tao-browser/src/pages/windows/installed/runtime/recovery.rs#L211) | `interrupted_host_reopens` 要求 `windows-cef-local-qualification`。保留活跃进程、错误代次及未知文件阻止回收的反例。核对运行副本、资料锁和用户文件相互独立。重开必须有新内容。 | WIN-004、COMPAT-007、008、012 |
| [发行配置打包](../scripts/plugin-package/src/browser.rs#L125)与[安装和页面通道演练](../src-tauri/src/plugin/verify/cef_windows_qa/public_release.rs#L79) | `browser_stable_package`、`browser_release_install` 先验签安装。另行授权公网后才选择 `browser_release_public`、`browser_release_recovers_installed_host`。保留回环拒绝、实际渲染、终止和释放回执。 | COMPAT-012 |
| [双版本演练](../src-tauri/src/plugin/verify/cef_windows_qa/public_release/lifecycle.rs#L58) | `browser_upgrade_rehearsal` 准备两份隔离包，`browser_release_upgrade_rollback` 核验宿主握手、设置、活动指针及损坏回退目标。桌面例另验用户操作、错误反馈、重启和卸载。 | COMPAT-013 |

**实施顺序。** 先跑现有不联网的界面与契约基线，再选择受控安装、发行包离线升级、公网和独立诊断。保留 `TC-BV2-001`、WIN-004、WIN-005 等原有 fixture 和阶段顺序。新增例使用独立能力与输入，避免给既有 fixture 的固定 ID 和步骤检查放宽条件。失败报告保留源版本、包身份、用例阶段、平台和脱敏结果，禁止记录锁内随机值、签名密钥及用户网页内容。

### 6.7 普通浏览器能力回归

以下新增编号沿用 `TC-BV2-COMPAT-` 前缀。014～016 另覆盖左边栏、光标、Markdown、链接、历史和重新进入，019 是单独的中继对照。工作流按二进制能力分组，单机串行执行。各组分别校验源提交、临时 QA 签名、Core 接受的包摘要和每个用例的执行回执。相同 SDK 的受限对照不能证明发行路径可用。

| 组 | 编号 | 可观察的验收结果 |
|---|---|---|
| stock | 020 | 两个真实 WebGL 上下文分别完成着色、读回和滚动重绘。核验最终页面像素与独立 GPU 进程。记录 WARP、虚拟设备和硬件类型，硬件专项仍要求真实硬件。 |
| stock | 010（仅 Linux）、033、034、035 | Linux 的 010 使用原厂 SDK 核对同一身份下的真实 HTTP 缓存。临时比较版 SDK 使用独立的缓存目录规则。第二次加载必须命中首次响应，服务端只收到一次 GET。其他两端的 010 仍使用 controlled 组。 普通 SDK 和发行路径的出口配置，无测试专用 UDP 目标放行。核对直接访问、本地地址、指定 HTTP 和 SOCKS5、拒绝和恢复、Chrome 对照、HTTP/3、WebTransport、ICE、TURN 和数据通道。035 在直连、HTTP 代理、SOCKS5 代理下各与同环境 Chrome 比较 HTTP/3 和 WebTransport、常规 ICE 和仅 TURN 三种场景，另外拒绝两类代理连接并核对无网页直连。保留 003、004 的受限对照。 |
| controlled | 021、022、023、024 | 逐页处理站点对话框、离开确认、源站认证、系统文件选择和取消、地址变化、收藏与新标签。地址、站点凭据和选择的文件只交给原目标。 |
| controlled | 025、030 | 用实际桌面输入选词、复制、粘贴、剪切、切换焦点和操作链接菜单，观察真实系统剪贴板和请求次数。验证连续历史导航、单一渲染进程丢失、相邻页存活和显式重开。 |
| media | 026 | 在隔离桌面的两个本地 WebRTC 对端之间发送受控音视频。逐段检查音视频收发增量、音频采样和解码帧。拒绝共享后会议继续，重新选择共享后切回摄像头，最后结束全部轨道和连接。保留 005、017、018 的权限、播放、录制和分项撤销断言。 |
| media | 027 | 两个 WebRTC 对端分别使用独立凭据走受控 TURN。核对选中中继、双向转发、录制回放、共享和退出。026 保留无 ICE 服务器的直连检查。Windows 合成设备包使用桌面 AppContainer 网络，签名和身份仍限 QA。 |

CEF 158 的视频指示是网页级聚合状态。两个视频来源并存时，工作台分别显示摄像头与屏幕的授权和停止入口，并注明无法区分当前视频来源。聚合信号不产生单设备启动回执或会话记忆。网页的轨道事件只能作为受控场景证据。撤销后若无法在原有期限内从原生侧确认停止，关闭对应网页。物理设备缺席只影响真机检查，不能代替受控媒体证据。

### 6.8 执行与失败归因

- Windows 可单独选择 `windows-contracts` 和 `windows-2025`。用 MSVC 编译真实数据管道，验证大帧积压时的反向命令、分片、断开、取消和写入超时。再用本地回环套接字校准 ETW 观察器。该任务不启动桌面、安装证书或签名。回执只计入管道测试和观察器校准，033～035 仍须在验签桌面上核对实际对端、路由和进程归属。
- 普通 HTTP/3 GET 在 Ubuntu 22.04 单独运行 `linux-public-h3`，在 Windows 或 macOS 单独运行 `public-h3`。每次指定一台 Runner，只选择 [TC-BV2-PUBLIC-004](../qa-ui-auto-tests/cases/TC-BV2-PUBLIC-004-trusted-http3-get.testcase.yaml)。在独立桌面使用匹配的 QA Release Core、验签插件和同版本 Chrome。两个独立本地页面分别通过 HTTPS 读取 jsDelivr 上固定版本的公开许可证。禁止携带凭据、重定向、执行远端脚本、修改证书信任或强制 QUIC。
- 两端各自要求 HTTP 200、正文长度和摘要匹配、真实网络传输及 Resource Timing 报告 `h3`。Tao Browser 还需保留签名进程树核验、沙箱和退出回执。Linux 另须验证独立 TAP 的双向 QUIC 计数。Windows 和 macOS 单列缺少独立包计数的限制，只以实际 GET 和平台进程回执证明普通请求协商结果，不计为完成包级验证。只收到 Alt-Svc、受控 WebTransport CONNECT 成功、临时 CA 下普通 GET 回落或仅 Chrome 通过都不能计作该项通过。该用例不替代 003 的代理拒绝和 UDP 阻断验证。

- 网页弹框、源站认证和媒体选择器关闭时，宿主必须收到页面输入框的真实焦点变化。Enter 或 Escape 在弹框内按下、在网页上松开时，网页不接收这次孤立的松键。021、022 分别检查提交后原页焦点、连接存活和关闭回执，005、017 继续检查设备选择和媒体轨道。
- macOS 进程清单允许重新采样在枚举后已关闭或改作其他用途的描述符。每次重新检查整份清单。仅原生网络服务可以持有全空闲、无端点的 TCP 控制块。监听、不可核验的活动连接和代理外网页连接仍触发拒绝。记录明确的错误分类，避免把窗口、网络和进程拒绝混在一起。
- 033、034 在一次性 macOS runner 注入自动代理前核对当前服务，保存原始代理字典并拒绝已有自动代理配置。清理时核对所属服务和本次 URL，使用 [SystemConfiguration 偏好事务](https://github.com/apple-oss-distributions/configd/blob/main/scutil.tproj/commands.c)移除测试地址并还原开关。逐项复核系统读回及原始字典，清理失败单独保留。此设置不用于开发机或用户设备。
- 同一组需同时核对测试选择、实际执行、包身份和原始回执。旧包问题保留在原记录中。替代测试须明确平台、构建和用例，取消已失去用途的运行或排队任务。缺失物理设备可以单独标记未验证，合成媒体、真实授权回调、异常退出和协议收发仍需分别核验。

## 7. 回退与交付

- 工具能力可独立回退。先停止接纳工具请求，销毁待处理请求和当前源码，关闭工具窗口并核对回执，再切换签名版本。旧模块继续原在线浏览流程，不启用外部查看器、宿主调试功能或调试端口。

- 兼容路径出现回归时按平台撤销可用性，停止新连接并提示影响。恢复旧受限引擎前先释放现有进程与资料租约。不得静默切到另一出口、关闭沙箱、丢弃代理凭据或恢复已撤销权限。
- 旧版本忽略独立的新本机偏好文件，保留原有 `preferences.json` 和代理配置。回退时撤销所有待消费的授权、清理诊断资料。再次升级遇到新的策略版本必须重新提示。
- 本次兼容改进的分端验收要求正常沙箱、真实直连与代理、站点权限和回收证据分别齐备。诊断不可用的原因单列。缺少正式安装签名、网络约束或平台能力时保留原资格状态。不得根据本文或界面截图宣告已发布。
