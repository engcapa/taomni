# Windows NetworkService 启动记录

2026-12-31，Windows 11 Pro x64 build 26300。固定 CEF 158.0.7+g8900448 和 Chromium 158.0.8127.108。所有运行都使用独立的临时签名安装、一次性容器和 Windows Job。安装程序没有改动证书信任。运行副本仅向当前用户和 lpacChromeInstallFiles 提供程序及资源的读执行权限。本轮没有给网络 SID 增加目录权限。

## 定位崩溃

在 [上轮空白页对照](windows-sdk-blank.md) 中，网络进程进入低权限 AppContainer 后出现 0x80000003。更换启动目录仍然出现相同的退出码。单看退出码无法识别失败的检查。

这次用一次性的本机诊断构建记录了沙箱内 NetworkService 自身异常在 libcef.dll 内的相对位置。该观测只保留模块内偏移，不捕获进程内存转储，交还 Windows 原有异常处理流程。异常时延仅用于取得样本，不纳入启动性能测量。诊断代码不随候选提交。

| 核对项 | 结果 |
| --- | --- |
| 实测及符号化 DLL 的 SHA-256 | `75d159c9ed66a0425742e417a9dbda917dc521f9a4275c51c6a9b1690cd23184` |
| [官方构建目录](https://cef-builds.spotifycdn.com/index.json) 对应的 Windows x64 release_symbols | 931203555 字节，SHA-1 与目录的 `fbfc5e207f64329297fcd42f81bfebb89d68560a` 一致 |
| 本地计算的符号归档 SHA-256 | `459c889b38cb0f3aa960ccaa6f7d92d3349697130e52d9e59b758f9c7f5016ea` |
| DLL CodeView 与 PDB | GUID `DA1F1969-0C86-9884-4C4C-44205044422E`，Age 1 |
| LLVM 符号化 | `0x02D755A4` → `WorkerThreadCOMDelegate::OnMainEntry`，`pooled_single_thread_task_runner_manager.cc` 第 339 行 |

[固定版本的线程池](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/base/task/thread_pool/pooled_single_thread_task_runner_manager.cc#L323-L342) 在 COM 的 STA 初始化失败时记录 HRESULT 并触发终止。[Windows 网络变更通知](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/net/base/network_change_notifier_win.cc#L86-L94) 在创建时会启动[计费网络变化监听器](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/net/base/network_cost_change_notifier_win.cc#L155-L168)，它会创建 STA 工作线程。符号样本只直接确认了线程池中的失败分支。

## 稳定启动的判据

在 SDK 的专用对照中，浏览器通过 [CEF ResolveHost](https://github.com/chromiumembedded/cef/blob/89004482e7003e635a6178275ac8c294c1512103/libcef/browser/request_context_impl.cc#L41-L95) 跨进程请求解析固定的数字地址 127.0.0.1。它不打开连接，不需要 DNS，不加载页面或脚本。断开会话得到的错误不能充当应答。

- 初次就绪和 5 次间隔约 1 秒的正确应答都要重新检查进程、父子关系和实际令牌。必须是相同的网络进程、预期的容器 SID 和 network 沙箱。
- 进程重启、出现未获批准的角色、沙箱类型错误、缺少应答、异常退出或被强制终止均失败。
- 有窗口时必须收到 closed。所有对照都要等到 CefShutdown 返回，收到 shutdown 并正常退出。核对 Job 清空、容器回收、运行树及权限未变、Core 卸载和临时目录删除。
- 原始 SDK 的 releaseEligible 始终为 false。这个检查只说明启动阶段的网络服务应答情况。它不覆盖 HTTP、TLS、代理、外网、GPU 画面或签名 OSR 验收。

仅在原始 CEF 158 SDK 上使用 `sdk_blank.py` 的下列独立模式。每次运行都要求单独批准安装权限实验。没有打开任意 URL、选择外部二进制或对用户配置写入的入口。

| 比较模式 | 令牌要求 | 额外观测 |
| --- | --- | --- |
| registered-network | LPAC | 窗口、空白文档、GPU、渲染进程 |
| network-appcontainer | 标准 AppContainer | 与上一项相同，单独核验标准容器的访问探测 |
| network-service-only | 标准 AppContainer | 保留全局请求上下文，跳过主动 GPU 预热。拒绝窗口、渲染进程和文档事件。任何实际启动的 GPU 都必须通过沙箱与进程历史检查。 |

## 两种隔离策略

[Chromium 158 的特性定义](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/sandbox/policy/features.cc#L63-L66) 把 NetworkServiceSandbox 和 LPAC 分开。默认策略继续明确请求 LPAC。仅限固定的 158 候选可由原生启动方在创建进程前明确选择标准 AppContainer。配置冲突、子进程重启、未核验的网络沙箱和不在清单内的服务都拒绝。禁止自动切换策略。原生引擎在创建上下文前、运行期间都需要监管方独立确认当前令牌，未接通监管方时拒绝启动。

[微软文档](https://learn.microsoft.com/en-us/windows/win32/secauthz/implementing-an-appcontainer) 说明了标准容器与 LPAC 的权限差异。本机候选要求网络进程的完整性 RID 不高于 4096，专属容器 SID、安装能力和实际资源访问探测全部匹配。标准容器可以读取向所有应用包开放的资源。签名 OSR 的 TC-BV2-WIN-001 继续要求 LPAC。SDK 诊断不在签名运行模式列表内。

[Windows 启动逻辑](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/chrome/browser/chrome_browser_main_win.cc#L807-L813) 会安排一项 BEST_EFFORT 处理器指标采集。该服务[声明 kNoSandbox](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/chrome/services/util_win/public/mojom/util_win.mojom#L222-L230)，仍须拦截。第 9 次实测仍收到启动请求，因此移除了延后全部低优先级任务的开关。CEF 的启动前回调没有取消返回值。标准容器候选仅对首次、类型及沙箱值均精确匹配的指标请求，把启动目标设为当前已校验普通可执行文件下不可能存在的子路径，并读回核对。任意不匹配、第二次请求和任何实际创建的指标进程都使验证失败。该办法仍需针对后续 Chromium 版本复审。

## 本机记录

本机目录为 `qa-ui-auto-report/_local/bv2-cef-qa/sdk-blank-<批次>`。下列 SHA-256 取自每次的 `sdk-observation/engine.json`。失败样本和后续对照分开保留。

| 次序 | 批次 | 观察结果 | SHA-256 |
| --- | --- | --- | --- |
| 1 | 7bddf73ec7949188 | LPAC。异常位置为 libcef.dll+0x02D755A4。网络端以 0x80000003 退出。浏览器还拒绝了未批准的 Unzipper。 | `3b84c9110804e6260e63e5ebd201f8c6f7f84c685f5b01863ed8ce646abf86d0` |
| 2 | 3bf7732269a8778d | LPAC。MTA 对照未消除 STA 崩溃，两个网络进程都以 0x80000003 退出。监管方拒绝重启。 | `65ad63643f3a189f79147e82f795384a2f753feeba34858774571049a7157834` |
| 3 | bb75cf67024f1130 | LPAC。浏览器拒绝 Unzipper。网络端没有回包，父进程结束时的退出码 0 无法证明服务可用。 | `f04eb1452301bcade9b32f9d7e06d3891dd7f405cca7baf3407e99bae31de21b` |
| 4 | b6835604615a4a49 | LPAC。专用探针在实际网络子进程上执行 STA 初始化，返回 0x80070005，三次采样均为拒绝。拦截未通过沙箱检查的重试。 | `d14edb091f0ec88d40d90b90a47b2a6fc07e4fae23267dfb9d5ad479cf0483a5` |
| 5 | d8e20921f42a78a9 | 标准容器。PID 41056 在 1531 和 2531 毫秒回包。拒绝 ProcessorMetrics，运行目录检查另报未列目录。 | `f3dbe56fdebd7b9e5bb89ce4b2462727493c3c02c9a8ebebf6036e629ff72573` |
| 6 | 50e6cd78293a589d | 标准容器。延后 BEST_EFFORT 任务。GPU 两次以 0xC0000409 退出，第一次进程清点中断，Job 被终止。 | `c24e36f7f2c443aeecbd7cdddc77f2ff3c81321f35ea5d33178ac9509ff95ca8` |
| 7 | c9244f7f42c31641 | 标准容器。明确指定 ANGLE/D3D11，关闭 Graphite 和相关磁盘缓存，GPU 仍以 0xC0000409 退出。移除了未解决问题的缓存实验开关。 | `c2d7b43a8c0dd854688a47b3292ca8f3d0e7eed9a7e1f7cfd255a00b6024bb15` |
| 8 | ef401bc3fd3900f6 | 标准容器。network-service-only 通过。网络 PID 49740 在 1891、2891、3891、4891、5907 毫秒应答，6938 毫秒收到正常退出。 | `f04aebe1261c2bd338b4bc0b6d02751217f9c0519e45169d3e51433795e8602b` |

## 结论和适用范围

第 8 份的 SDK 控制程序及监管代码与 `7fb4a7b1f` 一致。6 次实测网络进程始终为同一 PID，完整性 RID 为 4096，容器 SID 一致，安装能力存在。探测结果为 allApplications=true、restrictedApplications=true、lpac=false。GPU 仍由 Chromium 启动。主进程、GPU、存储和网络四个进程均以 0 退出，清理前的 Job 已空。CEF 日志仍有 AMD 视频处理接口错误 0x80070057 和关闭时偏好观察器警告。

- 构建记录 SHA-256 为 `588e52b786939810b6f4fe0e7f4dad6635e8aa0c2964b59a04f1f093cf34f486`。
- 监管代码 SHA-256 为 `eb8f62f6000ecb554731b59863e7239af7a7f5716b52a6c067cb3e8b2592c575`。
- 一次性 QA 插件归档 SHA-256 为 `dae802b681dda7ca58fcfdecd3bbdbdc4cc9e2b33b920f99a93f2a774214d008`。

8 份临时运行副本逐份完成 Core 卸载、目录删除和容器状态恢复。每份启动前都核对了 237 个清单文件。另已清理本轮未授予权限的构建副本和下载的符号，保留本机记录。第 5 份退出时的目录差异仍未定位。本轮安装权限授权已用完。

正式引擎的标准容器候选在身份隔离的请求上下文配置并复查代理后，要求固定数字地址的一次正确应答，且监管方仍确认令牌，才绑定工作台会话。超时、迟到、重复回调或租约失效不会创建会话。候选的 3 秒等待上限用于拒绝失去应答的启动。该路径属于编译和单元验证范围。第 8 份使用原始 SDK 全局上下文，没有运行正式引擎。

Windows 本机对两版 SDK 分别完成候选引擎链接与 4 项 CTest，含超时和取消、命令、资料路径与子进程策略。CEF 158 的引擎链接检查库 SHA-256 为 `55fdde406957e8c6bc6b00c4c8c203d3b9013da5315f0d6efc4d7f8476fade7c`。CEF 156 的对应摘要为 `f658880ef2e37acdb5bcc16d0164eb460ad4962c51b0e74568fa6721f54cb7b2`。该版本继续拒绝标准容器候选。

## Windows 带窗口冷启动复测

固定 Windows 11 build 26300、AMD Radeon(TM) Graphics 32.0.21045.35002 和 CEF 158。第 10 次只收集异常模块、相对地址与快速失败参数。GPU 进程在 AMD 的 amdihk64.dll 2,00,00,1788 偏移 0x15510 触发 0xC0000409，参数 5 对应 Windows SDK 的 FAST_FAIL_INVALID_ARG。[微软文档](https://learn.microsoft.com/en-us/cpp/intrinsics/fastfail)说明应按第一个异常参数解释快速失败。尚未确定 AMD 模块内部的具体无效参数。另一款同机 Chromium 159 浏览器的 GPU 进程也加载该版本的 AMD 模块，单看模块存在无法判断是否会崩溃。

第 11 次关闭 [DirectComposition](https://github.com/chromium/chromium/blob/5ff9b21a37fbc784561076fb23670ae4694bb605/ui/gl/direct_composition_support.cc#L712)，窗口与 5 次应答完成。QA 精简环境缺少 SystemDrive，Windows 缓存写入程序旁字面名为 %SystemDrive% 的目录，安装完整性拒绝验收。第 12 次将 SystemDrive 与 ProgramData 指向本次私有资料目录，恢复默认合成。安装检查通过，GPU 在窗口创建后仍以 0xC0000409 退出。两项问题需分别处理。

第 13 组仅在标准容器候选关闭 DirectComposition。保留 ANGLE、D3D11、GPU 沙箱和禁止软件光栅回退的设置。使用一次性 Core 安装 `9020fbc61fdd4bf92ea45f12b0d3329b4b62a42186ac50e73876269e875ff11f`，每次独立复制、重新检查 237 个运行文件、新建容器与资料目录，上一份删除后再运行下一份。使用 `--comparison network-appcontainer --approved-serial-installation-rx` 需要相应批次的独立授权。单份选项不能启动批次。

| 冷启动 | 网络 PID | 应答 | 正常退出毫秒 | engine.json SHA-256 |
| --- | --- | --- | --- | --- |
| 1 | 48328 | 5 | 6563 | `d0e7a1e429a2b32c2e680649d1eb2a616a923e59c92e2f0e77ebe9c9856c98aa` |
| 2 | 29172 | 5 | 6593 | `ec113bd8f92009ec7909a1b0c3aac8557cfe3f74743fbde38b668d61bf87b36f` |
| 3 | 46920 | 5 | 6594 | `d865ceb8d9ff3e869a641407704868c7269a3f47df10a7b6ff94fe681610438c` |

共 18 个进程均以 0 退出，没有服务或 GPU 重启。各轮拒绝一次无需沙箱的指标服务请求，未创建该进程。容器已恢复，Core 已卸载，临时目录已删除。仅在这台机器上观察到该配置改善冷启动。三次短时运行无法证明彻底消除了间歇性故障。数字地址应答未访问网页。Windows 10 没有实测。G-CEF-01 维持 BLOCKED，正式插件和联网继续关闭。

### Windows x64 标准 AppContainer 的独立候选策略

2026-12-31 已批准将固定版 CEF 158.0.7 的标准 AppContainer 纳入独立生产候选。授权范围只包含这套 x64 构建。网络进程可读取授予 ALL APPLICATION PACKAGES 的资源，评审接受这项差异，仍须逐项确认隔离。LPAC 的 COM 初始化失败单独保留。原 LPAC 路径、默认关闭状态和禁止自动降级的约束不变。

每次 SDK 离屏和签名标准容器验收都要求监管方在本次 Job 内锁定真实网络进程。使用其主令牌的 SecurityIdentification 副本，逐项对照运行目录、加载程序、客户端 DLL、chrome_elf.dll、libcef.dll、两个空启动目录及本次 QA 私有根目录、资料目录和 Local State 的实际 DACL。前七项必须能读执行，后三项不可列目录或读内容。每项均须排除写入、追加、改扩展属性、删子项、改属性、删除、改权限、改所有者。逐位检查，防止单项权限被组合掩盖。这些检查不模拟子进程、不读真实用户资料，也不能替代代理和出口实测。

发布还要求跨安装稳定启动、签名 OSR、正式引擎与工作台、系统键鼠和输入法，以及受控 HTTP、HTTPS、代理、DNS 和出口隔离全部通过并保留可复核回执。缺失任何证据继续阻止放行。
