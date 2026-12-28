# R52–R56 本地开发台账

基线 `b0191b74d`。按[详细方案](../taomni-agent-platform-detailed-design.md) §3、§6、§8、§11 和[终审](final-p0-p2-audit.md) §5.1 排序。下文只描述本批新增入口。既有未签收项继续保留。

## R52 · TASK-14 / 21a · 签名参考价格

- 生产入口 `usage.pricing_refresh` 延用设置代理、独立代理、直连、路由版本、请求代次、Vault epoch 和有界下载。构建方可在编译 Core 时提供 `TAOMNI_PRICING_AUTHORITY_JSON`。单个 JSON 对象包含 `issuer, endpoint, keyId, publicKeyHex, minimumSequence, revoked`。公钥为 32 字节十六进制。禁止通过任务、扫描或刷新响应注册信任根。无配置时不接纳签名来源。
- 签名信封字段为 `payload`（原始 UTF-8 JSON 字符串）和 `signatureHex`（64 字节签名）。Ed25519 严格核验的输入为域字符串 `taomni.pricing.v1`、单个 NUL 字节、原始 payload 字节。载荷包含 `issuer, keyId, endpoint, sequence, validFromMs, validUntilMs, rates`。地址须精确匹配规范 HTTPS 地址，禁止查询串。有效期左闭右开且最长 24 小时。价格版本必须等于 `signed:<issuer>:<sequence>`。
- SQLite v18 新增不可改写的 `signed_price_receipts`。同签发方拒绝降序、同序换包、旧无签名行被提权及普通数组覆盖当前签名指针。发布和回执同事务。重读按现行公钥及撤销配置重新验签，估价仍要求精确模型、原始窗口和金额。既往账本或备份不提供独立的外部防回滚计数，生产发行需同步最低序号。签名价表仅是计价参考。

## R53 · TASK-21a · 复合预算显式继承

- 主窗口通过 `budget.status` 的 `compositeForRun`、可选 `after` 分页查看本人活动 Run 与通配符策略。每页最多十条。选定完整五段 scope，读取历史和迟到差额，输入新限额、边界并确认。切换页、对象、代次或断线会丢弃原确认。
- `budget.set` 继承请求只接受 `scopeKey, limitNano, resetAtMs, renewExpectedResetAtMs, inheritComposite=true`。保留账户、来源、环境、Run、首期键和单轮限制。历史闭合链必须连续并与当前周期一致。旧记录只有编码边界时按原边界校验，旧键为 none 或 * 时必须已有持久边界。未决费用、无法证明退出、过期确认或其他窗口均拒绝。此次不进行账户替换。

## R54 · TASK-03 / 06 / 07c · Windows profile

`taomni-profile-locks` 新增 `PrivateWriter`、`PrivateSqlite`。本地卷、所有者、目录继承、真实文件 ACL、单链接和无 reparse 校验在 SQLite 使用前执行。目录链、锁与主库句柄跨调用持有，按卷和文件编号核对。SQLite 自管 journal、WAL 和 SHM 的生命周期，打开和事务边界复核，目录必须可安全继承。拒绝无法证明的旧目录或文件，不重写 ACL、不删除旧数据。沿用 Core 的 Fleet 独立停用和启动日志。受信边界含当前 SID、SYSTEM、本地管理员。共享库的交叉类型检查只覆盖 Rust 类型，三端 Core 以及真实 Windows 数据目录的可用性须以托管运行核实。

## R55 · TASK-14 / 21a · 账单身份和逐轮终账

- 构建时 `TAOMNI_BILLING_AUTHORITIES_JSON` 为签发方数组，字段为 `provider, issuer, keyId, publicKeyHex, minimumGeneration, revoked, revokedInstances`。默认没有受信签发方。信封与 R52 同形，限 16 KiB，独立签名域。仅使用公钥，无签名私钥或真实凭据进入仓库。
- Linux 受管登录文件旁的 `credential.proof.json` 使用域 `taomni.billing.credential.v1`。载荷为 `identity, credentialSha256, validFromMs, validUntilMs`。identity 含 `provider, issuer, keyId, account, instance, generation, proofId`，账户和凭据实例使用不透明标识。核验实际读取的受管种子、有效期、签发方和凭据代次，恢复时核对原绑定。可选证明缺失则身份未知。任务自报、扫描标签和既有未证明会话无法晋升。SQLite v19 的 `billing_identities` 记录首个会话绑定，不保存凭据内容或种子摘要。
- 主窗口用量页粘贴单行签名账单，`usage.billing_import` 只接受 `statement` 字符串。独立域 `taomni.billing.final.v1`。载荷字段为 `identity, profileGeneration, dispatchId, reservationTurnId, nativeSession, nativeTurn, receiptId, revision, cycleStartMs, cycleEndMs, meteredAtMs, issuedAtMs, currency, grossNano, discountNano, totalNano`。仅限 USD，金额为十进制非负整数字符串。逐轮全额减折扣必须精确等于净额，计量点必须处于签发方账期内。需要对应的原生回合及会话证据，拒绝跨实例、跨代、冲突修订和时间漂移。
- `billing_turn_statements` 留存各修订，与回合结算、事件原子提交。重放重新验证并返回实际 hold 状态。已隔离的进程须另有退出证明，观测矛盾继续保留费用。用户可区分核验失败、已核验仍保留和预算完成对账。估价统计与发票不重复加总。原始 JSON 只接受约定字段，禁止输入凭据。
- 现有保守预算匹配继续生效。此入口不开放个人账户豁免、无人值守账号切换、无上界的严格派发或公网。尚需预留前的可信账户选择、账户轮换与自动化一致性、真实供应商计量/订阅映射及严格上界执行，不能用测试签名替代。

## R56 · TASK-11 / 12 · 冻结历史接续

主窗口在冻结详情可选择“用此目标新建计划”。只预填目标，重新选择项目，默认只读。原子 `run.plan` 增加可选 `continuationOf`，绑定原 Run、创建时间和当前代次。写事务在幂等回执前核对本人、冻结状态和原派发退出。生成全新 Run、三阶段待批计划和 `run.continuation_planned` 来源事件。原 Run、审批、租约、旧授权、凭据和自动化都不恢复。无原子计划能力时不提供入口。

## 验证与阻塞

- R52–R55 定向 Rust 单元与契约 75 项通过。R56 后前端 13 个文件 141 项通过，TypeScript 类型检查通过。工具测试 230 项通过，4 项平台跳过。R54 前端完整构建通过。各次为重叠集合，不相加。
- TC-AGENT-013/030/035/036、feature-list、控件目录和 qa-orchestration.yml 同步。静态审计及 CI plan 只用于安排运行。未推送、未触发工作流、未动真实外部对象。
- B-PROV-CC / B-PROV-CX 需要预置合法公钥、专用账号、受控凭据轮换、真实账期与供应商签发的全轮发票、更正和撤销回执。B-WIN 需要相同源码的 SID/LUID、宽 ACL、链接、替换、WAL、重开与拒绝旧文件原始日志。B-QA-HOSTED 需要匹配 SHA 的 browser、native-release、UI 合约、崩溃回归、平台恢复和真实权限证据。B-SIGN-RELEASE 需要新旧版本数据库兼容、降版拒写、安装、回滚和 G1–G11 原始回执。均未计为通过。
- 其他外部条件继续按[终审 §5](final-p0-p2-audit.md)逐项核验。独立域连接器、强隔离和网络、ACP/PTY、内部 MCP、受管清理、性能与其余开发差距仍按 §5.1 推进。
