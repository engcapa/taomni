# Linux Core 与本地验证记录

[任务看板](implementation.md#task-board) · [历史 Windows 回执](windows-core-checkpoints.md) · [CEF 单独评审](g-cef-01-review.md)

## 2026-12-29 · 接手基线

- 分支 `feat/browser-v2`，本地与远端起点均为 `f3d78fa0eaafd65d86139e2d552df8481edd1cdc`。当前完整 Git 对象库、远端公布的引用和仓库提交 API 均未找到 `6449fdd52`、`65b1863b1`，API 两次返回 422。没有拿到 diff，无法判断内容或等价提交，未合入。
- 本机 Debian 13 x86-64，Linux 6.18.64，glibc 2.41，Node 22.22.0，pnpm 10.32.1，Rust 1.94.0，Python 3.12.14。用户指定只在 Linux 实测，其他系统的历史回执不计为本轮证据。没有触发 GitHub 工作流、合入主分支或发布。
- 本轮 Browser 用独立 Chromium 140.0.7339.16、单 worker、每用例独立上下文。Native 目标为 `com.taomni.app.qa`、WebKitGTK 4.1 和独立 Xvfb。下文路径相对忽略目录 `qa-ui-auto-report/`，保留本地 `summary.json`、`runner_receipt.json` 和各用例目录。静态检查、失败和运行中变更的回执均不参与通过统计。托管结果全部待补。
- 初始产品输入 SHA-256 `47e463c2e749236adc08816b8f4613c73687f751b7b1702300a9d37eaa3fea93`。先前 20 个 vendor 文件的 rustfmt 差异仍在，未重写第三方代码。

## 01G · Linux 独立 Core 观测

保留 TC-BV2-009 的 85 步、全部四项 requirement、48 个旧命令及两个过渡命令的真实调用、相邻入口和零外发检查。新增 Linux Native 目标。已有 policy 选择和空依赖不变。预检绑定当前源码、隔离回执、QA 标识、二进制摘要和 XDG 专属目录。先在文件内查找现役及退役标记，再用 `readelf` 独立读取依赖表。检查应用资源位置、运行映射、进程树和两个 WebKit 子进程，按 PID、启动时刻和当前映像复核 driver 所属进程。每次观察必须认出真实主窗口，合成旧文件保持不变。

观察边界为该 QA 可执行文件和上述时刻，不能证明发行安装器、任意第三方动态载入或采样间隙的全部行为。单测已覆盖来源不符、错 XDG 根、错平台、退役处理器、丢失 WebKit 对照、出现 CEF 及进程被替换。脚本测试 77/77，`pnpm check:refactor` 通过。24 个声明支持 Linux 的 TC-BV2 Native 案例通过 dry-run，均未据此计为实测。

### 首轮环境诊断

| 运行目录 | 结果与原因 |
|---|---|
| `linux-core-b1/run-20261229-155902-015896324` | 0 通过，8 失败。Vite dev 首屏、导航和控件超时 7 项。009 遇到运行期间修改观察器造成的导入错误。回执不稳定。 |
| `linux-core-b2/run-20261229-160749-103219858` | 009 的 85 步执行通过。运行期间观察器变更，`identity_stable=false`、退出码 1，此次不计通过。 |
| `linux-core-b3/run-20261229-160944-429544915` | 脚本测试文件在本次启动后更新，主动中止。没有完成回执。 |

冷启动单用例捕获 2,328～4,058 次模块请求。此后使用相同入口、相同预览替身和 Vite `mode=qa` 的本地独立构建，额外保留观察器动态导入的八个原始 TypeScript 入口，引用同一份构建内的共享模块。preview 只绑定 `127.0.0.1:5001`。未改动产品源码、用例内容或等待门槛。用例清单指向仓库原 YAML，显式过滤 ID，要求全部通过。

### 字体与控件可见性

`linux-core-b4/run-20261229-161155-765388152` 同源，3 通过、5 失败，0 跳过。009、027、OFFLINE-MAIL-002 执行通过。APP-PROXY-001 第 19 步的状态节点已经带有正确保存端口，Playwright 连续 47 次判定为隐藏。DRAFT-001 第 25 步编辑结果不符，OFFLINE-MAIL-003 第 50 步、SESSION-001 第 14 步和 SETTINGS-STATE-001 第 18 步未能完成可见交互。该轮截图大面积缺失文字，作为诊断记录保留。

隔离对照发现本机 Fontconfig 默认把 Inter 和 sans-serif 映射到 OpenAI Sans WOFF2。该 Chromium 的三行测试文字高度均为 0。仅对 QA 子进程设置本地 `FONTCONFIG_FILE`，继承系统规则并排除 `/usr/share/fonts/openai-sans/*.woff2` 后，Inter 匹配 Noto Sans，三行高度变为 15、24、15 px，中英文均可见。未改动系统字体或应用设置。

### 01G 首批可复核 Browser 回执

`linux-core-b5a/run-20261229-162043-828341115` 在上述字体配置下执行 TC-BV2-009、TC-BV2-APP-PROXY-001、TC-BV2-DRAFT-001，3 通过、0 失败、0 跳过。用例与运行回执均为退出码 0。核对原 YAML 摘要和 24 个回执文件的大小、SHA-256。产品输入同接手基线，runner SHA-256 `f04d084339b6ad6054d8dc6b881523ccf6398d0eb788e954930163748d495e66`，执行期间稳定。009 的五份分阶段观测与菜单、模块管理截图保留在用例目录。尚待 Linux 原生进程证据、相邻工作流和托管验收。

## 00B 与 01 · Browser 分批回放

同一产品输入、相同字体配置和同一 runner 下，`linux-core-b5b/run-20261229-162312-454826264` 共 23 条，22 通过、1 失败、0 跳过，171 个附件复核。TC-BV2-LINK-STATE-001 在第 64 步达到整条用例时限。保留失败截图、DOM、控制台、trace 和退出码 1。限制并发构建可用 CPU 后单独复跑，`linux-core-b5c/run-20261229-165256-021245867` 在 87.71 秒完成，1 通过、0 跳过、退出码 0，9 个附件复核。原 YAML 与时限不变。

合并 b5a、b5b、b5c 的最新匹配结果，26 条 Core 适用 TC-BV2 Browser 均有通过回执。涵盖独立文档、Explorer、File、ZIP、草稿、锁定、关闭与取消、应用代理、设置、网页链接、书签、离线 Mail 权限、备份预览和默认拒绝 Agent。地址栏往返 TC-BV2-DRAFT-002 依赖尚未提供的新版在线工作区，原用例和断言保留，未执行。映射核查用 `check_legacy_qa.py --full`、`check_mixed_documents.py --full` 和 `check_web_link_core.py --full`。70 个旧用例的冻结 3,567 步中有 3,388 步原样保留，155 步迁移，23 步退役并替代，1 步加强。45 项静态脚本测试通过，Core 依赖树无 CEF。静态映射不能代替在线或混合场景实测。

## 01A–C、01G · Linux Native 覆盖准备

12 条既有用例增加 Linux 目标，保留原操作、检查点、超时、policy 注册及依赖。包括 027、AGENT-OFF-001、APP-PROXY-002/003 和 OFFLINE 的 EXPLORER-001、LOCK-001/002、MAIL-001/002、PASTE-001、RESTART-001、SFTP-001。MAIL-001 沿用原有 Mail 依赖，签名 Mail 链接用例另计。SFTP 仅使用内存文件和独立回环服务。

- 在 027 的实际拒绝流程之外，AGENT-OFF-001 对比未签名残留、实际窗口、已验证的进程、映射与 TCP 监听端点。端点仅在内存比较。观察失败不得视作没有监听，两个采样点无法排除期间的瞬态事件。
- RESTART-001 只在 X11 或原 Windows 环境启用。X11 对照启动组内的可执行文件和内核启动时刻，要求有 WebKit 内容和网络进程。两次核对 Tauri 主窗的物理客户区与所属 X11 客户区，匹配不唯一时不发送关闭请求。使用正常窗口管理器关闭路径，核对原文档、退出确认前的恢复副本，等待原进程退出后用同一目录重启。
- 123 项相关脚本单测通过，12 条 Linux Native 在 `linux-core-extra-dry/run-20261229-165752-218601649` 通过 dry-run。没有把它们计作实测。runner SHA-256 `302dad157f70235bd6877eaeb413426207c6edcde8331104fe8cb171d0a38870`。
- 在 `linux-core-b6a/run-20261229-165821-605129627` 复跑触及的四条 Browser 用例（027、OFFLINE-LOCK-001、OFFLINE-MAIL-002、OFFLINE-PASTE-001），4 通过、0 失败、0 跳过。runner 与 dry-run 相同，原 YAML 摘要和 22 个附件核对通过。这四份结果取代 b5b 对应结果，未把跨 runner 的执行计作同一批次。

### Linux 执行环境与后台任务

- 独立检出 41fbfbcff，核对产品输入与当前工作树一致。pnpm 10 冻结依赖离线安装、pnpm build（含类型检查、桌面和移动端构建）成功，退出码 0。大块和动态导入警告保留在本地 linux-prod1.log。前三批提交的开发契约、目录审查和受影响用例选择已执行，未触发托管流程。
- 在隔离 WebKit 冒烟和升级夹具单测时，后台包装器两次在写入 PID 前读到了空文件。该环境的 PID 1 还可能保留已退出的 shell，单靠 kill(0) 会误报为仍在运行。每次启动改用独立的握手目录，读到完整正整数行才接受。Linux 只在内核明确报告已退出时把僵尸进程视为结束。退出码仍需从实际日志核对。后台脚本单测修复前有 4 项失败，修复后 10 项通过（linux-bg-unit1、linux-bg-unit2）。这是执行工具修正，不改变任何产品操作或用例断言。

<a id="linux-adjacent"></a>
## 00B · 相邻 Browser 与改前基线

- `linux-adj-b1/run-20261229-170104-761069030` 通过 10、失败 1、跳过 0，退出码 1。通过 BROWSER-008、EXPLORER-013、FILE-OPEN-005/006/010/049、MODULES-052、UIC-041-core-proxy-editing、UIC-DLG-core-quick-link、WS-002。唯一失败 TC-WS-070。已核对 86 项附件。
- TC-WS-070 冷开 HTML 第 15 步的单帧上限为 165 ms。首轮第 5 帧 173.9 ms，限制其他构建的 CPU 后单独复跑，第 7 帧 348.3 ms（`linux-adj-b2/run-20261229-171110-621799642`，0/1、11 项附件）。原始帧、CPU profile 和 trace 均保留。两次 runner 摘要均以 `302dad157f70` 开头。
- 同机独立检出设计基线 `36fd55db92fccb9659924669f1d1d244352ac3d6`，使用该版本的 QA 构建、原始 runner、相同浏览器与字体，移除两个当时不存在的观测模块入口。相同 YAML 文件 SHA-256 `532739d7ae69eb0e8f57bc90b27ed25bcbdc87d1adc133b900bfe7485aa484be`，历史工作树内 `linux-pre-b1/run-20261229-171931-764907845` 的第 15 步第 7 帧为 179.6 ms，1 失败、0 跳过、退出码 1。源与 runner 摘要分别以 `56803b91c955`、`4d9f07855809` 开头，身份稳定，核对 11 项附件。这证明同一门槛在重构前也失败。不能据此推断耗时相同或豁免性能要求。

<a id="linux-upgrades"></a>
## 00A · 旧写入者和同源存储对照

Linux X11 的 UPGRADE-001 与 UPGRADE-002 仍需显式提供独立的 `TAOMNI_QA_BROWSER_V0613` 与 `TAOMNI_QA_BROWSER_PRE_V2` 检出目录，各自构建原版隔离 QA Release。CI 选择沿用原 ID 和依赖，缺少目录仍计能力缺口。运行器校验指定提交、版本、干净工作树、驱动路径、应用摘要及空 profile。要求仅有 lo 的网络空间和独立 X11 会话。旧写入者用单独 PID 空间、只读检出和运行专属可写目录。WebKitGTK 正常存储关闭后才把同一份数据交给新进程。

- 固定版本 `9cc7e79f6`（v0.6.13）与 `36fd55db9` 均已核对，冻结离线安装与 Cargo 元数据检查通过。真实 WebKitGTK 2.52.6 在两处只读检出和嵌套隔离中均能启动启用沙箱的空白页。没有使用线上地址。
- UPGRADE-002 仅在这个原生夹具中为两个同源页面加一次性非敏感存储标记。两次读取都必须为空，两个写入都须成功。原页面及图标仍各加载一次。服务器只记录固定结果路径，拒绝重复、顺序错误、失败或非直连的观测。诊断首轮把响应行也传给只收请求的检查器，按原用例调用入口重跑。隔离 Chromium 两个独立上下文产生 6 条期望请求；复用同一上下文明确产生 private-failure 并被拒绝（linux-up-probe1、linux-up-probe2）。
- 78 项脚本单测通过，`linux-upgrade-dry2/run-20261229-172147-338222000` 两项 dry-run 退出码 0。这些结果只证明夹具与存储对照有效。旧版写入、三个候选进程、完整备份与真实发行升级尚无本轮通过回执。
