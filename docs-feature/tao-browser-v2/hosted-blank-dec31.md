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
