# R40–R43 开发台账

基线 `bc6e0b9d5`。分轮整改依据及风险见 [独立复审整改](../../docs-issue/taomni-agent-platform-code-review-bc6e0b9d5.md)。

## 开发与验证边界

- R40：计划批准/取消的持续授权、实时 writer guard、正常批准执行的失败重试；TC-AGENT-015 R4。
- R41：设备 reply epoch、移动工作区受管授权及历史 clone 核对；保留未知操作不重放。
- R42：自动化资金绑定和实时 claim/resume 约束、独立触发器预算、退出证明/费用对账隔离；SQLite v15、TC-AGENT-035 R11。
- R43：刷新路由和请求代次、不可变价格窗口、规范账本/结算绑定；SQLite v16、TC-AGENT-030 R5。

工作区连接曾中断并恢复；保留已有源码修改，未重置工作树。最终检查、实际执行及未验收边界见下。本轮不推送、不触发 GitHub workflow、无真实外部副作用。托管 browser/native/crash-regression/ui-contract、真实账号、供应商发票、跨端进程与签名证据保持未执行。

## 前期已实际取得的证据

- R40 renderer 定向：初始 21/21；跨轮合并时旧 Cron 身份断言失败，R42 更新行为对应断言后再验证。
- R41 reply epoch：红测失败；初步修复后移动端 19/19，非最终快照。
- R42 renderer：两个文件 23/23，新增 scope 退出状态测试后 FleetBudgetCycles 6/6。
- R43 隔离 SQLite：同版有效窗口红测失败，修订后的实际价格/账本源文件定向 9/9；该 harness 的非相关应用连接层不用于证明完整 Core wire/备份验收。
- R43 renderer：乱序刷新/summary 红测 2/2 失败，修复后通过；新增生命周期测试待最终复测。
- 前期完整 Core `cargo check --offline --locked --tests`（限制一个编译 job）：exit 0，5m01s；这是编辑期间的编译快照，不是最终提交 SHA 或执行证据。

## 合并快照与独立提交

- R40 `757fd52c8`；R41 `b16579290`；R42 `fbdc51bd5`。R43 `1f88c44c6` 价格提交包含本接续台账、最终审计及复审报告；独立自审 R41 空 Vault 租约补修 `e316b8bc2`，R40 非成功结算授权谱系补修见本接续后的 HEAD。未修改远端。
- R41 追加共享 Vault admission 的短操作围栏，令子进程 admission 和 no-replace 发布与已初始化 Vault 的撤权互斥；长进程不持有设备锁或 admission mutex。clone 在取得 Vault permit 后重新取得设备锁并核对请求 generation、epoch、路径及来源。尚未初始化 Vault 的非秘密本地工作区兼容路径也持有真实共享 profile lease，排斥首次初始化独占 lease；真实原生首次初始化并发仍需验证；初始化在已有本地操作持有共享 lease 时可能返回 busy/timeout，待该操作终止后重试。提交引用更新或索引同步的结果不能证明时返回 `workspace_outcome_unresolved`，不得自动重试；实际 Git/操作系统退出及设备锁并发需真实原生证据。
- 完整 `pnpm build`：成功（mobile + desktop，存在原有 bundle size/dynamic import 提示）。
- 完整 `pnpm test --maxWorkers=2`：1096 文件通过、2 文件失败；9102 tests passed、2 failed、23 skipped。失败为 `AsrPanel.test.tsx` 独立代理连接与 `FeishuAdapterSettings.test.tsx` 独立代理字段；从精确 `bc6e0b9d5` Git archive 的独立源码快照复跑两文件，17 passed、同样 2 failed，未修改断言。不可将全量套件称为通过。
- 最终合并定向 Vitest（FleetFrozenRun、FleetBudgetCycles、FleetP0bFeatures、orchestrationPricing、OrchestrationPanel、WorkspaceActions、InstanceView）：7 文件、55/55 passed。
- Rust `cargo check --offline --locked --tests`：最终合并快照 exit 0（single job）。一次并行前端 build 期间的编译因生成 mobile-web asset 被替换失败；资源稳定后重跑成功，不计为产品失败。实际 `cargo test --lib` 仍独立记录。
- `pnpm test:tools`：230 passed、0 failed、4 skipped（Windows host/target 缓存恢复、重启安装器 PID、Windows setup 清理，本 Linux 环境条件不满足）；`pnpm check:refactor`：921 native commands、274 facade exports、29 literal events、992 modules、6918 files + 5 documented exceptions，UI lint empty baseline、69 wire commands synchronized，exit 0。
- R43 独立 SQLite 实际源码验证：10 个价格/账本测试及 1 个迁移测试通过；临时 harness 仅用于隔离持久化算法，不能代替完整 Core 备份、网络、授权集成测试。
- QA audit gate：1367 cases / 1367 unique IDs / 0 errors，control coverage 无回退；CI selected plan 与 `--native-release` plan 均生成成功（TC-AGENT-015/030/035、TC-MOBILE-003/022）；R43 checkpoint `dev_contract.py --base bc6e0b9d5 --head 1f88c44c6` exit 0（55 product files、4 QA case files、4 focused unit/test files）。仅 plan/audit，无 GitHub 执行结果。
- 仓库全局 `cargo fmt -- --check` exit 1：57 个文件有基线格式偏差，与本轮改动 Rust 文件交集为零；本轮所有修改/新增 Rust 文件单独 rustfmt check exit 0，未对无关文件做格式重写。
- 完整 Core `cargo test --offline --locked --lib r40_` 得到可执行测试二进制：首次 4 passed / 1 failed，失败为已批准计划失败后产生新 attempt 但旧授权 lineage 仍可解析。保留该断言，追加失败/取消结算、启动失败及 supervisor 非正常结算的事务撤回与历史 lineage 拒绝门禁；最终 `cargo test --lib r40_` 6/6，R31 授权 8/8、`grant_lineage` 3/3，成功结算的已授权异步委派保持原语义。
- 同一完整 Core 单元测试二进制：`r41_` 5/5；`r42_` 5/5；`usage_pricing_tests` 11/11（包括完整 Core backup/reopen）；`usage_pricing_cmd` 4/4（包括真实本地回环 HTTP）；`budget_cycle_tests` 9/9；`grant_lineage` 3/3；`automation_rt::tests` 6/6；`mobile::orchestration_clone::tests` 7 passed / 1 ignored（明确标记必须 hosted native）；`store::upgrade` 4/4（含 v16）、`wire_flows_tests::lifecycle_tests` 3/3；共享 admission `cargo test -p taomni-plugin-services --lib core_work_blocks_revoke_until_its_lease_and_result_are_released` 1/1。各过滤组有重复用例，不相加冒充唯一总数。R41 空 Vault lease 新测首次执行暴露 fixture 提前 drop runtime；保留真实 runtime 所有权和原断言后最终 `r41_` 5/5，不放宽生产门禁。

## 尚未验收的范围

未能为十个问题逐一保存原基线失败执行日志；已保留实际取得的 R40、R41 前端、R43 SQLite/renderer 红测与最终执行证据，其他新增单测的成功不追认缺失的基线执行。

- R40/R41 的 Windows/macOS/Linux native、真实进程退出、设备撤权及 Vault 初始化/锁定并发，TC-MOBILE-003、TC-MOBILE-022 的浏览器/原生执行证据；由于本轮禁止触发 GitHub，保留为已实现待验证。未知 clone 只核对已有证据；无证据且不能确定结果时不重放、不擅自清理。
- R42 老 Run-backed Cron 不隐式继承或挪用原预算，须由用户重新注册独立身份；无真实退出凭证或尚不能对账的费用持续阻塞受影响作用域。真实供应商账户资格证明、精确计量及 provider hard-cap 仍为外部依赖/P2 缺口；不能将配置的资格视为供应商已验收。
- R43 端点/自定义代理/显式清空、请求代次及 Vault epoch 受发布检查保护；Settings 全局代理单独改变而没有新价格刷新请求时，没有统一的全局代理配置 revision，仍需接入统一路由版本机制。历史丢失的旧价格窗口不会凭推测重建，旧不充分证据保留未知。
- 不宣告 P2 全量验收，后续以 final-p0-p2-audit 的 TASK/AC、真实 provider、隔离、业务域、签名和托管验证为准。
