# Browser V2 默认关闭的正式插件

2026-12-31 · `feat/browser-v2` · [任务看板](implementation.md#task-board) · [G-CEF-01](g-cef-01-review.md)

用户允许提前实现产品代码，要求保持默认关闭。以下是代码边界，不能作为浏览器可用、平台支持或放行证据。

## 当前能到达的路径

- [候选清单](../../src-tauri/plugins/tao-browser/module.json) 使用 provisional、schema 1、Core API 1、最低 Core 0.6.14。只申请 `fs.dataDir`。Core 安装校验限制命令、权限、入口和备份范围。正式打包工具拒绝签发这份候选清单。[Windows 公网发行路径](windows-release-candidate.md)单独验证正式声明、联网权限与 CEF 运行文件。浏览器尚未加入发行目录或 Core 安装包。
- [SDK host](../../src-tauri/plugins/tao-browser/src/lib.rs) 以独占数据根处理状态、修改、地址预览和 Core 专用链接交接。保存核对宿主实例和修订号，取消及写入失败保留原设置。备份只含 preferences.json。默认直连，应用代理或自定义出口解析失败即停止。代理保存不代表已对 CEF 生效。
- 受信任的插件视图可从工作台及设置进入。六组包括常规、身份、网络代理、隐私与权限、下载、关于。标签与草稿按身份保留，无痕预览不写书签或历史。未安装、停用或失去授权时保留 Core 提示。开发预览只由显式浏览器夹具开启。
- [Core 链接入口](../../src-tauri/src/links/browser.rs) 仍设置 `QUALIFIED = false`。通用保存及决定命令不接受插件选项。独立操作要核对窗口、激活实例、时效和原提议。事件只传操作 ID，领取一次即失效。交接只能填入地址，不能绕过页面准入。
- 页面地址预览始终返回 blocked。控制端不提供启动参数、调试端口、凭据、网页 JS 接口或 Agent 服务。未开放实际页面及下载。

## 已编写但尚未接通的部分

| 任务 | 代码 | 接通条件或缺口 |
| --- | --- | --- |
| 02A–02E | Linux 观察器核对独立 GPU 进程启动时刻、DRM 设备、驱动、客户端及工作计数。Windows 另有双 SDK 候选 | 真实沙箱、Linux zygote 与服务角色、图形首帧、生命周期及资源预算仍需独立签名运行。仅 [macOS ANGLE 缺少硬件条件](hosted-blank-dec31.md#macos-angle-环境标记)可标记为未验证且不阻塞发布。Linux 和 Windows 保留设备与计数要求 |
| 03A–03D | [原生状态](../../src-tauri/plugins/tao-browser/src/runtime.rs) 管理单一窗口归属、移交、授权、关闭及撤销。CEF 页面对象与可信渲染器实现双端编解码 | 必须由受监管的签名进程提供身份、路由及认证的独占流。当前 SDK host 不创建该进程，Core 不提供 openPage。03E 等待选型 |
| 04A–04D | [页面客户端](../../src-tauri/plugins/tao-browser/native/page.cc) 支持导航、查找、可见性、绘制确认、按键、指针、滚轮和输入法。拒绝未授权弹窗、协议、媒体、文件、证书例外及脚本对话框 | 需真实窗口移交、原生菜单、系统输入法、多屏、读屏、站点授权 UI 和关闭回执验证 |
| 05A–05C | [独立上下文](../../src-tauri/plugins/tao-browser/native/context.cc) 复核目录、无痕隔离、跨身份共享及出口偏好。Rust 管理直连与代理转发选择 | SDK 租约、Vault、代理切换屏障、DNS 和所有网络出口要在受监管进程内联合验证 |
| 05D | [CEF 原响应](../../src-tauri/plugins/tao-browser/native/downloads.cc)、[分片和原子发布](../../src-tauri/plugins/tao-browser/src/downloads.rs)、下载面板 | 原生服务负责先授权、分配一次性私有路径、响应来源判断、后台调度、用户选址及系统来源标记。未注册此服务时拒绝下载 |
| 05E | [历史与恢复](../../src-tauri/plugins/tao-browser/src/browsing.rs) 仅接受普通、成功、可重放的主框架提交，导入重新映射身份 | 真实提交源、在线清除、恢复事务及备份联调尚未连接。无痕和 POST 不重放 |
| 06A–06B | 默认不注册。已实现按文档、动作、任务、预算和有效期的一次性审批状态 | 公共 Agent 契约和批准接入仍是前置条件 |
| 07A–07B | Core 拒绝超范围清单。正式包签发仍关闭 | 签名目录、升级迁移和回退演练、完整平台构建、性能与发布验收未完成 |

## 页面通道

[原生 Channel](../../src-tauri/plugins/tao-browser/native/channel.cc) 和 [renderer channel](../../src-tauri/plugins/tao-browser/renderer/channel.ts) 只处理已认证的单页面流，传输实现由监管端持有。每次新归属都必须新建流。流的关闭必须同时撤销原生页面。不能从 renderer 的地址、端口或令牌自行建立连接。

画面消息使用 28 字节小端头。前四字节为 TB、版本 1 和类型。接下来依次为事件序号、视口版本、宽、高、帧号低位和高位。类型 1 后附完整 BGRA，类型 2 在宽度字段中携带加载与前后退状态，后附 UTF-8 来源。类型 3 确认关闭，类型 4 拒绝卸载。最多有一帧等待确认。旧尺寸帧只确认，序号缺口和损坏的帧终止该流。控制消息限制为 64 KiB，带序号和视口版本。通用插件 RPC 不传像素。

## 验证范围

Windows x64 已对 CEF 156 和 158 做链接检查。GitHub 上的 Linux x64、macOS Intel 和 Apple Silicon 已对 158 做同一检查，详见[链接记录](g-cef-01-review.md#native-link-receipts)。正式插件尚未装载完整引擎。

[TC-BV2-018](../../qa-ui-auto-tests/cases/TC-BV2-018-settings-plugin.testcase.yaml) 覆盖默认关闭时的渲染器入口、设置和标签。UI-INP-02、UI-TAB-02、UI-TAB-05、UI-FOC-02、UI-FBK-04 对应步骤见用例。页面工作区聚焦时，Windows 和 Linux 使用 Ctrl+L/T/W，macOS 使用 Command+L/T/W，分别选中地址、新建标签、关闭标签。组词中不触发。尚无操作系统菜单加速键送达证据。

[TC-BV2-021](../../qa-ui-auto-tests/cases/TC-BV2-021-proxy-editor.testcase.yaml) 和 TC-UIC-DLG-bv2-proxy-editor 覆盖独立代理草稿、确认、重置范围与焦点循环。普通身份选择代理后，切入默认直连的无痕标签需要再次确认。此操作不复制地址、代理配置或凭据。未接入 Vault 时不提供口令编辑。

TC-BV2-012 已在[Windows 独立工作台](embedded-surface.md#windows-签名工作台的首次完整离线运行)运行通过。TC-BV2-WIN-001 和 TC-BV2-WIN-002 仍须独立运行。下面的回归没有加载正式 CEF 插件，也不覆盖签名安装、真实网页、系统输入、下载、崩溃全量回归或发布验收。

### 2026-12-31 工作台与链接偏好回归

[首次 macOS 原生运行](https://github.com/engcapa/taomni/actions/runs/52897733614) 的 TC-BV2-008 和 TC-BV2-LINK-001 均无法读取偏好。WKWebView 与 WebKitGTK 首次导航可以返回 `tauri://localhost`。现在仅在这两个平台上，对仍持有有效文档租约的 main 窗口接受这个精确地址。端口、用户信息、查询、片段和其他窗口仍按原规则校验。两端最新原生日志均记录 `bare_root=true admitted=true`。

[GitHub 运行 52903765563](https://github.com/engcapa/taomni/actions/runs/52903765563) 对应 `0b386eb2d583ac478b19502dc17b5194a29861b8`。逐组核对选择、模式、运行器、用例摘要、原生构建和执行回执，汇总通过，无能力缺口。两端浏览器模式各执行 TC-BV2-008、009、LINK-001、018、021 和 TC-UIC-DLG-bv2-proxy-editor。Linux 和 Windows 原生执行前三项，macOS 原生执行 008 和 LINK-001。Windows 本地隔离 Release 使用 `d1be635df` 的源码，程序摘要为 `44fba5e23e58fdde314dbbacc8232e6323b3352359375853461f1cadf3578190`。

| 环境 | 通过 / 执行 | runner_receipt.json SHA-256 |
|---|---|---|
| Ubuntu 24.04 Browser | 6 / 6 | `0dbd652606510250702ec5ec0744034c590bbb5ec39cdfba9652971c2e645ce5` |
| Ubuntu 24.04 Native | 3 / 3 | `3cb443e800bca36b06233b55ef88646c88f2003ec4303708492abed20c3f94b5` |
| macOS 26 Browser | 6 / 6 | `96140e8d9d29802509f1a6b0067a42c1bf1c4d01189fdbd31fe6a1dacacb226a` |
| macOS 26 Native | 2 / 2 | `772b455a46f07052411d2c0415add87a1beccad19a97fca3f952f4f066300bb3` |
| Windows 11 Pro 26300 Native | 3 / 3 | `7ebbbc69b05c4164e75235e446328149f725b3547a92342150a9c2244701d500` |
