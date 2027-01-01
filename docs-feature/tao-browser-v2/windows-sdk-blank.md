# Windows 原始 SDK 空白页对照

后续的 [NetworkService 启动记录](windows-network-startup.md) 追踪了 LPAC 的 COM 初始化失败，另列标准 AppContainer 的隔离对照。两种令牌的验收结论独立。

2026-12-31 在 Windows x64 的隔离目录中，对照 CEF 158.0.7 和 156.0.35。两份 minimal SDK 都经过锁定长度、摘要和版本检查。应用 DLL 和小型宿主根据当前代码重新编译。bootstrap 和配套程序保留原始未签名状态，检查 Microsoft 的 d3dcompiler_47.dll 签名。没有重写已签名的程序，也没有导入证书。

| 检查 | 158.0.7 | 156.0.35 |
| --- | --- | --- |
| Core 校验一次性 QA 插件签名并安装 | 通过 | 通过 |
| 启动并收到 bootstrap 版本及沙箱哈希 | 通过 | 通过 |
| GPU、存储子进程 | 均以 0xC0000135 退出 | 均以 0xC0000135 退出 |
| 控制器首次拒绝原因 | GPU 进程重复启动 | 观测到未通过核验的网络服务启动 |
| 测试文档 | 未放行 | 未放行 |
| Job 清空、临时 AppContainer 状态恢复、Core 卸载 | 通过 | 通过 |

本机记录在忽略目录 qa-ui-auto-report/_local/bv2-cef-qa 下的 sdk-blank-089fb049faad3c83 和 sdk-blank-3bf9062eac00b921。两次都未达到可验收的首帧。仅凭这些记录不能确定缺失或不可访问的文件，也不能推断显卡驱动有误。

## 运行边界

Windows x64 开发者环境可使用下列命令逐次运行。缓存必须已有对应的锁定归档。

```powershell
python qa-ui-auto-tests/native/browser-v2/windows/sdk_blank.py qa-ui-auto-report/_local/bv2-cef-preflight --cef 158
python qa-ui-auto-tests/native/browser-v2/windows/sdk_blank.py qa-ui-auto-report/_local/bv2-cef-preflight --cef 156
```

控制器默认使用 deny，首次空白页审计后就终止进程。该对照使用真实 Core 安装器和单独的临时运行树，默认只为当前用户及本次网络容器提供运行目录的读执行权限。原始 SDK 收据带有 releaseEligible=false 标记。签名候选读取器拒绝这类收据。不能用它完成 TC-BV2-WIN-001 或 G-CEF-01，也不能由此推定正式签名链可用。TC-BV2-WIN-001 继续要求独立的受信签名验证、进程观测、实际画面和交互。

## 2026-12-31 启动前拒绝检查后的本机复测

三份获准的 CEF 158 临时副本逐次使用 lpacChromeInstallFiles 读执行权限。每份 237 个文件复核通过。前两份未给网络启动目录另加权限。第三份另获授权，仅给本次网络服务 SID 对 network-startup 和 Dictionaries 两个空目录授予不继承的读执行权限。控制器禁止向原始 SDK 发出任何文档或交互命令。三次都已确认 Job 清空、AppContainer 状态恢复和临时根删除。

| 本地运行目录 | 模式 | 结果 | engine.json 的 SHA-256 |
| --- | --- | --- | --- |
| sdk-blank-3c783f84c4db9b85 | deny | GPU、存储退出码为 0，网络服务重启请求在启动前被拒绝。Cargo.lock 同步期间 Core 卸载命令未运行成功，外层清理删除了整个临时根。 | abc09a40d5aeccf22a9064bdeda7f5b0d126f8ede2fe1bf176f35037a4573a7a |
| sdk-blank-d585cb4487b1fdbb | registered-deny | 预建本次网络容器，收到窗口及两个 renderer 启动事件。Job 内 network 服务以 0x80000003 退出。重启被拒绝。Core 卸载通过。 | 3ffeec55186241e6ea3884fa133349862c4cd8a7c284cc337a63e5bf317836fa |
| sdk-blank-87c8b769ecc33715 | install-profile | 两个启动目录复核通过。收到窗口及两个 renderer 启动事件。network 服务仍以 0x80000003 退出，控制器拒绝重启。Core 卸载通过。 | 0ab3d324c9aefcf1ed4af3129bd10d71f3139c3c86462255536eec77838c5750 |

三份收据都未确认首帧。安装权限变化后，GPU 和存储进程的退出码发生了变化，仍不能推断 D3D11 合成已成功。仅更换网络服务的启动目录未消除退出。install-profile 和 install-osr 对照需要单独授权两个空目录的权限，不能通过选择比较模式自动取得授权。此次授权已用完。

## 单次安装权限实验

本机的独立硬件对照位于 [graphics](../../qa-ui-auto-tests/native/browser-v2/graphics)。在 VS 2022 x64 开发环境配置 CMake，构建 Release 后用 CTest 运行 hardware_bgra_readback。2026-12-31 本机成功创建硬件 D3D11 设备，功能级别 11.1。红色及白色两个 800 × 500 的 BGRA 纹理都通过 400000 个像素的逐点比较。程序不允许软件适配器，不访问显示器内容，不启动 CEF。该结果不能替代 ANGLE、沙箱或浏览器首帧的证据。

另获用户授权，对一份新的 CEF 158 临时运行副本做对照。该次使用 lpacChromeInstallFiles 能力替代默认的网络容器 SID 授权。只允许读取和执行运行文件。逐项检查 237 个清单文件以及运行目录和 locales，核对程序来源、安装证明、权限和文件摘要。没有修改证书库、用户配置和已安装版本的权限。授权已使用完毕，后续实验须单独确认。

本机记录位于 sdk-blank-73c8ce1b6810ac08。默认完整性和低完整性读取检查都通过。GPU 和存储服务在本次短暂观测中没有再出现 0xC0000135，两个渲染器进入进程记录。实测进程主令牌的读取检查与独立读取对照不同。没有取得 GPU 首帧或稳定运行证据。

启动 375 毫秒后收到网络服务启动事件，422 毫秒时收到未核验的网络服务启动事件。实际观测到的网络服务为 sandbox=none，中完整性，未进入 AppContainer。控制器拒绝继续，未加载文档。清理后 Job 剩余进程为 0，临时容器状态与启动前一致。运行副本清单和权限复核通过，Core 卸载测试成功，cleanup.json 中 removed 和 cleaned 均为 true。

随后将 Windows 隔离原型的子进程角色检查移到 OnBeforeChildProcessLaunch。请求未获准的角色、网络服务降级、出现禁用沙箱的开关或控制管道失联时，诊断进程在创建子进程前退出。原有外部观察器继续校验令牌、进程树和实际图形模块。上述实验发生在这次修改之前，不能作为修改后的实机启动证据。

更新后的 CEF 158 和 156 客户端均在 MSVC 编译通过，每版三项 CTest 全部通过。Windows 控制器的 194 项 Python 测试通过。没有重复使用这次临时副本授权，未重跑签名候选验收。
