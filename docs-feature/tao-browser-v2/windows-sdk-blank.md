# Windows 原始 SDK 空白页对照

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

控制器只允许 deny，首次空白页审计后就终止进程。该对照使用真实 Core 安装器和单独的临时运行树，只为当前用户及本次网络容器提供运行目录的读执行权限。原始 SDK 收据带有 releaseEligible=false 标记。签名候选读取器拒绝这类收据。不能用它完成 TC-BV2-WIN-001 或 G-CEF-01，也不能由此推定正式签名链可用。TC-BV2-WIN-001 继续要求独立的受信签名验证、进程观测、实际画面和交互。
