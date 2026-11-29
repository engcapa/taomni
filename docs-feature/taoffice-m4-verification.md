# TaOffice M4 验证记录

## 2026-11-29 Media 0.3.2 的被动观察修正

`7319666e5` 在 Ubuntu 22.04 的五个媒体失败均在同源码 [46198556673](https://github.com/engcapa/taomni/actions/runs/46198556673) 复现，包括不经过 MP4 转换的 WAV 与 WebM。核对 runner 实际安装的 WebKitGTK 2.50.4 源码发现：[`maxTimeSeekable`](https://github.com/WebKit/WebKit/blob/webkitgtk-2.50.4/Source/WebCore/platform/graphics/gstreamer/MediaPlayerPrivateGStreamer.cpp#L932) 调用 [`recalculateDurationIfNeeded`](https://github.com/WebKit/WebKit/blob/webkitgtk-2.50.4/Source/WebCore/platform/graphics/gstreamer/MediaPlayerPrivateGStreamer.cpp#L3151)，后者会把未知或无限时长缓存为当前位置。未完成 preroll 的管线尚不能提供有效时长；观察器在 `source-opened` / `loadstart` 读取 seekable 因而可能将时长改成 0，正好对应原始回执的状态。

Media 0.3.2 的诊断只在已有当前帧且时长为有效正数后读取 seekable/buffered，未读取的区间记为 null，并以 timelineSampled 区分；元数据未就绪前也不读取时间位置。保留最多 48 条容器、MediaError、readyState、durationchange、seeked 及切源状态。使用上游同类 getter 副作用的回归测试，旧实现实际把未知时长改成 0；另外覆盖元数据前不访问不可用 getter 和就绪后真实时间区间、帧尺寸及错误。修复前为 2 失败、1 通过，修复后连同原媒体单测共 26 项通过，生产 Vite 构建和 QA audit 通过。

003/005 保留实际 WAV 时长、原件摘要和恢复/停用，并保存元数据观察；025/026 保留五秒键盘 seek、真实播放和暂停，同时要求存在实际就绪后的区间采样。仍使用已有 UI-KEY-03/05/06 映射及控件，无新选择器。四目标 manifest、宿主版本和签名输入更新为 0.3.2；工作流源检查覆盖整个 frontend 目录。API 1、schema 1、空迁移、空备份和原权限保持兼容。Windows Browser/Native 和新的 GitHub 同源码回执仍待生成，未将这项修正登记为跨平台通过。

原始 d698 的 Wayland 对照 [46197599762](https://github.com/engcapa/taomni/actions/runs/46197599762) 已收到全部 Native 分片：045/046 与 `7319666e5` 的 [46188054320](https://github.com/engcapa/taomni/actions/runs/46188054320) 在相同 ubuntu26/20261122.9.1 镜像上均出现设备无法解码，失败点相同。`C:/tqa/m4-resume/wayland-media-baseline-reviewed.json` 绑定两种源码的实际回执、用例摘要、包/构建身份与原始 ZIP；保留为已有 Wayland 解码缺口。另一个精确旧源码 Ubuntu 22.04 对照 [46202138088](https://github.com/engcapa/taomni/actions/runs/46202138088) 继续采集，最终结论须结合修正后的实际 WebKitGTK 执行。

先前候选 `33572748f` 的正式 Linux 核心三包已验签，签名版本为 0.6.2。AppImage 为 94,870,200 字节，DEB 35,036,228 字节，RPM 35,036,916 字节。原始体积回执 `46199982759/15285867945.zip` 记录内置 runtime 自行解包成功；实际签名 AppImage 的 546 项字节、权限和链接再次独立清点，与 CI 的完整清单摘要 `ecc065b5a25b408de0c1a6fe379556841ff54c7f9a15e97c648c59277549f7fd` 一致，无 TaOffice 模块目录或宿主。这些是已核实的旧候选核心证据；Media 更新后仍需绑定最终候选包和平台记录。

## 2026-11-29 跨平台回执复核与测试输入修正

`7319666e57092d875119ff4fcdb261bb42020396` 的主矩阵 [46187960856](https://github.com/engcapa/taomni/actions/runs/46187960856) 已收齐并独立核验 12 片原始签署回执。Linux 与 macOS 15 Browser 均为 95/95；macOS 15 Native 为 99 通过、1 失败，Linux Ubuntu 22.04 X11 Native 为 96 通过、5 失败。同源码 macOS 26 对照 [46187965005](https://github.com/engcapa/taomni/actions/runs/46187965005) 为 Browser 75/75、Native 81 通过、1 失败。两种 macOS 的小 WebM、Matroska 和 AVI 五秒 seek、实际 Space 推进、切走暂停均通过；两者唯一的 026 失败都在新增大 WebM 的第 35 步。`hosted/<run>/verified-receipts.json` 绑定原始 ZIP、下载 UTC、源码、选集、逐用例摘要、runner 镜像及构建身份；保留所有失败。

大文件夹具在有限长 WebM Segment 后追加了 33 MiB 的 EBML Void，却没有扩大 Segment 长度。其旧声明仍在原 145,468 字节处结束。修正只更新 Segment 长度并将 Void 保持在 Segment 内，原轨道和相对 Cue 偏移字节不变，未知长度 Segment 保留原编码。三个结构单测验证完整长度、原内容不变、未知长度及截断输入拒绝；旧辅助器实际失败四项断言，新辅助器通过。这属于 QA 夹具修正，模块版本、API、schema、备份和迁移声明沿用当前版本。026 保留全部键盘、真实 seeked、解码尺寸/时长、流播放、切走暂停及原件哈希断言。

Linux 首轮原始诊断记录 WAV/WebM 的 duration 为 0，以及 prepared MP4 的 0 或 0.006996527 秒，不能据此认定已通过或与修改无关。[46198556673](https://github.com/engcapa/taomni/actions/runs/46198556673) 使用相同源码、Ubuntu 22.04 X11、Browser/Native 重跑 005/026/032/045/046 和自动附带的完整崩溃回归。Wayland 的 AVI 045/046 解码错误另用精确旧源码和工作流的 [46197599762](https://github.com/engcapa/taomni/actions/runs/46197599762) 建立同环境对照；先前工作流/产品版本混用被签名输入核对拒绝的尝试保留，不作基线结论。两个新 run 均已在派发后立即采集。

Windows `0cace7f96` Browser 原轮 90 通过、4 个首页超时、1 个 008 夹具跳过；相同输入的四项复跑通过，独立复核索引为 `windows-browser-0cace7f96-reviewed.json`。Native 原轮为 92 通过、8 失败、1 跳过，八项复跑通过六项；007 随后在相同构建和用例摘要下独立通过。060 两次失败均发生在取消后立即触发第二个保存，截图中同一保存按钮随后恢复。060 现在明确等待原保存按钮在 5 秒内恢复启用，再触发下一次另存；原取消、原件摘要及两个转换副本的重开断言保留，规则映射已更新。

`receipt-run-20261129-065914-022238300` 的修正后 026/060 Native 均完整通过，实际执行包括大 WebM 流播放与两个 PPTX 文件的系统另存、重开。`windows-native-0cace7f96-final-reviewed.json` 独立核对四轮原始回执及工件，累计覆盖 100 个通过用例、仅 008 缺夹具跳过，二进制仍为 `a907fabdaa86c68dc8a376dffbf56964dab84e9cb7e9e22c766a614c15adbd49`。索引分别列明旧 runner `b10f4ca8e137498d54497a70f818af914c23339addb4bb8329b7ac5070be711c` 与新 runner `b332ee39a0d1dc99214c3d78a01eb13ffd146b86cb23f877e34aa23b352276a6`，新 runner 实际执行两项；026 的夹具修订及 060 的等待修订单独保留，不将旧执行改标为新 runner。三个夹具结构单测、一项播放观察单测、`check:refactor` 和 QA audit 通过，最终 GitHub 矩阵仍须采用新的完整源码和测试输入。

Native 释放桌面后，本轮九份 DOCX/XLSX/PPTX 实际输出又经 WPS 只读重开全部通过，包括新 060 回执生成的两个转换副本。原始输出、用于读回的副本和关闭后的 SHA-256 均一致，核对了正文、跨工作表计算及两页演示文稿的内容。[本轮逐文件 WPS 回执](taoffice-research/office-windows-native-0cace7f96.json) 保留输入源码、Native 二进制、用例摘要、原始 runner 回执及 WPS 版本；Project 与先前 Visio 读回的边界继续单列。

`7319666e5` 的实际 RDP 双路径测量已从原始工件复核：独立编码宿主的 Linux/Windows/macOS 输入到帧 p95 为 18.29367/74.1483/44.093334 ms，进程内路径为 18.085059/72.0678/114.352334 ms；每条延迟路径为 40 个样本，适用上限 130 ms。吞吐、首帧及原始测量文件保留在 `46188044601` 的工件 `15281535626`、`15280547750`、`15281002399`。`C:/tqa/m4-resume/performance-731-reviewed.json` 是摘要索引；这些是源码绑定的真实管线数据，正式安装候选包的 G5 身份仍须另验。

## 2026-11-29 AppImage 解码器与实际运行入口

冻结源码 `7319666e57092d875119ff4fcdb261bb42020396` 的 Release Bundle [46187985934](https://github.com/engcapa/taomni/actions/runs/46187985934) 在 Linux 安装件清点失败。原始诊断工件 `15281406353` 保留 94,861,816 字节的 AppImage 及其签名；体积回执 `15281650138` 记录原载荷的 540 个条目及逐文件等价。失败是内置 runtime 只支持 zlib/zstd，不能读取 XZ，并非已经满足可运行发布要求。所有原始 ZIP、下载时间、GitHub 摘要与日志保存在 `C:/tqa/m4-resume/hosted-builds/46187985934/`。

同载荷以 Zstd 22 / 1 MiB 重打包为 104,684,024 字节，runtime 自身能够解包，但仍超过 100,000,000 字节上限。构建改为从固定上游 `AppImage/type2-runtime` 提交 `fedfad51acc2860b2916a1eef32ba4a500ff31ef`、固定源码归档摘要和 Alpine AMD64 镜像生成静态 runtime；仅为上游 SquashFUSE 启用并链接固定版本 liblzma，`runtime.c` 与 Fuse 补丁保持原件。容器不接收签名凭据，产物保留编译器、依赖版本、源码与 runtime 摘要及许可证。

打包器在临时副本中保留原有文件、目录权限及符号链接，增添 runtime 许可证与来源记录，再用新 runtime 自身执行 `--appimage-extract`。完整路径集合、文件字节/权限及符号链接必须相符，方可原子替换及重签。另以真实上游旧 runtime 验证不兼容解码器失败时原件不变。实际旧候选的本机打包实验得到 94,870,200 字节、546 个条目，runtime 自行解包成功；该实验不是新的正式签名包或真实安装回执。`C:/tqa/m4-resume/runtime-xz/actual-candidate-repack.json`、`runtime-tests.log` 和 `release-contracts.log` 保留本机证据。修改范围是 Linux 安装件及构建门禁，无新的界面入口、协议或用例控件；保留完整 TaOffice、ui-contract、crash-regression 及 G1–G11 的平台验收。最终源码与正式包仍须重新生成并核验。

## 2026-11-29 本机收口与原应用读回

Windows Browser 的完整选集为 94 通过、008 缺 SSH/SFTP 夹具跳过。Windows Native 的完整 101 项选集及逐项复验合计覆盖 100 项通过、同一 008 跳过。受测产品基线为 `97b5cdbd2f2c9da92fcd50a8346e1ed9416973a5`；后续只改 QA 工作流、测试辅助器、用例及记录，产品内容指纹保持不变。QA 二进制为 `a907fabdaa86c68dc8a376dffbf56964dab84e9cb7e9e22c766a614c15adbd49`，独立身份为 `com.taomni.app.qa`、release 配置；它包含 QA 所需的 legacy provider，不能代替核心安装包依赖清点。

Native 原轮 `receipt-run-20261129-030707-974735900` 为 87 通过、13 失败、1 跳过：4 项首页挂载超时，7 项选择器中文日志解码失败，058 缺 `numpy`，手机 013 在隔离后的工具缓存中找不到固定版本 Chromium。修正后台进程的 UTF-8 控制台、固定 Playwright 缓存位置，并补齐 requirements-ci.txt 中的 numpy/PyMuPDF 后，`receipt-run-20261129-040408-648783300` 为 10 通过、3 失败；同构建独立复验 `receipt-run-20261129-041716-028597700` 为 1 通过、2 失败。原始失败均保留。

其余失败暴露 Windows 辅助器把同一所属 Edit 暂时隐藏或禁用当作丢失归属。辅助器改为在固定所属窗口、PID、父子关系及 Edit 类型不变时有界等待，归属变化立即拒绝，永久不可用 5 秒终止，不重新寻找输入目标或重发字符。PowerShell 和 Python 的辅助器输出明确使用 UTF-8。真实 Win32 控件验证覆盖暂时禁用后恢复、错误父窗口、错误 PID、永久禁用及字段内容未改动；旧辅助器在暂时禁用场景失败，修正后四项均通过。另有 33 项选择器契约通过。

`receipt-run-20261129-042906-864430900` 的 Markdown、Word、文件夹选择器通过；实际日志记录到同一输入框恢复后继续完成。Visio 已通过 PDF 质量检查，取消 VSDX 保存后仍有合法的短暂 busy 状态，058 第 42 步改为在 5 秒内等待同一保存按钮恢复启用。草稿、原件摘要、实际另存与重开要求保留；`receipt-run-20261129-043459-663276500` 随后完整通过。用例步骤数量和规则映射不变。

独立复核索引 `C:/tqa/m4-resume/windows-native-final-reviewed.json` 验证五轮原始签名、工件摘要、产品指纹、条件和同一二进制，明确列出旧、新 runner 指纹以及 058 的失败用例修订，不将旧结果改标为新 runner 执行。新辅助器实际覆盖 007/022/058/UIC-001，其余为同产品、相同用例及二进制的原始执行。最终 GitHub 各平台仍须使用冻结后的源码、用例与 runner。

本轮实际 Native 导出的 9 份 DOCX/XLSX/PPTX 已由 WPS 只读重开，正文/表格、计算值、页数和两页演示文稿内容符合预期；打开前后摘要相同。Microsoft Visio 16.0.14334.21048 又只读重开 Native 058 的原件与 VSDX 副本，读到两页、`Release confirmed`、PinX 4.25 和保留的 RGB 颜色，摘要未变，并导出图纸图片。此项是实际系统另存输出的读回；WPS 的逐像素外观等价不在本项范围。Project COM 的 `0x80080005` 缺口继续保留。[逐文件原应用回执](taoffice-research/office-windows-native-97b5cdbd2.json)

## 2026-11-29 Windows 输入复验与大媒体边界

发布预检采用仅工件版本 `0.6.2` 验证已发布 `0.6.1` 的真实升级，仓库产品版本暂不变。现有生产晋级入口要求候选等于 package.json 版本，并校验目标 tag 的来源；不能用这个入口预演一个不同版本的测试工件。新增 `qa-release-candidate.yml` 从完整源码 SHA、成功 Release Bundle、固定工件 ID 和嵌入版本选择候选，复用现有核心/模块验签器及固定 macOS 证书检查，合并已验签的公开目录并保持 legacyUpgrade，再签署完整候选目录。工作流仅有 contents/actions 读取权限，结果作为 Actions 工件保存。它不代替发布审批、真实安装或各 G1–G11 平台验收。新增范围为 QA 工作流及其权限/执行顺序契约，不改变产品输入、API、模块清单或运行时用例；保留完整 TaOffice、ui-contract、crash-regression 及实际安装验收。

该预演同时提供 reusable 入口，由现有 `qa-modular-gates.yml` 的 release suite 在显式给出 `candidate_modules` 时调用；完整 SHA 由 dispatch 解析，包 run、嵌入版本和模块选集逐项透传。这样可以通过已有登记的工作流执行分支上的新验签入口，并保留生产发布入口的原版本约束。四项权限/顺序/工件/调用边界契约、十二项现有模块门禁派发契约及两份 YAML 解析通过。

八个 TaOffice 清单仍为 `provisional`，验收预演保留此状态。专用 `.github/scripts/candidate_rehearsal.mjs` 复用生产候选对成功 producer、源码及四目标核心工件的约束，另核对 provisional/stable 原始清单和每目标唯一模块工件；记录 `rehearsalOnly` 和每模块原状态。目录组合调用现有 `allowProvisional` 参数，Rust 合并、签名及验签使用已存在的 `--rehearsal-allow-provisional`。生产候选选择和发布目录的 stable 限制保持不变；三项专用测试验证生产拒绝 provisional、输入清单不变、成功同源码 producer、完整唯一目标及未知状态拒绝。尚未将候选目录当作可发布目录。

Windows Browser 最终完整选集 `run-20261129-025044-025126700` 为 94 通过、008 缺 SSH/SFTP 夹具跳过；`windows-browser-3a66-review.json` 独立核对签署回执、所有回执工件、当前产品/runner 内容指纹及逐用例摘要。Native 首轮因 EdgeDriver 154 与本机 WebView2 158 不匹配，四项均在创建会话前失败；原始回执 `run-20261129-025341-356428100` 保留。下载并验签 Microsoft 158.0.4370.45 驱动后，相同二进制与模块的 `run-20261129-025708-370479500` 通过 026/032/046，045 首页挂载超时；`run-20261129-030444-564925700` 单独通过 045。独立复核两轮的签名、文件摘要、源码、用例、配置及二进制相同，四项媒体验收均通过；`windows-native-media-97b5cdbd2-review.json` 是复核索引，不替代原始 runner 回执。Native 二进制 SHA-256 为 `a907fabdaa86c68dc8a376dffbf56964dab84e9cb7e9e22c766a614c15adbd49`，完整 101 项选集尚在执行。

本机进一步检测到 Microsoft Project 和 Visio 16.0.14334.21048。Project 两次实际 COM 激活均返回 `0x80080005`（服务器运行失败），尚未读入 XML；此项仍为环境缺口。Visio 成功启动，先拒绝 d6982d541 058 分片中的原始八部件夹具及保存副本，错误指出部件缺失或无效，原件与副本摘要均保留。

以 Visio 生成并重开完整的十三部件图纸，沿用两张 8 × 4 英寸页面、原有文字、三个形状及字面坐标/颜色。现有 0.1.2 模块代码将第二页形状 3 改为 Release confirmed、PinX 4.25，填充与线色改为 `#112233`、`#020304`。Visio 只读重开原件及此副本，两份均为两页，实际对象模型读到文字、坐标和 RGB 值；关闭后摘要不变，并导出了第二页 PNG。API、模块版本、schema、备份及迁移声明无需变化；修正范围为验收输入及回归。041/042/057/058 改用该完整图纸，原八部件文件保留为结构单测输入。[原应用回执](taoffice-research/visio-native-reopen.json)

首次更换夹具的 Browser 回执 `run-20261129-024047-580629400` 保留：首页超时及文本行尾断言失败。修正为 Visio 原生保留的 `Delivery\n` 后，`run-20261129-024539-609073500` 进一步发现夹具处理脚本将默认 XML 命名空间改成 `ns0:`，libvisio 对该有效前缀变体输出空白 SVG；搜索和导出检查均实际失败。恢复原生默认命名空间后重新执行同样的搜索、渲染和导出断言；没有删除断言。该前缀变体的解码保真度限制保留为已知缺口。最终完整夹具和副本再次由 Visio 只读重开，页数、文字、位置、颜色及原件摘要均符合预期。

最终 Browser 回执 `receipt-run-20261129-024814-236868200` 的 041/057 两项通过，签署回执已生成。新的夹具摘要为 `9faef0d45c3c54f562716c40e65920a62c4490ce9f9bada46eae8e2920e02ecc`，只读重开的编辑副本为 `919f9c163e2a4c417b22a63492ca084772921be7b65dc65e6545dfb034360d8b`；完整 Native 另存和最终跨平台回执仍开放。

`f9915b64d` 的 Windows Browser 首轮为 90 通过、4 个首页加载超时和 1 个缺 SSH/SFTP 夹具的跳过；相同输入的四项复跑已通过。两轮原始回执为 `receipt-run-20261129-013949-413631800` 与 `receipt-run-20261129-020740-187279600`。新的 Visio 夹具及对应四项用例仍须在当前验收输入下补齐 Browser/Native；尚未将本机构建或直接调用另存函数算作 Native 系统另存回执。

`158e7e973532726e1dede11e973e9b127759e198` 的 Browser 完整选集已生成 `receipt-run-20261128-234951-069949900`：95 项中 91 通过、3 失败、1 跳过，执行身份稳定。015/019 当时缺少本机 Excel 前端生成物，补齐后在相同源码和用例摘要下于 `receipt-run-20261129-005202-906771000` 通过。手机崩溃回归 012 的旧 pnpm shim 进入自动安装，外层 120 秒超时后子进程仍持有输出管道；保留进程栈与原始失败，结束该轮所属子进程后 runner 正常完成回执。修正 Node 22/pnpm 10 和 Python UTF-8 环境后，012 在 `receipt-run-20261129-005320-244032500` 通过。中间一次 GBK 解码失败也保留。008 仍因没有 SSH/SFTP 夹具跳过。

主动准备 macOS WebM 的回归保护补充为：只有核心返回 `too_large:` 时退回授权流，权限、取消和解码错误不使用这条回退。Native 026 使用原 12 秒视频加合法 EBML Void 生成 34,748,481 字节 WebM，保留原小文件五秒 seek 和真实 seeked，再检查大文件以 stream 就绪、Space 推进、切走暂停及源哈希。UI-KEY-03/05/06 和现有四平台签名输入继续适用，API、schema、备份和迁移声明不变。23 项媒体单测、生产 Vite、TypeScript、Rust 格式与构建身份的 8 项单测通过。最终 Windows 和跨平台执行仍开放，dry-run 仅验证用例和 verb 兼容。

原有 18 份 GitHub QA 分片的 runner 签名、ZIP 内回执列出的逐文件摘要与长度已独立复核；原始 ZIP 保存在 `C:/tqa/m4-resume/hosted/<run>/raw/<artifact-id>.zip`，每轮另有 `verified-receipts.json`。d6982d541 的核心候选四目标已齐，7 份 updater 签名有效，`latest.json` 的 11 个平台键正确绑定，SHA256SUMS 相符。Windows MSI 和 NSIS 的 Authenticode 为 NotSigned，符合当前 main 政策。ARM macOS 构建记录固定证书 SHA1 `27208EA12720F93C293D310EBC51D6F843E094E5`；安装后的主机、Gatekeeper/TCC 和各 G1–G11 平台回执仍须分别登记。

对 133,163,512 字节的 d6982d541 AppImage 完整解包清点，未发现 TaOffice 模块或 plugins 目录。其核心 ELF 未剥离，为 188,903,873 字节；WebKit 和 JavaScriptCore 也占较大体积。同文件 XZ/1 MiB 重打包仍超过上限；剥离核心符号后 XZ 的 SquashFS 为 106,905,600 字节，加 runtime 仍超 100,000,000 字节。因此不能以去掉模块或单独换压缩参数宣称达标。

Linux 候选构建改用 thin LTO、单 codegen unit、`opt-level=s` 和符号剥离，release Native QA 使用相同设置。构建身份逐项记录 LTO、优化级别、codegen units 及 strip，避免重用其他设置的二进制。AppImage 再以 XZ/1 MiB 压缩；工具先核对 runtime 边界，重解包逐文件核对字节、权限、符号链接和大小写路径，只有体积不超过 100,000,000 字节才原子替换。之后按实际版本重新生成 updater 签名并验签，才允许核心清点和上传；失败保留诊断。DEB/RPM/AppImage 清点同时拒绝独立模块目录并检查体积。API 1 兼容契约保持不变。

这批变化只调整构建与打包，未新增界面入口；保留完整 TaOffice、ui-contract 和 crash-regression、G9 安装件清点及实际安装用例。真实 SquashFS 的 3 项测试、26 项发布工作流/依赖测试和 8 项 QA 构建身份测试通过。新候选的实际体积、启动和平台回执仍未生成，不将预计压缩收益当作门禁通过。

`19d5561f3` 的 Windows Browser 首轮回执 `receipt-run-20261129-010557-359115600` 为 61 通过、33 失败、1 跳过。33 项均在 setup 或第一个 open 动作发生首页超时或连接被拒绝；保留开发服务器不响应、重启、进程栈及 CPU 观察。相同源码、runner 和逐用例摘要的 33 项在 `receipt-run-20261129-012512-599631300` 全部通过，合计覆盖 94 项通过，008 缺夹具跳过。原轮和复跑独立保留，不生成替代 runner 回执。

签名脚本另经实际 shell 管线测试，发现默认 Tauri 配置的版本字段是 `../package.json`，不能作为签名的应用版本。默认值改读 package.json 的实际版本，同时保留工作流 SemVer 覆盖。修改前默认版本断言失败，修正草案及实际脚本的 4 项测试覆盖默认版本、覆盖版本、压缩失败停止签名、缺少密钥时停止处理。尚未派发带错误版本签名的正式候选包。

## 2026-11-28 Windows 接续与媒体定位

交接源码为 `d6982d54153c7d5a591fcd8754c4d8de4e43af21`。本次机器的实际工作树为 `C:/code/person/taomni`，没有交接中的 D 盘与本地归档。原始 GitHub ZIP 重新下载至 `C:/tqa/m4-resume/hosted/<run>/raw/<artifact-id>.zip`；每项下载另存 UTC 时间、ZIP SHA-256、源码、工件目录、选集、runner 镜像、构建身份、原始 `runner_receipt.json` 与 `summary.json`。交接代理在本机超时，Git for Windows 的 engcapa 凭据和 GitHub 直连可用。

主矩阵 [46152102300](https://github.com/engcapa/taomni/actions/runs/46152102300) 已结束。Linux Ubuntu 22.04 X11 Browser 为 95/95，Native 为 101/101。macOS 15 Browser 为 95/95，Native 为 97/100。026、032、045 均在读取正确元数据后，经一次 ArrowRight 触发播放器错误及移除；032 在分片 3 第 24 步失败，另外两项在第 22 步失败。026/032 的失败 HTML 显示重新准备播放，045 显示 `Media failed to load`，原始控制台没有更细的 MediaError。保留这些失败，不以其他 macOS 版本通过覆盖。

Media 0.3.0 的原生准备按对象插入顺序优先选 VP8/Opus WebM。macOS 15 能读取此容器的元数据，却在定位后失败。0.3.1 将 macOS WKWebView 的 WebM 及 Matroska 兼容模式交给已有签名宿主，准备播放优先 MP4/H.264/AAC。显式导出、源授权与摘要、后台暂停、32 MiB 转换边界、取消、清理和 API 1 保留。新增有界的被动事件观察，记录 MIME、源协议、MediaError code/message、readyState、networkState、seekable、buffered、seek 请求、seeked 和切源；历史在源替换后保留，旧播放器监听在卸载时清理。

此次涉及原生媒体控件及其键盘定位、播放/暂停、焦点上下文，适用 UI-KEY-03、UI-KEY-05、UI-KEY-06，没有新增规范例外。025/026、031/032 保留五秒定位、Space 实际推进、切走暂停和源摘要，并要求定位结束及真实 seeked；045 保留四种旧格式和同样的键盘断言。`media_playback_trace` 只读取生产观察，输出独立 JSON 工件，不改变播放器。043/044/046 继续保护裁剪、取消恢复、导出和重开。

修改前新增的格式选择回归失败：同时支持两种容器时实际选择 WebM；修复后媒体 21 项单测通过，覆盖准备格式、WKWebView 路由、真实转换参数和 URL 释放、seek 观察及旧监听清理。模块使用现有四平台构建与签名工作流，新增前端文件在整个 frontend 目录的签名输入检查内；宿主版本与模块清单同步为 0.3.1，数据 schema 及空备份/迁移声明维持 1。Windows Browser/隔离 Native、macOS 15/26 与 Linux 的最终同源码结果仍须补齐后才关闭修复验收。

本机 Windows Browser 的前两次尝试在 Vite 冷启动时分别卡在首页 HTTP 和根节点挂载，已保留诊断，未当作产品通过证据。独立 Playwright 只读探针随后确认主界面挂载、没有页面错误或未完成请求；完整选集再次执行中。

核心候选 [46152140216](https://github.com/engcapa/taomni/actions/runs/46152140216) 的已收安装件为 Windows NSIS 37,551,265 字节、MSI 52,699,136 字节、Linux DEB 59,450,242 字节、RPM 59,446,697 字节及 AppImage 133,163,512 字节。AppImage 超过设计的 100,000,000 字节上限，体积门禁开放；尚不能仅凭依赖图排除检查关闭逐文件打包清点或签名门禁。

同源码 macOS 26 对照 [46152731755](https://github.com/engcapa/taomni/actions/runs/46152731755) 已完成，Browser 75/75、Native 82/82。026、032、045 与 040/060 均通过。四个 Native 分片和两个 Browser 分片均保留原始 ZIP、镜像、选集及回执；这是对 macOS 15 失败的系统版本对照。

按本机用户提供的 WPS 入口，使用 WPS 12.1.0.29690 的文字、表格和演示自动化接口，以只读参数重开主矩阵生成的 9 份 Linux Native 输出。四份 DOCX 均读到编辑后的正文及表格值；`revised.docx` 为两页，DOC/ODT/RTF 转换结果分别为一、二、一页。两份 XLSX 的输入及公式值相符，`Inventory!D2=47`、`E2=Review`；三份 PPTX 均为两张，含预期编辑文字。所有文件重开前后 SHA-256 相同。首个跨表辅助断言查错工作表，原始读取已包含正确的 Inventory 值，修正为该表后单独复验通过，原始失败保留在本机归档。此项证明应用读取内容，未完成 WPS 外观逐页对照；Project 与 Visio 的原应用验收仍开放。[逐文件 WPS 回执](taoffice-research/wps-reopen-d6982d541.json)

## Windows 编辑与另存验收

受测产品提交为 `f6388728bbf1ce74f1567d0fb2b8321946c86cb8`。Windows Browser 选集通过 94 项，Native 通过 100 项，各有 1 项因缺少 SSH/SFTP 夹具而跳过。两个模式下的 TaOffice 均为 33/33。Browser 的 UI 契约为 40/40，崩溃回归为 34/35。Native 分别为 42/42、38/39。跳过的是同一个 `TC-FILE-OPEN-008`。

| 编辑入口 | Windows Browser | Windows Native |
| --- | --- | --- |
| Word 页面 | 021 验证在纸张内编辑正文与表格、保留混合格式和取消关闭后的草稿。053 验证旧格式转存及归档内只读预览。 | 022 将两页 DOCX 另存并从磁盘重开。054 将 DOC、ODT、RTF 分别转存为 DOCX，并检查原件哈希。 |
| Excel 工作表 | 019 验证网格内输入、无效数值反馈、Tab 提交与移动、表头与公式保护、取消关闭后的草稿。 | 020 安装签名模块、取消系统另存、再次保存并重开 XLSX。Microsoft Excel 16.0 build 20625.0 用普通只读方式打开副本，Totals 工作表保留 QuarterlyTotals 表，A2 为 Mechanical Keyboard，B2 为 15.5，C2 保留公式 `=B2*2` 并读到结果 31。 |
| PowerPoint 普通视图 | 039 验证缩略图键盘导航、选中页与编辑区同步、编辑另存和新建演示文稿。059 验证 PPT 与 ODP 导入。 | 040 在取消系统另存后重试，重开并核对两页 PPTX。060 将 PPT 和 ODP 分别转存为 PPTX，再从磁盘重开。 |

Browser 回执为 `receipt-run-20261128-163532-846234100`，Native 主选集回执为 `receipt-run-20261128-164911-719051300`。截图按 Word 页面编辑、Excel 单元格编辑、PowerPoint 缩略图导航排列。其中 Word 截图来自同一提交的 Browser 回执 `receipt-run-20261128-163517-477624800`。Word 纸面与焦点对应 UI-FND-04 和 UI-FOC-02，Excel 输入与键盘行为对应 UI-INP-06、UI-INP-07、UI-KEY-04，PowerPoint 列表导航对应 UI-LST-03 和 UI-LST-05。[三个编辑界面](taoffice-research/office-windows-editing-f6388728b.jpg) · [Windows 原应用逐文件读回](taoffice-research/office-microsoft-reopen-f6388728b.csv)

## PowerPoint 普通视图的幻灯片导航

PowerPoint 0.1.2 在左侧显示按顺序编号的真实幻灯片缩略图，右侧显示所选页或其文本编辑器。单击缩略图、在列表内按上下方向键、Home、End、Page Up 或 Page Down 会同步焦点、选中标记和当前页，输入标题前缀可定位幻灯片。预览和可见缩略图在同一个隔离渲染器中共享已加载的 PPTX，缩略图最长 192 像素、最高 144 像素。浏览器 039 和原生 040 对照 UI-LST-03、UI-LST-05 检查缩略图、焦点、画布以及原有的编辑和另存流程。[Microsoft 365 普通视图说明](https://support.microsoft.com/en-us/powerpoint/training/choose-the-right-view-for-the-task-in-powerpoint)

PowerPoint 0.1.3 先交付当前页画布，再由同一隔离渲染器为可见缩略图编码。模块通过 `MessagePort` 传输 PNG 字节，由宿主窗口创建图片 URL。主画布解码失败提供重试，缩略图解码失败显示页标题。039 和 040 等待两张缩略图真正解码后验证导航和另存。039/040 及已登记的旧格式导入 059/060 共用模块的四目标签名构建矩阵。

PowerPoint 0.1.4 将隔离渲染器随模块签名为独立 HTML。Linux WebKitGTK 上的回执将旧 `srcdoc` 流程的失败定位为握手超时。新流程在独立文档执行脚本后由框架主动建立 `MessagePort`。039 和 040 通过真实幻灯片画面及框架访问结果验证此路径。[Linux 回执](https://github.com/engcapa/taomni/actions/runs/46146706786)

## Word 与 PowerPoint 语料往返

在 Linux x86_64 使用产品提交 `adc72e2760a950bdeb624dbefaf4d8adda751244` 的 Word 0.2.0 和 PowerPoint 0.1.0 读写实现。样本固定于 Apache POI 的 `f63b77bb7497d950073969f9d418f2270dd87edd`。每份输入均比对了 Git blob 身份，原件、输出的 SHA-256 以及逐文件结果列于回执中。 [Word 语料](https://github.com/apache/poi/tree/f63b77bb7497d950073969f9d418f2270dd87edd/test-data/document) · [PowerPoint 语料](https://github.com/apache/poi/tree/f63b77bb7497d950073969f9d418f2270dd87edd/test-data/slideshow) · [逐文件回执](taoffice-research/office-roundtrip-f63b77b.csv)

| 类型 | 输入 | 已生成副本 | 无可编辑段落 | 拒绝的输入 | LibreOffice 重开并读到编辑值 |
| --- | ---: | ---: | ---: | ---: | ---: |
| DOCX | 30 | 20 | 9 | 1 | 20/20 |
| PPTX | 30 | 22 | 7 | 1 | 22/22 |

每次运行选取第一个受支持的非空段落，替换为 `TaOffice roundtrip <原文件名>`。保存后重读编辑值，对比 OPC 部件名和每个解压部件的字节。Word 副本仅变更 `word/document.xml`，PowerPoint 副本仅变更选中段落所在的幻灯片。使用 LibreOffice 24.2.7.2 的独立配置以只读模式打开全部副本，禁用宏和外部链接更新，遍历 Writer 文本与表格及 Impress 形状与表格。42 份副本均读到替换文本。另经 PDF 导出和文本提取，38 份能读到完整替换文本。其余 4 份 PPTX 的完整编辑值仅在这次 Impress 文档模型读回中检出。

`deep-table-cell.docx` 触发 Word 的 128 层 XML 嵌套上限。`keyframes.pptx` 内部声明宏演示文稿类型，并包含 `ppt/vbaProject.bin`。语料中的保护文档、字段、SmartArt、图片和嵌入媒体保留其只读语义。

Linux WPS Office 12.1.2.29183 在隔离的 X11 会话中用“另存为 PDF”重开和导出了这 42 份副本。逐文件回执记录了每个 PDF 的 SHA-256、页数以及按空白规范化后能否提取完整编辑值。Word 为 20/20，PowerPoint 为 17/22。`45541_Footer.pptx`、`45541_Header.pptx`、`45545_Comment.pptx`、`highlight-test-case.pptx` 和 `table-with-different-font-colors.pptx` 的 WPS PDF 均未检出完整编辑值。下节记录这五份原件及副本在 Microsoft PowerPoint 中的首页对照。Microsoft Project 和 Visio 原应用重开仍待有相应应用的环境验证。

### Windows Microsoft PowerPoint 首页对照

使用 Windows 上的 Microsoft PowerPoint 16.0 重开上述 5 份原件，以及用同一组 Apache POI 输入和本分支读写代码重新生成的 5 份副本。逐份核对输入 SHA-256。副本均只变更 `ppt/slides/slide1.xml`，PowerPoint 形状模型和导出的 PDF 首页都读到完整编辑值。直接导出原件和副本的首页 PNG 并排对照，三个标题保留了原色、对齐和两行排版。后两份表格中的较长替换文字在单元格内换行，行高随之增加，邻近内容也出现在截图中。原 Linux WPS 导出的 5 份 PDF 仍保留各自的文本提取结果。[首页对照截图](taoffice-research/pptx-powerpoint-first-page.png) · [逐文件哈希与对照区域](taoffice-research/pptx-powerpoint-first-page.csv)

### Windows Microsoft Word 与 PowerPoint 重开

在 `f6388728b` 的 Windows Native 主选集结束后，按 runner 回执核对 022、040、054、060 的模块包与输出摘要。Microsoft Word 和 PowerPoint 16.0 build 20625 各以普通只读方式重新打开本轮实际保存的 4 份 DOCX 与 3 份 PPTX。全部读回预期编辑值，关闭后文件 SHA-256 均与打开前相同。与上一轮各自的输出逐部件比较，6 份的所有 OOXML 部件字节一致，RTF 转存件仅有 `docProps/core.xml` 的创建与修改时间变化。

同一 PowerPoint 会话还打开了用 `f6388728b` 的演示文稿模块对上述 Apache POI 语料重新编辑得到的 22 份 PPTX。逐件核对输入与输出 SHA-256，每份仅变更 `ppt/slides/slide1.xml`。22/22 均以实际页数打开，从首页形状或表格单元格读回完整编辑文本，正常关闭后副本哈希均保持一致。对前节五份样本又分别导出原件和副本首页。在 1280 像素宽的画布上，五组图片的差异像素外框均与前节记录相同。逐像素对照覆盖这五份的首页，其余样本的结果覆盖页数和首页编辑值。[本轮 30 份 Office 副本的输入、输出与读回值](taoffice-research/office-microsoft-reopen-f6388728b.csv)

历史提交 `1acd5cf3a216f60fe5e6f228290d1a1fd7536ee2` 的 27 份回执包含其 Windows Native 的 7 份系统另存副本，以及 20 份与历史 Linux 输出逐文件 SHA-256 相同的公开 Word 副本。Word 读回正文与表格，PowerPoint 读回两页及其预期标题。27 份文件在原应用重开前后都通过 SHA-256 对比。这 20 份公开 Word 的原应用证据来自该轮，Native 回执为 `receipt-run-20261128-145838-889896600`。[历史逐文件读回与摘要](taoffice-research/office-microsoft-reopen.csv)

## Word 页面编辑与缩放

Word 0.4.0 的编辑区按文档顺序显示正文、标题和表格，纸张宽高与页边距读取自 DOCX 的节设置。用户可在原行列输入文本，Tab 和 Shift+Tab 按正文及表格顺序切换，Escape 返回阅读视图。状态栏的缩放在阅读、编辑间保留。编辑范围为既有的单段文字和表格单元格，带域的段落保留静态值；原始打印预览仍用于检查页眉、图片及复杂版式。TC-TAOFFICE-021、022、053、054 覆盖现代与转换文档的编辑和副本保存。纸张内容遵从 UI-FND-04，键盘焦点遵从 UI-FOC-02。[Microsoft Word 视图](https://learn.microsoft.com/en-us/office/vba/api/word.wdviewtype) · [Word 文档缩放](https://learn.microsoft.com/en-us/office/vba/api/word.view.zoom)

## 旧版演示文稿导入

Windows Browser 回执 `run-20261128-142945-077647600` 同时通过 039、059。059 使用 Microsoft PowerPoint 导出的两页 PPT、ODP，在 Explorer 内导入，直接下载 PPT 的转换结果，编辑 ODP 首页标题后下载。PowerPoint 16.0 build 20625 用普通打开命令重开两份下载文件，读回两页及各自首页标题，第二页均为 Delivery appendix。原件的 SHA-256 在用例中独立核对。PPT 副本的 SHA-256 为 `a0a1fd54e5d38910339a68052d4cb4bbf560e2566fc9d05c64fb7c3fb3b32407`，ODP 编辑副本为 `b7901ddd7af796693111fc8b2d1f836b535b359fd5d60a0b23044717c9b9dc61`。

首次重开暴露两处生成器兼容性问题。Office Oxide 的幻灯片母版和备注母版引用了同一主题部件，PowerPoint 需要独立的备注主题。OfficeParser 生成了空的 normalViewPr，而此节点需要两个恢复布局元素。导入模块在生成副本时分别处理这两种情况，并保留独立的单元回归。签名模块的安装、系统另存与重开由 TC-TAOFFICE-060 验证。

## Project 交换格式语料

使用 Project 0.5.0 宿主的导入代码转换了 MPXJ 固定版本中的全部 19 份 MPX。独立 XML 解析器从生成的 MSPDI 文件读到 305 项任务、23 条前置关系、16 项资源、6 项分配和 39 份日历。德语样本中任务 12 的前置 UID 为 11，滞后量为 4800 个十分之一分钟，开始日期为 2003-01-09。逐文件记录保留了原始 Git blob、输入与输出 SHA-256 和各项计数。 [语料及逐文件回执](taoffice-research/project-exchange-63cdc4e.csv)

## Visio 页面与外观

从 libvisio 0.1.12 的官方源码包取出全部 34 份 VSD 和 VSDX。使用 `adc72e276` 的模块 WASM 和产品 SVG 清理函数解码，再以 Chromium 渲染页面。在独立配置中使用 LibreOffice Draw 24.2.7.2 打开原文件并导出 PDF。32 份图形在两端共得到 34 对可比较页面。另两份 `recursion-cycle.vsdx` 和 `tab-short-prefix.vsdx` 的解码器返回零宽高页面，TaOffice 显示格式错误，Draw 也没有导出 PDF。 [固定版本语料](https://dev-www.libreoffice.org/src/libvisio/libvisio-0.1.12.tar.xz) · [逐页回执](taoffice-research/visio-libvisio-0.1.12.csv)

比较时将页面等比放入 480 × 480 白底画布。34 对页面的宽高比相对差均小于 1.5%。用任一颜色通道低于 224 判定有墨迹后，33 对有墨迹的页面中，两个渲染结果的交并比中位数为 0.3821。薄线、文字换行和图形填充可明显影响该数值。抽查中，`color-boxes.vsdx` 的色块位置吻合，`Visio11PlanWithDimensions.vsd` 的文字换行有差异，`dwg.vsdx` 的嵌入对象填充和 `tdf154379-QuickStyleFillMatrix.vsdx` 的主题填充也有差异。Microsoft Visio 的原应用外观仍待对照。 [六份样本并排截图](taoffice-research/visio-libvisio-0.1.12.png)

Visio 0.1.1 的 VSDX 副本支持修改简单形状的纯文本、PinX/PinY 及已有的字面填充色和线色。编辑器按 OPC 页面关系定位目标。带签名或受保护的文档、带公式的单元格、连接与继承的形状保留查看能力。模块通过核心的文档草稿和另存能力处理关闭、取消及权限。编辑结果保存在用户文档中，模块数据 schema 为 1。

Visio 0.1.2 实现设计 §8.5 的当前页 PDF 对照导出。模块根据已完成预览的草稿生成一页白底、无损位图 PDF，页面尺寸取自原图，屏幕缩放与主题只作用于界面。栅格化的目标分辨率为 192 dpi，单边最多 4096 像素，总面积最多 4194304 像素。若 96 dpi 的完整页面已经超过上限，查看器提示使用 SVG。导出使用共享按钮和窗口所属的另存选择器，保留形状草稿。旧核心按其声明的扩展名提供对应按钮，归档预览和远程临时文件沿用只读规则。适用 UI-CTL-01、UI-PAT-15、UI-FND-04、UI-FND-07。

Windows Chromium 的 TC-TAOFFICE-057 从资源管理器打开两页图纸，将第二页的形状 3 改为 Release confirmed，PinX 改为 4.25 英寸。下载的 SVG 含新文字，下载的 VSDX 重读得到两项新值。与输入逐部件比对，仅 visio/pages/page2.xml 有变化，另 7 个部件的原始内容逐字节一致。用例同时验证焦点返回、无效坐标禁用保存及输入法组词时的 Escape。TC-TAOFFICE-058 包含签名模块的系统另存取消、重试及从磁盘重开，实机回执由集成验证归档。

## 图片预览语料

Image 0.1.0 在 Linux Chromium 上打开了 33 份公开输入。15 份 PSD、3 份 HEIC 和 10 份相机 RAW 输出了可独立读取的 PNG。PSD 与 psd-tools 1.27.0 的内嵌预览或合成图、RAW 与 LibRaw 的内嵌缩略图、HEIC 与 libheif 的输出分别缩放至 48 × 48 后比较了 RGB 像素。平均绝对通道差在 0–255 标度上分别为 0、0–0.84 和 0.03–4.96。逐文件记录包含输入、输出摘要和两端尺寸。 [逐文件回执](taoffice-research/image-preview-corpus.csv)

两份 DNG 没有可显示的内嵌预览，LibRaw 同样报告无缩略图。另一个标为 DNG 的 Samsung 输入实际以 JFIF/JPEG 开头，模块提示无法读取 RAW 目录。两份 HEIF 输入未能解码，其中一份使用非压缩 RGB；本机独立读取器也未能打开。 [PSD 来源](https://github.com/psd-tools/psd-tools/tree/b5637927626c7e577ffb5b8925901fc9d06c69f9/tests/psd_files) · [HEIF 来源](https://github.com/strukturag/libheif/tree/12a259a5882dd99d45ec5fc77e296a3b620d1e2e) · [相机来源](https://raw.pixls.us/)

## 核心 RAR 解压

在 Linux x86_64 用提交 `51049cdb1` 的核心目录读取和解压实现验证了 35 份输入。34 份来自 rars 0.13.1 的固定上游语料，另 1 份模拟普通 RAR5 文件只下载到一半。28 份成功解压，包含 36 个文件、2,334,604 字节。与 UnRAR 7.00 独立解压的目录、文件名和每个文件的 SHA-256 逐一相符，覆盖 RAR 1.3、3.0、4.2、5.0、固实压缩、PPMd、过滤器、注释和恢复记录。3 份密码保护文件和 3 份分卷显示了对应的限制提示，截断文件提示输入不完整。7 次拒绝后目标目录均为空。 [上游样本](https://github.com/bitplane/rars/tree/b7b3ba2d1492b0c5fc68d01678a476184de1e9e1/crates/rars/tests/fixtures) · [逐文件回执](taoffice-research/archive-rar-0.13.1.csv)

## Linux 回归

在产品提交 `adc72e276` 运行 TaOffice、UI 契约和完整崩溃回归 Browser 选集，88 项中通过 86 项。所有 TaOffice 用例通过。`TC-FILE-OPEN-008` 缺少 SSH/SFTP 夹具。`TC-FILE-OPEN-004` 在第 102 步等待 Markdown HTML 下载超时，相同步骤已在基线 `8eea6ebea` 复现。Browser 回执为 `receipt-run-20261128-115028-521141847`。

相同产品提交的 Linux Native 使用 QA release、七份独立签名模块包和隔离的 Xvfb `:108`、D-Bus 与 XDG 目录。主选集 94 项中 91 项通过，1 项缺少 SSH/SFTP 夹具。媒体裁剪另存和 Vault 键盘解锁首轮失败，在相同二进制及原用例上各自重跑通过。媒体回执包含取消后恢复控件、原件哈希、导出尺寸与时长，以及重新打开并播放输出。主选集回执为 `receipt-run-20261128-120958-984431962`，媒体与 Vault 的复跑回执为 `receipt-run-20261128-125125-036784396` 和 `receipt-run-20261128-131503-783536615`。
