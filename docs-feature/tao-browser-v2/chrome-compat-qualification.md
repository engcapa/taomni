# Tao Browser 兼容开发与资格矩阵

本记录对应 `feat/browser-v3`，V2 基线为 `09d56900f`，设计为 `1c83961f9`。以[增补稿](../tao-browser-chrome-compat-design.md)的 AC-C01～10 为验收条件。下表描述代码和准入条件。测试状态必须另有同平台、同包、同提交的执行回执。[历史 G-CEF-01](g-cef-01-review.md)及 [Windows 首发例外](windows-release-candidate.md)继续独立生效。

## 包身份和权限

Core 0.6.16 对应模块 0.2.0，保留 `coreApiVersion=1`、协议 1 和数据版本 1。签名比较使用一次性密钥、固定归档和平台，兼容组升级对照为 0.2.1，Windows 旧受控组保留 0.2.1-qa.1。只有 Windows 的 V2 基线有相应安装目标。Linux 和 macOS 的版本对照不能证明安装过 0.1.0。生产清单保持 Windows x64 范围，QA pin 不能进入正式目录。各轮留存模块版本、SDK、桌面标识、清单摘要、验签结果、角色与退出回执。

| 边界 | 准入、拒绝与回收 | 核验入口 |
|---|---|---|
| 宿主和命令 | 模块仅声明 `fs.dataDir`、`network.egress`。Core 检查本地窗口、激活对象、包摘要和代次。通用插件 IPC 仅开放状态、编辑、解析。常规调用不能指定启动凭据、诊断参数、代理密钥或发布路径。Agent 继续关闭 | `links/page.rs`、`plugin/frontend.rs`，TC-BV2-001、AGENT-OFF-001、COMPAT-006、013 |
| 身份和代理 | 每身份单独出口、网络复核和引擎。Core 的 Vault 密钥只用于本机独立代理密封记录，受绑定的编辑器只拿到配置状态和临时选择值。共享会话变更须先暂停引用者。无凭据手工代理仍按 V2 存储。带密钥的选择在便携文件中为 Reconfigure | `links/page/{application,independent,proxy_editor}.rs`、`local_policy.rs`，COMPAT-001、002，UI-001 |
| 设备 | 不新增通用截屏服务。仅 CEF 站点回调可申请当前文档设备许可。摄像头、麦克风分项确认，系统拒绝优先。桌面视频每次确认实际范围，不授权桌面音频。指示和停止依赖采集回执，停止超时关闭关联页面。禁用、切换、导航和关闭清理待决项 | `native/media_access.cc`、`pages/media.rs`，COMPAT-005、011，UI-003 |
| 沙箱 | 默认启用。本机询问偏好跨身份共享。Core 的逐次原生警告与临时启动绑定，确认后仅打开独立空白页。无密码、设备、下载、开发工具或恢复数据。正常启动失败不能切换到诊断 | `links/page/{prompt,launch}.rs`、`pages/diagnostics.rs`，COMPAT-006、007，UI-002、004 |
| 工具 | DevTools 独立 Client 禁止页面获得宿主接口或远程调试入口。B 原型单独构建，在新原生 Views 窗口左侧放置 Alloy 目标，右侧放置 Chrome 风格工具。原有 OSR 目标继续使用独立窗口。检查点绑定显示帧、文档和视口 | `native/{devtools,views_dock}.cc`，COMPAT-008、009、011，UI-005 |
| 源码 | 原始响应最多每文档 4 MiB、每引擎 16 MiB。无痕、诊断、no-store 不留存。按需读取当时的 DOM，通过静态只读视图呈现。切换不重新发起请求。丢弃过期回调，复制单独复核 | `native/{source_capture,page_source,source_view}.cc`，COMPAT-010、011，UI-006 |
| 本机数据 | 仅 `preferences.json` 列入便携备份。恢复更新 profile generation，失效路由复核和代理绑定。无痕、诊断临时根在确认进程已退出且所有权一致后才能清理。失联后显式恢复 | COMPAT-001、006、007、011～013，WIN-004 |

## 平台与出口

| 平台 | 比较构建的约束 | 不能据此判定的项目 |
|---|---|---|
| Windows x64 | 固定 bootstrap、标准 AppContainer、D3D11、Job 及签名库存。WFP 对每个运行副本先安装连接规则，再释放目标。受控 UDP 仅按校准的 H3、STUN、TURN 和第二端点准入。ETW 关联 PID 与出生时间。公网组单独使用仅 TCP 的策略 | 缺少 WFP 权限时拒绝启动，事件丢失时不得给出零流量结论。镜像不替代 Windows 10、11 本地与远程桌面。当前 bootstrap 不授予无沙箱启动资格 |
| Linux x64 | 带独立 zygote 策略和服务隔离的 SHA-256 固定 SDK、进程代次、seccomp 挑战、能力集和私有网关。按实际包限制 TCP、DNS、QUIC、STUN/TURN 与 ICE 连接。诊断保留外层隔离，单独检查进程树与临时资料 | 普通 SDK 没有可归属的 zygote 证明。分别记录 X11、XWayland、Wayland。嵌套合成器不证明真机屏幕共享，软件绘制不证明 Iris |
| macOS arm64、x64 | 原生 AppKit、签名主程序和 Helper，分别检查架构、沙箱、进程组、网络端点与退出码。现有包强制认证转发，清楚显示 restrictedFixture | 在可验证实际连接前的过滤能力就绪前，保留受限路径。不能宣称已验证原生直连、WebRTC 或 WebTransport。当前签名 Helper 不接纳无沙箱参数。临时签名不代表 Gatekeeper 和正式发行资格 |

比较和运行说明见 [QA 手册](../../qa-ui-auto-tests/ci/README.md#tao-browser-comparisons)。分别报告受控正常浏览、限制对照、诊断和公网。禁止将不同包的通过项拼成同一发行结论，禁止用浏览器模拟、静态检查或 dry-run 补足 Native 回执。
