# Agent 平台第十二至十六轮开发记录

2026-12-26，分支 `feat/agent-platform-design`，起点 `835fe975b`。设计依据为[架构方案 §5.2、§14](../taomni-agent-platform-design.md)、[详细设计 §5–11](../taomni-agent-platform-detailed-design.md)和[交付计划 §0.5、§2–3](delivery.md)。前序行为见[第六至十一轮记录](rounds-06-11.md)。以下范围对应本地源码和验证结果，产品验收仍需相同源码的托管证据。

本轮源码提交包括 `8b0d16958`（受管进程、预算、恢复与 CLI）、`41f520cd3`（交接与 Git 交付）、`5f26d7fa1`（桌面、手机与 QA）和 `f2e9a3aa1`（托管集成入口）。

## 分轮结果

| 轮次 | 使用入口与实现 | 已知边界 |
|---|---|---|
| R12 执行隔离与受控读取 | [provider_guard.rs](../../src-tauri/src/orchestration/provider_guard.rs) 负责 Fleet 外部进程新建和恢复。清空继承环境，限制挂载，按派发分离 HOME 和租约，原子更新租约。运行工具可向当前 Worker 单次释放 Redis 版本 | Linux 限定。宿主缺少隔离能力时拒绝启动。共享范围只有已核验版本快照 |
| R13 预算 | [run_budget.rs](../../src-tauri/src/orchestration/run_budget.rs) 接入 `budget.set` 和 `budget.status`。运行工具可设置 Run 总额、单轮金额和模式。阻塞原因在回读时显示 | Claude Code 启动参数支持上限。预留模式实际费用可能超过金额。已有活动派发和竞速任务不被重配 |
| R14 恢复与错误处理 | [supervisor_actors.rs](../../src-tauri/src/orchestration/supervisor_actors.rs) 在发出答复前检查恢复结果。过滤带有不匹配线程或回合标识的 Codex 通知。ACP 区分 v1 提示返回和 v2 状态更新，报告错误与断流 | Claude 恢复要求在首条答复前 8 秒内收到匹配会话的初始化帧。只在输入后才给出初始化帧的版本会被拒绝。真实版本与登录态待验 |
| R15 手机接续与 Git | [mobile_handover.rs](../../src-tauri/src/orchestration/mobile_handover.rs) 持久化移动交接，[pr_delivery.rs](../../src-tauri/src/orchestration/pr_delivery.rs) 和 [pr_remote.rs](../../src-tauri/src/orchestration/pr_remote.rs) 分步执行，[pr_revision.rs](../../src-tauri/src/orchestration/pr_revision.rs) 消费 PR Watch 唤醒 | 交接只切换视图。GitHub 使用专用 Vault 凭据，真实网络交付待验。修订只生成待审计划 |
| R16 回归与托管入口 | [核心流程单测](../../src-tauri/src/orchestration/lifecycle_tests.rs)、[Linux 隔离集成场景](../../src-tauri/tests/integration/orchestration_provider_guard.rs)、桌面与移动端单测、QA 用例和[手动工作流](../../.github/workflows/qa-orchestration.yml) | 集成场景仅编译。托管流程没有派发，不具备运行回执 |

## 运行条件与迁移

- SQLite v10 增加 `mobile_handovers`、`pr_delivery`、`pr_revision_queue`。备份移除移动交接和未批准的交付预览。已批准但结果未定的记录保留供核查，旧代次不能继续执行。升级前保留受保护的备份，v9 旧 Webhook 的密钥轮换要求仍见前序记录。
- 受管 Provider 使用 `/usr/bin/bwrap --unshare-all`、私有 `/tmp`、只读系统文件、指定工作树和单派发的运行时文件。工作树依据审批只读或可写。程序及依赖必须在可见挂载内。宿主 `TAOMNI_ORCH_PROVIDER_NETWORK=allow` 会共享宿主网络，不提供域名过滤。默认关闭。个人登录目录和常规环境令牌不会继承。真实登录、私有 HOME 留存治理和跨平台隔离仍需补齐。
- 主窗口对活跃 Worker 输入已连接 Redis 会话 ID 并确认后，Core 固定 Run、派发、epoch、Vault 代次和目标会话。Worker 通过 `taomni-cli orchestration redis-version --session-id <ID> --lease-stdin --json` 领取，租约从标准输入传入。快照限 60 秒、一次、仅内存。不会发出连接句柄、原始凭据或任意查询权限。
- `scopeKey=run:<ID>` 的 `limitNano` 与 `turnNano` 都使用十进制整数字符串，十亿单位等于一美元。单轮金额须为正且不超过总额。省略单轮配置只调整总额。新计划若因无可用上限而阻塞，检查 `blockReason`。选择 `strict` 时，Claude Code 使用 `--max-budget-usd`。Codex、ACP 及 Codex 验证阶段不支持此限制。只有接受超支风险才改用 `reserve`。预留不能证明实际账单金额。
- 具备 operate 权限的手机选择与 Run 绑定的工作区并发起交接。同设备重复请求复用待处理记录，5 分钟失效。桌面主窗口接受后选择关联任务，拒绝则保留原视图。手机刷新查看结果。交接不会授予执行权、自动提交或恢复任务。

## Git 交付操作

1. 在 Run 绑定的仓库配置本地 Git 身份，保留本地基线分支，切换到独立功能分支，先自行审查并暂存要提交的内容。主窗口打开运行工具，输入单独的标题。标题上限 240 个 UTF-8 字节，不自动复制任务目标。预览显示分支、对象 ID 和路径列表，仍需人工检查文件内容。
2. 每一步各自预览和批准。预览 120 秒内有效，绑定主体、实例、代次、仓库、分支、暂存树和 HEAD。提交通过 `commit-tree` 和带旧值的 `update-ref` 更新分支，保留未暂存修改。取消预览不会移动分支。缺 Git 身份时先配置再重新预览。
3. 推送或建 PR 要求填写 `owner/repo`，origin 推送地址为 `https://github.com/<owner>/<repo>.git`，远端基线与本地基线一致。主机配置 `TAOMNI_GITHUB_DELIVERY_REF=vault:<UUID>`，条目类型为 `github-pr-delivery`，与监控令牌分开。沿用 Settings 代理，关闭重定向。推送只接受从远端现有分支或新分支基线开始的单个非合并提交，包上限 16 MiB。禁止强推和自动合并。
4. 若结果未确认，使用“核对上次结果”。重启后可从同一个 Run 核对未决操作。核对只读目的端，未确认时阻止同仓库同一步重发。如目标已移走，仍需人工查验。保留操作记录，不要以重发代替核对。
5. PR Watch 唤醒时，只有本地已经具备对应提交且监控仍有效，才创建等待审批的只读计划。不会自动拉取远端、把评论正文作为指令、自动推送或合并。

## 本地检查与验收缺口

- 编排单元 139 项通过、9 项忽略。移动命令 8 项、bootstrap 14 项通过，扣除 5 个重复用例，Core 共 156 项通过。CLI 另有 6 项通过。集成目标使用 `cargo test --offline --locked --test integration --no-run` 编译。忽略项包括 5 个 Linux UDS/CLI 场景、3 个一次性数据库及 1 个崩溃子进程入口。
- 桌面及移动前端类型检查、两端 Vite 生产构建、聚焦 Vitest 5 个文件 60 项、远端执行器 Python 单测 11 项通过。工具测试 230 项通过、4 项按平台跳过。Vite 仍有配置兼容和分块大小提示。
- `pnpm check:refactor` 验证 921 条原生命令、68 条编排线命令和空 UI 例外基线。CLI 检查区分嵌套域动作和线命令，补充正负用例。变更 Rust 文件格式和差异空白检查通过。全仓 `cargo fmt -- --check` 仍报告本轮未改的 backup、browser 和 vendor/ironrdp 格式差异。
- QA 静态审计覆盖 1,364 个用例和 5,533 个控件，0 错误，保留 10 个未登记选择器。TC-AGENT-033 增加预算输入边界、单独标题、预览取消及真实暂存提交路径。TC-MOBILE-003 检查仅观察设备不显示操作和交接控件。获授权设备双端实跑仍待补。
- 提交后对 `835fe975b` 和 PR 总基线 `aa0f33eb6` 分别检查 `dev_contract`。按 [delivery.md §3.2](delivery.md) 展开 TC-AGENT-001 至 034、TC-WS-011 和 TC-MOBILE-003，规划 9 个托管分片。检查源码 SHA、未审核项、能力缺口和平台适用范围。工作流 YAML 与运行脚本在本地仅做静态检查。
- 托管环境需提供可运行 bubblewrap 的 Linux runner。手动工作流需要先在默认分支可用，再选择待验源码。对照源码 SHA、CLI 摘要和各场景结果，检查实际隔离、预算恢复、DAG 产物和 1/3/5 Worker 运行数据。该入口不替代三端 UI 测试。
- **BLOCKED** 项按[交付计划 §0](delivery.md#progress)保留。包括三端 browser 与 native-release、ui-contract、完整 crash-regression、真实模型及双源账单、一次性数据库、SSH/IM/MCP 与 GitHub 联调、正式安装升级回滚和 G1–G11。Windows、macOS 的受管外部 Provider 另有实现缺口。本轮未推送、派发工作流、发布或访问真实外部业务目标。
