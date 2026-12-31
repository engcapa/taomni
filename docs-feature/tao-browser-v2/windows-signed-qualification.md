# Windows CEF 158 的本机验收记录

验证环境为 Windows 11 x64 26300、AMD Graphics 32.0.21045.35002，CEF 158.0.7、Chromium 158.0.8127.108。以下记录仅适用于隔离的 `com.taomni.app.qa` 构建。工作台走签名离线文档，正式引擎走受控本机站点。两条路径分别验收。正式插件维持默认关闭。

## 构建与身份

| 源码提交 | build.json SHA-256 | 用途 |
| --- | --- | --- |
| `5247079b8` | `2a5dc0a5be153b66376b8837ed75957139814bc26ad6a276861690713f000c98` | 签名 OSR 首次通过，首次正式启动与输入法失败 |
| `f92361638` | `40e0fe637ccfbba94ac13d687c7c6711259623b4c39bf3670326885570da6560` | 在 Chromium 补齐参数后核验图形后端，复查正式引擎、工作台和代理 |
| `17d2a7c7d` | `63bf085091ff12f6ff2e742b7a3cc854499a79d66121a7bffbbc080b3e94aab9` | 限制浏览器后台请求，复查代理拒绝记录 |
| `e1a282a27` | `842d23973fb2358cea371e387fe6cf0866b92978da2764025d2a20c7037e3f55` | 在浏览器启动时禁止预连接默认搜索站点 |
| `7593cf031` | `3af4706c3cb2a45b89b6e0e9c139a7c64d6e27f58fd78aea906849e2decef1f8` | 关闭地址栏 AI 模式资格查询和网络校时，复测四次独立签名安装 |

每次运行后均要求独立复核初始证书状态，移除运行副本并卸载。GPU 只使用具有同一卷序号和文件 ID 的可执行文件。保留沙箱和 D3D11 硬件要求，启动时禁止 WARP、软件光栅回退和 GPU 重启。标准 AppContainer 仍需实测专属 SID、低完整性、能力组和目录访问边界。LPAC 作为独立策略保留原结论。短目录是已验证的启动配置，尚无法据此准确描述 AMD 驱动内部的无效参数。

## 核验方法

- `TC-BV2-WIN-002` 检查签名离屏文档和输入，将安装、受信状态、Job、三份原始 BGRA 帧和当前 Core 再启动回执绑定。
- `TC-BV2-012` 通过签名控制器与隔离 WebView 单次配对。Windows 授权检查额外开启 `TAOMNI_QA_CEF_WINDOWS_OS_INPUT=1`，要求键鼠焦点、受信组词更新和插入、实际像素和键盘布局恢复。
- `TC-BV2-WIN-003` 要求同一受检版本和控制器下的 `install-ac-engine`、`install-ac-relay` 独立安装。运行正式 RunEngine、Context、Session、Channel、Page 和 Transport。只允许由监管器指派的回环端口和预定路径。签名包不接收任意导航地址。每次成功都要检查原始帧、代理和源站请求、失败对照、正常退出及清理。
- `probe.py` 只接收独立控制器的授权回执，不自行改证书库。代理对照需另行验证 localhost 和 127.0.0.1 的十分钟临时非 CA 公钥，限定 ServerAuth，私钥仅在服务内存中。严禁忽略证书错误。

## 原始失败和逐项复测

### 正式引擎的站点访问

在 `f92361638` 由 Core 安装的直接连接运行 `51392ff66d5d33a2` 首次通过。HTTP 的 400000 个像素全部符合预期。拒绝未受信的证书和保留名称 `taomni-dns.invalid`，无后续请求到达 HTTP 服务。9 个进程全部以 0 退出，耗时 1422 毫秒。

同版代理运行 `c26acb3e89982f75` 和增加诊断的 `2c005a39f95db69c` 均失败。HTTP、HTTPS 的像素符合预期，另有 7 次搜索站点 CONNECT 和 1 次网络连通性检查 GET 被本机代理拦截。代理仅能连接控制器提供的回环端口，未转发其他请求。这些额外请求全部导致验收失败。诊断只需方法、类别和端口，不保留完整地址、请求头或正文。

`17d2a7c7d` 在 Windows CEF 158 的独立请求上下文中先关闭 [Chromium 预加载](https://github.com/chromium/chromium/blob/158.0.8127.108/chrome/browser/preloading/preloading_prefs.h#L17-L26) 和[网络错误页的连接探测](https://github.com/chromium/chromium/blob/158.0.8127.108/components/captive_portal/content/captive_portal_service.cc#L75-L84)，再配置路由，重新检查时核对两个配置值。拒绝记录须存在且为空。保留原有目的地、请求次数、失败、拒绝和退出检查。新建普通及临时身份使用 Bing 模板，已有搜索模板不变。测试没有向搜索引擎提交查询。

首次复测 `910d190ed95cd335` 拦截到一次页面打开前的搜索站点 CONNECT。两张证书已移除，保留失败结论。Chromium 158 的[搜索引擎预连接服务](https://github.com/chromium/chromium/blob/158.0.8127.108/chrome/browser/navigation_predictor/search_engine_preconnector.cc#L348-L370)有独立的启用条件。`e1a282a27` 将禁用 `PreconnectToSearch` 提前到 Windows 浏览器进程启动时。保留既有特性设置，发现相反的启动选项就拒绝启动。

代理运行 `79d7d4e640197a17` 仍出现一次额外请求。仅供定位的诊断版本 `b2553ac575dcf9a4` 保留失败判定，等待正常退出后从一次性 QA 目录中读取 Chromium 网络事件的数字标记。两次地址栏 AI 模式资格查询都带有 `109231476`，其中一次向本机代理请求隧道。根据 [Chromium 158 的网络流量标记表](https://github.com/chromium/chromium/blob/158.0.8127.108/tools/traffic_annotation/summary/annotations.xml) 和[编号规则](https://github.com/chromium/chromium/blob/158.0.8127.108/net/traffic_annotation/network_traffic_annotation.h#L22-L31)，对应 `aim_eligibility_fetch`。同时观察到 `46188932`，对应浏览器的网络校时。原始诊断文件随临时安装删除，正式代码不启用网络事件日志。

在 Windows 浏览器启动时禁用 [AimEnabled](https://github.com/chromium/chromium/blob/158.0.8127.108/components/omnibox/browser/aim_eligibility_service.cc#L300-L350) 和 [NetworkTimeServiceQuerying](https://github.com/chromium/chromium/blob/158.0.8127.108/components/network_time/network_time_tracker.cc)，保留系统时钟和证书校验。对于内置的页面请求和隐式请求，受控代理始终只转发预先指定的本机地址、端口和请求，拒绝其他目标仍计为失败。

### 工作台系统输入

保留 `run-20261231-184215-727835700` 的错误组词记录。第二次运行 `run-20261231-185618-995953500` 的输入截图显示 `x你好`，实际 CEF 文档也绘出只对应精确输入的颜色，观察器未记录结束事件，仍按失败处理。后续观察在窗口捕获阶段核对原始输入目标，要求受信的组词开始和插入、精确提交和 CEF 像素。失焦时停止观察，完成操作后恢复布局。

`run-20261231-193338-898449800` 记录了两次组词和两次结束通知，未通过。WebView2 的结束通知带有 `isTrusted=false`。可参考 Blink 的[组词结束分发](https://github.com/chromium/chromium/blob/158.0.8127.108/third_party/blink/renderer/core/editing/ime/input_method_controller.cc#L302-L315) 和 [Node 分发](https://github.com/chromium/chromium/blob/158.0.8127.108/third_party/blink/renderer/core/dom/node.cc#L3109-L3112)。检查器独立保留结束通知的标记。只有同一目标上受信的组词开始、更新、插入事件、当时输入框的实际内容、单次精确结束通知和签名 CEF 文档像素均匹配才计为提交。结束通知本身不能证明输入。

在 `e1a282a27` 签名程序和随 `ef3a139de` 提交的观察器下，`run-20261231-194136-992076800` 的 36 步全部通过。Windows 接收了成对的按下和抬起操作。实测一次点击、英文 x、一次组词、七次更新，输入精确匹配 `x你好`。结束通知依旧标为非受信。退格清空后验证恢复初始像素，键盘布局已恢复。切换标签、私密上下文和退出焦点通过，11 个进程均正常退出，耗时 8484 毫秒。输入回执 SHA-256 为 `818c6f16105f730db56539e46e11d5c759f79ba3d4770e7632af632b1c3672b3`，引擎回执为 `74b86073a6ddcd8cb7702bebd29d7c07a5442c2f97a866b9f21c33b93df7ad45`。

## 直连与代理联合核验

`7593cf031` 的控制器 SHA-256 为 `29cf68765c9811ab07fb77ef3c642a232871149e5de712f49ea667c06b6eed08`。两次安装使用同一份签名构建和不同的临时包。Core 重启后，验收工具重新读取对应的引擎、安装和运行回执。独立重算三张 800 × 500 BGRA 帧，每个像素均符合预期。HTTP 直连和代理帧 SHA-256 均为 `99b5a4bfe6ba6d0d1616c065e7b21ff343989f06e6ce4210b631697da0e7e41e`，HTTPS 帧为 `bb983fad4544321a0b675d93f9fdd24c586e45baa37bc663bc7fa71d6191edb7`。

| 检查 | 直连 | 显式本机代理 |
| --- | --- | --- |
| 受控 HTTP 源站 | 一次成功 | 代理先收到请求，源站仅一次成功 |
| 信任的 HTTPS | 不导入公钥 | 隧道建立，受控 HTTPS 一次成功 |
| 错误证书 | 握手失败 | 代理建立隧道，源站观察到握手失败 |
| 第二个失败对照 | `taomni-dns.invalid` 未到达源站 | 代理拒绝访问，未直连重试 |
| 额外代理目标 | 无代理 | 0 |
| 退出与清理 | 进程组为空，签名信任已恢复 | 进程组为空，两张临时公钥均已移除 |

所有目标均受控。DNS 对照使用宿主解析规则拒绝保留域名，不能推断任意域名或系统其他进程的 DNS 行为。上述代理为仅能访问固定回环端口的验收服务。应用代理凭据协商、任意公网、WebSocket、WebRTC、长稳性能和完整产品工作台需要单独的证据。正式工作台浏览任意网址、正式包分发及 G-CEF-01 仍未放行。

## 同一版本的最终复测

下表四次独立安装均基于 `7593cf031bb3d749c9ad1d34bc5fc278cd1bd5fa`。共 36 个进程，逐一确认退出码 0，清理前进程组已空。每次结束均确认卸载、临时副本删除和还原原有的公钥信任状态。运行目录位于本机 `qa-ui-auto-report/_local/bv2-cef-qa/candidate-f5cb267fa703fd86/run-<ID>`，保留原始失败目录用于对照。

| 独立安装 | 运行 ID | 启动至退出毫秒 | 进程数 | engine.json SHA-256 |
| --- | --- | ---: | ---: | --- |
| 显式代理 | `afba7dec0f991046` | 1422 | 10 | `5d7666bb8aff07edc5de6c01776a6ab5db872093feb4494cde06ddc05dcc9095` |
| 直连 | `aca208c9c28cf883` | 1031 | 9 | `940239dd60cd0d757c2ba4bedcc14cec39ed9a6a8815b3b773b599d730286b82` |
| 签名离屏渲染 | `8559f9001345cb2d` | 1141 | 6 | `52a2fb3b39bb47d7d0c685438630f2848220f59883c830dd2a1d641b1b8e3636` |
| 签名工作台 | `355ba89f959b3f31` | 7875 | 11 | `44dd8aa0abf2c2c378105884da55512962ef801e30467091ab3fc6fd0f8cb406` |

离屏对照的空白帧、HTML 帧和输入回显分别在 516、781 和 953 毫秒出现。工作台再次记录了 `x你好`、一次组词、七次受信更新、受信的精确插入和一次相同内容的结束通知。结束事件的 `isTrusted` 为 false。签名笔记本返回 RGBA `[109, 228, 171, 255]`，三个退格后采样恢复为 `[21, 57, 83, 255]`。输入回执 SHA-256 为 `5941149644b40eb49923a38c03f8780c4cd18667043119a9315dc566d4b4fce4`。

三个用例均使用相同源码的 Windows QA release，串行运行。每次只选择一个用例，退出码为 0。结果和执行器回执在本机 `qa-ui-auto-report/_local/bv2-session-native/<目录>`。

| 用例 | 目录 | 通过步数 | runner_receipt.json SHA-256 |
| --- | --- | ---: | --- |
| `TC-BV2-WIN-003` | `run-20261231-195144-997175000` | 9 | `2135af1980b5d59c5dce7fea749758bf0af67cbca1ed7bab9e7d0c6d7173b09e` |
| `TC-BV2-WIN-002` | `run-20261231-195535-851266200` | 9 | `fbd60f4afa6fccc024b368a169eff59ccdbeeecf2372ad01048eb3cb254e2a20` |
| `TC-BV2-012` | `run-20261231-195811-220564100` | 36 | `12ce011a3734652db80d49ab7e280d8c2bc79ce94b3129b2eca26a9b75b35c91` |

后续快进至 `4a8e875dc` 合入 Linux 和 macOS 的 QA 修复。已复核 Windows 构建源码、控制器摘要及 Core 的可复用性，未将既有运行回执改记为新提交。该记录只代表上述机器和流程，未覆盖 Windows 10、缺少短名称的安装卷、正式用户配置或其他硬件。
