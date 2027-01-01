# 工作台公网浏览与三端原生用例

## 功能边界

用户从设置启用已验签的 Tao Browser，在工作台地址栏输入 HTTP 或 HTTPS 地址。Core 复查当前启用版本、窗口、工作台和 `network.egress` 权限，创建独占页面通道。普通模块调用无法取得该通道。其他模块的外链交接和正式发行各自保留原有条件。

本轮可执行的是绑定 Windows x64 签名候选包的 QA Release 桌面。[正式安装校验](../../src-tauri/src/plugin/verify/package.rs)仍拒绝未获平台资格的浏览器联网权限。常规的 provisional 插件只声明 `fs.dataDir`。给运行进程设置测试环境变量不能让常规安装获得联网能力。Linux 与 macOS 共用用例，尚需各自完成实际引擎的验证和签名包激活。

Windows x64 候选继续校验 CEF 文件、网络服务 AppContainer、GPU、子进程和退出状态。每次引擎启动固定公网或本地验证范围。公网地址无需列入测试站点清单。受控站点沿用包内固定端口，相关用例不访问公网。两类引擎不能通过重定向、页面请求或新增标签互换范围。

网页可能触发 Chromium 请求未获准的辅助服务。当前 Windows 公网引擎在启动前拒绝这类可识别的服务请求，沿用已验证的程序路径阻止创建进程。实际进程清单与沙箱验证保持独立。网络和存储服务的角色或沙箱错误、异常命令行、未通过验证的实际子进程仍会导致停止。该处理不改变受控站点的验证策略。

- Chromium 经带随机凭据的本机转发器发起请求。转发器在 HTTP 目标和 HTTPS CONNECT 入口检查地址，拒绝本地及保留地址、受限域名和不允许的端口。当前环境要求排除 Google 等服务，相关域名在解析或转发之前拒绝，页面子资源适用相同规则。域名过滤不能识别所有第三方托管服务的实际运营商。
- 直连时宿主只解析一次，整个应答必须符合公网规则，再按核准的数字地址连接。代理模式由配置的上游负责域名解析及其网络边界。上游连接失败不会改用直连。当前应用代理投影仅支持无需凭据的 HTTP 和 SOCKS5 端点，不向插件提供 Vault 引用或密码。
- HTTPS 由 Chromium 校验证书。公网用例无需导入证书、提权或使用物理键鼠。通过公网首页测试不能推出所有站点资源、登录、支付、音视频、下载、WebRTC 或其他操作系统均可用。

## TC-BV2-PUBLIC-001

[原生用例](../../qa-ui-auto-tests/cases/TC-BV2-PUBLIC-001-public-workbench.testcase.yaml)使用[固定站点表和断言](../../.agents/skills/qa-ui-auto/scripts/qa_ui_auto/fixtures/browser_public.py)。每次测试只使用新建的 QA 资料。公网访问需在运行进程中显式设置 `TAOMNI_QA_BROWSER_PUBLIC=1`。不在普通测试中隐式联网。每个操作系统都需要相应已验证的 CEF 引擎、包含网络权限的签名插件和可识别该插件的 QA Release 桌面。

1. Windows 使用[已安装工作台流程](windows-installed-workbench.md)的同一份包和桌面，保留编译时的 `TAOMNI_CEF_WORKBENCH_PIN`，将 `TAOMNI_CEF_WORKBENCH_SNAPSHOT` 设为安装验证输出目录名。测试程序复核 QA 身份、包摘要、签名绑定和回退指针。
2. Linux 和 macOS 使用本平台 Core 验签安装产生的无数据快照。设 `TAOMNI_QA_BROWSER_PUBLIC_SNAPSHOT=bv2-package-<16 位小写十六进制标识>`，并提供已核对的原包摘要 `TAOMNI_QA_BROWSER_PUBLIC_SHA256`。快照位于 `qa-ui-auto-report/_local/<快照名>/installed/com.taomni.app.qa/plugins/tao-browser/`，仅含 `active.json` 和 `versions/`。激活版本内保留原包与签名证明。Core 在发现插件时再次验签。缺少对应平台的引擎或签名包时无法执行，禁止以模拟页面代替。
3. 按平台配置 qa-ui-auto 的隔离桌面和驱动，将 `PYTHONPATH` 设为 `.agents/skills/qa-ui-auto/scripts`，运行以下命令。

```text
python -m qa_ui_auto run --mode native --config <本机隔离配置> --filter TC-BV2-PUBLIC-001 --workers 1 --require-pass
```

每站在空白标签页中提交地址，检查实际 HTTPS 来源、主文档加载成功事件、结束加载状态、可见画布中的非单色像素和引擎租约。关闭后检查画布和租约均已回收，再访问下一站。单站加载失败保留记录并继续。无法确认进程或租约回收时停止，避免在状态不明的资料上继续。最终必须 20 站全部成功并通过运行时错误检查。

报告目录中 `public-<站点>.json` 记录各站导航和画面证据，`public-<站点>.png` 为可用时的画布缩略图，`public-matrix.json` 汇总包摘要、结果和释放情况。`public-matrix.html` 内嵌缩略图，可离线查看。公网站点的内容、重定向、验证码和可达性会随地区和时间变化，复核缩略图可识别返回成功状态的拦截页。

主用例覆盖百度地图、腾讯云、百度、必应中国、中国政府网、新华网、央视网、人民网、IT 之家、哔哩哔哩、京东、携程、中国天气网、铁路 12306、中国银行、北京大学、故宫博物院、菜鸟教程、博客园和 Gitee。

第一批站点中的高德地图和阿里云曾导致渲染进程退出，后面的站点无法继续测试。为独立验证退出与回收，保留这两个站点为 [TC-BV2-PUBLIC-002](../../qa-ui-auto-tests/cases/TC-BV2-PUBLIC-002-amap-renderer.testcase.yaml) 和 [TC-BV2-PUBLIC-003](../../qa-ui-auto-tests/cases/TC-BV2-PUBLIC-003-aliyun-renderer.testcase.yaml)。主用例中地图和云服务改用百度地图和腾讯云。两个独立用例也支持三端，使用相同的联网授权、运行命令和断言，每次替换过滤器中的用例 ID，分别开启新桌面和空资料目录。主用例通过不能代替这两个崩溃回归的结论。

## 2027-01-01 Windows 本机记录

测试环境为 Windows x64、CEF 158.0.7、D3D11 和独立的 `com.taomni.app.qa`。沿用应用默认直连，不引入第三方测试代理。公网场景与 [原有本地回环和内核观察](windows-installed-workbench.md)分别记录。公网复测不改变严格内核判定、发行签名或跨平台资格。

| 本机运行 | 发现 |
| --- | --- |
| w161、w162 | 必应首页可见。百度触发未批准子进程的启动分支，浏览器进程以 76 退出。首次同时发现 WebDriver 将页面记录里的 `error` 识别为协议错误。修正字段后确认失败且租约未释放，测试按预期停止。 |
| w165 | 应用 `a10b22541` 后，包含百度在内的前 10 站通过。高德地图出现 V8 致命错误，子进程以 -36861 退出，浏览器以 78 退出。 |
| w166 | 同一桌面及签名包使用新资料，先测试上轮未运行的站点。前 8 站通过。阿里云的渲染进程以 -36861 退出。两份 `chrome_debug.log` 都记录到 `v8_initializer.cc:917` 的 `v8::FromJust` 空值错误。原始失败均保留。 |
| w168、w169 | 首站高德仍触发同一 V8 故障。受控回环用例 `TC-BV2-WIN-006` 的 78 步通过，包括主窗口、非安全上下文子框架、两种 Worker、证书拒绝、代理切换和恢复。 |
| w171 | `TC-BV2-PUBLIC-001` 的 20 站、111 步通过，用时约 127 秒。人工复核 20 份画布缩略图。独立观察到 123 次引擎与子进程启动，退出码均为 0。 |
| w172、w173 | 高德和阿里云分别在独立的桌面、独立的空资料目录复现渲染器 -36861 和浏览器 78。无法确认租约释放，两个用例均失败。 |

比对 [CEF 8127 的属性写入实现](https://github.com/chromiumembedded/cef/blob/8127/libcef/renderer/v8_impl.cc#L2003-L2039) 后，`4d97007f1` 将页面传输限制改为每个新上下文内的固定操作。没有可从 IPC、地址、网页或配置填入脚本的参数。任一属性不能设置为只读且不可删除，或无法确认结果，渲染器就会停止。受控用例 `TC-BV2-WIN-006` 要求在主页面和新建子框架实际尝试改写及删除这些属性，仍要验证专用 Worker 和共享 Worker。

## HTTPS 子框架的接口安装顺序

在 Chromium 158 中，[CEF 上下文回调](https://github.com/chromiumembedded/cef/blob/8127/libcef/renderer/render_frame_observer.cc#L121-L154)早于 [Blink 条件接口安装](https://github.com/chromium/chromium/blob/158.0.8127.108/third_party/blink/renderer/bindings/core/v8/local_window_proxy.cc#L283-L295)。[WebTransport](https://github.com/chromium/chromium/blob/158.0.8127.108/third_party/blink/renderer/modules/webtransport/web_transport.idl#L5-L9) 仅在安全上下文可用。[接口安装器](https://github.com/chromium/chromium/blob/158.0.8127.108/third_party/blink/renderer/platform/bindings/idl_member_installer.cc#L572-L588)对延迟定义属性的结果直接调用 `ToChecked()`。在严格模式脚本同步创建的子框架上提前占用不可配置的属性名可能导致异常。两站的致命日志只指向 V8 空值，不能单凭日志确定具体调用点。

Windows 已安装引擎在创建浏览器之前强制绑定经过认证的固定 HTTP 转发器。只在该引擎的安全子框架中，若 Blink 尚未定义 WebTransport，渲染策略允许 Blink 继续安装这个属性。此时网页可能取得构造器。与安全 Worker 相同，阻止会话依赖网络路由。主窗口、非安全子框架、已存在的 WebTransport 属性和所有窗口的 RTC 构造器继续执行不可改写检查。其他运行方式没有这项例外。

受控 HTTPS 用例 `TC-BV2-WIN-007` 在严格模式下同步创建空白子框架，分别验证它和两类 Worker。每个上下文必须报告接口不存在或连接在会话阶段被拒绝。任一上下文连接成功、返回其他异常、缺失结果或向受控端口发送 UDP 数据均判失败。历史两项 Worker 回执不能满足新增的三项检查。
