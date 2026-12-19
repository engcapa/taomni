# tao-browser（Taomni 内置浏览器）安全审计报告

日期：2026-12-19　基线分支：`main`

**审计范围**：`src-tauri/src/browser/**`（Linux、macOS、Windows 三端原生适配器、代理转发、下载、存储、本地 HTML）、`src/components/browser`、`src/lib/browser`、`mobile/desktop/browser.rs`。

**覆盖情况与核验方式**
- 并行启动 4 个子审计：代理/下载/存储、三端 WebView 已完成；本地 HTML 沙箱、前端壳/授权因额度耗尽（429）中断，无产出。这两块只有读源码时的自查发现，覆盖不完整。
- "已核验"：已读对应源码确认。"子审计报告，未复核"：子审计结论，未逐行确认。
- 全部为静态审计，未实际运行利用。

## 一、漏洞清单

严重程度按"利用难度 × 影响"评估。

| ID | 严重度 | 问题 | 影响范围 | 核验 |
|---|---|---|---|---|
| V1 | 高 | `get_app_proxy_url` 向渲染层返回含明文密码的代理 URL，未校验调用窗口（`proxy/mod.rs:413`） | 全平台，所有可调用该命令的窗口（含 `plugin-*`） | 子审计报告，未复核 |
| V2 | 高 | 远控打开的浏览器（`mobile/desktop/browser.rs`）用普通 Tauri WebView，不走隔离的浏览器服务：不检查保留地址（`localhost`、`127.*`、`0.0.0.0`、169.254.169.254 均放行），不走浏览器代理，无权限/弹窗/下载防护，与主壳共用 profile 和协议 | 桌面端，可由手机、IM 远程触发；远程调用者可让桌面访问内网/云元数据并截屏回传 | 已核验：`normalize_browser_url` 与 `on_navigation` 只检查协议；"共用 profile、`tauri.localhost` 可加载应用源"为子审计推断 |
| V3 | 高 | 本地代理转发器（`proxy/forward.rs`）HTTP 上游分支只处理连接上的第一个请求，之后用 `relay()` 裸转发，且未注入 `Connection: close`：同连接后续请求绕过 `is_reserved_target()`，并把本地 `ProxyToken` 原样泄露给上游代理 | Linux，且仅限配置了上游 HTTP 代理时（SOCKS5 分支会强制 `Connection: close`） | 已核验 |
| V4 | 高 | `is_reserved_address()` 用字符串匹配，未解析 IP：`[::ffff:169.254.169.254]`、`[::ffff:127.0.0.1]`、`0.0.0.0`、`[::]`、`*.localhost`、`fd00:ec2::254`、`100.100.100.200` 均可绕过；无 DNS rebinding 防护；保留端口仅 1980，不含 Taomni 自身回环监听端口 | 全平台；导航、子资源、下载重定向、代理转发、本地 HTML 网络层均依赖它 | 已核验 |
| V5 | 高 | 子资源（fetch/XHR/图片/WebSocket）保留地址防护缺失：Linux 仅在 Response 策略拦截（直连模式请求已发出）；macOS 无子资源钩子；Windows `WebResourceRequested` 不覆盖 `ws/wss` | 全平台；网页可探测本机和内网服务，实际限制取决于路由模式 | 部分已核验：Linux/Windows 代码已读；"Response 策略不覆盖 fetch/XHR"为子审计对 WebKit 行为的判断 |
| V6 | 高 | Linux WebKitGTK 未启用进程沙箱（全库无 `set_sandbox_enabled`） | Linux；渲染进程以用户全权限运行，渲染器漏洞可直接读 Vault、SSH 密钥等 | 已核验（grep 无结果）；"默认关闭"为子审计判断 |
| V7 | 高 | Windows WebView2 启动参数显式关闭 SmartScreen（`msSmartScreenProtection`） | Windows；无钓鱼与恶意下载信誉检查 | 已核验 |
| V8 | 高 | 下载无来源标记：`write_provenance` 在非 Linux 为空实现，Windows 不写 `Zone.Identifier`，macOS 不设 `com.apple.quarantine`；引擎托管下载是逐字节复制到 `.part`，原生引擎写上的标记会丢失 | Windows、macOS；下载的可执行文件/Office 文档绕过 SmartScreen、Protected View、Gatekeeper | 已核验（`publish.rs`） |
| V9 | 高 | 无危险文件类型提示、无 MIME/扩展名一致性检查、无下载频率限制；引擎托管下载在用户选择保存路径前就开始写盘，且无大小上限 | 全平台；恶意网页可刷满磁盘或刷屏另存为对话框 | 子审计报告，未复核 |
| V10 | 高 | `sanitize_download_filename` 只过滤 Cc 类控制字符，不过滤 BiDi 格式字符（`U+202E` 等）；用户选定保存路径不拒绝 Windows `:` 备用数据流和保留设备名 | 全平台，Windows 更严重；`invoice_\u202Efdp.exe` 显示为 `invoice_exe.pdf` | 已核验：BiDi 缺失；路径检查缺失为读 `resolve_target` 所见 |
| V11 | 中高 | `classify_navigation_url()` 不拒绝带 userinfo 的 URL（`https://trusted@evil/`），后续事件函数调用 `validate_web_url` 会拒绝并静默丢弃，地址栏可能停在旧地址而页面已导航到新站点 | 三端，取决于具体引擎的 URL 表示 | `decide.rs` 与 `policy.rs` 差异已核验；实际可利用性依赖引擎行为，未验证 |
| V12 | 中高 | 托管下载器先跟随最多 10 次重定向，之后才在 `transfer.rs` 比对最终 URL：允许 HTTPS→HTTP 降级；保留地址检查可被 V4 绕过，形成盲 SSRF；macOS/Linux 原生下载同样先跟随重定向 | 全平台 | 子审计报告，未复核 |
| V13 | 中高 | Windows `clear_site_data()` 在视图仍存活时清掉环境键，之后切换代理不再提示"需要重启视图"，现有标签继续走旧出口 | Windows；例如切换到代理后已打开标签仍直连 | 子审计报告，未复核 |
| V14 | 中高 | macOS `clear_site_data()` 在本次运行尚未打开任何视图时直接返回成功，不会删除磁盘上持久化的 WKWebsiteDataStore | macOS 14+；用户以为已清除登录态/Cookie，实际仍在 | 子审计报告，未复核 |
| V15 | 中 | 本地代理转发器 URL 解析与上游不一致：校验用 WHATWG 解析，转发的是原始字符串；含 `\` 的目标（如 `http://a\@169.254.169.254/`）可绕过校验 | 仅 Linux 上游 HTTP 代理场景 | 子审计报告，未复核 |
| V16 | 中 | Windows WebView2 加固缺口：未处理证书错误事件、内置错误页保持开启；未处理 Basic/NTLM/客户端证书认证请求；WebMessage/HostObjects 未关闭；未禁用脚本对话框；WebRTC UDP 可绕过代理；代理主机名允许 `;`、`"`，可注入 Chromium 命令行参数 | Windows | 部分已核验：SmartScreen 参数与 `browser_arguments` 已读；其余为子审计结论，未找到对应处理器注册，但未做完整验证 |
| V17 | 中 | Windows 弹窗外部协议白名单含 `vscode:` 等，经 `ShellExecuteW` 打开；确认提示不显示完整 URI；第三方 iframe 有手势时可自动打开带 `window.opener` 的弹窗 | Windows | 已核验：白名单、`ShellExecuteW`、`popup_requested` 流程已读；"提示不显示 URI"为对通知字段的推断 |
| V18 | 中 | macOS 加固缺口：无认证挑战处理（可能触发 Keychain/NTLM）；子框架导航覆盖主框架状态；直连模式下系统代理开启后仅检查一次；WebRTC 可绕过代理；父视图使用裸指针，Network.framework 对象泄漏 | macOS | 已核验：delegate 无认证挑战方法，`handle_navigation_policy` 不判断主框架；其余为子审计结论 |
| V19 | 中 | Linux 加固缺口：允许 modal 对话框（网页循环 `alert()` 可冻结 GTK 主线程）；全屏已开启但未接管事件；WebSQL 开启；ITP 与第三方 Cookie 策略未设置；`authenticate` 只比对 realm，不核对主机和端口 | Linux | 已核验：`set_allow_modal_dialogs(true)`、`set_enable_fullscreen(true)`、`set_enable_html5_database(true)` 在 `configure_settings`；`handle_authenticate` 仅比较 realm |
| V20 | 中 | 代理转发器无连接数上限；请求头 20 秒超时按每次读取算而非总时限；转发中连接无空闲超时，本机进程可耗尽转发器资源 | Linux | 子审计报告，未复核 |
| V21 | 中 | 存储层：加密密钥明文放同目录（`browser/private/key`），不用 DPAPI/Keychain/Secret Service；Windows 不设 ACL；`site_hash` 为未加盐 `SHA-256(host)`，与注释"加盐"不符；清除历史后 SQLite 空闲页可恢复（无 `secure_delete`）；`taomni.db` 书签 URL 明文并进入备份；设置 `TAOMNI_QA_DEBUG_BROWSER` 后 release 版也会向 stderr 打印完整 URL | 全平台，主要影响本机多用户、备份、取证场景 | 已核验：密钥与数据库同目录、`site_hash_of`、调试日志；其余为子审计结论，未复核 |
| V22 | 中低 | Windows 上 `open_no_follow` 不设 `FILE_FLAG_OPEN_REPARSE_POINT`，存在符号链接与 TOCTOU 窗口；哈希校验与重命名之间，共享目录里的其他进程可篡改文件 | 主要在 Windows 和共享目录 | 已核验：`open_no_follow` 实现；其余为子审计结论 |
| V23 | 中低 | 恢复下载时，对 Range 请求返回 200 的响应会清除或替换原期望摘要，使被替换文件被标记为已校验 | 全平台，需路径上攻击者或被入侵镜像 | 子审计报告，未复核 |
| V24 | 低 | SOCKS5 带凭据时仍接受"无认证"方法；令牌比较非常量时间；密钥和代理密码内存不清零；Windows `--proxy-server=` 出现在进程命令行 | 全平台 | 子审计报告，未复核 |

## 二、本地 HTML 预览（自查，覆盖不完整）

**做得好的部分**
- CSP 使用 `sandbox allow-scripts` 与 `default-src 'none'`，形成不透明源。
- 文件走一次性授权，60 秒过期，并校验文件身份。
- 目录访问采用逐段无跟随（no-follow）打开。
- 环回监听校验 Host，限定 `127.0.0.1`，只接受 GET。
- 网络请求经本令牌绑定的代理传输，限制重定向、大小、并发与总预算。

**风险点**
- 桥脚本 `html_bridge.js` 与作者脚本同在一个 JS 世界，脚本默认开启。页面脚本可读取或伪造 `taomni-html-preview` 消息（含令牌），伪造"external"链接确认弹窗（仍需用户再点确认）。严重度低到中。
- macOS 上令牌经环回 URL 传递，持有令牌的本机进程可读取该预览资源；令牌为 128 位随机数，可行性低。
- 本地文件模式默认开放入口文件同目录及子目录的全部文件（设计意图），脚本开启时可读取。`rewrite.rs` 自注明"仅尽力而为的 URL 中介，不是安全边界"。

## 三、与主流浏览器的差距

| 能力 | Chrome / Edge / Firefox | Taomni |
|---|---|---|
| 进程沙箱 | 强制 | Linux 未启用 |
| 钓鱼与恶意下载检测 | Safe Browsing / SmartScreen | 无，Windows 还主动关闭 |
| 下载来源标记（MOTW、quarantine） | 总是写入 | Windows、macOS 缺失；引擎托管下载还会丢失原生标记 |
| 危险文件类型提示 | 有 | 无 |
| 内网与元数据 SSRF 防护 | 在 IP 层判断（含 IPv6 映射、DNS 重绑定、私有网络访问限制） | 仅字符串匹配，可被多种方式绕过 |
| WebRTC 与代理 | 有策略控制 | 仅 Linux 关闭了 WebRTC |
| 静态存储加密 | 系统密钥保护 | 密钥明文放同目录 |
| 站点认证提示 | 浏览器 UI 管理 | Linux 全部取消；Windows、macOS 未处理 |

## 四、修复优先级建议

1. V4：改为解析 IP 并统一判断（回环、未指定、链路本地、IPv4 映射、`*.localhost`、元数据地址、本程序动态端口）；其余多项防护依赖它。
2. V3：HTTP 上游分支加 `Connection: close` 并剥离转发器令牌，或逐请求循环解析。
3. V2：远控浏览器走受保护的浏览器服务，至少加保留地址校验。
4. V1：核实 `get_app_proxy_url` 调用方，不返回明文密码，并校验调用窗口。
5. Windows：补 SmartScreen、证书错误、认证请求、WebRTC，严格校验代理主机名。
6. 下载：写 MOTW 和 quarantine，过滤 BiDi，增加危险类型提示，限制预确认写盘的大小与并发。
7. Linux：启用 WebKit 沙箱，处理脚本对话框。
8. V13、V14：修正清除站点数据逻辑。

前端壳/授权与本地 HTML 两块待额度恢复后补做子审计。
