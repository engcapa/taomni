# Windows CEF 沙箱与离屏输入对照

2026-12-31 · TASK-02A / 02B · **G-CEF-01 BLOCKED**

本轮在 `dccc8375f` 基础上开发。系统报告 Windows 11 专业版 x64 build 26300，AMD Radeon Graphics。最初的 SDK 构建仅覆盖本地编译、单测和静态检查。后续经授权进行[签名离屏对照](#2026-12-31-首轮签名和空白帧对照)和[离线工作台验证](embedded-surface.md#windows-签名工作台的首次完整离线运行)。Windows 10、系统级输入和实际联网仍未验收。

## SDK 和构建

[官方构建索引](https://cef-builds.spotifycdn.com/index.json)的 windows64 stable 包中，选用下列两个 minimal SDK。每个 SDK 单独编译客户端、官方 wrapper 和小宿主。保留 [CEF Windows 沙箱 bootstrap](https://github.com/chromiumembedded/cef/blob/master/docs/sandbox_setup.md#windows)。版本和兼容哈希须与实测启动握手一致。不会在失败后自动切换版本、禁用沙箱或修改 Core 依赖。

| CEF | Chromium | 压缩包 SHA-256 | 沙箱标识 |
|---|---|---|---|
| 158.0.7 默认 | 158.0.8127.108 | `023833365c59078555fc083642083dfdd047213bc91f2fbf54074089bfc3e9af` | `289b33a8be8a12a3` |
| 156.0.35 对照 | 156.0.8078.149 | `4220c0606d745d0b1e2f0e268dedb98843137e22466efde4e190094d9ea89699` | `3b66cadf26145637` |

156 输入的大小与 SHA-1 已同索引比对，SHA-256 来自本地计算。两个版本的运行文件名集合一致，CREDITS 摘要不同。156 不使用 158 的签名目录、Rust 绑定或许可文件摘要。供应商签名与再分发审查仍待完成。

在 x64 VS 2022 开发环境中使用 Python 3.11+ 和本地 SDK 缓存。以下命令只构建并运行两个不依赖引擎进程的 C++ 单测。编译产物在临时目录清理前记录摘要。

```powershell
$windows = "qa-ui-auto-tests/native/browser-v2/windows"
$cache = "qa-ui-auto-report/_local/bv2-cef-preflight"
python "$windows/candidate.py" $cache --cef 158 --compile-only
python "$windows/candidate.py" $cache --cef 156 --compile-only
```

两版各自通过 isolated_profile 和 refused_services。构建日志保存在本地 `qa-ui-auto-report/_local/bv2-dual-final.log`。进程、权限与画面验收需要独立的隔离环境。

## 三种单次对照

1. `install-window` 保留[原控制窗](cef-windows-observations.md#signed-installation-copy-on-windows-2026-12-29)。当时 NetworkService 两次返回 `0x80000003`。运行库读取和 LPAC 身份没有解释崩溃。
2. `install-profile` 保持窗口，用于单独检查启动目录假设。CEF [默认向子进程传递浏览器数据目录](https://github.com/chromiumembedded/cef/blob/89004482e7003e635a6178275ac8c294c1512103/libcef/browser/chrome/chrome_content_browser_client_cef.cc#L228-L239)，[启动时解析目录及 Dictionaries](https://github.com/chromiumembedded/cef/blob/89004482e7003e635a6178275ac8c294c1512103/libcef/common/resource_util.cc#L126-L141)。仅给本次 NetworkService 的包 SID 对两个新建空目录授予不继承的 RX，检查实际子进程参数、目录和 ACL。保留浏览器原 profile，不给它增加网络进程的启动权限。只有真实对照能判定这一变量与历史故障的关系。
3. `install-osr` 使用相同隔离目录，另选 ANGLE D3D11，关闭软件光栅回退，以 800 × 500、缩放 1.0 接收 CEF BGRA 像素。GPU 模块观察仅作佐证。先核对白帧、主文档、角色和心跳，再允许编译进客户端的唯一固定 HTML。独立检查页面背景和两个控件，发送一次固定点击和字符 y。要求输入框取得焦点、脚本确认可信输入、背景改变并读回新帧。核对四次进程快照与完整 Job 历史。拒绝网络或 GPU 进程替换、额外服务和未通过的角色。该输入走 CEF API，尚未验证操作系统键盘、IME、工作台呈现或公网访问。

以上每个模式单独安装运行，均要求[独立信任操作和恢复](cef-windows-observations.md#repeating-the-control-safely)。新模式分别使用 `READY-INSTALL-PROFILE` 与 `READY-INSTALL-OSR` 加对应证书 pin。保持原有系统签名验证、一次性目录、卸载和回收要求。旧授权不可复用。

## Native 回执

[TC-BV2-WIN-001](../../qa-ui-auto-tests/cases/TC-BV2-WIN-001-signed-offscreen.testcase.yaml) 从 Windows QA Core 启动、重启和保留数据开始，独立复核一个同提交的签名 `install-osr` 记录。按原目录结构在 `qa-ui-auto-report/_local/bv2-cef-qa/` 提供候选构建与运行回执。环境变量 `TAOMNI_QA_CEF_WINDOWS` 使用逗号分隔七项，按顺序为候选 ID、运行 ID、build.json SHA-256、控制器 SHA-256、run.json SHA-256、package.json SHA-256 和 engine.json SHA-256。前两项只写 16 位小写十六进制后缀，其余为独立保留的 64 位小写十六进制摘要。三个 BGRA 文件由 engine.json 绑定并重新核验像素。没有提供这些回执时用例不可执行。

## 标准容器的独立签名对照

仅限固定的 CEF 158 Windows x64。签名控制器的 `install-ac-osr` 和 `install-ac-workbench` 各自独立运行，分别要求绑定当次公钥 SHA-256 的 `READY-INSTALL-AC-OSR` 和 `READY-INSTALL-AC-WORKBENCH`。每份单独授权和恢复。继续使用一次性签名、WinVerifyTrust、Core 安装器、只读程序副本和两个无继承的空启动目录。工作台还需要单次配对。安装器、探针和产品均不负责修改证书信任。

[TC-BV2-WIN-002](../../qa-ui-auto-tests/cases/TC-BV2-WIN-002-signed-standard-offscreen.testcase.yaml) 只复核标准容器的 `install-ac-osr`，从 `TAOMNI_QA_CEF_WINDOWS_AC` 读取同一格式的七项标识。它要求历史进程和每次现场清点均具有独立容器 SID、低完整性、安装能力和标准包组访问结果，拒绝错误角色、非预期的进程替换和软件光栅回退。LPAC 的 TC-BV2-WIN-001 保留独立模式、环境变量和判据。任一检查缺失都无法相互代替。

### LPAC 评审结论

固定版本 [Chromium 网络沙箱配置](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/sandbox/policy/win/sandbox_win.cc#L427-L436) 没有授予 lpacCom。[微软对 LPAC 的说明](https://learn.microsoft.com/en-us/windows/win32/secauthz/implementing-an-appcontainer)指出 LPAC 使用 COM 需要相应能力。结合[网络服务启动实测](windows-network-startup.md)，STA 初始化被拒绝与这项差异一致。尚无受支持的原版 SDK 在相同策略下通过全部验证。

标准容器仍独立运行网络服务，但可访问向所有应用包开放的资源，扩大了可读范围。安装能力、指定目录权限和低完整性无法消除这个差异。保留 LPAC 作为发布要求。标准容器仅供显式选择的关闭状态候选，禁止启动失败后切换。上线前必须取得严格模式的签名验收，或单独批准安全策略变更并补齐文件、网络和身份隔离的实机回归。

## 2026-12-31 首轮签名和空白帧对照

`bb55fa251` 的 `install-ac-osr` 使用 CEF 158 和独立的当前用户 QA 信任。安装包摘要为 `420b5589af5f277fb9c59e9a7b3ff82df2cbe8a4ebdf0aaa466c0611c91cf84b`。初始无平台信任、WinVerifyTrust 生效及恢复后再次拒绝均通过。GPU 进程 40752 以 0xC0000409 退出，500 毫秒时监管器拒绝重复启动。未取得空白帧，没有放行 HTML 或输入。Job 清理后无进程，容器和信任恢复，Core 卸载并删除临时目录。离线复核保留 FAILED，engine.json 摘要为 `84ff5781984c3f42e130dad687c8a4e00d5522f2f6c8ad194c840ba4ed018d86`。

`sdk_blank.py --comparison network-ac-osr` 与签名模式分离。仍然需要单份或连续三份运行文件权限授权，以及 `--approved-empty-startup-rx` 的两个空目录授权。它只允许 800 × 500 白色 BGRA 帧、同一服务的五次本地数字地址应答和有序退出。当前版本的六次现场清点都要检查标准容器、私有启动目录、ANGLE D3D11On12 参数和图形模块。禁止发送导航、输入或工作台命令。即使通过也不能用于两个签名 OSR 用例。

原始 SDK 对照同样复现 0xC0000409。推迟 GPU 预热、补充系统程序目录环境变量均未解决。另一次诊断将离屏浏览器的创建推迟 500 毫秒，375 毫秒启动 GPU，422 毫秒确认配置，531 毫秒已出现第二次 GPU 启动。当时没有浏览器视图或 renderer。窗口创建和平台签名均非必要触发条件。

### 图形路径和平台差异

本机 Chrome 使用 Chromium 159，本次 CEF 为 Chromium 158。二者的 GPU 进程都曾加载相同版本的 amdihk64.dll。在 CEF 的直接 D3D11 诊断中，匹配二进制的符号把调用栈定位在 [GpuInitLegacy](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/gpu/ipc/service/gpu_init.cc#L579) 和 [ANGLE 创建设备](https://github.com/google/angle/blob/5325970247c108762b103c803fda46d81ce23c67/src/libANGLE/renderer/d3d/d3d11/Renderer11.cpp#L962-L973)。D3D11CreateDevice 经 d3d11.dll 和 amdxx64.dll 进入 amdihk64.dll，在偏移 0x15510 以 0xC0000409、参数 5 快速失败。尚不清楚具体哪个参数无效。未在此处发现工作台 UI、网页脚本或输入事件参与调用。

标准容器新增独立对照 `install-ac12-osr`、`install-ac12-workbench`。只允许 158，按各自名称绑定 READY 和签名。使用 [Chromium 的 d3d11on12 选项](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/ui/gl/init/gl_display_initializer.cc#L96-L97)，在 [D3D12 上执行 D3D11](https://learn.microsoft.com/en-us/windows/win32/direct3d12/direct3d-11-on-12)。每次核对实际 GPU 参数和 d3d11.dll、dxgi.dll、d3d11on12.dll、d3d12.dll，拒绝 WARP 和 SwiftShader。模块只能佐证路径，不能单独证明某块硬件实际执行。原有两个 WIN 用例仍要求直接 D3D11，失败不自动切换路径。

[Windows 离屏绘制](https://github.com/chromiumembedded/cef/blob/89004482e7003e635a6178275ac8c294c1512103/include/internal/cef_win.h#L105-L119)默认允许透明。测试明确请求不透明白色，等收到并写出实际白帧后才安排网络检查。第 19 次在 531 毫秒再次观察到第二次 GPU 启动。第 20 次带诊断观察器，1562 毫秒收到合格白帧，网络 PID 48796 连续应答五次，7640 毫秒完成退出，六个进程均返回 0。已恢复容器和临时安装，engine.json 的 SHA-256 为 `0ced4f339227747fe079bde061e4b07e5ac307686112cfb773fbb5b4f9f15429`。观察器会改变时序，本次不计入冷启动验收。

### 普通进程的连续离屏冷启动

第 21 组去除诊断观察器，首次运行在 500 毫秒出现第二次 GPU 启动，退出码 0xC0000409。第 22 组只增加 Chromium 158 支持的 [disable-skia-graphite](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/gpu/config/gpu_finch_features.cc)，继续要求 ANGLE D3D11On12、GPU 沙箱和禁用软件光栅回退。三次使用独立运行副本、新容器和新资料目录。首帧逐字节复核 400000 个白色不透明像素，六个现场快照各自验证 GPU、网络服务和隔离启动目录。

| 冷启动 | 网络 PID | 白帧毫秒 | 正常退出毫秒 | engine.json SHA-256 |
| --- | --- | --- | --- | --- |
| 1 | 43940 | 485 | 6563 | `85a0c369e16b494cd8c772a366cc91f25560d4d1b1e4a639a54f93302a6de7dc` |
| 2 | 45592 | 547 | 6625 | `273693c5327fd64a4a8ec3c5b3974953bee2734b7f02d09201c0eba182670f62` |
| 3 | 45764 | 672 | 6844 | `09f421ecfb8320d8c8db4a05686d33939ed11817e7006291a4b9b47a7c09241e` |

15 次数字地址 IPC 应答，18 个进程均返回 0，未重启 GPU 或网络服务。该结果仅适用于本机、指定图形组合和原版 SDK 离线控制。仍须区分短期可重复的配置和 AMD 模块内部故障的具体成因。

### 签名工作台首次配对

`6dddbf91f` 的 `install-ac12-workbench` 对照使用与第 22 组一致的图形参数。包 SHA-256 为 `38aa62ce1746b1d36535a7861f42d637bdba103162442b551c84085a0bc7f993`。签名安装、当前用户临时信任和工作台配对完成，453 毫秒收到空白主文档事件，GPU 50272 以 0xC0000409 退出，515 毫秒时记录第二次 GPU 启动。未收到合格首帧，TC-BV2-012 的第 8 步等待超时，输入和多标签未执行。回执 `8c0b65d30f82a1b32f0c11306f69ecaae53bc56a1f7aa5903e904e297c6e0d4d` 经离线复核为 FAILED。Job、容器、临时公钥、单次配对文件和安装副本均已清理。

后续控制器先检查完整的安装文件及权限，再请求单次工作台配对。配对之后依然核验 Windows 信任、程序摘要和控制器。授权或复核失败均不启动 CEF，连接随本次运行关闭。工作台原有等待限时和逐项输入、像素断言不变。

`network-ac-d3d11` 专用于原版 SDK 直接 D3D11 空白页，`network-ac-osr` 保留 D3D11On12。两组都使用标准容器、空启动目录、关闭 DirectComposition 和 Graphite 并拒绝软件回退。两个 SDK 入口均不接受文档或交互，不能计为签名验收。

### 跨安装复核

第 24 组直接 D3D11 的空白对照关闭了 Graphite，516 毫秒时仍出现第二次 GPU 启动。`ee8ec7ba1` 的[签名工作台](embedded-surface.md#windows-签名工作台的首次完整离线运行)在标准容器和 D3D11On12 下首次完整通过。随后在同一提交第 25 组重建独立 SDK 安装包，使用相同图形配置。第一次冷启动在 500 毫秒再次请求 GPU，初始进程以 0xC0000409 退出，控制器终止该组。已校验安装文件、清理进程、恢复容器并卸载。通过与失败分别保留。直接 D3D11 的诊断栈不能替代本次调用栈，跨包稳定性仍未通过。

默认关闭的 Windows 正式引擎保留直接 D3D11 和 LPAC 默认值。仅 158 可由原生启动方在显式标准容器实验中选择 D3D11On12。标准容器要求独立的图形验证回调，校验目标后端并拒绝重复启动。只有收到网络服务应答且监管方确认 GPU 后才能绑定会话，运行期间持续检查。Windows 视图使用不透明白色背景。此代码走引擎链接与单元检查，工作台 QA 启动的仍是隔离探针。

### 两条 ANGLE 路径的异常位置

在同一台 Windows 11 主机上，使用 [CEF 158 对应的 DLL 与发布符号](windows-network-startup.md#定位崩溃) 复核两次 SDK 诊断。第 17 组使用当时的直接 D3D11 配置，第 26 组使用 D3D11On12。每次仅观察本次 Job 中的 GPU 子进程。异常观察器会影响时序，两个样本都不计入启动或签名验收。

| 组 | ANGLE 创建设备时的调用路径 | engine.json SHA-256 |
| --- | --- | --- |
| 17 | `libcef+0x78ca36` → `d3d11.dll` → `amdxx64.dll+0xb5df6` | `b1cf76047c852aa49cd0a1e68915e9dcda161efb814eaf63a725757b6abff516` |
| 26 | `libcef+0x78cfad` → `libcef+0x6027f6c` → `d3d12.dll` → `D3D12Core.dll` → `amdxc64.dll+0x1bdaa1` | `31d11fe0e8e4b66a35eb039275a9124ffa94ce2ff0e3097621da0b19b4d070f9` |

两个栈都经过 [Renderer11::initializeD3DDevice](https://github.com/google/angle/blob/5325970247c108762b103c803fda46d81ce23c67/src/libANGLE/renderer/d3d/d3d11/Renderer11.cpp#L962-L973)。第 26 组还经过 [callD3D11On12CreateDevice](https://github.com/google/angle/blob/5325970247c108762b103c803fda46d81ce23c67/src/libANGLE/renderer/d3d/d3d11/Renderer11.cpp#L815-L841)。两条路径进入同一版本的 `amdihk64.dll` 后，连续六个栈帧的偏移相同，最终在 `+0x15510` 以 `0xC0000409`、参数 5 快速失败。本机该文件的描述为 Radeon Settings: Host Service。第 26 组在 422 毫秒请求启动 GPU，641 毫秒再次请求，未取得首帧。容器和运行目录均已清理。

这些记录解释了为何更换图形后端仍可能在首帧前退出。参数 5 表示无效参数类别，无法据此识别具体输入或责任方。第 25 组没有采集异常栈，不能仅凭退出码断言三组原因相同。本机保留 `qa-ui-auto-report/_local/bv2-windows-radeon-symbols.log`，SHA-256 为 `313784dbf2752190aed5df21fd8a1653b0311820213f337a557ab6324f42a322`。

### 隔离目录长度对照

在本机对原版 SDK 的 `network-ac-osr` 做额外诊断。使用 Windows 已存在的短文件名，逐一确认 8 个环境变量在改写前后解析为相同的本次私有目录。路径长度从 122–135 缩短到 68–78 个字符。没有更改可执行文件路径、用户数据目录参数、沙箱、访问权限或系统短文件名配置。该包装脚本仅用于定位，未加入产品或签名验收流程。

| 组及冷启动 | 结果 | engine.json SHA-256 |
| --- | --- | --- |
| 27-1 | 609 毫秒首帧，5 次应答，6 个进程正常退出 | `49ba2e573c39f493aaab3b704370c98f64af7f28267e9a7de3b542cb88759abe` |
| 27-2 | 594 毫秒首帧，5 次应答，6 个进程正常退出 | `5579defd7022a2d6b66d5590be541cfd44be44492cf0f4056990cbadc12ac581` |
| 27-3 | 547 毫秒再次请求启动 GPU，无首帧 | `3875661144e6f81ea239f803cae37e942b3afb104626c619f44921b83297b872` |
| 28-1 | 独立安装，531 毫秒再次请求启动 GPU，无首帧 | `d2ea771d4572a479901c7f5a91f53ef20d4a266e6deb01d764de28fa5c9c546d` |

两个失败样本中初始 GPU 进程均以 `0xC0000409` 退出。控制器在第 28 组首次失败后停止，未执行原计划的后两个样本。两组已退出并卸载，容器状态已恢复。缩短这些环境变量中的路径未能消除间歇性退出，保留原有目录配置。

### 两条 Direct3D 路径的独立硬件对照

在 VS 2022 x64 开发环境中，从仓库根目录运行下列 [CTest](../../qa-ui-auto-tests/native/browser-v2/graphics/CMakeLists.txt)。默认只构建原有 D3D11 检查。显式启用第二项后，另一个程序使用 [D3D11On12CreateDevice](https://learn.microsoft.com/en-us/windows/win32/api/d3d11on12/nf-d3d11on12-d3d11on12createdevice) 和直接命令队列。程序核对 D3D12 设备实际选择的适配器、互操作接口、纹理像素与设备状态，不允许软件适配器。两个进程串行执行，均不启动 CEF。

```powershell
$out = "qa-ui-auto-report/_local/bv2-dual-device"
cmake -S qa-ui-auto-tests/native/browser-v2/graphics -B $out -G "Visual Studio 17 2022" -A x64 -DTAO_CHECK_D3D11_ON_12=ON
cmake --build $out --config Release
ctest --test-dir $out -C Release --no-tests=error --output-on-failure -V
```

本机默认配置 1 项通过，双后端配置 2 项通过。已复核默认程序的导入表不含 D3D12。随后使用 [Windows QA 私有环境](../../qa-ui-auto-tests/native/browser-v2/windows/startup_policy.py) 的独立目录，逐次交换两个程序的执行顺序，各启动 8 次。16 次均返回 0，功能级别 11.1，分别读回 800 × 500 红、白两帧，每帧核对 400000 个像素。16 次均在读回后看到本进程已加载 `amdihk64.dll`。本机记录 `qa-ui-auto-report/_local/bv2-dual-private.log` 的 SHA-256 为 `6380a46428cb93dbb959fac636df6a91f5220709099354a02554940571fbd839`。

这说明本机能独立完成两种图形路径的绘制。该对照未使用 ANGLE、Chromium GPU 沙箱或工作台，不能判定 CEF 的稳定性。仅加载该模块也不足以复现崩溃。

### 直接 D3D11 的后续诊断

独立设备程序另做等长目录和加长启动参数两组对照，共 32 次均可画出并读回指定像素。隔离 CEF 158 的第 29 组启用 Chromium 的 GpuInitOptimization 对照，首轮仍记录 GPU 退出 0xC0000409。第 30 组撤销该设置，在 SDK 对照的 GPU 子进程命令行回调中增加一次只允许硬件的设备创建，仍在首帧前以同一代码退出。两组在首次失败时终止，未放行文档，已复核卸载和容器清理。未将两项实验加入候选配置。仅凭这两次退出码无法断言与第 17 组是同一调用位置。

### GPU 可执行文件目录对照

第 31 组只改 GPU 子进程的可执行文件目录，用 Windows 已有短名称指向同一次安装。直接 D3D11 在 516 毫秒收到首帧。原监管器逐字比较路径，拒绝记录该 GPU 的角色。此轮失败。第 32 组的 Job 观察器从核验过的目录独立计算短名称，限定 GPU 角色，核对文件名、展开后的绝对路径及文件身份。其余进程继续核对原路径。

| 第 32 组 | 首帧毫秒 | 正常退出毫秒 | engine.json SHA-256 |
| --- | --- | --- | --- |
| 1 | 563 | 6641 | `fcd631a6af901c1186f503603f26aeb289bea8ae8e49a10efa01109f73fefabc` |
| 2 | 516 | 6610 | `02f83da31369e949c17ae0a2440c46774f642e39bb1f8f07bc628c3ff48f28bc` |
| 3 | 500 | 6578 | `fd27f0f637859cb9877a514472d88a65722fe13151a77c54d19934c82160a5ab` |

三个 GPU 启动目录均为 92 个字符。空白帧逐像素复核通过。三个网络服务分别返回五次 IPC 应答，六个采样点的网络进程令牌均满足十个权限目标。18 个进程均正常退出。三次运行使用同一 SDK 安装和独立临时副本。缺少独立签名运行时，不能单凭此组结果确定 AMD 模块的具体参数或宣布问题已解决。

签名候选额外比对 GPU 可执行文件的卷序号和文件 ID，不改系统短名称开关。要求短路径的对照遇到无可用别名或身份不符时中止。正式引擎由 Windows 原生租约显式选择，默认关闭。

### 签名 D3D11 与正式引擎启动

提交 `5247079b8` 的 CEF 158 签名包在标准 AppContainer 中通过 `install-ac-osr` 和 `TC-BV2-WIN-002`。空白、HTML 和输入回显分别在 516、828 和 984 毫秒收到，1219 毫秒正常退出。6 个进程全部退出且退出码为 0。独立复核三份原始像素，重新验证临时公钥已移除和程序恢复不受信状态，Core 已卸载插件。对应签名构建回执为 `2a5dc0a5be153b66376b8837ed75957139814bc26ad6a276861690713f000c98`，引擎回执为 `bb3b2ca09675d1053ac69291b0d9ff4c732882fa40b5d37b1ec10e05ec451a8f`，Windows 本机 QA 运行目录为 `run-20261231-183926-426339400`。

同一构建进入正式 RunEngine 的首次直连时，主进程报告启动 GPU 后以 76 退出。没有 GPU 子进程或站点请求。对照 [Chromium 的启动顺序](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/content/browser/gpu/gpu_process_host.cc#L1414-L1421)，嵌入方的回调早于 [最终 use-gl 写入](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/content/browser/gpu/gpu_data_manager_impl_private.cc#L1253-L1274)。启动回调先验证主进程的明确选择，拒绝已存在的子进程冲突设置。监管器仍须验证真实 GPU 命令、图形模块、沙箱、进程身份，才能开放会话。

独立工作台运行 `run-20261231-184215-727835700` 的系统点击和英文 x 均送达。输入法组词开始事件出现两次，未收到完整提交，失败截图为 x你哈，原布局已恢复。保留本次失败。系统输入复测应在组词期间始终检查 Win32 前台和焦点归属，避免在每个按键之间向 WebView 发脚本。完整输入仍要求一次受信提交和 CEF 画面中的精确结果。
