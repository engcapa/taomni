# Taomni Agent 平台 R31–R39 开发与证据台账

基线：`5a22afdd4`（R30）；开工时 `feat/agent-platform-design` 工作树干净。
本台账以 [TASK / AC](delivery.md)、[R30 全量审计](final-p0-p2-audit.md) 和实际生产调用链为准，保留 §5.2 硬禁用边界及 P3 历史回归，不以目录、探针、构建、静态规划或模拟回执签收功能。

## 1. R31 · 最新评审整改

逐项源码、回归与剩余风险见 [R31 整改记录](../../docs-issue/taomni-agent-platform-code-review-20261227-r31.md)。该记录区分：未完成开发、实现待验证、外部条件阻塞及已验收。无对应新 SHA 的托管原生回执时，所有相关 AC 仍开放。

### R30 Vitest 遗留对照

| 遗留失败 | R30 记录 | R31 开发期间复测 |
|---|---|---|
| Java / TypeScript navigation in distinct, named group tabs | 全量失败；定向通过；组合有不稳定失败 | 当前源码两项均通过；R22 隔离源码定向通过，不足以证明已根治全量不稳定性 |
| Workspace editor unsaved buffer / original disk hash | 全量失败；定向通过 | 当前源码通过；R22 隔离源码定向通过 |
| Feishu independent proxy | R22 隔离源码复现同错误 | 当前仍失败，代理字段为空；保留断言 |
| ASR independent proxy / HF | R22 隔离源码复现同错误 | 当前仍失败，未显示 Connected；保留断言 |

四文件组合当前结果：**272 passed / 2 failed / 19 skipped**；R22 隔离源码的三种语言导航与恢复草稿定向共 **4 passed / 270 skipped**。没有以这些检查替代 R30 全量结果，也没有修改无关设置或编辑器断言。

### R31 本地检查（按实际运行范围）

- Fleet 定向 Vitest：`FleetFrozenRun` / `FleetP0bFeatures` 20/20；移动端定向 Vitest 8/8；工具测试 230 passed / 4 skipped / 0 failed。
- `pnpm check:refactor` 通过（921 native commands、274 facade exports、29 literal events、69 orchestration wire commands；空 UI lint 例外基线）。后续复审增量仍需重新检查。
- `pnpm build` 完成 TypeScript、refactor gate、移动及桌面 Vite 生产构建；仅现有 Vite 导入/分包警告。
- QA catalog 新增两个稳定 Cron 控件 ID；`audit --gate` 通过，原有十项 orphan 未增长。38 个选定 case 三平台 browser/native-release CI plan 生成 9 个执行条目 / 0 gaps / 0 unreviewed；该计划不代表用例实际运行。
- Rust 合并初次编译发现 E0502（委派 turnMode 借用），已修复。R31 本地源码 checkpoint `7ae287b53`；随后测试构建报 `ApiError` 缺少 `Debug`（两处测试已修正、不修改错误契约）以及与移动前端生成资源同时构建导致的旧 `include_bytes` 资产路径失效（前端生产构建已结束）。最终复审后的 Rust 单元与 integration 编译仍须实际取证，不以 checkpoint/旧编译替代。
- 后续提交 `753ce1e95` 修正移动测试类型，`322856b18` 为独立 R32 IPC 增量。`cargo check --offline --locked --test integration` 返回 0（只编译）。合并 Rust 回归 211 passed / 3 failed / 11 ignored；预算、授权、委派、PR 与 IPC 定向项通过；另对精确 mobile clone cancel/deadline 两项运行已编译 unit 二进制，2/2 通过。三项失败不可当作通过：两个下载测试默认临时目录受本机 umask=0002 影响被生产规则拒绝，改为明确私有 fixture 并新增组可写拒绝负例；旧 D5 用例（宽筛选误纳入既有跨进程测试）暴露 Frozen Run 遮蔽 EffectUnknown 的回归，恢复错误优先级并新增纯 SQLite 状态保持测试，不修改 D5 原断言；不再本地执行 D5，留托管复测。修正后的定向套件正在复测。
- 提交后 `dev_contract --base origin/main --head HEAD` 返回 0；R32 对应静态审核 1366 个唯一用例、0 个错误、catalog 检查通过，TC-AGENT-013 计划成功。未派发远端工作流。

## 2. 后续工作包及验收状态

以下工作包必须以真实生产能力为结束条件，并逐项同步到 [最终审计](final-p0-p2-audit.md)。不得把可编写的代码归入环境 BLOCKED。对应账号、系统、托管或签名证据不能替代尚无实现的执行器。

| 轮次 | 目标 / 依赖边界 | 状态 |
|---|---|---|
| R32 | 三端隔离、可信 Provider 网络、身份租约与真实协议 | 部分实现：Windows Named Pipe 双向 SID / logon LUID / session、精确受保护 DACL 及单实例检查；实际跨账户、discovery/profile ACL、AppContainer、macOS/Linux 隔离和 Provider 仍开放 |
| R33 | 独立 Worker session、逐对象 DB/Redis/HBase、固定 SSH/terminal | 待开发；主窗口会话不能冒充 Worker 独立身份 |
| R34 | 受控工作区执行、文件传输、LSP/Git、多源搜索及跨域交接 | 待开发 |
| R35 | 移动监督与接续、真实 Agent/PTY、子任务、竞速/checkpoint/PR | 待开发 |
| R36 | 真实账户预算、价格/账单、Cron/Webhook/PR 与委派闭环 | 待开发；R31 风险修补不等同真实账户对账；旧 Run 已结算后 `diff_review.rs` 创建跨 Run revision 需重新绑定/审批来源 Run 专属预算 |
| R37 | 对象存储/文档/Viewer/DAP/隧道/本地模型与 scoped plugin RPC | 待开发 |
| R38 | 个人域、独立无登录态浏览器、可信媒体选择与 MFA broker | 待开发；缺可靠隔离及本人授权时保持禁用 |
| R39 | TASK/AC/19 域/42 预设/11 DB 全量再核查、性能、迁移及发布 | 未开始；不得仅因轮次截止宣称 P2 全量完成 |

## 3. 验证及授权

本轮不推送、不触发远端工作流、不发布，不读取个人凭据；托管 browser/native/真实实例、系统隔离与签名发行仍待用户授权后在同 SHA 取证。保留 TC-AGENT-001–036、TC-WS-011、TC-MOBILE-003 及原断言。仅运行仓库允许的本地单元、合同、静态、格式与构建检查，integration 仅编译。

## 4. R32 实际增量 · Windows IPC

`taomni-profile-locks::windows_identity` 读取真实 Win32 OS access token，绑定 user SID、AuthenticationId LUID 与 session。`listener_win.rs` 通过当前 SID 建立受保护的精确 GR/GW DACL、单实例限制及远程拒绝，校验实际管道权限和连线进程身份，在消费帧前另核验实际 writer token 并同步撤回 impersonation；`taomni-cli::transport_identity` 在发送任何 lease 数据之前用相同身份/实际 DACL 门槛验证服务端，使用 identification-only 安全 QoS。跨 RunAs/不同 logon 可能被有意拒绝。托管原生命名管道测试保留原断言并加入 GA ACL、匿名 writer 与 secondary instance 负例；真正不同 SID/LUID 的 fixture 尚无证据。复制实际 CLI、shared crate 及仓库锁文件至隔离临时环境的 Windows GNU `cargo check --offline --target x86_64-pc-windows-gnu -p taomni-cli --tests` 成功；完整 Windows Core 构建/真实原生执行未做。discovery 文件和 profile 目录 ACL、Windows AppContainer/restricted SID broker、macOS 隔离、Linux 可信网络中介、驻留 Provider 身份绑定复核与 ACP v2 均是未完成开发，不因此项身份补强而签收 TASK-03/06/07c 或 AC-04/06。

R33 源码调查发现现有数据库桌面连接不可复用为 Worker 独立身份；Redis ACL WHOAMI 不能证明命令/对象权限或取消，不能只靠成功 GET 签收。后续优先独立 PostgreSQL 保存会话、最小权限角色、验证 TLS、对象级授权与固定目录读取、绑定 backend PID/开始时间的取消及明确 egress/用户审批；当前尚未实施，不列为外部环境阻塞。
