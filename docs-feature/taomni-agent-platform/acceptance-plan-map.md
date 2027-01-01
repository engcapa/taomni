# 早期验收计划与已登记用例

接续 [交付计划 §3](delivery.md) 和[逐项证据 §3](runtime-evidence-audit.md)。以下 18 个早期编号涉及 19 项 AC。TC-ORCH-001 分别核对无显示运行时和调度时序，任一项的记录都不能替另一项签收。

早期编号没有对应的可派发用例。各行列出已登记入口中与当时要求直接相关的部分。B 为浏览器声明，N 为原生声明，BN 为两种模式均登记。U 为单元或契约要求。原计划要求原生而目前只有浏览器入口的，浏览器只说明操作路径。所有行均保留独立验收，没有整项等价结论。

| 计划 | 核验 | 条件 | 原层级 | 已登记入口 | 可核对的部分 | 仍须独立验证 |
|---|---|---|---|---|---|---|
| TC-ORCH-001 | V-01 | AC-01 | U/N | TC-MOBILE-003(N)、TC-AGENT-013(N) | 无显示启动、重启恢复 | 第二写者竞争、关主窗口后继续、退出残留及还原后旧代次 |
| TC-ORCH-001 | V-02 | AC-02 | U/N | TC-AGENT-006(B)、TC-AGENT-019(N)、TC-AGENT-318(B) | 回答、取消与并发槽位设置 | 单槽三任务的原始事件、父子等待、Gate 冲突、峰值、取消与退避 |
| TC-ORCH-005 | V-03 | AC-03 | U/N | TC-AGENT-131(B)、TC-AGENT-141(B)、TC-AGENT-143(B) | ACP、Codex 与 Claude 的决议和恢复界面 | 固定程序的两轮真实会话、拒写、恢复身份，另核对 ACP v2 |
| TC-ORCH-003 | V-04 | AC-04 | U/N | TC-AGENT-013(N)、TC-AGENT-039(B)、TC-MOBILE-003(N) | 重启、离线配置与无显示入口 | 双系统主体与配置隔离、管道或 UDS、过期租约、CLI 重定向 |
| TC-ORCH-004 | V-05 | AC-05 | U/N | TC-AGENT-011(B)、TC-AGENT-012(B)、TC-AGENT-014(B)、TC-AGENT-216(B) | 效果核对、阻止盲重试、保留副本 | 崩溃点、断流、重复完成及目标端计数，核实原进程退出 |
| TC-ORCH-006 | V-06 | AC-06 | U/N | TC-AGENT-330(BN)、TC-AGENT-180(B)、TC-AGENT-LIBRARY-01(N) | 保密文件、认证审批与本地库 | 父授权回收、一次授权重用、隔离拒绝、锁库和逐域信息流 |
| TC-ORCH-002 | V-07 | AC-07 | U/B/N | TC-AGENT-004(B)、TC-AGENT-005(B)、TC-AGENT-033(N) | 批准、拒绝与计划取消 | 两端竞争、变化后旧预览、超时及最终效果次数 |
| TC-ORCH-009 | V-08 | AC-08 | U/B/N | TC-AGENT-018(B)、TC-AGENT-024(B)、TC-AGENT-025(B)、TC-AGENT-027(B) | 侧栏、收件箱与上下文切换 | 五入口同一运行、窄窗与分离、三端主题、字号、双语及输入法 |
| TC-ORCH-007 | V-09 | AC-09 | U/B/N | TC-AGENT-007(B)、TC-AGENT-026(N)、TC-AGENT-170(B)、TC-AGENT-204(B) | 批注、重启、工作树准备和冲突保留 | 双根并发、真实索引、改名重锚、两版本批注与发回记录 |
| TC-ORCH-010 | V-10 | AC-10 | U/B/N | TC-AGENT-030(B)、TC-AGENT-073(N)、TC-AGENT-076(N)、TC-AGENT-338(B)、TC-AGENT-346(B) | 用量账本、订阅、无日志估算和价表轮转 | 同一会话跨来源、半行和轮转、fork、夏令时、签发与对账差量 |
| TC-ORCH-008 | V-11 | AC-11 | U/N | TC-AGENT-051(B)、TC-AGENT-052(B)、TC-AGENT-053(B)、TC-AGENT-242(B) | PostgreSQL、MySQL、Redis 的指定读取 | 逐个引擎和连接器的服务端身份、受限读取、重连、取消、越权写前后 |
| TC-ORCH-011 | V-12 | AC-12 | U/B/N | TC-AGENT-266(B)、TC-AGENT-286(B)、TC-AGENT-347(B) | 收件人、字段选择和两种读取问题分类 | 生产来源逐项证明、撤权、开发树独立执行、收件与 PR 结果 |
| TC-ORCH-012 | V-13 | AC-13 | B/N | TC-AGENT-032(BN)、TC-MOBILE-003(N)、TC-MOBILE-024(B) | 接班入口、无显示进程和离线草稿 | 真设备配对、建工作区、clone、提交、接续与撤销后拒绝 |
| TC-ORCH-013 | V-14 | AC-14 | U/N | TC-AGENT-038(B)、TC-AGENT-093(B)、TC-AGENT-249(B) | 暂扣、触发周期与连续结算 | 并发预留、重复 webhook、夏令时、连续 PR 评论、告警与账期取证 |
| TC-ORCH-014 | V-15 | AC-15 | U/N | TC-AGENT-268(B)、TC-AGENT-RATES-01(N)、TC-AGENT-296(B)、TC-AGENT-MODULE-01(N) | 汇率摘要和模块变更 | 新旧 Core 与签名清单、目录和离线包的交叉升级、停用、权限下限 |
| TC-ORCH-015 | V-16 | AC-16 | U/N | TC-AGENT-032(BN) | P3 开关与远端状态 | 三套独立环境中 SSH 断线、未知 IM、外部 MCP 过期与资源隔离 |
| TC-ORCH-016 | V-17 | AC-17 | U/N | TC-AGENT-013(N)、TC-AGENT-036(B)、TC-AGENT-337(B)、TC-AGENT-342(B) | 重启、冻结与 Windows 恢复指引 | 同一版本链的升级两次、还原、降版、卸载、CLI 配对、PATH 和旧授权 |
| TC-ORCH-017 | V-18 | AC-18 | U/B/N | TC-AGENT-035(B)、TC-AGENT-048(B)、TC-AGENT-298(B)、TC-AGENT-CATALOG-01(N)、TC-AGENT-CLINE-01(N) | 竞速、受控终端与预设入口 | 42 项固定版本逐项兼容、原生子任务、断线移交、部分 checkpoint 和 PR |
| TC-ORCH-018 | V-19 | AC-19 | U/B/N | TC-AGENT-060(B)、TC-AGENT-177(B)、TC-AGENT-203(B)、TC-AGENT-262(B)、TC-AGENT-278(B) | 模型流、远端读取、隧道、对象与本地目录 | 逐域核对取消、停止 I/O、代理拒绝直连、重启续传、停用和残留 |

从仓库根执行 `python3 -B scripts/check-orchestration-coverage.py --inspect-plan TC-ORCH-001` 可查看该计划的两项分解。检查同时核对原层级、条件编号、登记模式、用例依赖和证据表。不会启动应用或调度工作流。
