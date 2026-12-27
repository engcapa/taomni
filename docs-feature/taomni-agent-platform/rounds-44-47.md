# R44–R47 开发台账

基线 `ddf9b14ef`。独立复审根因、生产整改及证据边界见 [独立复审整改](../../docs-issue/taomni-agent-platform-code-review-ddf9b14ef.md)。

本轮范围为 R44（01–03）、R45（04–05）、R46（06–08）和 R47（09–10）。仅使用授权工作区的本地 Git、脚本和验证；不远程推送、不触发 GitHub、不发布、不操作真实外部对象。完整 P0–P2 TASK/AC 与隔离、业务域、真实 provider、签名及托管证据仍以 final-p0-p2-audit 为准。

## 1 · 本地 checkpoint

- R44: `93dd8e03c` — admission / writer / commit fence；驻留 actor、实际 handoff、退出 proof。
- R45: `d124f1dee` — 真实 Git index.lock、CAS、保留并发暂存；持久化移动操作身份、结果、取消、未知禁止重放。
- R46: `0754d8fb5` — 归档独立 Cron 管理、显式凭据闭合、v17 fenced 整轮费用证据。
- R47: `fbc66d963`（价格路由版本、关联问题与交付台账）。

## 2 · 逐项状态

| 项 | 已接入生产范围 | 尚待证据或开发 |
|---|---|---|
| 01 | 请求入口/事务/提交授权，实际 Vault 转换和 revocation | native lock/unlock/全部跨进程入口同 SHA 实跑 |
| 02 | 精确 pending actor/dispatch/attempt/handoff，exit proof、slot | hosted managed Linux resident 拒绝；Windows/macOS 真实进程控制 |
| 03 | strict、followup、未知启动，统一退出路径 | 实际 provider 失败/退出/重启，无法证明时继续 quarantine |
| 04 | actual worktree index 排他、HEAD/ref/index 核验及非选中暂存 | linked/native worktree、并发 desktop/mobile 与 Windows 文件发布 |
| 05 | blocking worker、持久 ID/receipt、status/cancel、CAS 前候选 HEAD/ref/index 摘要、未知禁止自动重放 | 实际掉线/重启/高延迟、未知操作的人工恢复流程 |
| 06 | 归档独立 Cron 全局 owner 管理、精确独立预算 | historical owner、三端真实 UI/host、实际续期验收 |
| 07 | 显式 key/null 持久化、旧缺失禁止执行，owner 确认保持暂停并单独恢复；未证则拒绝触发、claim/resume | 产品可信 credential connector/账号身份（历史漏存不可推断） |
| 08 | v17 独立完整费用证明；partial/unknown 保守；迟到及更正 | 真实提供商 full-turn final receipt 生产来源与跨账户/真实账单 |
| 09 | Settings 保存代次与严格解析绑定整个价格 publication | 真 Settings native / 实际 proxy/session + 可信外部价表来源 |
| 10 | 主 Agent 二次检查并修复上述关联缺陷 | 独立源码复审工具挂起；不可将未获得证据计为已通过 |

## 3 · 证据状态（仅本地）

已执行的中间快照：R44 入场授权 Rust 4/4；R47 pricing/Settings renderer 定向 29/29；mobile 定向 13/13 与新增 WorkspaceActions 4/4；Fleet 既有测试 23/23，新增 archived manager 所在 FleetBudgetCycles 7/7（修正金额断言后）。QA audit --gate 成功：required 3719、covered_required 2922，shallow 61、orphans 10，无 baseline 回退；不含 release-evidence gate。上述测试含重叠组，不求和，不声称真实 browser/native。最初 pnpm build 缺 initialFocus，修正后发现 locale 文件 809 行，已抽出独立 locale，继续最终验证。最终源码匹配的检查另附在本节。

### 3.1 · 已取得的最终 R47 源码检查（`fbc66d963`）

| 本地检查 | 实际结果 |
|---|---|
| `pnpm build` | 通过，含 tsc、mobile-web production、desktop Vite production；有既有 chunk/dynamic import 警告 |
| `pnpm check:refactor`（构建内） | 通过，921 native commands / 274 facade exports / 29 events；992 implementation modules；6926 files；空 UI lint 例外基线；70 wire commands |
| 定向 Vitest（7 files） | 51/51，通过；FleetBudgetCycles / FleetP0bFeatures / AppProxyPanel（含 queue）/ orchestrationPricing / WorkspaceActions / mobile OrchestrationPanel |
| `pnpm test:tools` | 234 项，230 通过、4 skip、0 失败；最终提交后重跑 |
| `rustfmt --check` changed files | 45/45 通过；全仓 `cargo fmt --all -- --check` exit 1，57 个既有非本轮文件仍有历史格式差异，与开工记录数量相同，不做全仓重排 |
| `dev_contract --base ddf9b14ef --head HEAD` | exit 0，52 product files / 3 QA cases / 1 focused test file |
| `audit --gate` | exit 0，required 3719、covered 2922、shallow 61、orphans 10；baseline 无倒退；未请求 release evidence |
| `ci plan --scope selected --case-ids TC-AGENT-030,TC-AGENT-032,TC-AGENT-033,TC-AGENT-035 --platforms linux,windows,macos --modes browser,native --native-release` | exit 0；6 组（各平台 browser 030/032/035，native 032/033），gaps=0、unreviewed=0；仅本地 plan |
| `git diff --check ddf9b14ef HEAD` | exit 0；四轮本地 checkpoint，执行后工作树干净 |

R47 后续精确 stale-rejection 复审补丁仅修改 supervisor_resident 与回归；上述检查匹配 fbc66d963，后续补丁重新核对格式、契约及 Rust 单测。首次完整 Rust 测试构建未进入用例：并行 mobile-web 构建替换了哈希资源，生成 mobile_assets.rs 仍引用旧 index-BtgxHDVG.js，exit 101；后续必须先完成前端 build 再串行运行 Rust，期间不得重建资源。全量 Vitest、最终补丁的实际检查结束/异常另行记录，不把中间日志当作最终结果。

## 4 · 保持 BLOCKED / 未完成

- B-PROVIDER（真实受控 Provider 两轮、真实身份/账单、真实最终 receipt；需指定版本/授权和托管 runner）；本地无法可信获取的 R46-07/08 不自动解锁。
- B-WIN / B-MAC / B-LINUX（真实平台隔离、退出、签名、升级、工作树索引实跑）；按既有规范托管三端执行。
- B-MOBILE（真实配对、offline/online、撤权/host restart/索引与后台状态核对）；本地 renderer 和临时 HTTP/Git unit 不代替移动端证据。
- B-PRICE（真实 Settings 代理切换与旧请求乱序、签名/可信价表）；本地回环 HTTP 只证明代码路径。
- B-DELIVERY（原 P0–P2 全量 TASK/AC、19 域、42 适配器、11 DB 引擎、签名安装/升级以及真实账号证据继续开放）。逐项后续命令/runner 及证据格式按 delivery / final-p0-p2-audit。无推送、工作流触发、发布及真实外部对象操作。

## 5 · 后续独立源码复审与本地补验

- `42752c833` 仅文档验证台账；`de08f19fd` 修复迟到 resident reject；`1c11600b6` 持久化提交候选证据及历史凭据显式确认。
- `1c11600b6` 快照定向 Vitest 7 files / 52 passed；`pnpm build` 完整通过（tsc/refactor/mobile/desktop）；testid-catalog、dev_contract、audit gate、CI plan、changed Rust fmt、git diff check 成功。全量 Vitest（启动于后续补丁之前）2 failed / 9104 passed / 23 skipped（9129），1096/1098 files passed；失败为基线已复现的 FeishuAdapterSettings 与 AsrPanel 独立代理用例，未放宽断言、未声称全量绿。
- 三个独立 Agent 在工具恢复后成功只读源码复审，发现 IPC admission 顺序、terminal 回调 actor 竞态、shutdown pending 交接、Git inspect 长锁/无 ID 状态、同 reservation 多 native turn 费用证明风险，已继续修复；详细记录见复审文档。SQLite 实际内存查询对 receipt 写入/读取两谓词均验证冲突关联拒绝。最终 Rust 重新编译前先完成前端构建，避免先前哈希资源竞态。
- 独立全量 review 与上述最新修复的测试仍以完成后的真实结果为准。未知 Git 人工解除 fence、linked worktree Git metadata 的外部授权证据与真实最终费用 connector 仍开放。明确不推送、不触发 hosted CI。

### 5.1 · 历史 clone 及价格依赖补充（9f6bd4df6）

- e33ee8f84 静态/tools/QA 组 exit 0；tools 230 passed/4 skip；audit required 3720 / covered 2923 / shallow 61 / orphans 10，plan 六组。
- clone unknown 保留 ID、intent COMMIT 使用捕获 epoch；WorkspaceActions 5/5（新增明确 409 unknown）；最新 Rust 和 production build 另作补验。
- 同连接真实 SQL data_version、Vault owner 受权观察、短非阻塞 BEGIN IMMEDIATE 保护 Session/Vault 密码 ABA，直至价格 publication COMMIT；真实 SQLite 验证底层两个谓词、新增真实 loopback ABA / SQLite Rust 回归。独立 Agent 确认新锁顺序无直接倒置；DB-wide 无关修改会保守拒绝，profile quiesce/真实三端待取证。旧快照已启动的 Rust 测试不冒充最新全量验证。
