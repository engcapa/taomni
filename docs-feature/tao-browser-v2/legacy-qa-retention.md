# TASK-00B — 旧 QA 断言保留与迁移台账

静态索引源：基线 `be592bd48b9ac424d44b39ad0b4d41ca26e7854e` 的 `qa-ui-auto-tests/cases/TC-BROWSER-*.testcase.yaml`，以该提交读出的 70 个 ID、153 项 verification requirement、3567 个步骤为冻结索引。每个 requirement 后的数字是 YAML 中原 checkpoints 数；完整原始 expectation、step 和结果引用留在这些文件，不在此改写或删除。该表用于逐项迁移时重新核对原断言，**不能作为已完成的逐步骤验收**。后续任务必须将旧步骤对应到最终新精确用例/断言，并签收实际证据后才可退役专属断言。

保 = Core 或相邻功能保留；转 = 等义插件实现复验；混 = 保留行为与更换实现/DEC 指定新行为同时存在；退原子项 = 仅旧引擎专属实现/断言可依 DEC 退役，必须保留列出的负例及独立新证据，不代表整个用例删除。表内数字保留基线值。后续增量单列于下节。不得批量 skip。

Windows B 基线列来自实际 `run-20261227-184630-534277100`；斜线后的 PASS 是改后 `run-20261227-185607-835048500`。该次基线 N 均 UNRUN（dry-run 不算 PASS）；macOS/Linux/hosted 均 UNRUN。原文件保持执行，详见 [开发 checkpoint](development-checkpoints.md)。

后续独立实跑补充见[开发记录](development-checkpoints.md)。TC-BROWSER-012 的 Windows 签名旧 Mail 通过加载和选中邮件无自动导航检查，尚未覆盖显式点击。TC-BV2-007 的书签、快速连接、全局搜索、工作区与 TC-BV2-SESSION-001 的 JSON/CSV 往返均为新增覆盖，不替换 TC-BROWSER-009 的默认行为或 TC-BROWSER-012 的原检查点。下表仍保留原基线数值。

2026-12-28 补测：在退出回执修复版本上按 YAML 的 modes 取集合，Windows Browser 实跑覆盖所有 39 个允许 Browser 模式的旧 TC-BROWSER ID。58 项不同用例核验通过，含其余 19 个相邻或新增用例，详见[回执](development-checkpoints.md#exit-approval-and-regression-evidence)。下表的 B 基线列保持冻结。另 31 个旧用例没有 Browser 模式，不能从本批推断其 Native 状态。

2026-12-28 独立窗口增量：TC-BV2-OFFLINE-001 的 V-02-CANCEL、V-02-REOPEN、V-02-FOCUS 补充 004 的本地稿件、文件字节、转移前后文档 ID 与实例复用。TC-BV2-005 的第 82 步统计两种界面全部本地文档，第 84 步从新标签关闭。原 004、008、TRANSFER-001 的混合组、资源、网络与脚本断言仍保留。见[本地回执](development-checkpoints.md#cp-01c--independent-offline-document-windows-2026-12-28)。

| 原用例 ID | 模式 / step 数 | requirement ID（checkpoint 数） | 归属 / 任务 | 原行为、替代和需要保留的否定断言 | Windows B 基线 / 候选 |
|---|---|---|---|---|---|
| TC-BROWSER-001 | B+N / 84 | R1(4)、R2(11)、R3(10)、R4(15)、R5(4) | 转 / 01G/03D/04A | 无插件时旧在线入口不可到达；插件可用时恢复单组、主栏/菜单同一入口、无重复导航和原文档焦点。 | PASS |
| TC-BROWSER-002 | B+N / 189 | R1(13)、R2(10)、R3(7)、R4(6)、R5(40)、R-STOP-HELD(7)、R-ADDRESS-ACK(4)、R-HISTORY-COMMIT(4) | 混 / 01A/01C/04A/04B | R5 的逐稿取消、已保存与未保存文件字节保留在 Core；其余导航、历史、真实 Stop、错误/弹窗与无效输入改 CEF。 | PASS |
| TC-BROWSER-003 | N / 60 | R1(2)、R2(7)、R3(5)、R4(7)、V-02-P1(5) | 转 / 02B/02D/04B | 原生页面隔离、默认拒绝、错误恢复、合法子 frame、凭据 URL 零请求，全部以 CEF 实测复验。 | UNRUN |
| TC-BROWSER-004 | N / 228 | R1(39)、R2(10)、R3(42) | 混 / 01A/01C/04A | 本地稿件取消/转移、原始 bytes、owner 保留；在线组/跨窗改 CEF。 | UNRUN |
| TC-BROWSER-005 | N / 69 | R1(22)、R2(16) | 混 / 00A/01G/04A/07A | 旧站/图标零请求与档案保留先做；仅新插件明确恢复时按 active/deferred 加载，不能恢复旧引擎。 | UNRUN |
| TC-BROWSER-006 | N / 170 | R1(30)、R2(23)、R-CANCEL-REVIEW(6)、R-REVIEWED-ROUTE(7) | 混 / 01B/01H/05B/05C | Core 编辑、取消、修订、持久化继续；真实代理 A/B、直连、系统环境代理旁路和失败无直连、流停止由 native CEF 测。 | UNRUN |
| TC-BROWSER-007 | B+N / 70 | V-03-pending-owner(8)、V-03-owner-snapshot(2)、R1(3)、R2(9)、R-EXACT-OWNER(5)、R-SAVE-CHOICE(6) | 转 / 05D | 任务 owner、风险决策、文件选择取消无写、真实 hash 及完成状态，CEF 下载独立证据。 | PASS |
| TC-BROWSER-008 | B+N / 269 | R1(8)、R2(7)、R3(10)、R4(14)、R5(22)、R6(27)、R7(15) | 保 / 01A/01C/01D/01F | 七项全部保留；R7 从旧身份代理切换改为 TC-BV2-002 的真实全局代理切换，但同样保留 draft/owner/文件字节和阻断策略。 | PASS / PASS |
| TC-BROWSER-009 | B+N / 145 | R1(6)、R2(7)、R3(12)、R4(34) | 混 / 01E/04D | R1 默认 internal 改 ask（DEC-09）；R2/3 系统交付一次、一次性覆写、取消、键盘和 R4 原组去重/owner 仍需验证。 | PASS |
| TC-BROWSER-010 | N / 173 | R1(11)、R2(8)、R3(7)、R4(29)、R-SITE-CONTEXT(5)、R-STORE-CONTINUITY(4) | 转 / 05A/05E | 历史、书签、取消、清除、cookie session 与持久区分；旧 WebView2/GTK 目录专属证明换 CEF 真实实例和隔离记录。 | UNRUN |
| TC-BROWSER-011 | B+N / 122 | R1(9)、R2(5)、R3(4)、R4(21)、R5(10)、R-CANCEL-SETTLED(6) | 混 / 01A/01C/01F/04C | R4/R-CANCEL-SETTLED 本地脏稿保护；R1/R2/R3/R5 键盘、焦点、主题、无重复导航等转插件 UI 并实际输入。 | PASS / PASS |
| TC-BROWSER-012 | N / 34 | R1(12) | 保 / 01E/04D | 加载/阅读签名邮件不得自动导航，插件可用或不可用均保持零打开。 | UNRUN |
| TC-BROWSER-013 | N / 169 | V-06-qualified-transport(2)、V-05-active-name(2)、R1(12)、R2(24)、R3(33)、R-original-auth-setup(6) | 转 / 05B/05D | native capture 与 managed GET 区分、原始 response、取消、一次请求、range/validator、认证与旧文件不覆盖。 | UNRUN |
| TC-BROWSER-014 | B / 78 | R1(18)、R2(20) | 转 / 04A/04C | 未提交地址、move/close 取消与确认，保留源页、Z-order 与原稿。 | PASS |
| TC-BROWSER-015 | B / 67 | R1(17)、R2(17) | 混 / 02C/04A | 旧平台无 leave 能力的具体 WebView 口径退役；未知能力显示保守警告、取消不关闭及无重复移动保留。 | PASS |
| TC-BROWSER-016 | N / 44 | R1(26) | 转 / 02C/04A/04C | 真实表单输入及 beforeunload；同 owner、输入、焦点、请求计数、取消、确认一次，不依赖原 WebKit 对话框。 | UNRUN |
| TC-BROWSER-017 | N / 52 | R1(17) | 混 / 01C/04A | 本地文件 bytes/稿件保留；关闭 detached 的清理和不隐式移回在线组改插件。 | UNRUN |
| TC-BROWSER-018 | N / 41 | V-02(19)、R-REVEAL-ORIGINAL(6) | 转 / 04A/04B/04C | 真实用户新窗口链接只开一页、表单和自动 popup 拒绝；原视图恢复与真实输入。 | UNRUN |
| TC-BROWSER-019 | B / 69 | V-01-and-V-03(9)、V-04-source(8)、V-05-port-edit(4)、V-HOST(4)、V-SAVED-PORT(2) | 混 / 01B/01F/03D/05C | 默认 direct、可区分入口、来源页及方法提示；全局端口/主机输入及保存不变，代理分组按原型。 | PASS / PASS |
| TC-BROWSER-020 | N / 51 | V-05-direct(9)、V-05-restart(6)、V-WRITE(4) | 混 / 01B/05B | 保持 direct 默认且 global proxy 改动不重载；CEF restart 及真实 origin 请求路径复验。 | UNRUN |
| TC-BROWSER-021 | N / 71 | V-02(45) | 混 / 02B/04A/04B | WebView2 专属回调退役，真实原请求、用户授权、自动窗口默认拒绝以 CEF 回调验证。 | UNRUN |
| TC-BROWSER-022 | B+N / 23 | V-04(12) | 转 / 04B | 一次允许不建立持久权限；真实来源、再次请求需确认。 | PASS |
| TC-BROWSER-023 | B+N / 10 | V-01-default-identity(3)、V-01-directory-contract(1) | 混 / 00A/05A/07A | 旧数据不变；独立默认身份、去重、revision 与安全摘要走插件目录。 | PASS |
| TC-BROWSER-024 | B+N / 10 | V-01-activate-window(3)、V-01-cross-window-events(1) | 转 / 03C/05A | 失败保持原窗口可用；租约/窗口限定、迟到/重复事件无副作用。 | PASS |
| TC-BROWSER-025 | B+N / 10 | V-01-decision-contract(1)、V-01-capability-contract(2) | 转 / 03B/04B | 真实 pending、过期/身份变化/重复决策拒绝，不跨 subject；能力状态诚实。 | PASS |
| TC-BROWSER-032 | N / 11 | V-11(4) | 保 / 01C | 真实 picker 取消无 grant，重读授权目录；声明资产范围重做。 | UNRUN |
| TC-BROWSER-033 | N / 15 | V-12(5) | 混 / 01E/06A | 保留认证、配对和屏幕隔离，成功打开与远控持久化改验 410、无页面和零网络请求，见下方逐步映射。 | UNRUN |
| TC-BROWSER-036 | N / 50 | V-06-native-transport(6)、R1(2)、R2(3)、R3(4)、R4(6)、R-original-auth-setup(6) | 转 / 05D | 原始 response/GET/POST/一次 token/认证，四件 artifacts/hash 与独立请求计数；不 replay。 | UNRUN |
| TC-BROWSER-037 | B+N / 22 | R1(3)、R2(5) | 转 / 05D | 风险名称原始来源以及新 offer 新同意，取消无 publish。 | PASS |
| TC-BROWSER-038 | B / 19 | R1(6) | 转 / 05D | 冲突保留双方、编号同级，不覆盖。 | PASS |
| TC-BROWSER-039 | B / 44 | R1(12) | 转 / 05B/05D | 暂停任务不因改出口静默 resume；拒绝/审批绑定任务。 | PASS |
| TC-BROWSER-040 | B+N / 22 | R1(8) | 转 / 05A | 两个普通身份分别保持选中标签和独立数据。 | PASS |
| TC-BROWSER-041 | N / 29 | R1(11) | 转 / 05A | 真实站点登录隔离，不能用 mock 代替。 | UNRUN |
| TC-BROWSER-042 | B+N / 52 | R1(14)、R-DISCLOSURE-KEYS(9) | 转 / 04D/05A | 规则 canonical/唯一、精确 host/port，真实 Markdown 入口；展开折叠无写、Enter/Space。 | PASS |
| TC-BROWSER-043 | B+N / 21 | R1(9) | 转 / 04A/05A | 只重新打开验证 URL，不传历史、grant、表单、登录。 | PASS |
| TC-BROWSER-044 | B+N / 34 | R1(11)、R2(3) | 转 / 05A/05E | 退役影响审查/取消可逆、确认只影响目标、无新增授权。 | PASS |
| TC-BROWSER-045 | B+N / 28 | R1(10) | 转 / 05A/05E | 选定可复制偏好独立，非继承权限/文件。 | PASS |
| TC-BROWSER-046 | N / 87 | R1(21)、R-PORT(4)、R-HOST(3)、R-OWNER(11) | 混 / 01B/05B/05C | 全局事务及输入/保存/取消；scope 全量匿名影响、owner 改变失效，取消无请求；后台 CEF 实例真实覆盖。 | UNRUN |
| TC-BROWSER-047 | N / 25 | R1(11) | 转 / 05A | 首次普通启动选择一次，恢复不跨身份。 | UNRUN |
| TC-BROWSER-048 | B+N / 12 | R1(6) | 混 / 01D/05E | 备份边界保留历史 opt-in，配置取消撤销同意；旧档和插件私有档分离。 | PASS |
| TC-BROWSER-049 | N / 32 | R1(14) | 转 / 05A/05E/07A | 恢复 portable 身份不继承旧网站 session/grant；匹配实际新签名目录。 | UNRUN |
| TC-BROWSER-050 | N / 13 | R1(6) | 转 / 05A | 真实 private 独立窗、明确指示且普通主窗不变。 | UNRUN |
| TC-BROWSER-051 | B / 10 | R1(5) | 转 / 05A | preview 不宣称真实 private storage，不静默用普通身份代替。 | PASS |
| TC-BROWSER-052 | N / 24 | R1(8) | 转 / 05D | 发布失败保留原文件，fresh owner 审批，验证内容改名保存。 | UNRUN |
| TC-BROWSER-053 | B+N / 13 | R1(6) | 混 / 01C/03B/04D | 查看旧权限不新增授权、不暴露数据。Mail 原生审批改按应用配置复验，保留替换文件与延迟读取的否定断言。 | PASS |
| TC-BROWSER-054 | B / 17 | R1(5) | 混 / 01C/03B/04D | 撤销指定旧 Browser 授权后重读不恢复。Core 独立撤权不得改变旧记录。 | PASS |
| TC-BROWSER-055 | B+N / 20 | R1(11) | 转 / 04B | 只显示 committed origin，不暴露 path/query 或地址草稿；关闭不换 tab。 | PASS |
| TC-BROWSER-056 | B+N / 32 | V-09(15) | 转 / 04B | origin negative permission 持久与 reset，下一请求独立。 | PASS |
| TC-BROWSER-057 | N / 19 | V-09(6) | 混 / 04B | WebView2 实际通知回调换真实 CEF 请求，来源明确、拒绝到原操作。 | UNRUN |
| TC-BROWSER-058 | B+N / 44 | V-10(18) | 转 / 05E | 身份/类别/时间的 review、取消不清、不同意不得扩大范围。 | PASS |
| TC-BROWSER-059 | B / 17 | V-10(7) | 转 / 05E | preview 不冒充 native 清数据，retry 仅失败项扩大范围需同意。 | PASS |
| TC-BROWSER-060 | B / 10 | V-11(6) | 保 / 01C | preview 不模拟 native 文件授权或目录列表。 | PASS |
| TC-BROWSER-061 | B+N / 22 | V-03(8) | 混 / 01B/05C | Vault 凭据脱敏、保存/取消不返回值；应用代理与插件校验分责。 | PASS / PASS |
| TC-BROWSER-062 | N / 30 | V-09(15) | 混 / 04B | WebView2 协议处理换 CEF 框架真实回调；参数隐去、源站+scheme 拒绝、独立撤销。 | UNRUN |
| TC-BROWSER-063 | B+N / 33 | V-13(6)、V-14(8) | 混 / 01F/03D/05A/05C/05D | 旧七组选项明确由 Settings 原型的新分组替换；有效/未知安全数据、身份选择与下载显示 owner 仍保留。 | PASS |
| TC-BROWSER-064 | B+N / 23 | V-02(5)、V-14(7) | 混 / 01E/04B/04D | 错误显示真实失败 origin；无自动 retry/system，显式 handoff 解释、Cancel 聚焦、取消无导航。 | PASS |
| TC-BROWSER-065 | B / 29 | V-13(6)、R-UNVERIFIED-LAUNCH(13) | 退原子项 / 02B/01G/06A | 仅退役旧 Warning/exception UI 专属路径，preview 不能审批真实 sandbox；错误/缺显示不可伪造成功或提供不安全重试。 | PASS |
| TC-BROWSER-066 | N / 16 | V-13(8) | 退原子项 / 02B/01G | 旧 GTK limited review 专属实现退役；使用真实 sandbox qualification，保证拒绝不给请求，不提供降级豁免。 | UNRUN |
| TC-BROWSER-067 | N / 15 | V-13(6) | 退原子项 / 02B/03D/04C | WKWebView/AppKit 特定引擎读数切换为真 CEF；安装场景菜单、可验证 vs unknown 仍保留。 | UNRUN |
| TC-BROWSER-068 | B / 29 | V-14(12) | 转 / 03D/04C/05A | 窄工具栏图标完整 accessible name、键盘切换或取消、恢复焦点。 | PASS |
| TC-BROWSER-069 | B+N / 17 | V-04(6) | 混 / 01C/04B/05B | 用户明确导航与保留地址拒绝区分；不得把本地 HTML 开网变成授予本地 origin。 | PASS |
| TC-BROWSER-070 | B+N / 24 | V-11(8) | 混 / 01C | 旧允许远程网络 origin 的机制退役；资源声明只授必要资源，默认拒绝、无隐式本地/远程授权、阻断与无请求保留。 | PASS |
| TC-BROWSER-071 | N / 27 | V-11(7) | 混 / 01C | 远程 origin grant 审批入口撤去；拒绝非法 origin、稿件 owner 与原 grant/bytes 原样、零请求仍测试。 | UNRUN |
| TC-BROWSER-072 | B+N / 25 | V-13(4)、V-14(4)、V-CURRENT-INSPECTOR(4) | 混 / 02B/03D/04B/04C | 旧物理适配器字段改 CEF 真实报告，未知不伪造；当前 owner toolbar 检查和显式关闭继续。 | PASS |
| TC-BROWSER-073 | N / 51 | V-04(18)、V-VAULT(4) | 转 / 01H/05B/05C | Windows CEF HTTP 认证账户接受/无旁路；真实 listener 证据，Vault 必须由测试初始化。GTK 待单平台。 | UNRUN |
| TC-BROWSER-074 | N / 52 | V-04(19)、V-VAULT(4) | 转 / 01H/05B/05C | Windows CEF 认证拒绝不旁路，真实记录器；Vault 无秘密披露。GTK 待独立验证。 | UNRUN |
| TC-BROWSER-075 | N / 52 | V-04(19)、V-VAULT(4) | 转 / 01H/05B/05C | macOS 真实 CEF 替换 AppKit 认证证据；保持 Vault、账户、独立出口，无 Windows 代证。 | UNRUN |
| TC-BROWSER-076 | N / 52 | V-04(19)、V-VAULT(4) | 转 / 01H/05B/05C | macOS 真实 CEF 拒绝无旁路，独立 Vault；本轮 UNRUN。 | UNRUN |
| TC-BROWSER-077 | N / 10 | V-13(5) | 退原子项 / 02B/02E | Linux 旧 engine/SDK qualification 退役，真实 CEF sandbox 失败留 owner、零请求、无外部恢复/危险 retry。 | UNRUN |
| TC-BROWSER-078 | B / 30 | R-RETRY(6)、R-CANCEL(6) | 转 / 05D | 错误 chooser 保留 offer；重试仅一次原任务，取消不创建额外传输。 | PASS |

## 2026-12-29 本地 HTML 设置归属

TC-BROWSER-063 将原第 5 步的七组计数迁为六组 Browser 设置和一个独立的常规入口。原 1～4 步不变，补第 5 步等待按需加载，原 5～32 步映射至 6～33，原 33 步移至 38。新增 34～37 检查旧锚点和身份复制项均不存在，并通过搜索在常规下找到唯一的本地文档设置。原 14 个检查点全部映射，另加 3 个。独立脚本 `scripts/browser-v2/settings_retention.py` 核对前后计数、各原步骤、完整要求和新增检查。此处记录静态映射，实测需按当前版本重新核对。

TC-FILE-OPEN-006 沿用 104 步，39～65、88～97 改为 Core 脚本偏好、旧记录保留、取消及回读。其它 67 步的摘要由 `test_migration_settings_readback.py` 校验。旧联网、按身份代理和脚本执行入口退役后，检查旧值仍在、网络与执行保持关闭，并分别核对实际开关和后端修订。旧 `TC-UIC-DLG-browser-local-proxy` 的几何和焦点要求保留在替代确认框。

## 2026-12-29 Mail 原生复验范围

根据[总设计 §3.2](../tao-browser-v2-design.md)确认的应用配置范围，仅调整 053、054 各自第一条 `verification.native` 手工检查。053 的自动步骤 1～13、R1 的 6 个检查点和 054 的自动步骤 1～17、R1 的 5 个检查点逐项保持不变。两者的模式、夹具、操作与结果引用、视觉检查、UI 规则及上表历史回执均保留。

| 原用例及手工检查序号 | 冻结行为 | 当前对应与保留条件 |
| --- | --- | --- |
| TC-BROWSER-053 第 1 条 → 第 1 条 | 签名 Mail 真实交付、拒绝与 Esc、单次批准、已有身份 A/B 与新身份 C、升级、新能力、单独撤权和延迟读取 | 旧 A/B 与新 C 均不能提供 Core 授权。单次批准只用于原请求，会话随退出结束，持久权限仅在同一应用配置与能力下跨签名升级保留。另一配置或新能力要单独审批。撤销其一时中止延迟响应，另一配置和原 Browser 授权均不受影响。 |
| TC-BROWSER-053 第 2 条 → 第 2 条 | 同大小、同修改时间文件替换 | 整条保持不变。旧授权不得交付另一个文件，独立选取必须重新审批。 |
| TC-BROWSER-054 第 1 条 → 第 1 条 | 引用 053 复验签名路径、在途交付、升级和身份隔离 | 保留对 053 的引用。撤权后在途响应不得交付正文。签名升级不能跨配置转移权限或创建 Browser 身份授权。 |

`check_legacy_qa.py --full` 在这两个 ID 的 `native_reviews` 中列出原序号、现序号、变化类型及整条记录前后的 SHA-256。核对范围包括 `check`、`method` 和 `reason`。删项、增项、变序、还原成旧审批范围、弱化断言或向其他 ID 套用同一映射均会失败。

[Mail 专项记录](mail-html-permission.md)列出 Windows 签名复验步骤。TC-BV2-OFFLINE-MAIL-002 检查空配置，003 用浏览器样本核对撤权和错误恢复。两项都不能替代真实签名交付、系统审批或延迟读取的原生证据。这些手工检查仍为 UNRUN。

## 2026-12-29 网页链接切换

TC-BROWSER-009 保留原有 4 个需求、145 个步骤和 59 个检查点的逐项映射。新版本 226 步、102 个检查点，新增内容仅支持 [Core 链接阶段](core-web-links.md) 和受控地址栏生命周期。单独的 `scripts/browser-v2/web_link_retention.py` 和 `web_link_retention.json` 校验每处替换前后的摘要、新增区间、完整需求、原模式、夹具、作用域和验证说明。运行 `python scripts/browser-v2/check_legacy_qa.py --full` 可获得完整逐步和检查点索引。

| 冻结编号 | 新编号 | 归属与核验内容 |
|---|---|---|
| 1～14、15～23 | 1～14、33～41 | 真实 Explorer 和 Markdown 链接不变。新增 15～32 核对询问、完整 URL、焦点、取消、零分派和独立的受控地址栏操作。原 18 改核对实际 Page A 地址。 |
| 24～31、32～47 | 42～49、50～65 | 从常规搜索到网页链接，默认 Ask，System 保存和标记后精确接收一次。保留共享菜单。 |
| 48～86 | 84～122 | 新增 66～83 断言模块不可用、可管理、未回退，独立地址栏再建第二标签。保留 Shift+F10、Escape、系统计数、两个 ID 和跨窗转移。 |
| 87～122 | 138～173 | 新增 123～137 先检查模块请求取消时两端均零次，再从分离窗口地址栏发起唯一 /b。原三标签 ID、顺序、Page B 激活、合并后无额外空白和请求计数仍核对。 |
| 123～127、128～132 | 174～178、187～191 | Explorer 打开独立离线文档。新增 179～186 核对文件摘要、三个在线 ID 与一个独立本地 ID。保留离线链接 Cancel 初始焦点，核对系统目标。 |
| 133～135、136～140 | 194～196、209～213 | 新增 192～193、197～208 核对确认前零次、确认后精确一次、本地 ID、原文及三个在线 ID。额外受控地址栏操作创建第四个在线标签。 |
| 141～145 | 216、223～226 | 新增 214～215、217～222 分别核对本地一个和在线四个 ID 的复用、唯一激活和 /b 仍为一次，原运行时检查保留。 |

原默认内置与本地混合标签按 DEC-09、D-09 和 01C 调整。正向插件交付到正确窗口、创建新标签与按身份路由仍是 04D 待验义务。TC-BROWSER-042 保留完整原要求，在插件尚不可用时不能将旧的自动切换身份判为通过。TC-BROWSER-012 保留原被动阅读检查，签名 Mail 显式操作由 TC-BV2-LINK-MAIL-001 补充。以下历史快照不代表本阶段复验。

## 2026-12-29 工作区独立预览

TC-BV2-005 和 TC-BV2-TRANSFER-001 通过真实工作区入口验证独立标签、跨窗接收、原文摘要、主题字号和保存刷新。D-09 要求未证实隔离时关闭作者脚本，因此这两项改由宿主核验 opaque frame、CSS 实际颜色、放大的一像素 PNG、SVG 和回环请求次数。旧 TC-BROWSER-004、008 和 TC-FILE-OPEN-005 的脚本对照仍保留。TC-BV2-007 在确认前检查系统目标文本，保留系统接收器的精确次数与取消断言。工作区 Browser 11 项、Windows Native 15 项均通过，见[回执及未覆盖范围](development-checkpoints.md#cp-01c--workspace-opens-and-detached-ownership-2026-12-29)。未据此合并或退役任何旧 ID。

## 2026-12-28 逐步静态核对

使用 qa-ui-auto 的 Python 环境在仓库根目录执行 `python scripts/browser-v2/check_legacy_qa.py --full`。脚本直接读取冻结提交中的 YAML，按原文件、ID、步骤编号、动作、结果、检查点文案和 UI 规则核对工作树。输出每个步骤的映射与摘要，不打印夹具内容。另用 `python scripts/browser-v2/test_check_legacy_qa.py` 验证更改原步骤、错误偏移、降低检查强度和删除模式时会被拒绝。

| 用例 | 冻结编号 | 当前编号 | 核对结果 |
|---|---|---|---|
| 其余 68 个 ID | 全部 | 同原编号 | 每个步骤、动作引用、结果引用和检查点不变 |
| TC-BROWSER-008 | 1～13、15～269 | 同原编号 | 全部不变 |
| TC-BROWSER-008 | 14 | 14 | 保留拒绝脚本、onerror 和 href，增加 default-src、form-action、base-uri、no-referrer 和无 src 的精确检查 |
| TC-BROWSER-049 | 1～18 | 1～18 | 原文不变 |
| TC-BROWSER-049 | 19～32 | 23～36 | 整体后移四步，R1 动作、结果和检查点同步对应 |
| TC-BROWSER-049 | 新增 | 19～22、37～49 | R2 拒绝和完成后均核对事务文件已清理、原档摘要未改，查验唯一书签及运行错误 |

共 70 个 ID，原 3,567 步中 3,566 步内容相同、1 步加强，另增加 17 步，当前 3,584 步。原 153 条 requirement 的 1,550 个检查点全部有对应，当前 154 条、1,562 个检查点。此处无退役批准，也无新平台执行证据。迁往 Core-only 或 CEF 后需按实际新用例更新映射，保留原负例与恢复条件，按证据另行验收。

## 缺口与相邻验证

- 新增 `TC-BV2-002`（B+N，75 steps）已注册原 QA policy 和 dependency graph。原 008 R7 是 Browser identity proxy，而 V-01/V-14 还需验证全局代理：实际切换、隔离 proxy endpoint、稳定 local 文档 ID、未保存 marker、文件原 hash、不解除本地 blocked policy、直接身份保持 direct；候选 Windows B、匹配 QA Release 的实际 N 均通过；真正出口证据仍由独立代理用例提供。原 TC-BROWSER-008 保留。
- TC-FILE-OPEN-005、006、TC-EXPLORER-013 与移动端 004/020/022 已基线 PASS；TC-FILE-OPEN-008 缺独立 POSIX SSH fixture，实际 SKIP，不能后移或取消相邻回归。
- TC-WS-070、TC-MODULES-045/042、Agent 既有入口与真实旧版升级 TC-BV2-001 待匹配 build 和范围验证；后续必须补齐授权、退出、错误/取消以及真实 native 持久/网络/签名/OS 证据，不得将 renderer fixtures 当作原生。
- 所有 70 条原用例仍保留原注册和规则。新插件 UI 的 feature/control ownership 与 security_matrix、UI contract registry 的变更在相应卡逐条迁移，不在基线先移除。当前保留版本的逐步映射已核对，最终替代用例及产品批准的退役审查仍未结束，不能标 DONE。

## 2026-12-29 旧远控浏览器退役

[总设计 §3.2 第 5 步](../tao-browser-v2-design.md)已明确关闭移动端在线打开。冻结索引中的 TC-BROWSER-033 仍使用原文件、用例 ID、运行平台、真实配对和独立 HTTP 站点。原成功打开页面和站点持久化检查随能力一起退役，新增检查要求返回不支持、无窗口、无站点存储声明、无请求。屏幕查看和普通窗口输入由 TC-MOBILE-021 单独验证。

| 冻结步号 | 现步号 | 核验行为 |
|---|---|---|
| 1～5 | 1～5 | 启动隔离桌面，初始化 Vault，进入移动服务设置并等待禁用状态稳定 |
| 6 | 6、16、17 | 屏幕默认关闭，服务器拒绝屏幕请求，旧浏览器请求也不能改变开关 |
| 7～11 | 7～11 | 同一回环服务随机端口启动并显示一次性配对码 |
| 12 | 12、16 | 同一真实接收端匿名返回 401，已配对返回 410，旧窗口 ID 输入返回 404 |
| 13 | 13、16 | 退役站点存储能力肯定断言。错误体必须与固定值完全相等，无页面、存储或窗口字段 |
| 14 | 14、16 | 只读本次用例自己生成的成功回执。独立站点的 HTTP 总请求、文档请求、加载通知和输入事件均为零 |
| 15 | 15、18 | 原运行时无错误断言保留，末次屏幕核验后再次检查 |

脚本分别固定两处替代步骤的前后摘要、完整验收说明和新增步骤摘要。任一旧步骤、夹具、模式或验收条件被修改都会失败。本次映射在冻结的 3,567 步中保留 3,564 步原文、加强 1 步、替代 2 步，共新增 20 步。70 个 ID 合计 3,587 步、154 条要求、1,565 个检查点。旧登录目录保留在磁盘上，不自动清除、导入或恢复远控会话。

## 2026-12-29 · Explorer 首次打开与离线窗口交还

按 D-09、DEC-04 和 01C，Explorer 的首次打开、工具栏与预览区直接进入 Core 文档。原网页工作区不接收本地文件。上文各轮是实施当时的基线快照。此次迁移后的逐步映射如下，编号均指 `TC-BROWSER-` 系列。

| ID | 冻结步号 → 当前步号 | 新增步号 |
|---|---|---|
| 002 | 1～101 → 1～101，102～144 → 103～145，145～161 → 148～164，162～186 → 166～190，187～189 → 194～196 | 102、146～147、165、191～193 |
| 004 | 1～45 → 1～45，46～61 → 50～65，62～69 → 71～78，70～75 → 80～85，76～88 → 98～110，89～99 → 112～122，100～107 → 136～143，108 → 146，109～116 → 154～161，117～189 → 167～239，190～200 → 243～253，201～206 → 257～262，207～223 → 276～292，224～228 → 300～304 | 46～49、66～70、79、86～97、111、123～135、144～145、147～153、162～166、240～242、254～256、263～275、293～299 |
| 008 | 1～236 → 1～236，237～242 → 239～244，243～247 → 252～256，248～257 → 258～267，258～259 → 270～271，260～265 → 273～278，266～269 → 285～288 | 237～238、245～251、257、268～269、272、279～284 |
| 011 | 1～75 → 1～75，76～116 → 77～117，117～118 → 121～122，119～122 → 125～128 | 76、118～120、123～124 |
| 017 | 1～15 → 1～15，16～47 → 27～58，48～52 → 68～72 | 16～26、59～67 |
| 070 | 1～22 → 1～22，23 → 26，24 → 31 | 23～25、27～30 |
| 071 | 1～19 → 1～19，20 → 25，21～22 → 27～28，23 → 30，24 → 37，25 → 41，26 → 52，27 → 54 | 20～24、26、29、31～36、38～40、42～51、53 |

- 002 在主窗分别记录网页与三份本地草稿。原 148、169 的旧网页通用确认改查不出现，现 152～169 验证先保存第一份再取消、整组 ID 与三份磁盘字节。现 174～193 验证再次只询问剩余脏稿、单项丢弃、最终关闭和原网页 ID。
- 004 仍校验未提交地址、延迟 Docs 请求次数、三个网页 ID 与激活顺序。补测脏稿取消和再次移交、非活动本地文档与另一编辑器并存、子窗返回两份待重开引用。017 保留系统关闭合并和固定标签草稿，另外核实独立文档子窗关闭不改磁盘。011 保留键盘与主题检查，Escape 和可见的取消按钮都要恢复原文编辑器。
- 008 保留原 269 步映射，现为 288 步，沿用第 14 步加强的被动缩略图检查。旧代理选择改为启用并配置应用代理，返回设置核实端口和主机后再次停用。两次均核对已保存的回执、原文档 ID、活动状态、草稿标记及文件摘要。末尾第 288 步核对原系统交付记录。核对主文档 ID、声明资源范围、只读地址、草稿、保留的旧设置证据、系统目标、显式交付、取消与原文。TC-FILE-OPEN-005、070、071 的资源绘制改用宿主观测，不以作者脚本作为隔离证明。
- 070 原 15～23 与 071 原 15～26 的授权流程随逐页联网和开发来源权限退役。新步骤核验开关和编辑入口不存在，普通文档只能离线预览。回环站点先收一次阳性请求，再核对预览请求为零。070 对比刷新前后保持 ID 且代次上升。071 保留无效输入、原生拒绝未声明参数、取消及丢弃检查，追踪同一草稿和显式重开后的新 ID。三个采样区逐一核对 CSS、PNG 和 SVG 实际颜色，检查真实源文件摘要。

`document_retention.py` 与 `document_retention.json` 固定变更字段、步骤、整条要求及每段新增内容的两侧摘要，未列出的字段保持原样。附加检查只可指向实际结果。全量静态核对 70 个 ID，原 3,567 步及 1,550 个检查点逐项且唯一映射。3,395 步原文不变、148 步迁移、23 步按设计替代、1 步加强。现有 3,811 步、154 条要求和 1,698 个检查点。16 项测试包括删模式、丢夹具、更改旧版输入、弱化文件或窗口断言、结果错位和篡改新增区间。平台实测另见 [Windows 记录](windows-core-checkpoints.md)。

### 01G 独立执行与在线阶段保留

- `check_legacy_qa.py --full` 对照原有 70 个 ID 的 3,567 步和 1,550 个检查点。当前 3,851 步、154 项要求、1,724 个检查点。原步骤中 3,386 项未变、157 项迁移、23 项按设计替代、1 项加强。008 第 59、69 步仅调整 Windows 点击纵坐标（124 → 107，提交 `62cf7bd06`），保留真实点击、取消、单次系统交付与文件摘要检查。独立 Core 用例另计。上方各阶段保留当时的静态数量和实跑环境。
- `check_web_link_core.py --full` 逐项连接 009 的 145 个原步骤与加强版 226 个步骤。新独立 Markdown 路径从 Explorer 真实文件开始，核对取消后重试、单次指定模块、鼠标与键盘菜单、System 持久选择、双击去重、同一地址的书签归属和离线确认。仅点击书签会改变对应最近连接。系统接收器只接受指定的 9 次交付。两个被动日志均须存在，浏览器模拟和实际 Windows 交付只在各自模式内成立。原始在线标签、分窗、签名模块真实交付与出口仍开放。
- `check_mixed_documents.py --full` 核对 002、004、011、017 的 591 个原步骤与 254 个检查点，以及 700 个加强版步骤与 312 个检查点。313 个可独立执行的步骤、148 个检查点与 CLOSE-001、RETURN-001 及既有 OFFLINE-001 关联。单项分离、相邻编辑器、待重开卡片、键盘取消和批量保存的文件摘要均须分别验证。地址草稿、网页 ID、在线历史、Stop、弹窗和跨在线组操作保留给签名插件。
- 所有脚本位于 `scripts/browser-v2/`。静态映射与 [Windows 实跑](windows-core-checkpoints.md#2026-12-29--01g-independent-document-workflows)分开记录。运行器会保留首个操作失败，按逆序关闭已启动的 Browser 夹具，并把额外释放错误单独登记。

### 01C 相邻文件用例的离线边界

TC-FILE-OPEN-009 和 010 属于相邻的文件打开回归，单独计数，不加入 70 个 TC-BROWSER 的冻结台账。以 `06401a814` 的用例为对照，DEC-04 取消本地文档逐页联网、独立代理及按身份授权，D-09 在隔离通过前禁用作者脚本。009 保留前进后退、原始文件校验、目录越界、实际相对资源绘制、慢资源关闭重开，以及应用代理、自定义代理、直连和失效端口的真实对照。预览期间任何新监听事件都失败。010 保留对两个作者按钮的实际点击、父窗口展示原始 URL 和来源、取消与 Escape、外部接收器和草稿所有权检查。记住脚本偏好仍须拒绝执行，内部与系统的旧切换控件均不能出现。允许作者脚本后的主动伪造行为仍需在隔离门槛通过后单独验证。Windows 回执与失败记录见[文件边界检查](windows-core-checkpoints.md#2026-12-29--01c-and-01f-offline-traffic-and-explicit-catalog-loading)。

### Linux 改前回执复核

表格首轮 UNRUN 仍对应当时的运行。后续 [Linux 实测](linux-core-checkpoints.md#linux-legacy-review)按原始检出分别计算。已知用例、平台适用性、已执行和通过四者单独保留。历史成功、未执行、失败或重跑均不能给替代用例签收。

从当前树运行下列命令，每次只指定一个独立且干净的历史检出。提供原始 run 目录，Native 另需保留该检出的 QA release 二进制。重复用例的每次执行分别报告。

```sh
python -B scripts/browser-v2/check_linux_legacy_runs.py \
  --checkout "$checkout" --head "$full_commit" "$checkout"/qa-ui-auto-report/linux-hist-*/run-*
```

每个所选目录都应仅含旧 TC-BROWSER 用例。工具检查回执、源码、运行器、用例摘要、每个已登记文件、所选 ID、步骤和检查点。运行器在写汇总与签发回执时分别取时，报告记录间隔。失败只输出动作和步号，跳过原因仅输出摘要。进程返回 0 表示输入一致，实际执行结果见各项 status。
