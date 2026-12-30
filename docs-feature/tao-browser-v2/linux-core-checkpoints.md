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

## 01 · 相邻流程和本地单测

- `linux-adj-b3/run-20261229-173553-360642249` 5 通过，0 失败，0 跳过。TC-BROWSER-070、TC-MODULES-006/019、TC-VOICE-003、TC-UIC-DLG-browser-local-proxy。核对 26 项附件。
- `linux-adj-b4/run-20261229-174245-130193918` 4 通过，0 失败，0 跳过。TC-MODULES-001/003 和 TC-SHOT-001/010，核对 6 项附件。这两批 Browser 回执的 runner 摘要前缀均为 `70585d89d2a5`。截图用例仅证明浏览器预览里的触发、覆盖层及计时器，实际系统截屏另验。
- 移动端资源由用例重新编译，为避免影响桌面构建，TC-MOBILE-020 用 41fbfbcff 独立检出。同一产品摘要，runner 前缀 `302dad157f70`，`linux-mobile-b1/run-20261229-173819-937327084` 1 通过，0 失败，0 跳过，核对 8 项附件。模拟旧端，保留普通窗口输入与屏幕控制。真实配对和原生服务未由本例证明。
- 38 个文件的定向 Vitest 首轮 457/458。AgentBrowserUnavailable 的拒绝检查撞到 15 秒时限。固定独立 CPU 重跑该文件，10/10。另 29 个文件 268/268，含两阶段退出、升级、MFA、旧文档与工作区。共 726 项有通过记录。Rust 使用离线锁文件分包执行，HTTP/1 7、浏览器路由 33、出口转发 12，共 52 项通过。未执行托管流水线。
- 开发契约按 `f3d78fa0e...4825d90d9` 复核，15 个变化的用例。目录审查通过。默认规划因没有声明旧版目录而拒绝选择两条升级场景。为规划提供固定检出目录后，Linux 计划选中 5 条 Browser 和 15 条 Native Release，计划内缺口 0。实际执行还须核对两份旧 Release，不以规划回填。

<a id="linux-signed-history"></a>
## 00A · Linux 已发布载荷与初次启动

2026-12-29 在 x86-64 核验 [v0.6.13](https://github.com/engcapa/taomni/releases/tag/v0.6.13) 与 [v0.6.14](https://github.com/engcapa/taomni/releases/tag/v0.6.14)。均非草稿或预发行。两次各核对 GitHub API 中 9 个资产的长度、SHA-256 和下载产物。检查初稿只包含 AppImage 和 Deb，遇到 RPM 映射时拒绝。补齐 RPM 及其签名后重新执行，六包全过。未变更版本、配置、信任或下载地址。

- 各版用仓库内置公钥验证三份 updater 签名。核对 latest.json 中默认 Linux x86-64、AppImage、Deb、RPM 的精确 URL 和签名字节。默认与 AppImage 指向相同资产。用仓库锁定的 taomni-plugin-package 分别验证 modules.json.minisig。两份目录摘要均为 `c2454a5a7c42eebf133397d81c0abb8aaeff15a528969c05fc363d267514c91b`，未发现候选名字。
- [冻结清单](../../qa-ui-auto-tests/native/browser-v2/lifecycle/linux_releases.json) 包含 18 项资产和 6 个主程序摘要。每版按包型分别读取 547、25、8 项文件或目录。唯一的 `usr/bin/taomni` 均为 ELF64 x86-64。未发现候选名称、libcef、cef.pak、chrome-sandbox 或 .taomni-plugin 路径。文件名检查不能证明不存在静态链接的代码。
- 在本机先执行 `cargo build --locked --manifest-path scripts/plugin-package/Cargo.toml`，再执行 `python qa-ui-auto-tests/native/browser-v2/lifecycle/linux_releases.py <本地发行物根目录>`。根目录按标签分两个子目录，各放清单内 9 个原始文件。Python 3.12、Node 22、Rust 1.94、bsdtar 3.7.4、unsquashfs 4.6.1 和 dpkg-deb。只读复核成功，4 项单测覆盖包替换、符号或硬链接、目录和载荷冲突、错配或缺失的更新映射。此入口不下载、不启动应用。
- 另用 dpkg-deb 提取已验签的 Debian 载荷，核对 ELF 摘要，在 bwrap 私有 PID、网络、用户和挂载空间挂到只读 /usr，私有 HOME、DBus 与 Xvfb，网卡只有 lo。未挂载工作树或原用户目录。核对应用 exe、映像映射、X11 标题和 _NET_WM_PID，各见 WebKit 网络及两个页面进程。早期观察时窗口列表还未建立，随后窗口为空白或只显示 Loading，均未计入。最后按实际坐标观察屏幕并人工检查完整 Home、Network offline 和版本号，WM 关闭后主进程退出码 0。两次均未输入凭据，私有 profile 随命名空间回收。

| Deb 版本 | 独立空间主 PID | 窗口 | 截图 SHA-256 |
|---|---:|---|---|
| 0.6.13 | 129 | 1280 × 800 | `b7d962a36917736aceff483c08319ee09788fea86dcf1e5986ae8ac85e9e1f3d` |
| 0.6.14 | 141 | 1280 × 800 | `688cd1df8065ec3ace612508b42fb50699f88e99edcafc0ca64e7037a48e2381` |

本地证据在 `qa-ui-auto-report/_local/` 下的 `linux-release-inventory1.log`、`linux-release-13-1.log`、`linux-release-14-4.log` 以及 `bv2-history-linux/v0.6.13/window1/proofs/`、`bv2-history-linux/v0.6.14/window4/proofs/`。这里只验证既有发行物和首次运行。尚未用系统包管理器安装、更新或卸载，未启动 AppImage 或 RPM，不能替代带数据的隔离 QA 升级、同名残留及匹配提交的托管回执。

附记：第二批定向 Vitest 29 个文件的 268 项检查全部通过。另核对了 v0.6.7 的 Linux Mail 0.1.61 兼容包与分离签名的两个固定摘要。此历史输入只适用于 TC-BROWSER-012，未用它代替同源码的 TC-BV2-LINK-MAIL-001 签名产物。

<a id="linux-separate-display"></a>
## 01B、01C 与 01G · Linux 专项对照

- 在 `83adb1898` 回填 `linux-contracts-07.log`。相对 `f3d78fa0e` 的开发契约、目录审计与带两个旧检出的 Linux 选例计划均退出 0。计划包含两个模式共 5 个 Browser、15 个 Native 目标，缺口 0。选例成功不计运行通过。
- 在隔离检出中使用与当前 Core 相同的产品输入，另带仅测试的 CEF 安装入口。Rust 库测试 ELF 的 SHA-256 为 `f21859c7126f262004793811cb67d924b44aa7764e262a78f045f09abf7260af`。先修复检出时漏带的编译期夹具。首次运行 354 通过、1 失败、6 忽略，缺运行期 Office 夹具。按原提交恢复并逐字节比对 DOCX、PPTX 后，同一二进制在临时 HOME 重跑 355 通过、0 失败、6 忽略（`linux-bridge-scope1.log`、`linux-bridge-scope2.log`）。覆盖预览与临时授权、关闭和锁定、代理、历史备份、退出、恢复、插件验签及 Agent 拒绝。忽略项含 5 个 Vault / MFA 模块 host 专项，未据此判通过。
- 其中 1 个原生代理专项和另 1 个三态选择专项已单独复测，2/2 通过（`linux-linuxproxy-2.log`）。[脚本](../../qa-ui-auto-tests/native/browser-v2/lifecycle/linux-proxy.sh)在只含 lo 的私有命名空间验证测试二进制摘要、两个准确名称和忽略标记。临时 Vault、代理与直连服务全部为合成数据。重读应用代理并核验凭据、拒绝不可用代理、凭据不落配置、自定义与直连忽略损坏的应用配置。环境代理固定指向无服务的本地端口。只验证真实模块网络库，完整设置交互仍依赖 TC-BV2-004 等用例。

### WebKitGTK 显示通路

在 Linux x86-64 一次性环境，从仓库根运行以下专项。使用已安装的 GTK 3、WebKitGTK 4.1、Wayland client 和 X11 开发库，另需 gcc、pkg-config、bubblewrap、D-Bus、Xvfb、Weston 14、Xwayland、xdpyinfo、xauth 和 wayland-info。若采用发行版解包的只读 /usr 叠层，设置 `BV2_QA_USR` 和配套 pkg-config 路径。字体过滤配置通过可选 `BV2_QA_FONT_CONFIG` 只读挂入，不修改主机。代理专项使用同源 `cargo test --locked --lib --no-run` 构建的本地测试程序及预先核对的 SHA-256。

```bash
tools=qa-ui-auto-tests/native/browser-v2/lifecycle
bash "$tools/linux-proxy.sh" "$LIB_TEST" "$LIB_TEST_SHA256"
bash "$tools/linux-display/run.sh" x11
bash "$tools/linux-display/run.sh" xwayland
bash "$tools/linux-display/run.sh" wayland
```

- 首次缺少 WebKit 子沙箱依赖的 /sys 挂载点，三组均在 D-Bus 代理初始化失败。只创建空的五个目录后，三组均可运行。第二轮 headless Weston 缺少 seat，改用独立 Xvfb 承载 Weston 的 X11 后端。将字体配置放到 WebKit 子沙箱可读的 /etc/fonts 叠层。未挂入用户目录、工作树、真实桌面套接字或主机 /sys。WebKit 沙箱保持开启，临时上下文关闭自动化与 JS，只载入带 CSP 的内联本地页。
- `_local/linux-displays-4.log` 三组通过。每组先用错误 PID 反证，再校验实际 GTK 类型、连接对端 UID 和 PID、标题与 URI、WebKit 2.52.6 快照的 800 × 500 尺寸、两块 RGB 采样值 `dc923a` 与 `2672b2`、窗口映射及后续绘制。程序 SHA-256 `6c9af4361460f9984da597b605192a94a8e07d7ce7d0d521a5f07c40e3b7505e`。

| 客户端 | 实际对端与独立 PID | 附加约束 | 本地目录（_local/ 下） |
|---|---|---|---|
| X11 | Xvfb 15 | GdkX11Display、IsViewable、尺寸相符 | display-x11-zetOOQeU |
| XWayland | Xwayland 24.1.6，34 | GdkX11Display，父端 Weston 14.0.2，IsViewable、尺寸相符 | display-xwayland-qOK7SVJO |
| 原生 Wayland | Weston 14.0.2，22 | 无 DISPLAY，GdkWaylandDisplay、wl_seat 和 wl_surface.frame 回调 | display-wayland-7fkuvD0a |

这些是独立的 WebKit 与软件合成环境对照。采样来自 WebKit 快照，无法据此判断屏幕最终像素、物理输入、硬件加速、Tauri 产品流程或 CEF 画面。未新增 YAML 身份，不抵扣 V-04。

<a id="linux-dpkg"></a>
## 00A · Debian 13 包管理器安装、升级与移除

在 `00b8d606d` 的产品基线上新增[独立安装检查](../../qa-ui-auto-tests/native/browser-v2/lifecycle/linux_deb.py)，重用[两版发行清单](#linux-signed-history)。两版完整的目录签名、平台 URL、updater 签名及载荷校验均重新执行。随后只把与已审核摘要相同的 Deb 复制到私有目录。拒绝根用户、已有安装、重定向或未匹配的输入。此项是历史兼容性对照，不产生新的发行物。

- 使用无既有 Taomni 的一次性 Linux x86-64 测试机。需要上节的发行物核对工具、dpkg、支持临时叠层的 bubblewrap、D-Bus、GTK、WebKitGTK、nftables、Xvfb、xfwm4、wmctrl、xprop、procps 与 ImageMagick。运行 `python qa-ui-auto-tests/native/browser-v2/lifecycle/linux_deb.py <含两版发行物的目录>`。本机指定 `--trixie-cache`，只从通过 Debian 署名索引验证的本地缓存取 [12 份固定依赖](../../qa-ui-auto-tests/native/browser-v2/lifecycle/linux-deb/trixie.json)，逐个核对长度与摘要。已装齐时省略。可选的字体过滤文件沿用显示专项。检查器不下载依赖。
- 宿主机的包数据库只读。将清单复制到临时 /var，排除运行时锁。在 /usr 上建立私有可写的临时叠层。只有 dpkg 子命名空间映射临时 UID 0，宿主为普通用户，不持有宿主权限。每次桌面运行都以普通用户使用独立进程与显示空间，/usr 只读，HOME 只在这两次启动间保留。只有回环网卡。无工作树、原用户目录或真实桌面。
- 第一轮依次发现复制了受限的宿主锁、归档目录结尾无斜杠导致图标父目录未覆盖、在 UID 0 空间里嵌套普通用户映射被内核拒绝。改用独立锁、按已校验成员逐层建立空的父目录、从非特权父进程分别派生包管理器与桌面。第四次临时运行成功。仓库脚本首轮取得完整窗口，但 v0.6.14 截图还在读取。现要求连续两帧原始 RGB 摘要相同，并验证非空画面、窗口与主进程归属、WebKit 网络与页面子进程、进程映射、真实 WM 关闭及退出码。
- 最终 `_local/linux-dpkg-repo-2.log` 退出 0。两个版本均为 `install ok installed`，`dpkg --verify taomni` 干净，安装主程序 SHA-256 与清单相符。实测 `0.6.14` 覆盖 `0.6.13`，随后 `dpkg --remove taomni` 成功，程序和桌面入口消失。首次退出后在应用数据目录写入的独立哨兵，在升级后、第二次退出和移除后均保持 `68ee7885e5183f8bce405f207d933f7f031b1b9f77120b97c16bf36729b70d7d`。两次宿主安装检查均无 Taomni。
- `_local/linux-deb-kqgssdf8/` 保留两个版本的包文件列表、窗口日志、WebKit PID 和截图。已核对主界面、版本号与离线状态。8 项清单及隔离脚本单测通过。该证据只涉及正式 Deb 的两次启动、一次升级与移除，不能替代 V2 候选的旧数据、无请求、同名残留、AppImage / RPM 执行或托管回执。

| 版本 | 主 PID | 1280 × 800 稳定帧 | PNG SHA-256 |
|---|---:|---|---|
| 0.6.13 | 204 | 第 5、6 帧，2386 色 | `b7d962a36917736aceff483c08319ee09788fea86dcf1e5986ae8ac85e9e1f3d` |
| 0.6.14 | 53 | 第 2、3 帧，2386 色 | `9b4875d2acf79c3c18ab3b3e3f3c6a2e74ea390dfbb57ea98fa2d48e84d4e78e` |

<a id="linux-packaged-history"></a>
## 00A · Debian 13 上的 AppImage 与 RPM 补测

2026-12-29，同一工具新增 `--format AppImage` 和 `--format rpm`，缺省仍为 `deb`。沿用上节准备和隔离要求，RPM 模式额外需要 `rpm`、`bsdtar` 和 `linux-deb/trixie-rpm.json` 中固定的 Debian 依赖。每种格式重新核对两版已发布签名清单，创建各自的临时 HOME。0.6.13 正常关窗后写入无敏感数据的哨兵，切到 0.6.14 前后及结束时复核摘要。每轮仅有 loopback，记录实际运行的 ELF、WebKit 子进程、稳定主窗与 WM 关闭结果。

- AppImage 保持已签名文件原状，以 `APPIMAGE_EXTRACT_AND_RUN=1` 启动。核对启动组、APPDIR、实际主进程及随包 WebKit 路径，两版 Home 和版本标签均已看图复核。未测试 FUSE 挂载、桌面集成或在线自更新。初次运行遇到版本显示管道 SIGPIPE，改为完整消费输出，再重跑两版。
- RPM 在私有数据库以 install、upgrade、erase 顺序执行。先查包名、架构、版本、摘要、脚本和依赖项，严格匹配三个非 rpmlib 依赖，核对 Debian 已安装包和共享库归属。由于 RPM 数据库不含 Debian 记录，按仓库 Debian 兼容路径只在私有安装和升级时用 `--nodeps`，执行后查文件所有权、ELF 摘要和 ldd 缺失项。移除后库为空，无程序和桌面入口。此项不涵盖 RPM 系发行版的原生依赖解析或系统升级。
- 四次关闭都正常，哨兵保留，主进程均属合成目录。RPM 两张图分别与上节对应 Deb PNG 逐字节相同。未检查真实用户数据，未跑最终 Core-only 签名包。包格式检查独立于两条旧数据迁移用例。

| 本机 _local 日志与目录 | 版本 | 命名空间主 PID | PNG SHA-256 |
|---|---|---:|---|
| linux-historical-AppImage-2.log，linux-debian-AppImage-dj0tl7l8 | 0.6.13 | 388 | `ed62c610558920d3984bff417794e934cd3e797724fa67629057572686226824` |
| 同上 | 0.6.14 | 244 | `5482dde195b4c53f98ae4162dc5d010db2dcaf2a55cdbf5bff9e7a54dd0be88c` |
| linux-historical-rpm-1.log，linux-debian-rpm-dg7uqzxf | 0.6.13 | 123 | `b7d962a36917736aceff483c08319ee09788fea86dcf1e5986ae8ac85e9e1f3d` |
| 同上 | 0.6.14 | 50 | `9b4875d2acf79c3c18ab3b3e3f3c6a2e74ea390dfbb57ea98fa2d48e84d4e78e` |

提取共享目录检查后，10 项 Linux 发行物与安装控制单测、三个脚本语法和 `pnpm check:refactor` 均通过。用最终脚本再独立执行 `linux-historical-deb-1.log`、`linux-historical-rpm-2.log`、`linux-historical-AppImage-3.log`，均退出 0，六次正常关窗、三组哨兵保留。两份 Deb 图与前次相同，RPM 与 AppImage 窗口位置有变化，已看图确认四张均为正常 Home。不将跨运行像素相同作为判据。

<a id="linux-lifecycle-authority"></a>
## 01A · 主窗、文档批准与重启前清理

- 接手版已检查文档回执，仍有进程级 IPC 未先核对发起窗。现在 `exit_app`、`restart_app`、`plugin_mfa_migrate_and_restart` 和升级用的捕获清理命令要求真实主窗与受信 origin。MFA 先核准回执，异步准备后再核对主窗。等待捕获操作锁后再次检查发起窗。原生 WebView 恢复对话框使用同一退出协调器。
- 原重启路径在用户确认脏稿前就调用升级清理。现由 Core 受理后执行，排队取得操作锁时重新核对文档集合与原批准。安装前的准备与实际重启前的检查为两个阶段，仍允许用户在其间重新启用捕获。
- `TC-BV2-OFFLINE-RESTART-001` 保留原流程，新增 `assert_offline_lifecycle_authority`。对三个命令只传从未签发的操作 ID 和空的测试参数。主窗应收到 `browser-exit-stale`，分离窗应先收到 `application-control-denied`。任何意外成功、其它拒绝、文档状态改变或原始文件变化均失败。不得将无有效安装包、无实际 MFA 迁移的对照记录为安装成功。
- Linux 隔离工作树的 Node 退役合同与前端重启检查先复现旧行为，修正后分别 5/5、54/54。新增 Python 步骤与退出相关检查通过，YAML 干跑通过，`pnpm build` 通过。保留 `qa-ui-auto-report/_local/linux-01a-{auth,relaunch}-{red,green}.log`。Linux Native、真实更新、签名 MFA 与托管结果独立验收。

<a id="linux-updater-exit"></a>
## 01A · 会结束进程的升级安装

- 依赖锁定的 `tauri-plugin-updater 2.11.0` 中，Windows 安装器路径可在启动安装后直接退出进程。单独保护重启命令不能覆盖该路径。Core 现在由平台决定 `installOnExit`，直接下载及安装能力限于 Linux 和 macOS 主窗。Windows 走主窗校验、上游原签名校验、同 WebView 的不透明资源及文档批准。拒绝时不启动安装器，不向前端传递安装器字节、下载 URL 或认证错误详情。
- 新的 `updater_download_for_exit`、`updater_install_on_exit` 登记在命令合同中。下载完成后复核主窗与原始资源对象，过期时丢弃。安装进入同一文档冻结和捕获清理流程，取消时按下载或已安装阶段恢复界面状态。原 TC-BV2-OFFLINE-RESTART-001 在两窗再尝试未分配的下载句柄，主窗应拒绝资源，分离窗应先拒绝调用者。
- Linux 隔离工作树 `linux-ux-red.log` 记录新增检查的失败和一次原有取消用例超时。隔离 CPU 后 `linux-ux-green.log` 61/61，Node 退役合同 6/6，Python 步骤测试 7/7，YAML 干跑与 `pnpm build` 通过。没有跨平台执行，没有真实安装或升级授权，仍须在 Windows 核验安装前取消、资源过期、捕获清理失败、签名与单次退出。

<a id="linux-workspace-usage"></a>
## 00B · 工作区中的 HTML 源码与全文标记

- 使用同样的 CPU 亲和性和用例，分别在改造前 `36fd55db9` 和 `83adb1898` 的 Linux Browser 重跑 TC-WS-070。两端冷开 HTML 通过，前者第 19 步短文件出现 236.2 ms 帧，后者第 17 步 704 行报告出现 275.7 ms 帧。原始记录保存在 `linux-ws-bench-before1/run-20261229-181752-785777640`、`linux-ws-bench-after1/run-20261229-181814-897716919`。本机不能稳定满足原帧预算，不排除其它耗时来源。
- CPU profile 显示无语言服务器时，`fallbackWordHighlights` 对每个匹配的首尾都重新切分从开头到该位置的全部文本。改为按源顺序前移行首偏移，保留 Unicode 边界、UTF-16 位置和全部匹配。对照 5,200 组位置与输入结果相同，两版各 19/19 Vitest。704 行样本的七次单函数 CPU 中位数 52.995 → 1.303 ms，按换行切分的次数 1,409 → 1，累计输入 33,210,496 → 47,168 个代码单元。详见 `_local/linux-ws-words-{pre,next}.log` 与 `_local/linux-perf-compare.log`。
- 新增 TC-BV2-WORKSPACE-001，显式关联文本和 HTML 到工作区，检查首尾与全部 704 项标记、切到 HTML 源码无旧标记、返回文本完整恢复，且无多余 SDK 探测、预览或在线页面。Linux Browser 1/1，`linux-usage-b1/run-20261229-182554-054051488`，源码摘要前缀 `24dd3b12e41a`，运行器 `70585d89d2a5`，9 项产物复核，三张截图可区分两份源文件及返回后的标记（UI-SRF-01、UI-TAB-01）。Browser 有两条 `git_probe_path` 桩警告。生产构建通过。
- 另跑原 TC-WS-070，修后第 17 步仍有 279.9 ms 的帧，出现在延迟的标记计算前。单函数改善不能归功于冷开时间，新用例不能替代原帧断言。保留失败、原阈值和独立 Native / 托管要求。

<a id="linux-terminal-destination"></a>
## 01E · 终端链接的目标与归属

- Linux QA Release 基线 `linux-base-n2/run-20261229-201119-799967320`。TC-UIC-DLG-terminal-links、TC-BV2-003 和原 TC-BV2-OFFLINE-RESTART-001 均通过，0 跳过。已核对本地回执、YAML 与 66 个产物。原终端案例只覆盖对话框和焦点，未区分已经移除的“内置浏览器”和缺失模块时的实际选项。
- 改前 `_local/linux-term-red1.log` 有 7 项失败。使用相同的翻译及菜单控件 ID，沿用 Core 目标解析。注册、销毁和重新注册均隔开旧终端的点击、悬停与错误。链接决定持有原终端元素与取消信号，无权把已失效的选择交给新终端。增加中文输入法组合键和真实迟到选择取消的回归。定向 Vitest 118/118，`pnpm build`、菜单控件目录与用例干跑通过。
- TC-BV2-LINK-TERMINAL-001 使用真实本地 PTY 输出保留域 URL，在原行用 Shift+F10、Escape 和菜单按钮，要求焦点返回、模块选项提示与显式系统打开两个目标可区分。取消时系统接收器计数须为零，第二次有意选择系统后计数须保持一。保留菜单与原窗口确认画面，按 UI-MNU-01/02/04/08/09/10、UI-DLG-04/06/07 和 UI-I18N-01 检查。仍须区分真实系统按键、输入法与 WebDriver 事件。

<a id="linux-native-baseline"></a>
## 01G · Linux Tauri QA Release 基线

以 `native_build.py --release` 构建独立应用和 RDP 工具，应用标识 `com.taomni.app.qa`。工作树与独立的 `00b8d606d` 基线逐项核对相同的来源、运行器、构建输入与应用摘要。保留基线副本用于修复前对照。以下目录在基线检出下的 `qa-ui-auto-report/`。只对本机回执、YAML、文件长度和摘要做复核。没有启动托管任务。

- 产品 `47e463c2e749236adc08816b8f4613c73687f751b7b1702300a9d37eaa3fea93`，运行器 `70585d89d2a5ced355d3e736b3a3d99fe79f156b227a9bc31ed101cd0774ffbc`。
- 程序 `10d8b11082099c49f79b6e0876e3c475bafc151a310a9e8da3905f2cca3f86e1`。各轮使用临时应用配置、独立 DBus 与无外网的显示环境。系统链接只交给隔离记录器。

| TC-BV2-009 | 本地目录 | 通过 / 失败 / 跳过 | 产物数 |
|---|---|---|---:|
| X11，Xvfb 与 Xfwm | `linux-base-n1/run-20261229-200936-017022694` | 1 / 0 / 0 | 26 |
| XWayland，独立 Weston | `linux-native-xwayland-3/run-20261229-201536-445682560` | 1 / 0 / 0 | 26 |
| 原生 Wayland，仅提供 Wayland 客户端连接 | `linux-native-wayland-3/run-20261229-201653-242255198` | 1 / 0 / 0 | 25 |

三轮均拒绝 48 条退役命令与两个过渡入口。实测旧 hash、query 和正常路径，检查相邻菜单、书签确认和模块管理。X11 的 `core-only-tools.png` 中可见相邻工具，没有旧在线工具。取消后 `core-only-module-management.png` 显示模块管理而未启动在线页面。截图也显示此环境缺 JetBrains Mono 的提示，未作为功能成功条件。显示端为合成桌面，不能推断硬件加速、实体屏 DPI、系统输入法或 CEF 支持。

<a id="linux-link-root"></a>
## 01D–G · 首次加载网页链接、显式交付和备份恢复

- `linux-base-n3/run-20261229-201821-929900706`，3 / 4 / 0，208 份产物。TC-BV2-001、002、005 通过。004 第 9 步搜索 proxy 后第一结果为模块下载，物理点击前无法确认开关命中，实际未点击。006 缺系统凭据服务，应用设置阶段退出。007 第 35 步在外链确认后看到来源失效，交付 0 次。008 第 43 步网页链接偏好无法读取。
- `linux-base-n4/run-20261229-202752-037653830`，1 / 2 / 0，116 份产物。增加独立的临时 HOME、DBus、GNOME Keyring Secret Service，先核对提供者进程并写入、读取、清除一次合成数据。TC-BV2-006 通过，含旧档、离线偏好、恢复和应用自主重启。007、008 在相同步骤失败。结束后停止凭据服务并清理临时目录。
- 同一程序搭配增强的用例，`linux-red-n1/run-20261229-202537-616952723`，0 / 2 / 0，49 份产物。终端第 16 步旧菜单没有新目标 ID，HTML 现场仍有旧内置浏览器文案。重启第 25 步旧主窗未满足新增拒绝合同，尚未到分离窗。运行器 `f44adadf4ca7`。这两条均须在新程序复测。
- 独立诊断 `linux-diag-n1/run-20261229-203104-544186077` 使用改前二进制，加只读观测，不作为验收。TC-BV2-004 精确搜索 application proxy 通过。007 和 LINK-001 分别在第 35、6 步失败。原窗口为可见的 main，打包地址经 URL 解析路径为空，无 query 与 fragment。读取 Core 偏好直接返回 `LINK_STALE`。不记录偏好、票据、用户数据或任意 URL。
- 以 Rust URL 库单独编译当前路由谓词和回归测试，改前在 `shell_route("main", &root)` 失败，改后通过。Linux 仅另外识别完整的 `tauri://localhost` 与精确 main 标签。其他 origin、用户名、端口、额外页面、query、fragment 和错误标签均不能使用这个分支。其余路径保留原规则。TC-BV2-LINK-001 的全部原步骤和两个 requirement 保留，增加首载和两次重载的三条无错误或回退警告断言。干跑通过。为包含此修复已中止旧源码的增量构建，重新执行完整身份检查；运行结果另记。

<a id="linux-proxy-match"></a>
## 01B · Linux Settings 物理点击与匹配项

- 上轮 TC-BV2-004 在点击前拒绝了失去命中的原控件。截图与 DOM 确认 `proxy` 同时匹配多个入口，模块下载设置排在前面，应用开关不在指针下。隔离对照将四次搜索定向到 `application proxy`，要求匹配的 `data-search-id="app-proxy"` 和原有 `aria-checked`，同一 Linux QA Release 65 步通过（68.6 s）。该轮附加只读诊断，只作定位。
- TC-BV2-002、004、APP-PROXY-002 和 APP-PROXY-003 的 16 次应用设置定位采用相同方式。保留 87、65、87 和 73 步及原有验证映射。物理点击仍检查前台窗口、原元素、状态、命中和单次派发。TC-BV2-008 继续用宽搜索核对多个匹配，再切换至明确的模块或应用目标。四条 Native 干跑通过，Browser 和原生正式复测另记。
- 累计到 `d5d3e83f2` 的开发合同通过，目录审计通过。Linux Release 规划时分支已到 `6bdd5f7b1`，选出 6 条 Browser、17 条 Native，缺口和未审查项均为 0。计划不计执行。改前格式差异对照保持一致。
- Linux 01A 隔离工作树使用 `a838e2de2`、`b3a40d878` 对应的主窗和更新改动。Rust 定向测试 388 通过、0 失败、6 忽略（`_local/linux-01a-ux-rust.log`，测试二进制摘要 `7078ab3a1733ec45df5f108a735a275737a7b5c43bb9beed5710bb72c749926d`）。其中包括排队后批准失效、资源句柄重用、进度格式、链接和本地文档合同。此版本早于主窗空路径修复；进程级专项与当前构建的结果分别记录。

<a id="linux-offline-x11"></a>
## 01B、01C、01G · Linux 离线入口与 X11 物理输入

2026-12-29。沿用隔离的 `00b8d606d` QA Release，产物源摘要前缀 `47e463c2e749`，临时 HOME、私有 DBus、独立 Secret Service 和断网 Xvfb。每批仅一个原生 worker。逐项复核 runner 回执、用例摘要、退出码、文件数量、字节数及 SHA-256。以下三批使用运行器 `70585d89d2a5`。没有跳过项。

| 回执 | 通过 / 失败 | 产物 | 范围 |
|---|---:|---:|---|
| `linux-base-n5/run-20261229-203434-899910910` | 7 / 0 | 202 | OFFLINE-001、CLOSE、EXIT、EXPLORER、FILE、LOCK-001 和 002 |
| `linux-base-n6/run-20261229-204830-066939388` | 8 / 1 | 236 | OFFLINE-MAIL-001 和 002、MAIN、NAV、PICK-002、RETURN、TEMP-001 和 002 通过。PASTE 失败 |
| `linux-base-n7/run-20261229-205812-359528272` | 5 / 0 | 125 | OFFLINE-SFTP、027、AGENT-OFF、DRAFT 和 TRANSFER。真实回环 SFTP 只提供固定文件与终端横幅，双查看器按两种关闭顺序核对读取及最后删除 |

TC-BV2-OFFLINE-PASTE-001 第 12 步在普通文本对照上拒绝派发。Xfwm4 声明支持堆叠属性，`xprop` 实际返回 `_NET_CLIENT_LIST_STACKING:  not found.`。独立测试窗复现，`_NET_CLIENT_LIST` 提供窗口，`_NET_ACTIVE_WINDOW` 在活动 ID 后另带零值。带诊断的两次对照仅用于定位。

- 将 X11 激活与键盘焦点核对从过长的 native_steps.py 抽离。仅在明确缺失堆叠属性时，要求当前活动窗口在普通受管列表中唯一匹配，进程的 `/proc/<pid>/exe` 必须为本次 QA 程序。核对键盘焦点后再查管理列表、前台、进程号与路径。无堆叠顺序时不切到其他应用。列表损坏、身份变化或焦点不一致立即拒绝。
- 有堆叠顺序的路径仍逐窗核对真实进程并使用 X Server 焦点。保留原来的原生剪贴板写入、独立读回与单次按键约束，两个编辑器都检查 Unicode 正文和末尾换行。保存之前文件不变，保存和重新打开后核对原始字节。12 项 Linux 输入、激活和焦点单测通过。
- 移除诊断代码后运行器为 `841b26bf5c48`。Xfwm4 的 `linux-x11-paste-1/run-20261229-210654-416398264` 2/2 通过，44 份产物。应用代理 TC-BV2-004 和粘贴分别为 94.5 s、48.7 s。Openbox 3.6.1 的 `linux-openbox-paste-1/run-20261229-211003-857782050` 1/1 通过，33 份产物，55.0 s。两种窗口管理器各记录两次 `X11 OS Ctrl+V`，四次均为 `syntheticClipboardEvent=false`。耗时只记录测试执行时间。
- 整合前端 `linux-integrated-b1/run-20261229-203959-129136263`，产品摘要 `b5d8ff441653`、运行器 `f44adadf4ca7`，8/8 Browser 通过，78 份产物。覆盖 TC-BV2-002、003、004、007、008、009、LINK-001、WORKSPACE-001。累计到 `3329e15df` 的开发合同、目录审计和 Linux Release 计划通过，选出 11 条 Browser、22 条 Native，缺口和未审查项均为 0。
- 此处的 Mail 用例不替代独立签名包。使用早期产品的桌面记录不能签收后续 Core 修复。Linux 本地运行不计托管验收。

<a id="linux-offline-history"></a>
## 00B、01B、01C、01E · Linux 离线历史与相邻回归

以下为 Xfwm4、隔离 Secret Service 和 WebKitGTK 上的本地 QA Release。改链接路由前的二进制来自 `00b8d606d`，产品摘要 `47e463c2e749`、运行器 `841b26bf5c48`。分别核对报告、用例、执行回执和产物摘要。数字依次为通过、失败、跳过。

- `linux-x11-adj-1/run-20261229-212223-595390551`，4 / 0 / 0，130 份产物。TC-EXPLORER-013、TC-FILE-OPEN-005、006、049 通过，覆盖资源管理器、本地资源重开、文件去重及只读附件清理。
- `linux-x11-adj-2/run-20261229-213005-248416895`，3 / 2 / 0，206 份产物。TC-BROWSER-070、071 和 TC-FILE-OPEN-010 通过。TC-BROWSER-008 取消分支通过，确认后第 73 步对话框仍显示链接已失效，需用含 `6bdd5f7b1` 的程序复测。
- TC-FILE-OPEN-009 在第 26 步读取后退按钮时失败。实际指针命中了隔离框架，失败快照中框架已指向 next.html。按钮在框架加载期间禁用。现在每次导航都先用已有观测器等到目标页加载稳定，核对同一文档代次、五条网络对照、零新增请求、CSS 与 PNG 像素及越界拒绝，再读按钮和只读地址。原 155 步逐项比对，仅三段内部顺序改变。没有放宽断言、超时或网络边界。关联观测器 28 项单测与单例 dry-run 通过。
- `linux-x11-adj-3/run-20261229-213543-041852279`，4 / 1 / 0，79 份产物。TC-FILE-OPEN-023 与 038 在专用 X11 桌面通过真实保存对话框，核对导出文件、离线打开、Markdown 图片代理和内嵌内容。TC-UIC-041-core-proxy-editing、TC-WS-002 通过。TC-UIC-DLG-core-quick-link 第 8 步未出现审批，快照同样显示链接已失效，一并留给新构建。
- `python scripts/browser-v2/check_legacy_qa.py --full` 通过。旧索引 70 个 ID 的映射仍完整，当前 154 项需求、3,851 步、1,724 个检查点。
- `linux-x11-adj-4/run-20261229-214027-688497599`，2 / 1 / 0，81 份产物。TC-FILE-OPEN-009 用时 182.7 秒，全部 155 步通过，覆盖 next、back、forward、custom、none、invalid、越界引用、慢请求和重开。TC-MODULES-019 通过。TC-MODULES-006 第 9 步首次空表单提交超时，不能据此断定签名验证结果。独立重跑 `linux-x11-modules-2/run-20261229-214635-797144435`，0 / 1 / 0，16 份产物，第 12 步用尽 60 秒。保留两次超时，安排低负载复核。

## 01B · Linux 应用代理凭据输入

- 改前 QA Release（源码 `47e463c2e749`）实测 `linux-x11-proxy-1/run-20261229-211222-516751982`。两条 Native 用例，35 份产物。TC-BV2-APP-PROXY-003 通过（81.5 s），TC-BV2-APP-PROXY-002 第 41 步失败。独立表单将首个字符立即提交，Core 的脱敏回执只返回 `hasUsername`，下一次输入会丢失前缀并提前改变凭据绑定。
- 沿用整份配置的保存路径和版本检查。UI-INP-02、UI-FRM-04、UI-KEY-04 下，独立输入框只在完成编辑时写一次，编辑取消、IME、迟到回执和旧端点均有定向覆盖。嵌入业务的表单仍按自己的保存时机处理。新增组件的首轮 7 个检查中 5 个失败，修复后 10 个通过。12 份相关测试 103 项通过（`linux-draft-units3.log`）。上一轮 101/102，测试现等待框架交还焦点，保留原断言。
- Linux Browser 运行 `linux-draft-b1/run-20261229-212716-840291463`，源码 `e1bf0e8c1063`，运行器 `841b26bf5c48`。4 通过、0 跳过，34 份产物。TC-BV2-004 53.6 s、TC-BV2-008 104.16 s、TC-BV2-APP-PROXY-001 12.5 s、TC-UIC-041-core-proxy-editing 25.9 s。独立工作树 pnpm build、用例目录审计与 Native 步骤解析通过。新增 002 的 91 步仍需匹配新应用做原生实测。

## 01A · MFA 升级取消与本地报告归属

1. TC-MODULES-036 的包拒绝已进入真实签名错误，但原第 41 步在 Sessions 页寻找 MFA。Linux Browser `run-20261229-221807-209409007` 和 Native `run-20261229-221803-386801250` 均在此失败。保留拒绝、版本和条目断言，补走 Tools 和唯一目标检查，44 步增至 47 步。Browser `run-20261229-222227-304654666` 036、037 通过（32.43、11.86 s），7 份产物。Native `run-20261229-222257-809942600` 036 通过（72.18 s），10 份产物。均为改动前的应用，未跳过。
2. 另用 TC-BV2-RESTART-MFA-001 的 115 步覆盖脏报告。Native `run-20261229-222440-256723098`（`47e463c2e749`，110.21 s，37 份产物）第 61 步失败。取消时密码输入框仍被 fieldset 禁用，`focus-failure.json` 记录 BODY，错误区域还显示原始取消代码。
3. UI-DLG-10、UI-INP-02、UI-DLG-05。重试焦点等提交结束并解除禁用后才交给原窗口尚存的密码输入框，其他控件已接管焦点时不抢回。取消不作为密码错误。真正的密码错误保留可访问提示。先失败 6/15，修复后 15/15。扩展至 11 个文件 115 项通过（`linux-mfa-wide.log`），独立前端生产构建和目录审计通过。保留 Native 焦点原断言，匹配修复的二进制待复测。

<a id="linux-release-2"></a>
## 00A、01D、01E、01F · Linux 新版 Core 和普通身份迁移

从 `2f95ed678` 复核 QA Release（`com.taomni.app.qa`）。源码 `b5d8ff44165341d0a2bd8aa988b73535cfc6a157bd631f487e7b7296348a5b79`，运行器 `841b26bf5c48a64f50e76ce5b180b15204605cabd01838a2233903535da76eff`，程序 `88e00e9e6d6307f64078ae334b1810309453d52ffceb052db3af5bbfc708cc88`。构建目录与独立工作树均通过构建输入和二进制身份核对。以下为 Linux 原生实际运行，私有 X11、仅回环、临时 Secret Service。逐份验证本地运行回执和产物哈希，不作为发布或托管验收。

- `linux-qa2-links/run-20261229-225239-850675256` 六项通过，0 跳过，178 份产物。TC-BROWSER-008（288 步，112.33 s）含系统真实接受和本地授权。TC-BV2-007（153 步，106.90 s）、008（238 步，203.28 s）、LINK-001（56 步，77.17 s）、LINK-MARKDOWN-001（221 步，161.57 s）和 TC-UIC-DLG-core-quick-link（23 步，17.20 s）按各自回执核对。首次偏好、显式打开、取消和重读均保留原检查。截图包括 `web-links-ask.png`、`web-links-system.png`、`markdown-local-owner.png` 和 `general-offline-draft-survives.png`。
- 旧写入者为独立检出 `9cc7e79f69beaa6f6d25f7352ad8d11ef1b6a0b7`（v0.6.13），源码 `cf3fe5f7643ad603963184bf560fffdd7f88fafae062ffa7c03f62c324a4cc5e`，QA 程序 `b3789637b5017ab7b6b60adc6761ca397952eb3073b62df4c6a949e66b027424`。旧版通过 UI 修改本地脚本选择、创建草稿、加载普通页及持久化同源存储，原生退出后再启动候选。
- TC-BV2-UPGRADE-001 配改前应用（`47e463c2e749`）在 `linux-upgrade13-first/run-20261229-224737-141132800` 的第 51 步失败。设置搜索有匹配但读取网页链接失败，保留失败现场和 39 份产物。未增加重试或接受回退值。改用本轮应用后 `linux-qa2-upgrade13/run-20261229-230559-509684388` 全部 82 步通过（101.71 s，33 份产物，0 跳过）。
- 首次启动只暂存，第一次重启提交 revision 1（ask、脚本关闭），手工改用系统后第二次重启保留同一代 revision 2（system、脚本关闭）。旧记录不变，一条历史仍在，站点请求摘要和计数保持原值 2，未重放。覆盖 Settings 实际备份和过滤核验。截图见 `legacy-draft.png`、`legacy-ordinary.png` 和 `bv2-upgrade-recovered.png`。应用配置迁移与真实发行包安装记录分别计证，最终候选未签收。

### 主窗权限和分离窗退出对照

- 同一二进制，`linux-qa2-restart-terminal/run-20261229-231256-461386956` 2 通过、1 失败、0 跳过，76 份产物。TC-BV2-LINK-TERMINAL-001（55 步，34.17 s）、TC-BV2-WORKSPACE-001（43 步，38.12 s）通过。TC-BV2-OFFLINE-RESTART-001 在第 25 步失败。一次只增加本地分类输出的对照（`run-20261229-231631-699760621`）确认测试端在 IPC 前拒绝了有草稿的正确主窗。其地址正好是 `tauri://localhost`。
- 仅在 Linux 主窗补认这个精确地址，保持原有路径、顶层窗口、应用标签、活动脏标签和同一草稿检查。没有修改产品权限或四条 IPC 的预期拒绝。相邻脚本测试共 86 通过，含执行原 JS 预检的地址、窗口和标签反例。Linux 主窗特例不能用于分离窗。
- `linux-qa2-authority-1/run-20261229-231839-028810111` 运行器 `bfb2bf42be5a`，84 步通过（63.62 s，37 份产物）。主窗三项过期审批返回 `browser-exit-stale`，未分配的更新句柄返回 `update-resource-unavailable`。分离窗四项都返回 `application-control-denied`。两份 `lifecycle-authority-*.json` 均确认草稿、归属、源文件不变。两次原生关闭与冷启动均保留最后决定前的草稿，最终明确丢弃，原文件字节不变。截图见 `main-before-committed-discard.png`、`child-before-committed-discard.png`。
- 对 `58a3c298b` 的开发契约和目录审计通过。Linux 本地选择计划为 Browser 19、Native 33，缺口和未审项均为 0。该计划早于本次运行器修正，仅记选择，不记执行。

<a id="linux-bookmark-picker"></a>
## 01E · Linux 实盘导出和无驱动导入

TC-BV2-SESSION-001 的 61 步 Browser 往返全部保留。新增 [TC-BV2-SESSION-002](../../qa-ui-auto-tests/cases/TC-BV2-SESSION-002-linux-bookmark-dialogs.testcase.yaml) 限定 Linux Native。使用原有长度 559 的合成 URL，取消系统 Save 后在同一空路径重试，用操作系统键盘分别保存 JSON 和 CSV。从两份磁盘文件读取名称、类型和完整地址。两次导出合计零交付，原记录双击一次仅有一次系统接收。

- 79 步早期草案分别用 Open File 和 Select File 定位系统导入框，`linux-sess-red-1/run-20261229-223343-099279223` 与 `linux-sess-red-2/run-20261229-224201-037076751` 均在第 36 步失败，各 49 份产物。WebKitGTK 2.52.6 的 [WebPageProxy](https://github.com/WebKit/WebKit/blob/webkitgtk-2.52.6/Source/WebKit/UIProcess/WebPageProxy.cpp#L9826-L9832) 在 WebDriver 下转交选择器，无预排的文件时 [WebAutomationSession](https://github.com/WebKit/WebKit/blob/webkitgtk-2.52.6/Source/WebKit/UIProcess/Automation/WebAutomationSession.cpp#L1300) 取消请求。故单独实测系统导入框，不以脚本给 input 赋值代替。
- Linux QA Release `b5d8ff441653`，实际保存的 49 步在 `linux-qa2-bookmark/run-20261229-230426-646977387`（运行器 `841b26bf5c48`，57.3 s）与 `linux-qa2-bookmark-2/run-20261229-233205-967665143`（运行器 `bfb2bf42be5a`，73.8 s）均通过，各 45 份产物，零跳过。第二次 JSON 的 SHA-256 为 `a03b7f93bf197271e8a9cffaa25915a83922b6dc684dc36bde6b6ba01c337a6c`，CSV 为 `29d5334c36ed9beab3e12cd8439871ac2ba68d45db2d663664a76501c2a38695`。
- [独立导入观察](../../qa-ui-auto-tests/native/browser-v2/bookmarks/)核验单例回执、源码、运行器、二进制、用例及实际三次保存决策，仅接纳两个完整的合成记录。在无外网、私有 X11、独立 DBus 和空用户目录中重新启动同一 QA 程序。用真实鼠标键盘、窗口归属、AT-SPI、只读 SQLite、独立剪贴板和外链接收器核对取消、预览、重试、重名、最近连接归属和每次交付。5 项离线单测拒绝错包、错路径、错身份、数据变化和缺失观察。该专项不产生托管或 Native 运行器回执。
- 初版观察中，桌面未映射时缺少窗口列表，改为等待真实窗口。两次手工路径已输入但未见预览，快速选择一次成功（`linux-bookmarks-13nteobk`，记录 SHA-256 `9c4aae3607feb5115a5e78d01932c8d129bea3d17475befe95984241a324f776`），相同桌面额外停留 8 秒再次未见预览，数据库和接收器为空。保留失败截图。新观察加上首次系统取消，并强制后续每次停留至少 8 秒。一次首次读取 AT-SPI 超时，现丢弃超时快照并在原窗口重读，不重复输入。
- `linux-bookmarks-zpll2t57` 使用第二次的原始导出，弹框停留 8052、8083、8559 ms。17 个检查点、29 张截图、合计 55 份证据和 6 份观察源码重新核对，`driverless.json` SHA-256 `3a01a17c3af63e50acd85cda8376e2f7a075f5cf66c801b086fb549b37d8e014`。系统取消和 JSON 预览取消都未落库，JSON 与 CSV 各导入一次，预览中第二项为同名加 ` (2)`。复制不交付，依次选择系统打开后两行分别变为最近连接，正常退出时接收器恰有两条完整 URL。该次通过仍保留前述间歇丢失问题。独立 WebKitGTK 实测中原始未挂载 input 在延迟选择后仍停在等待状态，待修正后用新 QA 程序复核。

### 导出操作归属及相邻 Linux 对照

- 对 `f91786996` 的已提交开发契约通过。首次目录审计拒绝两个新增无归属选择器（10 → 12）。将会话树的两项导出命令登记为 F6.6 必需交互操作，重建 testid 目录。再次审计通过，必需项 3730、已覆盖 2915、浅层 62、未归属 10，原基线不变。Linux 选择计划 Browser 22、Native 36，无能力缺口或未审项，计划不等于执行。
- 更早的 `47e463c2e749` / `841b26bf5c48` 实测复核：`linux-x11-mobile-1/run-20261229-214830-385143211` 2/2（15 份），TC-BROWSER-033 与 TC-MOBILE-021。另 `linux-x11-adj-5/run-20261229-215053-656947801` 6/6（69 份），TC-005、FILE-OPEN-011/051、MODULES-001/003、NATIVE-CORE-001。均无跳过。
- 同一旧构建 `linux-x11-head-before/run-20261229-215858-490830146` 1 通过、1 失败、0 跳过（70 份），TC-BV2-WORKSPACE-001 通过，TC-BV2-LINK-MARKDOWN-001 在第 19 步失败。保留[修复后重跑](#linux-release-2)及该次原始记录。
- TC-MODULES-006 在调整并行编译 CPU 亲和性后，以相同超时和断言通过（`b5d8ff441653` / `bfb2bf42be5a`，`linux-qa2-offline-signature/run-20261229-232359-137835482`，43.8 s，13 份）。该次成功不消除前面四次超时。

<a id="linux-release-2-compositors"></a>
## 00B、01A、01C、01F、01G · Linux 本地显示和输入

使用 QA Release `b5d8ff441653`、运行器 `bfb2bf42be5a`。每次使用各自的临时桌面、配置目录和会话总线，无外网，未接入宿主桌面。下表均为实际 Linux Native，编号除 TC-WS 外省略 TC-BV2-，零跳过。逐份核对本地 runner receipt、用例及产物摘要，目录在 `qa-ui-auto-report/linux-<批次>/run-<编号>`。不能用相同的用例名合并不同显示协议的结论。

| 批次 | 编号 | 通过 / 选择 | 产物 | 实际观察 |
|---|---|---|---|---|
| qa2-core-xwayland-1 | 20261229-233720-461488530 | 2/2 | 54 | XWayland 的 009、WORKSPACE-001 |
| qa2-core-wayland-1 | 20261229-234006-444210445 | 2/2 | 53 | Weston 原生 Wayland 的 009、WORKSPACE-001 |
| qa2-preview-wayland-1 | 20261229-234253-747875747 | 1/5 | 153 | LINK-001 通过。007 第 12 步、008 第 104 步缺右键输入，OFFLINE-LOCK-002 第 68 步未聚焦。OFFLINE-RESTART-001 第 25 步按原合同拒绝无 X11 的桌面 |
| qa2-preview-xwayland-1 | 20261229-234851-490068429 | 5/5 | 156 | 007、008、LINK-001、OFFLINE-LOCK-002、OFFLINE-RESTART-001。保留一次 X11 文档未聚焦警告，不据此声明每次自动聚焦成功 |
| qa2-gnome-1 | 20261229-235814-088383227 | 3/5 | 147 | 007、009、LINK-001 通过。008 第 114 步缺 wl-copy，OFFLINE-LOCK-002 第 41 步未找到 Vault 密码设置框 |
| qa2-gnome-2 | 20261230-000400-123560041 | 2/3 | 105 | 补入 wl-clipboard 2.2.1-2，008 粘贴、OFFLINE-LOCK-001 通过。OFFLINE-LOCK-002 第 95 步解锁后截图超时，已保留锁定截图 |

GNOME Shell 48.7 的独立 Wayland 会话核对了进程、总线和合成器 socket 归属，应用只接入 GdkWaylandDisplay。需要系统右键时经本次 Mutter RemoteDesktop 输入服务发送，未回退 X11。Weston 的窗口显示证据不能证明这些系统操作。上表没有使用新增的 Wayland 报告关闭能力。

### TC-WS-070 · 暂未达到原性能门槛

- 保留帧间隔 165 ms 与首次内容 1500 ms 上限、原始夹具及全部测量。Browser 运行器 `841b26bf5c48` 的 `linux-ws-low-b1/run-20261229-220727-414856991`（`b5d8ff441653`，11 份）第 15 步 HTML 首次内容 1824.9 ms，失败。另一份前端 `dadd9f17b0ab` 的 `linux-ws-low-b2/run-20261229-232159-431887056`（32 份）11 次测量均通过。冷开 HTML 首次内容 163.5 ms、首次高亮 247.6 ms、最大帧间隔 80.2 ms，所有样本最大 87.3 ms。两次均未跳过，不能归因于选择器实现，也不能替代同一构建的 Native。
- 上表同一 Native 构建和运行器的以下四次均在第 15 步失败，无跳过。X11 的 `linux-qa2-ws-1/run-20261229-232237-422007301` 与 `linux-qa2-ws-2/run-20261229-232322-699963737` 各 35 份，冷开 HTML 首次内容、首次高亮、最大帧间隔依次为 598/793/277 ms 与 616/787/309 ms。Weston 的 `linux-qa2-ws-wayland-1/run-20261229-232644-317253755`（34 份）记录到 pointerdown，10.557 s、524 帧仍无内容。XWayland 的 `linux-qa2-ws-xwayland-1/run-20261229-233103-832920013`（35 份）为 1788/2661/764 ms。
- 独立诊断 `qa2-ws-diag-1` 的双击、编辑器外层、内容容器、首次内容和高亮分别约在 58、261、793、877 和 1104 ms，最大帧间隔 371 ms。诊断增加了观测点，不能作为验收重跑。后续仍须分开复查事件交付、编辑器冷启动及机器负载。

### 01A、01B · Vault、MFA 与应用代理的本地进程验证

- Linux x86-64，Rust 1.94。前一次 `linux-vault-real-1` 真实服务 2/2，MFA 进程 0/3，均收到 `-32004 Plugin permission denied`。测试握手仍写死 0.1.0 并遗漏可选权限。改用同源的 0.1.3 清单，明确断言插件 ID、slug、唯一固定密钥和两项声明权限。实际服务授权仍限 `vault.fixed-key` 的 MFA 专用键，明确断言不提供截图服务。未修改生产授权或启动流程。
- `linux-01a-rs-2` 以 `cargo test --offline --locked --lib --no-run` 重新构建，SHA-256 `c6aeb7125bb48662c3e8b99819886be228e53c8c6bc1fecd130e7b4487a6cbd7`。`linux-01a-ux-rust-2` 的定向检查 390 通过、0 失败、6 个标为 ignored 的进程检查另行执行，未选 2008 项。按路径筛选本地预览、退出与升级、备份、链接、代理解析、插件和 Vault 等，非全量。
- `linux-vault-real-2` 在独立网络、临时配置和只读宿主挂载中按组核对实际测试数和前后摘要。服务 2/2、MFA 3/3，验证固定键保留、缺失拒绝、独占初始化、显式重置损坏项、重启换钥后 HOTP 连续性。服务 SHA-256 `f999cb7ce576e8148823f2c1697819a67b0f47a612f134c154a9ad75d1364c03`，MFA `85cf7a6f1a20fd33b230ce314a1ba1ebe743655d4c24aafb194e0c0ba7f6c3f3`。
- `linux-linuxproxy-3` 使用同一测试二进制及 [Linux 专项](../../qa-ui-auto-tests/native/browser-v2/lifecycle/linux-proxy.sh)，仅回环接收器，2/2。补足上述 6 项中剩余的应用代理认证与失败不直连，并覆盖独立代理与直连。这里只修复测试握手，未改变 UI 操作，保留 TC-BV2-APP-PROXY-002/003、TC-BV2-RESTART-MFA-001、TC-MODULES-036 的 Native 验收要求。

<a id="linux-gnome-report-exit"></a>
### 01A、01C、01F · GNOME Wayland 的报告归属与退出验证

- `b5d8ff441653` 的第一版关闭检查（运行器 `29134cba22eb`，`linux-qa2-gn-restart-1/run-20261230-001406-896052704`，37 份）TC-BV2-OFFLINE-RESTART-001 通过，63.3 s。接着 `linux-qa2-gn-lock-3/run-20261230-001534-807815010`（64 份）两项失败。TC-BV2-OFFLINE-LOCK-002 再次在第 95 步截图超时，WebDriver 已选中分离窗而合成器记录仍以主窗为前台。TC-WS-070 在第 15 步首次内容 5328 ms、首次高亮 5699 ms。
- 保留锁定和解锁后全部断言与截图。仅对两次主动切换报告指定 `activate_wayland`，经私有 Mutter 服务激活目标，复核原窗口和选择器。截图本身不改变焦点，不用该操作证明自动聚焦。未改产品、超时、平台或策略。关闭路径核对桌面、应用、独立配置、WebKit 进程，连续两次比对主窗与分离窗标识、原生标题、主窗尺寸、焦点与关闭控件命中。仅点击主窗关闭一次。无私有服务、模态窗、混合显示、窗口变化或未知归属均不得走该路径。
- 窗口切换先有 6 项断言失败，修正后相关单测 151 通过。前两次组合启动分别被 schema 未登记字段和 YAML 行内逗号拒绝，退出 2，未执行。修正后运行器 `23783695c1e5`，同一 QA 程序，案例不增删步骤，策略和依赖仍为原 ID。以下两例均核对回执、用例及全部产物摘要。
- GNOME Wayland 的 `linux-qa2-gn-confirm-3/run-20261230-002209-004488715` 两项通过、零跳过、65 份。LOCK-002（120 步，59.5 s）两次激活同一分离窗。目检 `locked-report.png` 无路径、标签和内容，`unlocked-reference.png` 只恢复原引用，需主动打开。RESTART-001（84 步，43.3 s）在主窗和分离窗各执行一次脏文档退出，复核四项权限拒绝、最终批准前恢复项仍在、原进程退出、保留配置、新会话和原文件未变。
- X11 的 `linux-qa2-x11-confirm-1/run-20261230-002412-872950012` 两项通过、零跳过、65 份，LOCK-002 56.8 s、RESTART-001 76.5 s。保留一次未获得焦点的警告。两次 X11 窗管关闭后 WebDriver 均记录会话终止未应答，未重放。两次都按原合同另查目标窗已关闭、应用与 WebKit 进程退出、保留同一配置且会话 ID 改变。不能将断连单独视为成功。

<a id="linux-picker-lifetime"></a>
### 01E · WebKitGTK 导入选择框的存活期

- 前版在确认真实文件后偶发没有预览。独立 WebKitGTK 2.52.6、X11、Xfwm4 对照，把实际 `openTextFile` 打包到本地最小页面。页面每 45 ms 分配 2500 条合成数据并刷新一行，保持 GTK 对话框至少 8 秒。选择同一个 559 字符地址的 JSON。旧实现 `ebd8e5307844`（文件 SHA-256 前缀）返回后仍为 `Waiting 1`。新实现 `04fae6337756` 返回 `Opened 1`，再次调用后按取消得到 `Cancelled 2`。记录为 `linux-gtk-picker-red-1` 和 `linux-gtk-picker-green-1`。这是独立程序的对照，不能代替完整 Tauri 应用。
- 文本、带名称文本和二进制导入共用文档持有的隐藏选择控件，选择、取消、页面退出或点击异常都清理，不把切换窗口当成取消。未改变 Linux 的文件类型过滤、导入校验、系统保存或网络路径。单测从 6 失败、1 通过到 7/7，连同导入导出 58/58。`pnpm build` 桌面与移动端及 `pnpm check:refactor` 通过。
- 原 61 步 TC-BV2-SESSION-001 与 TC-BV2-007、TC-BV2-LINK-001 组合于 `linux-picker-browser-1/run-20261229-232015-002246326` 通过（`dadd9f17b0ab` / `841b26bf5c48`）。保留原步骤与所有结果，三次预览后分别要求临时输入节点清零。64 步和相同两例在 `linux-picker-b4-1/run-20261230-002937-061877249` 通过（`58f601cdd740` / `23783695c1e5`），用时分别为 34.3、74.7、35.6 s。各 3/3、零跳过、31 份产物。TC-BV2-SESSION-002 仍单独要求真实保存与无驱动延迟导入。

<a id="linux-release-3"></a>
## 00A、01A、01B、01D · Linux 历史身份升级与退出复验

- QA Release `com.taomni.app.qa`，产品源码摘要 `e5428d56badcffb6469760db31ed7f52fbf06dbaf022d72bd6609247bcf251cc`，二进制 `e39fbd316918eafe200c8e3435a0ce74802b13c0503e01ddef7f6239a69fe9ea`，运行器 `bfb2bf42be5a`。Linux x86-64、WebKitGTK 2.52.6、独立 X11 和 Secret Service，断网且仅合成数据。以下 Native 均逐一核对实际 YAML、回执及全部产物，零跳过。
- TC-BV2-UPGRADE-002 在 `linux-qa3-upgrade-pre/run-20261230-003255-118228248` 通过，122.3 s，37 份。原始版本 `36fd55db92fccb9659924669f1d1d244352ac3d6` 独立构建，二进制 `55d894328a1061d9c5cd3f0f6f93beb2f8074bdcc25fcabbefe2fd5b954e7e92`。普通与临时身份均在真实空存储中加载，临时窗关闭后分区消失，原程序及 WebKit 存储进程退出。
- `upgrade-before.json`、`upgrade-startup.json`、`upgrade-restart.json` 和 `upgrade-restart-2.json` 的 `requests`（6 次旧写入者请求）和 `retained` 完全一致。普通身份数据库与密钥文件标识、历史和目录摘要不变，临时会话缺席。候选仅有主窗和既有隐藏浮层。文档策略从待处理变为修订 1（系统）和 2（询问），两次脚本均关闭，档案代次不变。首启 ZIP 为 8251 字节、3 个成员，旧行和待迁移行均为 0，无可携带的在线设置段。摘要 `6590ebd1fa8a39f7e528bd4c698d3f7737eee527b3df9ba4f7e7d662783a08a5`。本例不替代发行包升级、混合档恢复或最终同 SHA 验收。
- `linux-qa3-mfa-proxy/run-20261230-002657-793771176` 3/4，73 份。TC-BV2-APP-PROXY-002（95.8 s）、TC-BV2-RESTART-MFA-001（118.5 s）及 TC-MODULES-036（59.8 s）通过。确认重启后代理用户名、锁定和解锁，以及 MFA 关闭审阅取消后的焦点、拒绝包后的原草稿和实际文件字节。
- TC-BV2-APP-PROXY-003 首轮第 55 步失败，`linux-qa3-asr-2/run-20261230-003520-744111013`（17 份）单跑 66.8 s 通过，`linux-qa3-asr-3/run-20261230-003653-245166996`（23 份）第 37 步再次失败。两次失败前 Tab 都已聚焦语音下载代理的保存按钮。后续真实事件分别在 (361,759) 和 (361,483) 命中段落。未确认保存，不重放输入，仍需定位。
- 同一 TC-WS-070、相同 CPU 亲和性、相同文件观测脚本的 Native X11 对照。改造前 `56803b91c955` / `4d9f07855809` 的 `linux-qa0-ws-x11-1/run-20261230-003844-865956883` 与 `b5d8ff441653` / `23783695c1e5` 的 `linux-qa2-ws-x11-3/run-20261230-003933-094969642` 各 35 份，第 15 步第 7 帧均超 165 ms。首次内容、首次高亮、该帧间隔分别为 699/914/308 和 652/847/316 ms。二者都有并行构建和 CPU 调度延迟，不能判为等效或达标。

### 01E · 选择控件检查的归属

`f3d78fa0e...7c77848ab` 开发契约识别 34 个产品文件、26 份用例、10 个定向测试文件。目录门槛先因临时文件控件未登记而失败（未归属 10 → 11）。按三次文件选择后清理的观察语义，将同一选择器登记为 F6.6，重新生成目录。复查通过，必需 3731、已覆盖 2916、浅层 62、未归属 10，未改变基线。原 Linux 选择计划为 Browser 22 条、Native 36 条，无能力缺口和未审项。计划不代表执行。

<a id="linux-retained-before-removal"></a>
## 00B、01H · 移除前 Linux 对照

- 仍在隔离的历史检出目录运行，使用原始用例和合成回环服务，没有将旧在线入口放回候选。移除前 `dfcfadd2d117e5ccf9ae7d04d47c8e751fac7581` 的 TC-BV2-DRAFT-002（Browser）在 `linux-draft-pre-1/run-20261230-011335-843845701` 通过，30.4 s。源码 `92a71ac3cf4f`，运行器 `1e0e22d34899`，YAML `8fbd3672498cdc5dfb914c54675e160a4daca52f6db22ad1fb06ec7bade4000a`。两份自定义未提交地址分别经过跨窗移交和交还，仍绑定到各自标签，8 份产物核对通过。只算退役前基线，签名插件尚未承接。
- 主线改造前 `36fd55db9`（转发库抽取之前），Native Release `56803b91c955`，运行器 `4d9f07855809`。X11、WebKitGTK 2.52.6、独立密钥环。TC-BROWSER-006、073、074 的 YAML 在上述两个历史提交间逐字相同。TC-BROWSER-075、076 限 macOS，本轮未执行。
- `linux-qa0-route-1/run-20261230-011339-495572334` 2 通过、1 失败、零跳过，42 份。TC-BROWSER-073、074 分别在 75.4、78.0 s 通过，核对认证代理的接受与拒绝。TC-BROWSER-006 在 108.4 s 第 98 步失败。由应用代理切换至自定义代理后，合成 beta 页未进入 ready，界面报告可重试的 PROXY_FAILED，站点日志没有 beta 请求。
- 在 `linux-qa0-route-2/run-20261230-011923-984489538` 单独重跑 TC-BROWSER-006，187.9 s，22 份。第 98 步仍为 PROXY_FAILED，站点记录再次没有 beta 请求。这一失败可在抽取前复现，不能据此断定根因。
- 当前树的三个共享库单测分别通过 HTTP/1 7、路由 33 和转发 12（`linux-egress-unit1`）。本地进程、出网路径与 CEF 验收分开计。没有改写历史 YAML。

### 01D、01G · 候选上的上一版升级与工作区测量

以下沿用[第三版 Linux QA 构建](#linux-release-3)，同一源码和运行器，全部回执、原始用例及产物摘要复核，均无跳过。

- TC-BV2-UPGRADE-001 在 `linux-qa3-upgrade13/run-20261230-004429-988829145` 通过，124.5 s，33 份。v0.6.13 `9cc7e79f6` 原程序退出，普通身份加载及临时分区释放成功。首启与两次重启都保持旧档和原 2 次回环请求不变。策略按待处理、询问（修订 1）、系统（修订 2）推进，后两次脚本关闭。首启 ZIP 8182 字节、3 成员，不含旧行、待处理行或可携带的在线配置，摘要 `a21bc63c145696d9e83e92b98672ef4a2d54165e7f696ea16b600aedc4f4abad`。
- TC-WS-070 在 `linux-qa3-ws-x11-1/run-20261230-005949-260158917` 失败，22.5 s，35 份。第 15 步冷开 HTML 的首次内容 878 ms、首次高亮 1099 ms，第 6 帧 213 ms，最大间隔 352 ms，仍超过 165 ms。保留原限值，不能由历史对照推断无回归。

<a id="linux-voice-scroll"></a>
## 01B · 语言服务器检测完成后保留语音设置位置

- 旧构建的 TC-BV2-APP-PROXY-003 采用真实 Tab 和点击。仅为定位在独立检出中记录几何与指针目标，三次分别为通过、第 55 步失败、通过（`linux-qa3-asr-trace-{1,2,3}`），随后恢复原运行器。第二次第三轮加载中，4388 ms 时保存按钮上沿 470，4456 ms 按下鼠标时上沿 2059，4617 ms 的 click 仍落在段落。第三次进一步定位到语言服务器列表从 108 增至 1697，增量与前一次偏移一致。带诊断的回执不作验收。
- WebKitGTK 2.52.6 独立空配置、网络命名空间、沙箱开启。两次环境预检分别因未开启沙箱及缺少系统目录中止。修正启动环境，用合成语言服务器检测结果控制到达时机，在原界面 Tab 完成后将鼠标送往先前的按钮中心 (360,406)。初版 `linux-gtk-shift-base-3` 的列表从 108 增至 1886.5，按钮 y=393 → 2171.5，按下、抬起和点击全部未命中。修正后 `linux-gtk-shift-fixed-1` 为 393 → 393.5，三个事件均可信且命中，直连已持久化。浅色、深色分别在 10、18 px 复测，列表增长 1491 或 2695，按钮位置不变。这组使用本地 Browser 构建与合成接口，不能计入 Tauri Native。
- 仅在加载结束且原列表完全位于可见区域上方时，按本次 React 提交前后列表底缘相对滚动容器的位置差补偿。已由引擎处理的位移不重复写入。不滚动正在阅读的列表，不重新聚焦、不重试点击。UI-FRM-03、UI-FRM-04、UI-FRM-06、UI-FOC-03 沿用原控件与焦点顺序，无新增例外。
- 6 项位置回归在实现前 2 项失败。修正后列表、区块定位与设置面板 61 项通过，主工作树复验列表、区块、语音与应用代理 57 项通过（有重合）。`pnpm check:refactor`、桌面及移动端构建通过。TC-BV2-APP-PROXY-003 保留原 73 步和平台、策略、依赖，新增两次 Tab 后、真实点击前的按钮尺寸与视口检查。现为 75 步，同一 ID 更新 feature-list。
- 同一产品输入 `785a5937eb03`，运行器 `23783695c1e5`，Browser `linux-shift-b1/run-20261230-005039-440433451` 4 通过、零跳过、29 份复核。TC-VOICE-003、TC-BV2-APP-PROXY-001、TC-UIC-041-core-proxy-editing、TC-BV2-009 分别用时 16.1、29.5、19.4、31.5 s。核对 TC-VOICE-003 的 `custom-download-proxy.png`，自定义路由和保存控件完整可见。完整 Native 的 75 步另计。

<a id="linux-release-4"></a>
## 01A、01C、01E、01G · 无驱动系统文件交接和延迟导入

Linux x86-64、WebKitGTK 2.52.6、私有 X11、Xfwm4，QA Release。产品输入 `58f601cdd7405ba00325802af2d8fe3fa7a125804d0eda0137245df2e3389478`，二进制 `a779ad2306edcd205737a002d1f7c305347f08106ee16b8a38880a403103f6d3`，运行器 `23783695c1e526f1487605880b18af91fe0d66885e6fd52fe474c806af9bba1a`。所用文件和地址均为合成数据。两个观察器共用[只读载荷、独立网络、临时家目录、私有剪贴板和窗口归属检查](../../qa-ui-auto-tests/native/browser-v2/x11/)。不改变产品或用例入口。共用隔离、导出交接、文件打开契约分别通过 4、5、8 项。

### 01E · 完整应用导入复验

- 运行器从 `bfb2bf42be5a` 变更后，[书签观察器](../../qa-ui-auto-tests/native/browser-v2/bookmarks/)拒绝使用旧导出回执。用同一旧版 `b5d8ff441653` 重跑 TC-BV2-SESSION-002，`linux-qa2-bookmark-3/run-20261230-012904-299624911` 核对 45 份。未修复版选择框停留 8 秒后再次未见预览，保留 `bm-roundtrip-x11b` 失败。
- 含 `7c77848ab` 的上述 QA Release 在 `linux-qa4-bookmark/run-20261230-013150-504712919` 通过 TC-BV2-SESSION-002 的 49 步，65.7 s，45 份产物复核一致。JSON 与 CSV 的 SHA-256 分别为 `e0a5e01f77a8317236d6b39160159b89ce9698814cc849eef3e51ed8da5f98d6`、`29d5334c36ed9beab3e12cd8439871ac2ba68d45db2d663664a76501c2a38695`。
- 两次独立启动，先关闭系统选择框，再选择 JSON 并取消预览。接着选择同一份 JSON 和 CSV 并分别确认。两次取消均零落库，完整地址、重复名称、复制、最近连接归属与两次唯一系统接收均通过。每轮 17 个检查点、29 张截图，共 55 份。第一轮有已消失窗口的 X11 诊断，后续用新快照再次核实所有者。

| 本地目录 | 三次选取停留毫秒 | driverless.json SHA-256 |
| --- | --- | --- |
| `linux-bookmarks-ljom2ulq` | 8099、8163、8028 | `235aaeb67f78f2e7675ff3d839b46c7d9d917b66b4c3263f616e537184d93484` |
| `linux-bookmarks-mx50xm7w` | 8048、8021、8511 | `edbe600a492e0f37740802e15c1ee6355f5536cdd0a631a9217dd0e2404853e1` |

### 01A、01C、01G · 进程参数、单实例和退出

[Linux 文件交接实测](../../qa-ui-auto-tests/native/browser-v2/lifecycle/linux-core/)覆盖默认源码编辑器。先用绝对路径打开 `Cold %20 #.html`，再由第二个进程交付 `Next %20 #.htm` 的文件 URI。取消关窗后确认当前页，依次切回第一页和第二页，最后正常退出。两次文件打开都通过真实应用参数入口。未验证桌面文件管理器的已安装关联，离线渲染、脚本和内容权限另见[预览记录](#linux-offline-x11)。

- 早期无响应退出确认导致超时。补充真实取消与确认。首次五次源码相符但 WebKit 子进程正对照数为零，拒绝记为通过。这台内核的 task children 列表为空，改为逐一核实映像、实际父进程、inode 和读前读后的启动时间。保留取消时意外输入字符、AT-SPI 快照失效、GI 调用不匹配及一次剪贴板不符的失败。
- 现在先检查选中标签、AT-SPI 全文和禁用的保存控件，再写私有剪贴板哨兵，保持左 Ctrl 按下，依次操作 A 和 C。只等待哨兵变化，不重发按键。剪贴板包括文件结尾须逐字节一致，操作后再次核对全文和未修改状态。第一轮 `os-core-qa4-7` 通过，记录 SHA-256 `c8dcf0050c0befd4e68113c53f200a7553ea6d6d455fc86358f5a7f2b7a507e6`。首次可访问性快照可能早于绘制，不能据此宣称画面已显示。
- 外层增加 1440×900 PNG 解码、稳定画面与所有 JSON 复核后，`linux-os-open-8_pea9_6` 通过，`observation.json` SHA-256 `4449a20bcb6a68bcdc3977deb2ecaba971dc11fbfcf080cbbb9191c0dc9323a2`，27 份产物和 6 份观察源码摘要一致。复查 928 个注册项、50 个旧入口、26 个直接依赖和 WebKitGTK 正对照，未见旧命令和 CEF 载荷。五次均为同一进程和窗口，各见 224 个映射名称、两个内容子进程和一个网络子进程。
- 私有回环图片站点接入次数为 1 → 1 → 2，仅两次主动正对照。两个原文件均未改。转交和主进程退出码为 0，检查时无应用或 WebKit 残留。断网下的后台更新查询失败单列，不将站点计数外推为整机零网络活动。以上均为本地证据，最终候选、托管和其余平台仍需验收。

<a id="linux-document-decorations"></a>
## 00B、01C · HTML 源码与普通文本的标记归属

- WebKitGTK 2.52.6 实际打开五行 HTML、704 行 TXT、HTML、TXT。旧实现 `linux-stripe-baseline1` 的第三次打开先删除 704 个旧标记，再显示 6 个，约 1,148 ms 后才清空。`linux-stripe-baseline2` 在 HTML 出现 6 个标记时报错。旧用例只检查第 704 行，无法发现前几行串用。改前的单测也复现空闲回调到达前带有两个上一文档的高亮。
- 文档键与本次打开实例共同标识活动内容，旧回调还要核对文本和版本。打开中、切换、关闭后重新打开都不复用其他实例的高亮、语义标识或内联提示。同一实例的编辑保留 CodeMirror 位置映射。分组之间的状态分别更新。UI-SRF-01、UI-TAB-01、UI-KEY-04 沿用现有文档标签和编辑器，未新增例外。
- 相同文本的两次刷新在旧侧栏上造成 1,412 条 DOM 变更。WebKitGTK 两次改变窗口尺寸（1276×802 → 1200×708 → 1276×802），`linux-stripe-geo-before` 每次重建 704 个按钮。现在按行号和类型保留按钮，同步位置和可访问名称，文档删除或销毁后拒绝旧点击。`linux-stripe-geo-after` 两次各保留 704/704 个按钮，全部名称正确，未观察到节点增删。往返四次标记为 0、704、0、704。
- TC-BV2-WORKSPACE-001 保留原 43 步，增加 HTML 全部用法和行内高亮均为空、报告首尾可访问名称及最后一条提示。首次 Browser `linux-stripe-owner-b1/run-20261230-023243-450872867` 工作区通过，TC-IDE-PARITY-022-01 第 7 步超时。截图中的 same.txt 默认在 Tao Notepad。按同夹具 TC-IDE-PARITY-008-01 使用可见按钮切到 Code Editor，保留原 44 步和撤销，增加跳转后的焦点、运行错误与截图。调整后在旧侧栏上通过（`linux-stripe-parity-b0/run-20261230-023744-999578848`）。两项沿用原模式、策略和夹具。
- 修复版 Linux Browser `linux-stripe-owner-b2/run-20261230-024221-244208634`，产品 `05e045cab908`，运行器 `23783695c1e5`。两项均为 48 步，分别 67.7 和 24.8 s，2 通过、0 失败、0 跳过。12 份产物与回执已核对。复看 `report-usage-before.png`、`local-html-source.png`、`report-usage-after.png` 及 `stripe-clicked.png`，活动文档、报告标记、语法着色和第三行光标均正确。首次单测 32 通过，1 项在公共清理钩子超时。保持原限值复跑，8 个文件 33 项通过。桌面和移动前端构建通过。Native 及同一提交验证待最后统一执行。
- 保留 TC-WS-070 的 165 ms 门槛。改前 QA4 X11 两次对照 `linux-qa4-ws-clean-1/run-20261230-020726-910650868`、`linux-qa4-ws-clean-2/run-20261230-021109-432977093` 各 35 份，第 15 步均失败。首次内容、首次高亮、首个超时帧分别为 946/1269/421 和 945/1315/483 ms。功能和节点复用不能证明性能已达标。

<a id="linux-html-diagnostics"></a>
## 01C · 本地预览令牌与界面状态

- 对照设计 §3.2。旧的同窗标签状态在内存中保留完整 URL 和令牌的拼接值。交还载荷本来就不包含令牌。现在由已校验的同文档 generation 标识会话，预览所有者要求同一代的 URL 与令牌一致、下一代轮换令牌。标签切回保留本代日志，切代先清空。视图缓存按字段写入，旧字段不随对象展开。设备、缩放、编辑分栏、控制台开关和跨窗交还范围不变。
- 预览桥仍在消息封套内核对来源窗口和令牌。网络诊断只显示序号、类型和结果。受信页面对控制台、拒绝消息、写入导航历史之前的相对路径，以及交给外链确认前的原文和解析结果检查当前令牌。正常本地导航仍由完整根路径和授权资源集校验。未开放脚本、网络、额外文件或系统自动打开。
- TC-FILE-OPEN-005 保留全部 61 步及模式、夹具和原字节校验。在首次打开和刷新后的像素与作者脚本断言之后各补一次可见控制台的检查。只取布尔值，不取真实 URL 或令牌。沿用 UI-SRF-01、UI-TAB-03。无新控件或例外。增加合成令牌的普通及编码形式、旧字段丢弃、重挂载、换代、信任确认和资源桥约束的单测。Linux 单测、Browser、Native 与打包待统一执行。

<a id="linux-html-first-source"></a>
## 00B、01C · 取消首次打开源码后保留 HTML 默认预览

- 代码路径复核发现，挂载的工作区首次按 Code 打开 HTML 时，在等待异步文件读取前就写入了文档条目和编辑器归属。若此时取消，读取方不再创建标签，已经写入的 Code 却能抢占下一次默认的本地预览。首次读取还会触发一次没有标签的中间渲染。
- [工作区分派](../../src/components/editor/workspace/documents/workspaceOpenService.ts)把新归属放到[首次发布分组](../../src/components/editor/workspace/controller/fileActions.tsx)的同一轮，保留已有编辑器切换、后台恢复及无视图路径。慢读仍按原 80 ms 显示加载状态，失败仍发布可重试错误。读取期间另一个编辑器、只读来源或脏文档取得归属时，旧请求不得覆盖。已发布的加载标签仍受原有关闭、取消和清理流程约束。
- 新增首读取消后默认预览、相同文件重开、并发只读归属及四种读取结果的回归。TC-BV2-WORKSPACE-001 保留原 48 步，在末尾从树再次打开同一个 HTML，核对恰好一个源码标签、原报告仍在、内容与预览隔离。TC-WS-070 的计时起点、采样、165 ms 和 1500 ms 上限不变。
- 等待集中验证。尚未证明单帧停顿消失。

<a id="linux-legacy-matrix-dec30"></a>
## 00B、01C、01D、01E、01H · 12 月 30 日 Linux 移除前对照

以下各轮均使用临时用户数据和隔离的本机环境，逐轮复核 runner_receipt、用例输入及全部产物摘要，跳过数均为零。路径相对于各自检出的 `qa-ui-auto-report/`。这些回执只说明旧版本行为。原生 WebKitGTK 结果不能证明 CEF 可用。

| 旧版本与层次 | 报告 | 通过 / 失败 | 产物 |
|---|---|---|---|
| dfcfadd2d Browser | `linux-hist-all-b1/run-20261230-040216-539526950` | 38 / 0 | 202 |
| dfcfadd2d Browser | `linux-hist-project-b1/run-20261230-040111-985959146` | 1 / 0 | 4 |
| 36fd55db9 Native | `linux-hist-gtk-n1/run-20261230-040710-451701205` | 2 / 0 | 22 |
| 36fd55db9 Native | `linux-hist-route-n1/run-20261230-041019-993104166` | 0 / 2 | 36 |
| 36fd55db9 Native | `linux-hist-legacy-n1/run-20261230-043215-108755409` | 5 / 1 | 75 |

- Browser 源码与运行器摘要前缀为 `92a71ac3cf4f`、`1e0e22d34899`。首行包含 TC-BROWSER-001、002、007、008、009、011、014、015、019、022、023、024、025、037、038、039、040、042、043、044、045、048、051、053、054、055、056、058、059、061、063、064、065、068、069、070、072、078。第二行为 060，13.90 s。
- Native 源码与运行器摘要前缀为 `56803b91c955`、`4d9f07855809`。TC-BROWSER-032 取消实际文件夹选择后未授权，077 单独核对受保护的 GTK 首次导航。025、048、049、070、071 通过。
- TC-BROWSER-020 在第 21 步未见两次预期的 `/probe?tag=fresh` 直连，站点记录共 0 行。046 在第 45 步的新标签标题仍为 `127.0.0.2`，未见 Page A。此前存在四条流量记录，包含代理和源站对 `/a` 的 200 响应。033 第 12 步目标文档、加载和事件计数均为 0。保留三个失败。分别核对旧路径的可比性及新 Core 入口，不能把旧浏览器的失败当作关闭入口的成功。

<a id="linux-html-read-ownership"></a>
## 00B、01C · HTML 源码慢读的后台归属

- 首次读超过 80 ms 后，编辑器已经发布加载标签。再选择其他标签会废止第一次的焦点请求。原先读取也随之失效，未完成的标签可能一直显示加载中。快速读取和慢读完成时构造的正式缓冲区还可能缺失打开编号。
- 现在从读取开始保留打开编号。只向同一工作区实例、组内视图、文档会话和原加载缓冲区回填，不能借后台完成恢复焦点或显示旧状态。中止、关闭、重建、改换所有者、已有写入或内容被替换时拒绝旧结果。未发布的读取仍须是当前请求。
- 新增 Linux Native TC-BV2-WORKSPACE-002。隔离辅助进程只对测试目录中原始单链接 `Documents/page.html` 持有临时文件租约。需同时记录内核通知和第一笔真实 Tauri 读取待决。打开笔记后确认第二笔已完成才放行第一笔，检查活动标签、笔记内容、HTML 正文、原文件及两个原始应答。多一次读取、无租约或缺回调均失败。异常退出由夹具回收。对应 UI-SRF-01、UI-TAB-01，未新增控件或例外。原 TC-BV2-WORKSPACE-001 及 TC-WS-070 全部断言保留。修复前后专项实测待回填。

<a id="linux-core-read-batch"></a>
## 00B、01A–H · 23e0f3906 的 Linux 本地集中验证

以下先于慢读修复。源码摘要前缀 `b759ff0a71e7`，运行器 `23783695c1e5`。未运行 Windows、macOS 或 GitHub 工作流。

- `pnpm build` 完成桌面和移动前端。Vite 保留包大小与配置警告。重构检查保留 928 条原生命令、274 个导出、29 个字面事件。988 个模块的边界及空 UI 例外基线通过。64 个前端测试文件 674 项通过；工具测试 237 项通过，4 项 Windows 限定跳过。未计入第一次无效的工具测试调用。
- 旧用例、网页链接及混合文档合同检查通过。冻结 70 个旧 ID，在本版本追踪 3,851 步和 1,724 个检查点。40 项合同脚本检查和 31 项 Linux 平台检查通过。HTTP/1、路由和出口转发三个 Rust 库共 52 项通过。
- 22 个改动 Rust 文件逐一检查格式通过。全量 `cargo fmt -- --check` 失败，输出归一化工作目录后与基线逐字节一致，均为 20 个已有 vendor 文件。未改第三方代码。
- `f3d78fa0e..23e0f3906` 的开发合同与目录门槛通过。Linux 选择计划涉及 Browser 24 项、Native 39 项，无能力缺口或未审查项。执行用例与计划分列。
- `linux-current-b1/run-20261230-040310-838089307` 复核 233 份产物和原用例摘要。Browser 共 29 项，28 通过、1 失败、0 跳过。TC-BV2-WORKSPACE-001 和 TC-FILE-OPEN-005、010 通过。TC-BV2-LINK-STATE-001 第 62 步重载窗口时等待欢迎页超时，剩余等待约 1,013 ms。失败截图和 trace 已留存，控制台和此前运行错误记录为空。未延长用例时限。
- 慢读变更后，七个工作区和路由测试文件的 81 项通过，包含 80 ms 前后、后台读取失败、同一路径重新打开和工作区重建。22 项 Native 运行器检查通过，包含真实文件租约及失败后的释放。两者均不能代替匹配构建的桌面用例。

<a id="linux-read-before2"></a>
## 00B、01C · 慢读改动前的真实对照与 Browser 重跑

- 在 `7c77848ab` 的 Linux QA release 上保留原产品和二进制，只带入新用例及其运行器。产品源码摘要前缀为 `58f601cdd740`，二进制 `a779ad2306ed`，运行器 `644b86b562b0`。未将这轮当成该旧提交自身的验收回执。
- TC-BV2-WORKSPACE-002 首轮第 17 步定位不到尚未显示的标签条。失败现场已有当前编辑器键、唯一资源和可见的 `Documents/page.html` 标题。将该步对准这三项，保留两个文件共存后的标签、回调顺序、源文件内容及读取次数断言。未更改业务代码、夹具或超时。
- `linux-read-before2/run-20261230-045448-816398106` 校验了 36 份产物。内核报告冲突时只有一个读请求，笔记先完成，释放租约后两个原始请求均成功。笔记仍可读。用户切回 HTML 后，第 30 步正文未出现。失败现场两份资源均在，HTML 为当前编辑器，加载图标仍在。这是修复前的实际失败。待匹配修复版重复验证。
- `23e0f3906` 的 `linux-current-b2/run-20261230-044854-429631818` 核验 61 份产物。TC-BV2-LINK-STATE-001 未改动重跑通过，另 10 项相邻 Browser 用例通过，共 11 通过、0 失败、0 跳过。前轮超时仍保留。

<a id="linux-exit-retry"></a>
### 01A · 拒绝后重新审批

原生端在检查超时或清理失败时会释放冻结的退出操作。主窗曾将同一操作号传入下一次退出，操作已失效时再次点击会重复失败。现在原生调用拒绝后先释放本轮保留的编辑器与文档决定，用户明确重试才重新取得操作号。新一轮重新列出查看器、可关闭标签和备份设置，提交前再次检查文档状态。原生成功后只进行本轮收尾。窗口销毁后才返回的监听器立即注销，迟到的批准只能释放。

TC-BV2-003 增加两轮编辑后的恢复副本断言。超时、过期、清理失败后新增标签、取消新审批、窗口销毁与重入由主窗单测单独覆盖。用例中的正常取消不能证明原生超时重试已经实测。后续按同一候选复核，保留 01A 的前置与平台要求。

<a id="linux-editor-mount"></a>
### 00B / 01C · 首次编辑器渲染与延迟工作

本地诊断使用与 TC-WS-070 相同的 `page.html`、704 行报告和真实双击。独立 WebKitGTK 记录中，HTML 在第 202 ms 返回，221 ms 已发布，编辑器首次渲染远晚于此。原生构建并行时这一组耗时只用来定位先后关系，不作为预算样本。

旧队列允许先前已到期的语法、命令或工具栏任务先于新编辑器执行。帧选定回调到定时器执行之间，编辑器端口也可能已经失效。现在新面板的首次挂载仍跨两次绘制，多个挂载按顺序分帧执行，再恢复等候的任务。待执行回调重新确认端口，取消挂载不能遗留计时器。

TC-BV2-WORKSPACE-001 原 56 步保留。再打开 HTML 后等待第二行的语法样式，核对原标签、原内容，编辑器和滚动条均不得重新出现报告的引用标记。TC-WS-070 的首次内容、首次高亮和单帧 165 ms 约束均保持原值。正式计时仍需低干扰复测。

<a id="linux-return-selection"></a>
### 01C · 分离预览交还期间的选择

交还请求在主窗等待原生确认时，用户可能切换同一工作区的标签，或从 Explorer 切走又返回。仅比较最终侧栏名称会让迟到的响应切换侧栏，并在下一帧竞争键盘焦点。

主窗现在分别处理资料接收和前台选择。Core 已接纳的文档仍作为待打开引用保留。等待期间改过侧栏、活动标签或输入焦点时，不自动切到预览。切换成功后下一帧再次检查，输入框在此期间取得又释放焦点也不自动聚焦。监听退出时注销观察并撤销尚未运行的帧。Vault、退出审批、实例和代次检查保持原样。

TC-BV2-OFFLINE-RETURN-001 原 247 步及混合文档台账不变。补充单测确定性地在两个异步边界中插入操作，另检查状态刷新和销毁。Native 常规交还覆盖文档归属和单独重开，不能代替这些时序检查。

<a id="linux-legacy-review"></a>
### 00B · Linux 历史运行逐项复核

使用[本地复核工具](legacy-qa-retention.md#linux-改前回执复核)读取两个历史检出的原文件。无跨版本合计通过率，未把同一用例的重跑计作新增覆盖。

| 检出 | 模式 | 适用 / 已观察 ID | 尝试通过 / 失败 / 跳过 | 登记文件 |
|---|---|---:|---:|---:|
| `dfcfadd2d` | Browser | 39 / 39 | 39 / 0 / 0 | 206 |
| `36fd55db9` | Native Release | 50 / 38 | 16 / 22 / 1 | 678 |

- Browser 为前述 `hist-all-b1`、`hist-project-b1`。前一组汇总结束和生成回执相差 1 秒，原始汇总内容与登记摘要一致。报告 `linux-legacy-draft2.json` 的 SHA-256 为 `d16a6fffbe03308b20c6d7c48b4dc772a0f9d0746617abe0da2d359d8146067f`。
- Native 包含 `qa0-route-1`、`qa0-route-2`、`hist-gtk-n1`、`hist-route-n1`、`hist-legacy-n1` 及以下两组。006 第 98 步两次失败，均保留。报告 `linux-legacy-pre3.json` 的 SHA-256 为 `40998d0d733249673b1478791d57d7fa790f03ab64d05675246b3332a71bc2d3`。
- `linux-hist-native-a/run-20261230-045921-820413943` 的 208 份文件已复核。003、005、024、063、069 通过。001、018、023、064 有旧引擎沙箱启动未确认的记录。008 在第 198 步用尽时限，009 在第 11 步等待 Markdown 失败，072 第 6 步未见预期页面标题。066 因环境已有 SDK 沙箱标志而跳过，未改主机安全配置。
- `linux-hist-native-b/run-20261230-052540-688362033` 的 273 份文件已复核。017、037 通过。002 第 106 步超时。004、007、010、011、016、055 没有达到预期页面标题，013、036、052 没有就绪的受控页面。未将所有页面失败都归因于沙箱。
- 此批 Native 未覆盖 012、040～045、047、050、053、058、061。另一个版本上的同 ID 结果不可填入此表。旧端失败不免除候选端的相应约束。

<a id="linux-recovery-checkpoint-72"></a>
### 01C · 工作区与查看器恢复检查（2026-12-30）

- `e9e787c3e` 的 `linux-tabs-proofa.log` 共 7 文件、72 项通过，覆盖标签恢复、布局、延迟重试及独立草稿。
- `7166eb265` 的 `linux-workspace-proofa.log` 另一次选择 7 文件、83 项通过，覆盖平台工作区读写失败、切换配置、窗口交还与锁定。两个选择有交集。源码 SHA-256 `131e0f9dfbe77d830f08d025e7ae3b4831fcd7f80dffbfe395590511ce1ac7df`，执行器 SHA-256 `15379217cc811f0114e2b29651bb414055cd36a082ecbe2425b3f766f52a6695`。
- 初版计划拒绝过长的只读表达式。保留同一个用例、原有顺序、条件和等待，拆分数量与来源断言。TC-BV2-005 共 155 步，TC-BV2-DRAFT-001 共 77 步。验证两份 YAML 符合现有 schema。两者仍需要 Browser 和匹配的 Native 实测。

<a id="linux-recovery-navigation"></a>
### 01C · 恢复旧快照后的可见入口（2026-12-30）

在 `c750bf7af` 的 Linux Browser `linux-fresh-b0/run-20261230-073709-827912696` 首轮复核 35 件产物、四份用例摘要和执行回执。1 通过、3 失败、0 跳过。TC-BV2-SESSION-001 书签导出通过。TC-BV2-WORKSPACE-001 第 9 步定位到可见、可用的加号按钮，滚动后点击超时。保留该失败并按原标准重试。另两处失败来自恢复用例前提。

- TC-BV2-005 已核对损坏原布局、备用布局迁移、“只读”标记、待恢复数量与零自动挂载。第 19 步找不到 report.html。失败 DOM 显示唯一项目根的 `aria-expanded` 为 false，旧布局省略了展开列表。备用布局现在显式保存已展开的 `file-open-root`。用例仍为 155 步，所有检查不变。
- TC-BV2-DRAFT-001 已核对原稿的修改、重载和磁盘摘要。第 40 步直接在首页查找工作区编辑器，截图可见首页。四处恢复检查均改为通过侧栏进入工作区。新用例共 85 步，保留原来的 77 步和全部结果映射。未更改超时或产品的首页策略。

两份修订已通过本地用例加载及逐项断言对照。仍需按修订后的输入分别验证 Browser 和 Native。

<a id="linux-selected-evidence"></a>
### 00B、01C · Linux 候选的实际执行与输入核对（2026-12-30）

[本地复核工具](../../qa-ui-auto-tests/native/browser-v2/lifecycle/linux-core/review_runs.py)以明确指定的 Linux 选择计划、计划摘要和干净检出为基准，核对两种模式的分组、分片、用例文件和 Native QA Release。复用历史回执检查，逐次核对执行身份、步骤、检查点、产物和失败位置。不同结果单列 mixed，不用一个通过覆盖另一次失败。未给出的批次不会自动发现。[运行方式](../../qa-ui-auto-tests/native/browser-v2/lifecycle/linux-core/README.md#compare-linux-core-case-receipts-with-a-selected-plan)列出退出码与范围。20 项相关单测通过，含 7 项新检查。

- `c750bf7af` 开发合同与目录门槛通过。75 个 ID 的 Linux 计划包含 46 个 Browser 和 64 个 Native 执行项，没有能力缺口或未审查项。计划不代表执行。
- 同版 `linux-entry-b73/run-20261230-074940-139300775` 的 TC-FILE-OPEN-008 在 Browser 通过，共 64 步、11 份产物。独立回环网络使用服务清单锁定的 OpenSSH 镜像、临时账户和真实 PTY/SFTP，Vite 使用仓库的 SSH 与 SFTP 代理。未暴露宿主端口，已移除临时服务并停止遗留的独立预览进程。此处不认领 Native 文件系统、AI 生成或本机终端的正向路径。
- `238156721` 的 `linux-fresh-b01/run-20261230-075247-940197739` 复核 32 份产物。TC-BV2-WORKSPACE-001 在原步骤通过，检查 704 行全文标记与重复打开 HTML 后的语法。TC-BV2-005 第 36 步、TC-BV2-DRAFT-001 第 57 步超时。
- 在相同产品源码、执行器和用例上分开编译与 Browser 使用的 CPU。`linux-fresh-b02/run-20261230-080300-225618198` 复核 22 份产物。TC-BV2-DRAFT-001 全部 85 步通过。TC-BV2-005 第 56 步等待项目树可见失败。截图显示上次布局的 next.html 只读卡仍在，最后一个文档已关闭。该页本就应该保留有待恢复项的入口。
- 已在第 55 步后增加 10 步，先核对卡片和零挂载，再通过可见按钮移除引用，检查待恢复列表、原文件和调用方。重开再关闭后也必须直接返回工作区。原 155 步均保留，未改超时、启动行为或权限。新版 165 步尚待本地与托管复验。

<a id="linux-local-dec30-79"></a>
### 00B、01C · Linux 工作区恢复与本地验证 · 2026-12-30

- 复核 `238156721` 的三份完整旧记录，共 65 份产物。Browser 执行 6 次，3 通过、3 失败。TC-BV2-DRAFT-001 有通过和失败，TC-BV2-005 仍失败。中断后无完整回执的运行不算通过。`linux-selected-e74.json` 摘要 `548dc8c448920bfe6a0eccb047c623f702be0a0a4337d7df501356efcc3ab1ce`，选择尚未跑全，复核返回 1。
- 新版 `172af26aa` 的产品输入 `7260250c8c8c`，运行器 `15379217cc81`。开发契约、审计和 81 个 ID 的 Linux 计划通过，含 50 个 Browser 和 68 个 Native 执行项。计划摘要 `3d82cb03233d87042fcde2aadec5b528d961b42297518faaa5cf4a304edf3f58`。
- `linux-fin8-b01/run-20261230-112427-074913794` TC-BV2-005 的 165 步通过，64.7 秒，核对 24 份产物。包括显式移除待恢复 HTML 引用，核查原文件，重新打开再关闭后直接回到工作区。`linux-fin8-b02/run-20261230-112553-650155358` 的草稿和工作区两项分别 52.7 秒和 18.7 秒，核对 13 份产物。`linux-fin8-b03/run-20261230-112736-227059098` 的 12 项均通过，核对 107 份产物。尚未完成全部选择。
- `linux-changed-units-79a` 的 33 个前端文件共 441 项通过，书签等另一次 6 文件、72 项通过，存在重叠。两组本地回执复核单测分别 15 项和 5 项通过。58 个非 vendor 包的格式通过，全量格式检查仍报 20 个未改第三方文件。
- 同版 Rust 单测程序 `ba830c7c0ad1f35349ff463a7cb6351b4fc82d7639bc0185fb47c537f16dec0a`。定向 `linux-rust-final12` 446 通过，7 项默认忽略。独立环境的 `linux-rust-native12` 通过两项真实代理检查，`linux-vault-real-4` 使用已固定摘要的服务端与 MFA 测试入口，另五项全部通过。不是全量 Rust 覆盖。

<a id="linux-picker-contracts"></a>
### 01C / 01G · 恢复、导出与图片路由的 Linux 行为检查 · 2026-12-30

`172af26aa` 本地选定计划 SHA-256 `3d82cb03233d87042fcde2aadec5b528d961b42297518faaa5cf4a304edf3f58`。
`linux-fin8-b01` 至 `linux-fin8-b07` 及 `linux-entry-b79` 的 Browser 运行器报告 50 项通过。原计划复核被拒绝，不能认定整组验收通过。TC-BV2-OFFLINE-PICK-001 原 41 步均执行，但行为契约状态为 pending。保留原收据和汇总失败，不追溯改写状态。

同组 TC-WS-070 在 Browser 的 `run-20261230-120253-480729306` 通过，32 份产物。匹配 QA Release `180fffe1ed13ea435bd1345fe3cf64e32904d08ca62506da8354f88dbcda743c` 的 Native `linux-fin8-n00/run-20261230-120329-108659388` 失败，35 份产物。第 15 步第 5 帧为 244 ms，限值仍为 165 ms。不能用 Browser 结果替代 WebKitGTK。

逐项复核行为和断言后更新四份用例，保留原工作流和测试 ID。选定的 81 份 YAML 均通过 `contracts --gate`，新版本须重跑。

- TC-BV2-OFFLINE-PICK-001/002 的恢复卡必须唯一。首次进入、取消、拒绝非 HTML、键盘关闭后均检查恢复项身份与完整路径，并复核两份 HTML 及被拒绝的文本文件摘要。Browser 走输入框，Native 走 OS 选择器。
- TC-FILE-OPEN-023 原来的文件内容包含检查只能证明标题仍在。使用原 Markdown 夹具的独立 SHA-256 在 HTML 关闭与 Word 导出后核对源文件。新增不透明沙箱属性、网络提示和 Explorer 实际可见行。
- TC-FILE-OPEN-038 的代理入口也会把未携带路由头的请求记为 direct，原检查无法证明直连到达源站。现核对指定 PNG 的源站记录，代理启用时禁止该直连记录。另检查原尺寸、导出文件、凭据与阻止时的占位符。

<a id="linux-workspace-publication"></a>
### 00B / 01G · 工作区重新激活与首页历史 · 2026-12-30

在 `linux-fin8-n00` 复核 TC-WS-070 的 HTML 冷启动。第 5 帧涵盖 124 至 368 ms，首次读到完整原文为 494 ms，首次高亮为 720 ms。最近工作区在第 104 和 166 ms 各写入一次，布局及平台工作区在第 340 和 364 ms 写入。各次写入本身均不超过 1 ms，这组记录不能把停顿归因于磁盘。

代码检查发现另一条更新路径。旧欢迎面板会在后台保存显示快照，实际挂载 Tao 首页的路由仍对每次历史发布重新渲染。现在路由和旧面板共用可见性检查，保留挂载和筛选状态，显示时重新读取最新列表。编辑器继续向上下文消费者发布打开、脏文件和语言诊断。根目录、独立文件及当前文件未变时，保留其对象身份，避免仅凭这些通知回写文件目标和已经清除的历史。

TC-BV2-WORKSPACE-001 保留原 62 步，追加已保存相对路径、真实首页历史中的唯一项目、重新打开后的 HTML 和文本标签、原文及无预览检查。需目检 `workspace-html-home-history.png`（UI-SRF-01、UI-TAB-01）。未修改 TC-WS-070 的逐帧检查或 165 ms 门槛。81 份行为契约门槛通过。首轮前端定向测试 152 通过、3 跳过、1 失败。主布局在加载本地预览时未等到恢复卡片，未改等待条件，单独复测主布局 58 通过、3 跳过。完整前端构建、类型、移动端和重构检查通过。新输入的 Browser 与 Native 实测另记。

<a id="linux-mail-home-87"></a>
### 00B / 01E / 01G · 历史签名 Mail 与首页重开 · 2026-12-30

- Linux x86_64 Native `linux-qa8-mail-compat/run-20261230-130152-174514060`，Core `f2c67d359`，启用签名 Mail 夹具的 Release SHA-256 `d4d825a0099facf1af6857ce13fd45a37b104e1af94e5db00a6c9a5032b0864f`。TC-BROWSER-012 共 34 步通过，用时 90.8 秒，12 份产物。使用 v0.6.7 的 Mail 0.1.61，插件源码 `82e4ea6bcc3a53dda05a6f0dbf62b6973132c7e5`，归档 SHA-256 `6ceb407f1ad8ef329e40ea43b67e33c54fa243ee5c6502fc315b9fc6acb3525e`。已核对旧签名版本加载邮件时不会自动开网页。插件与 Core 不是同一源码，不能抵扣 TC-BV2-LINK-MAIL-001 或新版附件权限审批。
- `e2f819eb9` 的 Browser `linux-check87-home/run-20261230-125439-691415616`，TC-BV2-WORKSPACE-001 共 78 步通过，10 份产物。目检 `workspace-html-home-history.png`，首页项目与路径在同一条历史中可读，未见重复或重叠。已从该行重开工作区，核对本地 HTML 原文与文本标签。单帧耗时仍由 TC-WS-070 独立判断。
- `fbc5bcca5` 复核 81 项行为契约，分别选中 Browser 50 项、Native 68 项。计划 SHA-256 `8658d49260decd64d49f4f7d5d26410051a57f8f7e29dc1c7129551025934eec`。这是执行清单，实测按源码、运行器和二进制分别归档。

<a id="linux-loading-owner-91"></a>
### 00B / 01G · 后台完成首次读取时的共享文档 · 2026-12-30

Linux x86_64 Native `d48607c33`，Release SHA-256 `180fffe1ed13ea435bd1345fe3cf64e32904d08ca62506da8354f88dbcda743c`，`linux-fin9-n01/run-20261230-132735-185464255`。TC-BV2-005、TC-BV2-DRAFT-001、TC-BV2-WORKSPACE-001 分别通过 165、85、62 步。TC-BV2-WORKSPACE-002 第 30 步等待第五行超时。已切回 page.html，加载提示消失，编辑器只有一行空文本。两次文件读取的回调都已成功。保留该失败及本轮 141 份产物。

真实 CodeMirror 与工作区事务对象能复现两个数据问题。切走尚在等待首读的 HTML 时，已保留的空占位符盖过后台返回的首次快照。另一窗格先修改同一文件时，较晚取得的磁盘快照又会覆盖它的编辑。现在加载中视图只读且不获取共享文档，首次就绪时才加入事务。按文档和事务对象共同重置回显序列。缓存仍按工作区隔离，保留其他标签的选区、折叠与撤销历史。

新增三项回归，分别验证切走再返回、空文件与相邻标签、同一文件分屏编辑及撤销。改前先复现两项，再复现分屏覆盖。修正后十个文件共 167 项中有一项原有的补全撤销测试等待语言加载超时，未调整时限，单独重跑该文件及三个新增用例所在文件，8/8 通过。TC-BV2-WORKSPACE-002 扩至 50 步，两次往返后核对 HTML 首尾和正文、笔记两行、无预览、仅两次原始读取及磁盘字节。修复版 Linux Native 待复验。

同一旧版的 `linux-fin9-n02/run-20261230-133131-486665738` 中，12 项预览、设置、代理与 Agent 行为均通过，264 份产物。设置页可见默认字体缺失。原环境解析 JetBrains Mono 时回落到 Noto Sans。独立验证 Debian 签名索引及字体包摘要后，用只读挂载补齐该字体，后续实测区分两种字体环境。

<a id="linux-loading-recheck-91"></a>
## 00B / 01C · 首次读取与分屏复验 · 2026-12-30

Linux x86_64 Native，`441128acb`，Release SHA-256 `4ebf16f00e09b96660de664c69ba2a726a49897cebd242849c5ac972bcf9141d`。补齐 JetBrains Mono 的只读字体环境，隔离网络、桌面和临时资料。复核 `linux-fin11-n01/run-20261230-142259-556443936` 的 63 份产物，TC-BV2-WORKSPACE-001 通过 78 步，TC-BV2-WORKSPACE-002 通过 50 步。后者跨过原失败的第 30 步，慢读返回后能看到第五行。再次切换文件时两个文档各自保留内容，两次原始读取，磁盘字节不变。没有延长超时。此处只覆盖两个 Linux Native 场景。
