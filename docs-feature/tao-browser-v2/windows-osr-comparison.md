# Windows CEF 沙箱与离屏输入对照

2026-12-31 · TASK-02A / 02B · **G-CEF-01 BLOCKED**

本轮在 `dccc8375f` 基础上开发。系统报告 Windows 11 专业版 x64 build 26300，AMD Radeon Graphics。记录只覆盖本地编译、单测和静态检查。未启动 CEF、安装或签名插件、改变证书信任或执行原生用例。没有 Windows 10、实际显卡、系统输入或网页访问的通过结论。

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
