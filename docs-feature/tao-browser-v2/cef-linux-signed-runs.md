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

<a id="linux-signed-17"></a>
## 02A / 02B · 保持早期沙箱的六组对照 · 2026-12-30

Linux x86_64，glibc 2.41，`4b6ba41e4` 的 3,243 项输入。与上面的初始化顺序实验使用同版安装器和清单。14:06:58 至 14:19:21 UTC，`cef-lifecycle17` 收据 `64756712ca816145336f980e6c78afa3d2bb387f74562be321455757a3204a41`，39 份文件复核一致。安装、11 项物化拒绝、同内容升级、回退、卸载、保留数据及全部 26 项中断对照通过。中断测试没有观测到流量、误杀或残留。不同版本的入口替换 `cef-replace4` 收据 `d37ae5a1872c3f6e132bb8be3cd03b4c4bb611dc8bd9b2b3e3967d9217ebcce8`，激活两个新映像后拒绝旧暂存副本，回退并保留数据。

| 通路 | 带请求守卫的应答次数（小宿主 / 直接入口） | 失败前可核对的空白画面 |
| --- | --- | --- |
| X11 | 1 / 1 | 仅直接入口 |
| XWayland | 1 / 1 | 仅小宿主 |
| 原生 Wayland | 2 / 1 | 无。SwANGLE 分别两次及四次初始化失败 |

每组均记录六次 GPU 退出和致命错误，连接中断，进程历史确认一次 SIGTRAP。没有可用的 GPU 角色样本。未放行文档，整轮返回 1。静态接收端记录 `791f53d19d01a55fe1cf1f709150104b638787e49129b954f4d117cf9083e860` 不能补齐运行时缺口，`linux-maps-17` 因缺少进程样本失败。

六个网络服务样本有两层过滤器，PID 深度为 1。另有六个未确认的子进程样本。通用 zygote 的六个工作进程样本均保留 CAP_SYS_ADMIN，六个 init 样本无能力，两者只有外层过滤器，PID 深度均为 2。16 个 renderer 和六个 storage 样本均有两层过滤器，PID 深度为 3。没有用局部成功替代三轮连续观测。

<a id="linux-display-blank"></a>
## 02B · 单独核查图形初始化与沙箱的顺序

在直接入口增加仅空白页的 `--display-blank`。控制端使用独立认证挑战。固定的只读标记必须和本包非可执行的 ICD 描述文件为同一设备、同一 inode。拒绝别的 inode、可写绑定和小宿主。该试验要求 Chromium 在独立 GPU 子进程保留沙箱，失败即终止，仅让合成器走软件路径，禁止 GL、WebGL 和 WebGPU。不允许普通入口回退到该命令。常规六组、ANGLE 初始化顺序和无 GL 诊断的三种收据不能互换。后两种都无权下发文档。

两次本地构建得到清单 `6390586ca2cae5d2765ba6fb4abaa089f4dd886251ea08540fff2d8d63dd790e`，234 个文件，共 1,607,088,193 字节。两版完整包摘要分别为 `b0d22fcd764229c922ebfa34539ef49cecc51f45d1eefd617e7be1ace03965e4` 和 `b6e2c28f400013aba485d0d9a46c29228c8accb90c36468b1e3a216d7694d3e9`。重建十份故障包摘要，未更改签名信任范围。CycloneDX 269 项组件，静态接收端记录 `bb07fd491b04bef0c24b7575b4ab155d444731d6546245a1bfab7c2621d0d8b8`。惰性入口 19 项挂载拒绝和正常重试、Linux 原型 240 项本地检查通过。使用 `python -B gpu_order_receipt.py REPORT PIN --display-blank` 核对这类诊断。签名实测另记。

<a id="linux-clone"></a>
## 02B · 进程创建时的 PID 隔离和父进程丢失 · 2026-12-30

使用 `python -B launch_scope.py` 在独立的空白命名空间运行。只挂载只读的惰性进程、观测器和系统依赖，不挂载 CEF、工作区、显示服务或用户资料。固定版 [NamespaceSandbox 的创建参数](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/sandbox/linux/services/namespace_sandbox.cc#142)包括 USER、PID、NET。校准要求三者都成功。每轮同时创建两个独立的子进程，第三个在创建后才申请相同的隔离。

| 父进程条件 | 创建时隔离（两个） | 进入后再 unshare（一个） | 外部观察 |
| --- | --- | --- | --- |
| 有序退出 | 各为独立 PID 1，内部父 PID 为 0 | 仍可见父进程 | 三个子进程在 exec 后均收到 SIGKILL |
| 强制终止 | 同上 | 同上 | 三个子进程在 exec 后均收到 SIGKILL |
| 登记终止信号之前强制终止 | 同上 | 同上 | 三个进程均由父进程 pidfd 查出丢失，未 exec，退出 113 |

`linux-scope95c` JSON 行含换行 SHA-256 `3caa2d5fdfec5d5c9fcdc1acd9a5a44ad4f15c2c8995430bd16a369dc4227b01`。外部观察器用逐包内核凭据定位进程，交叉核对 pidfd、启动时间、父子关系、映像、权限、线程、命名空间和流量。三轮均观察到两个不同的内层 PID 空间，深度为 2。后申请的进程深度仍为 1。每个子进程的用户和网络空间都与其他进程隔离，映射仅含原非零身份，禁止 setgroups，无能力，无流量。退出时按 pidfd 复核并回收，无残留。仅保留分类与数量。

此对照没有启动 Chromium，也没有验证其专用过滤器。真正的私有 PID 入口无法在内部用 `getppid()` 校验外层父进程，不能删除或绕过现有检查。需由创建者在 exec 前建立父进程绑定并在外部验证完整进程树。固定 CEF 的回调只提供命令行，不接受进程创建参数。修改上游或切换发行构建仍需评审。当前签名对照将此校准列为必要证据，未更改 CEF 二进制或任何准入条件。244 项 Linux 原型本地检查通过。

<a id="linux-faults-3"></a>
## 02A / 02B · 升级拒绝和原生复验 · 2026-12-30

`cef-faults3` 收据 `bc962cb3fae8a4234531c1e92341628024947da969cec9393826ba55865c3b8c`，与 `cef-lifecycle17`、`cef-replace4` 使用同一版 Linux 安装器。十个完整签名故障包均在对应检查被拒绝，原版本与数据未变。随后安装同版本健康包，复核两版文件、回退后的版本指针及卸载保留。三组分别核对 15、39 和 6 份文件。

`441128acb` 原生 QA 程序 `4ebf16f00e09b96660de664c69ba2a726a49897cebd242849c5ac972bcf9141d`，`linux-fin11-n00/run-20261230-144408-678822163`。TC-BV2-010 和 TC-BV2-011 的真实 Core 启动与重启断言通过。两项均在第 9 步失败，32 份产物，零跳过。独立复核得到 `missing offline runtime observation`。X11 启动中断，不能确认连续三轮进程与动态库归属。单独的安装结果不能补齐这项资料。

<a id="linux-deflate"></a>
## 02A · 实际打包工具对照

原本使用 Python 的 Stored 归档做签名试验，包内只有两个可执行文件。现有正式 Rust 打包器只把清单声明的宿主标为可执行，直接套用会使客户端缺少执行权限。现在两条路径共用同一份 Rust ZIP 写入、校验和与逐文件复核代码。正式路径继续只允许清单宿主可执行，并拒绝已知的临时 CEF 入口和原型清单。没有增加正式模块、命令行开关、公钥或目录条目。

仅 Linux x86_64 测试构建可用两个固定清单和同一份已审核运行文件生成压缩包。独立检查 ZIP 的完整顺序、文件类型与权限、大小、解压比、每个摘要及 SHA256SUMS，通过后在临时目录签名。真实隔离安装器必须同时拒绝正式密钥验证、确认一次性 QA 签名，核对安装后的权限、复查版本并回退。该对照不启动 CEF，不提供放行凭据。

在与候选匹配的独立 Linux 检出中运行。下列变量分别指包含已审核清单的私有缓存、单独的 Cargo 发布工具缓存、新的私有输出目录和首次运行保存的收据摘要。保留现有安装器构建环境。所有编译使用离线锁定依赖。完整运行后单独复核。

```sh
tool=qa-ui-auto-tests/native/browser-v2/packaging/linux_deflate.py
python -B "$tool" run "$cache" "$writer_target" "$report"
python -B "$tool" review "$report" "$receipt_sha256"
```

Linux 打包工具 25 项通过，完整 QA 制包仅限显式调用。外部复核负例五项通过。实包对照另记。

<a id="linux-display-1"></a>
## 02B · 两种合成方式下的 GPU 和网络服务 · 2026-12-30

使用 `5fd0ff296`、安装器 `76ff6b27ccecab7bf33e01e430f5f9c2cf7a827aadb835122eebd3ee9caf8dd9` 及清单 `6390586ca2cae5d2765ba6fb4abaa089f4dd886251ea08540fff2d8d63dd790e`。两轮对照均从空目录安装签名包，逐台启动独立显示环境，最后升级、回退、卸载。三种显示后端各有三次守卫应答并收到退出回执，未发送测试页。下表中的进程数是采样条数。空白页命令成功不表示独立观测器已核准画面。

| 直启客户端 | SwiftShader 的 GPU 样本 / 额外过滤 | 仅软件合成的 GPU 样本 / 额外过滤 | 软件合成时网络重启日志 / 入口拒绝 |
| --- | --- | --- | --- |
| Xvfb | 3 / 0 | 3 / 3 | 18 / 19 |
| XWayland | 3 / 0 | 3 / 3 | 16 / 17 |
| 原生 Wayland | 2 / 0 | 3 / 3 | 14 / 15 |

- `cef-order2`，收据 `2127c989b763690ee220694e64c28777440e1fb13cc97e52b87accbaa4f65bfe`，九份文件复核通过。三个后端均报告沙箱启动时已有线程。八个 GPU 样本都有遇错终止参数，均未增加过滤。
- `cef-display1`，收据 `f004ea05196fe212515202d1aa0d21ff4e5810b60ae2c359f58ac5a24a626901`，八份文件复核通过。线程错误消失，GPU 进程保持独立，额外过滤存在。网络服务仍在不断重启。三个后端都没有独立验证通过的空白画面。

固定 Chromium 的 [UtilityProcessHost](https://chromium.googlesource.com/chromium/src/+/5ff9b21a37fbc784561076fb23670ae4694bb605/content/browser/service_host/utility_process_host.cc#442) 会把浏览器的 GL 选择同时复制给 utility。旧入口仅按 GPU 解析，导致网络服务在进入 Chromium 前被拒绝。现仅在有第二个只读挂载的诊断中识别精确的 NetworkService、network 沙箱和唯一的 GL 选择。它仍须完成用户和网络隔离，不能继承 GPU 专用参数。观测器仍将此选项记录为普通启动禁用项。

同时修正只有 inode 检查时，同一文件另行覆盖挂载未被拒绝的问题。两个入口都用内核挂载 ID 验证六个文件和运行目录。只有独立的诊断标记必须使用同 inode 的第二个只读挂载。31 种错误布置均已实测拒绝。两次独立构建得到同一份 234 文件清单 `5515af270c7fc51c7ee6c86cde1a47bfbfc016837a38f20dde576e9568992b80`。新签名对照另记。
