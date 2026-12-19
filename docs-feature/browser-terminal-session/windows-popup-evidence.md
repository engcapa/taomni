# Windows 新窗口链接验证记录

## 受管窗口方案的本机验证

2026-12-19，Windows x64、WebView2 159.0.4402.55、隔离 QA Release。TC-BROWSER-021 在本机通过全部 71 步。真实指针点击普通链接后，原组只新增一个活动标签。服务端记录目标 GET 一次，目标页验证原始查询参数、片段、同站 Cookie、无 opener 和无 Tauri IPC。表单目标收到一次 POST，受控站点按预期字段返回成功标题。

脚本授权页通过 postMessage 通知来源，关闭后来源标签重新激活。定时弹窗获准前目标零请求，选择始终允许后同源再次请求无需确认。在设置移除授权后重新询问，拒绝不访问目标。外部 mailto 链接验证了提示与取消，没有启动真实邮件客户端。

本机结果只覆盖受控站点和上述运行时。登录、支付服务商可能有各自的嵌入式浏览器限制。独立窗口通过现有标签分离入口打开，网页不能自行控制桌面窗口的位置和尺寸。

## 旧版基线

2026-12-19，原 GET 转交方案的 AC-02 在 Windows 尚未达标。Linux WebKitGTK 和 macOS WKWebView 的受控页已通过 TC-BROWSER-018。Windows 仍会阻止普通新窗口链接。不要将未知方法提示计作成功。

## 复现与证据

- [首次 Windows 分片](https://github.com/engcapa/taomni/actions/runs/50343224227/job/155327142974)在第 8 步未取得前台窗口，未投递点击。该结果不证明引擎能力。
- [Windows 原生复跑](https://github.com/engcapa/taomni/actions/runs/50356756229/job/155358705036)使用提交 `43b22a70c`、Windows x64 QA Release 和 WebView2 158.0.4370.61。分片 `qa-windows-native-cd39c79f8f874db5b83c7503ba265c0c` 的 TC-BROWSER-018 目录保存点击、探针、站点记录及失败截图。该次 TC-BROWSER-007 和 008 均通过。
- `browser-site-clicks.jsonl` 记录同一个 QA 窗口内两次 Windows 指针投递，各命中一个受控目标。同页导航进入 Same Page，标签数为 1，后退回到 Source Window。点击 blank 后第 14 步期望 New Destination，实际仍为 Source Window，截图显示未知方法提示和系统浏览器操作。
- `browser-site.jsonl` 中除图标外，来源页与同页目标各收到一次 GET，新窗口目的地收到 0 次请求。测试在正例失败处停止。后续 POST、定时弹窗和脚本保护没有在这次 Windows 运行中执行。
- [macOS ARM64 原生对照](https://github.com/engcapa/taomni/actions/runs/50343224227/job/155338218269)同一用例通过。五次系统点击，普通新窗口目的地收到一次带原查询参数的 GET，表单、定时弹窗及依赖 opener 的脚本目标没有收到请求。

## WebView2 事件

同一站点视图的 `popup-evidence.jsonl` 按写入顺序记录以下信息。序号仅用于描述顺序，不是引擎请求 ID。

| 序号 | 事件 | 可用证据 |
|---|---|---|
| 2–5 | attach、两项订阅、Page.enable | 引擎版本及订阅和启用均成功 |
| 6 | Page.frameRequestedNavigation | anchorClick、currentTab、有 frameId、无 requestId。对应同页点击 |
| 7 | Page.windowOpen | userGesture 为真，无 frameId、requestId、reason 或 disposition |
| 8 | NewWindowRequested | IsUserInitiated 为真，接口不提供 HTTP 方法及可与上游事件配对的请求 ID |

新窗口点击没有发出带 anchorClick 的 frameRequestedNavigation。不能借用前一次同页点击，也不能凭时间、URL、手势或窗口顺序猜测 GET。探针只在隔离 QA 实例和受控日志路径同时存在时启用，不采集链接、正文或认证信息。

## 旧版 GET 转交方案的安全边界与后续条件

[NewWindowRequested 事件参数](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2newwindowrequestedeventargs)和现有扩展不能证明独立链接的导航类型。临时控制器即使能从 WebResourceRequested 读取方法，也还缺少区分普通链接与依赖 opener 的脚本的独立证据。未启用临时视图，缓存、服务工作线程、重定向和回调失败时的出站阻断与 opener 隔离均未获得保证。

后续适配需要能绑定来源文档和同一请求的原生导航类别、方法、手势及隔离证据。取得能力后应保持第 14 步正例，复跑 V-02 和 V-04，验证一次实际 GET、危险目标零请求、关闭与迁移取消、无探测标签或历史残留。
