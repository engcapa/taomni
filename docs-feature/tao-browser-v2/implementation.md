# Browser V2 实施计划与 qa-ui-auto 任务卡

[回到设计](../tao-browser-v2-design.md) · [Settings v1](settings-v1.drawio.png) · [开发 checkpoint 与验证记录](development-checkpoints.md) · [Linux 本地记录](linux-core-checkpoints.md) · [48 个旧 IPC 与兼容入口](legacy-compatibility-inventory.md) · [70 个旧用例的迁移台账](legacy-qa-retention.md)

**按任务看板的实际状态与 checkpoint 推进；未验收项仍是 UNRUN。** 这是产品开发和验证的交接清单。按依赖而非数字顺序执行。数字前两位对应父任务与 AC，V 编号限于 Browser V2。`R-xx` 是[附录 A](#risk-register) 的风险编号，只有实际验收才能关闭。

## 0. 交接协议（接手前必读）

2027-01-01 首发例外。产品负责人批准 Windows x64 的 Tao Browser 0.1.0 进入发行流程，最低 Core 为 0.6.15。未完成项目按实记录，G-CEF-01 不改为通过。签名、安装复验、沙箱与出口监管继续执行。平台范围、已知风险和回归证据见 [Windows 发行记录](windows-release-candidate.md)。

2026-12-31 顺序调整。用户允许在 `feat/browser-v2` 提前实现正式插件并要求保持默认关闭。03A 以后可先做本地代码和单元验证，实际联网、签名发布、G-CEF-01 判定与 DONE 证据要求不变。详见[控制端开发记录](control-host.md)。

1. **认领。** 在[任务看板](#task-board)选一张状态为 PLANNED、且前置全部 DONE 的卡。一张卡同时只有一个实施者。开工时把状态改为 IN_PROGRESS 并写上分支名，单独提交到集成分支。
2. **分支。** 全部 V2 工作在集成分支 `feat/browser-v2` 上。子任务分支名为 `bv2/<卡号>-<短名>`，PR 目标是集成分支，不直接向 `main` 提 PR。定期把 `main` 合入集成分支。合回 `main` 按设计 §3.0 与 DEC-14 执行。
3. **开工前。** 读 `AGENTS.md`、本卡和它引用的设计章节。核对代码锚点（文档基线 `36fd55db9`，路径可能已移动）。按 qa-ui-auto 做改前基线。`M/`、`API/` 等缩写见「开始前」。
4. **完成定义。** 以下全部满足才标 DONE：
   - 卡内通过条件成立；
   - `pnpm check:refactor`、`pnpm build`、受影响单测，以及在 `src-tauri/` 下执行 `cargo fmt -- --check`；
   - 用例 YAML、`ci/policy.yaml`、`ci/dependencies.yaml`、`feature-list.md` 同步；
   - GitHub 上受影响用例以匹配 SHA 通过并回填；
   - UI 卡附截图和 `ui_standard` 规则 ID。
   代码完成但托管验证未跑时标 IN_REVIEW，列出待跑用例；必要证据缺能力或缺环境时标 BLOCKED。两者都不算 DONE。
5. **状态值。** PLANNED → IN_PROGRESS → IN_REVIEW → DONE；BLOCKED（写原因和解除条件）；SKIPPED（只用于条件卡 03E）。
6. **停下来问用户的情况。** 需要改变 DEC 决定、放宽安全边界、缩减应保留的行为、引入超出本卡范围的新依赖，或批准性能阈值与发版时机。
7. **并行冲突。** 共享文件按下节顺序交接。改动前重查差异，不覆盖他人并行工作。

## 开始前

- 必读 [AGENTS.md](../../AGENTS.md)、[设计 §1～9](../tao-browser-v2-design.md)、[qa-ui-auto](../../.agents/skills/qa-ui-auto/SKILL.md) 和[既有行为保护](../../.agents/skills/qa-ui-auto/references/regression-protection.md)。开始时对照实际 HEAD 和未提交变化。R 为 `src-tauri/src/`，P 为其 plugin 子目录，M 为拟新增 `src-tauri/plugins/tao-browser/`，API 为 `src-tauri/crates/taomni-plugin-api/`，QA 为 `qa-ui-auto-tests/`。M 下路径是职责划分建议。
- 每项由该任务实施者补充或增强 qa-ui-auto 可执行案例，QA 负责人审查**原断言 → 保留/变更原因 → 新增负例或恢复断言 → 可区分的结果 → 实际证据**。增加覆盖按独立风险场景计，不能只统计用例数。未覆盖的关键分支必须补齐，已有等价案例优先在原 ID 增强，不重复建档。没有产品变化的基线任务交付可复用的基线、差异清单和待补用例，后续实际变更同批落 YAML。
- 先做 00A，00B 与 01A、01H、02A 可并行。01G 是 Core-only 独立出口；02E 是正式插件开发入口。02 阶段基于隔离候选构建和真实签名，不向用户投放。03A～C 建通用能力（选定 B2 时先做 03E），03D 和 05A 并行，05B 先通过受控站点与签名 host 验证安全出口，04A/B 在受控环境与 05C 并行，之后做 04C、04D、05D/E。06A 可提前并行。06B 不满足依赖时保持关闭。07A/B 负责实际回滚、发布与最终组合。
- 共享文件按顺序交接。01B 负责 Core 代理事务，05B 只能接入受限服务，05C 负责插件编辑。01F 先移旧组并保住 Core 搜索，03D 再挂载签名设置与锚点，04C 集中核对菜单。01D 只负责旧档，05A 先挡住私有树，05E 再接可移植数据。02A 原型脚本经 03A 核对兼容，07B 才用于发行。每次改动前重查差异，不能覆盖并行工作。

<a id="test-cases"></a>
## 用例设计与共同完成条件

1. 下列 TC-BV2-* 是已查重的**候选 ID**，路径统一为 `qa-ui-auto-tests/cases/` 加卡内文件名。每个业务场景可以按模式和实际边界继续拆分，若并入旧例需将卡片回填为最终精确 ID。先读列出的旧例，按 [TASK-00B](#task-00b) 的清单追踪历史 TC-BROWSER 用例。不得因插件尚未完成而将旧组整批 skip。Phase 0 退役仅旧引擎的专属断言，明确替代任务，保留安全行为和所有仍可执行的相邻回归。
2. 实施时补 YAML 的 id、covers、fixtures、modes、requirements 与步骤断言。按实际行为拆分 F-BROWSER-1 的归属，拟增 F-BV2-1，Core 保留项落到正确的文件打开、设置、外链或模块功能。同步 feature-list、ci/policy.yaml、ci/dependencies.yaml，控件变化重建 testid catalog。对话框变更同步 fixtures/ui-contract-registry.yaml 与生成案例，实际 UI 规则 ID 映射到检查步骤。旧 selector 如 settings-search-input、browser-proxy-mode、browser-proxy-custom、browser-proxy-modal、app-proxy-enabled 只在行为等价时复用。新增控件由所属任务给稳定 ID。
3. 每项在隔离 profile 测试。沿用适用的 reset_db、browser_site、browser_system_proxy，合成 HTML、临时文件、代理和站点先确认可用并清零计数。签名包记录目标、版本和 digest，禁止读生产数据或连接真实第三方。02B/C 补进程、窗口、输入与沙箱探针，02D 补流量与存储观察，02E 补采样和报告。新增 verb 要同步 schema、目录和 runner 自测，缺能力记录 BLOCKED。原型阶段从隔离宿主执行，正式接入后必须从真实用户入口复验。
4. B 表示 hosted browser，验证 renderer、可见状态、键盘和取消。N 表示 hosted native，验证匹配 QA release、真实 IPC、磁盘、网络、OS 输入、进程和签名。B+N 逐层分工，不能用 mock 代证 N。纯原生探针可附专项回执，产品入口仍要有 YAML。三端按设计 §4.2、§9 执行，Windows 是当前开发端。每个异常路径检查原有内容、所属窗口、无未授权副作用和恢复，不只检查错误提示。涉及崩溃时同时断言内容、生命周期和 assert_no_runtime_errors。
5. 每次结束停止本次任务、释放会话、关闭所属进程、恢复代理夹具、清理临时 profile。按设计 §9.1/9.2 执行本地合规检查、GitHub 验证及回填。每卡收尾附改前基线、实际 case ID、增量断言、pass/fail/skip/unrun、平台能力缺口和脱敏路径。必要证据缺失不能签收。

### 夹具和执行方式

| 卡片范围 | 前置与观测 |
|---|---|
| 00、01 | 旧版与候选分别以同一隔离种子启动。准备 .html/.htm、相对 CSS/PNG/SVG、引用远程地址的脚本/样式、可编辑稿、受限附件、代理记录器和不联网的系统打开接收器。正向操作前确认记录器可用，拒绝时断言各自计数未增加 |
| 02、03、07 | 按平台固定原型或候选签名包、旧版包、受信目录与不兼容样本。核对签名、实例、文件树、启动时间和 OS 窗口身份后执行。使用已知受控入口测试，记录异常点前后的指针、进程树、退出码及回执 |
| 04、05 | 两个受控 origin、重定向、慢页、坏证书、代理和直连独立记录器、带强标识的文件及一次性响应，准备两个普通身份和临时身份。先验证网络观测能区分真实路径，避免仅用受隐式代理旁路影响的 loopback 地址判定出口。按需准备双屏、输入法及应用权限 |
| 06 | 缺能力状态和仅获测试授权的会话分开运行。可用版本使用合成网页、两个任务和隔离动作接收器。先核验能力范围和初始动作计数，保存脱敏操作 ID，不记录页面敏感正文 |

每卡先做能区分旧行为和目标的最小断言，再经用户入口完成主流程、对应故障与恢复。原型可由可信隔离 QA 入口触发。UI 变更要同时测失效和焦点恢复。配套 Vitest 覆盖选择器状态、取消和迟到结果，Rust lib 覆盖策略、事务和解码，脚本合同覆盖签名清单与 CI 选择。实际命令、平台和回执见[设计 §9](../tao-browser-v2-design.md#test-cases)。

<a id="task-board"></a>
## 任务看板

共 33 张卡（03E 为条件卡）。父任务与验收对应：TASK-00～07 对应 AC-00～07。前置与状态以本表为准；卡内「前置」须与本表一致。

| 卡 | 标题 | 前置 | 验证 | 风险 | 状态 |
|---|---|---|---|---|---|
| [00A](#task-00a) | 入口、数据与兼容基线 | — | V-00 | R-01、R-02 | BLOCKED（已核对八版签名目录。Windows Core-only 同名残留、v0.6.13 与改造前普通及临时身份升级已验证，Linux 六份发行包已核验，Deb、AppImage 与 RPM 已验证。v0.6.13 普通身份和[改造前普通与临时身份](linux-core-checkpoints.md#linux-release-3)本地迁移通过，最终候选数据回放和托管证据仍缺） |
| [00B](#task-00b) | 保留行为与旧断言台账 | 00A | V-01 | R-18 | IN_PROGRESS（`feat/browser-v2`，逐步映射已核对，已修复 HTML 源码往返时串用的标记并保留全文覆盖，已补[首次读取取消和重开](linux-core-checkpoints.md#linux-html-first-source)与[慢读完成时的标签归属](linux-core-checkpoints.md#linux-html-read-ownership)，[Linux Native 改前失败已复现](linux-core-checkpoints.md#linux-read-before2)，[后台读取和分屏共享文档](linux-core-checkpoints.md#linux-loading-owner-91)已修正，[Linux Native 两项复验通过](linux-core-checkpoints.md#linux-loading-recheck-91)，[首次编辑器排队](linux-core-checkpoints.md#linux-editor-mount)已调整，[改造前 Linux 回执](linux-core-checkpoints.md#linux-legacy-review)已按用例、执行模式和版本复核，已补[候选逐次回执复核与工作区对照](linux-core-checkpoints.md#linux-selected-evidence)，[撤去待恢复引用、草稿和工作区](linux-core-checkpoints.md#linux-local-dec30-79)的 Browser 重跑通过，原单帧上限不变，[移除前的地址草稿](linux-core-checkpoints.md#linux-retained-before-removal)在 Linux Browser 通过，[Linux 多桌面实测](linux-core-checkpoints.md#linux-release-2-compositors)仍有 Native 性能失败，00A 待验收） |
| [01A](#task-01a) | Core 授权、退出和锁定 | 00A | V-03 | R-01 | IN_PROGRESS（`feat/browser-v2`，Core 校验主窗、文档回执与重启前的二次清理。Linux 主窗及分离窗权限拒绝、两次退出与冷启动通过。已复核 MFA 无效包拒绝和真实 Vault 与 MFA 宿主握手，脏文档重启取消修复后 Linux Native 通过，[拒绝后重新审批](linux-core-checkpoints.md#linux-exit-retry)待复核，前置与托管待验收） |
| [01B](#task-01b) | 应用代理与其他消费者解耦 | 01A | V-03、V-14 | R-04 | IN_PROGRESS（`feat/browser-v2`，Core 独立授权应用代理，已移除旧页面复核，Windows 应用与模块代理联测通过。Linux 修正用户名逐字覆盖，Browser 键盘与 Native 重启、锁定通过，[语音设置误点](linux-core-checkpoints.md#linux-voice-scroll)已定位并修复，完整 Native 复测待完成） |
| [01C](#task-01c) | 独立本地预览与授权 | 00B | V-01、V-02 | R-03 | IN_PROGRESS（`feat/browser-v2`，恢复与文件选择、工作区、File 会话、ZIP、SFTP 双窗共享与 Mail 附件源码已实测，Explorer 首次打开、[分离窗交还后的焦点保护](linux-core-checkpoints.md#linux-return-selection)与 Mail 分配置审批已接入，已补[旧标签在存储失败后的重试](core-document-policy.md#linux-pending-retry)、[工作区备用布局恢复](core-document-policy.md#linux-layout-retry)和[失败时不读取原网页](core-document-policy.md#linux-deferred-workspace)，已修正[恢复场景的可见入口](linux-core-checkpoints.md#linux-recovery-navigation)，已收紧[预览诊断与标签中的令牌处理](linux-core-checkpoints.md#linux-html-diagnostics)，签名包真实审批及最终 Core-only 待验证） |
| [01D](#task-01d) | 本地策略与备份兼容 | 01C | V-02、V-10 | R-02、R-03 | IN_PROGRESS（`feat/browser-v2`，旧写入者已停用。Windows 两版真实升级、一次性提交、热备过滤、独立校验和混合恢复通过。Linux v0.6.13 与改造前版本均已验证迁移和两次重启，完整验收待完成） |
| [01E](#task-01e) | 链接、Browser 会话与旧远控入口 | 01A、01C、01D | V-02、V-03、V-16 | R-02、R-15 | IN_PROGRESS（`feat/browser-v2`，书签分派、最近连接及 [Linux JSON/CSV 延迟导入](linux-core-checkpoints.md#linux-release-4)通过，已补[书签写入时的目标复核](core-web-links.md#bookmark-receipts)，移动端和 IM 旧入口已关闭，默认询问、系统目标、书签与终端菜单已接入，签名模块交付和最终 Core-only 待验证） |
| [01F](#task-01f) | Core Settings 与预览 UI | 01B、01C、01D、01E | V-01、V-02、V-13 | R-03 | IN_PROGRESS（`feat/browser-v2`，本地 HTML 与网页链接设置已迁至常规，离线设置及分离窗实测通过，009、010 文件边界及旧在线设置退役后本地复验通过，已补 XWayland 与原生 Wayland 对照，[GNOME 分离窗锁定、解锁与重启](linux-core-checkpoints.md#linux-gnome-report-exit)复验通过，完整验收待完成） |
| [01G](#task-01g) | 删除在线运行链并验证 Core-only | 01A～01F、01H | V-00、V-01、V-02、V-03、V-13 | R-01、R-04 | IN_PROGRESS（`feat/browser-v2`，旧在线链已摘除。Windows 已验证旧档 UI、跨版本升级、离线整组移交与链接。Linux 退役用例 Native 在三种显示环境通过。新构建已复核链接、终端、工作区、冷启动和两版身份升级，最终组合、跨平台及托管待验收） |
| [01H](#task-01h) | 抽取出口转发适配库 | 00A | V-03、V-09 | R-08 | IN_REVIEW（`feat/browser-v2`，Windows 实测通过，Linux 共享库 52 项通过，[抽取前的原生对照](linux-core-checkpoints.md#linux-retained-before-removal)有 1 项失败，前置及托管未验收） |
| [02A](#task-02a) | 原型供应链和签名包 | 00A | V-04 | R-05 | IN_PROGRESS（`feat/browser-v2`，Windows 隔离原型已实装，Linux 两次构建一致，[Rust 压缩包安装及回退](cef-linux-signed-runs.md#linux-deflate-1)通过，临时卷写满与中断、[noexec 和只读文件系统拒绝](cef-linux-observations.md#linux-mounts)、QA 签名包安装、回退及卸载保留通过，[不同入口映像的升级、过期拒绝及回退](cef-linux-observations.md#linux-replacement-1)已实测，[十项完整签名包拒绝、原版本保留及健康包重试](cef-linux-signed-runs.md#linux-faults-1)和[CPU 驱动包复测](cef-linux-signed-runs.md#linux-faults-2)通过。[本轮 Native 复核](cef-linux-signed-runs.md#linux-faults-3)仍缺三次运行库观测。已接入 [Rust 双入口压缩包对照](cef-linux-signed-runs.md#linux-deflate)，00A 前置及正式签名未验收） |
| [02B](#task-02b) | 控制端、主循环与沙箱对照 | 02A | V-04 | R-06 | IN_PROGRESS（`feat/browser-v2`，Windows 网络服务回落仍被拒绝。Linux [只读安装树与进程隔离](cef-linux-observations.md#linux-signed-15)实测，[CPU 驱动的六条启动路径](cef-linux-signed-runs.md#linux-signed-16)均因 GPU 退出中断，26/26 项监督对照通过。[同一清单的常规启动复验](cef-linux-signed-runs.md#linux-signed-17)未取得 GPU 样本，[空白对照修复后](cef-linux-signed-runs.md#linux-display-2)三种 Linux 显示环境均无网络重启，GPU 及网络服务各九次采样均有额外过滤，[Taomni 桌面进程监管对照](cef-linux-signed-runs.md#linux-desktop-owner)正常关闭回收 15 个进程，强制退出前缺少浏览器描述符证据。[额外限制](cef-linux-signed-runs.md#linux-hosted-blank)后的[软件合成复验](cef-linux-signed-runs.md#linux-desktop-both)确认两条入口在正常关闭和强停桌面后都回收完整进程树。通用 zygote 能力与过滤器、常规直启服务 PID 隔离、broker 身份均未满足。[额外监管进程与私有 PID 1](cef-linux-signed-runs.md#linux-private-services)已通过独立惰性对照。[真实签名空白实测](cef-linux-signed-runs.md#linux-private-live)的 24 个服务样本均为私有 PID 1，初版句柄归属未确认。后续八次桌面启动含两次同窗重开，回收确认，网络服务归属缺一项。已补[仅空白页的 GPU 启动顺序对照](cef-linux-signed-runs.md#linux-gpu-order)及失败即终止的逐次校验。[实测三组正常关闭](cef-linux-signed-runs.md#linux-gpu-order-1)，八个有效 GPU 样本均未增加过滤器。[创建时 PID 隔离及父进程丢失](cef-linux-signed-runs.md#linux-clone)已通过独立校准，仍缺 CEF 创建接口。[原生 Wayland 实时画面核对](cef-linux-signed-runs.md#linux-live-seat)已通过独立客户端校准，仍拒绝测试页。[两种桌面入口八次运行](cef-linux-signed-runs.md#linux-desktop-10)的服务与回收证据已补齐，普通映射仍缺。[SDK 两版](cef-linux-signed-runs.md#linux-windowless)增加[桌面复验激活签名](cef-linux-signed-runs.md#linux-sdk-activation)。无窗口 GPU 已改为[提前请求沙箱并核对服务过滤](cef-linux-signed-runs.md#linux-osr-early)，[八次启动与三次重开](cef-linux-signed-runs.md#linux-sdk-9)完成。[离线验签和启动](cef-linux-signed-runs.md#linux-staged-controls)使用构建时固定的控制程序与配置。[G-CEF-01](g-cef-01-review.md) 尚未通过） |
| [02C](#task-02c) | 画面呈现与真实输入 | 02B | V-04 | R-07 | BLOCKED（feat/browser-v2 已实现[离线工作台候选](embedded-surface.md)，02B 未验收，缺签名运行、系统输入和画面证据） |
| [02D](#task-02d) | 隔离、路由与存储验证 | 02B、01H | V-04 | R-08、R-12 | BLOCKED（feat/browser-v2 已添加无痕请求上下文检查，02B、01H 未验收，缺同站存储、代理路由及回收证据） |
| [02E](#task-02e) | G-CEF-01 比较与选型 | 02C、02D | V-04 | R-07、R-09 | PLANNED |
| [03A](#task-03a) | 插件身份、清单与目录兼容 | 02E | V-05、V-15 | R-10 | IN_PROGRESS（feat/browser-v2，候选清单与权限核对） |
| [03B](#task-03b) | 受限服务与消息协议 | 03A | V-05、V-07 | R-11 | IN_PROGRESS（feat/browser-v2，通用 IPC 白名单、交接与修订检查） |
| [03C](#task-03c) | 生命周期与可信 surface | 03B（选 B2 时加 03E） | V-05、V-06 | R-06 | IN_PROGRESS（feat/browser-v2，原生单一窗口归属与关闭状态） |
| [03D](#task-03d) | 可信 renderer 与设置双入口 | 03C、01G | V-05、V-13 | R-19 | IN_PROGRESS（feat/browser-v2，签名设置入口与独立渲染器） |
| [03E](#task-03e) | （条件）Core 原生画面呈现端 | 02E、03B | V-04、V-06 | R-07 | PLANNED |
| [04A](#task-04a) | 导航、工作区与窗口 | 03D、05B | V-06、V-07 | R-07 | IN_PROGRESS（feat/browser-v2，地址预览、标签和 CEF 页面客户端） |
| [04B](#task-04b) | 页面权限与安全拒绝 | 03B、05B | V-07 | R-13 | IN_PROGRESS（feat/browser-v2，原生拒绝分支与授权状态） |
| [04C](#task-04c) | 系统键盘、焦点与可访问性 | 04A、04B、05C | V-06、V-13 | R-07 | IN_PROGRESS（feat/browser-v2，组词事件、焦点和标签快捷键） |
| [04D](#task-04d) | 链接交给插件打开 | 01G、04A、04B、05B | V-06、V-16 | R-11、R-15 | IN_PROGRESS（feat/browser-v2，专用交接、领取、过期，入口仍受限） |
| [05A](#task-05a) | 独立身份与无痕上下文 | 03C | V-08、V-10 | R-12 | IN_PROGRESS（feat/browser-v2，身份规则、无痕预览及 CEF 上下文） |
| [05B](#task-05b) | 服务端出口与默认直连 | 05A、01B、01H | V-09、V-14 | R-08 | IN_PROGRESS（feat/browser-v2，路由解析、转发器及代理偏好读回） |
| [05C](#task-05c) | 代理编辑和真实生效 | 05B、03D | V-09、V-13、V-14 | R-08、R-19 | IN_PROGRESS（feat/browser-v2，独立配置和三态切换） |
| [05D](#task-05d) | 网页下载与跨重启恢复 | 04A、04B、05C | V-09 | R-14 | IN_PROGRESS（feat/browser-v2，部分文件、断点记录、摘要和发布） |
| [05E](#task-05e) | 数据、清除与备份恢复 | 05A、04A、04B、05D | V-08、V-10 | R-12 | IN_PROGRESS（feat/browser-v2，书签、提交记录与恢复映射） |
| [06A](#task-06a) | Agent 缺省关闭 | 03B | V-11 | R-16 | IN_PROGRESS（feat/browser-v2，控制端未注册 Agent） |
| [06B](#task-06b) | Agent 有限会话与审批 | 06A、04B、05E | V-11 | R-16 | IN_PROGRESS（feat/browser-v2，仅原生授权状态，公共契约仍缺失） |
| [07A](#task-07a) | 安全升级与回退 | 03A、05E | V-05、V-10、V-15 | R-10、R-17 | IN_PROGRESS（feat/browser-v2，安装及回退的候选能力限制） |
| [07B](#task-07b) | 发布矩阵、预算和最终验收 | 01G、02E、04C、04D、05D、05E、06A、07A | V-12、V-15 | R-09、R-17、R-18 | IN_PROGRESS（feat/browser-v2，限制发布签名，未批准指标） |

**2026-12-28 书签 checkpoint**　Windows 本地同源回执核验通过 B 7/7、N 11/11。Vitest 884 通过、3 既有跳过，Core Rust 216 通过、共享库 52 通过。工具测试仍有 7 项基线失败。[本地记录](development-checkpoints.md#final-matching-windows-receipts-for-the-bookmark-checkpoint)仅覆盖过渡版本，尚未托管验收。

**2026-12-28 退出审批 checkpoint**　`95c17f1a3`、`9dea9b529` 的 Windows 本地同源回执核验通过 B 58/58、N 15/15，覆盖目前定义的 8 个 TC-BV2 ID 的全部适用模式及支持 B 的 39 个旧 TC-BROWSER ID。Vitest 905 通过、3 既有跳过；Rust 扩大范围 757/757。工具测试仍有 7 项基线失败，工作区格式差异均在 vendor。详见[回执与限制](development-checkpoints.md#exit-approval-and-regression-evidence)。尚未完成旧引擎切换、签名 CEF 原型及托管验收。

## 00 · 基线与回归保护

<a id="task-00a"></a>
### TASK-00A　入口、数据与兼容基线

- **Core / QA**　前置 无　｜　AC-00 → V-00　｜　风险 R-01、R-02
- **实施与交付**　R/browser/commands.rs、R/commands/mod.rs、scripts/refactor-contracts.mjs。逐个记录 48 条命令的 owner、调用者、权限、存储、替代与拒绝结果，核对候选 slug、历史签名目录及同名残留。另盘点：`session_type=Browser` 的全部调用点（设计 §3.4 表）、链接偏好 `link_target` 的读写方、身份规则（模块/精确主机/子域名）、`platform/proxy` 转发器及两个 browser crate 的引用方。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-005、TC-MODULES-045。拟补 `TC-BV2-001`（N，`TC-BV2-001-legacy-inventory.testcase.yaml`）。
- **新增步骤与通过条件**　旧版 QA profile 建普通/临时记录与本地稿件，退出后留存脱敏清单。升级候选重开，旧网站请求为零、未自动安装，旧文件未删。同名目录不得自动认领。
- **当前 checkpoint**　48 个 IPC 及主要相邻入口的静态盘点已提交。2026-12-28 已核对 v0.6.7～v0.6.14 正式发行记录和八份签名目录，未发现同名插件，v0.6.14 Windows x64 安装包通过 updater 验签，见[兼容基线 §4](legacy-compatibility-inventory.md)。`41cfc7741` 新增 TC-BV2-001 同名非可信残留，Windows Native 与旧版 TC-BROWSER-005 共 2/2 通过。首次发现和重启均禁用占位项并保留原文件。后续 TC-BV2-UPGRADE-001 使用已单独构建的 v0.6.13 QA Release 写入隔离数据，候选首次启动与重启均保留原稿、历史和密钥，无新请求或自动安装。修复后台草稿在记事本工作区重复恢复的问题。Windows Browser 11/11、Native 16/16 及 440 项 Vitest 通过，见[升级回执](development-checkpoints.md#cp-00a--two-windows-qa-releases-2026-12-28)。旧版无临时身份，临时 HTML 授权与释放不能替代隐私窗口实测。最终 Core-only 和托管验证仍待完成，保留 BLOCKED。
- **隐私窗口实测**　新增 TC-BV2-UPGRADE-002，从设计基线 `36fd55db9` 独立构建 QA Release。普通与隐私 WebView 均有原生绑定证据，旧版实际确认关闭并完成待处理的清理。候选两次启动均未重放页面或图标，原普通身份、历史、密钥和草稿保持不变，只有主窗可见。两项跨版本用例与 4 项相邻回归通过，见[原始记录与范围](development-checkpoints.md#cp-00a--pre-refactor-private-window-2026-12-28)。
- **工作区与进程复核**　`1ffcb32c7` 修复后台工作区未命名草稿被误转为磁盘文档并抢占记事本的问题。TC-BV2-DRAFT-001 验证相邻旧 HTML 预览保持待重新打开状态，草稿在原工作区修改和二次恢复。两条 Windows 升级用例新增实际进程身份、WebView2 根、映像和进程树检查。最终 Browser 5/5、Native 7/7 通过，[记录](development-checkpoints.md#cp-00a--workspace-draft-and-core-process-ownership-2026-12-28)含失败和复验。安装包及最终 Core-only 独立验收仍开放。

- **Linux 旧写入者**　TC-BV2-UPGRADE-001/002 复用两版原始检出与各自的 QA Release 校验，限定 X11、独立 PID 空间与回环网络。已验证真实夹具的同源存储正反例和沙箱空白页。[v0.6.13 到新 Core 的普通身份迁移](linux-core-checkpoints.md#linux-release-2)通过，[改造前普通和临时身份](linux-core-checkpoints.md#linux-release-3)复核通过，最终候选待验证。见[环境和记录](linux-core-checkpoints.md#linux-upgrades)。

- **Linux 公开发行物**　[两版历史清单与冷启动](linux-core-checkpoints.md#linux-signed-history)。逐一核对已发布 Linux x86-64 包、目录签名、更新通道和 ELF。旧版 Deb 均在无外网临时环境显示 Home 并正常退出。后续在临时系统[用 dpkg 安装、升级和移除](linux-core-checkpoints.md#linux-dpkg)，两次显示稳定主窗并正常退出。同机[两版 AppImage 与 RPM](linux-core-checkpoints.md#linux-packaged-history)已补验，限解包运行及 Debian 兼容模式。最终 Core-only 数据升级与托管仍缺，00A 维持 BLOCKED。

<a id="task-00b"></a>
### TASK-00B　保留行为与旧断言台账

- **QA / 产品**　前置 00A　｜　AC-00 → V-01　｜　风险 R-18
- **实施与交付**　QA/cases、ci/policy.yaml、ci/dependencies.yaml、feature-list.md 与 security_matrix.py。对照 QA/cases 下 70 个 TC-BROWSER 用例逐步核查原断言，列保留、替代、产品确认退役和缺口。旧索引冻结。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-008、TC-FILE-OPEN-005、TC-WS-070。拟补 `TC-BV2-002`（B+N，`TC-BV2-002-retained-flow.testcase.yaml`）。
- **新增步骤与通过条件**　改前执行可比较路径并保存失败。Explorer 打开 HTML、源码编辑、切换文档、取消批量关闭再打开，核对内容、草稿、活动 owner 和磁盘未误写。候选沿相同夹具复测。
- **前置准备**　70 个旧 ID 的保留/替代/专属断言索引已列出，已逐步核对当前 3,584 步与冻结 3,567 步，原 1,550 个检查点全部保留（含一项加强），见[逐步静态核对](legacy-qa-retention.md)。TC-BV2-002 已注册、Windows B 和匹配 QA Release 的 N 实测通过；待 00A 完成后正式逐步迁移审查。

- **跨窗草稿与选中标签**　TC-BROWSER-004 第 90、223 步在 Windows Native 复现。组快照先于标签增量发布，移交等 Core 确认选中标签，主窗为空时的延迟回收与返回移交共用同一把锁。新增 TC-BV2-DRAFT-002，覆盖两个标签、三次分离与合回。两项 Native 连续两轮通过。另有两项编辑器粘贴间歇失败，已由 `478cdfd72` 修复并在 Windows Native 连续三轮复核，原始记录和复验见[回执](development-checkpoints.md#cp-00b--address-drafts-and-confirmed-tab-selection-2026-12-29)。

- **Linux 相邻对照**　Browser 11 条中 10 条通过。TC-WS-070 冷启动第 15 步超过 165 毫秒，同一 YAML 在重构前 36fd55db9 也失败。未改性能要求。见[本地回执](linux-core-checkpoints.md#linux-adjacent)。

- **Linux 工作区文本与 HTML**　[移除前 Linux 历史组](linux-core-checkpoints.md#linux-legacy-matrix-dec30)的 39 项 Browser 通过，10 项 Native 有 3 项失败。[旧版对照与新断言](linux-core-checkpoints.md#linux-workspace-usage)补充 TC-BV2-WORKSPACE-001，Browser 通过。修正全文高亮的重复扫描和[切换 HTML 后短暂串用旧高亮](linux-core-checkpoints.md#linux-document-decorations)。[收窄后台首页和工作区编辑器的历史更新](linux-core-checkpoints.md#linux-workspace-publication)，补查从首页重新打开 HTML 和文本标签。保留 TC-WS-070 的原始帧预算与失败结果。该性能门槛仍开放。

## 01 · Core 解耦和旧链退役

<a id="task-01a"></a>
### TASK-01A　Core 授权、退出和锁定

- **Core**　前置 00A　｜　AC-01 → V-03　｜　风险 R-01
- **实施与交付**　R/browser/commands/origin.rs、runtime/shutdown.rs、vault/commands.rs、update.rs、commands/plugin.rs、useApplicationExit.ts。迁主窗校验和两阶段退出。MFA 与升级仅依赖 Core。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-008、TC-MODULES-042。拟补 `TC-BV2-003`（B+N，`TC-BV2-003-core-exit.testcase.yaml`）。
- **新增步骤与通过条件**　带脏稿分别取消退出、更新、MFA 重启。另一窗口变更后旧批准失效，锁定立即中止敏感操作。拒绝时无落盘，重新保存后只重启一次，插件窗写全局设置失败。
- **checkpoint**　Core `windowing/origin.rs` 持有真实主窗和 origin 校验；前端 `openFile/documentExitApproval.ts`、`documentExit.ts` 与原生 `runtime/document_lifecycle.rs` 抽取可回滚、显式 receipt、最终提交的退出边界，退出、更新、MFA 与 Vault 走该边界；旧 Browser 仍作为单一过渡参与者。新增 TC-BV2-003，Windows B 与匹配源码的 QA Release N 分别实测 4 项回归全通过，前端 57 项、Rust 新增 2 项及 ExitGate 4 项单测通过。真实 updater/MFA、跨窗批准失效、锁定与主窗拒绝证据仍待补齐；见 [checkpoint](development-checkpoints.md)，IN_PROGRESS，非 DONE。

- **退出回执**　`95c17f1a3` 和 `9dea9b529` 处理旧 IPC 在原生完成通知后才返回的情况。提交、取消均须匹配原操作，避免旧回调丢弃新草稿、取消新提示或解除编辑器锁定。回归先复现两种错误，32 项相关单测均通过。TC-BV2-003 扩至 86 步，Windows Browser、Native 均通过，覆盖再次编辑和第四次退出时取消。原生通知竞态由单测控制时序，实际更新和 MFA 重启仍待验收，见[回执](development-checkpoints.md#exit-approval-and-regression-evidence)。

- **独立文档参与退出**　Core 逐窗核对预览实例和文档代次，退出前重新检查并冻结，确认清理成功后才发出丢弃请求。新增 TC-BV2-OFFLINE-MAIN-001、TC-BV2-OFFLINE-EXIT-001，原始失败和重跑均见[开发记录](development-checkpoints.md#cp-01a--application-exit-for-offline-windows-2026-12-28)。Windows B 3/3、N 6/6，保留取消退出后的原文件与新旧两次编辑。当时真实退出、更新和 MFA 重启仍待验证。

- **退出与恢复副本**　主窗暂选丢弃后，用户仍可取消应用退出，但恢复副本已被删除。Windows B 与 N 均复现，分离窗对照通过。现按文档分别持有临时编辑锁，仅在退出提交后丢弃。新增 TC-BV2-OFFLINE-RESTART-001，原有两个退出用例同时加强。Windows B 3/3、N 8/8 通过，覆盖两次正常进程退出及同一隔离配置的三次启动，见[回执](development-checkpoints.md#cp-01a--recovery-until-committed-exit-2026-12-28)。更新及 MFA 重启仍待实测。

- **Vault 跨窗锁定**　已在旧版 Windows Native 复现分离窗锁定后仍显示源码、路径和关闭决定。Core 先隐藏原窗口并撤销授权，再按窗口代次核对遮挡。解锁仅返回普通文档引用，退出复核须重新授权。Windows Browser 8/8、Rust 200 项、Vitest 685 项通过，[修复记录](development-checkpoints.md#cp-01a-and-cp-01c--cover-offline-viewers-on-vault-lock-2026-12-28)。合并 main 后重建隔离 QA Release，Windows Browser 8/8、Native 15/15 全通过，含锁定时关闭、解锁后重开及两次正常退出，见[复验回执](development-checkpoints.md#cp-01a-and-cp-01c--windows-vault-verification-after-the-main-merge-2026-12-29)。

- **主窗回收**　已将空组的延迟释放改为由 Core 在同一临界区复核主窗、授权代次、分组、待移交及锁定状态。授权已经释放时，返回移交须等待新主窗测量。已提交的移交只能由原接收者一次性领取，焦点恢复时仅补查移交编号。旧 Browser 适配点随 01G 退役。

- **Linux 主窗与退出复核**　[退出命令与清理顺序](linux-core-checkpoints.md#linux-lifecycle-authority)已补上。TC-BV2-OFFLINE-RESTART-001 在主窗和分离窗分别核对退出、重启、MFA 迁移的真实拒绝结果。保留脏稿、原件、取消及重新打开断言。未使用真实凭据或安装包，本轮原生回执另记。

- **安装时自动退出**　[升级与批准](linux-core-checkpoints.md#linux-updater-exit)将会结束进程的安装动作交给 Core 已批准的退出事务。安装与重启分开的平台保留原使用方式。Linux 已核对合同，未执行 Windows 安装。

- **Linux 模块重启与脏文档**　[TC-BV2-RESTART-MFA-001](../../qa-ui-auto-tests/cases/TC-BV2-RESTART-MFA-001-preserve-offline-draft.testcase.yaml)（N，Windows、Linux）在真实 MFA 签名错误前后重复申请重启。第一次取消、临时同意丢弃后验签失败、再次请求须分别确认。原文档、未存改动、文件字节和 HOTP 条目必须保持。改前 Linux 第 61 步焦点断言失败，修复后待实测。原 TC-MODULES-036 补选 Tools 后核对同一个历史条目，Linux 两种模式通过。

<a id="task-01b"></a>
### TASK-01B　应用代理与其他消费者解耦

- **Core 网络**　前置 01A　｜　AC-01 → V-03、V-14　｜　风险 R-04
- **实施与交付**　R/proxy/mod.rs、proxy/editor/、ApplicationProxySettings.tsx、AppProxyPanel.tsx、useAppProxyLeaveReview.ts。保留会话、手工、测试、写回、凭据回滚，页面去除对 browserStore 的依赖。改应用代理前的受影响在线页面复核（`browser_app_proxy_preflight`）在旧浏览器存在期间保留，收进一个可拔除的适配点，由 01G 删除。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-019、TC-MODULES-019、TC-FILE-OPEN-038、TC-VOICE-003。拟补 `TC-BV2-004`（B+N，`TC-BV2-004-app-proxy-owner.testcase.yaml`）。
- **新增步骤与通过条件**　无插件新装全局开关关闭。设应用代理并重启，保留配置；模拟写失败、过期草稿、Vault 锁定，旧值未变。验证 Markdown、模块下载及语音各自模式，浏览器未被启动。旧浏览器仍在且有跟随应用代理的页面时，改代理仍出现复核（TC-BROWSER-046 保持通过）。
- **checkpoint**　前端应用代理页移除对 Browser Store 与预检命令的直接引用，集中到 `appProxyLegacyBridge.ts`，复核及失效原语抽到 `appProxyChange.ts`。原生新增 Core 原子配置更换及凭据回滚事务，保留旧运行时约束和可移除的 `legacy_application.rs`。TC-BV2-004 已注册，实际 Windows B 五项全通过，Rust 18 项、前端 41 项及后续 36 项通过；首次 B 新用例发现并修复预览重载丢配置的问题。后续将 staged opaque edit ID 的 Book 所有权迁入 Core 并由旧代理 editor 借用，随 profile/window/identity/Vault 生命周期清除；最终独立授权仍待验证；实际 Windows Native 004/046、Markdown 038、模块 019 已通过（046 缩短隔离路径后复测），语音设置已有 B 实测；其余 Core-only 及原生语音验证待补；见 [checkpoint](development-checkpoints.md)，非 DONE。

- **应用代理独立授权**　`cf0d15bff` 将应用代理编辑绑定到主窗口和配置代次，清除窗口、Vault 锁定或退出时的旧草稿，并保留所有活动身份的离开复核。`46853daed` 拒绝无法读取的配置或凭据，防止使用无代理或匿名连接继续。`6a8ba45b0` 同步接入 01E 的链接偏好存储。合并后的 Rust 79 项、Windows Browser 6/6、Native 8/8 通过，包括 006、020、046 及 Markdown 038，见[集成回执](windows-core-checkpoints.md)。最终页面解耦、原生语音及 Core-only 验收仍待继续。

- **Linux 代理专项**　[两项隔离的原生模块传输实测](linux-core-checkpoints.md#linux-separate-display)通过，应用代理凭据和失败路径、自定义与直连分别观测，设置 UI 与重启仍独立计数。

- **Linux 应用代理定位**　[物理开关命中检查](linux-core-checkpoints.md#linux-proxy-match)区分应用代理与模块下载代理。四条有定向操作的用例先要求所属设置项匹配。不改鼠标投递和写回断言，TC-BV2-008 保留宽搜索。托管与其余网络路径仍待验收。
- **Linux 语音设置**　[滚动位置复核](linux-core-checkpoints.md#linux-voice-scroll)记录异步列表将保存按钮推离指针的触发条件、原生事件与修正后的主题和字号对照。TC-BV2-APP-PROXY-003 在原有键盘焦点与真实点击之间增加两处视口断言。

<a id="task-01c"></a>
### TASK-01C　独立本地预览与授权

- **Core viewer**　前置 00B　｜　AC-01 → V-01、V-02　｜　风险 R-03
- **实施与交付**　R/viewer/local_html/、viewer/loopback.rs、src/lib/openFile/localHtml.ts、workspaceOpenService.ts。按 §3.2 落实 grant、只读根、关联集、CSP、撤销及稳定文档引用。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-FILE-OPEN-005、TC-FILE-OPEN-006、TC-FILE-OPEN-023、TC-FILE-OPEN-049。拟补 `TC-BV2-005`（B+N，`TC-BV2-005-local-owner.testcase.yaml`）。
- **新增步骤与通过条件**　从工作区、关联、邮件、临时副本和导出打开 HTML/HTM。CSS/SVG 可见，替换叶文件、越界资源、换窗、过期和快速重开均无串读。只读无保存覆盖，关闭回收，恢复不执行脚本。
- **checkpoint**　Core `viewer/local_html` 持有文件身份、来源类型、授权根、大小及错误分类；`openFile/localHtml.ts` 持有供旧 provider 调用的打开事务。后续已抽取 pending grant（单次、时效、owner/generation、附件转移）、资源根/临时文件校验、关联集及 CSP 原语，旧运行时作为过渡调用者；进而将真实生产会话 owner、profile/document generation、资源 token 索引和 capability URL 解析迁至 Core `sessions.rs`/`capability.rs`，保留旧适配层现有锁序、异步完成后 revocation recheck 与网络取消。真实生产磁盘资源读取进一步迁至 Core `resource.rs`，原路径/identity/关联集/临时文件所有权、响应转换、撤销检查不变；磁盘读取 checkpoint 新源码 94 个 Rust、实际 Windows Browser 4/4 通过；后续将实际 Explorer 被动缩略图和前端 token-bound 文档桥迁至 Core 所属目录，去掉 Explorer 对旧 Browser 组件的反向依赖，88 项 Vitest、增强 TC-BROWSER-008 的 Windows B 4/4、QA audit 通过；匹配上一隔离 Windows QA Release 共实际 N 10 次（7 PASS、3 FAIL，8 个不同 ID 中 7 个已通过，004 两次同一步骤 223 草稿保留失败；009 第 75 步严格原生提示首次失败、原断言复验全通过）。004 可复现；针对实际 input 聚焦而逻辑 focused 被 lease/tab reset 清除的产品缺陷，已修正当前 owner 的 draft 初始化及迟到 handoff 显示（82 项 Vitest、Windows B 002/014 通过），新建匹配 Release 后 Windows Native 004/017 复验 2/2 全通过（004 原 step 223 及 220–226 全通过；017 独立关闭、磁盘文档保留，通过全部 R1），支持本次修正，但不据此宣称唯一根因或无时序风险；四轮 Native 总计 12 次（9 PASS、3 FAIL），9 个不同 ID 至少一次通过，保留所有历史失败且不视为单一版本全量验收。当时独立 service/transport 与显式恢复仍待迁移。新增 61 步 TC-BV2-005，Windows Browser 6 项全部通过、54 项前端单测及生产构建通过；匹配 Release 实际 Windows N 005、旧文件 005/006/049/023 全通过（023 原生选择器首次失败后复测通过），Core 文件权限 5 项单测通过、旧 local 测试两处 Windows 断言已调整并通过，本轮共 117 项 Rust 受影响及相邻回归通过（未放宽目录 pin 保护），见 [checkpoint](development-checkpoints.md)。上一会话所有权 checkpoint 91 项 Rust（含 44 个旧实际 adapter、16 个实际 service 相邻测试）、7/7 Windows Browser 回归及增强 61 步 TC-FILE-OPEN-005 B 1/1 通过；匹配该会话所有权源码的 Release Windows Native 6/6 通过（004/008、BV2-005、FILE-OPEN-005/009/010），包括真实窗转移、刷新后资源/隔离、独立 owner、关闭中的网络取消。IN_PROGRESS，非 DONE。

- **2026-12-28 更新**　`6705d54bb` 至 `6fbda739a` 已迁移协议、响应、文档桥、profile 注册和销毁逻辑、离线打开与刷新、显式恢复事务。已消费但尚未安装的 grant 在关窗、锁定后不能再用。TC-BV2-005 扩至 83 步，加入混合恢复记录、无自动 frame、重开后的隔离和磁盘原文检查。Rust 109 项、Vitest 146 项、Windows Browser 4/4，Windows Native 首轮 4 PASS、1 FAIL（005 第 75 步恢复长路径被拒绝）。随后修正过长的请求 ID 和迟到 grant 跨窗或覆盖新版本问题，147 项 Vitest、124 项 Rust、生产构建及 Windows B 4/4 通过。匹配新版 QA Release 的 Windows N 首轮 4 PASS、1 FAIL（005 共 83 步通过，FILE-OPEN-010 在 setup 挂载超时），同一构建复跑 010 通过。真实启动与 tab 仍依赖旧 BrowserRuntime，须继续切换，详见[开发记录](development-checkpoints.md)。

- **后续更新**　`55ba1224f` 将跨窗状态移入 Core，保留部分合窗成功的本地稿件，拒绝旧回调清除重试。`6332dc6f3` 使文件校验期间的授权可撤销。`3c569ab25` 将预览画面、设备工具栏、控制台和外链确认移入 Core viewer，按文档、路由和请求隔离同意操作。181 项 Rust、273 项 Vitest、Windows Browser 4/4 通过，TC-BV2-007 扩至 69 步，Windows Native 结果及剩余边界见[开发记录](development-checkpoints.md)。

- **刷新与异步操作**　`c622ab000` 按文档处理保存、刷新、网络确认和偏好重试，`9c96865f7` 将刷新校验移出 profile 锁，提交前复核同一会话，关窗或复用标签后不再发布旧结果。实际 Windows 基线与修复后的回归分列于[开发记录](development-checkpoints.md)。

- **取消与跨窗授权**　`dcb7c8750` 在取消、失效和分派失败时归还未使用授权，已接手或消耗的授权不受影响。TC-BV2-005 新增到期前拒绝及恢复卡片检查。`3771cd89b` 将跨窗授权改为转移原记录，保留文件身份、有效期和文档代次。新增 TC-BV2-TRANSFER-001，通过主窗口工作区打开分离窗已有文件并核对关闭重开。Windows B 6/6、N 分两批 2/2 和 8/8、扩展 Rust 258 项通过。检查分离窗截图发现工具栏样式缺失，后续扩充用例，见[本地记录](development-checkpoints.md#cp-01c--returning-and-moving-preview-grants-2026-12-28)。

- **主窗离线 IPC**　`b602047be` 接入原生 profile 与窗口实例、资源分派、锁定、退出和拒绝临时副本目录授权。TC-BV2-005 原生步骤新增真实 Core 离线操作，TC-BV2-TRANSFER-001 加强为核实子窗实际消失。116 项 Rust、6 项探针脚本测试通过。最新 Windows Browser 5/5、Native 6/6 通过，保留先前第 64 步失败及同构建复验记录，见[开发记录](development-checkpoints.md#cp-01c--native-offline-viewer-lifecycle-2026-12-28)。尚未切换普通用户入口。

- **离线前端事务与 Browser 观测**　`ipc/localHtml.ts` 只发送各操作白名单，`openFile/localHtmlOwner.ts` 串行处理授权、打开、取消回收与代次替换；实例作废后不接受旧结果，取消复用时保留原件。VFS 端复用独立资源生成器，临时副本不提供目录，锁定时释放全部 blob。TC-BV2-005 第 74 步保留原断言，新增直接调用离线事务并检查实际 VFS 正文、CSS、图片、CSP 和清理。`33ab5b327` 通过 129 项 Vitest、7 项探针测试、严格类型检查及 Windows Browser 7/7、Native 9/9，扩展 Vitest 934 项通过、3 项跳过。16 项用例摘要与回执均已核对，见[开发记录](development-checkpoints.md#cp-01c--typed-offline-viewer-and-vfs-2026-12-28)。普通打开、分离窗、签名附件和偏好接入仍未切换。
- **共用文档界面**　`LocalHtmlDocument` 接管预览、源码、控制台、设备与外链确认，独立使用时只提供系统外链出口。旧适配层提供原有在线及目录控件。CodeMirror 保存与工具栏共用代次检查和刷新，拦截已处理的按键与输入法组合。TC-BV2-005 增至 147 步，新增键盘分栏、暗色 18px、控制台清空与保存后资源和隔离复核。168 项 Vitest、Windows Browser 8/8 和 Native 10/10 通过，见[回执与范围](development-checkpoints.md#cp-01c--shared-html-document-surface-2026-12-28)。

- **独立离线窗口**　`3f62e1bf7` 撤销刷新、移交、销毁前的过期选择。恢复卡片已接入独立文档标签和 `html-preview-*` 窗口。TC-BV2-OFFLINE-001 用真实子窗检查取消草稿、显式重开和从主窗聚焦原件。Windows B 3/3，N 首轮 4/5（005 在初始化阶段超时），同构建最终 5/5。保留旧 TRANSFER 用例及 004 的在线组回归，详见[范围与回执](development-checkpoints.md#cp-01c--independent-offline-document-windows-2026-12-28)。后续已接入 01A 的逐窗退出、取消与真正退出后的草稿复核。跨窗锁定已接入 01A，Windows 主窗与分离窗原生复验通过。普通打开、正式脚本偏好和签名 Mail 仍待完成。

- **独立导航**　主窗恢复入口和编辑区已从 Browser 页分离。离开或锁定时撤销迟到的选择，返回时保持草稿，关闭最后一篇后恢复原入口。新增 TC-BV2-OFFLINE-NAV-001 验证键盘、菜单和两次 CSS、PNG、SVG 实际绘制。Windows Browser 14/14，Native 首轮 20/21，修正取证后最终 21/21，详见[开发记录](development-checkpoints.md#cp-01c--independent-html-navigation-and-rendered-resources-2026-12-29)。普通打开与附件审批仍待切换。

- **工作区入口**　工作区普通 HTML / HTM 预览、未挂载时的同源分派与分离窗复用已切换到 Core。并发解析和工作区重建不再接受旧选择。TC-BV2-005、007 和 TRANSFER-001 用实际资源像素、版本变化、显式外链与独立回环站点承接。Windows Browser 11/11、Native 15/15 通过，两个旧 Python 摘要失败在 `origin/main` 同样复现。详见[开发记录](development-checkpoints.md#cp-01c--workspace-opens-and-detached-ownership-2026-12-29)。仍须切换全局入口、验证临时文件和签名 Mail，继续禁止作者脚本。

- **只读临时副本**　`remote-temp` 已切到单文件离线预览，ZIP 的 HTML / HTM 成员复用已有预览操作，关闭或取消回收未使用的副本。同一 WebView 内有其他查看器使用时推迟清理。新增 TC-BV2-OFFLINE-TEMP-001，Windows Browser 10/10、Native 12/12 通过，见[验证记录](development-checkpoints.md#cp-01c--single-file-temporary-html-previews-2026-12-29)。真实 SFTP 下载、多窗共享与签名 Mail HTML 审批另验。

- **文件会话与恢复页**　`42793aa5c` 接入 File 会话、最近文件、终端链接、Markdown 导出和普通全局打开。`aa7cabd64` 整合同分支的恢复首页、显式文件选择、菜单缩放和中英文资源。选择与恢复互相取消过期请求，保留原工作面及草稿。TC-BV2-OFFLINE-FILE-001 在 Windows Browser 和 Native 各通过一次，TC-BV2-OFFLINE-PICK-001 在 Browser 通过。[Linux 恢复、导出与图片路由契约](linux-core-checkpoints.md#linux-picker-contracts)已复核。TC-BV2-OFFLINE-PICK-001/002、TC-FILE-OPEN-023/038 需按新版本重跑。详见[合并和验证记录](development-checkpoints.md#cp-01c--file-sessions-and-the-integrated-recovery-picker-2026-12-29)。

- **跨窗临时文件清理**　Core 在临时 HTML 正式打开后按文档 ID 持有注册，子窗销毁、锁定和关闭均可回收。普通源码查看器另持窗口资源，移交后原窗只释放内存文本。TC-BV2-OFFLINE-TEMP-002 扩展到待打开子窗锁定，Windows Browser 14/14、Native 18/18 通过，见[记录](development-checkpoints.md#cp-01c--native-lifetime-of-read-only-html-copies-2026-12-29)。SFTP 实际下载和两种共享关闭顺序继续单独核验。

- **真实 SFTP 传输**　TC-BV2-OFFLINE-SFTP-001 在 Windows 隔离 QA 版从本机回环 SFTP 下载只读 HTML。切换文件关联后，记事本和离线预览复用同一路径。两种跨窗关闭顺序均已验证，最后一窗关闭时临时目录移除。Windows Browser 相邻回归 6/6、Native 10/10 通过，见[记录](development-checkpoints.md#cp-01c--sftp-source-and-detached-preview-sharing-2026-12-29)。独立 POSIX shell 路径和签名 Mail 审批仍需另验。

- **Mail 附件交付**　HTML 附件的预留、写入和就绪状态仅在原生端保存。签名模块申请预览前须匹配真实下载的文件身份，SFTP 队列不能复用其路径。TC-BV2-OFFLINE-MAIL-001 在本机 IMAP 验证只读源码、同路径复用和两次关闭清理。Windows Browser 相邻回归 6/6、Native 10/10 通过，见[记录](development-checkpoints.md#cp-01c--native-mail-attachment-delivery-2026-12-29)。独立 Core 审批、签名 Mail 的真实授权及撤销仍待验证。

- **Explorer 复用**　四个入口均可找回已有 Core 预览及分离窗草稿。显式「打开方式」支持新文件，双击和两处工具栏对尚无 Core 归属的普通文件仍沿用旧流程。TC-BV2-OFFLINE-FILE-001 扩至 135 步，新增 TC-BV2-OFFLINE-EXPLORER-001 和 PASTE-001。Windows 扩大回归 B 14/14、N 首轮 23/25，004 和 EXPLORER-013 复测通过，详见[证据与间歇性失败](development-checkpoints.md#cp-01c--explorer-activation-of-offline-documents-2026-12-29)。

- **Mail 授权决策（2026-12-29）**　用户已确认按当前应用配置由 Core 独立审批 HTML 附件只读预览，保留仅本次、当前会话、持久三种期限和撤销入口。新配置不继承旧 Browser 身份的授权。文件交付证明与审批分别核对。具体边界见[总设计 §3.2、§3.3](../tao-browser-v2-design.md)。签名模块的真实授权、预览与撤销需分别提供验收记录。

- **Mail 审批实现**　Core 独立授权、原生文件交付复核、设置页撤权和错误恢复已合入。Windows 整合回归 Browser 9/9、Native 11/11 通过，覆盖空配置、旧权限隔离、浏览器样本撤权和原生只读源码。签名包实际审批与撤权仍待单独验证，见[授权说明](mail-html-permission.md)与[回执](development-checkpoints.md#cp-01c-and-cp-01d--mail-consent-and-reviewed-restore-inputs-2026-12-29)。

- **Explorer 首次打开与交还**　双击、命令和预览入口使用单次 Core 打开。ZIP 正式接收的临时文件不会随原工作面卸载而提前清理。分离窗可将完整、按序且带版本的文档组交还原主窗，接收后仍需显式重开。TC-BROWSER-004 扩至 304 步，验证独立本地组与网页组、取消、顺序、地址草稿和延迟加载。Windows 集成 Browser 9/9、Native 20/20 通过，见[验证记录](windows-core-checkpoints.md)与[旧用例映射](legacy-qa-retention.md)。文件网络边界、剩余设置切换与签名 Mail 仍需另验。

- **Mail 交还**　修正分离窗口向主窗口交还附件后无法显式重开的限制。窗口、文档、代次、原文件和授权仍逐项核对，旧窗口失去访问权。已读和未读路径的 [Core 单测和待实测分支](mail-html-permission.md#附件交还与显式重开)分开记录。签名 Mail 的现场审批仍未执行。

- **Linux 桌面复核**　[离线入口与 X11 键盘归属](linux-core-checkpoints.md#linux-offline-x11)涵盖 Mail、SFTP、临时副本、跨窗、锁定和物理粘贴。Xfwm4 若未提供堆叠属性，只接受已在前台且可再次核对的原进程。Openbox 保留堆叠顺序与键盘焦点校验。用例继续检查实际保存前后的字节，签名 Mail 和最终构建待复核。

- **Linux 离线历史**　[相邻用例和失败保留](linux-core-checkpoints.md#linux-offline-history)记录旧网络配置、导出及导航。TC-FILE-OPEN-009 在相同加载与网络检查完成后读取按钮，保留 155 步和帧归属，Linux X11 Native 全部通过。外链确认仍需复测新程序。

- **Linux 系统文件交接**　[无驱动 QA Release](linux-core-checkpoints.md#linux-release-4)使用独立桌面，绝对路径冷启动、含特殊字符的文件 URI 单实例交接、取消退出、切回两页和正常关闭均通过。五次检查真实选中、源码、剪贴板、WebKit 归属和文件未修改。仅覆盖默认源码编辑器，尚需最终构建与安装关联验收。

<a id="task-01d"></a>
### TASK-01D　本地策略与备份兼容

- **Core 数据**　前置 01C　｜　AC-01 → V-02、V-10　｜　风险 R-02、R-03
- **实施与交付**　R/session/db.rs、backup/engine.rs、backup/restore/、src/lib/browser/localHtmlPreferences.ts。迁白名单字段，隔离旧段，保留热备脱敏和 journal，禁止加载在线状态。新 Core profile 记录同时包含链接偏好字段，取值与迁移按设计 §3.4，由 01E 使用。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-048、TC-BROWSER-049、TC-FILE-OPEN-009。拟补 `TC-BV2-006`（N，`TC-BV2-006-legacy-restore.testcase.yaml`）。
- **新增步骤与通过条件**　旧键、标记冲突、两身份、损坏值、写一半与重复恢复，禁用脚本不得开启。合法混合档恢复无关资料，明文历史或坏摘要零提交。原档未改，新备份无旧敏感行。
- **checkpoint（独立准备）**　Core `viewer/local_html_policy.rs` 实现窄只读旧行、冲突/损坏拒绝、默认保守值、事务化首次初始化与 revision CAS；并新增纯内存普通身份目录窄解析：仅列明 Active/Disabled 身份，默认 owner、重复/大小写别名、损坏/不可读证据保守拒绝；前端 `openFile/legacyDocumentEvidence.ts` 新增严格只读旧 marker 与 htmlScripts 标量证据，区分缺失/损坏/不可读、重复字段和已提交 owner/revision，已提交 marker 不再读取旧键，不传代理或凭据；26 项相关前端单测、tsc 与 refactor 门禁通过。其后在 `67bba4e53` 补齐普通身份目录和设置库的只读采集，使用固定根与内存 SQLite，复核文件身份、哈希、缺失及 sidecar，超限或不稳定时不提交，10 个新增回归及相关 Rust 共 143 项通过。未接入生产启动与恢复，仍需等待独立 owner；`backup/legacy_browser.rs` 接管旧快照脱敏、归档类型校验与 history 加密条件，保留现有实际 restore hook。TC-BROWSER-049 扩充拒绝/恢复 marker、原档 digest 与 bookmark 断言且 Windows 匹配 QA Release N 实测通过；TC-BROWSER-048、TC-BACKUP-COMPAT-001 与 TC-FILE-OPEN-009 实测通过；新的 TC-BV2-006 必须等待真实 Core-only 迁移。IN_PROGRESS，非 DONE。

- **启动建表**　`be9659393` 在真实 session DB 初始化路径创建空表，不写首次迁移标记。已验证重启、热备脱敏、临时表同名和损坏表处理。仍须在旧写入者停止后接入首次迁移与实际恢复。

- **混合历史档与启动偏好**　`f9d7687f3`、`df6e3eb4f` 已接入混合恢复隔离和启动时读取已提交的 Core 偏好。独占迁移入口仍等待旧写入者停写，D-09 继续禁止作者脚本。Windows 恢复桥改为只截当前 WebView 后，Browser 2/2、Native 4/4 通过，含真实恢复重启、数据筛除及原始摘要检查。详见[实现边界](core-document-policy.md)和[复验](development-checkpoints.md#cp-01d--mixed-restore-and-windows-webview-evidence-2026-12-29)。

- **恢复确认绑定**　`5c4c29005` 要求确认时重新核对同名归档清单、大小和摘要。TC-BV2-006 与 TC-BV2-RESTORE-001 增加归档替换、重新检查与恢复步骤。Windows 实测中取消没有变更应用配置代次，恢复后的新代次在再次预览时保持 revision 19，四次均未导入旧 Browser 数据。

- **Core-only 实测**　旧版先分别保存内部与系统目标和关闭脚本的选择。两项安装前配置在首次候选启动均只暂存证据。设置页真实热备的六个成员逐项核对，主库不含旧行、暂存证据或旧可移植身份。两次重启依次得到首次迁移的 revision 1 和用户修改后的 revision 2，未发现重复导入或页面重放。独立旧档同名替换必须重新审批。校验完成不重启，混合档只恢复无关资料，保留 revision 19。详见 [Windows 本地结果](windows-core-checkpoints.md#2026-12-29--01d-migration-and-restore)。

<a id="task-01e"></a>
### TASK-01E　链接、Browser 会话与旧远控入口

- **Core / 移动端**　前置 01A、01C、01D　｜　AC-01 → V-02、V-03、V-16　｜　风险 R-02、R-15
- **实施与交付**　openWebLink.ts、pluginFrontendHost.ts、R/mobile/server.rs、mobile/desktop/、mobile/im_adapter/、mobile-web/src/DesktopView.tsx 与 apiContracts.ts。收敛普通 GET、附件、系统确认，移除旧在线命令与入口。按设计 §3.4 建立 Core 链接偏好 `ask/system/plugin`（旧 `internal` 迁为 `ask`；本卡只提供 ask/system，plugin 选项由 04D 启用）和 ask 对话框；将 `validate_web_url` 迁入 Core 链接服务。保存的 Browser 会话改走该服务，涉及 `useShellSessionTabs.ts`、`connectionQueue.ts`、`commandActions.ts`、`quickConnect.ts`、`sessionPolicy.tsx`、`WorkspaceAdditionalSessionPane.tsx`、`sessionImportExport/` 与 `agent/cc_bridge/mcp_control/`。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-009、TC-BROWSER-012、TC-BROWSER-033、TC-MOBILE-020、TC-MOBILE-021。TC-BROWSER-009 的默认内置浏览器断言改为默认询问。拟补 `TC-BV2-007`（B+N，`TC-BV2-007-link-routing.testcase.yaml`）。
- **新增步骤与通过条件**　从签名 Mail 分离窗、终端、Notes、Notepad、Markdown、工作区触发链接，取消零启动，确认唯一接收。旧 label 重用无效。旧手机端请求与 IM 命令不打开网站，独立屏幕及输入仍按授权工作。
- **Browser 会话与偏好断言**　升级含旧 `internal`、`system`、损坏值三种 profile，结果依次为询问、系统、询问且原值未覆盖。升级前建好的 Browser 会话在升级后名称、地址、分组不变；双击、命令面板、快速连接、工作区面板、导入导出往返各验一次，系统打开接收器每次确认只收一次，取消为零。Welcome 恢复不自动打开。Agent `session_open` 未获写授权时为零打开。
- **checkpoint（独立准备）**　Core `links.rs` 持有普通 HTTP(S) URL 接纳与保留名称校验，旧 Browser 与移动入口映射原错误；策略记录包含未来 ask/system 值，尚未接入真实默认询问或保存会话分派。后续 `a1fa37086` 将手势去重和回执隔离移到 Core，阻止偏好刷新后迟到的旧目标分派，76 项 Vitest 及 Windows B 009/042/BV2-007 通过。已添加 TC-BV2-007（54 步 B+N）明确外链取消、确认两次且各一次接收、原预览 owner 和 bytes 不变，Windows B 单 worker 实测通过（两次首次失败及复测见 checkpoint），匹配 QA Release N 007/009/033 通过。TC-MOBILE-021 两次加载 POST 缺失失败后，复用已存在的 Windows 隔离站点启动夹具（未改产品策略），同一 Release 上 033/021 复测 2/2 实测通过，包含独立屏幕、真实 OS 输入及嵌入 Mobile Web；保留错误证据，此为旧入口基线行为、非最终移除验收；保留旧 TC-BROWSER-009，不将其默认 internal 断言提前替换。IN_PROGRESS，非 DONE。

- **会话与往返**　`9d3d1659f` 将书签地址拼接和分派统一到 Core 前端，只有首次成功才更新原会话最近连接。TC-BV2-007 扩至 128 步，覆盖保存、双击、快速连接、最近连接、全局搜索及工作区显式打开。`759f1363c` 修复 JSON/CSV 截断长地址，补 TC-BV2-SESSION-001。`ca5bac71c` 与 `1f9856032` 将用例补至 61 步，通过原始下载、选择文件、预览、取消和重试，再分别打开两份导入记录，核对原始长地址及接收次数。签名旧 Mail 在 Windows 通过被动阅读检查，主动点击、插件状态及默认询问仍需后续验收。

- **远控退出**　`b9d0395fd` 移除旧浏览窗口、IM 打开命令和手机网址表单。配对前返回 401，配对后固定返回 410，屏幕开关前后均无站点请求，独立屏幕及原窗输入通过。Windows Browser 10/10、Native 10/10，另保留切换 Explorer 前的 Browser 3/3、Native 6/6 [回执](windows-core-checkpoints.md)。

- **Markdown 与书签**　已移除的在线侧栏使历史 009 无法从头执行，保留原 145 步及加强后的 226 步供签名阶段复验。TC-BV2-LINK-MARKDOWN-001 单独完成 221 步和 124 个检查点，在 Windows Browser 和 Native 分别核对 9 次明确交付、同 URL 的书签最近连接归属、离线文档确认及原始字节。可执行范围见[台账](legacy-qa-retention.md#01g-独立执行与在线阶段保留)。

- **终端链接**　[终端快照的链接目标和归属](linux-core-checkpoints.md#linux-terminal-destination)修正旧内置浏览器提示，给原终端的菜单、点击和异步结果绑定同一生命周期。增加 TC-BV2-LINK-TERMINAL-001，检查键盘和鼠标入口、取消时零次交付与显式系统目标的一次交付。更改后真实 PTY 结果另记。

- **Linux 主窗根地址**　[实测与修复](linux-core-checkpoints.md#linux-link-root)发现 Linux 首次进入网页链接设置失败，预览确认后也未能交付。补齐无尾斜杠的精确打包主窗地址，保留活动窗口、来源、租约、Vault、文档与目标检查。TC-BV2-LINK-001 在首次读取和两次重载均拒绝把回退值记为成功。[新构建的六条链接与相邻用例](linux-core-checkpoints.md#linux-release-2)均已通过。

- **Linux 书签导入导出**　[TC-BV2-SESSION-002 和独立导入观察](linux-core-checkpoints.md#linux-bookmark-picker)核对系统保存取消、JSON/CSV 完整落盘、长地址和真实选择框。保留前一次 17 项通过及延迟选取后预览缺失的记录。[修复选择框存活期](linux-core-checkpoints.md#linux-picker-lifetime)后独立 GTK 与 64 步 Browser 往返通过，[完整应用的延迟选择、取消和两种格式重新导入](linux-core-checkpoints.md#linux-release-4)连续两次通过。

<a id="task-01f"></a>
### TASK-01F　重整 Core Settings 与预览 UI

- **Core UI**　前置 01B、01C、01D、01E　｜　AC-01 → V-01、V-02、V-13　｜　风险 R-03
- **实施与交付**　SettingsPanelView.tsx、settingsSearch.ts、FileOpenSettings.tsx、settingsNavigation.ts、i18n。按 §3.3 改组、搜索、旧深链和重置范围，移除本地 HTML 联网、代理与开发 origin 授权。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-008、TC-BROWSER-070、TC-BROWSER-071、TC-FILE-OPEN-009、TC-FILE-OPEN-010、TC-UIC-DLG-browser-local-proxy。拟补 `TC-BV2-008`（B+N，`TC-BV2-008-settings-core.testcase.yaml`）。
- **新增步骤与通过条件**　用旧 ask 和自定义代理升级，搜索中英文 HTML、代理、链接。旧锚点到正确新组，无空页。启用脚本后远程资源仍零出网，桥消息不自动分派。取消外链、切换应用代理，脏稿不丢。
- **checkpoint（独立准备）**　Settings catalog 校验唯一组与条目归属、旧 Browser 目录单独装配与旧锚点解析；未来 `web-links`/`file-open-local-html` 仅在有效目录中存在时解析，现有用户可见页面、旧组和顺序保持不变。46 项 settings/navigation 单测通过，最终原型 UI、真实迁移和联网策略移除仍待前置；TC-BV2-008 不提前伪造验收。IN_PROGRESS，非 DONE。

- **分离窗与字号**　`f1ed86106` 修复分离窗未载入 viewer 样式的问题，设备和模式支持分组键盘操作，并适配应用字号。TC-BV2-005 共 126 步、TC-BV2-TRANSFER-001 共 68 步。该版本实际 Windows Browser 18/18、Native 5/5 回执核对通过，包含 10px 浅色、18px 深色和分离窗截图。旧联网入口仍在，尚无 OS 输入法及最终 Settings 验收，见[本地记录](development-checkpoints.md#cp-01c--01f--detached-control-layout-and-application-typography-2026-12-28)。

- **应用配置偏好与分离窗交还**　`d1cbe0ac5` 接入常规搜索、当前配置专属选择、作用域重置和旧深链。本地 HTML 的逐页联网、独立代理和身份复制入口已移除。允许记住偏好不改变实际禁用脚本的策略。主窗在保存确认期间可立即拒绝精确的交还申请，避免丢失草稿。TC-BV2-OFFLINE-TEMP-002 扩至 166 步，覆盖交还后的同路径重开与最后释放。Windows Browser 17/17、Native 20/20 通过，见[验证记录](windows-core-checkpoints.md)。首次迁移继续等待旧写入者退出。

- **离线预览联网回归**　TC-FILE-OPEN-009、010 在真实回环对照后，从进入 Explorer 目录前起持续核验零新增请求。两次实测定位到搜索本地 HTML 时模块商店误发目录请求。改为显式进入、非搜索时实际可见或手动刷新才加载。TC-MODULES-052 先验证无关搜索不触发下载，再验证主动进入和恢复。Windows Browser 12/12、Native 8/8，追加外链两项旧切换控件均缺失的验证后，两种模式各 1/1 通过。失败与复测见[实测记录](windows-core-checkpoints.md#2026-12-29--01c-and-01f-offline-traffic-and-explicit-catalog-loading)。

<a id="task-01g"></a>
### TASK-01G　删除在线运行链并验证 Core-only

- **Core 集成**　前置 01A、01B、01C、01D、01E、01F、01H　｜　AC-01 → V-00、V-01、V-02、V-03、V-13　｜　风险 R-01、R-04
- **实施与交付**　R/lib.rs、state/core.rs、windowing/、main.rs、src-tauri/build.rs、capabilities/browser.json、Cargo、src/layouts/main/、stores、stubs、nativeAppMenu.ts。完成 §3.2 步骤 7 与兼容索引，删除 01B 的代理复核适配点。`taomni-browser-http1`、`taomni-browser-routing` 和 01H 的共享 crate 保留。删除前在 PR 中记录旧 surface 代码的参考提交。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-008、TC-WS-070、TC-EXPLORER-013。已接入 `TC-BV2-009`（B+N，`TC-BV2-009-core-only.testcase.yaml`）。
- **新增步骤与通过条件**　升级旧 activeSideTab 和分离窗口状态，确认旧 IPC 全部失效、无在线菜单、无 CEF 文件和进程。重开文件、SFTP、终端、截图及模块，验证可交互、加载内容、窗口关闭重开及无运行错误。
- **摘除前对照**　旧 surface 参考提交 `3d6208c85cf4781691e1a6bfe91e0bfe86982262` 的 `src/layouts/main/BrowserSurfaceSlot.tsx` 与 `src-tauri/src/browser/layout_delivery.rs` 对应 Git 对象分别为 `28de8614b900dfdcb7e138f616dbab25579c99c4` 和 `d271663f9ba663f28e1050c3d7b489b55cc781af`，与设计起点一致。旧设置和 Core 相邻操作的 [Windows 对照](windows-core-checkpoints.md#2026-12-29--01g-final-online-reference) 经 Browser 5/5、Native 4/4 核对。此阶段按 D-01、DEC-11 在集成分支准备整体验证，不向用户投放中间态。需要另行核验 48 个基线 IPC、过渡时新增命令、存量配置及真实旧版本升级。
- **Core-only 首轮整合**　原生运行时、设置、菜单、分离窗路由、预览替身和旧代理复核已同步移除。保留 Core 文档退出、锁定、应用代理、文件视图及三个共享网络库。新建数据库不写旧表。TC-BV2-009 在两种模式的开始和结束都实际核对 50 个旧命令被拒绝，测试目录未自动创建模块。匹配的 Windows QA Release、运行控制端和产品源码合并去重后，Browser 27 项、Native 27 项复验通过，见[失败、修复和证据范围](windows-core-checkpoints.md#2026-12-29--01g-core-only-integration-and-real-windows)。工作区、终端、SFTP、截图、模块、旧档升级和托管验收仍须分别回填。
- **01G 相邻工作流**　TC-BROWSER-008 已迁入应用代理配置和保存回执对照。TC-BV2-OFFLINE-CLOSE-001 和 RETURN-001 分别验证三文档批量关闭、分离窗归还与逐份重开。两个用例保留 002、004、011、017 的本地编辑器所有权和文件断言，在线混合路径仍需签名插件。
- **Linux 复核**　TC-BV2-009 保留原全部断言，补 Linux 独立 QA 版的 ELF 依赖、资源、实时映射、WebKitGTK 子进程和 XDG 保留数据核查。26 条 Core 适用 V2 Browser 已分批回放，保留一次超时和原限时复跑。01A～C 及拒绝 Agent 的 12 条 Native 已补 Linux 目标与进程证据要求。见[本地结果和缺口](linux-core-checkpoints.md)。
- **合回条件**　本卡通过后 Phase 0 才算完整。已按设计 §3.0 准备[中英文发行说明草稿](core-removal-notes.md)，合回 `main` 前按 DEC-14 取得用户确认。

- **Linux 显示通路**　[三种 WebKitGTK 客户端对照](linux-core-checkpoints.md#linux-separate-display)均验证实际连接与离线画面。仅作 Native 运行条件记录，Tauri QA Release 与 CEF 分别验收。

- **Linux QA Release**　[三种显示环境](linux-core-checkpoints.md#linux-native-baseline)均在无已装插件的同一 Core 二进制执行 TC-BV2-009，通过旧命令、导航、安装目录和进程检查。独立于 CEF 候选，未覆盖真实 GPU 及托管环境。

<a id="task-01h"></a>
### TASK-01H　抽取出口转发适配库

- **Core 网络 / 插件**　前置 00A　｜　AC-01、AC-05 → V-03、V-09　｜　风险 R-08
- **实施与交付**　把 `R/browser/platform/proxy/` 的 `mod.rs`、`forward.rs`、`upstream.rs`、`limits.rs`、`tests.rs` 抽到 `src-tauri/crates/taomni-egress-forwarder/`（候选名），加入 workspace members，并登记到 `scripts/modular-boundaries.mjs` 的共享库检查列表。用 crate 自有的路由输入与错误类型替换 `browser::model::{BrowserError, ErrorCode}` 和 `browser::network::ResolvedEgress`；把保留地址判断（`browser::policy::is_reserved_address`，依赖 `taomni-browser-routing::address_space`）一并迁入。旧浏览器改为引用该 crate（`platform/native_proxy.rs`、`platform/linux/mod.rs`）。只做搬移和解耦，不改行为。
- **必须保留**　仅监听 127.0.0.1；每实例随机令牌和 407 认证；上游 HTTP Basic 与 SOCKS5 RFC 1929；目标域名交代理解析；保留地址拒绝；无直连回退；阻断型转发器语义；drop 即销毁；不记录目标、URL 和凭据。
- **qa-ui-auto 覆盖**　内部重构，无用户流程变化，不新增 YAML，PR 说明原因。迁移现有 Rust 测试并保持断言；旧浏览器仍经它出网，由 TC-BROWSER-006、TC-BROWSER-073、TC-BROWSER-074、TC-BROWSER-075、TC-BROWSER-076 保护。
- **通过条件**　`cargo test -p taomni-egress-forwarder` 与 `node scripts/modular-boundaries.mjs` 通过；crate 不依赖 tauri、Core 或任何插件；上述旧用例在 GitHub 上仍通过。
- **checkpoint**　独立 `taomni-egress-forwarder` 已实现并提交。工作区 crate 12 项（locked/offline）、Core platform 87 项单测通过；共享库检查、`pnpm check:refactor`、改动文件格式通过。稳定源码匹配的 Windows QA Release 实测 006/073/074 全部通过，报告见 [checkpoint](development-checkpoints.md)。未增 YAML（无用户流程变更）；075/076、Linux 和托管本轮不执行。`644f7e572` 补齐共享库测试夹具里遗漏的三个 Cargo 清单，对三个库分别断言不能依赖应用或插件。Windows Node 边界测试 16/16，browser-http1、browser-routing 和 egress-forwarder 共 52 项 Rust 单测通过。IN_REVIEW，00A 与后续全平台验收未闭环，仍非 DONE。
- **Linux 历史对照**　[退役前回执](linux-core-checkpoints.md#linux-retained-before-removal)分别记录 36fd55db9 上认证中继接受、拒绝和自定义代理未就绪。当前共享库 52 项通过，不能替代 02D 和 05B 的真实插件出口证据。

## 02 · 签名 CEF 原型

<a id="task-02a"></a>
### TASK-02A　锁定原型供应链和签名包

- **发布 / 平台**　前置 00A　｜　AC-02 → V-04　｜　风险 R-05
- **实施与交付**　拟建 M/packaging/、scripts/plugin-package/、P/verify/archive.rs、单模块与 QA 签名流程。锁定版本、API、资源、许可和可复建输入，完成内层清单与原子物化原型。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-MODULES-006、TC-MODULES-007。已接入 [TC-BV2-010](../../qa-ui-auto-tests/cases/TC-BV2-010-signed-runtime.testcase.yaml)（Linux x86_64 Native），见[原型前置与 Core 复核](cef-linux-observations.md#linux-native-cases)。
- **新增步骤与通过条件**　空 profile 安装匹配包，断网复核实际库路径和资源。缺 Helper、错误架构、链接越界、改动 DLL、空间不足均拒绝且旧版保留。原型包不进入用户目录。
- **前置准备**　[CEF Windows 供应链预审](cef-supply-chain-preflight.md) 已核验两份绑定 crate、两份实际 Windows x64 归档、许可证与签名差异。signed 包无启动器，minimal 包中的两个启动器均未签名。离线校验脚本和 5 项合同测试通过；后续 Windows SDK 指定供应商目录逐件验签 236/236 通过，改动资源副本拒绝、原件复验通过，原生观测脚本测试扩至 16 项。Windows 临时目录同卷改名后复核 237 个文件及 6 个 x64 DLL 头，未写入插件目录；隔离签名构建、安装和真实 sandbox 验证仍待完成，02A 前置未验收。

- **Windows 隔离原型**　按锁定版本的 [Windows 沙箱要求](https://github.com/chromiumembedded/cef/blob/89004482e7003e635a6178275ac8c294c1512103/docs/sandbox_setup.md#windows) 与[签名约定](https://github.com/chromiumembedded/cef/blob/89004482e7003e635a6178275ac8c294c1512103/docs/code_signing.md#windows)，评估同一构建的官方 bootstrap、相邻 chrome_elf 和应用 DLL 使用同一临时 QA 签名身份的打包路径。仓库构建和验证脚本不得安装信任根。用户仅批准本次在 CurrentUser Root 临时信任[指定指纹的一张 QA 非 CA 叶证书](cef-windows-observations.md)，验证后移除并核对前后差异。禁止改机器级证书库，不适用于其他证书或构建。临时 QA 证据独立于生产签名、正式插件安装及 G-CEF-01。
- **本地进展**　`a28c43c8e` 的 Windows x64 QA 运行树共 236 文件，7 个临时签名映像与 1 个保留 Microsoft 签名的映像。首次临时 Minisign ED 包 195,949,703 字节。隔离空目录真实验签、安装、激活、重开、失败升级单测及卸载保留数据均通过，见[签名和安装记录](cef-supply-chain-preflight.md)。同一候选另签 QA 包，安装后在独立运行树实测缺件、篡改、两项错架构、硬链接、目录联接和少一字节配额，共 7 次按预期拒绝。每次均复核旧树、原件与 active 指针，随后同目标重试、卸载、数据保留和临时目录清理通过；Windows Python 单测 34 项通过。后续 Windows 同一模块测试密钥签出完整升级包，7 次预期拒绝，健康包激活、回滚、重开、再物化与卸载通过。通用验签器拒绝缺入口、ZIP 链接和外层错误摘要，另四项由仅测试编译的 CEF 检查拒绝。37 项 Python、30 项 Rust 单测通过，3 项独立安装夹具实跑通过。详见[升级证据](cef-supply-chain-preflight.md#full-size-signed-update-controls-on-windows-2026-12-28)。正式版本升级、签名和托管证据仍待补齐。

- **第二版候选**　[独立小型宿主和直接启动两条路径](cef-supply-chain-preflight.md#two-signed-windows-process-layouts-2026-12-28)共 237 个文件，8 个临时签名映像、1 个保留 Microsoft 签名的映像。9 个真实物化故障及 9 个签名升级故障均拒绝，健康激活、回滚、卸载与清理通过。新叶证书仅按用户针对该指纹的临时授权用于当前用户，验证结束已核对恢复。

- **Linux 隔离构建**　[Linux x86-64 输入和产物](cef-linux-observations.md)已锁定 CEF 与 Chromium 同版 minimal 归档、Linux API、全部 971 个 SDK 文件、许可、工具和源码。小型宿主、直接入口与完整资源两次独立暂存均为 234 文件，清单摘要一致。归档和 ELF 策略 10 项单测通过，真实 noexec 挂载点拒绝。未安装特权辅助程序，未向 Core 增加 CEF 依赖。签名安装、进程沙箱和各显示协议分别取证。

- **Linux 文件发布**　在两块独立临时卷上实测容量预检、真实写满、发布前中断、拒绝覆盖与重试。两轮均保留原激活指针，见[内核实测和限制](cef-linux-observations.md#linux-storage-and-interruption-controls)。签名安装首轮等构建锁超时，未作为通过记录。

- **Linux QA 版签名包**　[第二轮真实安装](cef-linux-observations.md#linux-signed-x11)在空的独立目录核对两份签名、原始 234 项清单、11 项物化拒绝与 3 项正式安装器拒绝。两包仅版本元数据不同。实体升级、回退重开、卸载保留数据与临时目录清理通过。仅测试桥持有本轮公钥，发行密钥明确拒绝两包。02A 仍缺前置与正式供应链审查。

- **Linux 声明核对**　[02A 离线核验](cef-linux-observations.md#linux-notice-inventory)确认候选保留 SDK 三份原文，共 5,523,247 字节。488 项第三方文本按序留存摘要，同名不合并。两轮输出一致。需按实际构建审查编解码器、再分发条件、更新责任人与时限，G-CEF-01 第 8 项仍开放。

- **Linux 原型 SBOM**　[离线 CycloneDX 1.6 清单](cef-linux-observations.md#linux-runtime-bom)区分 234 个运行时文件和 33 项系统 ABI 需求，复核 5 个 ELF 的 50 条直接依赖。重建字节和本地规范校验通过。静态链接、可选加载与接收系统的完整依赖关系仍待查。

- **Linux 接收端依赖**　[Debian amd64 系统补充清单](cef-linux-observations.md#linux-debian-receiver)将候选的 33 项 ABI 需求追至 81 个系统库、68 个二进制包和 55 个源码包。两轮输出逐字节一致，独立复核依赖、库和版权文件通过。只覆盖本机默认目录静态依赖，实际映射、可选库、再分发条款和维护责任仍待验收。

<a id="task-02b"></a>
### TASK-02B　控制端、主循环与沙箱对照

- **平台 / 安全**　前置 02A　｜　AC-02 → V-04　｜　风险 R-06
- **实施与交付**　M/host、M/cef、P/host/containment_*、host/launch.rs。比较两种进程拓扑与独立窗 C，验证入口、心跳、进程树、沙箱和停机回执。
- **Linux 签名 SDK 进度**　[同一桌面的 8 次启动、3 次显式重开与升级回退](cef-linux-signed-runs.md#linux-sdk-10)通过 Native 联合复核。[ANGLE 复测](cef-linux-signed-runs.md#linux-sdk-11)的 5 次启动均未取得首帧。隔离的 XWayland 停用 MIT-SHM 后，[XWayland 和原生 Wayland](cef-linux-signed-runs.md#linux-seats-3)均读到 CPU 空白帧并回收全部进程。普通文档仍未放行。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-077、TC-MODULES-053。已接入 [TC-BV2-011](../../qa-ui-auto-tests/cases/TC-BV2-011-engine-launch.testcase.yaml)（Linux x86_64 Native），任一通路拒绝均失败。[Linux Native 联合复核](cef-linux-signed-runs.md#linux-native-desktop)要求普通矩阵与同一 QA Release 的独立桌面恢复实测，空白画面不代替准入。[独立 SDK 签名包](cef-linux-signed-runs.md#linux-sdk-host)的[首次实机运行](cef-linux-signed-runs.md#linux-sdk-2)已核实真实插件握手、资料锁及三种退出路径，宿主丢失后须在[原主窗显式重开](cef-linux-signed-runs.md#linux-sdk-recovery)。[内核命名空间亲缘](cef-linux-signed-runs.md#linux-sdk-nsfs)与现有权限拒绝分别记录。[SDK 无窗口对照](cef-linux-signed-runs.md#linux-sdk-3)初始化后 GPU 多次退出，未得首帧。[X11 原主窗恢复](cef-linux-signed-runs.md#linux-sdk-4)通过，[CPU 版已读到三次白帧](cef-linux-signed-runs.md#linux-sdk-5)，强退桌面前的一次启动被拒。[单显示器六次启动及两种显式恢复](cef-linux-signed-runs.md#linux-sdk-6)通过，继续[限制 zygote 创建命名空间](cef-linux-signed-runs.md#linux-osr-fork)。补充[同一个桌面程序和同一份 Core 资料的签名插件升级与回退启动](cef-linux-signed-runs.md#linux-sdk-switch)及[CEF 单独丢失的观察](cef-linux-signed-runs.md#linux-sdk-child)。[CPU 插件不再需要第二个 X 服务，并独立核对两个 Linux 桌面](cef-linux-signed-runs.md#linux-sdk-seats)。[TC-BV2-SDK-001](cef-linux-signed-runs.md#linux-native-sdk)单列复核签名 SDK、[同窗正常重开](cef-linux-signed-runs.md#linux-sdk-cycle)与[冷升级实测](cef-linux-signed-runs.md#linux-switch-2)，普通准入仍必需。签名原型的真实运行与[Native 回执复核](cef-linux-observations.md#linux-native-cases)分别记录。
- **新增步骤与通过条件**　启动签名应用，合成站首帧和 JS 标记匹配。逐类采沙箱、句柄、环境与子进程；沙箱不足时零请求。强停 Core、慢启动及连续退出后无所属残留，无关进程存活。

- **Windows 控制窗实测**　同一 QA 构建初次因 Windows 信任失败在 bootstrap 退出。改为在每次物化的独立运行树启动，用户批准的临时信任条件下，实测主窗、入口 DLL 与空白页。默认 NetworkService 为无沙箱的中完整性令牌，已在加载 fixture 前拒绝，Job 清空，原件复验和卸载通过，证书库已恢复。随后两次均在空白页前返回 ERR_ABORTED。新 Job 观察器记录 15 个子进程以 0xC0000135 退出，CEF 日志确认其中 5 次为 GPU。已验证 11 个运行文件的精确 SID 只读执行权限。查明官方启动器改变工作目录，客户端实际使用的 profile 与预置网络策略分离，NetworkService 仍为 none。44 项 Windows Python 测试通过；两轮证书、进程和临时安装均已清理。详见[控制窗与沙箱记录](cef-windows-observations.md)。此结果未通过 02B，不能用于 02E 签收。

- **修正后实测**　[直接启动](cef-windows-observations.md#corrected-profile-and-network-fallback)确认预置与实际 profile 一致，已请求网络沙箱。真实 NetworkService 重启后使用 none，8 次子进程退出码为 `0xC0000135`。未发送 fixture，7 个临时容器状态和 74 项用户根证书集合已复原。另在普通 AppContainer 和 LPAC 分别运行[四组无网络加载器对照](cef-windows-observations.md#windows-loader-controls)，8/8 通过，区分目录不可访问与相邻 DLL 不可读。68 项 Windows Python 检查通过。仅限诊断，CEF 根因及 02B 仍待验证。

- **进程历史与启动线程**　修正替换进程能掩盖低隔离启动的验证缺口，三个时点核对 Job 与进程清单。增加仅限本轮受控进程的只读线程访问观测。80 项 Windows 测试和 8/8 组独立加载器对照通过，[记录包含此前未采到和权限拒绝的样本](cef-windows-observations.md#early-child-checks-and-thread-observations)。CEF 真实启动线程及网络沙箱仍待实测。

- **小型宿主原生复验**　[实际安装运行](cef-windows-observations.md#small-host-and-early-loader-failures)确认小型宿主与独立 browser 进程，网络服务回落为无沙箱，12 个不同进程返回 `0xC0000135`，其中已确认 GPU、存储服务和 renderer。未放行测试页。3 个剩余 Job 进程清零，7 个容器状态、76 项当前用户根证书及安装目录均已核实恢复。新增限时只读线程复查，84 项 Windows 测试及 8 组独立加载器对照通过。两种启动方式均未满足隔离门槛，不能决定正式进程拓扑。

- **预建容器对照**　`66ec49024` 增加独立的 `registered-deny` 模式。第一次等待确认超时后撤回，复验已收到用户的安装和删除确认。[Windows 实测](cef-windows-observations.md#signed-pre-registered-run-on-windows-2026-12-28)记录两个网络服务进程均为预期 SID、LPAC 和低完整性，首个异常退出。另有 9 个进程返回 `0xC0000135`，两次渲染和一次存储线程复查拒绝代码读取执行。未识别进程触发停止，未加载测试页。76 项用户根证书、容器、临时安装与进程均已核对恢复。02B 和 G-CEF-01 仍未通过。

- **安装文件权限对照**　[六组无网络试验](cef-windows-observations.md#windows-installation-capability-comparison-2026-12-29)均符合预期。只给单个包授权时低完整性读执行检查失败。换用 Chromium 的安装文件 capability 后，低完整性检查和带该能力的 LPAC 加载均通过，缺能力的 LPAC 仍被拒绝。原八组及 92 项 Windows 单测通过。共享 capability 会扩大可读公开代码的主体范围，实包应用需另行决策。未改签名启动条件，未解除 02B 或 G-CEF-01。

- **安装文件权限实包复验**　`0c4e1c249` 在本次单独授权的一份副本上完成[签名实测](cef-windows-observations.md#signed-installation-copy-on-windows-2026-12-29)。GPU 和存储服务启动线程读执行通过，短暂观测中未再出现 `0xC0000135`。三个网络服务均为预期 SID、LPAC、低完整性且具备安装权限，但其中两个以 `0x80000003` 退出。未核准 utility 导致测试页前安全停止。进程、容器、证书和安装目录全部恢复，99 项 Windows 单测通过。仍须定位网络服务异常并核实全部启动角色，02B 未通过。

- **失败诊断**　按进程独立记录失败现场，先核对 Job 归属再读取进程信息。已对照固定版 Chromium 服务注册表，增加 26 个拒绝项的精确分类。MSVC 编译、2 个 CTest、104 个 Windows Python 检查及 14 个无网络对照通过，[回执](cef-windows-observations.md#preserving-failed-launch-evidence-on-windows-2026-12-29)保留历史失败。新分类尚未用于签名启动，不能追溯推断旧未知服务。02B 仍未通过。

- **网络服务阶段标记**　固定版 Chromium 在创建主任务执行器、建立子进程 I/O 线程时有两个可观测标记。仅针对已核验的本次 Job 网络进程做有限只读采样，不保存线程名，不参与放行。110 项 Python 测试、额外 3 次无网络子进程读取及 14 项加载器对照通过。[结果](cef-windows-observations.md#network-startup-markers-on-windows-2026-12-29)仅证明观察器可用，真实故障位置与 02B 仍待核验。

- **Windows 进程回收**　监督者现在同时等作业清空和原进程句柄退出。原实现三次强停都曾在退出码就绪前返回。修正后正常关闭、强停、宿主丢失和监督者丢失的 [12 轮惰性进程对照](cef-windows-observations.md#windows-job-lifetime-controls-2026-12-29) 全部通过，独立同名进程正常退出。原 110 项及新增 3 项 Windows 测试通过。历史候选的 44 份输入中仅控制端 `win_process.py` 已变化，未重签、未启动 CEF、未改权限或信任。真实引擎和 02B 门槛仍待验证。

- **历史收据复核**　[Windows 离线复核](g-cef-01-review.md#historical-lifecycle-audit-on-2026-12-29)已检查 12 个目录和 30 份文件。41 个计划项中只有 8 份引擎收据，均失败且未放行测试页。75 项离线单测通过，现有候选构建输入未变。真实网络服务启动、沙箱和完整关闭均未证实。继续暂停需临时信任的验证，02B 与 G-CEF-01 仍未通过。

- **02A 与 02B 离线补证**　[控制器时限和安装记录](g-cef-01-review.md#offline-control-and-installation-review-on-2026-12-29)已复核。控制器在消费心跳前检查 3 秒边界，在放行和关闭各阶段检查 25 秒总期限。历史安装与更新 7 组中 5 组在已记录范围内一致，2 组证据不足。104 项离线单测通过。未运行引擎或安装，真实故障位置未定。

- **Linux X11 第一轮控制**　[小型 host 与直接入口](cef-linux-observations.md#linux-signed-x11)均完成认证、初始化、空白事件和关闭。五项启动丢失对照无残留。观察器未能独立证实窗口像素或各 Chromium 角色，未放行固定页面，整轮退出码为 1。保留失败和 42 项离线单测，02B 未通过。

- **Linux 观测器复核**　[三种显示路径与退出矩阵](cef-linux-observations.md#linux-control-matrix)区分进程标题和 argv，核对额外显示服务归属。两入口合计 18 项中断和正常退出对照。可按独立摘要离线复核完整回执。56 项单测与显示环境自检通过，不追认旧记录，真实 CEF 复跑另计。

- **Linux QA 签名矩阵**　[按 188 个输入和 33 份文件独立复核](cef-linux-observations.md#linux-matrix-default)。两入口在 X11 与 XWayland 均有归属相符的空白窗口，Wayland 无独立画面且关闭缺回执。18 项监督实测通过，网络服务实际为 none，GPU 和 zygote 同样不满足条件。六组均拒绝夹具，02B 仍未通过。

- **Linux 网络策略对照**　[固定版 CEF 请求网络沙箱、调用过滤和文件允许列表](cef-linux-observations.md#linux-network-request)。18 次网络采样全部从 none 变为 network，过滤器由 1 增至 2，但 PID、用户和网络命名空间均未分离。GPU、zygote、未分类子进程及 Wayland 关闭问题仍在。191 个输入、33 个文件已复核，签名包生命周期与 18 项监督通过，六组均未放行，02B 仍未通过。

- **Linux 原生 Wayland 退出**　[单个 CEF Views 窗口对照](cef-linux-observations.md#linux-wayland-views)两入口均收到停机回执，六条通路退出后无残留。三条通路没有可信空白帧，网络、GPU、zygote 及未分类进程仍拒绝放行。监督 17/18，直连入口的父进程死亡信号未确认。保留失败，不以进程清空替代信号证据。

- **Linux GPU 策略对照**　[早启 GPU 沙箱并要求线程冲突失败](cef-linux-observations.md#linux-gpu-early)。17 条有效 GPU 记录和 18 条网络服务记录均比外层多一层过滤，三种命名空间仍共享。缺失的一次 GPU 观测、32 条只有 broker 提示的未知记录及 zygote 排除均未放宽。196 个输入、33 份文件独立复核通过，签名安装生命周期和 18 项监督通过，六条通路仍拒绝夹具。

- **Linux Wayland 独立观测**　[Weston 14 临时合成器与对照](cef-linux-observations.md#linux-weston-witness)确认两入口的进程、启动时刻与缓冲区归属。纯白和单像素差异对照均能区分，真实候选两入口都未通过纯白比较。202 个输入、33 份文件复核一致，18/18 监督和签名安装生命周期通过，仍未放行固定页面。

- **Linux 监督及画面对照**　[新增 4 项暂停入口后终止控制端的对照](cef-linux-observations.md#linux-stopped-owner)，保留原 18 项。Wayland 增加非白字节分布与边界核对，不记录画面原文。签名包整组待复核，不追认此前缺失的父进程信号。

- **Linux 构建输入和启动授权**　[同步实际 Rust 测试编译输入、采样历史及发送先后](cef-linux-observations.md#linux-compiled-inputs)。旧副本与当前 Core 有差异，旧回执仅证明原安装器。构建前后及卸载后核对源码，拒绝其他检出的绝对依赖。放行前与离线复核使用同一组归属和时限条件。合并后的签名矩阵待最后统一验证。

- **Linux 库映射及线程**　[按角色核对系统库及每条线程的保护状态](cef-linux-observations.md#linux-task-observer)，保留未知映射和线程缺口。实测包清单与 Debian 接收端清单分别核对。已补相应拒绝用例，最终签名包实测待执行。

- **Linux 双入口协议与窗口**　[宿主和客户端共同限制消息顺序](cef-linux-observations.md#linux-views-order)，要求三次严格配对的心跳及控制端单独批准。Wayland 采用无边框对照并核对完整视图尺寸。已构建隔离候选 `ffbe56073bc6634e994d` 与两版一次性 QA 签名包，未新增产品入口，实际启动与验收留待最后统一执行。

- **Linux 只读安装副本**　[单一受保护 zygote 对照](cef-linux-observations.md#linux-protected-launch)要求 GPU 与网络服务分别在独立的用户和网络命名空间内直接启动。两次构建得到相同清单。TC-BV2-011 同时核对三次观测中的进程树、服务分离、命名空间归属以及现有权限和过滤条件。[回环流量阳性对照与零收发检查](cef-linux-observations.md#linux-traffic-proof)及 [Alloy 请求上下文核对](cef-linux-observations.md#linux-request-guard)已加入 TC-BV2-011。[分阶段心跳复核](cef-linux-observations.md#linux-heartbeat-phases)通过。[签名实测](cef-linux-observations.md#linux-signed-alloy-12)六个入口各有三次有效守卫应答，均未放行。两个 X11 入口均测得 44 个回环包，[本地解析与桌面扩展隔离](cef-linux-observations.md#linux-sealed-profile)后，[签名复测](cef-linux-observations.md#linux-signed-13)六组回环收发均为零，26 项故障对照通过，窗口均拒绝。新候选在客户端声明图形库依赖、两个入口检查只读挂载和运行文件，[实测六组拒绝，26 项中断及跨版本替换回退通过](cef-linux-observations.md#linux-signed-15)。[独立内核对照](cef-linux-observations.md#linux-kernel-scope)现核对 PID 深度、init 身份和每次提前退出。[图形策略校准](cef-linux-observations.md#linux-mapping-controls)在修正自检前置后通过。[核对用户命名空间内外身份](cef-linux-observations.md#linux-user-map)已补入三次采样。[无显卡离线图形对照](cef-linux-observations.md#linux-cpu-renderer)已完成两次复现构建，仅限固定 QA 文档。GPU 与网络服务已分离用户及网络命名空间，仍与控制端共享 PID 命名空间，进程代理归属、通用 zygote 能力和过滤器仍未达标，02B 不签收。

<a id="task-02c"></a>
### TASK-02C　画面呈现与真实输入

- **平台 / QA**　前置 02B　｜　AC-02 → V-04　｜　风险 R-07
- **实施与交付**　M/surface、拟增 API 窗口协议与 qa_ui_auto 原生探针。按设计 §4 先用 C 打通引擎，再验证 B1（沿用 RDP 模块的令牌 WebSocket + canvas 模式，测 1080p/4K 的拷贝、带宽、延迟与 CEF IME 接入）；B1 未达标时做 B2 与 A 的原型，B2 的 Core 端改动只进原型分支。关联实际画面、输入序号、层级和 owner。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-004、TC-BROWSER-011、TC-BROWSER-072。拟补 `TC-BV2-012`（N，`TC-BV2-012-surface-input.testcase.yaml`）。
- **新增步骤与通过条件**　跨 DPI 拖窗、遮挡、系统输入中文、点击下拉、移交中断、GPU 丢失和慢消费者。核对 OS 图像、事件归属和焦点，旧端零点击，缓冲释放。分显示后端留证。

<a id="task-02d"></a>
### TASK-02D　隔离、路由与存储验证

- **安全 / 网络**　前置 02B、01H　｜　AC-02 → V-04　｜　风险 R-08、R-12
- **实施与交付**　M/cef、P/retained_data.rs、R/backup/plugins/、受控网络夹具。验证 callback、根目录、无痕、代理（含经 01H 转发器的账号认证 HTTP 与 SOCKS5、QUIC/WebRTC 旁路）、下载和归档分类是否可落地。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-020、TC-BROWSER-036、TC-BROWSER-041。拟补 `TC-BV2-013`（N，`TC-BV2-013-boundary-probe.testcase.yaml`）。
- **新增步骤与通过条件**　两个 context 同站读写和一次性导出，跨身份无回显。全局开启仍直连，认证失败不直连，原响应计数一。植入缓存与秘密标记，核查在线/离线归档不含它们。

<a id="task-02e"></a>
### TASK-02E　G-CEF-01 比较与选型

- **架构 / QA**　前置 02C、02D　｜　AC-02 → V-04　｜　风险 R-07、R-09
- **实施与交付**　QA/ci/ 和原生采集器。按 §4.2 记录目标、候选、被排除原因、预算和原始指标，签收最小平台/接口合同。按设计 §4.1 的 8 条通过条件逐平台填写判定表；提出性能阈值并取得用户批准；写明呈现选型（决定 03E 做或 SKIPPED）。评审记录落在 `docs-feature/tao-browser-v2/g-cef-01-review.md`。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-077、TC-WS-070。拟补 `TC-BV2-014`（N，`TC-BV2-014-poc-budget.testcase.yaml`）。
- **新增步骤与通过条件**　同机器比较未安装、未用、冷热打开、隐藏及长稳工作负载，逐次保留失败和延迟。与非浏览器模块并用，实测回收与内存。缺证据目标保持 BLOCKED。
- **通过条件**　`windows-x86_64` 全部通过且性能阈值已获批准，其余平台各有 PASS 或 BLOCKED 结论。否则按设计 §4.1「不通过时」处理，03A 保持不可认领。

## 03 · 插件基础与设置集成

<a id="task-03a"></a>
### TASK-03A　插件身份、清单与目录兼容

- **模块 API / 发布**　前置 02E　｜　AC-03 → V-05、V-15　｜　风险 R-10
- **实施与交付**　M/module.json、Cargo.toml、API metadata.rs、P/verify/catalog.rs、download/catalog.rs、compose-modules-manifest.mjs。实现签名版本兼容矩阵和安装期权限核对。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-MODULES-045、TC-MODULES-042。拟补 `TC-BV2-015`（N，`TC-BV2-015-catalog-compat.testcase.yaml`）。
- **新增步骤与通过条件**　旧、最低支持、当前 Core 分别刷新目录并更新无关模块。浏览器仅支持版显式安装；未知权限、旧 sequence、越权离线包拒绝。验证旧客户端可持续取目录。

<a id="task-03b"></a>
### TASK-03B　受限服务与消息协议

- **Core API / 安全**　前置 03A　｜　AC-03 → V-05、V-07　｜　风险 R-11
- **实施与交付**　API services/、taomni-plugin-services/src/policy.rs、R/commands/plugin.rs、P/dispatch.rs、host/pump.rs。握手协商、敏感命令专用入口、撤权、事件补帧及幂等取消。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-053、TC-BROWSER-054、TC-MODULES-056。拟补 `TC-BV2-016`（N，`TC-BV2-016-scoped-service.testcase.yaml`）。
- **新增步骤与通过条件**　验证正常调用，再切换窗口与授权，旧请求、其他身份、通用 invoke、未知服务和错误键均拒绝。授权只消费一次。断开重连无命令重播，MFA/VNC 不退化。

<a id="task-03c"></a>
### TASK-03C　生命周期与可信 surface

- **模块运行时**　前置 03B（02E 选定 B2 时另加 03E）　｜　AC-03 → V-05、V-06　｜　风险 R-06
- **实施与交付**　P/runtime.rs、stopping.rs、host/supervision.rs、M/host、M/surface、插件窗口协议。实现 §5.2、单一 owner、事件恢复、确认终止。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-MODULES-010、TC-MODULES-053、TC-BROWSER-017。拟补 `TC-BV2-017`（B+N，`TC-BV2-017-host-lifecycle.testcase.yaml`）。
- **新增步骤与通过条件**　安装启用、拒绝关闭、移交失败、失联、显式重试、禁用、升级、卸载重装。监控心跳和所有子进程，崩溃空白恢复，未确认回收不删数据，其他模块继续工作。

<a id="task-03d"></a>
### TASK-03D　可信 renderer 与设置双入口

- **插件 UI / Core 宿主**　前置 03C、01G　｜　AC-03 → V-05、V-13　｜　风险 R-19
- **实施与交付**　M/frontend、src/lib/pluginFrontendHost.ts、SettingsPanelView.tsx、settingsSearch.ts。按 §3.3 挂载六组、翻译、菜单和版本化锚点，禁用时撤注册。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-063、TC-MODULES-016、TC-MODULES-017、TC-UIC-DLG-browser-search-template。拟补 `TC-BV2-018`（B+N，`TC-BV2-018-settings-plugin.testcase.yaml`）。
- **新增步骤与通过条件**　插件停用搜索无空分组；启用后从 Settings 与插件跳到同一身份、锚点和草稿。中英文搜索、分离窗、字号主题、加载失败和重试。停用后取消未提交动作，Core 三项仍可用，重启不自动联网。

<a id="task-03e"></a>
### TASK-03E　（条件）Core 原生画面呈现端

- **Core 平台**　前置 02E、03B　｜　AC-03 → V-04、V-06　｜　风险 R-07
- **触发条件**　仅当 02E 选定 B2，或选定的 A 方案需要 Core 创建子窗口。否则标 SKIPPED，03C 不依赖本卡。
- **实施与交付**　`R/plugin/surface/`（拟建）、`R/windowing/`、API services 中的通用 surface 契约：create、resize、visibility、dispose、frame-ready、input 为类型化消息，绑定 slug、hostInstance、generation、windowLabel、surfaceId。Core 不链接 CEF，接口不含 CEF 专用语义。处理可信弹窗与菜单的层级。需要先发兼容 Core，清单使用 `minCoreVersion`，并遵守设计 §7.1 的目录兼容。
- **qa-ui-auto 覆盖增强**　承接 TC-WS-070、TC-MODULES-053。拟补 `TC-BV2-032`（N，`TC-BV2-032-core-surface.testcase.yaml`）。
- **新增步骤与通过条件**　旧实例、错误窗口和异常尺寸被拒绝；遮挡、隐藏、移窗和 host 崩溃后 surface 正确隐藏或释放；非浏览器模块与未装插件的 Core 行为不变。

## 05 · 身份、网络和数据

<a id="task-05a"></a>
### TASK-05A　独立身份与无痕上下文

- **兼容增补**　按 TASK-C01、04、05 分配身份根目录和无痕、诊断临时租约。恢复跨越资料代次后重新复核网络，保留本机沙箱偏好。验证 COMPAT-001、006、007、011、013。

- **插件存储**　前置 03C　｜　AC-05 → V-08、V-10　｜　风险 R-12
- **实施与交付**　M/profiles、M/cef、P/host/profile.rs、R/backup/plugins/。绑定独占 root、隔离上下文和备份分类，先排除私有数据再创建真实 profile。身份规则（模块、精确主机、子域名）复用 `taomni-browser-routing` 的 `RouteSelector`/`RouteRule`，供 04D 选身份；旧规则数据不导入。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-040、TC-BROWSER-041、TC-BROWSER-050、TC-BROWSER-058。拟补 `TC-BV2-019`（N，`TC-BV2-019-identity-context.testcase.yaml`）。
- **新增步骤与通过条件**　两普通两临时身份并发写 Cookie、worker、IndexedDB、站点权限。移窗、锁定、二实例争用、清除中断、崩溃重启，验证独占写者、临时会话无继承、他人数据未动。

<a id="task-05b"></a>
### TASK-05B　服务端出口与默认直连

- **兼容增补**　按 TASK-C02、03 在实际连接处执行目的地址策略。分别观察直接连接、固定代理、认证转发、WebRTC 和 HTTP/3。COMPAT-002～004 同时要求拒绝和正向数据证据。

- **网络 / 插件**　前置 05A、01B、01H　｜　AC-05 → V-09、V-14　｜　风险 R-08
- **实施与交付**　R/proxy/、API services/、M/network。实现 none/app/custom、实际出口确认、DNS/长连接约束和变更屏障；认证代理经 01H 的转发 crate 接入。本卡用受控测试入口注入身份和代理配置，不要求 05C、05D 的界面已完成。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-006、TC-BROWSER-020、TC-BROWSER-046、TC-BROWSER-073、TC-BROWSER-074、TC-BROWSER-075、TC-BROWSER-076。拟补 `TC-BV2-020`（N，`TC-BV2-020-egress-default.testcase.yaml`）。
- **新增步骤与通过条件**　应用已开且系统/环境设诱导代理，首次打开和新身份仍只直达。依次 app 开/关、custom 会话/手工、坏口令、断网、重定向、worker、下载。对照代理与源站日志，失败无旁路，修复后复试。

<a id="task-05c"></a>
### TASK-05C　Settings 代理编辑和真实生效

- **兼容增补**　按 TASK-C01、02 通过 Core 复用 AppProxyPanel。验证 COMPAT-UI-001、002、TC-BV2-021 以及 COMPAT-001、002 的窗口失效、加密绑定、会话和重置。

- **插件 UI / 网络**　前置 05B、03D　｜　AC-05 → V-09、V-13、V-14　｜　风险 R-08、R-19
- **实施与交付**　M/frontend/settings、共享编辑器、AppProxyPanel.tsx 与 Vault 凭据服务。落实 §5.3 原有选择器、应用提示、独立弹窗、确认、局部重置和保存回执。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-019、TC-BROWSER-061、TC-UIC-DLG-browser-proxy、TC-MODULES-019。拟补 `TC-BV2-021`（B+N，`TC-BV2-021-proxy-editor.testcase.yaml`）。
- **新增步骤与通过条件**　两个入口切换三态，测试手工和会话。无效端口、测试未保存、取消返回焦点、锁定/切身份迟到、冲突重试、重启和重置。检查无明文、全局及其他身份未改、真实请求符合生效出口。

## 04 · 页面与操作

<a id="task-04a"></a>
### TASK-04A　导航、工作区与窗口

- **兼容增补**　按 TASK-C05～07 处理已提交目标、独立工具窗口、右侧停靠原型和相邻源码标签。用 DRAFT-002、COMPAT-008～013 核对真实所有者、回收、强退与签名双版本回退。

- **插件交互**　前置 03D、05B　｜　AC-04 → V-06、V-07　｜　风险 R-07
- **实施与交付**　M/frontend、M/navigation、M/surface。实现地址与搜索、前后退、停止/重载、标签、弹窗、受信层与窗口移交。与 04B、05C 一起验收前仅限受控页面。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-001、TC-BROWSER-002、TC-BROWSER-004、TC-BROWSER-016、TC-BROWSER-022。拟补 `TC-BV2-022`（B+N，`TC-BV2-022-navigation.testcase.yaml`）。
- **新增步骤与通过条件**　合成站 A→慢 B→停止→回退，核对提交来源与可见内容。新窗取消、移交失败、beforeunload 拒绝时原 owner 可用。关闭重开不重复请求或恢复旧网站。

<a id="task-04b"></a>
### TASK-04B　页面权限与安全拒绝

- **兼容增补**　按 TASK-C03、04 分离设备同意、系统拒绝、实时数据通道与 Core 逐次诊断授权。验证 COMPAT-UI-003、004、COMPAT-004～007、011。

- **插件安全**　前置 03B、05B　｜　AC-04 → V-07　｜　风险 R-13
- **实施与交付**　M/policy、M/cef、可信许可 UI。按 §6.2 落实逐回调决策和默认拒绝，覆盖 popup、子帧、后台和 OS 请求。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-025、TC-BROWSER-055、TC-BROWSER-057、TC-BROWSER-062、TC-BROWSER-064、TC-BROWSER-069。拟补 `TC-BV2-023`（N，`TC-BV2-023-site-policy.testcase.yaml`）。
- **新增步骤与通过条件**　发起站点授权后跳转、换身份、撤销或关闭，旧批准无效。真实 TLS、外部协议接收器、受限本机地址、文件选择和 OS 拒绝均无额外副作用；正常一次性许可可用。

<a id="task-04c"></a>
### TASK-04C　系统键盘、焦点与可访问性

- **兼容增补**　按 TASK-C05～07 实现页面局部按键、检查元素和双视图查找、复制与关闭。验证 COMPAT-UI-005、006、COMPAT-008～011。分别记录系统投递、输入法、工具焦点、菜单与退出结果。

- **插件 UI / 平台**　前置 04A、04B、05C　｜　AC-04 → V-06、V-13　｜　风险 R-07
- **实施与交付**　M/frontend、窗口输入适配、src/lib/nativeAppMenu.ts、QA/fixtures/ui-contract-registry.yaml。登记命令归属、IME、焦点释放和可信覆盖层。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-011、TC-BROWSER-067、TC-BROWSER-068、TC-BROWSER-072。拟补 `TC-BV2-024`（B+N，`TC-BV2-024-keyboard.testcase.yaml`）。
- **新增步骤与通过条件**　在网页、地址栏、弹窗和终端间切换，逐平台验证 Mod+W/F、组词 Esc、焦点返回、菜单不重复、终端 Ctrl+C、macOS 红绿灯与 ⌘Q。窄窗两主题字号端点仍可操作。

<a id="task-04d"></a>
### TASK-04D　链接交给插件打开

- **Core / 插件**　前置 01G、04A、04B、05B　｜　AC-04 → V-06、V-16　｜　风险 R-11、R-15
- **实施与交付**　按设计 §5.4 与 §3.4。Core 链接服务与 `src/lib/pluginFrontendHost.ts::openBrowserLink`、`R/commands/plugin.rs` 专用入口、`R/plugin/dispatch.rs`、`M/module.json` 的 `links/open` 命令、`M/host`、`M/frontend`。启用链接偏好的 `plugin` 选项和 `ask` 对话框中的插件打开。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-009、TC-BROWSER-012。拟补 `TC-BV2-031`（B+N，`TC-BV2-031-link-handoff.testcase.yaml`）。
- **新增步骤与通过条件**　从终端、签名 Mail、Notes、保存的 Browser 会话、快速连接和工作区面板触发；覆盖 `ask/system/plugin` 与插件未装、停用、损坏、启动超时。重复 requestId 只开一次；过期、伪造窗口、源窗口关闭、renderer 直接调用 `links/open` 均被拒绝；失败不自动转系统浏览器；URL 不进日志与恢复状态；先显示身份与出口再加载。

## 05 · 身份、网络和数据

<a id="task-05d"></a>
### TASK-05D　网页下载与跨重启恢复

- **插件下载**　前置 04A、04B、05C　｜　AC-05 → V-09　｜　风险 R-14
- **实施与交付**　M/download、M/frontend/downloads 和用户选址服务。实现 §6.2 两类任务、保存冲突、分片 journal、重启与发布前验证。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-013、TC-BROWSER-036、TC-BROWSER-037、TC-BROWSER-038、TC-BROWSER-039、TC-BROWSER-052、TC-BROWSER-078。拟补 `TC-BV2-025`（N，`TC-BV2-025-download-recovery.testcase.yaml`）。
- **新增步骤与通过条件**　POST/鉴权/一次性响应只请求一次。安全 GET 切窗不中断，取消断流；重启遇 206/200/416、错误范围、摘要变更、磁盘满及目标被替换，检查字节、原件、另存和重试结果。

<a id="task-05e"></a>
### TASK-05E　数据、清除与备份恢复

- **插件数据 / Core 备份**　前置 05A、04A、04B、05D　｜　AC-05 → V-08、V-10　｜　风险 R-12
- **实施与交付**　M/storage、M/frontend、P/retained_data.rs、R/backup/plugins/。实现书签、历史、恢复选择、清除、在线/离线分类与版本化导出。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-010、TC-BROWSER-048、TC-BROWSER-049、TC-BROWSER-058、TC-BROWSER-059、TC-MODULES-010。拟补 `TC-BV2-026`（N，`TC-BV2-026-data-roundtrip.testcase.yaml`）。
- **新增步骤与通过条件**　增删书签、选入历史、取消清除再重试。超量缓存、链接、锁定、禁用、卸载留存后备份恢复。核对归档白名单及实际 UI，临时标记零泄漏，用户下载成品保留。

## 06 · Agent 边界

<a id="task-06a"></a>
### TASK-06A　Agent 缺省关闭

- **平台 / 安全**　前置 03B　｜　AC-06 → V-11　｜　风险 R-16
- **实施与交付**　R/agent/、windowing/pending_approvals 与模块能力注册。未接入时无浏览器权限和控制端口，不使用旧移动授权。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-033、TC-BROWSER-054。拟补 `TC-BV2-027`（B+N，`TC-BV2-027-agent-off.testcase.yaml`）。
- **新增步骤与通过条件**　未装、禁用、缺公共服务、平台断连分别请求动作，显示不可用，页面、进程、系统接收器均无副作用；Core 与其他模块不受影响（插件内手动浏览在 07B 联合复验）。

<a id="task-06b"></a>
### TASK-06B　Agent 有限会话与审批

- **Agent / 插件**　前置 06A、04B、05E　｜　AC-06 → V-11　｜　风险 R-16
- **实施与交付**　公共平台契约可用并批准接入后才开始。实现 §6.2 按动作授权、审批复核、取消、审计及明确的外部结果。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-025、TC-BROWSER-054。拟补 `TC-BV2-028`（N，`TC-BV2-028-agent-grant.testcase.yaml`）。
- **新增步骤与通过条件**　合成页诱导、跨站、并发审批、撤权、超时、关闭、host 丢失。隔离动作接收器仅收到获批动作一次，提交后取消不谎报撤回，日志脱敏。延期时标 UNRUN，不继承 06A 的结果。

## 07 · 交付与回归

<a id="task-07a"></a>
### TASK-07A　安全升级与回退

- **发布 / 数据**　前置 03A、05E　｜　AC-07 → V-05、V-10、V-15　｜　风险 R-10、R-17
- **实施与交付**　P/installation.rs、install.rs、M/packaging、迁移 journal 与受信目录。区分签名、数据兼容及安全失效，演练独立修复。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-MODULES-042、TC-MODULES-045。拟补 `TC-BV2-029`（N，`TC-BV2-029-update-policy.testcase.yaml`）。
- **新增步骤与通过条件**　升级中断、首次启动失败、七天内兼容回滚、过期、失效旧版本和离线重装。核对 active、数据世代、旧目录可达和未受影响的模块；修复后恢复可用。

<a id="task-07b"></a>
### TASK-07B　发布矩阵、预算和最终验收

- **发行 / QA**　前置 01G、02E、04C、04D、05D、05E、06A、07A　｜　AC-07 → V-12、V-15　｜　风险 R-09、R-17、R-18
- **实施与交付**　单/批/联合发布工作流、QA/ci、签名归档和证据索引。首发启用 Agent 时再依赖 06B。复核全部子任务的覆盖增量。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-MODULES-007、TC-MODULES-016、TC-MODULES-017、TC-BROWSER-008。拟补 `TC-BV2-030`（B+N，`TC-BV2-030-release-matrix.testcase.yaml`）。
- **新增步骤与通过条件**　同 SHA 运行 core-only/full，安装实际签名包，验证无自动安装、更新、卸载、预算与平台输入；插件启用而 Agent 关闭时，日常手动浏览正常。增加缺签名、错 digest、旧回执及漏选检查。核实 UI、内容、进程和目录副作用，未测项不能签收。

<a id="risk-register"></a>
## 附录 A · 风险登记与关闭条件

初稿任务卡引用过一组 `P0～P3` 评审编号，对应记录没有随提交入库，无法核对。本表按设计与任务内容重新归纳并编号，替代原编号，不代表与原评审条目一一对应。

| 风险 | 内容 | 关闭条件 | 任务 |
|---|---|---|---|
| R-01 | 拆除误伤共享能力（文件、协议、模块、退出与授权） | 00A 台账完整；01G 的 Core-only 回归与相邻用例通过 | 00A、01A、01G |
| R-02 | 用户数据丢失或静默失效（旧目录、Browser 会话、链接偏好、旧备份） | 升级前后数据核对一致；未授权删除为零；发行说明就绪 | 00A、01D、01E |
| R-03 | 本地预览隔离放宽或草稿丢失 | 零出网、越权拒绝和草稿保护用例三端通过 | 01C、01D、01F |
| R-04 | 拆除中间态破坏旧浏览器与应用代理的联动 | Phase 0 整体合回；01G 前 TC-BROWSER-046 保持通过 | 01B、01G |
| R-05 | CEF 供应链、签名包与原子安装 | 缺件、篡改、错架构、空间不足均拒绝且旧版保留 | 02A |
| R-06 | 沙箱失效或进程残留 | 各角色沙箱实测；强停与崩溃后零残留 | 02B、03C |
| R-07 | 画面嵌入、输入或 IME 在某平台不可行 | G-CEF-01 逐平台判定；系统级输入用例通过 | 02C、02E、03E、04A、04C |
| R-08 | 出口泄漏或认证代理不可用 | 各代理与源站记录器证明默认直连、失败零请求、认证可用 | 01H、02D、05B、05C |
| R-09 | 性能预算未知或超标 | 阈值经用户批准；独立样本复验达标 | 02E、07B |
| R-10 | 新目录条目让旧客户端整份目录失效 | 旧版、最低支持版、当前版回放通过后才投放 | 03A、07A |
| R-11 | 插件服务授权越权、重放或经通用调用透传 | 旧实例、伪造窗口、通用 invoke 均拒绝；授权单次消费 | 03B、04D |
| R-12 | 身份串用或私有数据进入通用备份 | 跨身份无回显；归档核对无 Cookie、凭据和缓存 | 02D、05A、05E |
| R-13 | 页面权限被默认放行 | 逐回调默认拒绝；过期批准无效 | 04B |
| R-14 | 下载重发、覆盖用户文件或错误续传 | 一次性响应只请求一次；异常续传不盲追加 | 05D |
| R-15 | 链接打开错窗口、重复或静默改走系统浏览器 | 每次触发恰好一个可见结果；失败无回退 | 01E、04D |
| R-16 | Agent 能力默认开放或超范围 | 未接入时无端口无权限；接入后逐动作授权并可撤销 | 06A、06B |
| R-17 | 升级、回退或安全更新使用户停在不可用状态 | 中断、回滚、失效版本演练通过 | 07A、07B |
| R-18 | 旧断言被削弱或验收缺少真实证据 | 断言台账逐项有去向；匹配 SHA 的回执齐全 | 00B、07B |
| R-19 | 设置双入口互相覆盖草稿或留下失效入口 | 双入口同一草稿；停用后无空分组和悬挂订阅 | 03D、05C |
