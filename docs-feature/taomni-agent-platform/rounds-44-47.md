# R44–R47 开发台账

基线 `ddf9b14ef`。独立复审根因、生产整改及证据边界见 [独立复审整改](../../docs-issue/taomni-agent-platform-code-review-ddf9b14ef.md)。

本轮范围为 R44（01–03）、R45（04–05）、R46（06–08）和 R47（09–10）。仅使用授权工作区的本地 Git、脚本和验证；不远程推送、不触发 GitHub、不发布、不操作真实外部对象。完整 P0–P2 TASK/AC 与隔离、业务域、真实 provider、签名及托管证据仍以 final-p0-p2-audit 为准。

## 1 · 本地 checkpoint

- R44: `93dd8e03c` — admission / writer / commit fence；驻留 actor、实际 handoff、退出 proof。
- R45: `d124f1dee` — 真实 Git index.lock、CAS、保留并发暂存；持久化移动操作身份、结果、取消、未知禁止重放。
- R46: `0754d8fb5` — 归档独立 Cron 管理、显式凭据闭合、v17 fenced 整轮费用证据。
- R47: 本文所在的接续提交（价格路由版本、关联问题与交付台账）。

## 2 · 逐项状态

| 项 | 已接入生产范围 | 尚待证据或开发 |
|---|---|---|
| 01 | 请求入口/事务/提交授权，实际 Vault 转换和 revocation | native lock/unlock/全部跨进程入口同 SHA 实跑 |
| 02 | 精确 pending actor/dispatch/attempt/handoff，exit proof、slot | hosted managed Linux resident 拒绝；Windows/macOS 真实进程控制 |
| 03 | strict、followup、未知启动，统一退出路径 | 实际 provider 失败/退出/重启，无法证明时继续 quarantine |
| 04 | actual worktree index 排他、HEAD/ref/index 核验及非选中暂存 | linked/native worktree、并发 desktop/mobile 与 Windows 文件发布 |
| 05 | blocking worker、持久 ID/receipt、status/cancel、未知禁止自动重放 | 实际掉线/重启/高延迟、未知操作的人工恢复流程 |
| 06 | 归档独立 Cron 全局 owner 管理、精确独立预算 | historical owner、三端真实 UI/host、实际续期验收 |
| 07 | 显式 key 持久化，未证则拒绝触发、claim/resume | 产品可信 credential connector/账号身份（历史漏存不可推断） |
| 08 | v17 独立完整费用证明；partial/unknown 保守；迟到及更正 | 真实提供商 full-turn final receipt 生产来源与跨账户/真实账单 |
| 09 | Settings 保存代次与严格解析绑定整个价格 publication | 真 Settings native / 实际 proxy/session + 可信外部价表来源 |
| 10 | 主 Agent 二次检查并修复上述关联缺陷 | 独立源码复审工具挂起；不可将未获得证据计为已通过 |

## 3 · 证据状态（仅本地）

已执行的中间快照：R44 入场授权 Rust 4/4；R47 pricing/Settings renderer 定向 29/29；mobile 定向 13/13 与新增 WorkspaceActions 4/4；Fleet 既有测试 23/23，新增 archived manager 所在 FleetBudgetCycles 7/7（修正金额断言后）。QA audit --gate 成功：required 3719、covered_required 2922，shallow 61、orphans 10，无 baseline 回退；不含 release-evidence gate。上述测试含重叠组，不求和，不声称真实 browser/native。最初 pnpm build 缺 initialFocus，修正后发现 locale 文件 809 行，已抽出独立 locale，继续最终验证。最终源码匹配的检查另附在本节。

## 4 · 保持 BLOCKED / 未完成

- B-PROVIDER（真实受控 Provider 两轮、真实身份/账单、真实最终 receipt；需指定版本/授权和托管 runner）；本地无法可信获取的 R46-07/08 不自动解锁。
- B-WIN / B-MAC / B-LINUX（真实平台隔离、退出、签名、升级、工作树索引实跑）；按既有规范托管三端执行。
- B-MOBILE（真实配对、offline/online、撤权/host restart/索引与后台状态核对）；本地 renderer 和临时 HTTP/Git unit 不代替移动端证据。
- B-PRICE（真实 Settings 代理切换与旧请求乱序、签名/可信价表）；本地回环 HTTP 只证明代码路径。
- B-DELIVERY（原 P0–P2 全量 TASK/AC、19 域、42 适配器、11 DB 引擎、签名安装/升级以及真实账号证据继续开放）。逐项后续命令/runner 及证据格式按 delivery / final-p0-p2-audit。无推送、工作流触发、发布及真实外部对象操作。
