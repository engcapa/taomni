# CEF 158 空白页实测 · 2026-12-31

开发构建继续关闭网页入口。以下证据只覆盖隔离的 about:blank、进程观察和回收。安装签名、沙箱、实际联网、交互和正式发布仍分别验收。

## GitHub runner

[运行 52918948772](https://github.com/engcapa/taomni/actions/runs/52918948772) 对应 `dff650a1b8f930bf06e23aaec053a81d9037cdb6`，CEF 158.0.7。每个作业固定 SDK 和架构，独立编译、链接和清点文件，在启动前用一次性 QA 密钥签署运行树，删除私钥并重新验证。macOS 另用临时 ad hoc 代码签名。Linux 由 bubblewrap 隔离网络和文件系统。该构建只处理心跳和关闭指令，无法放行测试文档。

### Linux x64

- [CPU 合成](https://github.com/engcapa/taomni/actions/runs/52918948772/job/163834585562) 的 runner 映像是 20261213.390.1。已核验独立进程读回的 800 × 500 BGRA 文件，400000 个像素全部为不透明白色。3 次心跳、关闭和退出回执齐全，退出码 0。进程组已清空，签名运行树摘要未变。build.json 的 SHA-256 为 `0df6c97ca8ed48756bf050474994f9c1aa95152064fca8b180a853cff95c3e94`。
- 沙箱在首帧时观测 13 个进程，12 个有完整记录，1 个在读取参数阶段缺失。两个 zygote 均只有一层过滤，其中一个仍持有所在用户命名空间中的 SYS_ADMIN。另有 3 个角色未确认，含 2 个 broker 提示。GPU 和 network 的用户、网络命名空间仍存在共享。旧观察器对软件合成的 GL 参数和驱动检查也保留了拒绝结果。这个作业通过的是空白画面生命周期。
- [硬件 ANGLE](https://github.com/engcapa/taomni/actions/runs/52918948772/job/163834585792) 未发现 render 节点。GPU 初始化记录包含 EGL 和 Viz 错误，未取得空白帧。控制器清理了进程组，运行树未变。不能凭该结果判断带 GPU 的目标机器是否兼容。

### macOS

[运行 52917683352](https://github.com/engcapa/taomni/actions/runs/52917683352) 的 ARM64 和 Intel 均在启动系统通知服务前拒绝了无沙箱请求。服务名由已校验的框架内 Mojo 名称表确认。后续原型停用原生系统通知，保留无沙箱拒绝逻辑。

[ARM64 复测](https://github.com/engcapa/taomni/actions/runs/52918948772/job/163834585298) 已核对白帧、3 次心跳和关窗。退出码为 2，缺少 shutdown 回执，主程序的链接计数仍为 2，运行树复核未通过。Chromium 的[更新用应用副本](https://chromium.googlesource.com/chromium/src/+/main/chrome/browser/mac/code_sign_clone_manager.mm)会为可执行文件创建硬链接。后续只在没有更新机制的临时空白页 QA 包中关闭该副本功能，继续要求启动前后代码签名、清单及单链接校验。

Intel 的[首次复测](https://github.com/engcapa/taomni/actions/runs/52918948772/job/163834585726)停在图形初始化，出现 GL 和 Viz 错误。ARM64 的[下一次复测](https://github.com/engcapa/taomni/actions/runs/52919661811/job/163837345806)已通过首帧、心跳、关窗、消息循环结束、单链接、运行树复核和 codesign 复核。退出码仍为 2，缺少 CefShutdown 返回后的回执。两种架构分别验收。

[Intel CPU 单独对照](https://github.com/engcapa/taomni/actions/runs/52920096969/job/163837866481)保持 GPU 子进程和沙箱，关闭 GL 合成。白帧、3 次心跳、关闭、消息循环结束和签名检查通过，仍以 2 退出。与 Intel Metal 组相比，这次进入了关闭流程。没有放行文档。

[调整 AppKit 终止处理后的实测](https://github.com/engcapa/taomni/actions/runs/52920634438) 对应 `b2a17af4e`。两端进程组均已清空，主程序只剩一个链接，运行树摘要未变，启动和退出后的签名均通过。ARM64 再次读回 400000 个白色像素，收到 3 次心跳及 loop-ended 后退出码仍为 2，缺少 shutdown。Intel Metal 在 GL 初始化时出错，未收到绘制回调，控制器终止并回收进程组。退出代码和首帧验收都保持失败。需要进一步定位 macOS 的 CefShutdown 返回路径，并在可用的 Metal 设备上核验 Intel 图形路径。

### Intel Metal 首帧补测

手动执行 Native QA Smoke 时，选择 `browser_posix_blank=true` 和 `browser_blank_macos_only=true` 可分别检查两个架构的 Metal 路径。单独的 `browser_blank_intel_cpu` 只用于对照。关闭回归 `browser_blank_macos_shutdown` 依旧组合 ARM Metal 和 Intel CPU，不能据此验收 Intel 硬件图形。

[同一份独立探针](https://github.com/engcapa/taomni/actions/runs/52935090508)在两个 Intel 镜像上均能创建默认 Metal 设备，用私有 BGRA 纹理分别清成红、白两色并读回全部像素。两者的机型都是 `Macmini6,2`，设备是虚拟 GPU，均不支持 `MTLGPUFamilyMac2`。ARM 镜像支持 Mac2。该探针未能单独加载 CEF 的 libEGL，不能据此声称 EGL 成功。

[Chromium 158 的 ANGLE 版本](https://github.com/chromium/chromium/blob/158.0.8127.108/DEPS#L341)在[创建 Metal display 前](https://github.com/google/angle/blob/5325970247c108762b103c803fda46d81ce23c67/src/libANGLE/Display.cpp#L816-L825)检查[机型和 Mac2 支持](https://github.com/google/angle/blob/5325970247c108762b103c803fda46d81ce23c67/src/common/apple_platform_utils.mm#L19-L119)。Mac mini 下限是 `8,1`。没有可用 display 时，[Chromium 跳过该候选](https://github.com/chromium/chromium/blob/158.0.8127.108/ui/gl/gl_display.cc#L558-L564)，随后在 `gl_display.cc:628` 记录失败。此前的 [Intel 原始运行](https://github.com/engcapa/taomni/actions/runs/52935529828/job/163888679231)随后出现 `gl_initializer_mac.cc:127` 和 `viz_main_impl.cc:192`，接着第二次请求启动 GPU。没有收到 created 和首帧。控制器清理前没有 CEF 退出码，清理后为 `-9`。

空白页 QA 包签名后，Metal 组单独记录设备、机型、读回和 ANGLE 准入原因。任一预检失败都保留 `passed=false`、`cefLaunched=false`，不改用 CPU。在 Intel 核显真机上，控制器还要在首帧核对 GPU Helper 的 ANGLE 参数、IntelAccelerator 设备 ID 和属于该 PID 的非零命令队列计数。先按原有协议关闭，再判定硬件证据。该检查只覆盖本次隔离空白页和 Intel 驱动，不能据此验收其他驱动或正式安装包。

### macOS ANGLE 环境标记

2026-12-31 经用户确认，macOS 真机和 GitHub runner 如果确实无法提供 ANGLE 所需硬件，记录为环境不可用，不影响发布。手工记录和自动回执使用同一范围。没有 Metal 设备须由探针明确返回 `no-metal-device`。机型不符合 `angle-model` 或缺少 `angle-mac2` 时，独立 Metal 双帧读回必须先成功。只在 CEF 启动前适用。保留机型、架构、实际能力及未验证项目，禁止计为硬件通过或用 CPU 结果替代。

控制器在 build.json 保留 `passed=false`、`cefLaunched=false`，并写入 `macosAngle.status=unavailable`、`blocksRelease=false` 及具体原因。工作流发出警告，摘要显示跳过原因，不登记 `blank_lifecycle`。SDK、编译、签名、异常读回、探针异常退出、实际 CEF 故障和清理错误仍按失败处理。此例外不适用于 Windows 或 Linux。

[4951fc83c 的原始 Intel 检查](https://github.com/engcapa/taomni/actions/runs/52937220681)在原规则下失败，探针记录 `Macmini6,2`、`mac2=false`、红白两帧各 400000 像素，未启动 CEF。ARM64 通过。[同提交退出复测](https://github.com/engcapa/taomni/actions/runs/52937225022)的 Apple Silicon ANGLE 三次分别用时 123、69、91 毫秒，Intel CPU 为 259、299、158 毫秒。六次主进程均在清理前返回 0，运行树和签名复核通过。

[新规则复测 52939252333](https://github.com/engcapa/taomni/actions/runs/52939252333) 对应 `e05aa76a2`。两份原始 build.json 已按提交、SDK 版本、目标架构和生命周期分别复核。ARM64 实际读回 400000 个白色像素、三次应答、147 毫秒关闭，清理前退出码 0，摘要为 `9e9d10eadd7eef08dd94acd7aaa6a0f081afe5620caf829572b505e079bae756`。Intel 的两个硬件限制仍在，记录 `unavailable` 和 `blocksRelease=false`，没有启动 CEF 或登记完成生命周期，摘要为 `eb03ef6cad62dac4ac76ae572d8e169ef3e60daa82bd391fa4991fd94b2b0a05`。两项作业均正常结束。

## GitHub 工作台用例

[运行 52916770495](https://github.com/engcapa/taomni/actions/runs/52916770495) 使用 `6628d2bb0b7a459d9443eb7050f2abce119aaf5d`。对照 selection.json 复核各分片的源码、用例摘要、平台、模式、原生构建身份、summary.json 与 runner_receipt.json。ci-summary.json 的 passed 和 report_ok 均为 true，failures、gaps、unreviewed 和 infrastructure_errors 均为空。以下摘要列为 SHA-256 前 12 位。

| 模式 | 平台 | 通过 | 失败 | 跳过 | 摘要 |
| --- | --- | --- | --- | --- | --- |
| Browser | Ubuntu 24.04 | 6 | 0 | 0 | c48289d8f174 |
| Browser | macOS 26 | 6 | 0 | 0 | c7319dbb170e |
| Native Release | Ubuntu 24.04 | 3 | 0 | 0 | 4993883a08ec |
| Native Release | macOS 26 | 2 | 0 | 0 | 0a56e2438ba2 |

两端 Browser 均包含 TC-BV2-008、009、018、021、LINK-001 及 TC-UIC-DLG-bv2-proxy-editor。两端 Native 均包含 TC-BV2-008 和 LINK-001，Linux 另有 TC-BV2-009。该选择早于身份目录、关闭时序和后续原型修改。它没有覆盖在线导航、全量崩溃回归或发布验收。

## Windows 本机

[原始 SDK 对照](windows-sdk-blank.md)记录本轮各临时副本及清理情况。Windows QA Release 第二次构建后，TC-BV2-008、TC-BV2-009 和 TC-BV2-LINK-001 均通过，运行目录为 `bv2-session-native/run-20261231-145632-087984500`，summary.json 摘要为 `f81928bf7f09759d501f19eca1f285ab7fe0f8321f753c2e9fa95063d65f06fe`，runner_receipt.json 摘要为 `934b4a8ad86f70fa2a587196bb8d156ab540535d41f63ed19d95d55cce8ef292`。该组验证的是 Core 拒绝路径和现有工作台行为。

## 合并 macOS 修复后的回归

- [macOS 连续退出](https://github.com/engcapa/taomni/actions/runs/52930065997) 对应 `02de015c3`。Intel CPU 组 3 次退出耗时分别为 129、161、156 毫秒，Apple Silicon ANGLE 组为 434、100、140 毫秒。6 次均在清理前返回 0，未强制终止，进程组清空，运行树及代码签名复核通过。这解决了这些运行模式中原先的退出码 2。
- [合并后构建](https://github.com/engcapa/taomni/actions/runs/52933310761) 对应 `bb55fa251`。已分别下载并核对 Linux x64、macOS ARM64 和 Intel 的构建回执、固定 SDK、可执行清单、引擎链接和源码版本。三组通过。Windows 在本机同样完成了 158、156 的链接，各通过 4 项 CTest。
- [同提交空白页](https://github.com/engcapa/taomni/actions/runs/52933682215) 有两项通过和两项失败。Linux CPU 和 macOS ARM64 ANGLE 均完成 800 × 500 白帧、三次心跳和退出。Linux 在 13 个进程中仍有一处命令行观测缺失，zygote 和服务沙箱仍有阻塞。Linux ANGLE 缺少 render 节点，macOS Intel ANGLE 也未拿到首帧。两者在启动阶段均出现重复子进程，清理后退出码 -9，进程组已回收。首次回执缺少被拒绝的第二次启动角色，无法据此判定是哪一类进程重启。
- [保留重复角色后复测](https://github.com/engcapa/taomni/actions/runs/52935529828) 对应 `1f6aa466d`。Linux x64 和 macOS Intel 的 ANGLE 组均记录到第二次 `launch gpu`，网络服务各启动一次。两组均拒绝继续，回收进程组，运行树未变。Linux 未发现 render 节点。Linux CPU 与 ARM64 ANGLE 两组再次验证 400000 个不透明白色像素、三次应答、正常关闭和退出码 0。macOS 两组的事后代码签名均有效。这一轮工作流整体失败，未开放文档。

### Windows 图形校验改动后的原生构建

[运行 52941432274](https://github.com/engcapa/taomni/actions/runs/52941432274) 对应 `8f153f0c61acfdd82180b9d81ad5e010b053d3fd`。Linux 和 Intel 在第一次运行通过。GitHub 因容量不足取消了尚未分配的 [Apple Silicon 作业](https://github.com/engcapa/taomni/actions/runs/52941432274/job/163908374524)，该作业未执行任何步骤。[同提交单项重跑](https://github.com/engcapa/taomni/actions/runs/52941432274/job/163915447851)已通过。三份回执均已核对源码版本、架构、镜像、固定 SDK、管道及页面命令测试、引擎链接和可执行文件清单。各份 build.json 均为 `passed=true`、`cefLaunched=false`。

| SDK | 镜像 | build.json SHA-256 |
| --- | --- | --- |
| linux64 | 20261213.390.1 | `4704af95f28d80199ec28fec91346e020ff7406cecda808ec655fe07857a9b34` |
| macosx64 | 20261215.0925.1 | `bcb89d354af32cc3e0d625b21898428cd7bce9343ad6b1b7809aef45e828346a` |
| macosarm64 | 20261215.0569.1 | `6677c78e37172051c97e7de9602552b74dbfeff5ce78283f0abca6ca83d1b693` |

同版 Windows x64 本机 CEF 158 和 156 的引擎链接及各 4 项 CTest 均通过。链接库 SHA-256 分别为 `49ac9f2446eb5f7eb2a1821d573d72fb207d75476b5b0bda7669bda334ef587d` 和 `003d7c90383b9fc8f4a80cda22a3da8126f6da55f83c7d67a8443be4e0199782`。该检查没有运行正式引擎。[签名工作台的离线运行](embedded-surface.md#windows-签名工作台的首次完整离线运行)对应先前提交 `ee8ec7ba1`。
