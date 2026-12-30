# Linux CEF 签名安装与进程实测

各次结果分别绑定清单、安装器输入和原始收据。摘要均为 SHA-256。沿用[隔离原型的安装、运行和复核规则](cef-linux-observations.md)，平台是否获准以 [G-CEF-01](g-cef-01-review.md#linux-controls) 为准。签名仅用于本地 QA，未修改产品信任根。

<a id="linux-faults-1"></a>
## 02A · 十项完整签名包拒绝及恢复 · 2026-12-30

Linux x86_64，`ee73da7e2`，[原型 15 同一清单](cef-linux-observations.md#linux-signed-15) `fad6e6bfba027453d52f20aff83fd424c417dad422f3cb475547df9e4ef253c6`。`cef-faults1` 从 12:30:22 到 12:59:39 UTC，收据 `a192d6270b2256150ac9a2b2ca1b37325a49b2c691bec8e508ae35dc34376128`。用单独保存的摘要和 `fault_records.py` 复核了收据、日志及各次拒绝。

1. 初装 `0.0.1-qa.1`，归档 `3ea062d21715eb80578b2d20a211611f0e5182565ebda3dd6c4052f54f2e681d`。
2. [三项通用验证、七项 Linux 入库检查](cef-linux-observations.md#linux-signed-refusals)均在预期阶段拒绝。每次另起安装器进程核对活动指针不变、新版本不存在、原数据仍在。没有把校验器崩溃或通用签名错误算作指定拒绝。
3. 使用相同目标版本 `0.0.2-qa.1` 正常升级，归档 `bd86341231353f34beb60ea7915457fbcc3e953b64550c91afac8bfc006a4d51`。两份健康包各 1,607,165,235 字节。回退、再次验证、重新物化及卸载后保留数据均通过。全程未启动 CEF。

`d48607c33` 的安装器 3,242 个输入与本轮一致。`linux-cef-inputs85` 在外层用户映射中无法验证临时卷的 root 所属关系，按规则拒绝。`linux-cef-inputs85-host` 在原用户命名空间内由普通用户重放三份固定摘要。独立临时卷上实测写满（errno 28）、禁止执行和只读拒绝，恢复后通过。此为 TC-BV2-010 的前置核对，完整 Native 用例单独计数。

<a id="linux-package-native-85"></a>
## 02A / 02B · 真实 Core 启动与重启 · 2026-12-30

`d48607c33`，Linux x86_64，`linux-fin9-n00/run-20261230-132623-198599095`。Native Release 源码摘要 `f8c9af17a6a14eda2a64f60b126908122cb86e9d9d6342595903961070a8e85c`，程序 `180fffe1ed13ea435bd1345fe3cf64e32904d08ca62506da8354f88dbcda743c`。复核 26 份产物。

普通用户控制器保留内核可见的临时卷属主。WebKitWebDriver 和真实 Core 位于独立回环网络内，控制器仅通过专用本地 WebDriver 端口连接。CEF 安装和进程证据来自独立固定的第 15 轮启动、第二次替换和第一次签名拒绝收据，并非在 Tauri 内加载 CEF。

- TC-BV2-010 全部 9 步通过，27.1 秒。实测 Core 启动与重启、旧数据标记、安装器输入、卷拒绝和恢复。
- TC-BV2-011 第 9 步失败，23.0 秒。重启后 Core 仍独立，六组启动均未交付文档。保留 `cef-engine.json` 与失败产物。

<a id="linux-signed-16"></a>
## 02A / 02B · CPU 图形驱动首次签名实测 · 2026-12-30

`fbc5bcca5`，Linux x86_64，glibc 2.41。234 项清单 `838ce7ccbb64f125b832e4fbe25318e80d904de2d91c5350968b4cba0bba3d04`，安装器 `ea491c6b2948324b6406832ab69bb41b21fbaa6e94d245bb36f0872f7c4ff9ad`，复核 3,242 份输入。13:09:03 至 13:20:35 UTC，`cef-lifecycle16` 收据 `145117364c7c877a13e594897e05ef6253df07cfe211de5984524f898c5cc9aa`，独立复核 39 份文件。

安装、11 项物化拒绝、同内容升级、回退、卸载及保留数据通过。26 项中断对照均通过，零流量、无关进程存活，清理前后均无所属残留。另一次不同入口版本替换 `cef-replace3` 收据 `cd3484aee238cbae210242434a81e6981a2ff27538998ddb387323736578fa73`，实测激活、拒绝过期副本、另起进程复核两个证明并回退。该对照未启动引擎。

| 通路 | 带请求守卫的应答次数（小宿主 / 直接入口） | 退出前记录 |
| --- | --- | --- |
| X11 | 1 / 1 | 仅小宿主取得可归属的空白帧 |
| XWayland | 1 / 2 | 同上 |
| 原生 Wayland | 1 / 2 | 两组各有四次 SwANGLE 初始化失败及两次 GPU 初始化退出 |

六组均记录六次 GPU 退出和连接中断，未放行文档，整轮返回 1。进程历史中两次 GPU 退出由内核确认为 SIGTRAP。六组都没有完整的三次采样，角色快照无可用 GPU 行。`linux-maps-16` 拒绝缺失样本，不能沿用旧动态库清单。静态系统依赖摘要 `b10c5dc6e525e34247471ff3e0f1685f111319b99c415c3fb16ccb2c1785fffa`。269 项软件清单 `2175cfd09c26e228bcdaaa62082422fcbc2b5489ea4c6f6f0258f8fc23ae1733`，488 条署名 `b2685767ecd6e78acf3d47767c3faa313b87c5220753c401dde60d8c835572af`，不代表再分发审批。

六个网络服务样本仅有一层 PID 空间。六个可与其父进程比对的 broker 提示均共享该父进程的 PID、网络与用户命名空间。另有一个提示缺少对应父样本。通用 zygote 的六个工作进程样本保留 CAP_SYS_ADMIN，六个 init 样本无能力，两者都只有外层过滤器。renderer 18 个和存储服务六个样本有两层过滤器。缺少的观测不外推。

`linux-swvk89` 将同一套加载器、驱动和 ICD 描述按三份固定摘要只读挂载到各自的隔离环境。仅调用 Vulkan 实例、设备枚举和销毁接口，X11、XWayland、Wayland 均识别到单一 SwiftShader CPU 设备并从映射验证两个文件，流量为零。该检查未创建显示表面，不能证明 Chromium 内的 EGL、合成或 GPU 沙箱可用。

<a id="linux-gpu-order"></a>
## 02B · 仅空白页的 GPU 启动顺序对照

锁定版本的 [GPU 初始化](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/gpu/ipc/service/gpu_init.cc#549)在提前沙箱时先进入沙箱再初始化 Ozone。[X11 后端](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/ui/ozone/platform/x11/ozone_platform_x11.cc#306)要求在进入沙箱前建立显示连接。这个顺序冲突值得独立对照，不能仅凭源码认定是上轮全部退出原因。

在独立安装器工作树用 `xvfb-run -a python -B probe.py CACHE NEW_REPORT --gpu-order-blank` 单独启动直接入口。控制器和客户端在认证连接中用独立挑战前缀与回执确定只能打开空白页。仅在这条通路使用 Chromium 原生 Linux 初始化顺序。保留只读安装、直启服务隔离、网络约束、独立 GPU、初始化失败即终止和全部外部观测。控制端、客户端状态机、导航入口和回执复核分别拒绝放行。单独收据不纳入六组常规启动，不能重试失败后自动切换。普通入口保留提前沙箱。

[GPU 参数传递表](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/content/browser/gpu/gpu_process_host.cc#262)包含 `gpu-sandbox-failures-fatal`。现要求子进程进入 CEF 前及三次独立采样时均仅有一次有效的 `yes` 设置。该选项仅控制[多线程初始化的失败行为](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/sandbox/policy/linux/sandbox_linux.cc#386)，不能证明过滤器生效。

两次构建清单均为 `7926b60be6ba371e6cb49d4f6c0221292df19bc824e1f7d10708fdcb3ee58102`，234 项，共 1,607,087,985 字节，仅两个可执行入口不同。223 项 Linux 原型测试和 28 项清单检查通过。实际签名对照另记。

<a id="linux-faults-2"></a>
## 02A · CPU 驱动候选的签名故障恢复 · 2026-12-30

`cef-faults2` 使用与第 16 轮相同的 3,242 个输入、安装器和候选。独立读回收据 `cfdfc7318abd5c5602f02bcde8da4368531ddbf3ee9ebe9d305e2972a2f91ace`，十项完整归档均被拒绝，原安装可恢复，同版本健康包重试、回退、保留数据和清理通过。该组没有启动 CEF。与第 16 轮启动和第三轮不同映像升级分别保留 15、39、6 份文件，已逐字节核对副本。安装器结果不能补齐启动样本。

<a id="linux-live-seat"></a>
## 02B · 控制器退出前核对原生 Wayland 画面 · 2026-12-30

此前只有退出后才可比对窗口缓冲和桌面输出。现在 Weston 14.0.2 的独立观察器在每次取帧前记下单调时钟。外部进程检查发送方、客户端 pidfd、只读密封缓冲区和两个完整画面的摘要，再向控制器交付有界记录。每轮新建无名、单向的 Unix 消息套接字。控制器在私有 PID 空间内要求对端不可见且 UID、GID 正确，逐条核对内核凭据，拒绝附带描述符和截断。启动 CEF 时标准输入指向空设备，发现被观察进程持有观察端点即拒绝。

第三次心跳采样后只读已到达的消息，不延长启动期限。不允许跳过先前的异常帧。要求三次角色采样中同一浏览器、同一启动时刻、同一窗口、同一位置、画面尺寸完整、序号连续、采集时间递增。收到空白事件后至少三帧，最后一帧距核对不超过 500 ms。该值只用于 100 ms 取样的诊断。复核时从原始记录重建当时已收到的完整前缀和时间区间，关闭后的帧不可补作启动证据。口令、画面和文件描述符不会进入控制器消息。

首次独立校准在取帧结束后才启动读取器，超出时限被拒绝。改为先在另一私有命名空间启动读取器，再运行校准客户端。保持时限不变，`linux-west-live92b` 纯白 4 帧通过，中央单个黑色像素和单个有色像素各 5 帧均被正确区分。三组核对时最后一帧的年龄分别为 121、59、26 ms。Linux 原型单元检查 230 项通过。工具链和校准程序均独立于 CEF。真实签名包的实时核对待验证，`wayland-surface-unverified`、客户端和独立复核端仍拒绝测试页。

<a id="linux-gpu-order-1"></a>
## 02B · 原生初始化顺序的空白页实测 · 2026-12-30

`4b6ba41e4`，`cef-order1`，234 个运行文件，清单 `7926b60be6ba371e6cb49d4f6c0221292df19bc824e1f7d10708fdcb3ee58102`。安装器 `a2de8ab17b3778a864c50f067f4e94abe43f4c3e57333b605572734d1a707aeb`。与 `441128acb` 的 3,243 个安装器和观测输入相同。收据 `8490b55e3c25b4cbec66dc4fb843d0d7076aeaff53aede81065ccda90eafb78e`。安装、同内容升级、回退、卸载和清理通过。单独读回 10 个文件时使用本轮原有输入、诊断词表和 Weston 观察版本。三组均完成直接入口挑战、三次带守卫心跳、停止回执和零残留检查。均未发出测试页。

| 直接入口 | 独立空白画面 | GPU 有效采样 | 观察 |
| --- | --- | --- | --- |
| X11 | 是 | 2/3 | 第一次与第三次 PID 不同，第二次缺失。有一次退出和一次致命错误。 |
| XWayland | 是 | 3/3 | 有致命错误，退出码不能代表 GPU 完成沙箱。 |
| 原生 Wayland | 否 | 3/3 | 有致命错误。没有可供放行的桌面画面。 |

八个有效 GPU 样本均请求沙箱失败即终止，各有八条线程，且每条线程都只有外层过滤器。网络服务、进程代理与通用 zygote 的独立条件继续生效。这一组不能替代常规六条启动通路。

[初始化时多条线程的处理](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/sandbox/policy/linux/sandbox_linux.cc#370)与[重查后终止](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/sandbox/linux/services/thread_helpers.cc#30)是待检验原因。此前词表只记录了致命错误，不追认实际原因。现在分开计数 GPU 多线程初始化、未能恢复单线程、线程未出现或未消失等固定消息，任一沙箱线程异常即否决。另分开记录 ANGLE、Vulkan 的固定失败类型，不导出线程名、参数、驱动路径或原始文本。

使用 `python -B gpu_order_receipt.py REPORT PIN` 从该轮完整原始目录和独立摘要复核。常规入口和诊断入口分别拒绝混合的收据、认证事件和运行选择。诊断入口继续核对安装器、签名归档、激活版本、摘要、对应画面和销毁日志。即使复核成功也只返回拒绝状态。Linux 原型 236 项单元检查通过。
