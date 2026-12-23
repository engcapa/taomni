# 浏览器模块：三平台托管验收

本轮起点为 `feature/browser-security-p1` 的 `fa20bd43ee007ae0854bf7b9a9bfdfa0841bc3ce`。下列每次观察都绑定各自 SHA 和 attempt，不沿用旧提交的绿色结果。未取得原始 runner receipt 的条目不算执行成功。

## 第一轮：完整既定范围

[QA UI Auto Platforms 51205577067，attempt 1](https://github.com/engcapa/taomni/actions/runs/51205577067/attempts/1)，`workflow_dispatch`。按 1,357 份已注册用例、F-BROWSER-1 控件声明、15 个 V 的映射以及 CI 依赖图选出 84 个唯一 ID。包含全部 68 个已登记的 TC-BROWSER、Mobile 远控、签名 Mail、身份与控件契约、以及实际打开本地网页的文件入口。不按 runner 的 browser 模式泛选其他功能。TC-BROWSER-062 的前置 TC-BROWSER-021 已在集合内。使用显式 SHA、exact cases、三平台、两模式、自动分片和隔离的 native release QA 运行时；不发布问题或产品版本。

| 主机 | browser 计划 / YAML 不适用 | native 计划 / YAML 不适用 |
|---|---:|---:|
| Linux | 50 / 34 | 60 / 24 |
| Windows | 50 / 34 | 61 / 23 |
| macOS | 50 / 34 | 52 / 32 |

GitHub 的实际 selection 产物与本地规划逐项一致：15 个分片，323 个适用条目、181 个按模式或平台声明不适用，零政策缺口；所有用例摘要、源码及 runner 指纹、构建与平台身份一致。**此处只是计划。**

### 已取得的原始证据（2026-12-23 00:25 UTC）

- Linux/browser 的原始 summary 与 runner receipt 符合该 SHA：50 项实际执行，45 通过、5 失败。TC-BROWSER-037/038/039 的保存位置引用了未声明的夹具；TC-BROWSER-042 在 Markdown 文档显示后直接等待浏览器，没有点击所描述的普通链接；TC-UIC-DLG-browser-retire-identity 的破坏性确认框打开后未取到默认取消按钮焦点。失败保留，不以其他主机或后续版本替代。
- [Linux 原生构建](https://github.com/engcapa/taomni/actions/runs/51205577067/job/158160262503)被仓库自己的 Rust 格式门禁阻断：57 个非 vendor workspace 包中有 19 个文件不符合格式。相同命令在原 SHA 本地报告完全相同的文件。修复只使用标准 rustfmt，并将格式化后超过 800 行的三个浏览器测试模块按职责拆分；34 个原测试函数体逐个保持相同。`vendor/` 和格式阈值不改。
- [Linux 移动依赖契约](https://github.com/engcapa/taomni/actions/runs/51205577067/job/158160263181)停在 Vitest，并非 Rust 用例执行结果：飞书适配器的自定义代理面板把父表单草稿交给异步持久化队列，快速切换模式后丢失主机编辑。本地复现原断言 6 过 / 1 败。由父表单同步持有编辑，仍只在显式保存时提交；增加快速切换和不同字段同时编辑的回归。TC-MOBILE-004 的原有 43 个步骤保留，新增真入口切换、保存、重开和适配器不联网的断言。该单独的受影响保护用例不计入上述首轮 84 个。
- 其他分片、修复后的原生运行及最终固定 SHA 均需各自回执；不将截图、静态检查或一次通过标记为任一 AC 的整体通过。D6 的原生能力限制仍见[实现状态](implementation-status.md)。

### 后续取证及修复（截至 00:35 UTC）

- 首轮 Windows/browser 的 50 项也全部实际执行，45 过、5 败；失败 ID 与 Linux/browser 完全相同。这些是两套独立主机回执。
- [macOS 原生构建](https://github.com/engcapa/taomni/actions/runs/51205577067/job/158160262863)实际编译报 E0609：WKWebView 的路由状态已由 lease 表示，读取旧的 `configured` 字段无法编译。就绪现在要求持有 lease 且没有被阻断；显式直连也需要 lease。macOS 单测验证未配置、显式直连、开始阻断、撤销 lease 四个边界；不可在 Linux 上声称运行过此 macOS 单测。
- [macOS/browser](https://github.com/engcapa/taomni/actions/runs/51205577067/job/158160265665)及[macOS 签名 Mail 构建前置](https://github.com/engcapa/taomni/actions/runs/51205577067/job/158160407283)均未获分配 runner，GitHub 注释证实是 hosted macOS ARM64 容量限制。不能把取消算成 case 执行。后续选择该 workflow 已支持的 macOS 15 Intel，仍要求实际 WKWebView/浏览器回执，并记录架构差别。
- 修正 TC-BROWSER-037/038/039 中由 chooser 和独立观察器引用的全部下载位置，来自已声明的 `browser_site` 每用例独有目录。取消后的不存在性、原件和编号副本以及大小、SHA 均保留。Browser runner 判读公开投影，只有支持的 native runner 才能证明实际落盘。
- TC-BROWSER-042 新增对源 Markdown 中真实链接的可见性和点击；保留规范化主机、拒绝重复、活动身份与标签断言，并确认地址和未打开系统浏览器。身份停用/删除的影响审查现以单次状态变更挂载可操作的取消按钮，不会在异步准备期间将焦点交给禁用按钮；提交仍要求最新修订和影响令牌。
- [Linux 修复回归 51208908938/1](https://github.com/engcapa/taomni/actions/runs/51208908938/attempts/1)固定 `5defada0f7954ef96713e98bf021f91cc806c76c`，选 4 个相关 ID（5 个适用条目）。TC-MOBILE-004 的 browser 真实回执在第 51 步失败：输入控件的当前 value 已是预期的 `qa-adapter-route.invalid`，但用例读取的是该 input 元素的文本节点。两处均改为各平台已实现的精确实时 value 断言；保持保存前与重开后的相同预期值，未缩小范围。原始失败不算通过。

## 第二轮：完整范围与本地预览回归

[QA UI Auto Platforms 51210300039，attempt 1](https://github.com/engcapa/taomni/actions/runs/51210300039/attempts/1) 固定在 `59e86ed3770421784c6388ba3dfa7483b20a3624`。在原 84 个 ID 之外，纳入实际受第一轮产品修复影响的 TC-MOBILE-004，共 85 个。GitHub selection 与本地逐项吻合：Linux browser 51 / native 61、Windows 51 / 62、macOS Intel 51 / 53，总共 329 个适用条目及 181 个声明不适用；没有范围或政策缺口。这仍是计划数字。macOS 原生编译、浏览器及 Mail 构建均已分配到真实 Intel runner；是否通过以各自回执为准。

本地完整相关前端单测一开始为 50 文件、459 过 / 2 败。两败位于本轮基线就已存在、此前未改动的本地 HTML 保存测试：成功保存后，测试在重新加载尚未结束时点击禁用按钮，随后未消费的模拟失败流入下一例。第二例单独运行通过，两例联跑均可复现失败。现在用可控的重新加载 Promise 验证按钮忙碌、重复点击不能二次写入，明确等按钮再次可用才执行下一次会遭遇冲突的保存。保留冲突提示、不重载、保留脏草稿、返回入口等断言。重新运行同一组 50 个文件，461/461 通过。TC-BROWSER-008 继续从产品的 HTML 编辑/保存入口覆盖该流程。两项 Rust 小包实际 7+29 项单测通过；Linux 完整 `cargo check --locked --lib --tests` 通过。上述结果不替代任何远程平台执行或原生 SDK 能力验收。

### 首轮终态与有效出口同意

- 首轮 51205577067/1 最终为 failure：核对官方 `ci-summary`、各分片、runner receipt 及用例内容后，实际 100 项，其中 90 过、10 败；另 223 个应运行条目未执行，181 个按注册声明不适用。Windows 原生构建虽成功，却没有 Windows 原生用例回执。三平台 native 合计 173、macOS/browser 50 均不算通过。
- [本地 HTML 入口定向运行 51212057559/1](https://github.com/engcapa/taomni/actions/runs/51212057559/attempts/1) 绑定 `ce94222965fe2afffdbf18e2e86d86122a2f0c15`，仅选择 TC-BROWSER-008 与 TC-FILE-OPEN-005。两项 Linux/browser 均有匹配 SHA 的通过回执，官方摘要核对一致（2/2，0 跳过）；不能充当其他 SHA 或其他平台验收。
- 第二轮 QA02 的 Linux 与 Windows/browser 均为 51 实跑、50 过 / 1 败。TC-BROWSER-037、038、042、停用身份焦点、以及 TC-MOBILE-004 这次均有通过回执；TC-BROWSER-039 通过旧的保存位置步骤后，在第 20 步未见出口同意框。失败 DOM 记录为已完成的下载。
- 查明两个独立问题：初始直连切到未启用全局代理的“跟随应用”实际仍是直连，不能作为不同出口；此外，两个真实的首选项写入口没有使旧下载的出口同意失效。新增两个本地复现先在真正不同的回环端点上观察到未保持暂停。修复将设置面板、挂载的首选项修改、浏览器网络修改的预览实现统一，并在已确认的全局配置变动时更新各自身份的传输；拒绝或陈旧配置不更改传输，后台身份的文件名不广播到当前窗口。该实现不声称模拟原生网络流量。
- TC-BROWSER-039 在原有 29 个步骤前段加入独立保存、重开并精确读取本用例控制的回环主机/端口，再对暂停任务切到另一条出口。保留原来的每一步及所有拒绝、焦点、每任务同意、字节数与散列断言；未增加固定延时。

### macOS 浏览器回执与布局同步

第二轮同一固定 SHA 的 macOS Intel/browser 收到全部 51 项真实回执：49 通过，2 失败。TC-BROWSER-039 第 20 步与 Linux/Windows 相同；三平台 browser 合计 149 过、4 败，均非性能忽略项。另一个是仅 macOS 出现的 TC-BROWSER-068 第 11 步：Playwright trace 记录从 1540×880 调整至 640×360 后即读取紧凑标志，得到上一帧的 false；同一失败的 640×360 截图与随附 HTML 显示键位未操作，真实按钮已是 `data-compact="true"`，且标签已消失。用例在缩小、恢复后分别等待按钮真实布局状态，再独立验证精确属性、名称、点击面积、键盘切换及焦点恢复，保留原有全部 27 步和 V-14 的检查；不使用固定延时。此变更是用例同步修复，不代表新的固定 SHA 已实际通过。

[三个宿主上的出口相关定向复验 51213810007/1](https://github.com/engcapa/taomni/actions/runs/51213810007/attempts/1) 绑定 `52975437ccb033c5ab1aa605c3168613db23fa3e`，计划 6 个 ID × 3 个 browser 宿主；这份定向计划不代替任何原生验收。

### 原生 Linux 首个真实分片

[QA01 原生前置回归，51208908938/1](https://github.com/engcapa/taomni/actions/runs/51208908938/attempts/1) 已终态失败。修正后的 Linux 运行时构建成功，签名 Mail 包已实际安装、启用；4 个适用原生用例全部进入 UI，但 0 通过：TC-BROWSER-012 第 12 步找不到 Quick Connect、TC-MOBILE-004 第 51 步用文本节点读取输入框（后续版本已改用真实值）、TC-BROWSER-033 第 12 步与 TC-MOBILE-021 第 13 步的同一真实移动服务请求超时。

- **签名 Mail：**复核失败 DOM 和产品设置，Home 侧栏已打开，隔离资料默认关闭可选 Quick Connect 工具栏。原用例未执行“视图 → Quick Connect 工具栏”这个动作。新用例先验证初始隐藏，再用现有菜单动词执行一次：Linux/Windows 走可见渲染器菜单，macOS 通过真正的 AppKit NSMenu。随后真正输入本轮服务资料，原来的安装、启用、连接、收信、选中邮件、不自动打开链接等步骤均保留；不通过写 localStorage 或直接调用连接处理器构造结果。
- **移动远控：**两条真实回执均完成授权配对、能力查询和屏幕捕获默认拒绝；随后未收到认证的“打开受控浏览器”结果，进程仍在且诊断 UI 也未及时响应。没有放开权限、改为系统浏览器、降低断言或延长网络超时。QA 专用应用记录固定阶段名，不记录网址、设备、配对数据或凭据；受控请求只提交一次，超时绝不重开。这是为后续实跑定位的诊断，不是已修复或已通过的声明。
- [QA04 出口定向](https://github.com/engcapa/taomni/actions/runs/51213810007/attempts/1) 在三平台均为 6/6、合计 18/18；[QA05 macOS 布局定向](https://github.com/engcapa/taomni/actions/runs/51214352875/attempts/1) 为 1/1。均核对正式摘要、固定版本及完整行为步骤。[QA05 全量候选](https://github.com/engcapa/taomni/actions/runs/51215661703/attempts/1) 的正式 selection 与 85 个登记 ID、329 个适用条目、181 个声明不适用逐项一致；实际进行中的分片不算通过。

### QA05 全量终态与 Intel OCR 前置

[51215661703/1](https://github.com/engcapa/taomni/actions/runs/51215661703/attempts/1) 是固定 `6362568f8ca0bd5e7cc4f03f9e62d279c47379ad` 的失败运行。官方汇总与分片区分如下；不把 fixture 跳过或没有 runner 回执计成通过。

|模式|Linux|Windows|macOS Intel|
|---|---|---|---|
|browser|51 过 / 51 计划|51 过 / 51 计划|51 过 / 51 计划|
|native|22 过、38 败、1 跳 / 61 计划|34 过、28 败 / 62 计划|0 执行 / 53 计划|

另有 181 个由登记声明排除的组合。Linux TC-BROWSER-066 在既有环境中无法确认其所需的已受限沙箱，未执行；不能人为降低主机隔离条件。Ubuntu 24.04 WebKitGTK 的多个失败在 tauri-driver 标准错误中明确记录了 bwrap 的 UID 映射遭拒，随即未能启动 dbus-proxy，WebDriver 的会话终止只是后果。这里不禁用沙箱或改写主机安全策略，也不声称所有原生失败同源。

四个 macOS 原生执行 job 的 OCR 前置停在相同的 SHA-256 校验；签名 Mail 和原生应用构建成功不等于任何用例运行。固定的 micromamba 2.10.0-0 macOS Intel 可执行文件与仓库旧摘要不符。经[上游固定发布](https://github.com/mamba-org/micromamba-releases/releases/tag/2.10.0-0)资产元数据、随附摘要及下载字节三方一致核验，修正该二进制的固定摘要。仍使用原 Intel OCR 包、英语与简体中文模型和执行验证；失败时不执行下载内容、不导出路径。下一次真实 macOS 回执产生之前仍计 0。

### 原生关闭披露面板与备份恢复前置

QA05 的 Linux 和 Windows 都出现两处独立的用例入口/观察问题。TC-BROWSER-063 的失败 DOM 中 `details` 已折叠，但原生布局读数仍让一个内部事实行看起来可见。现在从当前文档单次读取存在性和可见性：闭合披露只渲染第一个直接 summary，嵌套情况也必须满足每一层。查询失联不能作为“隐藏”或“已移除”的证据。TC-BROWSER-063 的全部 33 步未变。

TC-BROWSER-049 的恢复检查已找到正确归档和浏览器成员，但当前 Vault 为空；“看见主页”不是“已设置主密码”。用例改从普通设置的安全分组创建本次隔离 Vault，确认由 empty 变成 unlocked；先验证错误的当前密码不能暂存恢复，再以正确密码确认并等待真实重启和恢复身份。没有调用内部命令、注入 Vault 或改变加密/授权判定。定向 hosted 结果在收到实际回执前仍为待执行。

QA05 Windows/native 的 TC-BROWSER-056 第 15 步取得旧计数 1、057 第 13 步与 058 第 13 步取得未挂载值；同一失败现场保存的完整 DOM 已分别变为预期的 0、1、3。三条用例在实际 IPC/渲染完成时等待准确的声明属性，再保留独立的原值断言；仍核对拒绝、撤销、未允许时不能删除及真实执行结果。不延长超时，不重试点击。TC-BROWSER-046 的第一次修复只将切换目标收紧为实际 main 窗口。两个回执 handle 确实不同；失败现场的主窗口已回到 Settings。移动唯一组后不能假定主窗口仍有普通浏览器工具栏。为验证另一个身份的后台真实页，现在保留主窗口的一张普通标签，通过真实标签菜单仅将加载完毕的页移到分离窗，再确认两窗及其各自的控件。该修复不代表 TC-BROWSER-004 的关闭源窗口问题已经解决。

### Linux 受保护进程启动与可恢复桌面

QA05 Ubuntu 24.04 的独立应用标准错误明确记录 WebKit 启动 D-Bus 代理时 bwrap 的 UID 映射遭拒；在 SDK 沙箱偏好仍为 true 时，嵌入式进程会直接中止，网页阻断和网页成功都不能从单一偏好位推出。Taomni 首次真正请求建站点视图时，在新的、同一可执行文件的有界子进程中以临时 WebContext 打开固定无脚本、无外部资源的文档，并校验原生完成事件、标题、受保护设置及子进程的专用回执。不向资格进程传递 URL、站点资料或凭据。不在该设备上重配 AppArmor、提升权限或禁用沙箱。

只有完成受保护启动且实际站点上下文仍报告启用才计为可用；已明确禁用的 SDK 标志仍走既有、仅限普通 owner 的人工复核。异常退出、超时、证据缺失或不一致没有继续/外部打开/重放入口。桌面可查看原有资料。此结论仅指一次本机引擎启动，不能证明站点间进程隔离、DNS 实际出口或所有 WebRTC 通道。

新增 TC-BROWSER-077（Linux/native，V-13）：通过真实地址栏请求受控站点，独立 GTK 测量须和实际 UI 以及来源请求计数同时匹配。健康宿主须正好 1 个真实请求；受限或系统明确拒绝启动须为 0，且仍有活跃的 owner。资格工具缺失、未知崩溃或测量不一致均失败，不会自动选一个容易通过的结果。85 个 ID 的既有运行没有这个新增回归；新完整计划为 86 个 ID，不从先前运行移植证明。此时尚未收到新用例的托管回执。

### QA06 的真实签名 Mail / 移动入口回执

[51266392765/1](https://github.com/engcapa/taomni/actions/runs/51266392765/attempts/1) 固定在 `ad2532d42e62265a1e7b50b617a63871b325b9e1`。Linux/native 四项均启动，共 112 步：TC-MOBILE-004 通过；TC-BROWSER-012、033、TC-MOBILE-021 失败。签名安装、启用、从实际菜单打开 Quick Connect、连接、接收和选中消息均已到达。第 24 步失败现场显示 HTML 阅读器与真实的纯文本切换按钮；可控服务器确实同时提供 HTML、纯文本两个 MIME 部分，产品默认 HTML。TC-BROWSER-012 现在先在默认阅读器独立验证无浏览器标签和无浏览器工作区，然后用真实按钮切换并保留原有的正文、无标签及无导航断言。不点击消息链接，不把安装、收信或构建结果当成整个用例通过。

两项远控在已鉴权、不同隔离窗口 actor 建立并设置好布局后，均记录到提交受控导航，但没有收到 Core 已接受导航的固定阶段回执。没有放宽目标范围或改用外部浏览器；需要新版本实际回执才能判断进一步原因。独立的 TC-MOBILE-004 通过不能替代它们。

### Windows 的正常重启与持久数据证据

QA05 的 TC-BROWSER-010 确实访问了测试服务；首次检查记录持久与会话标记均存在。用户确认退出后，第二次检查两者均不存在。附件中的 `native-application-restarts.jsonl` 同时记录：Windows 所等候的进程列表为空、用时 0 秒。驱动在 UI 消失后会强制释放自己的进程树，因此旧回执不能证明 WebView2 已正常关闭，也不能区分存储错误和未完成的写回。

正常站点重启测试在用户关闭窗口之前只读取自有驱动树下、可执行路径精确匹配的 QA 应用及其直属 WebView2 引擎进程，持有只读同步句柄。真实 UI 的确认后必须收到全部正常退出回执，才能释放旧驱动、在相同隔离资料中重新启动。复用 PID、非预期程序、未知退出状态、崩溃或超时均失败。没有读取、复制、注入或延长任何 Cookie；仍须通过原始服务端“持久保留、会话消失”的精确断言。此项是测试前置修复，是否还有产品持久化缺陷需实跑确定。[微软的 WebView2 生命周期](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/process-related-events)和 [Windows 进程退出语义](https://learn.microsoft.com/en-us/windows/win32/procthread/terminating-a-process)描述了窗口关闭和原生资源退出的区别。

[QA08 的已返回分片](https://github.com/engcapa/taomni/actions/runs/51268626704/attempts/1) 在固定 `01526a5e007fb3b5dfacf9d6416d8ee23edfeb20` 上显示：Windows 与 Ubuntu 24.04 均真实通过 TC-BROWSER-063 的 33 步。两者的 TC-BROWSER-049 则已通过错误授权被拒、有效授权及真实恢复重启，随后均在第 21 步失败。失败 DOM 显示新进程正确锁定了当前 Vault，且未填口令时确认按钮禁用。fixture 只导入普通浏览器设置，不含 Vault。用例现从这个真实解锁框提交先前专为本测试设定的现有口令，再访问已恢复身份。不修改锁定策略、不替用户跳过解锁或通过后台注入资料。其他平台及最终固定 SHA 仍需实跑。

### 当前固定候选的验收范围

完整登记包含 86 个 ID、330 个适用组合和 186 个由平台或模式声明排除的组合。下次自动执行 84 个 ID、321 个适用组合。TC-FILE-OPEN-009/010 的 9 个原有适用组合含有主动跨令牌/伪造授权消息的复现动作；本轮不自动重放，保留原 YAML、之前的历史和原分母。这 9 个是未重新执行的适用项，不是产品通过、性能忽略或平台不适用。公开文档不记录复现操作。跨版本通过数不可合并。

### 从可见控件完成导航和本地文档操作

- QA05 Windows TC-BROWSER-008 的实际 1028×779 截图显示，已保存的普通 HTML 真实外部链接与同一行的本地链接都已渲染；旧 Windows 夹具点击点在链接行下方。只校正该已知外部锚点的两次普通用户指针坐标；仍要求真实父级确认、取消时零打开、显式确认时的一次打开。不读取隔离帧 DOM、不发送页面到宿主的消息、不直接调用打开处理器。
- QA05 Linux TC-BROWSER-042 点击后失败现场仍是折叠的“链接路由规则”，隐藏输入框无法获得焦点。真实 summary 与键盘行为不变。测试点击有文字的标签，等折叠控件已展开、输入实际可见再编辑，不因点击 WebDriver 返回而假定已展开。
- QA05、QA08 的 Windows TC-BROWSER-002 都在点 Back 后停留在 Page B；没有 Back 后的 Page A 成功证据。案例先等待实际可用的 Back/Forward 控件，再独立保留原 Page A/B 标题校验。QA 应用可记仅含动作名和固定 SDK 阶段的诊断，以区分未提交、当前引擎不可用和已提交后无正确结果；该诊断不记录网址或权限输入，也不是历史已正常跳转的证明。

本地工作区回归还实际暴露了一个焦点竞争：恢复列表留待稍后，再打开“更多”后，空白标签之前排队的地址栏自动聚焦可能把菜单关闭。新回归在修复前确定性失败（菜单焦点变成地址栏）。空白页现在只在一帧内没有更晚的用户输入、焦点去向或打开的模态/菜单时自动聚焦；正常空白页以及显式位置快捷键仍可使用地址栏。没有修改菜单的焦点退出或恢复授权行为。

### QA09 原生设置与独立来源面板

[51269292102/1](https://github.com/engcapa/taomni/actions/runs/51269292102/attempts/1) 固定在 `77648d14d840dff4f475f943b3edd156f99c48ee`：Windows/native 6/6 实跑，TC-BROWSER-057、058、063 过；046、056、072 败，共 128 个实测步骤。056（第 12 步）、072（第 8 步）同步读取来源属性时控件尚未挂载；同一分片保存的两份失败 DOM 都已具有与各自单独测试服务精确相同的完整来源。现在先等面板里的正确控件和本次来源一致，再独立执行原始来源断言。没有换成任意非空来源，保留所有后续授权/撤销/能力断言。046 的旧固定版本早于 QA11 的普通源窗口保留修复，不能把其他用例的通过当作其结果。

### 默认邮件处理器与普通本地链接的原生证据

QA05 的 Windows TC-BROWSER-062 在普通链接输入后没有出现原始外部协议确认；不能根据一次超时判定是系统没有默认应用。[WebView2 的原始协议事件](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2_18?view=webview2-1.0.4314.35)与 OS 已注册的协议关联有关。现在只在这项 Windows 原生用例中通过[系统关联查询](https://learn.microsoft.com/en-us/windows/win32/api/shlwapi/nf-shlwapi-assocquerystringw)以空缓冲区测量固定 mailto 的 ProgID/显示名称是否存在，不读取其值，不安装、替换或打开程序。未报告关联与其他查询错误分开记录，均不跳过原用例。隔离 QA 应用只记录固定的 WebView2 钩子与原始事件阶段；没有真实事件不代签授权或生成提示。原有 30 个用户步骤、隐私遮盖、真实拒绝/撤销及最后拒绝均不变，实际结果待该 SHA 的原生回执。

QA05 Linux TC-BROWSER-008 的原始 1280×800 截图也显示普通外链：实际链接文字在视口第 287–300 像素行，旧默认帧内点击偏低。校准两次 Linux 默认指针，Windows/macOS 的已声明坐标不改，不穿透沙箱、不改点击后的授权和字节断言。

另复核发现：最近的目录检查成功不等于严格覆盖门禁成功。QA15 把鼠标定位到实际可见文字后，“链接路由规则”的原生 disclosure 本身只剩展示层覆盖；全仓门禁实测 62 → 63 项浅覆盖。TC-BROWSER-042 现在还要求拒绝重复保存后，用户在真实 summary 按 Enter 可以关闭，确认控件已闭合、表单实际隐藏，然后继续原来的身份切换和 Markdown 流程。没有放松基线或替换任何原有步骤。

### 原生沙箱两种发行版：实测结果与绑定检查

[QA10 51271519931/1](https://github.com/engcapa/taomni/actions/runs/51271519931/attempts/1)，固定 `37a0254f6faa4bf3016bb41d57119aa65f409006`。Ubuntu 24.04 内核拒绝受保护引擎启动时，TC-BROWSER-077 的独立 GTK 测量、仍存活的原桌面、实际零请求、没有批准/重试/转外部入口全部通过。原有 002/005 要求成功显示网页，因此仍失败；066 的自然受限前置未满足。Ubuntu 22.04 的 005 则真实完成正常重启与恢复，002 在 Back 后仍停在 Page B；077 独立测量约 0.09 秒即返回无法确认，不能代表通过或成功阻断；066 未执行。两台执行机共 8 计划、6 启动，2 过、4 败、2 fixture 跳过。辅助 Linux 22 不能替代默认 Linux 24。

[Jammy 执行 job](https://github.com/engcapa/taomni/actions/runs/51271519931/job/158390210119) 的软件包安装记录中有 GTK 和 Python GI，但没有 WebKit 4.1 typelib；[Noble 执行 job](https://github.com/engcapa/taomni/actions/runs/51271519931/job/158390210137) 记录了这个包。日志缺席本身不等于已查证具体异常。[Ubuntu 的 Jammy amd64 C SDK 依赖](https://packages.ubuntu.com/jammy/libwebkit2gtk-4.1-dev)没有保证安装[单独的 4.1 introspection 数据](https://packages.ubuntu.com/jammy/gir1.2-webkit2-4.1)。QA 原生运行显式安装对应版本的 WebKit/GTK/AT-SPI 绑定，使用隔离模式的系统解释器；引擎成功与 SDK 明确受限还须各自的固定回执。未知、缺绑定、无显示、未渲染或未收回执全部拒绝。066 只有确实测到 SDK 已启用才跳过，不把无法测量误记成该条件。没有修改宿主安全策略、提供覆盖开关，或改变“匹配真实 UI + 独立服务器”的原有要求。

[QA14 综合候选 51274460802/1](https://github.com/engcapa/taomni/actions/runs/51274460802/attempts/1) 在其自身 `30cfea8abf339cadb33281a4b81bd5ec23f5118e` 的已返回原始分片中，三个 browser 宿主各 50/50，合计 150/150、6,606 个原始步骤，309 个经过结果核对的要求。此处不声称原生已通过。[QA12 签名 Mail 51272785772/1](https://github.com/engcapa/taomni/actions/runs/51272785772/attempts/1) 的 Windows 原生独立回执中，TC-BROWSER-012 的 34 步均通过。上述不同 SHA 的结果不相加，不关闭 D6。

### 原生窗口回执：标签提交与正常退出

[QA11 Windows 51272125789/1](https://github.com/engcapa/taomni/actions/runs/51272125789/attempts/1) 固定在 `5ed15e1cfcf51d2793d8dce9a1fd5bac58de4761`。TC-BROWSER-004 的 228 步全部实际完成；046 在第 17 步立即数到一张标签，但稍后保存的同一失败 DOM 已有两张（一张活动、一张非活动）。现在点击正常“新建标签”后才等待该窗出现非活动标签，再独立断言精确计数为二，分离和主/分离窗的全部原断言保留。此修改不证明 046 已通过。

[QA13 Windows 51273393148/1](https://github.com/engcapa/taomni/actions/runs/51273393148/attempts/1) 固定在 `e664813e7020611836d53caf25e83016f27af258`。TC-BROWSER-010 实跑 86 步，在发出正常退出 UI 命令前无法证明谁持有本次 QA 应用，故拒绝继续。CI 启动的并非普通直接驱动，而是此分片生成的日志包装器。仅对这一个包装器，校验其固定位置、精确内容、启动时确定的驱动映像、两次本机监听端口归属、活进程句柄及创建先后。即使有系统命令解释器，也只允许已核实的真实驱动持有应用。仍须由 UI 正常关闭，应用及其实际 WebView2 根进程均须正常退出，重启后的站点存储仍由原独立服务验证；不读取或构造 Cookie，不强杀，不注册处理器，不把 Windows 单元测试替代托管机结果。

[QA15 Windows](https://github.com/engcapa/taomni/actions/runs/51276663750/attempts/1)、[QA15 补充 Ubuntu 22](https://github.com/engcapa/taomni/actions/runs/51276798350/attempts/1) 和 [QA16 Windows](https://github.com/engcapa/taomni/actions/runs/51277253634/attempts/1) 的 GitHub 计划 job 均在严格目录覆盖门禁失败：浅覆盖 62 → 63，均没有正式 selection 或测试回执（各 0 实跑，并非用例失败）。QA17 增加键盘真正关闭披露的断言后，严格门禁回到 62；原三轮不得据此改写为通过。此次综合计划将主三平台的 321 项与补充 Linux 22 原生 60 项分列；无真实回执的组合仍待执行。

### 由实际身份和已提交设置驱动的原生检查

[QA14 原始分片 51274460802/1](https://github.com/engcapa/taomni/actions/runs/51274460802/attempts/1)，版本 `30cfea8abf339cadb33281a4b81bd5ec23f5118e`：Windows 原生 60 项全实跑，37 过 23 败；Linux 原生全部 4 个分片共 59 实跑，23 过 36 败，另 1 fixture 跳过。此处没有 macOS 原生回执，不能将待执行的 51 项计入。

- Windows TC-BROWSER-046 第 35 步所请求的应用代理端口不在实际表单中：全局代理尚未启用。将原可点击行改成可聚焦且可用空格/Enter 操作的标准开关，006、020、046 均登记同一控件。先在正常设置界面启用并填入本轮服务的主机及端口，重新打开设置核对后才为源身份选择跟随。切到前台身份后，必须实际读到该身份的直连模式，取消变更后还要读回原全局端口。前台面板原先只要内存中有旧值就不再读取；现由真实窗口绑定的变更使页面缓存作废，并拒绝让旧读数、旧确认或排队中的重试在新绑定上完成。Core 的按身份服务和批准令牌仍然强制核验。
- Linux、Windows TC-BROWSER-049 第 29 步都找错了角色：两份 DOM 的恢复项是当前身份（pressed），不是其他可切换身份。恢复后必须读到原来期望的精确名称、真实的已选择状态，且整个目录只显示一个这种名称的选项。没有改动恢复入口、错误密码、真重启、解锁和来源断言。
- Linux TC-BROWSER-058 在对话框外壳出现时数到 0；同一次失败现场已经有三个勾选项。现在按实际表单确认历史、Cookie 和缓存各自已勾选，仍单独断言数量恰为三；取消、授权扩大范围及最终清理对数全部保留。

[QA08 51268626704/1](https://github.com/engcapa/taomni/actions/runs/51268626704/attempts/1) 的 macOS Intel 首批真实回执：TC-BROWSER-002 完整 170 步通过，049 旧版本第 21 步不能命中控件。QA08 总计 11 计划全部执行，4 过 7 败。另一个版本 [QA12 51272785772/1](https://github.com/engcapa/taomni/actions/runs/51272785772/attempts/1) 的 Linux、Windows 原生签名 Mail 各自 34 步通过。这些不是修复版本的验收。

### 将正常文档响应、页面加载与原始下载事件分别取证

[QA14 51274460802/1](https://github.com/engcapa/taomni/actions/runs/51274460802/attempts/1) 的 TC-BROWSER-033 与 TC-MOBILE-021 在 Linux、Windows 的隔离移动服务上都已完成一次配对后的打开请求，返回受管理窗口和存储能力；应用记录走完原有 Core 接收及返回阶段，但独立服务没有收到网页自身的 loaded POST。旧服务并未单独记录顶层文档 GET，所以不能由这份旧回执断言“请求根本没到”或“页面已经显示”。现在只在原来的精确根路径真实输出 HTML 后计数，仍要求原页面自己的加载 POST；仅有 GET、其他资源请求或单独的回报都不能通过。超时只报告计数，不落盘输入的文本或按键。不重开、重试导航、模拟 DOM 加载或授权屏幕捕获。

同一版 Windows 的 TC-BROWSER-007、036、037、052 虽然在“保存文件”步骤报告没有可归属的对话框，四份真实服务器流水均只有原页面的 GET 与响应，而没有预期的下载请求；不能仅据此更换系统文件选择器。相应的 WebView2 原生事件增加仅对隔离 QA 应用开启的被动计数：已处理的顶层回调、已实际送入引擎的拒绝响应、原始下载默认处理已在入口由 SDK 禁止、获真实 deferral 的原始响应已经提交给 Core。每个物理视图和每类最多八次，只记录固定阶段及小序号，没有目标、文件名、请求头、身份或凭据；计数不参加任何授权决定，也不构造、重放或重新发送请求。原来的服务器字节/请求及系统 UI 断言仍是通过的依据。

### 控制并行与原始回执保留

为避免重复占用托管执行机，在已保存真实分片后，GitHub 已确认取消 QA12 (51272785772)、QA14 (51274460802)、QA17 (51279684618) 和 QA18 (51280674026)；保留 [QA19 三平台全量与补充 Linux](https://github.com/engcapa/taomni/actions/runs/51282603585/attempts/1) 和 [QA20 最新身份/代理定向](https://github.com/engcapa/taomni/actions/runs/51284312308/attempts/1)。取消是资源选择，不是产品通过或重新归类不适用；已执行分片保留自己的 SHA，未收到 runner 证据的项按实保留未验证。后续并行最多两轮，尽量由一次综合候选兼顾各平台。逐案复核 QA14 默认 Ubuntu：36 个真实失败中，29 个有明确“受保护引擎无法启动”的同次现场 DOM，另 7 个没有这项直接依据；自然条件 fixture 的 1 个跳过单列。

截至 2026-12-23 08:34 UTC，QA19 在固定 `f50b2c929ec0b6b5649f1d209244279726b66705` 已收到 Linux/browser 和 Windows/browser 各 50/50，通过 100 项、4,426 步；该次查询尚无 macOS/browser 或原生已返逐案回执。QA20 固定 `7b61dfdab440f2033b04e16e38adb273dbf86fdc` 的 Linux、Windows、macOS/browser 各 5/5，共 15 项、525 步、21 项完整行为断言；26 个原生组合尚待回执。两轮分支、run attempt、实际分片及作者用例指纹均已分别核对；这些是不同版本的阶段结果，不是最终验收。

### 校验 Windows 测试窗口的一次真实输入

[QA19 51282603585/1](https://github.com/engcapa/taomni/actions/runs/51282603585/attempts/1) 的 Windows/native 前两个正式分片实际运行 30 项，19 过、11 败；TC-BROWSER-009（分离窗重新附着，145 步）和 042（链接路由，43 步）在该 SHA 真正通过。002 的 GUI 点击、`Requested` 和 `Submitted` 各一次，10 秒后仍是 Page B，受控服务仅记录最初的 A、B，不可将 SDK 接受返回动作当作前页已恢复。062 的系统协议 hook 已被 WebView2 安装，但该用例没有收到原生协议操作；并非可以虚构系统确认或安装系统处理程序。

007、021、036、062 提交的 Win32 输入记录原先只证明点在浏览器所属 HWND 内，旧的 MouseEvent 没有输入队列回执。宿主 WebDriver 截图不能代替原生子窗口内容截图。现在只在受控站点自身的静态原始锚点上给出可访问 ID；在确属当前应用的 `TaomniBrowserHost` 子树中只读核对惟一、可见、命中原始锚点的位置。不调用访问性操作，不读网站文本或注入 JavaScript；如果该供应方不暴露访问性项则如实注明，原来的几何路径仍受同一前台、子窗口命中及焦点检查约束。发现歧义、遮挡或已标识锚点过期时不点。实际鼠标仍只有一对按下/释放，并验证 Win32 确认接收 2 个输入；单事件或零事件不算成功，不再发送第二次点击。原 URL、导航、系统对话框、字节、服务端次数、拒绝及权限断言不变。这是输入证据修复，尚不能证明上述托管用例已经通过。

08:47 UTC 的同轮矩阵已收到三平台 browser 各 50/50；Windows/native 60 实跑、39 过 21 败，004 全 228 步、008 全 268 步、签名 Mail 012 全 34 步通过。Ubuntu 24/native 30 项返回：12 过 17 败 1 件 fixture 未满足；补充 Ubuntu 22/native 45 项返回：32 过 12 败 1 件 fixture 未满足。Ubuntu 上 077 均有独立引擎及宿主证据，机制不同，不能把受保护渲染器拒绝当作普通网页成功渲染。Windows 的 010 在正常重启后已继续至第 97 步：同一测试服务在重启前收到了持久 cookie 和会话 cookie 的有效布尔标记，约 10 秒后的新一次正常访问两者都没有；Ubuntu 22 的 010 则在同一版完整 160 步通过。未读取或保存私有 cookie 内容。macOS/native 仍未返回。

[QA20 51284312308/1](https://github.com/engcapa/taomni/actions/runs/51284312308/attempts/1) 的 Windows/native 独立 7 项已返：049、058、061、063 过，006、020 未观察到预期受控流量，046 在重开设置后发现保存的端口不是刚刚输入的端口；4 过 3 败，未以存在控件代替真实读回。这些是不同 SHA 的事实，未提升完整 AC 状态。

### 全局代理端口按完整输入提交

QA20 固定 `7b61dfdab440f2033b04e16e38adb273dbf86fdc` 的 Windows 和补充 Ubuntu 22 原生 TC-BROWSER-046 都到过重开设置后的真实读取，但都读到“原默认端口 3128 后接目标的第一位”，而非该次测试监听器的全端口；默认 Ubuntu 24 在更早的启用开关处失败，不能归为同一原因。本地从实际输入框分步输入复现：旧实现把清空当作端口 0 发往预检，拒绝后回滚 3128，同时逐位尝试写路由；另一次挂载测试确认：不能仅因前一个已批准字段的正常保存轮换编辑标记而重建正打字的输入框。

现在全局端口先保留本地字符串，只把有效的完整 1–65535 端口提交给原有预检、复核与受影响页面确认。正常轮换不会打断输入；真正的编辑权限失效会丢弃草稿。Escape 取消；无效值在完成时恢复已保存值并提供可访问错误。嵌入式“专用代理”仍使用原 Save/Cancel 边界。TC-BROWSER-019 与 046 加入键盘无效输入、取消/恢复及独立重开读回；006、020 在原来等待的步骤用真正的 Tab 提交，保留所有网络、授权、后台身份及重启断言。上述修复尚待固定版本托管验证。

08:54 UTC QA19 的三平台 browser 各 50/50。Windows 原生 60 项为 39 过/21 败，Ubuntu 24 原生 60 项为 25 过/34 败/1 fixture 跳过，补充 Ubuntu 22 原生 60 项为 41 过/18 败/1 fixture 跳过；macOS 原生尚无 51 项回执。QA20 同次定向在三个 browser 各 5/5；Windows、Ubuntu 24、Ubuntu 22 原生各 4 过/3 败；macOS 原生 5 项尚待实跑证据。不同版本结果不合并为通过。
