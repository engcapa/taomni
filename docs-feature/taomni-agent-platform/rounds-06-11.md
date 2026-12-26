# Agent 平台第六至十一轮开发记录

2026-12-26，分支 `feat/agent-platform-design`，起点 `2b7670dac`。依据[架构方案 §5.2、§14](../taomni-agent-platform-design.md)、[详细设计 §5–11](../taomni-agent-platform-detailed-design.md)、[交付计划 §0.5、§2–3](delivery.md)及[第五轮复审](../../docs-issue/taomni-agent-platform-code-review-2367c5aa2.md)。本页区分已接入的代码、能在本机运行的测试和仍需外部条件的验收。

## 分轮结果

| 轮次 | 改动及入口 | 剩余工作 |
|---|---|---|
| R6 权限与离线答复 | 新建 Fleet 计划选择只读或读写，默认只读。审批可收窄权限，Core 逐阶段验证，拒绝新增执行权。移动端用设备本地不可导出的 AES-GCM 密钥保护持久草稿，存储失效时退到页面内存。代次、Dispatch 或版本变化要求用户复核，禁止自动重放 | 未传 `requestedScope` 的旧协议调用仍保留原默认范围。未缓存问题正文，离线冷启动需要恢复连接后再显示问题。Windows 和 macOS 仍需有效的原生隔离实现和证据 |
| R7 已连接会话 | [live_reads.rs](../../src-tauri/src/orchestration/live_reads.rs) 复用 Core 的数据库、SFTP、对象存储及语言服务句柄。限制主窗口人工确认，拒绝自报会话绑定。读操作在 SQLite 写锁外执行，结束时重验 Vault 代次。`search.local` 增加 Git 提交标题检索，限制普通文件检索的总读取量 | 缺独立 Worker 会话授权、SSH 终端写入、SFTP 写入和全部数据库只读资格证明。未对真实主机发出请求 |
| R8 桌面与手机 | 新建计划可查看 Core 的 42 项适配器支持声明和当前平台的进程树、文件系统及网络隔离探测。声明不证明本机可启动。任务标题栏的“运行工具”可设置和读取 Run 预算、捕获检查点、恢复到新工作树、启动双模型竞速和选择已完成的候选。移动端从授权根选择子目录，支持创建、克隆、读取 HEAD、按文件提交和发送交接请求 | 检查点入口针对项目仓库，当前弹窗只保留本次捕获。移动交接只发布事件，桌面接收并确认、远程安装与升级回归待补 |
| R9 PR 与自动化 | 运行工具提供本地 PR 预览、GitHub 监控启停、UTC Cron 登记与停用。`pr_poll_state` 持久化下次轮询时间和检查摘要。仅比较当前 head 的检查项，重复失败不反复通知，次级读取失败不推进游标。Webhook 使用 Vault 引用 | PR 监控发布唤醒事件。尚无完整的提交、推送、建 PR 分步审批执行链路。API 未提供明确队列字段时不推断排队状态。检查与评审各限 10 页，超限视为读取失败 |
| R10 域执行 | 对象存储可列桶和首屏对象。`server.start` 启动限时回环 HTTP 文本预览，支持查询、停止及 Vault 上锁回收。无真实通道的 `tunnel.start` 不再返回临时端口成功回执 | 对象下载与预签名、隧道、DAP、邮件日历联系人、浏览器 DOM、截图、OCR、语音、MFA、插件调用和本地模型等未闭环。禁止项继续拒绝 |
| R11 远端执行与验收 | [Linux 执行器](../../scripts/remote-executor/remote_exec.py) 接受管理员预登记任务，持久记录启动身份和租约。停止证明要求主进程退出和控制组为空。详见[部署契约](ssh-executor.md) | 本地没有安装、启动或连接真实执行器。跨机、跨平台、升级、签名与发布仍未验收 |

## 使用边界

- `domain.execute` 的会话读取需要 `desktop:main`、`humanConfirmed=true` 和 `targetSessionId`。数据库要求实际引擎匹配，`db.list_tables` 只复用固定目录查询。Redis 仅返回版本。SFTP 只读 home 下单个非隐藏 UTF-8 文件，上限 16 KiB。LSP 只使用已有文档会话，传入工作区 ID、`repoRoot` 和 `path`。这些是 Core 接口，尚无统一的会话授权 UI。
- `server.start` 需要主窗口确认、`serviceKind=http`、`bindAddr=127.0.0.1`、`ttlSecs` 在 1 到 3600 之间和非空 `text`，上限 64 KiB。限一个实例，只接受指定路径的 HTTP/1.1 GET。只传可在本机展示的非敏感文本。`server.status` 和 `server.stop` 使用返回的 `serverId`。
- GitHub 跟踪仅面向 `github.com`。默认公开仓库匿名读取。私有仓库由主机为只读令牌创建种类为 `github-pr-watch` 的 Vault 条目，将 `TAOMNI_GITHUB_TOKEN_REF` 设为该条目的 `vault:<UUID>` 引用。无效引用不降级匿名访问。使用 Settings 代理，解析失败时跳过该次轮询，不跟随重定向。
- v9 迁移会停用带明文 `secret` 的旧 Webhook 并移除该字段。升级前先轮换密钥，在 Vault 创建种类为 `orchestration-webhook` 的条目。重新调用 `trigger.register`，使用 `kind=webhook`、原项目与触发器标识、目标、Agent、基线、时区、调度字段及 `secretRef=vault:<UUID>`。归属由 Core 从当前主体取得。旧记录归属不匹配时用新 ID 并在来源端更新地址。已归档的数据库副本仍需按敏感数据处理。

## 本地验证

- `pnpm build` 通过。桌面与移动端 TypeScript、契约、边界、文件大小、UI lint 与两端 Vite 构建通过。Vite 有分块大小及动态导入提示。线协议维持 66 条。
- 聚焦 Vitest 7 个文件，70 项通过，含 Web Crypto 实际加解密与篡改拒绝、模拟 IndexedDB 事务、跨设备和代次冲突、移动 Git 提交绑定、预算精度和恢复目标。`pnpm test:tools` 229 项通过，4 项平台条件跳过。
- `python3 -B -m unittest discover -s scripts/remote-executor` 11 项通过。覆盖持久幂等、强制命令解析、任务映射变化、续租与过期、启动前停止、退出及控制组证据。进程与控制组使用测试替身。
- `cargo test --offline --locked --lib orchestration` 130 项通过，0 失败，9 项忽略。另有 `runtime::bootstrap::tests` 14 项通过、`mobile::im_adapter::commands_tests` 8 项通过，扣除 5 个重复用例，Core 共 147 项通过。`taomni-cli` 另有 5 项通过。
- 9 个忽略项中 5 个需要匹配的 CLI 和 Linux UDS，3 个需要一次性数据库，1 个是崩溃测试的内部子进程入口。按仓库规则留给受信环境。
- Webhook 测试首次直接初始化 Vault 时缺少插件服务授权，返回 `VAULT_LOCKED`。测试改用生产 `initialize_vault`，并断言配置中不含明文、锁定时返回 401、解锁后同投递成功且再次重放去重。修复后完整编排过滤器复跑通过。
- 本轮 Rust 文件格式检查和 `git diff --check` 通过。全仓 `cargo fmt -- --check` 在未修改的 `src/backup`、`src/browser` 和 `vendor/ironrdp-*` 存在既有差异。
- `cargo test --offline --locked --test integration --no-run` 编译通过。一次并行编译引用了被 Vite 替换的旧移动资源，后续以移动资源构建完成后的串行复核为准。

## QA 范围与待托管验证

- `qa_ui_auto.audit --gate` 通过。1,364 个用例，5,517 个控件，目录同步，0 个错误。基线保留 10 个未登记选择器。对 `2b7670dac` 和 `aa0f33eb6` 分别检查开发契约，按 `TC-AGENT-001` 至 `TC-AGENT-034`、`TC-WS-011` 和 `TC-MOBILE-003` 规划三端 browser 与 native-release 分片。`TC-AGENT-034` 仅适用 Linux 原生。
- `TC-AGENT-033` 新增能力目录、写权限上限、只读审批选择和精确预算回读。`TC-MOBILE-003` 新增新配对设备只可观察的原生 PWA 断言。两项沿用既有 CI policy 和 dependencies。静态审核与分片规划不能作为运行回执。
- 按 [delivery.md §0](delivery.md#progress) 保留三端 browser、native-release、ui-contract、完整 crash-regression、集成测试执行、Windows 与 macOS 系统能力、真实模型两回合及账单、一次性数据库、跨机 SSH、IM、第三方 MCP、GitHub 长跑和 G1–G11 签名发布的缺口。本轮未推送、派发工作流、发布或向真实外部对象发送请求。
