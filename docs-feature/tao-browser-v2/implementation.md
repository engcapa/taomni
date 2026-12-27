# Browser V2 实施计划与 qa-ui-auto 任务卡

[回到设计](../tao-browser-v2-design.md) · [Settings v1](settings-v1.drawio.png)

**状态为 PLANNED / UNRUN。** 这是产品开发和验证的交接清单。以下是职责分工，未指派具体开发者。按依赖而非数字顺序执行。数字前两位对应原父任务与 AC，V 编号限于 Browser V2。引用评审编号表示待解决的风险，只有实际验收才能关闭。

## 开始前

- 必读 [AGENTS.md](../../AGENTS.md)、[设计 §1～9](../tao-browser-v2-design.md)、[qa-ui-auto](../../.agents/skills/qa-ui-auto/SKILL.md) 和[既有行为保护](../../.agents/skills/qa-ui-auto/references/regression-protection.md)。开始时对照实际 HEAD 和未提交变化。R 为 `src-tauri/src/`，P 为其 plugin 子目录，M 为拟新增 `src-tauri/plugins/tao-browser/`，API 为 `src-tauri/crates/taomni-plugin-api/`，QA 为 `qa-ui-auto-tests/`。M 下路径是职责划分建议。
- 每项由该任务实施者补充或增强 qa-ui-auto 可执行案例，QA 负责人审查**原断言 → 保留/变更原因 → 新增负例或恢复断言 → 可区分的结果 → 实际证据**。增加覆盖按独立风险场景计，不能只统计用例数。未覆盖的关键分支必须补齐，已有等价案例优先在原 ID 增强，不重复建档。没有产品变化的基线任务交付可复用的基线、差异清单和待补用例，后续实际变更同批落 YAML。
- 先做 00A，00B 与 01A、02A 可并行。01G 是 Core-only 独立出口；02E 是正式插件开发入口。02 阶段基于隔离候选构建和真实签名，不向用户投放。03A～C 建通用能力，03D 和 05A 并行，05B 先通过受控站点与签名 host 验证安全出口，04A/B 在受控环境与 05C 并行，之后做 04C、05D/E。06A 可提前并行。06B 不满足依赖时保持关闭。07A/B 负责实际回滚、发布与最终组合。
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

## 任务索引

| 父任务 | 子任务 | 对应验收 | 目标验证 |
|---|---|---|---|
| TASK-00 基线与回归保护 | [00A](#task-00a)、[00B](#task-00b) | AC-00 | V-00、V-01 |
| TASK-01 Core 解耦和旧链退役 | [01A](#task-01a)、[01B](#task-01b)、[01C](#task-01c)、[01D](#task-01d)、[01E](#task-01e)、[01F](#task-01f)、[01G](#task-01g) | AC-01 | V-00、V-01、V-02、V-03、V-10、V-13、V-14 |
| TASK-02 签名 CEF 原型 | [02A](#task-02a)、[02B](#task-02b)、[02C](#task-02c)、[02D](#task-02d)、[02E](#task-02e) | AC-02 | V-04 |
| TASK-03 插件基础与设置集成 | [03A](#task-03a)、[03B](#task-03b)、[03C](#task-03c)、[03D](#task-03d) | AC-03 | V-05、V-06、V-07、V-13、V-15 |
| TASK-04 页面与操作 | [04A](#task-04a)、[04B](#task-04b)、[04C](#task-04c) | AC-04 | V-06、V-07、V-13 |
| TASK-05 身份、网络和数据 | [05A](#task-05a)、[05B](#task-05b)、[05C](#task-05c)、[05D](#task-05d)、[05E](#task-05e) | AC-05 | V-08、V-09、V-10、V-13、V-14 |
| TASK-06 Agent 边界 | [06A](#task-06a)、[06B](#task-06b) | AC-06 | V-11 |
| TASK-07 交付与回归 | [07A](#task-07a)、[07B](#task-07b) | AC-07 | V-05、V-10、V-12、V-15 |

## 00 · 基线与回归保护

<a id="task-00a"></a>
### TASK-00A　入口、数据与兼容基线

- **Core / QA**　前置 无　｜　AC-00 → V-00　｜　评审 P3-01、P3-02
- **实施与交付**　R/browser/commands.rs、R/commands/mod.rs、scripts/refactor-contracts.mjs。逐个记录 48 条命令的 owner、调用者、权限、存储、替代与拒绝结果，核对候选 slug、历史签名目录及同名残留。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-005、TC-MODULES-045。拟补 `TC-BV2-001`（N，`TC-BV2-001-legacy-inventory.testcase.yaml`）。
- **新增步骤与通过条件**　旧版 QA profile 建普通/临时记录与本地稿件，退出后留存脱敏清单。升级候选重开，旧网站请求为零、未自动安装，旧文件未删。同名目录不得自动认领。

<a id="task-00b"></a>
### TASK-00B　保留行为与旧断言台账

- **QA / 产品**　前置 00A　｜　AC-00 → V-01　｜　评审 P1-01、P3-02
- **实施与交付**　QA/cases、ci/policy.yaml、ci/dependencies.yaml、feature-list.md 与 security_matrix.py。对照 QA/cases 下 70 个 TC-BROWSER 用例逐步核查原断言，列保留、替代、产品确认退役和缺口。旧索引冻结。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-008、TC-FILE-OPEN-005、TC-WS-070。拟补 `TC-BV2-002`（B+N，`TC-BV2-002-retained-flow.testcase.yaml`）。
- **新增步骤与通过条件**　改前执行可比较路径并保存失败。Explorer 打开 HTML、源码编辑、切换文档、取消批量关闭再打开，核对内容、草稿、活动 owner 和磁盘未误写。候选沿相同夹具复测。

## 01 · Core 解耦和旧链退役

<a id="task-01a"></a>
### TASK-01A　Core 授权、退出和锁定

- **Core**　前置 00A　｜　AC-01 → V-03　｜　评审 P0-01
- **实施与交付**　R/browser/commands/origin.rs、runtime/shutdown.rs、vault/commands.rs、update.rs、commands/plugin.rs、useApplicationExit.ts。迁主窗校验和两阶段退出。MFA 与升级仅依赖 Core。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-008、TC-MODULES-042。拟补 `TC-BV2-003`（B+N，`TC-BV2-003-core-exit.testcase.yaml`）。
- **新增步骤与通过条件**　带脏稿分别取消退出、更新、MFA 重启。另一窗口变更后旧批准失效，锁定立即中止敏感操作。拒绝时无落盘，重新保存后只重启一次，插件窗写全局设置失败。

<a id="task-01b"></a>
### TASK-01B　应用代理与其他消费者解耦

- **Core 网络**　前置 01A　｜　AC-01 → V-03、V-14　｜　评审 P0-01、P1-07
- **实施与交付**　R/proxy/mod.rs、proxy/editor/、ApplicationProxySettings.tsx、AppProxyPanel.tsx、useAppProxyLeaveReview.ts。保留会话、手工、测试、写回、凭据回滚，去除 browserStore 与 browser_app_proxy_preflight 依赖。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-019、TC-MODULES-019、TC-FILE-OPEN-038、TC-VOICE-003。拟补 `TC-BV2-004`（B+N，`TC-BV2-004-app-proxy-owner.testcase.yaml`）。
- **新增步骤与通过条件**　无插件新装全局开关关闭。设应用代理并重启，保留配置；模拟写失败、过期草稿、Vault 锁定，旧值未变。验证 Markdown、模块下载及语音各自模式，浏览器未被启动。

<a id="task-01c"></a>
### TASK-01C　独立本地预览与授权

- **Core viewer**　前置 00B　｜　AC-01 → V-01、V-02　｜　评审 P1-02
- **实施与交付**　R/viewer/local_html/、viewer/loopback.rs、src/lib/openFile/localHtml.ts、workspaceOpenService.ts。按 §3.2 落实 grant、只读根、关联集、CSP、撤销及稳定文档引用。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-FILE-OPEN-005、TC-FILE-OPEN-006、TC-FILE-OPEN-023、TC-FILE-OPEN-049。拟补 `TC-BV2-005`（B+N，`TC-BV2-005-local-owner.testcase.yaml`）。
- **新增步骤与通过条件**　从工作区、关联、邮件、临时副本和导出打开 HTML/HTM。CSS/SVG 可见，替换叶文件、越界资源、换窗、过期和快速重开均无串读。只读无保存覆盖，关闭回收，恢复不执行脚本。

<a id="task-01d"></a>
### TASK-01D　本地策略与备份兼容

- **Core 数据**　前置 01C　｜　AC-01 → V-02、V-10　｜　评审 P1-01、P1-03
- **实施与交付**　R/session/db.rs、backup/engine.rs、backup/restore/、src/lib/browser/localHtmlPreferences.ts。迁白名单字段，隔离旧段，保留热备脱敏和 journal，禁止加载在线状态。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-048、TC-BROWSER-049、TC-FILE-OPEN-009。拟补 `TC-BV2-006`（N，`TC-BV2-006-legacy-restore.testcase.yaml`）。
- **新增步骤与通过条件**　旧键、标记冲突、两身份、损坏值、写一半与重复恢复，禁用脚本不得开启。合法混合档恢复无关资料，明文历史或坏摘要零提交。原档未改，新备份无旧敏感行。

<a id="task-01e"></a>
### TASK-01E　链接与旧远控入口

- **Core / 移动端**　前置 01A、01C　｜　AC-01 → V-02、V-03　｜　评审 P1-04
- **实施与交付**　openWebLink.ts、pluginFrontendHost.ts、R/mobile/server.rs、mobile/desktop/、mobile/im_adapter/、mobile-web/src/DesktopView.tsx 与 apiContracts.ts。收敛普通 GET、附件、系统确认，移除旧在线命令与入口。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-009、TC-BROWSER-012、TC-BROWSER-033、TC-MOBILE-020、TC-MOBILE-021。拟补 `TC-BV2-007`（B+N，`TC-BV2-007-link-routing.testcase.yaml`）。
- **新增步骤与通过条件**　从签名 Mail 分离窗、终端、Notes、Notepad、Markdown、工作区触发链接，取消零启动，确认唯一接收。旧 label 重用无效。旧手机端请求与 IM 命令不打开网站，独立屏幕及输入仍按授权工作。

<a id="task-01f"></a>
### TASK-01F　重整 Core Settings 与预览 UI

- **Core UI**　前置 01B、01C、01D、01E　｜　AC-01 → V-01、V-02、V-13　｜　评审 P1-01、P2-03
- **实施与交付**　SettingsPanelView.tsx、settingsSearch.ts、FileOpenSettings.tsx、settingsNavigation.ts、i18n。按 §3.3 改组、搜索、旧深链和重置范围，移除本地 HTML 联网、代理与开发 origin 授权。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-008、TC-BROWSER-070、TC-BROWSER-071、TC-FILE-OPEN-009、TC-FILE-OPEN-010、TC-UIC-DLG-browser-local-proxy。拟补 `TC-BV2-008`（B+N，`TC-BV2-008-settings-core.testcase.yaml`）。
- **新增步骤与通过条件**　用旧 ask 和自定义代理升级，搜索中英文 HTML、代理、链接。旧锚点到正确新组，无空页。启用脚本后远程资源仍零出网，桥消息不自动分派。取消外链、切换应用代理，脏稿不丢。

<a id="task-01g"></a>
### TASK-01G　删除在线运行链并验证 Core-only

- **Core 集成**　前置 01A、01B、01C、01D、01E、01F　｜　AC-01 → V-00、V-01、V-02、V-03、V-13　｜　评审 P0-01、P1-02
- **实施与交付**　R/lib.rs、state/core.rs、windowing/、main.rs、src-tauri/build.rs、capabilities/browser.json、Cargo、src/layouts/main/、stores、stubs、nativeAppMenu.ts。完成 §3.2 收尾与兼容索引。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-008、TC-WS-070、TC-EXPLORER-013。拟补 `TC-BV2-009`（B+N，`TC-BV2-009-core-only.testcase.yaml`）。
- **新增步骤与通过条件**　升级旧 activeSideTab 和分离窗口状态，确认旧 IPC 全部失效、无在线菜单、无 CEF 文件和进程。重开文件、SFTP、终端、截图及模块，验证可交互、加载内容、窗口关闭重开及无运行错误。

## 02 · 签名 CEF 原型

<a id="task-02a"></a>
### TASK-02A　锁定原型供应链和签名包

- **发布 / 平台**　前置 00A　｜　AC-02 → V-04　｜　评审 P0-02、P2-05
- **实施与交付**　拟建 M/packaging/、scripts/plugin-package/、P/verify/archive.rs、单模块与 QA 签名流程。锁定版本、API、资源、许可和可复建输入，完成内层清单与原子物化原型。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-MODULES-006、TC-MODULES-007。拟补 `TC-BV2-010`（N，`TC-BV2-010-signed-runtime.testcase.yaml`）。
- **新增步骤与通过条件**　空 profile 安装匹配包，断网复核实际库路径和资源。缺 Helper、错误架构、链接越界、改动 DLL、空间不足均拒绝且旧版保留。原型包不进入用户目录。

<a id="task-02b"></a>
### TASK-02B　控制端、主循环与沙箱对照

- **平台 / 安全**　前置 02A　｜　AC-02 → V-04　｜　评审 P0-02、P1-05
- **实施与交付**　M/host、M/cef、P/host/containment_*、host/launch.rs。比较两种进程拓扑与独立窗 C，验证入口、心跳、进程树、沙箱和停机回执。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-077、TC-MODULES-053。拟补 `TC-BV2-011`（N，`TC-BV2-011-engine-launch.testcase.yaml`）。
- **新增步骤与通过条件**　启动签名应用，合成站首帧和 JS 标记匹配。逐类采沙箱、句柄、环境与子进程；沙箱不足时零请求。强停 Core、慢启动及连续退出后无所属残留，无关进程存活。

<a id="task-02c"></a>
### TASK-02C　窗口、OSR 与真实输入

- **平台 / QA**　前置 02B　｜　AC-02 → V-04　｜　评审 P0-03
- **实施与交付**　M/surface、拟增 API 窗口协议与 qa_ui_auto 原生探针。按 §4.2 先验证 B，再判定 A。关联实际画面、输入序号、层级和 owner。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-004、TC-BROWSER-011、TC-BROWSER-072。拟补 `TC-BV2-012`（N，`TC-BV2-012-surface-input.testcase.yaml`）。
- **新增步骤与通过条件**　跨 DPI 拖窗、遮挡、系统输入中文、点击下拉、移交中断、GPU 丢失和慢消费者。核对 OS 图像、事件归属和焦点，旧端零点击，缓冲释放。分显示后端留证。

<a id="task-02d"></a>
### TASK-02D　隔离、路由与存储验证

- **安全 / 网络**　前置 02B　｜　AC-02 → V-04　｜　评审 P0-04、P0-05、P1-07、P1-08
- **实施与交付**　M/cef、P/retained_data.rs、R/backup/plugins/、受控网络夹具。验证 callback、根目录、无痕、代理、下载和归档分类是否可落地。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-020、TC-BROWSER-036、TC-BROWSER-041。拟补 `TC-BV2-013`（N，`TC-BV2-013-boundary-probe.testcase.yaml`）。
- **新增步骤与通过条件**　两个 context 同站读写和一次性导出，跨身份无回显。全局开启仍直连，认证失败不直连，原响应计数一。植入缓存与秘密标记，核查在线/离线归档不含它们。

<a id="task-02e"></a>
### TASK-02E　G-CEF-01 比较与选型

- **架构 / QA**　前置 02C、02D　｜　AC-02 → V-04　｜　评审 P0-03、P2-02
- **实施与交付**　QA/ci/ 和原生采集器。按 §4.2 记录目标、候选、被排除原因、预算和原始指标，签收最小平台/接口合同。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-077、TC-WS-070。拟补 `TC-BV2-014`（N，`TC-BV2-014-poc-budget.testcase.yaml`）。
- **新增步骤与通过条件**　同机器比较未安装、未用、冷热打开、隐藏及长稳工作负载，逐次保留失败和延迟。与非浏览器模块并用，实测回收与内存。缺证据目标保持 BLOCKED。

## 03 · 插件基础与设置集成

<a id="task-03a"></a>
### TASK-03A　插件身份、清单与目录兼容

- **模块 API / 发布**　前置 02E　｜　AC-03 → V-05、V-15　｜　评审 P0-06
- **实施与交付**　M/module.json、Cargo.toml、API metadata.rs、P/verify/catalog.rs、download/catalog.rs、compose-modules-manifest.mjs。实现签名版本兼容矩阵和安装期权限核对。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-MODULES-045、TC-MODULES-042。拟补 `TC-BV2-015`（N，`TC-BV2-015-catalog-compat.testcase.yaml`）。
- **新增步骤与通过条件**　旧、最低支持、当前 Core 分别刷新目录并更新无关模块。浏览器仅支持版显式安装；未知权限、旧 sequence、越权离线包拒绝。验证旧客户端可持续取目录。

<a id="task-03b"></a>
### TASK-03B　受限服务与消息协议

- **Core API / 安全**　前置 03A　｜　AC-03 → V-05、V-07　｜　评审 P0-04、P2-01
- **实施与交付**　API services/、taomni-plugin-services/src/policy.rs、R/commands/plugin.rs、P/dispatch.rs、host/pump.rs。握手协商、敏感命令专用入口、撤权、事件补帧及幂等取消。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-053、TC-BROWSER-054、TC-MODULES-056。拟补 `TC-BV2-016`（N，`TC-BV2-016-scoped-service.testcase.yaml`）。
- **新增步骤与通过条件**　验证正常调用，再切换窗口与授权，旧请求、其他身份、通用 invoke、未知服务和错误键均拒绝。授权只消费一次。断开重连无命令重播，MFA/VNC 不退化。

<a id="task-03c"></a>
### TASK-03C　生命周期与可信 surface

- **模块运行时**　前置 03B　｜　AC-03 → V-05、V-06　｜　评审 P0-03、P1-05
- **实施与交付**　P/runtime.rs、stopping.rs、host/supervision.rs、M/host、M/surface、插件窗口协议。实现 §5.2、单一 owner、事件恢复、确认终止。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-MODULES-010、TC-MODULES-053、TC-BROWSER-017。拟补 `TC-BV2-017`（B+N，`TC-BV2-017-host-lifecycle.testcase.yaml`）。
- **新增步骤与通过条件**　安装启用、拒绝关闭、移交失败、失联、显式重试、禁用、升级、卸载重装。监控心跳和所有子进程，崩溃空白恢复，未确认回收不删数据，其他模块继续工作。

<a id="task-03d"></a>
### TASK-03D　可信 renderer 与设置双入口

- **插件 UI / Core 宿主**　前置 03C、01G　｜　AC-03 → V-05、V-13　｜　评审 P2-03
- **实施与交付**　M/frontend、src/lib/pluginFrontendHost.ts、SettingsPanelView.tsx、settingsSearch.ts。按 §3.3 挂载六组、翻译、菜单和版本化锚点，禁用时撤注册。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-063、TC-MODULES-016、TC-MODULES-017、TC-UIC-DLG-browser-search-template。拟补 `TC-BV2-018`（B+N，`TC-BV2-018-settings-plugin.testcase.yaml`）。
- **新增步骤与通过条件**　插件停用搜索无空分组；启用后从 Settings 与插件跳到同一身份、锚点和草稿。中英文搜索、分离窗、字号主题、加载失败和重试。停用后取消未提交动作，Core 三项仍可用，重启不自动联网。

## 05 · 身份、网络和数据

<a id="task-05a"></a>
### TASK-05A　独立身份与无痕上下文

- **插件存储**　前置 03C　｜　AC-05 → V-08、V-10　｜　评审 P1-06、P0-05
- **实施与交付**　M/profiles、M/cef、P/host/profile.rs、R/backup/plugins/。绑定独占 root、隔离上下文和备份分类，先排除私有数据再创建真实 profile。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-040、TC-BROWSER-041、TC-BROWSER-050、TC-BROWSER-058。拟补 `TC-BV2-019`（N，`TC-BV2-019-identity-context.testcase.yaml`）。
- **新增步骤与通过条件**　两普通两临时身份并发写 Cookie、worker、IndexedDB、站点权限。移窗、锁定、二实例争用、清除中断、崩溃重启，验证独占写者、临时会话无继承、他人数据未动。

<a id="task-05b"></a>
### TASK-05B　服务端出口与默认直连

- **网络 / 插件**　前置 05A、01B　｜　AC-05 → V-09、V-14　｜　评审 P1-07、P2-01
- **实施与交付**　R/proxy/、API services/、M/network。实现 none/app/custom、实际出口确认、DNS/长连接约束、认证适配和变更屏障。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-006、TC-BROWSER-020、TC-BROWSER-046、TC-BROWSER-073、TC-BROWSER-074、TC-BROWSER-075、TC-BROWSER-076。拟补 `TC-BV2-020`（N，`TC-BV2-020-egress-default.testcase.yaml`）。
- **新增步骤与通过条件**　应用已开且系统/环境设诱导代理，首次打开和新身份仍只直达。依次 app 开/关、custom 会话/手工、坏口令、断网、重定向、worker、下载。对照代理与源站日志，失败无旁路，修复后复试。

<a id="task-05c"></a>
### TASK-05C　Settings 代理编辑和真实生效

- **插件 UI / 网络**　前置 05B、03D　｜　AC-05 → V-09、V-13、V-14　｜　评审 P1-07、P2-03
- **实施与交付**　M/frontend/settings、共享编辑器、AppProxyPanel.tsx 与 Vault 凭据服务。落实 §5.3 原有选择器、应用提示、独立弹窗、确认、局部重置和保存回执。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-019、TC-BROWSER-061、TC-UIC-DLG-browser-proxy、TC-MODULES-019。拟补 `TC-BV2-021`（B+N，`TC-BV2-021-proxy-editor.testcase.yaml`）。
- **新增步骤与通过条件**　两个入口切换三态，测试手工和会话。无效端口、测试未保存、取消返回焦点、锁定/切身份迟到、冲突重试、重启和重置。检查无明文、全局及其他身份未改、真实请求符合生效出口。

## 04 · 页面与操作

<a id="task-04a"></a>
### TASK-04A　导航、工作区与窗口

- **插件交互**　前置 03D、05B　｜　AC-04 → V-06、V-07　｜　评审 P0-03、P1-09
- **实施与交付**　M/frontend、M/navigation、M/surface。实现地址与搜索、前后退、停止/重载、标签、弹窗、受信层与窗口移交。与 04B、05C 一起验收前仅限受控页面。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-001、TC-BROWSER-002、TC-BROWSER-004、TC-BROWSER-016、TC-BROWSER-022。拟补 `TC-BV2-022`（B+N，`TC-BV2-022-navigation.testcase.yaml`）。
- **新增步骤与通过条件**　合成站 A→慢 B→停止→回退，核对提交来源与可见内容。新窗取消、移交失败、beforeunload 拒绝时原 owner 可用。关闭重开不重复请求或恢复旧网站。

<a id="task-04b"></a>
### TASK-04B　页面权限与安全拒绝

- **插件安全**　前置 03B、05B　｜　AC-04 → V-07　｜　评审 P0-04、P1-09
- **实施与交付**　M/policy、M/cef、可信许可 UI。按 §6.2 落实逐回调决策和默认拒绝，覆盖 popup、子帧、后台和 OS 请求。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-025、TC-BROWSER-055、TC-BROWSER-057、TC-BROWSER-062、TC-BROWSER-064、TC-BROWSER-069。拟补 `TC-BV2-023`（N，`TC-BV2-023-site-policy.testcase.yaml`）。
- **新增步骤与通过条件**　发起站点授权后跳转、换身份、撤销或关闭，旧批准无效。真实 TLS、外部协议接收器、受限本机地址、文件选择和 OS 拒绝均无额外副作用；正常一次性许可可用。

<a id="task-04c"></a>
### TASK-04C　系统键盘、焦点与可访问性

- **插件 UI / 平台**　前置 04A、04B、05C　｜　AC-04 → V-06、V-13　｜　评审 P2-03
- **实施与交付**　M/frontend、窗口输入适配、src/lib/nativeAppMenu.ts、QA/fixtures/ui-contract-registry.yaml。登记命令归属、IME、焦点释放和可信覆盖层。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-011、TC-BROWSER-067、TC-BROWSER-068、TC-BROWSER-072。拟补 `TC-BV2-024`（B+N，`TC-BV2-024-keyboard.testcase.yaml`）。
- **新增步骤与通过条件**　在网页、地址栏、弹窗和终端间切换，逐平台验证 Mod+W/F、组词 Esc、焦点返回、菜单不重复、终端 Ctrl+C、macOS 红绿灯与 ⌘Q。窄窗两主题字号端点仍可操作。

## 05 · 身份、网络和数据

<a id="task-05d"></a>
### TASK-05D　网页下载与跨重启恢复

- **插件下载**　前置 04A、04B、05C　｜　AC-05 → V-09　｜　评审 P1-08
- **实施与交付**　M/download、M/frontend/downloads 和用户选址服务。实现 §6.2 两类任务、保存冲突、分片 journal、重启与发布前验证。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-013、TC-BROWSER-036、TC-BROWSER-037、TC-BROWSER-038、TC-BROWSER-039、TC-BROWSER-052、TC-BROWSER-078。拟补 `TC-BV2-025`（N，`TC-BV2-025-download-recovery.testcase.yaml`）。
- **新增步骤与通过条件**　POST/鉴权/一次性响应只请求一次。安全 GET 切窗不中断，取消断流；重启遇 206/200/416、错误范围、摘要变更、磁盘满及目标被替换，检查字节、原件、另存和重试结果。

<a id="task-05e"></a>
### TASK-05E　数据、清除与备份恢复

- **插件数据 / Core 备份**　前置 05A、04A、04B、05D　｜　AC-05 → V-08、V-10　｜　评审 P0-05、P1-06
- **实施与交付**　M/storage、M/frontend、P/retained_data.rs、R/backup/plugins/。实现书签、历史、恢复选择、清除、在线/离线分类与版本化导出。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-010、TC-BROWSER-048、TC-BROWSER-049、TC-BROWSER-058、TC-BROWSER-059、TC-MODULES-010。拟补 `TC-BV2-026`（N，`TC-BV2-026-data-roundtrip.testcase.yaml`）。
- **新增步骤与通过条件**　增删书签、选入历史、取消清除再重试。超量缓存、链接、锁定、禁用、卸载留存后备份恢复。核对归档白名单及实际 UI，临时标记零泄漏，用户下载成品保留。

## 06 · Agent 边界

<a id="task-06a"></a>
### TASK-06A　Agent 缺省关闭

- **平台 / 安全**　前置 03B　｜　AC-06 → V-11　｜　评审 P2-04
- **实施与交付**　R/agent/、windowing/pending_approvals 与模块能力注册。未接入时无浏览器权限和控制端口，不使用旧移动授权。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-033、TC-BROWSER-054。拟补 `TC-BV2-027`（B+N，`TC-BV2-027-agent-off.testcase.yaml`）。
- **新增步骤与通过条件**　未装、禁用、缺公共服务、平台断连分别请求动作，显示不可用，页面、进程、系统接收器均无副作用；日常手动浏览不受影响。

<a id="task-06b"></a>
### TASK-06B　Agent 有限会话与审批

- **Agent / 插件**　前置 06A、04B、05E　｜　AC-06 → V-11　｜　评审 P2-04
- **实施与交付**　公共平台契约可用并批准接入后才开始。实现 §6.2 按动作授权、审批复核、取消、审计及明确的外部结果。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-BROWSER-025、TC-BROWSER-054。拟补 `TC-BV2-028`（N，`TC-BV2-028-agent-grant.testcase.yaml`）。
- **新增步骤与通过条件**　合成页诱导、跨站、并发审批、撤权、超时、关闭、host 丢失。隔离动作接收器仅收到获批动作一次，提交后取消不谎报撤回，日志脱敏。延期时标 UNRUN，不继承 06A 的结果。

## 07 · 交付与回归

<a id="task-07a"></a>
### TASK-07A　安全升级与回退

- **发布 / 数据**　前置 03A、05E　｜　AC-07 → V-05、V-10、V-15　｜　评审 P1-10、P0-06
- **实施与交付**　P/installation.rs、install.rs、M/packaging、迁移 journal 与受信目录。区分签名、数据兼容及安全失效，演练独立修复。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-MODULES-042、TC-MODULES-045。拟补 `TC-BV2-029`（N，`TC-BV2-029-update-policy.testcase.yaml`）。
- **新增步骤与通过条件**　升级中断、首次启动失败、七天内兼容回滚、过期、失效旧版本和离线重装。核对 active、数据世代、旧目录可达和未受影响的模块；修复后恢复可用。

<a id="task-07b"></a>
### TASK-07B　发布矩阵、预算和最终验收

- **发行 / QA**　前置 01G、02E、04C、05D、05E、06A、07A　｜　AC-07 → V-12、V-15　｜　评审 P2-02、P2-05、P3-01、P3-02
- **实施与交付**　单/批/联合发布工作流、QA/ci、签名归档和证据索引。首发启用 Agent 时再依赖 06B。复核全部子任务的覆盖增量。
- **qa-ui-auto 覆盖增强**　增强或承接 TC-MODULES-007、TC-MODULES-016、TC-MODULES-017、TC-BROWSER-008。拟补 `TC-BV2-030`（B+N，`TC-BV2-030-release-matrix.testcase.yaml`）。
- **新增步骤与通过条件**　同 SHA 运行 core-only/full，安装实际签名包，验证无自动安装、更新、卸载、预算与平台输入。增加缺签名、错 digest、旧回执及漏选检查。核实 UI、内容、进程和目录副作用，未测项不能签收。
