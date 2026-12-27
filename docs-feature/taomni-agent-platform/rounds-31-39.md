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
- Rust 合并初次编译发现 E0502（委派 turnMode 借用），已修复；最终复审后的编译、单元和 integration 编译结果单列，不以定向旧测试替代。

## 2. 后续工作包及验收状态

以下工作包必须以真实生产能力为结束条件，并逐项同步到 [最终审计](final-p0-p2-audit.md)。不得把可编写的代码归入环境 BLOCKED。对应账号、系统、托管或签名证据不能替代尚无实现的执行器。

| 轮次 | 目标 / 依赖边界 | 状态 |
|---|---|---|
| R32 | 三端隔离、可信 Provider 网络、身份租约与真实协议 | 待开发；先证明隔离，不允许共享宿主网络降级 |
| R33 | 独立 Worker session、逐对象 DB/Redis/HBase、固定 SSH/terminal | 待开发；主窗口会话不能冒充 Worker 独立身份 |
| R34 | 受控工作区执行、文件传输、LSP/Git、多源搜索及跨域交接 | 待开发 |
| R35 | 移动监督与接续、真实 Agent/PTY、子任务、竞速/checkpoint/PR | 待开发 |
| R36 | 真实账户预算、价格/账单、Cron/Webhook/PR 与委派闭环 | 待开发；R31 风险修补不等同真实账户对账 |
| R37 | 对象存储/文档/Viewer/DAP/隧道/本地模型与 scoped plugin RPC | 待开发 |
| R38 | 个人域、独立无登录态浏览器、可信媒体选择与 MFA broker | 待开发；缺可靠隔离及本人授权时保持禁用 |
| R39 | TASK/AC/19 域/42 预设/11 DB 全量再核查、性能、迁移及发布 | 未开始；不得仅因轮次截止宣称 P2 全量完成 |

## 3. 验证及授权

本轮不推送、不触发远端工作流、不发布，不读取个人凭据；托管 browser/native/真实实例、系统隔离与签名发行仍待用户授权后在同 SHA 取证。保留 TC-AGENT-001–036、TC-WS-011、TC-MOBILE-003 及原断言。仅运行仓库允许的本地单元、合同、静态、格式与构建检查，integration 仅编译。
