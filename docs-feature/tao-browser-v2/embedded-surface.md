# TASK-02C · 三端工作台离线画面对照

2026-12-31 · feat/browser-v2 · BLOCKED，未取得原生运行证据。

## 入口和范围

仅 `vite build --mode qa` 将 CEF QA 入口编入 Tao Home 顶栏。显示期间保留首页控制器和会话，隐藏首页交互并暂停其键盘处理。退出后焦点返回入口。正式包不加载此模块，也不注册在线 Browser、启动 CEF 或接管系统链接。

本轮实现 B1 候选。外部受控 CEF 实例在本地绘制文档，可信 WebView 通过一次性配对接收 800 × 500 RGBA 画面。只接受 `notes` 和 `reading`，以及对应的 `taomni.qa/` 别名。每个标签独立使用一个 CEF browser，最多同时八个。内容是编译进候选的两个离线 HTML 文档。输入不拼接成 URL 或网页脚本。没有通用网页请求、代理凭据、权限提示、剪贴板、下载、持久身份或产品安装入口。

## TASK-02D · 无痕标签

普通标签使用本次运行的全局请求上下文。每个无痕标签创建独立的内存上下文。在空白浏览器创建前后核对全局标记、空缓存路径、实际绑定及与各标签的存储共享关系。检查包含异步关闭中的标签。检查通过前不加载文档，工作台没有内容输入面。控制器拒绝错误、重复或缺失的隔离回执。用例覆盖新建与关闭后返回原普通标签。仍需在签名环境验证同站 Cookie、缓存、站点存储及关闭后的磁盘残留。

## 监督边界

- Windows x64 采用独立的 `install-workbench` 授权范围。先执行原有签名包、LPAC、D3D11、空白页、固定网页和输入回执检查。原有 25 秒期限保持到工作台放行为止。交互对照总时限为 180 秒，心跳上限仍为 3 秒。关闭前再读取进程树，原有 Job 清理、信任恢复和卸载要求不变。旧的 `install-osr` 仍会拒绝交互对照的命令和回执。
- Linux x86_64 采用独立的硬件 ANGLE GL 候选。沿用受保护的 zygote、独立服务命名空间和附加系统调用过滤。保留早期 GPU 沙箱和失败终止。此前 CPU 与 SwiftShader 的空白对照均没有改为网页放行路径。初始进程权限检查不能证明 Chromium 在派生进程后已撤销全部能力。保留 CAP_SYS_ADMIN 或缺少 broker 身份证据时仍须拒绝。
- macOS arm64 和 x86_64 分开构建。按 [CEF 的 macOS 主程序](https://github.com/chromiumembedded/cef/blob/89004482e7003e635a6178275ac8c294c1512103/tests/cefsimple/cefsimple_mac.mm)和[辅助进程](https://github.com/chromiumembedded/cef/blob/89004482e7003e635a6178275ac8c294c1512103/tests/cefsimple/process_helper_mac.cc)组织框架加载、应用事件和 helper 沙箱。使用 ANGLE Metal。CMake 依据 SDK 分角色生成 app bundle。需要原生 AppKit 编译、嵌套签名、实际进程沙箱和图形验证。
- Linux 和 macOS 共用 `posix_observer.py`。其输入是签名运行器持有的独立进程观测接口、已连接的父子 Unix socket 和一次性私有工作目录。未接入签名安装及独立平台观测提供方前没有可独立执行的放行入口。匹配包、子进程、实际硬件、离线边界、无拒绝项和完整进程树都要在三次心跳中成立。此接口不为缺失的数据合成成功观测。

## 操作和验证

- 受控运行器使用 Python 3.12、Pillow 和 websockets 16。为每次配对生成独立的 32 字节随机数，通过私有输入向控制器传递 64 位小写十六进制串。控制端只在 127.0.0.1 临时端口接收本平台 Tauri origin。首条消息匹配后停止接受新连接。配对码不进入 URL。
- `TC-BV2-012` 的 `TAOMNI_QA_CEF_SURFACE` 指向报告目录外的私有一次性文件，内容为十进制端口、点号和上述随机串。运行器负责私有文件权限和结束清理。不得把文件、原始 WebDriver 输入或配对码作为产物上传。只有外部控制端已取得独立授权并准备好时才选择该用例。
- 标签切换递增序号，隐藏和失焦释放 CEF 焦点。旧帧只能释放对应的单帧缓冲，不能覆盖新标签。内容可点击、滚动、提交普通文字和中文组词结果。当前只接受 BMP 字符，未验证候选窗位置、物理键盘、跨屏 DPI 和系统级输入。计时从监督端发送前到 WebView 确认，不能当作输入至屏幕显示延迟。
- UI-INP-02/06/07、UI-TAB-02/05、UI-FOC-02、UI-SRF-01。地址栏 Enter 提交，Esc 撤销，组词期间不触发提交。标签栏使用方向键和 Home/End。焦点在验证面板内时 Ctrl 或 Command 配合 L、T、W 操作当前面板，Ctrl+Tab 循环。未注册系统菜单加速键。需独立检查 AppKit 菜单和工作台全局快捷键冲突。没有新增 §9 例外。
- `surface/sdk.py` 按每个平台的归档长度和 SHA-256 校验已下载的 CEF 158.0.7 minimal SDK。macOS 两份摘要在本地下载且与[上游索引](https://cef-builds.spotifycdn.com/index.json)的文件大小与 SHA-1 匹配后记录。交叉编译只覆盖 C++ 翻译单元。不得将其计为已链接、签名、安装、启动、已显示或通过 G-CEF-01。

### Windows 签名工作台的首次完整离线运行

2026-12-31，本机 Windows 11 Pro 26300、CEF 158，在 `ee8ec7ba115166d3153ef474e846766632191f21` 运行 `install-ac12-workbench`。标准 AppContainer 与 ANGLE D3D11On12 需要显式选择。前次失败和其他路径的限制见[图形对照记录](windows-osr-comparison.md)。本次使用当前用户一次性公钥，检查初始拒绝、信任生效和移除后再次拒绝。未向系统证书库写入私钥。

- GPU PID 52452 和网络 PID 52468 均未替换。484 毫秒读回不透明白帧，765 毫秒读回固定 HTML。CEF 接收点击与字符 y，875 毫秒收到可信输入及焦点确认，890 毫秒收到变化后的画面。离线复核重读三个 1600000 字节 BGRA 文件，像素、进程和生命周期判据均通过。
- Windows Release QA 应用 `com.taomni.app.qa` 的 TC-BV2-012 通过全部 36 步。错误配对被拒绝，重新配对后可在笔记页点击和键入，外部 URL 被拒绝，阅读页、普通标签切换与恢复、无痕标签和退出焦点均通过。打开 3 个标签，其中 1 个无痕，最多同时 2 个。工作台收到并确认 18 帧，共 28800000 字节，19 条命令。每帧确认最长 32 毫秒，不代表输入延迟或性能预算验收。
- 退出时收齐 closed、shutdown 和 normal-exit，耗时自启动起 5672 毫秒。11 个进程均返回 0，清理前 Job 已空，容器已恢复。临时信任移除并复核后，Core 卸载成功。私有配对文件、临时安装和工作台会话均已清理。控制器复核为 CONSISTENT。

本机原始记录在 `qa-ui-auto-report/_local/`。引擎目录为 `bv2-cef-qa/candidate-0d2b05cf66925b02/run-60b89fb1a0c444d8`，工作台目录为 `bv2-session-native/run-20261231-173425-166648100`。

| 记录 | SHA-256 |
| --- | --- |
| 签名模块归档 | `c740dac18bdaf4a0158233f63e4156f80cad99d353e1b79bcb53a2776277aa71` |
| build.json | `162a2aefa9d8ba98f165f7e364d66a04a35b0ee403c592174033fcd107e7788a` |
| 控制器 | `d3e6e0d3a02425a26993fa80b839edebf63a89bdbe3d043dd44f3267baf76e20` |
| run.json | `656a168c9ec4ce6ab9de3179a559deba106a8f6929b5ea27519a19942d2a2160` |
| package.json | `ded92f53b5288e1a49acc8cb6dcc65cd90ed13e2ca4d4dd7d028bf6a9cb807a1` |
| engine.json | `bc66fed3c8744d3685724b7e0e4f2cc12175a07e4740c3979e5ef7c9861d35ce` |
| QA Release 程序 | `69e188ece10151864649cf01473cc773fd4b13f52f867f051a99ce1c923406b0` |
| TC-BV2-012 | `e780949b829b0d07bff2cf1de7e3c9899d2251ae107e31f5d863287af7866c7f` |
| summary.json | `514b0fc502081c183e70019db07b5960d2148b66d31e070ea691c1662722c07b` |
| runner_receipt.json | `3a75a939eebe4651f03b72a0cc11c9340a04b3649fe416f20b9de4605a624af9` |

此证据限于隔离工作台和编译进程序的离线 HTML。尚无 LPAC、直接 D3D11 稳定性、系统级键鼠或 IME、正式插件加载、公网访问和三端生产验收结论。TC-BV2-WIN-001 和 TC-BV2-WIN-002 保持独立。

### Linux 与 macOS 的原生构建检查

手动运行 Native QA Smoke 时，`browser_posix_build=true` 只启动 Linux x64、macOS ARM64 和 macOS Intel 三个独立任务。该选项默认关闭，普通手动执行和定时任务仍运行原有的冒烟测试。三个任务只读检出同一来源，各自核对处理器和 SDK，编译插件页面对象、链接 QA 程序，运行不依赖 CEF 进程的管道和命令测试。macOS 还检查 Framework、主程序和五个 Helper 的可执行文件。任务不导入证书，不启动 CEF，不上传 SDK 或应用包。

分别核对每个 `browser-build-*` 产物中的 `build.json`，包括提交、镜像、平台、SDK 摘要、已完成步骤、可执行文件摘要及 `passed`。构建通过仍须单独完成运行时验签、沙箱、画面和输入验收。

三端的编译检查也会把七个正式页面对象与同一 SDK 的 CEF wrapper 一起链接为临时库，保留对 RunEngine 的引用，禁止未解析符号。Windows 只在 `candidate.py --compile-only` 模式构建它。POSIX 记录 `engineLinkSha256`，Windows 记录 `engineLink`。该库没有浏览器启动入口，不装载、不放入签名包，构建完成后随临时目录删除。
