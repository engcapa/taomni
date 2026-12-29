# Taomni Agent 平台任务拆分与验收计划

> v1.5 · [架构方案](../taomni-agent-platform-design.md) · [实现详细设计](../taomni-agent-platform-detailed-design.md) · [Orca / T3 Code 源码对照](upstream.md) · [离线原型](prototype.html)
>
> **2026-12-25 · 已推送基线 [aa0f33eb6](https://github.com/engcapa/taomni/commit/aa0f33eb656291870e03faee9660c0caff7df30c)**。本页 §0 维护任务状态，§1–3 保留设计验收标准。参见[修复后复核与本机证据](../../docs-issue/taomni-agent-platform-review-20261225.md#verified-baseline)和[下一位 Agent 提示词](#handoff)。

<a id="progress"></a>
## 0. 进度与下一步

**R611–R615 · Windows 与 macOS 离线 ACP v2 回答复核**。[消息替换、原会话限时读取和独立报告](rounds-611-615.md)。本人可在原会话一次前台回合完成后，主动读取最多八条临时纯文本，再分别确认接受或报告失败。报告只触发停止流程，仍需独立核对原进程退出。未扩大预设派发、网络、凭据、命令或工作区权限。TC-AGENT-153 对应浏览器渲染，Windows x64 LPAC、两种 Mac 架构及真实第三方程序另取证。

**R606–R610 · Unix 原工作树仍在，Git 登记缺失**。[以登记完整时保存的原件与链接见证为准](rounds-606-610.md)，由本人先批准比对，再单独批准保存本机观察。当前锁未知，原任务继续隔离，旧基准不追补，原清理保留未决。TC-AGENT-152 已登记，真实 Git、卷切换、进程及重启仍需托管验证。

**R601–R605 · Linux Gemini API 的单次文本任务**。[配套 CLI、逐请求放行和本人限时复核](rounds-601-605.md)。使用独立签名的 `google-gemini` 登录，只向固定服务发送本人核过的任务目标和生成参数。原有 ACP 适配器继续独立运行。TC-AGENT-151 已登记，实际沙箱、Google 服务、计费和安全退出须分别取证。

**R596–R600 · Windows 还原中途的编号文件权限**。[只复核确实移动或发布部分原件的顺序](rounds-596-600.md)，核对原始已提交日志、两组副本及独立历史证明，离线仅收紧一份编号文件，保留进度。TC-AGENT-150 已登记，实际 NTFS、进程互斥及重启仍需托管验证。

**R591–R595 · 独立存储会话的 JSON 字段读取**。[按指定服务、获准对象、完整摘要、名称和类型逐项核对](rounds-591-595.md)，仅准原 Worker 领取一次整数及布尔值。TC-AGENT-149 已登记，三类服务、权限和实际取消须托管取证。

**R586–R590 · 同账期登录轮换的抵扣和续期**。[对原始签名报告逐版核对实际出资](rounds-586-590.md)，本人按登录、账期和项目分别确认，只取最新一期余额一次。维持已有的单代审批，证据缺页、归属不清或冻结未解均不推断付款。TC-AGENT-148 已登记，外部签发、实际登录轮换和账期仍待托管验收。

**R581–R585 · 内部 MCP 的直接子任务状态查询**。[本人单独申请并确认查询范围](rounds-581-585.md)，协调者须持原派发和原始创建键。仅返回任务号、尝试次数、状态和结果类别。TC-AGENT-147 已登记，实际受管程序、桌面和配套 CLI 仍需托管验证。

**R576–R580 · 主窗口本机日历**。[Mail 0.1.62 独立日程的创建、逐条删除和未决核对](rounds-576-580.md)。主窗口本人按原 IMAP 账户复核。专用目录不随本版普通备份导出或还原。无邀请、外发和同步。TC-AGENT-146 已登记，实际签名、权限、重开及升级仍待托管验证。本机 Clang 复查两种 Mac 架构时均缺少 Apple SDK 的 `TargetConditionals.h`，须在具备 SDK 的环境构建 Mail API、宿主及测试。

**R571–R575 · 终端退出后重启时复核原执行槽**。[限定 Linux 原监督者观察到进程树已退出且终端已读完](rounds-571-575.md)。重开时区分未确认、本人接受与本人报告失败。回收已核实的执行槽，保留任务隔离、工作树和未结费用。TC-AGENT-145 已登记，实际进程与跨重启仍需托管验收。

**R566–R570 · Windows 已提交还原日志中的编号文件权限**。[只复核原日志、原配置身份和完整的尚未移动的编号副本](rounds-566-570.md)，本人逐项确认后只收紧一个只读共享的 Agent 文件。TC-AGENT-144 已登记，实际 NTFS、CLI 和重启仍需托管取证。

**R561–R565 · Linux Claude Code 原进程中的审批交付与撤回**。[逐项复核实际回显、工具、登录和原连接](rounds-561-565.md)，对已决定但漏收的请求补读一次。撤回后不补写，已消费却缺少完整回执的决定保留为未知。TC-AGENT-143 已登记，真实 CLI 与授权账号待验收。

**R556–R560 · 跨项目预算逐代核实登录轮换**。[逐笔核对同一账号及登录实例](rounds-556-560.md)的预批、实际切换、原始派发、各代签名凭据与账期。Linux 仅在全部 2–8 代均实际出资且本人逐项确认后才可续订。TC-AGENT-142 已登记，实际轮换、撤销与结账待验收。

**R551–R555 · Linux Codex 漏收审批的原管道交付**。[按原进程、线程、回合和已核验登录补读持久事件](rounds-551-555.md)。一次性决定写入前后保留独立回执，服务端已清除的请求不再答复。TC-AGENT-141 已登记，真实 app-server、网络、登录和执行结果尚未验收。

**R546–R550 · Windows 历史还原外层目录的私有权限**。[独立核对编号及本人来源声明](rounds-546-550.md)仅允许已私有的非空 Agent 副本及全部私有的规范编号成员，离线只收紧一个外层目录。TC-AGENT-140 已登记，NTFS、实际还原和互斥证据待托管验证。

**R541–R545 · Linux 独立读取一个 HBase 状态开关**。[专用 HTTPS 读取服务与个人审批](rounds-541-545.md)将独立保险库令牌绑定到原始目标和一个单元格。只准原执行者领取一次布尔值，保存令牌不会启动读取。TC-AGENT-139 已登记。真实集群、Vault 和网络另取证。

**R536–R540 · 同一登录的跨项目预算续期**。[按项目及运行分别复核](rounds-536-540.md)同一精确账号与提供商下 2–16 次本人运行的原始派发、签发身份和冻结费用。原单项目入口继续拒绝跨项目或跨主控。TC-AGENT-138 已登记，真实签发、磁盘恢复与账期切换待验收。

**R531–R535 · 签发方按原账页自动领取接收号**。[独立签发权限、本人同意与成对投递](rounds-531-535.md)限定原登录和完整页摘要。领号只写脱敏防重放凭据，接收不改变账本，仍需本人核对金额。TC-AGENT-137 已登记。未配置正式公钥或真实跨机通道。

**R526–R530 · Unix 工作树原名缺失但 Git 管理登记仍在**。[本人复核原位置和剩余登记](rounds-526-530.md)，分别批准读取与本机保全。原清理、隔离、审批和锁均不解除。TC-AGENT-136 已登记。真实 Git、进程退出、替换与重启未验收。

**R521–R525 · 签发方经本机 CLI 单页投递**。[限时接收号及独立签名](rounds-521-525.md)限定本人选定的账户与原始账页。CLI 只确认接收，主窗口另行核验逐笔费用并批准。TC-AGENT-135 已登记。真实签发、三端私有传输与结算未验收。

**R516–R520 · Windows 历史还原副本**。[按原还原编号核对 Agent 副本](rounds-516-520.md)，在主窗口只读列出权限，退出后仅处理本人选定、历史只读已核实的那一份。保留外层目录、编号文件和还原现场。TC-AGENT-134 已登记。真实 ACL、历史来源和重启轮换未验收。

**R511–R515 · 同一账号下多次运行的预算续期**。[同一项目逐笔核对与逐次同意](rounds-511-515.md)要求原运行参与、全部费用归属可证，并独立确认原策略仍覆盖所有匹配的本机运行。TC-AGENT-133 已登记，跨项目与多来源复核仍需开发。

**R506–R510 · 独立 Redis 整数读取**。[按原目标核对 1 至 16 个计数器](rounds-506-510.md)要求独立只读任务、专用账号、TLS 以及逐次本人批准。仅向原 Worker 一次交付完整的有符号整数。TC-AGENT-132 已登记，实际 Redis 和跨进程领取未验收。

**R501–R505 · ACP v1 漏收决定的驻留恢复**。[同一监督程序按序补读已提交决定](rounds-501-505.md)，只向仍有原待答请求和原授权的当前连接交付一次。已写入、受阻与未确认分列。TC-AGENT-131 已登记，实际进程和真实提供商未验收。

**R496–R500 · 签名账单的原始汇率与取整**。[原币、毛额与净额逐项复算](rounds-496-500.md)将签名账单与订阅结余的受理范围从 19 种扩为 155 种。当前窗口需核对完整的换算依据，旧版保留原页结构。TC-AGENT-130 已登记，正式签发、真实汇兑与付款仍未验收。

**R491–R495 · Windows 已暂存的 Agent 数据库权限**。[离线核对两个目录和固定主库](rounds-491-495.md)，既有意图及原归档不变。主窗口在续办或重启时再检查上级目录、清单与权限。TC-AGENT-129 已登记。NTFS、真实登录、进程退出与还原未验收。

**R486–R490 · 单户复合策略的逐回合续期**。[按账号、提供商、运行和历史登录核实原始费用](rounds-486-490.md)从本人明确的本机预算条款发起，复核最多 1,024 笔及连续 32 个签名账期。单次批准只改变选中的本机策略，保留冻结和其他预算。TC-AGENT-128 已登记，真实登录与签发未验收。

**R481–R485 · 未决工作树的本机留存核对**。[原目录、登记、分支和锁的再次核验](rounds-481-485.md)先核对来源，再经本人授权比对有限文件。原始干净指纹完整匹配时另行批准登记一个不可覆盖的本机基准。保留原意图、工作树锁与隔离。TC-AGENT-127 已登记，实际 Git、进程退出和恢复仍待取证。

**R476–R480 · MySQL 具名索引和完整键列数**。[逐项核对可见性、键序与原始账号](rounds-476-480.md)只支持受限的 MySQL 8、InnoDB 普通 B-tree 索引。投影前后确认原连接与完整角色授权，禁止交付部分键列。TC-AGENT-126 已登记，实际部署与独立托管服务待验。

**R471–R475 · 逐层核验 ACP 已结束历史与剩余控制**。[恢复时的原始终态、历史归属与现有授权](rounds-471-475.md)要求首次结束前留有完整见证，核对结束前后双方报告、原消息和终态。只向仍在运行的对象提供当前控制。TC-AGENT-125 已登记，真实适配器和独立进程仍需验收。

**R466–R470 · PostgreSQL 指定索引的独立只读审批**。[角色、列与完整键序](rounds-466-470.md)对 1–16 个已批准的普通 B-tree 索引逐一复核。未获准的键、缺失或不受支持的索引拒绝整次读取。TC-AGENT-124 已登记，真实 PostgreSQL、代理和 CLI 尚待取证。

**R461–R465 · 按本人输入续办一份本机预算**。[不同签名账期的逐户决定](rounds-461-465.md)按账户重验连续账期，以本人明确输入的本地日期与美元限额重新核对，保留原冻结，不改变上游签发日期或转移抵扣。TC-AGENT-123 已登记。真实签发与在途更正仍待验。

**R456–R460 · 限量读取失败检查的诊断**。[GitHub Actions 任务日志末尾](rounds-456-460.md)按原 PR 和提交逐项批准，独立核对任务、临时来源、返回区间与可用的短诊断。只在内存处理。TC-AGENT-122 已登记，未请求真实日志或下载 runner 产物。

**R451–R455 · 逐层核对活动中的后台子会话**。[ACP v2 多层重连和取消](rounds-451-455.md)限定一个已确认回合、四层以内、至多 32 个对象。单独批准当前控制，等待后代的会话继续保留原执行槽。TC-AGENT-121 已登记，未取得真实程序或跨进程恢复证据。

**R446–R450 · 选择性查看 PR 反馈**。[原窗口单独批准的简短文本](rounds-446-450.md)按评审、讨论区和行内评论分列。只读数量的批准不能查看正文。TC-AGENT-120 已登记，未向真实仓库发送请求。

**R441–R445 · 确认已结束的后台历史后重新接管活动对象**。[ACP v2 独立恢复选项](rounds-441-445.md)限定同一只读回合、完整终态与严格缩小的直属清单。只为仍在活动的对象重新申请取消。TC-AGENT-119 已登记。真实程序的回放和退出证据待验。

**R436–R440 · 本人审批后单次读取 GitHub**。[原任务手动刷新](rounds-436-440.md)使用独立代理、专用 Vault 引用或公开读取。与定时轮询共用服务端退避，结果不推进游标或创建修复。TC-AGENT-118 已登记，未访问真实仓库。

**R431–R435 · macOS 内存工作区**。[在原始签名程序启动后释放有限文件](rounds-431-435.md)，经本人逐项批准后只允许对应 WASI 客体顺序读取一次。TC-AGENT-117 与两个架构的托管检查入口已登记，真实 App Sandbox、签名程序和系统输入待验。

**R426–R430 · 主窗口查看关注的 PR 检查**。[最近一次完整轮询](rounds-426-430.md)按当前提交分列检查结果、评审记录和评论数。跨页更换提交、过期或 Vault 锁定后撤回，查看不访问远端。TC-AGENT-116 已登记。真实 GitHub 与窗口取证待验。

**R421–R425 · Windows 只读工作区副本**。[按文件确认的 ACP 离线输入](rounds-421-425.md)为明确配置的 Windows x64 LPAC 程序单独批准 2 至 8 份公开文字，复核首次投递和撤销。TC-AGENT-115 已登记。真实 Windows 权限、隔离及清理待验。

**R416–R420 · 单独批准多个项目文件**。[离线构建或测试](rounds-416-420.md)按明确的只读计划在 Linux 沙箱使用 2 至 16 个独立核对的文件，不会扩大既有单文件权限。TC-AGENT-114 与 v32 迁移已登记。真实工具与隔离待验。

**R411–R415 · 分开核实每户订阅账期**。[逐户原币和起止时刻](rounds-411-415.md)允许同一本机预算跨多个独立签发账期查看，分别列出晚到抵扣和本机未决。保留原日期审批。TC-AGENT-113 已登记，正式签发来源和连续账期待实测。

**R406–R410 · 核对网关响应的实际用量**。[按原登录和回合分列](rounds-406-410.md)将已交付响应中的词元计数与本机日志、签名终账分开。数据库 v31 不补造旧用量。TC-AGENT-112 已登记，真实供应商与签发账单待取证。

**R401–R405 · 核实 ACP v2 后台工作后再恢复**。[单派发重连](rounds-401-405.md)在原前台已结束、还有受管后台对象时核对原进程退出、原登录、回合、后台身份及新清单。TC-AGENT-111 已登记。真实版本和跨进程验收仍待执行。

**R396–R400 · 继续上次已解压的 Agent 还原**。[完整暂存与缺失指令](rounds-396-400.md)仅在无进行中日志、原归档及全部文件均通过复核后提供单独确认，重启前后核对同一份现场。TC-AGENT-110 已登记。残缺目录处置和三端真实重启仍待完成。

**R391–R395 · Windows 上次还原前的 Agent 安全副本**。[离线收紧与主窗口复核](rounds-391-395.md)单独核对滚动副本，归档审核按本人、实例、完整清单和 Vault 世代限时交付一次。含 Agent 数据须由真实主写者确认，已有恢复现场不覆盖。TC-AGENT-109 已登记，真实 Windows 权限和重启待托管验证。

**R386–R390 · 核对起始网页上的相邻章节链接**。[单次文本链接导航](rounds-386-390.md)要求独立 `browser.click` 计划。本人核对两个网址和方向，第一份文档的链接验证通过后才允许访问第二份文档。TC-AGENT-108 已登记。托管隔离和实际网络待验。

**R381–R385 · 同名会话的计量归属**。[请求、回合与原登录共同复核](rounds-381-385.md)要求本机证据一致才会关联原派发。迟到证据明确排除原归属时保留冲突并复核预留，不能移到另一账户。主窗口按日期和来源核对三类计数，TC-AGENT-107 已登记。真实双账户计量和正式凭证仍待验。

**R376–R380 · Linux 公开文档提纲**。[已批准页面的隔离文本浏览](rounds-376-380.md)仅接受内置 Rust 教程章节，一次 HTTPS 读取，不跟随跳转。独立临时目录中的 HTML5 解析器只输出有限标题，限原只读 Worker 领取一次。TC-AGENT-106 已登记。真实网络和隔离待验。

**R371–R375 · Unix 本机分支列表**。[单独审批和按页读取](rounds-371-375.md)限制在原仓库、原任务和活跃派发。变更引用、撤权和锁定都会阻止继续查看。TC-AGENT-105 已登记。真实链接工作树和托管桌面待取证。

**R366–R370 · Linux 离线模型答复**。[单独批准一个公开问题](rounds-366-370.md)使用固定数据文件、配套 CPU 解码器和无网络隔离。原只读 Worker 仅能按编号领取已批准的一次答复。TC-AGENT-104 和可选的托管推理场景已登记。真实模型、进程、跨平台和签名包待取证。

**R361–R365 · 逐户复核历史回合**。[原始登录和派发证明](rounds-361-365.md)在 Linux 主窗口区分现用与候选账户。每页最多 8 个回合，对同一回合多个预算来源去重，保留原币、美元、冻结和缺失用量的区别。TC-AGENT-103 覆盖登录换代、限流账户、账单与过期页。真实登录和正式计量仍待取证。

**R356–R360 · 本地模型数据管理**。[固定版本、代理、后台任务和校验](rounds-356-360.md)在主窗口复核 3 个独立的 Qwen GGUF 文件。只保存核验过的模型数据，支持取消、重开、重启后续传、完整文件重验和单独确认移除。TC-AGENT-102 及三端回环网络取证步骤已登记。旧版零摘要包仍拒绝。真实下载、隔离执行与推理证据未取。 R475 补充撤销和移除后的焦点回归。模型控件重新可用时在首帧恢复，延迟回执保留用户已移到的其他设置项。

**R351–R355 · 跨来源逐户确认预算日期**。[独立验签和逐户撤回](rounds-351-355.md)从本机实际预留逐笔核对 2–8 户和至多 1,024 笔终账，严格比较两个连续账期。分户保留原币，另行批准美元限额和在途冻结。TC-AGENT-101 覆盖来源差异、逐户确认、撤回和错期。跨来源实际签发与原生撤权待取证。

**R346–R350 · 归档工作树清理中断核对**。[原仓库与移除凭证](rounds-346-350.md)在本人明确确认后只补记已证实的成功，缺少成功凭证仅登记目录缺失。保留隔离，不重发 Git 删除。TC-AGENT-100 和托管 Git 恢复用例已登记。系统、进程及真实仓库仍待取证。

**R341–R345 · 整期订阅抵扣比较**。[分段验签和最新修订读回](rounds-341-345.md)在权益页按账户、套餐和账期复核至多 1,024 个回合的已签发账单。与预算续订独立取消。超过原先 256 笔预览上限仍可先登记报告。TC-AGENT-099 覆盖主动开始、变更重试、撤回及超限。托管大账本仍待取证。

**R336–R340 · 账单币种与原请求核验**。[单张账单和历史查询](rounds-336-340.md)与批量更正、订阅权益共用同一币种清单。保留未确认原文，拒绝串号、附带错误或额外游标的回执。TC-AGENT-098 覆盖拒绝及刷新恢复。未扩大签发权限或增加汇率来源。

**R331–R335 · 按页核验完整账期**。[大账期的复核和续订](rounds-331-335.md)在 129 至 1,024 笔预留时逐页验签，完成前只给进度。取消、过期、变更或未完成均不释放日期。超限保留手工路径。TC-AGENT-097 覆盖运行及独立触发器。真实签名账本、压力和并发仍待取证。

**R326–R330 · 本人选择 PNG 并在本机提取文字**。[签名截图模块与单次授权](rounds-326-330.md)要求主窗口、未锁定的 Vault 及当前签名组件。仅向本机渲染器放行重编码的像素，拒绝旧文件、旧决定及重复领取。TC-AGENT-096 覆盖显示与撤回。TC-MODULES-061 扩展签名包取证。未执行托管或真实图片识别。

**R321–R325 · 私有目录接收签名订阅报告**。[账户来源、登记与回读](rounds-321-325.md)要求已绑定的账户及当前有效账期。主窗口按人选定的来源预览，在登记时重新打开原文件、核验余额与账本，拒绝同内容替换及跨入口复用。TC-AGENT-095 覆盖撤回与登记。三平台文件权限、真实签发和持续投递仍需取证。

**R316–R320 · 驻留答复回合重连**。[连续消息和预算证据](rounds-316-320.md)要求 Linux 受管 ACP v2 程序单独启用。按整次只读派发限一次，核对已送达的答复、确切预留、原消息全序列与运行快照。TC-AGENT-094 复核扩展范围。托管双回合和真实提供商仍须分别执行。

**R311–R315 · 独立触发器的签名账期**。[按实际时隙或投递核对预算归属](rounds-311-315.md)支持原运行归档后的独立定时任务和 Webhook。逐笔核对任务根、派发时的账户、发生次数和回合总数。不读取外部消息正文、不重发请求，也不改变启停状态。TC-AGENT-093 的浏览器及原生证据待托管。

**R306–R310 · 本人批准的本地邮件草稿**。[固定账户、单次新建和回读核验](rounds-306-310.md)仅使用已归属的签名 Mail 本机草稿库。内容限单个收件地址、主题与纯文本，禁止附件、HTML、定时投递和远端副本。保存回执中断时先由本人复核原记录。TC-AGENT-092 与真实签名升级场景待托管。

**R301–R305 · 多账户共用签名账期**。[逐笔核对、日期与限额分开批准](rounds-301-305.md)对运行或所属定时预算的全部预留验证签名账单及对应的唯一终账记录。2–8 个账户须同提供商、同签发人、同一组相邻起止日，最多 128 个回合。只采用共同日期，每户保留自己的原币、套餐和权益。TC-AGENT-091 及真实账期仍待托管。

**R296–R300 · Windows 的 WSL 发行版清单**。[注册名称校验和本人单次授权](rounds-296-300.md)仅在具备系统接口的 Windows x64 主窗口提供。读取当前账户的注册名称，按原授权期限清屏，不启动发行版。TC-AGENT-090 与隔离 Windows 注册清单对照均待托管。

**R291–R295 · 本地日历**。[已归属缓存、固定时间窗与独立只读回执](rounds-291-295.md)通过签名 Mail 宿主读取已同步的 CalDAV 缓存。本人选定 24、72 或 168 小时，最多 32 条日程标题和开始时刻。模块需要导入时立即拒绝。不会联网同步、采纳历史、创建日程或发送邀请。TC-AGENT-089 与签名升级场景仍待托管执行。

**R286–R290 · 单封缓存邮件**。[可选的文件夹身份核对与独立正文批准](rounds-286-290.md)默认不产生正文选择。本人先同意核对缓存元数据，再选择一封并批准本次读取。Core 在正文前后核对文件夹、邮件头、账户和宿主，最多返回 16 KiB 纯文本，其他候选随之失效。TC-AGENT-088 与原签名迁移场景分别覆盖界面和宿主。未联网、写信或发送。

**R280–R285 · 独立个人邮件查询**。[主窗口授权、签名 Mail 宿主及本地投影](rounds-280-285.md)使用一次性、不可委派的个人上下文。仅检索一个 IMAP 缓存文件夹的近期标题或联系人姓名和地址。本人取消、锁定、账户变更、模块禁用和重启均阻止旧授权继续使用。TC-AGENT-087 与既有签名 Mail 升级门禁分别验证界面和宿主，待托管执行。没有读取真实邮箱、网络同步、写入或发送。

**R274–R279 · 独立 C++ 语言服务**。[隔离查询、位置核对和只读重命名候选](rounds-274-279.md)在 Linux 单文件任务中接入 clangd 18。本人逐次选择和确认后，原 Worker 可领取一次经过校验的定义、引用或重命名候选位置。v30 扩充固定命令回执，不写回源文件。TC-AGENT-086 和 Linux 独立语言服务器场景已登记。实际语言服务、跨文件和其他语言仍需分开验收或开发。

**R269–R273 · 工作树目录名**。[独立授权、目录句柄与分页](rounds-269-273.md)在 Unix 主窗口和配对 CLI 接入 fs.list。每页最多 32 条，跳过隐藏、链接及受保护名称，读前和交付时重新核对派发与目录。原 fs.stat 不扩大范围。TC-AGENT-085 及 Linux 的独立 CLI 场景已登记，原生执行和 Windows 接入仍待完成。

**R264–R268 · 运行中的隔离终端画面**。[主屏、备用屏和逐行复核](rounds-264-268.md)覆盖 Linux 受管 PTY。重新打开任务后须本人重新读取，当前画面与已被覆盖的历史分开，屏幕、光标或输入次数变化均撤销旧复核。TC-AGENT-084 与真实 PTY 托管场景已登记，后台进程重启后恢复和逐版本验收仍未完成。

**R259–R263 · ACP v2 活动回合重连**。[固定程序、回放证据与一次重连](rounds-259-263.md)仅适用于明确启用且只有工作树只读权限的 Linux 首回合。原派发保留执行槽和预算，核验原程序退出、同一用户消息和当前运行状态后才能恢复命令。不重发提示。TC-AGENT-083 与正反两种离线程序场景已登记。真实提供商和托管运行仍待取证。

**R254–R258 · Core 公开笔记**。[标题搜索、单条正文与撤回](rounds-254-258.md)为 Linux 受管执行者增加两个独立计划。主窗口仅核对单一公开标签下的纯文本，预览后需逐次确认。笔记库提交、授权变化或撤回阻止后续领取。TC-AGENT-082 及同源 CLI 原生场景已登记，仍待托管取证。

**R250–R253 · 运行与定时预算的签名日期**。[逐笔核验与续期](rounds-250-253.md)将连续两期的日期扩展至本人运行及其独立定时预算。全部在结账期内的本机预留都需对应同一来源的逐轮订阅账单。原定时任务、限额重填与在途冻结独立处理。TC-AGENT-081 已登记。尚需正式签发、实际跨期派发与原生证据。

**R245–R249 · 签名账单增量收件箱**。[本机投递格式、连续页序、回执与进度](rounds-245-249.md)沿用本机已认证的 Claude Code 或 Codex 会话。每次只查看下一页，核对独立签名后由本人确认，账单、预算、进度和审计一次提交。TC-AGENT-080 与三个目标系统的文件验证已登记。正式签发服务仍待接入及取证。

**R244a · 检查点复核焦点**。运行工具在配额确认首次出现及再次打开时聚焦取消，撤销后回到创建检查点。修复并保留在 [TC-AGENT-056](../../qa-ui-auto-tests/cases/TC-AGENT-056-checkpoint-ref-review.testcase.yaml)，详见 [回归记录](round-244a.md)。

**R240–R244 · ACP v2 前台中断**。[活动回合复核、通知与退出证据](rounds-240-244.md)接入 Linux 主窗口。仅本人当前只读根任务可申请。先登记一次意图，写入前重查，显示结果时分开处理已发送、状态未知、正常空闲和中断后退出。TC-AGENT-079 与托管离线场景登记，断线重建另列。

**R235–R239 · 独立对象列举**。[前缀、分页与一次领取](rounds-235-239.md)在 Linux 新增 `storage.list_prefix`。主窗口复核服务、前缀、页数及名称上限后，Worker 最多领取 32 个相对名称与大小。超出范围或任一页失败不交付。TC-AGENT-078 与托管 MinIO 扩展已登记，真实服务仍待验收。

**R231–R234 · 签名账期日期**。[连续两期交叉核对与审批](rounds-231-234.md)接入运行工具。仅限唯一匹配的本机账户复合预算。用户可选择服务商签名的结束时间，仍单独确认美元限额和在途冻结。更正、Vault 换代、重启、账期歧义均不能沿用旧核对。TC-AGENT-077 已登记。真实账期和托管执行待证。

**R226–R230 · 订阅权益与本机抵扣**。[签名余额、账期修订、核对差异和主窗口登记](rounds-226-230.md)使用 SQLite v29。报告、逐回合抵扣、美元预算保留各自来源。已用额和当时剩余额均须经独立签发，不能替代原账单或释放冻结。TC-AGENT-075、076 已登记。真实签发方和升级回滚证据待取。

**R221–R225 · 离线 ACP 单文件文字**。[本人选择、全文复核与首次派发前核验](rounds-221-225.md)覆盖 Windows x64 与 macOS 离线 ACP v2。默认仍只发送任务文字。可选附带最长 16 KiB 的公开文本，锁定、代次或文件变化使复核失效，不传文件路径或目录权限。TC-AGENT-074 登记渲染用例，065、066 增补原生证据要求。

**R217–R220 · 私有快照与重启恢复**。[目录和文件保护、独立快照与安全副本轮换](rounds-217-220.md)覆盖 Agent 主库及 WAL、SHM、回滚日志。兼容路径先移走旧主库，最后才发布新主库，已提交日志可继续未完成的轮换。TC-AGENT-013、036 增补三端证据要求，真实 DACL、重启及升级回滚仍待核验。

**R212–R216 · 服务商费用对照**。[OpenAI 项目与 Claude Console 工作区的按日报表](rounds-212-216.md)接入用量页。主窗口按完整 UTC 日复核范围和线路，单次使用本人提供的密钥，支持切页后查看及中止。报表独立于签名结算和订阅。TC-AGENT-072、073 已登记。

**R207–R211 · 批量签名账单与更正**。[逐笔核验、回滚式预览与一次确认](rounds-207-211.md)接入主窗口用量页。同一签发人、账户和周期内，最多 16 个不同轮次一并提交。分别显示补收和下调，按整批最终金额检查告警。TC-AGENT-071 已登记。

**R202–R206 · 本人逐来源检索**。[工作树出口核验与运行历史索引](rounds-202-206.md)接入运行工具。SQLite v28 不自动收录旧数据。主窗口可逐来源确认建立、分批暂停续建、检索编号和删除，归档与备份分别清理。TC-AGENT-070 已登记，原生复核待取证。

**R198–R201 · 独立对象存储读取**。[S3、MinIO 和 Azure Blob 的单对象大小与内容比对](rounds-198-201.md)接入 Linux 受管派发。主窗口复核准确目标后，Worker 只领一次大小或匹配结果。TC-AGENT-068、069 与托管 MinIO 场景已登记。

**R194–R197 · 跨期更正复核**。[v27 结账记录、历史分页及逐项金额核对](rounds-194-197.md)已接入运行工具和自动化预算。下调金额不抵消迟到补收，旧库缺项保持未知。TC-AGENT-067 已登记，签发方和实际升级证据待取。

**R190–R193 · 受管长任务续租**。[原进程、授权链、CLI 与委派凭据核对](rounds-190-193.md)接入五分钟租约。仅后台调度器可延续同一活动派发，用户审批仍按原时限结束。实际五分钟驻留与撤权场景待托管取证。

**R186–R189 · macOS 离线 ACP v2**。[签名进程校验、WASI 标准流与资源限制](rounds-186-189.md)接入专用文字任务。TC-AGENT-066 和两种架构的托管场景已登记，实际签名运行与系统权限待取证。

**R182–R185 · Windows 离线 ACP v2**。[专用文字任务、本人审批、LPAC 和退出核验](rounds-182-185.md)已接入 Windows x64。程序不接收工作树、凭据或租约。TC-AGENT-065 和托管进程场景已登记，真实系统与程序仍待取证。

**R178–R181 · 独立 SSH 与 SFTP 会话**。[固定 Git 版本及只读文件核对](rounds-178-181.md)已接入 Linux。主机身份变化撤销两种协议的旧审批和未领取结果。TC-AGENT-063/064 及回环 OpenSSH 托管场景已登记，未取得运行回执。

**R174–R177 · 归档产物引用**。[工作树移除证明、归属登记、条件删除和缺失核对](rounds-174-177.md)已接入本机主窗口。TC-AGENT-062 及托管 Git 场景已登记，系统回执仍待取得。

**R170–R173 · 受管 PTY 逐行复核**。[追加行上限、画面与独立授权、各轮预留及写入回执](rounds-170-173.md)已接入 Linux 指定预设。默认单行。TC-AGENT-061 及托管两行场景已登记，尚需逐个真实程序和平台验收。

**R166–R169 · 模型响应逐段验证**。[暂定文本、完整终态、实时权限复核和主窗口进度](rounds-166-169.md)已接入 Linux 两种受签模型网关。TC-AGENT-060 和托管回环场景已登记，真实 CLI、供应商和撤销证据待取。

**R162–R165 · 受管账户的 429 与单次复核**。[按签名账户保留供应商限制、区分额度与等待、复核一次新请求](rounds-162-165.md)已接入 Linux Claude Messages 与 OpenAI Responses 网关。TC-AGENT-059 与托管回环场景已登记，真实供应商限额和账户证据仍待取得。

**R158–R161 · 用量自然日与筛选回执**。[按记录时刻确定时区偏移、区分未上报和实际零费用、统一图表与表格来源](rounds-158-161.md)已接入。新增 TC-AGENT-058，仍需三端时区数据与供应商真值对照。

**R154–R157 · 用量导入断点与目录复核**。[分批提交、重启后本人继续、进度和目录身份复核](rounds-154-157.md)已接入。仅保存已提交位置和计数，重启后须重新选目录。TC-AGENT-057 及托管终止进程用例已登记，未取得原生和长日志性能证据。

**R150–R153 · 检查点配额与发布核对**。[按记录时间和引用依赖审核、Git 条件事务、未决发布对账及主窗口逐项核对](rounds-150-153.md)已接入。默认每线程 50 个检查点，历史无归属项保留，尚无托管真实 Git 验收。

**R147–R149 · Unix 归档撤销副本回收**。[保留期、逐项本人审批、私有暂存和中断核对](rounds-147-149.md)已接入。未验证文件保持受保护，缺失登记与删除分开。托管真实进程和安装包验收未运行。

**R145–R146 · Windows 旧租约分批核对**。[独立预览、本人逐批确认和最终目录核验](rounds-145-146.md)已接入 CLI 和中英文启动指引。原小批量命令保持不变。未运行 Windows 原生验收。

**R141–R144 · Linux 单文件构建与测试**。[本人核对文件摘要及固定命令、离线执行与一次领取](rounds-141-144.md)已接入主窗口和配对 CLI。v26 仅保留受限回执。未运行真实沙箱，项目级构建及其他平台仍待开发。

**R139–R140 · 数据库最小授权与可核对失败原因**。[PostgreSQL 逐列权限及其他业务对象限制、历史失败分类](rounds-139-140.md)已接入主窗口。v25 不回填旧失败原因，托管服务端验证未运行。

**R136–R138 · Redis 受限键清单与布尔开关**。[Redis 独立身份、键范围和类型校验](rounds-136-138.md)已接入 Linux 主窗口、一次领取及撤销。单机 TLS 实例与实际 Worker 尚未托管运行。其他数据类型、集群和 HBase 继续开发。

**R133–R135 · MySQL 独立只读列权限**。[服务器与角色绑定、代理和取消核对](rounds-133-135.md)已接入 Linux 单任务与一次领取。托管环境未运行，MariaDB 和其他引擎仍需分别开发/核验。

**R129–R132 · 独立 PostgreSQL 列元数据**。[单任务授权、代理与单次领取、审批和取消回执](rounds-129-132.md)已接入 Linux 主写窗口。SQLite v24，编排线协议仍为 72 条。未触发托管验证，其他引擎和通用会话操作继续开发。

**R125–R128 · 受限内部 MCP 与只读委派计划**。[分离 CLI 与委派凭据、同一 Agent 的子任务预算、主窗口独立计划和复核](rounds-125-128.md)已接入。TC-AGENT-050 和配套 CLI 托管场景已同步。真实服务商协作和换代仍待验证。

**R122–R124 · ACP v2 后台单项取消**。[当前能力、会话层级、逐对象复核与独立回执](rounds-122-124.md)已接入 Linux 主窗口。TC-AGENT-049 及隔离进程场景已登记。断线后自动重建活动回合和真实 Provider 仍待补。

**R119–R121 · Linux 单次只读 PTY**。[受限目录、逐帧核对、单次输入和退出后本人报告](rounds-119-121.md)已接入主窗口与受管派发。裸 ID 仍禁派。TC-AGENT-048 和 037 已同步，37 个程序的实机兼容性分别待证。

**R117–R118 · 指定 ACP v2 程序**。[版本与双程序摘要、挂载复核、计划和恢复绑定](rounds-117-118.md)已接入 Linux 与主窗口。TC-AGENT-047 已登记。未验证预设保持禁用。

**R115–R116 · ACP v2 后台工作**。[后台数量、缺失清单与根会话关闭](rounds-115-116.md)已接入协议与任务详情。TC-AGENT-046 登记。真实版本和进程树待核对。

**R113–R114 · 受管账户凭据轮换**。[同账户、同实例的指定后继凭据](rounds-113-114.md)可在到期前由本人复核或撤销。原派发不改绑。TC-AGENT-045 已登记。

**R110–R112 · Codex 请求审批**。[Linux 受签 Responses 出口](rounds-110-112.md)仅允许逐次确认的纯文本分析，绑定 Agent、模型及预算。TC-AGENT-044 已登记。未使用真实 API 或签收 Provider。

**R108–R109 · macOS 配套程序**。[限定辅助程序的沙箱检查与签名包核验](rounds-108-109.md)已接入 CLI 和能力面板，TC-AGENT-043 同步。两种目标的本地交叉编译检查均通过，尚无 macOS 执行或签名证据。

**R106–R107 · Windows LPAC 与 Linux 隔离检查**。[主窗口独立运行有限检查](rounds-106-107.md)，单列 Windows 辅助程序证据。TC-AGENT-043 已登记。未启用 Windows 外部 Provider。

**R104–R105 · Worker 租约**。[跨代次清理保护与 Windows 离线复核](rounds-104-105.md)已接入受管新建、恢复、退出和独立维护。TC-AGENT-013/039 已同步。Windows 实际 ACL 仍缺托管回执。

**R103 · 跨账期更正**。[逐笔绑定关账明细与当前调整](rounds-101-103.md)阻止旧摘要确认同额替换。TC-AGENT-038 已补当前冻结与差额核对。

**R101–R102 · 受信费用上限**。[按任务限制请求次数，按轮次核对签名上界](rounds-101-103.md)。v23 保留超额账单并暂停原签发密钥的新模型请求。TC-AGENT-030/040/041 已补断言。正式签发配置仍为空。

**R98–R100 · Linux 按请求复核模型出口**。[单独批准只读计划与每次模型请求](rounds-98-100.md)已接入受签清单、隔离 CLI、主窗口、回执与撤权。TC-AGENT-041/042 已登记。无真实供应商、托管或签名验收。

**R96–R97 · Linux 多账户**。[签名账户选择与原派发归属](rounds-96-97.md)支持 Claude Code 和 Codex 本人复核，凭据轮换后需重新确认。TC-AGENT-040 已登记。未授权主机网络或个人登录。

**R94–R95 · Windows 配置与引导**。[目录级显式同意及主窗口故障提示](rounds-94-95.md)覆盖可证明仅只读共享的本人数据目录。TC-AGENT-039 与 013 已登记，真实 Windows 权限验证尚缺。

**R92–R93 · 周期结转**。[v22 在途冻结与人工确认](rounds-91-93.md)覆盖 Run、复合和自动化策略。退出或计费未核实前继续拒绝新工作。TC-AGENT-038 已登记。

**R90–R91 · 中断恢复与清理保护**。[本人确认恢复](rounds-89-90.md)与[工作树清理前的双重核对](rounds-91-93.md)仅覆盖关联票据的 Unix 文件。未获托管回执。

**R89 · 文档历史**。[主窗口任务详情核对](rounds-89-90.md)按本人 Run 与原始派发筛选最近十条有备份的编辑。TC-AGENT-037 已登记。

**R87–R88 · 受管会话与 ACP**。[会话凭据复核与 ACP v2 显式选择](rounds-86-88.md)已接入，保留未验证预设边界。

**R86 · Windows 离线维护**。[预览与收紧权限](rounds-86-88.md)仅覆盖可信私有目录内的只读共享旧文件。真实 Windows ACL 验证待托管。

**R85 · 未决金额下限**。[高于预留的已签金额](rounds-83-85.md)在退出未确认时也计入冻结和预警。

**R83–R84 接续（基线 `324ad2cbd`）**。[账单与历史](rounds-83-85.md)新增签名的原币明细、订阅抵扣与美元换算，主窗口按页复核最新修订。仍缺真实供应商采集和三端证据。

**R80–R82 接续（基线 `b0191b74d`）**。[本机证明清理与账期核对](rounds-80-82.md)记录 CLI 离线预览和显式回收、历史账期明细、续期前原金额的事务校验。外部证据和独立开发缺口仍分别按终审 §5 和 §5.1 跟踪。

**R69–R79 接续（基线 `b0191b74d`）**。[开发与核对记录](rounds-69-79.md)覆盖签发配置和计费身份续代、周期预警、过期证明回收与本人回执查阅、工作树清理、文档提案和撤销核对、多张审批单。SQLite v21，编排协议 72 条。完整 TASK 和 AC 仍未签收。

**R62–R68 接续（基线 `b0191b74d`）**。[开发记录、验证边界和待取证项](rounds-62-68.md)覆盖受管会话清理、还原时核对本地删除决定、随包 CLI 配对与自愿创建快捷命令、结算后最小回执、Unix 同一文档的一次性撤销。当前 SQLite v21，编排命令 72 条。完整 P0–P2 仍未签收，开发缺口见[终审 §5.1](final-p0-p2-audit.md#development-queue)。

**R57–R61 接续（基线 `b0191b74d`）**。[本轮开发与取证范围](rounds-57-61.md)包括归档预览和事务清理、生产调度器 1/3/5 Worker 取证、内部 MCP stdio、ACP v2 协议和受管账户预留绑定。R61 时为 72 条 wire 命令、SQLite v20。真实供应商、三端运行、正式发布仍缺同源证据。

**R52–R56 接续（基线 `b0191b74d`）**。[实施、验证和外部证据清单](rounds-52-56.md)记录签名参考价、复合预算继承、Windows 数据库与锁权限、凭据证明与终账修订、冻结历史新建待批计划。SQLite v19，线协议 71 条命令。下文历轮结论按当时源码保留，终审 §5.1 对应子项以新台账为准。未达全量签收。

**R48–R51 接续（基线 `777a2eacf`）**。本轮覆盖八项复审问题，包括调度与移动工作区的授权时序、恢复回合的预算释放、触发器历史凭据、Git 基线与中断发布核验。详见 [整改与验证记录](rounds-48-51.md)。P2 的完整验收仍需补齐托管和外部实测回执。

**R44–R47 接续（基线 `ddf9b14ef`）**：针对十项复审问题，R44 `93dd8e03c`、R45 `d124f1dee`、R46 `0754d8fb5` 本地独立 checkpoint，R47 绑定 Settings 全局代理修订并复核关联问题。详见 [R44–R47 分轮台账](rounds-44-47.md) 与 [复审记录](../../docs-issue/taomni-agent-platform-code-review-ddf9b14ef.md)。SQLite v17 严格区分真实退出、完整整轮最终费用、临时/部分费用和未决资金；缺可信生产 receipt 时继续保持 hold。归档独立 Cron 有 owner 管理入口，显式凭据未证则不触发。移动提交以真实 worktree index 和持久操作身份控制，未知禁止自动重放。补充复核：旧缺失凭据意图需 owner 明确确认并保持暂停，再单独恢复；移动提交在 ref CAS 前保存候选 HEAD/真实索引摘要，并复核最终 HEAD/ref；迟到过时 actor 拒绝不暂停整个 Core。独立源码补审另修 IPC lease 前捕获代次、exit/stop/shutdown 实际 actor 及交接、无长设备锁 Git inspect、跨 native-turn receipt 冲突与迟到恢复未知 hold。末轮追加 owner 受权 Session/Vault SQLite 版本保护与 clone unknown ID 保留；真实跨端/故障恢复仍开放。仅局部整改；真实 provider/费用 connector、已配对移动端、跨平台隔离与 P0–P2 各 AC 仍未签收；不自动推送、触发工作流或发布。

**R40–R43 接续（基线 `bc6e0b9d5`）**。本地针对十项复审要求推进生产整改：取消计划与已批准执行的权限语义、实时 writer 授权、移动端回复与工作区生命周期、独立自动化预算和范围化退出/费用核对、价格刷新围栏和历史价表。SQLite v15/v16 保留老数据的资金与价格历史，不推断未知费用、退出或丢失价格窗口。实际开发、验证及未完成项见 [R40–R43 台账](rounds-40-43.md) 与 [独立复审整改](../../docs-issue/taomni-agent-platform-code-review-bc6e0b9d5.md)。本轮不替代 P0/P1/P2 TASK/AC 全量验收；真实 provider 账户、隔离、业务域与签名等缺口继续按最终审计推进。

**R31–R39 接续（基线 `5a22afdd4`）**。本轮先处理 R31 的祖先授权、委派预算、写者时间、重试、自动化资金绑定、PR 计划、下载与手机 clone 评审问题。实际整改、测试与部分未完成项见 [R31 整改记录](../../docs-issue/taomni-agent-platform-code-review-20261227-r31.md) 及 [R31–R39 台账](rounds-31-39.md)。R31 的 Core 预算维度接线仍不具备 provider-attested 付费账户身份与真实发票归属；未接通的业务域、跨平台隔离及受控 Provider 不因风险修补而被签收。[逐项 TASK/AC、19 域、42 预设及 11 引擎审计](final-p0-p2-audit.md) 保持开放，按实际新增能力更新，不扩大 P3。

R31 本地 checkpoint `7ae287b53`，`753ce1e95` 测试编译修正、`0091d7a55` 三项回归整改后定向 Rust 23/23 通过，integration 编译通过，D5 原跨进程回归待托管复测。R32 `322856b18` 补强真实 Windows 管道双向身份与权限检查（独立 Windows GNU CLI 交叉类型检查），并有驻留 Provider 续轮的绑定复核增量；R34 接入 Unix 当前受管工作树 branch/HEAD 引用，R36 补强跨 Run revision 的预算绑定；它们仅是部分生产接入，其他 R33–R39 开发仍未完成。R32 后续接续（基线 `960933f2b`）落实 Windows discovery 文件真实所有者/保护 ACL、持久 ACL 卷与受信目录句柄、原子发布及 CLI 读取复核；仅 Windows 目标交叉类型检查，真实 Windows 生命周期与完整 profile ACL 尚未签收。R35 冷离线只恢复设备加密答复草稿、重新连接手动核对并提交，已确认设备撤销持久清理；mobile-web 本地全套 111/111，TC-MOBILE-022 托管 browser 待执行，进一步接入每设备持久能力 revision/回复 epoch 与主动私有 WebSocket 通知，拒绝旧 snapshot/草稿；最新 mobile 与 Fleet 定向 Vitest 156/156；真实真机/权限并发及剩余开发未签收。R38 现有桌面 HOTP 接入原子推进/持久防重复，独立实际 Engine 26/26（原代码确定性红测）；未新增 Agent OTP 或认证 broker、签名宿主未验收。R33 新增 Unix 受管工作树静态 SQLite 单表结构投影，Worker 独立内存只读连接与主窗口一次精确审批、实时撤权、CLI/产品 UI，不替代远程 11 类数据库。同批 R37 新增有界真实 DOCX 直接正文段落读取与 Core/CLI/UI，完整 Viewer/Notes/Undo 仍未完。R34 新增 Unix 当前工作树单普通文件 `fs.stat` 元数据、显式双权限与真实主桌面/CLI，不等于完整文件/SFTP/FTP 域。R36 补强有界价表、checked 计价、过期与未验证估算不释放 hold；真实账单身份、续期和 hard cap 仍未接通。R39 具名源码再核查见最终审计 §5.1，所有 AC 仍开放。

**R36 续期接续（`f3a7e6180` 工作树）**：进一步绑定不可漂移的历史定价观察与真实金额复核；预算 SQLite v14 增加主桌面人工确认已结束稳定 scope 的新周期、保留旧账本、未决/在途围栏和迟到正向差额结转。详见 [R31–R39 台账 §15](rounds-31-39.md#15-r36-接续--历史价格与人工闭合预算周期)。供应商账期、多账户发票、复合 scope 迁移/自动续订及严格 cap 仍未完成；未取得匹配 SHA 托管回执前不能签收 AC。

**2026-12-27 · R17–R22 增量与复审**。请求基线 `a36cb3469`，实际开工
`8e23f648c`（保留后续仓库配置提交），首批 R17 本地提交 `b79d97900`。
[分轮台账、TASK-01–26 / AC-01–19 / 42 项适配器逐项核对](rounds-17-21.md)
记录 R17–R21 实现与本地验证。[R22 九项复审整改及验证](round-22.md) 记录当前工作区结果。
SQLite v12 新增设备授权代次，升级时撤销旧版待决交接，保留已决历史。线协议仍为 68 条。
**未达全量验收**。

**R23–R30 接续**：实际 R22 已提交为 `91be7244e`，开工工作树干净。
后续增量、生产入口、自审、实际检查及残留缺口见 [R23–R30 台账](rounds-23-30.md)。
R23 已提交 `8a9536636`，R24 已提交 `a7ecf7dca`，R25 已提交 `9dd6d759e`。R26 已提交 `330b38231`（手机身份、原审批目标及 clone 发布复核）。R27 已提交 `fa64ff42c`，新增 v13（Webhook 内容签名绑定与待决状态、Cron 待决槽）；预算未知费用不再按零结算，周期到期保持已有授权限制。R24 新增真实扫描取消线命令，当前线协议为 69 条；扫描取消仍以原请求最终回执为准，歧义候选拒绝导入。R28 已提交 `eb6440d14`（受限 Core Viewer、文档/ZIP、真实备份、实际插件清单及验证下载底层）；R29 已提交 `0b3332e29`（敏感域 fail-closed 真实准入边界）。R30 复审增加恢复冻结、授权 Run 元数据 FTS5、ZIP 根句柄与独立暂存、备份状态检查、42 项执行准入声明、完整 Grant 祖先链/当前授权回执防泄漏及全零模型摘要拒绝。P0–P2 全量状态、19 域、11 引擎、42 预设和具名 BLOCKED 见 [最终源码核查](final-p0-p2-audit.md)。当前托管验收与正式发布仍未取得新源码的回执。

| 状态层级 | 当前口径 |
|---|---|
| 代码已实现（含受限） | 单写者/实例发现、受限独立 HOME、Provider 协议、SQLite 实际只读、移动代次与工件发布、预算/自动化、受限 Core Viewer/ZIP/备份/插件清单、授权 Run FTS5 元数据、R202–R206 本人逐来源持久索引与 42 预设准入声明；完整接入未完成，明确区分策略探针及禁止项，见 §0.5 和 R30 逐项核查 |
| 本地验证 | 当前各轮实测数量、运行范围及失败修复见 [R23–R30 台账](rounds-23-30.md) 及 [R30 最终检查](final-p0-p2-audit.md)；R22 测试数字仅是历史基线。三端 QA 仅规划，禁止以计划、构建或本机单测冒充执行回执 |
| 托管验收 | BLOCKED：无新 SHA 的完整 runner receipts；按 §3.2 及具体外部条件验收，选例计划不计实跑 |
| 正式发布 | 未开始；三端签名安装/升级/回滚和模块 G1–G11 不闭合 |

- **P0 平台与云端**：Windows Job Object、macOS 受管进程退出证据有代码，
  但对应 AppContainer/文件与网络隔离链仍不完整，两端禁止外部 Fleet Provider
  启动。Linux bwrap 默认断网，不允许通过共享宿主网络绕开隔离；需受验证的
  受限网络中介。受信操作员可按独立 HOME 登录脚本准备已知凭据，恢复身份严格绑定。
  登录、进程与文件/网络隔离、退出/恢复实测均需托管证据。
- **P0 协议与账单**：旧/错代次、session、turn 和 stream 事件拒绝；
  Claude Code 原生限额接线不等同真实已验证硬限额，Codex/ACP 仅预留。仍需
  真实账号、双源账单核对（R24 已接入可取消扫描，但尚需真实原生验证）、扫描重启恢复和 ACP 实机。4 项已接入实现路径、38 项
  未验证（包括 ACP v2），未验证目录项禁止派发。
- **P1 业务**：§0.5 是实际准入范围。主窗口可显式申请、审批和撤销 Redis 版本权限，并支持
  有限真实目录及对象/SFTP/DAP 读取；Redis 单次授权/消费与审计事务原子发布，撤权
  审计失败不恢复已撤权票据，状态未知时界面不允许签发。不是 Worker 独立业务会话。R25 强化静态 SQLite 只读连接、文件身份和有界查询，原路径级资格需重新证明，Worker 不得借用桌面自由查询资格。剩余宿主域和
  外部目标继续保持不可用或受限；优先 Worker 独立授权、撤销及真实业务执行。
- **P1 产品**：交接双向持久化且限已配对设备/原目标/代次，撤权使未决票据失效；
  UI 可选三模型，PR Watch 核验本地仓库来源及已存在的头提交后领取准确修订，P3 可主动刷新。
  真实手机、外部 PR/P3、三端原生操作、剩余业务域和发布仍须补齐。

**历史记录 · 2026-12-26 · 第十二至十六轮**。从 `835fe975b` 接续。参见[本轮实现、操作条件及验证记录](rounds-12-16.md)。SQLite 升至 v10，协议增加 `handover.decide` 与 `pr.delivery`，共 68 条。手机交接由主窗口确认，暂存提交、推送与建 PR 分步审批，PR Watch 可生成待审只读计划。代码和本地证据可复核，三端、外部服务和发布验收仍未完成。

- **运行条件有变化**。外部 Fleet Provider 当前要求 Linux、可用的 bubblewrap、受管工作树、私有 HOME 和有效运行时租约。默认隔离网络，不继承个人登录目录。Windows 和 macOS 缺少对应强隔离实现，拒绝受管外部 Provider 启动。仅补测试凭据无法解决这些缺口。
- **预算与会话**。严格单轮上限只接通 Claude Code，其他 Provider 需要明确选择仅预留才可在该预算下继续。Worker 仅能领取主窗口核验并释放的一次性 Redis 版本。其他活会话读取仍限主窗口。
- **验证入口**。[Linux 集成工作流](../../.github/workflows/qa-orchestration.yml) 仅手动派发，保留匹配源码、CLI 和运行日志。三端产品回归仍按 §3.2 单独执行。下方历轮数量和结论只对应各自基线。

**历史记录 · 第六至十一轮**。从 `2b7670dac` 接续。参见[分轮变更、验证与剩余工作](rounds-06-11.md)和 [Linux SSH 执行器部署契约](ssh-executor.md)。本地已有计划权限收窄、加密答复草稿、受限活会话读取、桌面运行工具、移动 Git 操作、PR Watch 轮询状态、Vault Webhook 引用、回环文本预览和独立执行器实现。SQLite v9 会禁用含旧明文密钥的 Webhook，需重新配置 Vault 引用并注册。§0.5 标明实际可用范围。

**历史记录 · 第五轮**。分支 `feat/agent-platform-design` 以 `2367c5aa2` 为复审基线。实现和回归记录见[第五轮台账](../../docs-issue/taomni-agent-platform-code-review-2367c5aa2.md)。R5-01 至 R5-13 涵盖审批恢复、委派与域授权、SSH 与 IM、交接、DAG、计费、取消、Git 数据保全及三端用例。当前仅有本地证据，**尚未全量签收**。

| 层级 | 第五轮证据和边界 |
|---|---|
| 源码 | `9c4f6957f`、`caae4eaf7`、`b1ab25684` 及后续本地提交。SQLite 升至 v8，保留 v6 历史 SSH 未结记录，新增委派授权和修订来源关系。线协议保持 66 条命令 |
| 本地验证 | `cargo test --offline --locked --lib orchestration` 124 passed, 0 failed, 9 ignored。移动命令 8/8、bootstrap 14/14、CLI 5/5、集成测试 `--no-run` 编译通过，Vitest 64/64，工具测试 229/229，`pnpm build` 通过。全仓 `cargo fmt -- --check` 仍报告本轮范围外 `backup`、`browser`、`vendor` 的格式差异 |
| QA 静态检查 | `dev_contract`、`audit --gate`、66 条协议契约检查、`check:refactor` 和 9 个三端分片计划通过。`TC-AGENT-032` 覆盖三端浏览器及原生配置，`TC-AGENT-033` 用真实 Git 仓库覆盖三端原生计划批准与取消，`TC-AGENT-034` 仅 Linux 原生覆盖 Built-in |
| 托管与实机 | 当前 SHA 尚无运行凭证。历史 `776d1728c` 的 Linux 浏览器和 debug 回执及[第四轮台账](../../docs-issue/taomni-agent-platform-code-review-6c3ed31a3.md)只供对照。静态审计、选例和集成编译均不计实跑 |

本轮在本地保留提交。未推送、触发 GitHub 工作流、发布或使用真实外部凭据。回环测试不涉及真实对象外发。

以下托管运行与外部条件缺口保持未勾选并明确标记 **待托管 CI / BLOCKED**（附解除条件）：
- [ ] **待托管 CI（BLOCKED：未获推送与工作流派发授权）**：基于最新 `HEAD` 在 GitHub Actions 运行三端（Linux / Windows / macOS）`browser` 与 `native-release` 全部受影响用例（`TC-AGENT-001` 至 `TC-AGENT-035` 按平台适用性选取，编号按 §3.2 展开，`TC-WS-011`、`TC-MOBILE-003`）、`ui-contract`、完整 `crash-regression`（含 Windows WebView2/Named Pipe/AppContainer/NSIS 与 macOS WKWebView/AppKit/分离窗口/IME 矩阵）以及 `cargo test --test integration orchestration` 实际执行。解除条件：授权推送分支并派发托管工作流，逐 shard 核对 `selection.json`/`ci-summary.json`/`summary.json`/`runner_receipt.json`。
- [ ] **BLOCKED（需已登录云端账号）**：已登录云端 Claude Code / Codex 账号的真实线上两回合出码实测、拒绝无副作用与实时+JSONL 双源账单对账。解除条件：在受信环境提供有效 OAuth/API 测试账号并跑通真实 provider 用例。
- [ ] **BLOCKED（缺一次性数据库服务端实例与凭据）**：其余 7 种数据库实机只读资格证明（PanWeiDB、Oracle、SQL Server、StarRocks、ClickHouse、Presto/Trino、HBase — 无证明引擎默认锁定关闭自由 SQL 查询；此前 `776d1728c` 已在本地测通 SQLite、Redis 7.4.1、MariaDB 12.1.2、PostgreSQL 10.0，当前 `HEAD` 需在托管受信环境重跑同 SHA 回执）。解除条件：提供各目标引擎一次性服务端容器/实例与受限只读凭据。
- [ ] **BLOCKED（需外部真实远端目标、凭据与外发授权）**：真实外部 SSH 服务器部署 [v1 执行器](ssh-executor.md)并跨机演练（24a）、真实测试 IM 租户收发联调（24b）、外部第三方 MCP 客户端跨端联调（24c）及专用 GitHub 测试仓库推送、创建 PR、远端核对与 PR Watch 长跑。解除条件：提供专用测试服务器/IM 租户/GitHub PAT 与明确外发授权。
- [ ] **BLOCKED（需远端发布签名流水线）**：正式三端安装包（含 `taomni-cli` 随包安装/升级/回滚/卸载）、签名目录、旧目录兼容矩阵与模块化发布门禁 G1–G11 托管回执（含 G5 `core-only`+`full` `crash-regression` 及 `TC-RDPS-PERF-01-performance-budget` `modular_rdp_p95=true`）。解除条件：在获授权的发布流水线提供签名密钥并归档 G1–G11 每门禁回执。

### 0.0b 历史记录 · 第四轮复审（`R4-01`–`R4-14`）整改总览

详见 [第四轮代码复审与完整整改台账](../../docs-issue/taomni-agent-platform-code-review-6c3ed31a3.md)：
- **`R4-01`–`R4-06`（P0 授权、数据与执行边界）**：已在 `87457c3de`、`991f4f6e8` 完成源码修复并补齐先红后绿回归（Built-in 隔离与未知 Agent 拒绝、MCP 秘密零持久化+历史清理+还原换代失效、Coordinator 事务级跨 Run/跨子树控制拒绝与 Core 归属父/角色、真实收件人+`deliveryId`+`consumerGeneration`+已消费投递的 `handoff.ack`、无损 NUL 路径与树 OID/指纹一致的 Worktree 安全清理、真实 `russh` 传输与 DB 权威 epoch/标准幂等/无凭据 fail-closed）。
- **`R4-07`–`R4-13`（P1 真实执行、结果与 P3 闭环）**：已在 `289c3ae44`、`f500a4eb0`、`ccdb76bb2` 完成源码修复与回归（长目标未截断+固定仓库/OID+下游物化上游产物树+移除 `"workspace"` 默认、生产共享 Claude/Codex 启动计划+只读沙箱+失败/EOF 分类、规范提供方/模型统一+多轮逐轮预算核销+未知不作零、显式竞速模型传递与中途仅清理新建 Git 资源、独立外部 MCP 生命周期+标准 JSON-RPC `/mcp`+写提案归属与重鉴权、IM 策略先于去重+`template_repos`+`fleet-approve`+三项 P3 可操作配置面板、`domain_auth` fail-closed+真实磁盘 `search.local`+真实 `domain.notification` 事件）。
- **`R4-14`（验证与交付证据）**：已在 `ccdb76bb2` 与本文档收尾提交完成正/负例全命令与 DAG 集成测试补强、7 条 `TC-AGENT-*` 与目录同步、本地允许校验全绿、9-shard 托管选例规划与诚实口径更正。

### 0.0a 三轮复审（`R3-01`–`R3-16`）与 P3（`TASK-24a/b/c`）整改总览

详见 [第三轮代码复审与完整整改台账](../../docs-issue/taomni-agent-platform-code-review-0b80b6b0f.md)（第四轮复核暴露的残留缺口已在上述 `R4-01`–`R4-14` 中全部闭环修补）：
- **`R3-01`–`R3-08`（P0 阻断）**：已在三轮落地主路径，并在第四轮补齐 Built-in 隔离（R4-01）、事务级跨 Run 控制（R4-03）、无损工作树清理校验（R4-05）与下游产物物化（R4-07）。
- **`R3-09`–`R3-16`（功能与验证缺口）**：已在三轮落地，并在第四轮补齐规范用量/预算逐轮核销（R4-09）、竞速显式模型与 Git 回滚（R4-10）、fail-closed 域授权与诚实能力分类（R4-13）、66 条线命令同步与正向/跨 Run 断言（R4-14）。
- **P3（`TASK-24a/b/c` · `AC-16`）**：已在第四轮补齐真实 `russh` 传输（R4-06）、独立回环标准 MCP JSON-RPC `/mcp` 运行时与令牌零持久化（R4-02/R4-11）、IM 策略前置与 `fleet-approve` 及可操作三项 P3 配置面板（R4-12）。

### 0.0 二轮复审（`CR-01`–`CR-20`）整改总览（含三轮补强）

| CR 编号 | 级别 | 修复提交 | 状态（已实现 / 已接入 / 已验证 / 待验证） |
|---|---|---|---|
| `CR-01` | P0 | `33b46320b` | 已实现 · 已接入移动路由 · Linux Rust/Axum 已验证 · 真机实测待验证 |
| `CR-02` | P0 | `33b46320b` / `77adf41d1` | 已实现 · 已接入 `ApplicationRuntime::try_start` · Linux 生产入口 E2E 与原生已验证 · Win/macOS 待托管 CI |
| `CR-03` | P0 | `33b46320b` | 已实现 · 已接入桌面事件流与去重 · Vitest/浏览器/原生已验证 · Win/macOS 待托管 CI |
| `CR-04` | P0 | `33b46320b` | 已实现 · 已接入 v4 `checkpoints` 表与 Core 核验 · Linux Rust 真实 Git 仓库已验证 |
| `CR-05` | P0 | `33b46320b` / `77adf41d1` | 已实现 · 已接入生产监督者恢复/单槽/审批占槽 · Linux 生产 E2E 已验证 · 云端已登录账号待验证 |
| `CR-06` | P0 | `33b46320b` | 已实现 · 已接入命名分支/成果固定/安全清理 · Linux Rust + E2E 已验证 · Win/macOS 待托管 CI |
| `CR-07` | P1 | `33b46320b` | 已实现 · 已接入 `vault_lock`/`vault_unlock` · Linux Rust 已验证 |
| `CR-08` | P1 | `77adf41d1` | 已实现 · 已接入目标身份绑定与实测取消/重连探针 · SQLite/Redis 7.4.1/MariaDB 12.1.2/PostgreSQL 10.0 已实测 · 余 7 引擎 `BLOCKED` |
| `CR-09` | P1 | `77adf41d1` | 已实现 · 已接入启动只读迁移真实 `ai_chat_threads` · Linux Rust 含备份还原已验证 · 正式升级包待验证 |
| `CR-10` | P1 | `77adf41d1` | 已实现 · 已接入 `domain_dispatch.rs` 真实执行器与拒绝未知动作 · Linux Rust 已验证 |
| `CR-11` | P1 | `33b46320b` | 已实现 · 已接入 `claim_in_run`/停止/放弃/失败/对账 · Linux Rust 已验证 |
| `CR-12` | P1 | `33b46320b` | 已实现 · 已接入主机条件重验/生产 Cron/PR 主动轮询/HMAC Webhook 入站 · Linux Rust 已验证 |
| `CR-13` | P1 | `77adf41d1` | 已实现 · 已接入两步 `handoff.prepare`→`confirm` 并移除旁路 · Rust/Vitest/`TC-AGENT-031` 已验证 |
| `CR-14` | P1 | `33b46320b` | 已实现 · 已注册桌面命令与明文传输拦截 · Linux Rust 已验证 · 真机待验证 |
| `CR-15` | P1 | `77adf41d1` | 已实现 `listener_win.rs`（owner-only SDDL DACL）· 已接入 `service_client.rs` · 便携逻辑单测已通过 · Windows 真机实测 `BLOCKED` |
| `CR-16` | P1 | `77adf41d1` | 已实现 · 已接入插件禁用升级撤权、内部 MCP `delegate_task` 与 `worker.stop` 级联取消 · Linux Rust 已验证 |
| `CR-17` | 用量 | `77adf41d1` | 已实现 · 已接入持久行号、代次键、长度前缀哈希与实时/日志合并去重 · Linux Rust 已验证 |
| `CR-18` | 契约 | `77adf41d1` | 已实现 · 前后端与用例统一对齐 `recordsUpserted` · Vitest/`TC-AGENT-030` 已验证 |
| `CR-19` | 契约 | `77adf41d1` | 已实现 · 已接入 `crate::proxy::resolve_default` + `settings`/`custom`/`direct` 三路由 · Rust/Vitest/`TC-AGENT-030` 已验证 |
| `CR-20` | 契约 | `77adf41d1` / `de9f35686` | 已实现 `race.create`/`race.select` · 契约脚本与单测在三轮 R3-16 扩充至全部 **62 条**线命令与全主体权限矩阵 |

下方未勾选项均有剩余工作。**部分**表示已有局部代码或测试，**待接入**表示缺产品路径，**待取证**表示缺相应环境的验收记录。依赖见 [§2](#packages)，每项按工作包关联的 [§3 AC/V](#test-cases) 核对。局部实现可以并行，缺少证据的能力保持关闭。每次迭代回填提交、平台、用例、结果、证据位置及未验证项，按子项验收后再勾选。

代码入口以 [启动](../../src-tauri/src/runtime/bootstrap.rs) → [CoreState](../../src-tauri/src/state/core.rs) → [OrchestrationClient](../../src-tauri/src/orchestration/service.rs) → [监听器](../../src-tauri/src/orchestration/listener.rs) 为起点，先检查 [ApplicationRuntime](../../src-tauri/src/runtime/mod.rs) 的启动与退出所有权。测试从 [bootstrap 测试](../../src-tauri/src/runtime/bootstrap/tests.rs) 和 [独立 CLI 场景](../../src-tauri/src/orchestration/cli_test.rs) 扩展。

以下 §0.1 至 §0.4a 保留各阶段原始进度，测试数字只适用于记录时的版本。当前能力和未验项以 §0 顶部、§0.5 和[R30 最终源码核查](final-p0-p2-audit.md)为准；原[第十七至二十一轮逐项复核](rounds-17-21.md)作为历史对照；历史数字不迁移到当前版本。

### 0.1 Spike 与 P0a

- [ ] **TASK-01 · 本地代码与 Rust 闭环已完成，待原生二进制与跨平台取证 · D1–2**。已将 UDS 监听与 `orchestration.discovery.json` 发布从 `OrchestrationClient::new` 移至 `ApplicationRuntime::try_start`（`src-tauri/src/runtime/mod.rs`、`src-tauri/src/orchestration/{service,listener,dispatch_cmd,ipc}.rs`、`src-tauri/src/mobile/headless.rs`），`bootstrap()` 构造阶段不再启动后台线程或发布发现文件。已在 Linux 本地通过 `runtime::bootstrap::tests`（14/14，含未启动即销毁、重复启动幂等与 0700/0600 权限、启动失败回滚与重试、第二 writer 拒绝且共享桌面保留主发现文件、无 AppHandle/无 DISPLAY 建 Run/查事件/订阅/重启持久化、关闭与 Drop 后无残留）与 `orchestration -- --include-ignored`（50/50 含真实 `taomni-cli` 管道测试）及 `pnpm check:refactor`。缺口：尚未在本机 `com.taomni.app.qa` 原生二进制和 Windows/macOS 托管 runner 上取得 `TC-ORCH-001` 实跑回执。
- [ ] **TASK-02 · 本地代码、真实协议子进程与 `claude 2.1.358` 握手已完成，待可用 OAuth 账号与托管原生取证 · D3–4**。新增无窗口单写者 `CcActor`（`src-tauri/src/orchestration/{actor_io,cc_frame,cc_actor}.rs`），强制显式 `worktree_cwd`、Unix 进程组停止证明、高优先级控制通道、有界行读取、无自动重启 watchdog、`--replay-user-messages`、`control_request/control_response` 按 `(actorGeneration, providerRequestId, session, turn, toolCallId)` 绑定且不释放槽、`--resume` 精确校验 session_id（不匹配立即停并返回 `ContextMissing`）。测试（`cc_actor_tests.rs`、`cc_d4_tests.rs`）：D3 双回合驻留/允许写盘/拒绝无副作用/重复决议拒绝/`--resume` 匹配与丢历史停止/EOF 断流未核实；D4 单槽 A/B 独立目录轮换（早答与晚答、真实 `taomni-cli` 过 UDS 调 `ask` 与 `worker-done`、同驻留 PID 投递与 `--resume` 投递、峰值槽 ≤1）；实机 `claude 2.1.358` 二进制握手捕获真实 `session_id` 并准确识别本机 OAuth 过期为 `authentication_failed` -> `AuthenticationRequired`。缺口：本机 `claude` OAuth 会话已过期，真实云端两回合出码与 `TC-ORCH-005` 托管受信作业待可用账号补齐。
- [ ] **TASK-03 · Linux 本地 D5–D7 闭环已完成，待 Windows Release 与跨 UID 托管取证 · D5–7**。D5（`recovery_tests.rs`）：真实 OS 子进程 `SIGKILL` 强退覆盖全部四断点（`prepared` 意图作废、`dispatched` 真实写盘计数后强退转 `unknown` 且永不重放、`post_worker_done` 保留提交回执且未确认停止前不结算、`pending_approval` 重开作废 open/allowed 审批），并核对 worktree 隔离与人工 `effect.reconcile`。D6（`listener.rs`、`cli_test.rs`）：修复过期代次返回 `PROFILE_CHANGED`（退出码 5），扩充真实 `taomni-cli` 子进程负例矩阵（`--lease-token` 拒绝、缺 `--profile-dir`、错 profile、错 generation、过期 epoch、错 audience、worker 越权、0700/0600 权限与零秘密泄漏）。D7（`protocol_vectors_tests.rs`）：完整落地 `upstream.md` §4 全表向量（O1/O2、O3/O4/T2、O6/O7、T3/T5、T6/T7、T8/T11、Codex 字符串/数字请求 ID、ACP v1/v2 分流）。缺口：Windows Release 控制台/管道 ACL 与跨 OS 用户（不同 UID/SID）fixture 需跨平台受信 runner 验证。
- [ ] **TASK-04 · 本地代码与 Rust/脚本契约闭环已完成，待跨端集成取证**。补齐 `OrchestrationStore::open_read_only` 与 `OrchestrationService::open_read_only`（无 writer lease、拒绝所有写操作返回 `Unauthorized`、允许只读查询与观察），`events.since` 保留边界断档返回 `RESYNC_REQUIRED` 与代次变化返回 `PROFILE_CHANGED`，升级 schema 至 v5（兼容 v1→v5，更高版本拒绝写），同步全部 62 条线协议命令到 `contracts/orchestration.v1.schema.json` 并接入 `scripts/check-orchestration-contracts.mjs`（`pnpm check:refactor`）防止 Schema/Rust/TS/CLI 漂移（`p0a_tests.rs` 与 `dispatch_all_commands_tests.rs` 验证）。
- [ ] **TASK-05 · 本地调度、公平性、委派与持续监督者已完成，待多端实机取证**。通过持久化 `run_fairness` 表实现跨 Run 轮转公平性且跨重启保留，同时保留同 Run FIFO 与单槽早答/晚答语义；在 `admission.rs`/`dispatch_cmd.rs` 放通 Coordinator 限 Run 范围的 `task.create`/`task.list`/`mail.send`/`question.answer`/`gate.resolve`/`worker.stop`/`worker.abandon`/`task.progress` 与 Worker 限 Run 范围的 `task.list`/`mail.send`/`task.progress`；新增持续 Rust 编排监督者 `src-tauri/src/orchestration/supervisor.rs` 驱动真实 lead 通过 `taomni-cli` 动态委派子任务、组播、权限审批桥接、停止证明、依赖提升与 `Run.settled`（`p0a_tests.rs` 闭环验证）。
- [ ] **TASK-06 · Linux CLI 与受管租约已接入，待跨进程续租与三端实机取证**。R190–R193 限制续租主体、原始截止时间和双受众一致性。`supervisor.rs` 受管签发/轮换/撤销最小租约并仅经 `0700`/`0600` 私有文件与 stdin 管道传递（严禁 argv/日志）；`taomni-cli` 补齐 `task-create`（`--spec-file`）、`task-list`、`progress`、`send`、`answer`、`worker-stop`、`worker-abandon`、`gate-resolve`、`--full`、`--body-file`（拒符号链接）、`--retry-request`（`0700`/`0600` 请求证明持久化）及 Windows Named Pipe 传输实现，macOS `getpeereid` 校验已就位。缺口：macOS/Windows 实机 ACL 与跨主体测试。
- [ ] **TASK-07a–c · Linux 本地权限、Vault 锁定撤权、受控执行器与 `bwrap` 隔离实测已完成，待 macOS/Windows 隔离取证**。新增 `src-tauri/src/orchestration/controlled_exec.rs`：`ControlledFileExecutor`（规范化根路径防 `..` 与符号链接逃逸、原子写、执行前复验 `GrantScope` 与 Vault epoch、`EphemeralSecretFilter`、`CaptureCursor`）与 `ControlledCommandExecutor`（显式 argv/环境白名单、进程组取消、有界输出脱敏与真实 Linux `bwrap` 沙箱执行）；`probe_linux_bwrap_enforcement()` 在本机 Linux 实测正/负例（工作树内写成功、树外写拒、`--unshare-net` 断网）均通过；`OrchestrationService::on_vault_locked` 递增 Vault epoch、撤销全部租约并作废未消费审批。缺口：Windows AppContainer/Job 与 macOS 隔离实测。
- [ ] **TASK-08 · Linux 本地隔离工作树与安全清理已完成，待 Windows/macOS 与压测取证**。保留内置只读检查，新增 `src-tauri/src/orchestration/worktree_mgr.rs`：按仓库串行锁、受控 Git 环境、为每次 attempt 创建独立 worktree 并冻结 40 位 `base_commit`（不改用户脏树与 index）、严格校验 `.taomni/worktree.json` 与 `SetupApprovalBinding`（不匹配拒绝）、白名单复制非凭据忽略文件、无退出证明或已隔离（`quarantined=1`）禁止清理或复用。
- [ ] **TASK-09a · 本地监督者接入 `CcActor` 闭环已完成，待真实已登录 Claude 账号取证**。`supervisor.rs` 已将 `CcActor` 接入调度领取、工作树分配、原生权限→SQLite 审批→回传原请求、`on_provider_idle`、停止证明与 `Run.settled`，保留原个人聊天 `agent/cc_bridge/process.rs` 不变。R561–R565 又增加了主窗口漏收后的复核交付与撤回处理。此前记录的本机 `claude` OAuth 已过期，本轮未使用真实账号。
- [ ] **TASK-11 · 本地旧线程只读导入与备份/还原集成已完成，待端到端安装包升降级演练**。新增 `src-tauri/src/orchestration/store/legacy_import.rs` 只读导入 `taomni.db` 中 `ai_threads`（按 `(source_kind, source_id, source_revision)` 幂等去重、损坏行隔离到 `migration_quarantine`、保留原 `taomni.db`）；将 `databases/orchestration.db` 经一致在线备份 `backup_to_path` 接入 `src-tauri/src/backup/engine.rs`（排除发现文件/锁/租约）并在 `backup/restore/{paths.rs,../restore.rs}` 接入 `PRAGMA quick_check` 与还原换代。
- [ ] **TASK-14a · 本地规范 SQLite 账本、Claude/Codex 扫描器与代理价表已接入，R154–R157 支持分批提交与显式续扫，待真实双源 UI 对账和进程中断取证**。新增 `usage_ledger.rs` 与 `usage_scanner.rs`：v3 规范表 `usage_records`/`usage_scan_cursors`/`usage_pricing_table`、同请求通道取最大合并（`provisional -> confirmed` 不重复累计）、Claude `<synthetic>` 跳过与 `advisor` 分列、Codex `response_id`/累计差值/重置歧义/fork 历史抑制、半行续读与轮转检测、拒符号链接、取消即停 I/O、UTC 存储按时区拆日桶、版本价表与代理故障不回退直连（`directFallbackUsed: false`）。

### 0.2 P0b

- [ ] **TASK-09b、TASK-10 · 本地双向 actor、实机 `codex 0.180.0` 握手与多驱动监督者已完成，待真实已登录双回合出码与托管原生取证**。新增无窗口 `CodexActor`（`src-tauri/src/orchestration/{codex_actor,codex_actor_tests}.rs`：三路 JSON-RPC 分流、严格保留数字/字符串请求 ID、显式 `thread/resume` 缺失返回 `ContextMissing` 不静默换线程、两回合允许/拒绝写盘与实机 `codex 0.180.0` `app-server --stdio` 握手退出实测通过）与 `AcpActor`（`src-tauri/src/orchestration/acp_actor.rs`：ACP v1/v2 显式协商拒绝 v2 冒充 v1、`resident_only` 不静默 `session/new`、禁止自动选 `allow_always`、两回合允许/拒绝实测通过），并在 `supervisor.rs` 接入多驱动启动与实时用量写入 SQLite `usage_records`。缺口：真实云端账号双回合出码与托管三端原生 `TC-ORCH-005` 回执。
- [ ] **TASK-12 · 本地事件订阅、审批归属转移、真实 Diff 与用量面板联调已完成，待跨端分离窗口原生矩阵取证**。`commands/orchestration.rs` 接入每订阅事件转发推送 `orchestration:event`，`src/lib/orchestration/ipc.ts` + `src/stores/orchestrationStore.ts` 接入实时事件监听与 `events.since` 增量追平（自动处理 `RESYNC_REQUIRED`/`PROFILE_CHANGED`），补齐 `approval.transfer` 跨窗口归属转移按钮（`FleetApproval.tsx`）、提取 `FleetDiffReview.tsx` 并对齐 `handoff.confirm` 契约，完整保留 DEC-05 断点布局与五个入口。前端 `src/components/agents/__tests__/` 45/45 全部通过。缺口：Windows/macOS 托管原生分离/并回/系统 IME 矩阵证据。
- [ ] **TASK-13 · 本地真实 Git Diff 快照、双侧 blob 锚点、重命名/重复行重锚、已读分离与已完结修订任务已完成，待真实桌面双版本截图与托管原生取证**。新增 `src-tauri/src/orchestration/diff_review.rs`，接入 `review.diff` 与 `review.viewed` 命令并在 `plans.rs` 投影真实 `review_snapshots`（含 `baseBlob`/`reviewedBlob`/`oldPath`/`viewed` 与过时标注原代码片段 `originalSnippet`），已完结目标 `review.send` 自动创建关联后续修订任务；`FleetDiffReview.tsx` 展示重命名标识、绑定 blob 的已读切换与过时快照原代码对照，Rust 真实 Git 仓库两轮修订/重命名/重复行/已完结修订测试与前端单测均通过。
- [ ] **TASK-14b · 本地真实 SQLite `usage.summary`/`usage.scan`/`usage.pricing_refresh` 前端对账与过滤已接入，R158–R161 增加自然日与零值校验，待实机双源登录账单对账取证**。`FleetUsageView.tsx` 保留同步任务级指标兼容并在 `usage-ledger` 能力下查询真实 Rust 规范账本，支持 `7d`/`30d`/`92d`/`all` 区间、来源筛选、时区与价格表版本展示、已知估算与供应商上报费用分列、缺价/Advisor 计数及价格表过期重试刷新；`FleetSettingsModal.tsx` 补齐显式授权目录扫描与代理/直连路由选择。
- [ ] **TASK-15 · CLI 随包及主窗口用户入口已接入，三端安装与签名待取证**。R63 通过发布专用 Tauri 配置按目标架构暂存、验证配对版本和协议摘要。R64 的 Fleet 设置支持复制 CLI 绝对路径和手动管理当前配置下的快捷命令，不更改 PATH。私有记录和脚本必须完全匹配，拒绝临时 AppImage 挂载及同名外来文件。R66 仅凭原请求证明查询最小回执。R70 按桶清理过期证明，R80 支持离线预览与清理旧记录，R73 主窗口本人可跨重启查阅同一代次的本机请求登记。仍需验证正式安装、升级后旧 shell、移动应用、降版、卸载归属和签名。
- [ ] **P0 集成 · TASK-25、TASK-26**。本机 Rust 去重 133/133（含真实 Fleet 入口 E2E 与 1/3/5 Worker 性能基线）+ 前端 Vitest 62/62 + 浏览器 QA 27/27 + 隔离 `Xvfb :10` 原生 QA 11/11 + `pnpm check:refactor` + `pnpm build` 全部通过；待 Windows/macOS 托管 runner、已登录云端账号与 G1–G11 发行验收。

### 0.3 P1

- [ ] **TASK-16 · R129–R135 新增 Linux 独立 PostgreSQL 与 MySQL 固定投影，当前版本实测仍待托管。历史本地 11 引擎策略表及 SQLite / Redis 7.4.1 / MariaDB 12.1.2 / PostgreSQL 10.0 实机只读与服务端取消资格证明已完成，待其余 7 种数据库实机实例取证**。新增 `src-tauri/src/orchestration/db_qualification.rs` 与 `db_qualification_probes.rs`：固化全部 10 种业务引擎 + SQLite 的服务端只读策略矩阵（明确 `sqlserver` `ApplicationIntent=ReadOnly` 仅作路由提示、`oracle` 需关闭 autocommit 并先声明只读事务、`hbase` 仅开放类型化 get/scan 且严禁 shell、无实证引擎默认关闭 `db.freeform_query` 仅开放固定元数据操作），并实机启动本机一次性 **Redis 7.4.1**（`taomni_ro` ACL 允许 `GET`/`SCAN`、拒绝 `SET` 返回 `NoPerm`、前后快照一致）、**MariaDB 12.1.2**（`taomni_ro` + `SET SESSION TRANSACTION READ ONLY` 允许 `SELECT`、拒绝 `INSERT`、真实 `KILL QUERY` + `PROCESSLIST` 服务端取消确认、`rows=1 == rows=1`）、**PostgreSQL 10.0**（`taomni_ro` 只读事务允许 `SELECT`、拒绝 `INSERT`、真实 `pg_cancel_backend` + `pg_stat_activity` 服务端取消确认）及 **SQLite**（从实际连接派生身份 + `SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only=ON`）全部验证通过。缺口：PanWeiDB、Oracle、SQL Server、StarRocks、ClickHouse、Presto/Trino、HBase 实机实例取证（无证明保持关闭自由查询）。
- [ ] **TASK-17a–c · 部分接入，已可核对固定 SSH 版本和只读 SFTP 文件，交互终端与远端写入待实现，见 §0.5**。新增 `src-tauri/src/orchestration/domain_exec.rs`（零 WebView 副作用回调），覆盖固定会话 SSH exec/terminal/SFTP 绑定（切换 UI tab 无法劫持目标会话）、Workspace/Git/LSP/已验证 DB 分派、FTS 本地检索脱敏 + `CaptureCursor` 限量分页、每 dispatch 滑动窗口通知限频与需人工确认的 `clipboard.write_text`（严格禁止 `clipboard.read`）；接入 `domain.probe`。
- [ ] **TASK-18 · 本地持久化跨域移交运行时已完成，待端到端原生验证**。新增 `src-tauri/src/orchestration/handoff_rt.rs` 并接入 `handoff.prepare` / `handoff.confirm`：入库前拦截提示注入指令与秘密原文、按敏感标签白名单与 UTF-8 字节预算冻结目标与字段到 SQLite `handoffs`、强制 `person_only` 确认、目标变更返 `PreviewStale`、单次投递到独立目标邮箱、撤销失效、`pending` 重连返 `EffectUnknown` 禁止静默降级 inline。
- [ ] **TASK-19a、TASK-19b · 本地移动编排 API、设备细分能力与 `mobile-web` 面板已完成，待真机/跨平台原生测试**。扩展 `src-tauri/src/mobile/auth.rs`（向后兼容新增 `DeviceCapabilities { observe, reply, approve, operate }` 与 `person_verified_at`）、新增 `src-tauri/src/mobile/orchestration_routes.rs` 并挂载 `/api/v1/orchestration/{snapshot,events,answer,approve,workspace}`（`admission.rs` 与 `approval.rs` 放通经服务端认证与能力校验的移动人类通道，强制拒收离线缓存批准 `409`、`person_only` 缺近期核验 `403`、工作区 create/clone/commit/handover 禁自动 setup、设备撤销立即 `401` 并通知断流）；新增 `mobile-web/src/OrchestrationPanel.tsx` 与单测（11/11 通过 + `pnpm build:mobile` 绿）。
- [ ] **TASK-20a · 本地 42 项目录、PTY OSC 仅 UI 提示与 `provider_native` 只读投影已完成**。`adapters.rs` 维护 42 项 Tier 1–3 目录，`github_pr.rs` 新增 `ProviderNativeSubagentProjection`（严格禁止创建独立 Dispatch/预算/授权）与 `PtyFallbackSession`（OSC 仅 UI 提示，不作空闲或授权证明）。R119–R121 由 `managed_pty` 启动独立只读终端，主窗口核对后仅写一次并单独报告退出结果，逐版本实机证据仍缺。
- [ ] **TASK-20b · 本地真实 Git 临时索引检查点与三模型隔离 worktree 竞速已完成**。新增 `src-tauri/src/orchestration/checkpoints.rs` 并接入 `checkpoint.capture`/`checkpoint.restore`：以独立 `GIT_INDEX_FILE` 捕获 tree 写入 `refs/taomni/checkpoints/<thread>/<turn>` 不碰用户 `.git/index`，超 10MB/LFS/子模块标 `Partial`，支持配额清理与安全恢复（默认新 worktree，Partial/活跃进程拒原地恢复）；多模型三路独立分支/worktree/预算竞速且人工选胜者后完整保留未选脏 worktree。
- [ ] **TASK-20c · 本地 portable handoff 字节预算、省略范围与 pending 重连保护已随 `handoff_rt.rs` 完成**。
- [ ] **TASK-20d · 手动交付已接入，GitHub 实机待验**。保留 `pr.preview`。R15 增加主窗口 `pr.delivery`，按暂存提交、推送和建 PR 分步复核。仅支持指定 GitHub origin 与单提交快进。未确认结果只读核对，禁止 `pr.merge`。
- [ ] **P1 集成 · TASK-25、TASK-26**。本机 Rust 去重 133/133（含真实 SQLite/Redis 7.4.1/MariaDB 12.1.2/PostgreSQL 10.0 与真实 Axum 回环 HTTP）、`mobile-web` 11/11 + `pnpm build:mobile` + 隔离原生 `TC-MOBILE-003` + `TC-AGENT-031/032/033` 全部通过；待其余 7 种数据库实机与 Windows/macOS 托管原生验收。

### 0.4 P2

- [ ] **TASK-21a · 本地持久 SQLite 预算账本与预留已接入，R162–R165 新增受管网关 429 限制，R207–R211 增加同账户多笔更正，R212–R216 增加供应商费用对照，R226–R230 增加独立签名的订阅权益与本机抵扣核对，R231–R234 增加复合预算可选签名日期，R250–R253 与 R301–R305 增加运行和所属定时预算的单账户与同源多账户逐轮核对，R311–R315 独立复核已登记定时与 Webhook 的真实触发及对应派发，待多端集成取证 · AC-02、10、14**。新增 `src-tauri/src/orchestration/budget_store.rs` 并接入 `budget.set`/`budget.status`：按 `(account|source|env|run|resetAt)` 键控持久化 `budget_reservations`，派发/恢复前按 `(scope_key, dispatch_id, turn_id)` 原子预留且幂等去重、跨重启一次性 80% 警告、严格预算无上界拒绝启动、超限阻止新派发、`unknown` 结果跨重启保留预留直至人工对账、重复结算不重复扣费或释放。
- [ ] **TASK-21b 定时与 webhook · 本地持久 Cron/DST 与原始字节 HMAC Webhook 入站已完成，待跨端集成取证 · AC-14**。新增 `src-tauri/src/orchestration/automation_rt.rs`（`automation_rt_tests.rs`）并接入 `trigger.register`/`trigger.fire`：基于 `jiff` IANA 时区将夏令时回拨规范化到单一 UTC 槽且持久化 `last_slot_sec` 防重放，默认跳过重叠、显式记录可恢复 `BlockedCredentials`/`BlockedBudget`；Webhook 直接对 HTTP 原始字节校验 HMAC-SHA256（防重序列化绕过）、校验 300s 新鲜度与载荷上限、持久化 `webhook_deliveries` 去重、拒绝载荷覆盖身份/权限字段。
- [ ] **TASK-21b PR babysit · 本地持久 PR Watch 归约器与 10/8 阈值修复已完成 · AC-14**。修复 `automation.rs` 并落地 `automation_rt.rs::reduce_pr_watch_tick`（`pr_watches` 表，接入 `pr.watch`）：仅父线程允许开启 watch、30s 待定检查与 2m 全扫及限流退避、忽略旧 head 检查失败、无变化不唤醒、**仅连续纯评论唤醒计入 10 次暂停且真实进展重置为 0**、连续读取失败 8 次暂停且成功清零、合并/关闭发终态通知并终止。
- [ ] **TASK-21c · 本地内部 MCP `delegate_task` 处理器已完成 · AC-02、06**。新增 `src-tauri/src/orchestration/delegate_mcp.rs`：拒绝 `ExternalMcp`/`ImBot` 外部入口（保留 P3 边界），复用 P0 父子深度上限、`GrantScope` 交集衰减、持久预算预留与子树取消级联。
- [ ] **TASK-23 · 本地 Core 签名插件映射与禁用/升级撤权已完成，待完整离线包/旧目录发布矩阵取证 · AC-15、17**。新增 `src-tauri/src/orchestration/plugin_bridge.rs`：不修改共享 `module.schema.json`，直接对接 `PluginRegistry` 核验安装与启用状态、版本下限及真实权限下限（`network.egress`/`vault.fixed-key`/`desktop.input`；空 `manifest.permissions` 绝不推断安全）、禁止纯前端模块调 host 命令仅开放 Core 只读 `viewer.read`、禁用/升级即刻阻塞新工作并作废未消费审批同时保留 `data/`。
- [ ] **TASK-22a–d · 部分执行器与硬禁用门禁已接入，下列策略和目标能力按 §0.5 核对**。新增 `src-tauri/src/orchestration/domain_p2.rs`（`domain_p2_tests.rs`）并接入 `domain.execute`：
  - **硬禁用清单**：无条件拒绝 `clipboard.read`、`sockscap.*`、`rdp.input`、`vnc.input`、`0.0.0.0` 及 `telnet/ftp/tftp/nfs/vnc/rdp` 本地服务、`vault.request_fill`/`vault.read_plaintext`、`production` 会话配置修改/删除、`backup.restore`/`backup.delete`、`pr.merge`、`hbase.shell`。
  - **22a**：对象存储（bucket/prefix 范围、GET-only ≤300s `person_only` presign）、文档/笔记/归档（草稿+undo、防 `..` 路径穿越）、DAP（`evaluate` 按可执行审批）、仅 `127.0.0.1` + TTL 隧道与 dev server、`backup.status`/`backup.trigger`、真回环 HTTP 断点续传下载器（校验 `Range`/`Content-Range`、取消即停 I/O、代理故障不静默回退直连、SHA-256 校验后原子替换）。
  - R296–R300 域 19 增加 `domain.execute` 的 `wsl.list` 受限分支。用户可在 Windows x64 主窗口的 Agent 设置中本人复核、停止或清除名称。串口和 nettools 保持禁用。
  - **22b**：个人数据独立闸门（`mail.search/read/draft`、强制草稿先行 + `person_only` `mail.send` 且未知发送禁重试、`calendar`/`contacts`；严禁同 Dispatch 与公网代码外发混授）。R280–R285 的 `orchestration_personal_mail` 为主窗口独立的临时审批入口，只有已启用的固定 Mail 版本可处理本地标题与联系人查询。R286–R290 另行选择并批准一条缓存正文，不打开附件。R291–R295 仅在相应账户支持时按时间窗批准本地日历读取。R306–R310 可本人复核本地纯文本草稿，保存后回读，中断登记只允许另行授权核对。
  - **22c**：独立空 profile 沙箱浏览器校验（拒绝复用用户 profile/Cookie、域名白名单、跨城重定向逃逸拦截）。
  - **22d**：用户显式选框/选窗截图、本地优先 OCR/语音（默认 `local_llm_only`）、绑定 `(targetId, authRoundId)` 的 `mfa.authorize_authentication`（不返明文 OTP/URI、HOTP 防重放、Vault 锁定即停）。
- [ ] **P2 集成 · TASK-25、TASK-26**。本机 Rust 去重 **133/133** + Vitest **62/62** + Linux 浏览器 QA **27/27** + 隔离 `Xvfb :10` 原生 QA **11/11** + `pnpm check:refactor`（6,792 文件、62 条契约同步、空 UI lint 基线）全绿；待推送后于三端托管 CI 补齐 Windows/macOS/签名包与 G1–G11 回执。

### 0.4a P3（TASK-24a/b/c · AC-16）

三个开关默认关闭。本轮面板新增主动刷新、失败显式反馈及旧代次/过期响应保护；MCP 不可确认状态不能签发新凭据。下列项目外部验收保持未勾选。

- [ ] **TASK-24a · SSH**。生产 Core 装配 Vault 支持的 `russh` 客户端。面板登记 Vault 引用和执行器路径。启动前持久化执行 ID，校验主机指纹与 v1 探测结果。结果未知时阻止再启动及环境改绑，停止需匹配 ID 和退出证据。已有 Vault 锁定、缺失凭据、回环传输、响应丢失及重启恢复回归。受信服务器需另行部署[远端执行器](ssh-executor.md)。
- [ ] **TASK-24b · IM**。通用幂等缓存和消息去重前均复核开关、频道、发送者、模板及仓库绑定。撤权后用原请求 ID 与参数重放也会拒绝。`fleet-approve` 仅受理普通审批，保留 `approve` / `reject`。真实测试租户收发待授权。
- [ ] **TASK-24c · MCP**。独立回环 `/mcp` 运行时仅一次返回原始 token。待写内容临时保存在本地操作表，审批表存摘要，备份清除正文。申请和执行均复核授权。替换前失败可重试，替换后丢回执转入未知状态，人工确认须核对目标文件摘要。外部客户端兼容性待实测。

### 0.5 各阶段收尾、历史性能基线与 §5.2 动作准入诚实分类矩阵

- **TASK-25 · 本地验证与托管计划，不等同签收**。R17–R21 增加隔离、
  身份/权限、计量、双向移动接续、PR 修订与 P3 UI 回归；更新
  `TC-AGENT-032/033`、`TC-MOBILE-003`、新增 browser-only `TC-AGENT-035`，
  同步 feature-list、policy/dependencies、Linux 集成工作流。真实授权手机和
  隔离执行在托管环境继续核验。R22 已重新生成 testid catalog 并通过正式门禁，
  见[复审记录](round-22.md)。
  三端 browser/native-release、ui-contract、完整 crash-regression、集成、
  性能与真实 Provider/外部服务回执未取得。
- **TASK-26 · v12 与 68 条命令契约已接入，待升级、还原及正式发行 G1–G11
  托管取证**。保留旧版已决交接，旧待决票据需重新发起；保留原个人
  聊天、历史 `taomni.db`、`mobile` 旧远控与 `module.schema.json`。
  P3 三开关默认关闭，正式签名包与 G1–G11 未执行。

#### 历史参考：Linux 1 / 3 / 5 Worker 生产监督者性能基线（记录于三轮 `776d1728c`，当前版本需在托管 CI 重测）

环境：Linux x86_64（Linux Mint 22.3），一次性 Git 仓库（`orchestration_perf_benchmark_1_3_5_workers`）：

| 并发 Worker 数 | 驱动路径 | 总耗时 (ms) | 审批到结算 p50 / p95 (ms) | 进程 VmRSS (KiB) | SQLite WAL 峰值 (B) | 退出残留 Worktree |
|---:|---|---:|---:|---:|---:|---:|
| 1 | 生产监督者 | 171.6 | 110.7 / 110.7 | 31,844 | 1,025,912 | 0 |
| 3 | 生产监督者 | 315.8 | 140.9 / 224.8 | 32,496 | 1,499,712 | 0 |
| 5 | 生产监督者 | 509.6 | 234.4 / 379.7 | 32,476 | 1,981,752 | 0 |

<a id="domain-actions"></a>
#### §5.2 动作准入矩阵（按 AC-11 / AC-19 / R5-03 分级）

[R30 最终核查 §3](final-p0-p2-audit.md)逐行列出架构 §5.2 的全部 19 个候选域、真实子集与未接通能力；[R17–R21 §2](rounds-17-21.md#domain-audit)保留历史对照。

| 分类 | 动作 / 域 | 当前分级 | 本机实证与限制说明 |
|---|---|---|---|
| 硬禁用（永久拒绝） | `clipboard.read`、`sockscap.*`、`rdp.input`、`vnc.input`、`0.0.0.0` 及 `telnet/ftp/tftp/nfs/vnc/rdp` 本地服务、`vault.request_fill`/`vault.read_plaintext`/`vault.fill_plaintext`/`mfa.read_secret`/`mfa.fill_plaintext`、`production` 配置改删、`backup.restore`/`backup.delete`、`pr.merge`、`hbase.shell` | **明确禁止（`ScopeDenied`）** | `domain_p2.rs` / `domain_dispatch.rs` / `github_pr.rs` / `db_qualification.rs` 强制拒绝；`domain_auth.rs` 缺失授权或工作树时默认 fail-closed |
| **真实可执行（Real Executable）** | `workspace.read`、`worktree.write`（受控原子文件执行器、路径/审批/Vault 绑定；不同于外部 Provider 的 bwrap）、`git.status`/`git.log`、Git Diff/Checkpoint/Race、SQLite 真实只读查询（`db.qualify_sqlite`/`db.query`/`db.list_tables`/`db.describe_table`）、`search.local`（授权工作树实际遍历/脱敏）、`search.history`（独立授权当前 Run 的临时 FTS5 元数据，无个人正文）、`orchestration_history_search`（R202–R206 主窗口本人逐来源持久索引，限定运行内四类元数据）、`notification.send`（持久化并发射真实 `domain.notification` 总线事件）、人审 `clipboard.write_text`、`backup.status`/`backup.trigger`（区分缺失/未知、不以存在作完整性证明；一致性脱敏 SQLite 备份、摘要、无覆盖）、`document.edit`/`notes.write`（授权工作树文本、Unix 私有快照、本人批准提案、原路径一次性撤销与恢复核对，R67–R78）、`notes.search`/`notes.read`（R254–R258 本机独立 Core Notes 公开标题及单条正文，Linux 受管单次授权）、`viewer.read`（真实 Core ScopedRoot 文本）、`archive.list`/`archive.extract`（ZIP 根句柄、摘要、独立 private stage；Windows 无可靠 stage 时提取禁用）、`plugin.list`（真实 registry 精确范围）、`server.start/status/stop`（限人工确认的回环 HTTP 纯文本快照）、两步+收件人证明 `handoff.prepare/confirm/ack`、手动 `pr.preview`、`pr.delivery`（本地暂存提交已单测，GitHub 推送和建 PR 待联调）、`handover.decide`、移动 `/api/v1/orchestration/*`、P3 `ssh.*` **环境/远端执行器**（需 Vault、已固定指纹和 v1 执行器；非 `domain.execute ssh.exec`）、P3 `im.*`、P3 `mcp.*`（真实回环 JSON-RPC `/mcp`） | **已接入执行路径，具体测试范围见分轮记录** | 执行前核对当前授权、工作树归属和审批绑定。P3 的本地证据限于测试服务与回环传输，外部条件见 §0.4a |
| **Redis 独立有限读取** | `redis.list_keys`、`redis.get` | Linux 具名 ACL、0 号库、逐次审批、仅指定键名或布尔值 | 其他类型、通用分页及真实实例证据待补，见 [R136–R138](rounds-136-138.md) |
| **独立 MySQL 元数据** | `db.mysql.describe` | Linux 逐列核对账号、版本、服务器 UUID 及 TLS，独立只读事务与取消 | 逐版本及实际托管证据见 [R133–R135](rounds-133-135.md) |
| **WSL 注册名称** | `wsl.list` | Windows x64 主窗口，核实当前账户下至多 64 个名称，单次授权最长 30 秒，关闭清屏。无 Worker 或 shell 入口 | [R296–R300](rounds-296-300.md) 注册 API 与真实 IPC 待验证 |
| **独立 PostgreSQL 元数据** | `session.list/get`（仅当前派发的操作）、`db.postgres.describe`（列名、类型分类、可空性） | Linux 主窗口、单独审批、独立 TLS 连接、只读事务与一次领取 | 仅限定测试或开发环境表列。实际版本及托管准入证据见 [R129–R132](rounds-129-132.md) |
| **受限会话读取** | `db.list_tables`/`db.describe_table`（8 类 SQL 会话，有限表/列元数据）、`redis.info_readonly`（版本）、`lsp.symbols`/`lsp.diagnostics`、`sftp.list`/`sftp.read`（home 顶层可见项/UTF-8 小文件）、`storage.list_buckets`/`storage.list_objects`/`storage.head_object`/`storage.get`（S3/Azure，最多 16 KiB UTF-8 预览）、`dap.threads`（数量） | 主窗口人工确认并指定真实已连接会话，见 [live_reads.rs](../../src-tauri/src/orchestration/live_reads.rs) | 无会话或目标/权限不匹配拒绝。仅 Redis 版本快照可单次释放给当前 Worker，60 秒过期；支持 `session.grant.status`/`session.grant.revoke`，签发/使用/查询求交现有范围。独立 Worker 实会话、各服务实例取证仍待办 |
| **实际执行器，业务入口待接** | `run_controlled_command`（Linux bwrap、断网、显式 argv、取消与限量输出） | 真实可调用 Rust 执行器和隔离探针，托管本原生用例 | 通用 Fleet 终端/构建 `domain.execute` 路径尚无生产调用者；不能以执行器测试冒充业务闭环。外部 Provider 另走 `provider_guard.rs` |
| **仅探针 / 策略闸门（Probe / Policy-Gate Only）** | `browser.navigate`（旧入口只校验目录与跳转策略。R376–R380 独立 `browser.snapshot` 仅按事先列出的公开章节执行）、 `plugin.invoke`（对接真实 `PluginRegistry` 校验安装/启用/版本/权限下限，宿主 RPC 调用诚实返回 `ToolUnavailable`）、`capture.screenshot`、`voice.transcribe`（本人/Vault/选择候选和明确本地/云出口策略），通用 `ocr.recognize` 不向 Worker 开放，R326–R330 接入独立本人入口、`mfa.authorize_authentication`（仅本人/Vault/目标和认证轮次输入门控，实际 broker/HOTP 防重放未接通，不再模拟授权成功） | **仅策略/探针（未宣称宿主副作用闭环）** | 策略拦截与权限下限已单测验证；宿主外设/插件 RPC 端到端执行待后续对应模块原生适配 |
| **未实现 / 未接通宿主适配器（Honest `ToolUnavailable`）** | `domain.execute` 下 `ssh.exec`/`ssh.terminal.send`/`sftp.write`、`storage.presign`、对象写入/删除、`dap.evaluate`/调试控制、`tunnel.start`/`mail.*`/`calendar.*`/`contacts.*`（此通用入口不可用。R280–R285 独立主窗口查询另行限制为 Mail 本地标题与联系人，R286–R290 另批单封缓存正文，R291–R295 已有日程缓存只读，R306–R310 新建本机纯文本草稿与核对）。R366–R370 已另接 Linux 的 `llm.chat` 单次领取，通用外部模型或任意提示调用仍未开放 | **诚实返回 `ToolUnavailable`（禁止虚报成功）** | `domain_exec.rs` / `domain_dispatch.rs` 对未挂接句柄动作一律显式返回 `ToolUnavailable`，绝不合成成功回执 |
| **外部环境 BLOCKED** | 其余 7 类数据库只读资格（PanWeiDB、Oracle、SQL Server、StarRocks、ClickHouse、Presto/Trino、HBase — 默认锁定关闭自由 SQL）；已登录云端 Claude Code/Codex 双回合与账单对账；真实外部 SSH 服务器 / 测试 IM 租户 / 第三方 MCP 客户端 / GitHub PR 长跑；三端托管 `native-release` + 分离窗口/IME + `ui-contract` + 完整 `crash-regression`；三端正式签名安装包、升级回滚与 G1–G11 | **BLOCKED（缺外部实例/凭据/授权）** | 每项解除条件已列于 §0 顶部 BLOCKED 清单；此前 `776d1728c` 本地曾实测 Redis 7.4.1 / MariaDB 12.1.2 / PostgreSQL 10.0，当前 `HEAD` 需在托管受信环境复测 |

- **完成口径**。本地证据见 §0、[R23–R30 台账](rounds-23-30.md) 和 [R30 最终核查](final-p0-p2-audit.md)。多上游快照分歧时阻止下游，需显式集成。Git 无法证明清理安全时保留目录和分支。外部执行器、云端账号、数据库、第三方服务、三端托管回执及签名发布均按 §0 逐项验收。

<a id="spike"></a>
## 1. 七个工作日的实验

**Conditional Go**。只验证决定后续是否值得投入的几条路径。按一名熟悉 Rust 运行时的工程师，配合可用的 CI 与 QA 支持估算。D1 先登记缺口。需要固定 CC 版本、授权测试账号、一次性仓库、独立 QA profile 和能执行真实子进程的 GitHub runner。没有对应条件时记录 blocked，继续独立实验，七天到期按证据裁决。CI 排队、账号接入和新增 runner 能力可能延长日历时间。

D1 与 D7 的 Rust 过滤器已有匹配项，见 [spike.rs](../../src-tauri/src/orchestration/spike.rs)。D7 的 `spike_protocol_vectors_legacy_migration_and_backup_roundtrip` 实测范围是迁移与备份，仍需补协议序列和真实版本证据。下列 `TC-ORCH-*` 均为**计划 ID**，未注册，不可直接派发。D2–D6 的跨进程步骤通过拟新增的 hosted native 用例和受信作业运行。示例命令的工作目录为仓库根。

| 日 / 工作包 | 当天最小交付与验收命令 | 必须看见的证据，失败后的范围 |
|---|---|---|
| D1 · TASK-01 | 固化一个 Run、A/B 两个 Task、一槽、事件和效果状态。`(cd src-tauri && cargo test --lib spike_invariants)` | 枚举 answer/idle/cancel、重复 done、同键异参、Gate 竞争。实际执行测试数大于零，所有序列并发峰值 ≤1，取消后无唤醒。失败先修状态机 |
| D2 · TASK-01 | 沿真实 bootstrap 启动无 WebView 运行时，临时 profile 持租约。`native_case linux TC-ORCH-001` | 不构造 AppHandle 仍能建 Run、查事件、退出。第二 writer 被拒。检查退出后 socket、句柄和子进程。仅 mock sink 通过不算 |
| D3 · TASK-02 | 固定真实 CC，驻留双向输入、两回合、受控工具预览与原生权限请求。`native_case linux TC-ORCH-005` | 保存脱敏 init、sessionId 对照、result、RPC 与决定顺序。允许一次、拒绝一次，确认拒绝无副作用。只验证驻留则禁止宣传休眠可恢复 |
| D4 · TASK-02 | A、B 分目录。A 提问，B 已排队，覆盖早答和晚答。`native_case linux TC-ORCH-001,TC-ORCH-005` | ask 回执不释放槽。A 真实结束 → B 启动 → B 退出 → A 同会话收到一次回答。权限悬挂仍占槽。若不能证明边界，仅允许人工续接 |
| D5 · TASK-03 | 在 intent 前、dispatched 后、回执提交后、审批待决时终止一次性 QA 进程。`native_case linux TC-ORCH-004` | 检查持久事件、计数目标和重启结果。只写一次，unknown 不重放，旧许可无效，已提交请求可查原回执。退出未确认的目录不能复用 |
| D6 · TASK-03 | Windows Release 控制台和 Linux UDS 最小请求。`native_case linux,windows TC-ORCH-003` | 重定向输出仅一个 JSON。校验错误 profile、旧 epoch、错误登录主体、错误 audience、worker 假冒 human 均失败，记录 ACL 与拒绝原因。无跨用户 fixture 则标缺口 |
| D7 · TASK-03 | 固定 Orca、T3 和 provider 版本，归档协议差异。`(cd src-tauri && cargo test --lib spike_protocol_vectors)` | 对照 upstream.md 的 O1–O4、T1、T2，覆盖 Codex request 及 ACP 版本分流。按下表裁决。协议回放不能充作真实 provider 兼容 |

拟用命令封装只负责发起工作流。先提交用例、准确注册 IDs、实现 fixture 和受信作业，再在对应工作流分支执行。D2 初版和 D4 完整版为同 ID 的不同提交，收尾须用最终 SHA 重跑。真实 provider 不向普通 PR 提供账号，单独绑定受信环境和固定二进制，未获可用凭据时不得伪造通过。

```bash
native_case() {
  gh workflow run qa-ui-auto-platforms.yml --ref "$(git branch --show-current)" \
    -f head="$(git rev-parse HEAD)" -f scope=selected -f platforms="$1" \
    -f modes=native -f native_release=true -f exact_cases=true -f case_ids="$2"
}
```

| D7 裁决 | 可继续 | 不能推出的结论 |
|---|---|---|
| 指定平台有匹配回执、关键不变量全部成立 | P0a 按已证实的能力开工 | 尚未验证三端安装、Codex/ACP 实机、终端、数据库、DLP 或业务域 |
| 部分缺证据 | 模型、契约、UI fixture、失败复现及独立平台验证 | 对应 provider/平台/恢复策略不准入。补齐同 SHA 真机证据再开放 |
| 发现双写、撤权失效、重复执行或身份混淆 | 最小复现、修正设计及重复实验 | 暂停依赖该边界的执行路径，不能通过加大并发或自动重试规避 |

<a id="packages"></a>
## 2. 工作包

路径约定 `core/` 指 `src-tauri/src/`，`orch/` 指其下 [orchestration/](../../src-tauri/src/orchestration/)。下表列目标职责，目录名以仓库为准。UI 为 `src/`，移动为 `mobile-web/`。下表括号内两位数字表示前置 TASK。S 为约 1–3 人日，M 为 4–7，L 为 8–15，XL 是须按所列子项独立估算的多个包。仅供排序，Spike 后按平台和 provider 实测修订。各包连同失败、恢复测试和必要的契约变更一起交付。不得把测试推到最后一个包。

### 2.1 关键路径与 P0

| 工作包 / 负责人 | 依赖 / 量级 | 交付、边界及完成标志 | 验收 |
|---|---|---|---|
| TASK-01 实验模型 · Core | 无 / D1–2 | `orch/spike.rs`、`runtime/bootstrap.rs` 测试接缝。无窗口、单写、事件和停止最小闭环 | AC-01、02 |
| TASK-02 真实回合 · Provider | 01 / D3–4 | `agent/cc_bridge/` 中提取一次受控试验路径，保存脱敏协议序列，验证一槽轮换 | AC-02、03、07 |
| TASK-03 故障与通信 · 平台 | 01、02 / D5–7 | 一次性效果目标、CLI probe、平台拒绝日志、裁决报告。移除实验专用绕行或限制在测试构建 | AC-04、05 |
| TASK-04 运行时与契约 · Core | 03 / L | `runtime/`、`state/core.rs`、`orch/{service,contract,store}/`。引导、writer、事务与 schema 导出，同步 TS、CLI、技能和漂移检查。只读客户端无调度权 | AC-01、04 |
| TASK-05 编排 · Core | 04 / L | `orch/{scheduler,mailbox,questions,gates}/`。DAG、组播、父子深度、启动熔断、attempt 结算和接续队列。按 O1–O4、T1–T2 验证 | AC-02、05 |
| TASK-06 身份与 CLI · 平台 | 04 / L | `src-tauri/crates/taomni-cli/`、`orch/ipc.rs` 与 `orch/listener.rs`。实现发现、配对、代理租约、角色、请求证明、错误和 JSON 帮助。三端负例同测 | AC-04 |
| TASK-07 权限底座 · 安全 | 04 / XL | 7a 主体和范围求交，7b 审批、owner、Vault epoch，7c 文件和命令受控执行及各平台能力探测。落点 `orch/{policy,approval,executor}/`。缺一项关闭相应能力 | AC-06、07 |
| TASK-08 工作树与效果 · Git / Core | 04、05、07 / L | `git/linked_worktrees.rs`、`orch/{worktrees,effects,recovery}/`。隔离目录、setup 审核、工作日志、取消、失联资源与对账，不能误清理用户树 | AC-05、09 |
| TASK-09 主力适配 · Provider | 05–08 / XL | 9a P0a CC 单 writer、result、权限和 resume。9b P0b Codex thread、三路读取与原请求决议。拆 `agent/{cc_bridge,codex_bridge}/` 和 `chat/stream/` 包装。保留原聊天 | AC-02、03、07 |
| TASK-10 ACP · Provider | 05–08 / L | `agent/acp_bridge/` 实测至少一项 v1 长尾配置、驻留与 load 缺失。v2 单独做能力协商和证据，未验证时拒绝冒充 v1 | AC-03 |
| TASK-11 数据迁移 · 存储 | 04、07、08 / M | `orch/migrations/` 和备份协调。迁移旧记录、损坏隔离、还原换代、回滚演练。旧入口保持可用 | AC-01、17 |
| TASK-12 收件箱 · 桌面 | 04 可开 mock，05、07、09、10 联调 / L | 首页等五处入口、`components/agents/`、`lib/`、`stores/`、`stubs/`。列表、详情、运行、审批、设置、窗口归属、双语和响应布局，依照 O6 与 T9 | AC-07、08 |
| TASK-13 Diff · 桌面 / Git | 08、12 / L | `orch/reviews/` 与 `components/agents/review/`。固化双侧锚点、草稿、多行、批次、重锚与修订证据。O7 | AC-09 |
| TASK-14 Usage · 计量 | 04 后建账，09、12 后全量对接 / L | 14a P0a `core/usage/` 解析、游标、对账、价表与代理。14b P0b 双 provider UI、未计量与迟到修正。T6–T8 | AC-10 |
| TASK-15 CLI 随包 · 发行 | 06、11 / L | `tauri.conf.json`、NSIS、`scripts/`、发布 workflow。三端安装、shim、升级、回滚、签名验证和卸载 | AC-04、17 |

P0a 最小集为 04–08、09a、11、14a。P0b 补 09b、10、12、13、14b、15。每期同步推进 25、26。D1 即可准备 CI fixture。组装演示必须经真实入口建立三个独立 Task，出现一次普通询问、一次拒绝和一次允许，完成两轮修订与用量对账。任一高危能力未证实则在 UI 标注缺项并禁用。

### 2.2 P1–P3 与共用工作

| 工作包 / 负责人 | 依赖 / 量级 | 交付、边界及完成标志 | 验收 |
|---|---|---|---|
| TASK-16 数据库资格 · 数据 | 07、08 / 每驱动 M 起 | `database/`、`hbase/` 旁新增独占受限会话与能力探测。先 PG、MySQL、Redis，再分版本和连接器验证余项。失败只启用已证实的固定操作 | AC-11 |
| TASK-17 首批业务 · 域维护者 | 07、08，DB 接入另依赖 16 / XL | 17a SSH exec、终端与 SFTP 后端化，17b 工作区、Git、LSP 和固定数据操作，17c 搜索、通知、剪贴板写。接入同一 executor 与限量 cursor，切 tab 无串线 | AC-06、11、19 |
| TASK-18 数据移交 · 安全 | 07、12、16 / L | `orch/{projection,handoff}/`。按字段脱敏、冻结目标、本人一次确认、独立上下文投递。复用 T3 的 pending 语义 | AC-06、12 |
| TASK-19 手机 · 移动 | 07、11、12，业务动作依赖 17 / XL | 19a `mobile/`、`mobile-web/` 的设备权限、订阅、监督与决议。19b 建项目、克隆、提交、Hand over 与重连草稿，保留移动远控原权限。O8、T9 | AC-07、13 |
| TASK-20 扩展体验 · 分包交付 | P0b，按子项依赖 / XL | 20a `agent/` 注册表、PTY、原生子线程投影（O5、O9、T2）。20b `git/` 检查点和独立竞速（T4–T5）。20c 依赖 18 的 portable handoff（T3）。20d 依赖 17 的 GitHub PR/CI 交互，自动 watch 留给 21 | AC-03、12、18 |
| TASK-21 自动化 · 调度 / 计量 | 05、14，PR 依赖 20d / XL | 21a 限额、预留、熔断（T1、T8）。21b 在 21a 后接 cron、webhook、PR babysit（T10–T11）。21c `delegate_task` 使用既有父子语义和取消（T2） | AC-02、14 |
| TASK-22 能力补全 · 域维护者 | 17、18，插件域另依赖 23 / XL | 22a 对象、文档、DAP、本地服务与模型下载。22b 邮件、日历、联系人。22c 空 profile 浏览器。22d 截图、OCR、语音和 MFA。按主方案 §5.2 逐动作准入，未实现项不注册 | AC-06、12、19 |
| TASK-23 插件映射 · 插件 / 发行 | 07、11 / L，清单演进独立评估 | `plugin/host/`、`plugin/services.rs`、`plugin/download/`。Core 白名单、命令权限下限、禁用清理、旧目录矩阵。首次不改共享 schema | AC-15、17 |
| TASK-24 外部入口 · 远端 | 17、18、21 / XL | 24a SSH environment 和失联对账。24b `mobile/im_adapter/` 白名单、去重与普通审批。24c 外部 MCP scope、独立监听、撤销和过期。独立开关 | AC-04、16 |
| TASK-25 测试与性能 · QA | 每一期同步 / 每波 M 起 | `qa-ui-auto-tests/`、`src-tauri/tests/integration/`、相关 workflow。按下表先基线后变更，真实磁盘、网络、provider、双主题和崩溃回归，形成差异清单 | 对应期全部 AC |
| TASK-26 发行与退场 · 发行 / 数据 | 本期 25、15，涉及模块时 23 / 每波 M 起 | 更新兼容契约、发布清单和回滚包。旧入口无剩余调用且历史可读后清除模拟与旧协议，记录签名与回执 | AC-15、17 |

**切包规则**。每个字母子项单独提交和验收。每个新业务动作用一张卡记录主体、输入、实际对象、授权、预览、效果、输出、取消、审计、恢复、三端支持和失败降级。没有证据时保持隐藏或只读。P2 触发器只能使用已准入环境，SSH 远端执行等 24a。P1 只读诊断和写代码分别验收后再串接跨域场景。

<a id="test-cases"></a>
## 3. 验收条件、层级与观测

章节号指[实现详细设计](../taomni-agent-platform-detailed-design.md)。B 为 GitHub browser，N 为 GitHub native，默认 Windows、macOS、Linux 分开取证。U 为本地单元或契约。N 观察真实进程、IPC、磁盘、网络和系统输入，涉及真实 provider、数据库或签名时需受信作业。以下 `TC-ORCH-*` 为**计划 ID**，落地时为每条工作流建立 `cases/TC-<id>-<slug>.testcase.yaml`，拆分用例同步登记独立 ID。[§0](#progress) 跟踪实际剩余工作。下表最后一列标注本机覆盖范围，三位数字指 `TC-AGENT-*` 的后缀。当前无整项 AC 的完整交付回执。

| AC / 详细设计 | 前置、动作 → 必须观察到的结果 | 验证 / 拟建 case / 最小证据 | 工作包 | 当前证据或缺口 |
|---|---|---|---|---|
| AC-01 §2、11 | 无显示启动、第二 writer、主窗关闭、备份恢复 → 一个调度者，视图关闭不停止，退出静默，旧代次拒绝 | V-01 U/N TC-ORCH-001，lease、子进程和事件水位 | TASK-01、04、11 | R23 writer/CLI 入口及 R30 换代冻结、备份副本冻结、原进程止损回归；同代次普通重启保留 Run。D1/D2 三端无显示/第二 writer/退出/恢复仍须当前 SHA 的托管实跑（TC-AGENT-013/MOBILE-003）。 |
| AC-02 §4 | 一槽、三任务、父子询问、Gate 冲突与取消 → 早答不插队，依赖一次解锁，三次启动失败后熔断，取消不再唤醒 | V-02 U/N TC-ORCH-001，确定性事件时间线及峰值 | TASK-01、02、05、09、21 | 本地单元：Built-in 双入口并发取消及混合终态收敛、单槽 A/B 轮换、父子委派与预算；R30 1/3/5 槽位保全与完整 Grant 祖先撤权阻断新领取/恢复，并保证无关任务继续。真实三任务编码、Provider 询问/拒绝/允许和 Worker 性能仍需同 SHA 托管验证。 |
| AC-03 §5 | 固定 CC、Codex、ACP v1 分别执行两回合、拒绝原生写、恢复失败 → 原请求应答，缺能力明示，旧事件无效，丢历史不静默换会话 | V-03 U/N TC-ORCH-005，版本、脱敏协议帧、目标文件前后。v2 独立能力报告 | TASK-02、09、10、20 | R18 增加启动 epoch、精确 session/turn、权限原请求与 ACP v2 关闭门禁；Linux 需真实 bwrap 和受限网络，真实账号两回合及登录/跨派发恢复待验，Windows/macOS 强隔离缺口 P0。 |
| AC-04 §3 | 两 profile、两个 OS 主体、旧租约、伪角色和错误 audience → 读写被拒，无秘密进环境或日志。有效请求 stdout、退出码可解析 | V-04 U/N TC-ORCH-003，ACL、对端和重定向记录 | TASK-03、04、06、15、24 | 72 条线命令同步；R23 私有 HOME/租约与逐派发身份、Unix UID/普通文件和 Windows 排他 listener / CLI 发现绑定，退出证明和会话恢复强化。完整 Windows ACL/跨 SID、三端 CLI 安装/权限负例待当前 SHA 实证。 |
| AC-05 §4 | 重复 done、遗失 ack、外发后崩溃、断流、abandon → 原回执可查，序号补齐，无重复副作用，孤儿及目录保持隔离 | V-05 U/N TC-ORCH-004，WAL 恢复后实体、目标计数、进程证据 | TASK-03、05、08 | 本地单元通过：Git NUL 路径与树 OID 核对、不可表示的路径阻止清理（R5-12）、MCP 写后丢回执禁止盲重放（R5-01）、`SIGKILL` 四断点单测与 `worktree_mgr` 安全清理；待三端托管集成与原生回执 |
| AC-06 §5、6 | 子权限扩大、未认证隔离、Vault 锁定、一次认证重用、cursor 换主体 → 拒绝且无敏感正文，headless 显示阻塞 | V-06 U/N TC-ORCH-006，合成标记在模型、日志和摘要的检查结果与拒绝码 | TASK-07、17、18、22 | R25 SQLite 真实只读身份；R26/29 精确设备/个人上下文、Vault 门控。R30 完整 Grant 祖先链、撤销/收窄/epoch 拒绝旧业务回执、数据读取不存正文、历史/备份回执保留最小 fence。Linux 断网、不共享宿主网络；Windows AppContainer/macOS 文件与网络隔离、独立域实例及真实负例仍待实现/托管。 |
| AC-07 §6、9 | 预览后目标变化、两个决策端冲突、并回、超时 → 一个可操作桌面 owner，一次合法消费，过期无写，person_only 拒普通渠道 | V-07 U/B/N TC-ORCH-002，窗口截图、决议和效果计数 | TASK-02、07、09、12、19 | 本地单元与 Vitest 通过：审批归属转移、移动 `person_only` 403/离线 409、Built-in 禁止模型批准与运行中取消（R5-10，Linux 原生 `TC-AGENT-034`）；待三端托管分离窗口/浏览器/原生回执 |
| AC-08 §9 | 五入口、筛选、切任务与断线 → 同一 Run，1280×800 有右栏，1150 收起，800×600 可打开详情，移动返回保留草稿和选择 | V-08 U/B/N TC-ORCH-009，双语、主题、两端字号、键盘与窗口证据 | TASK-12 | R20 三模型与双向交接，R24 用量扫描取消，R26 设备撤权，R30 42 预设实际准入、冻结 Run 历史只读与代次/断线状态清除；035/036 browser fixture 只是 renderer 流程。三端 browser/native-release、ui-contract、完整 crash-regression、键盘/IME 及真实设备待跑。 |
| AC-09 §7、9 | 两根目录并发、setup 变化、双侧多行批注、修订与重命名 → 未授权不执行，批次不重发，重复行不错误重锚 | V-09 U/B/N TC-ORCH-007，工作树、原 index、双版本截图 | TASK-08、13 | 本地单元通过：仓库与提交 OID 固定、仅物化成功派发的完整快照，所有权、隔离、引用和树 OID 逐项校验（R5-06）与 `diff_review`；待三端托管 `TC-AGENT-007/016/023/026/031/033` 实跑 |
| AC-10 §8 | CC/Codex 多源、半行轮转、fork、夏令时、过期价表 → 同一笔不重计，推理不加两次，未知和真实 0 分开 | V-10 U/B/N TC-ORCH-010，T6–T8 向量、游标、重算差量 | TASK-14 | 双源账本、迟到更正、缺价 unknown；R24 真正使用原扫描 requestId 取消 IPC、歧义候选拒绝；R27 精确关联/原子预算、未知费用不归零。真实硬限额/双源账单、长扫重启、跨环境价表仍待开发及同 SHA 证据。 |
| AC-11 §6.4 | 每个引擎/连接器在一次性库中用受限账号读取、取消、重连、越权写 → 目标未变，连接释放，证据不足时自由查询关闭 | V-11 U/N TC-ORCH-008，身份、版本、服务端限制与写前后快照 | TASK-16、17 | R25 actual SQLite 静态文件只读资格、authorizer/限量/取消和文件身份；8 SQL 桌面已连固定目录、Redis 版本、S3/Azure 有限对象读保留。Worker 独立业务连接及各引擎逐实例资格尚未完成；无证明自由 SQL 关闭。 |
| AC-12 §6.3、7 | 生产受限读 → 核对字段 → 独立代码工作树 → GitHub 预览。变更收件人、撤销或夹带原文 → 拒绝，授权仅达指定目标 | V-12 U/B/N TC-ORCH-011，真实出站接收清单、独立历史和效果 | TASK-18、20、22 | 本地单元与 Vitest 通过：接管与重连提升消费代次，`mail.ack` 同事务完成对应交接并拒绝旧消费者（R5-05）、源端 UI 仅入 `pending`、`github_pr` 预览；外网真仓库取证 **BLOCKED** |
| AC-13 §10.2 | 受信设备配对、建工作区、提交、接续、撤销与重连 → 草稿可复核，无离线批准，撤销后旧端不再获取事件 | V-13 B/N TC-ORCH-012，手机与桌面回执、仓库 head、设备状态 | TASK-19 | v12 双向持久化交接；R26 实际设备锁/代次/规范审批目标、单次本人证明、设备加密草稿、clone/create 原子不覆盖及撤权后禁止发布。真机授权、即时取消网络、重连、三端 Git 和接续同 SHA 托管未验。 |
| AC-14 §8、10 | 同时抢预算、重复 webhook、夏令时、PR 连续评论和读取失败 → 无重复触发，80% 提醒，超限停新任务，10/8 阈值可重现 | V-14 U/N TC-ORCH-013，可控时钟、服务端事件与预留流水 | TASK-21 | R27 多 scope 原子预算、80%、周期到期停止、unknown 不视为零；Cron/DST/重叠和签名 Webhook 防重放；PR 三游标与 head 复核/旧计划失效，10/8 逻辑保留；R30 完整父授权链收窄/撤销/期限挡住排队与恢复。预留不等价于严格硬 cap；真实 Provider 账单、GitHub 长跑与完整 UI/CLI 待开发/托管。 |
| AC-15 §10、11 | 新旧 Core × 清单/目录/离线包、模块禁用及升级 → 旧目录可用，签名与权限下限生效，前端模块无 host 调用 | V-15 U/N TC-ORCH-014，签名包、目录序列、拒绝日志 | TASK-23、26 | R28 真实 registry 有限清单、稳定版本权限下限、字面 slug 撤权与锁顺序整改，前端模块隔离。R280–R285 单独映射已签名 Mail 的所属权、标题和联系人读取，通用执行和管理仍需开发。真实启停/离线签名、三端旧目录矩阵待取证。 |
| AC-16 §10 | 远端断线、来源不明 IM、外部 MCP 过期 → 状态待核实，不能接管内部操作、批准本人动作或跨资源 | V-16 U/N TC-ORCH-015，远端状态与通道审计 | TASK-24 | 三独立 P3 配置面板主动刷新、错误/状态未知、旧代次响应保护；已有 Linux SSH v1 参考执行器。外部 SSH、租户 IM、第三方 MCP 和三端签名回执待验。 |
| AC-17 §11 | 旧数据升级两次、还原、降版、卸载 → 无重复历史、无活动授权恢复、CLI 版本配对、外部 PATH 项保留 | V-17 U/N TC-ORCH-016，安装清单、迁移样本及回滚记录 | TASK-11、15、23、26 | v12 旧交接代次兼容，v13 Webhook/Cron 列重复迁移安全；R28 真实提交态备份、scrub/VACUUM/quick_check/无覆盖，R30 换代/还原冻结旧 Run/撤销临时授权、历史及备份域回执脱敏保留幂等 fence、普通同代次重启保留。旧包真实升级/降版、恢复授权 UI/CLI 与签名托管待验。 |
| AC-18 §5、7、10 | 42 项逐一声明支持级别，PTY 分帧、原生子任务、三模型竞速、断点移交、部分 checkpoint、手动 PR → 无重复调度，未知状态明示，未选树不误删 | V-18 U/B/N TC-ORCH-017，按子项拆用例，兼容表、Git 对照和 PR 证据 | TASK-20 | 42 预设分项依旧保留：3 外部协议路径需受管前置、1 本地检查、38 个裸 ID 不可派发。R119–R121 增加受管 PTY 独立入口。R30 additive executionBoundary 与 UI 代次/连接失效保护；既有 2/3 模型去重、checkpoint、保全、分步 PR，真实三模型/原生子任务/PTY/v2/远端效果对账尚未完成。 |
| AC-19 §6.5、10 | 域操作切 tab、取消、代理故障、下载重启、插件停用 → 不串目标、不回退直连、取消停 I/O，续传失败明确重启，禁用动作无法发现或执行 | V-19 U/B/N TC-ORCH-018，逐域拆用例，目标记录、网络轨迹与残留清单 | TASK-17、22 | R28 真实受限 Core Viewer/文档/ZIP/备份/插件 inventory、严格下载 primitive；R29 敏感域拒绝合成回执；R30 Run metadata FTS5、ZIP 根句柄与备份状态拒绝未知；领域回执在当前完整 Grant 祖先链与 Vault 代次下重放，读取仅保存最小标记、重新读取需新 request ID，祖先撤销阻止待执行/恢复，模型零占位摘要在传输前拒绝。独立业务会话见各轮。R280–R285 Mail 固定本地读取和停用撤销已接入，R286–R290 仅为本人选择的单封邮件开通独立正文读取。R291–R295 加入只读日历及导入拒绝。R296–R300 主窗口单次读取 WSL 注册名称。R306–R310 本人固定账户新建本地草稿、回读及核对未知结果。R326–R330 本人选择 PNG 后使用签名截图模块本地识别。其余插件操作、外设/Browser/MFA、安全模型管理/代理/取消/断点全链路与三端 QA 未完成。 |

### 3.1 基线、用例与证据

先在实现 PR 的基线读取并执行相应现有用例，再记录预期变化。不要将已有用例的范围扩大解释为已覆盖新品。

| 现有 case / 功能 | 有意变化与保留断言 | 验证衔接 |
|---|---|---|
| `TC-WS-011-agents-worktree-orchestrator-and-global-search` / F-WS-6 | 占位提示变为真实入口。保留全局搜索、工作区和其他入口的可用性 | V-08、09，修改原用例对应步骤并补新流程 |
| `TC-TAO-HOME-027-native-coding-agent-handoff` | 保留既有 ACP handoff 目标与会话选择，不因编排默认值扩权 | V-03、12，原生复核历史路径 |
| `TC-AI-869-01-approval-window-routing-browser`、`TC-AI-869-02-detached-window-approval-native`、`TC-AI-869-03-closed-owner-fallback-native`、`TC-AI-869-04-pending-owner-reattach-native` | 原审批归属、并回与关闭恢复不退化，额外覆盖过期、撤销和新主体 | V-07，保留旧 chat 与新入口两套结果 |
| `TC-MOBILE-003-headless-no-display` | 现有 Linux 无显示启动。新增验证调度、连接与静默退出，另建 Windows、macOS 支持证据 | V-01、13，手机使用真实配对与授权会话 |

- 实现 PR 同步 [cases](../../qa-ui-auto-tests/cases/)、[policy](../../qa-ui-auto-tests/ci/policy.yaml)、[dependencies](../../qa-ui-auto-tests/ci/dependencies.yaml)、[feature-list](../../qa-ui-auto-tests/feature-list.md) 和 testid catalog。编排工作台现用 F-WS-6，跨域时另核对 F-AI-2.4、F-MOBILE-1 和 F1.11 影响。补稳定 id、covers、fixtures、modes、前置能力及清扫步骤。
- 桌面用例在 `ui_standard` 把详细设计 §9.2 的规则映射到每个观察步骤。原生真实 IPC、OS 键盘、IME、分离窗口、Vault、文件与签名各自采证。stub 只证明 renderer，协议回放只证明解析与排序。测试凭据、日志和截图禁止真实秘密。
- 三端均在隔离的 `com.taomni.app.qa`、一次性 profile 和无秘密示例仓库执行。同一环境串行。Windows 核对 NSIS、控制台、管道登录主体、文件锁和 Ctrl+Enter。macOS 核对两架构、签名与系统菜单、红绿灯、⌘Enter、输入法。Linux 核对无 DISPLAY 的 headless、UDS 权限、X11/Wayland、AppImage 和终端 Ctrl。每端均执行桌面、分离、并回、断线、停止、重启及旧版本恢复。
- 走查顺序为打开首页 → 新建 Run → 等待三 Task → 查看右栏 → 切窄窗打开运行详情 → 分离后回答和审批 → 变更目标拒绝旧预览 → 复核新预览 → 标注发回 → 查看用量 → 中断再接续。保存每次决议主体、原目标和效果数量。收尾核对进程、端口、临时目录、租约及测试服务端资源。未核实目录保留隔离标识。
- 性能以基线同机同仓库的 1/3/5 worker 比较，记录启动、首条状态、问题送达、批准到执行、恢复耗时 p50/p95、CPU/RSS、磁盘和 WAL 峰值。先量化再定阈值。不得以无样本或遗漏失败运行作基准。

### 3.2 检查命令与发行

实现迭代先跑对应单元、静态及构建检查。命令示例使用 Node 22、pnpm 10、Rust 1.94+。核对过滤器实际匹配数。本地按下列过滤器选择单元测试。全量编排、移动、启动、Git、跨进程与外部测试留给受信 runner，需匹配的 CLI 二进制与 `TAOMNI_QA_CLI`。无登录的真实 Codex 握手只在托管环境明确提供 native CLI (`TAOMNI_QA_CODEX_BINARY`) 后，由受管隔离路径验证；禁止使用个人 HOME 的默认 CLI 代替。改动尚未提交时另查工作区，开发契约检查只比较已提交差异。运行目录为仓库根。

```bash
pnpm exec vitest run src/components/agents/__tests__/ src/lib/orchestration/ src-tauri/plugins/screenshot/renderer/index.test.ts src/lib/appDialogs.test.tsx src/stores/orchestrationPricing.test.ts src/components/settings/BackupSettingsPanel.test.tsx src/lib/backupPreviousAgents.test.ts src/components/settings/backup/BackupPreviousAgents.test.tsx src/components/settings/backup/BackupRestoreParents.test.tsx src/components/settings/backup/BackupJournalGuide.test.tsx src/components/settings/backup/BackupRotationGuide.test.tsx src/lib/backupRestoreParents.test.ts src/stores/backupStore.test.ts src/stubs/backupRestoreStub.test.ts mobile-web/src/{OrchestrationPanel.test.tsx,WorkspaceActions.test.tsx,orchDrafts.test.ts,InstanceView.test.tsx,live.test.tsx} src/components/settings/AppProxyPanel*.test.tsx --maxWorkers=4
(cd src-tauri && cargo test --locked --lib -- \
  r52_ r53_ usage_pricing_tests usage_pricing_cmd \
  budget_cycle_tests orchestration::budget_store:: store::upgrade automation_rt::tests \
  r48_ wire_flows_tests::lifecycle_tests orchestration::pricing_fetch r3_16_every_wire_command \
  orchestration::store::restore_tests orchestration::store::backup orchestration::schema_export r55_ \
  orchestration::provider_home::tests r56_ r57_ r59_ \
  r60_ r61_ r62_ handle_ipc_envelope_enforces_handshake_and_lease \
  r63_ r64_ r65_ r66_ \
  r67_ r68_ r71_ r72_ \
  r73_ r74_ r77_ r79_ \
  r83_ r84_ r85_ r87_ r88_ r90_ r91_ r92_ r95_ r96_ r98_ r99_ r101_ r103_ r104_ r106_ r110_ r113_ r115_ r117_ r119_ r122_ r125_ r127_ r129_ r133_ r136_ r139_ r141_ r147_ r150_ r154_ r158_ r162_ r166_ r170_ r174_ r178_ r182_ r186_ r190_ r194_ r198_ r202_ r207_ r212_ r217_ r221_ r226_ r231_ r235_ r240_ r245_ r250_ r254_ r259_ r264_ r269_ r274_ r280_ r286_ r291_ r296_ r301_ r306_ r311_ r316_ r321_ r326_ r331_ r341_ r346_ r351_ r356_ r361_ r366_ r371_ r376_ r381_ r386_ r391_ r396_ r401_ r406_ r411_ r416_ r421_ r426_ r431_ r436_ r441_ r446_ r451_ r456_ r461_ r466_ r471_ r476_ r481_ r486_ r491_ r496_ r501_ r506_ r511_ r516_ r521_ r526_ r531_ r536_ r541_ r546_ r551_ r556_ r561_ r566_ r571_ r576_ r581_ r586_ r591_ r596_ r601_ r606_ r611_ domain_download::tests::range_requires_exact domain_download::tests::unsatisfied_range_requires domain_download::tests::completed_partial domain_download::tests::placeholder_digest domain_download::tests::cancelled_before plugin::dispatch::tests::renderer_cancel_maps_to_scoped_wire_id plugin::dispatch::tests::blocking_caller_cancellation_during_registration backup::compat_tests backup::generation_tests backup::tests::test_backup_restore_ backup::plugins::restore_tests:: fleet_search::tests search_notifications_rate_limit_and_clipboard_policy_enforced r3_08_budget_blocked usage_scanner::tests usage_scan_io::tests usage_scan_jobs::tests git_branch_read::tests::git_branch_reads git_branch_read::tests::git_branch_denies source_revision_checks_real_aba r44_stale_rejection provider_private::tests base_sandbox_never_mounts_the_host_root_or_home r82_ retry_preserves_unknown_effect_reason file_stat::tests:: sqlite_object_service::tests \
  approval_enforces_owner_preview r5_03_domain_dispatch_unified_auth local_document::tests domain_receipt_replay_rechecks_live_authority \
  opaque_ids_are_selected acp_v1_v2_split_and_osc r5_02_cross_run ordinary_creation_budget_tests \
  internal_delegate_task_attenuates vault::tests:: orchestration::cc_frame::permission_tests:: \
  --test-threads=1)
(cd src-tauri && cargo test --locked -p taomni-cli && cargo test --locked -p taomni-agent-isolation --lib && cargo test --locked -p taomni-profile-locks --lib -- --test-threads=1 && cargo test --locked --test integration --no-run)
(cd src-tauri && cargo test --locked -p taomni-mail-api --lib r576_ &&
cargo test --locked -p taomni-plugin-mail --lib -- r576_ host_handshake_matches_the_manifest --test-threads=1 &&
cargo fmt -- --check)
pnpm test:tools
node scripts/check-orchestration-contracts.mjs
pnpm check:refactor
pnpm build
git diff --check
git status --short
export PYTHONPATH=.agents/skills/qa-ui-auto/scripts
round_base=324ad2cbd
pr_base=origin/main
if ! git diff --quiet "$round_base" HEAD; then python -m qa_ui_auto.dev_contract --base "$round_base" --head HEAD; fi
python -m qa_ui_auto.dev_contract --base "$pr_base" --head HEAD
python -m qa_ui_auto.audit --gate
case_ids="$(printf 'TC-AGENT-%03d,' {1..153})TC-WS-011,TC-MOBILE-003,TC-MOBILE-022,TC-MODULES-013,TC-MODULES-014,TC-MODULES-015,TC-MODULES-047,TC-MODULES-061,TC-MFA-103,TC-UIC-031-backup-restore-cancel"
python -m qa_ui_auto.ci plan --scope selected --case-ids "$case_ids" --native-release
```

按实际分支重新核对两个基线。上例按 R52–R82 接续基线及本地 origin/main 编写。HEAD 仍是接续基线时，须将已跟踪差异与未跟踪文件合并后单独调用 `qa_ui_auto.dev_contract.evaluate`。受保护 testid catalog 须按规范生成；临时预览审计不代替最终本地 gate。涉及模块 renderer 单独用对应 production Vite 配置构建。新增对应集成测试后，在 CI 从 `src-tauri/` 运行 `cargo test --locked --test integration orchestration` 并核对非零匹配数。产品验收按 [GitHub QA 工作流](../../qa-ui-auto-tests/ci/README.md) 执行对应 ID，完整 `ui-contract` 和 `crash-regression` 在 browser/native 同步覆盖。§1 的 `exact_cases=true` 不自动补两套套件。PR 不含 signed-* 及其依赖时，匹配源码的 trusted selected 使用明确 case_ids、`modes=browser,native`、`native_release=true` 补齐。实机、跨进程、升级与签名只在工作流执行。

每个 V 保存 source SHA、工作流、runner 镜像、平台、模式、case digest、二进制/包身份、provider/驱动版本、样本和原始证据链接。按 shard 对照 `selection.json`、`ci-summary.json`、`summary.json` 与 `runner_receipt.json`。区分通过、失败、跳过、未跑和能力缺失。失败保留原始记录，修复后取最新匹配结果。计划或静态检查不作为执行凭证。

涉及模块与发布时，按[模块化方案 §5.0 和 §13.4](../taomni-modular-split-design.md)逐门禁归档。

| 门禁 | 额外证据 |
|---|---|
| G1、G2、G3、G4 | macOS 固定 Core/host 身份、Gatekeeper、TCC；Windows Authenticode、Defender 开启实跑下载 host；Linux noexec 及可恢复错误。沿用主线公证与安装件签名政策 |
| G5 | 同 SHA `core-only` 和 `full` 跑 crash-regression，full native 提供 `first_release_run`。full 加 `case_ids=TC-RDPS-PERF-01-performance-budget` 和 `modular_rdp_p95=true`，记录实测 p95、130ms 上限、首帧、帧率、带宽及样本完整性 |
| G6、G7、G8 | 强退孤儿清理、热升级与回滚、签名和路径拒绝。禁用或卸载保留 data，永久删除需本人确认 |
| G9、G10、G11 | core-only 依赖闭包，RPC 不兼容、超时、重复和取消，profile 租约、还原静默、GUI/headless 与 re-exec 回归 |

单模块及批量发布保留其他条目和冻结 legacyUpgrade，递增目录序列，所有平台的包、签名和 SHA256SUMS 先于签名目录。Core-only 沿用已验证目录，独立模块包留在安装器外。模块、目录、更新签名均须验证，最后发布 latest.json。缺任一适用证据保持该项未关闭。

<a id="handoff"></a>
## 4. 可复制的接续提示词

```text
在 feat/agent-platform-design 从 324ad2cbd 及后续本地提交接续 R83–R615 工作树，不假设所有轮次已提交或通过。先读 AGENTS.md、产品架构/详细设计、delivery.md §0/§0.4a/§0.5/§2–4、final-p0-p2-audit.md §5/§5.1、rounds-52-56.md、rounds-57-61.md、rounds-62-68.md、rounds-69-79.md、rounds-80-82.md、rounds-83-85.md、rounds-86-88.md、rounds-89-90.md、rounds-91-93.md、rounds-94-95.md、rounds-96-97.md、rounds-98-100.md、rounds-101-103.md、rounds-104-105.md、rounds-106-107.md、rounds-108-109.md、rounds-110-112.md、rounds-113-114.md、rounds-115-116.md、rounds-117-118.md、rounds-119-121.md、rounds-122-124.md、rounds-125-128.md、rounds-129-132.md、rounds-133-135.md、rounds-136-138.md、rounds-139-140.md、rounds-141-144.md、rounds-145-146.md、rounds-147-149.md、rounds-150-153.md、rounds-154-157.md、rounds-158-161.md、rounds-162-165.md、rounds-166-169.md、rounds-170-173.md、rounds-174-177.md、rounds-178-181.md、rounds-182-185.md、rounds-186-189.md、rounds-190-193.md、rounds-194-197.md、rounds-198-201.md、rounds-202-206.md、rounds-207-211.md、rounds-212-216.md、rounds-217-220.md、rounds-221-225.md、rounds-226-230.md、rounds-231-234.md、rounds-235-239.md、rounds-240-244.md、rounds-245-249.md、rounds-250-253.md、rounds-254-258.md、rounds-259-263.md、rounds-264-268.md、rounds-269-273.md、rounds-274-279.md、rounds-280-285.md、rounds-286-290.md、rounds-291-295.md、rounds-296-300.md、rounds-301-305.md、rounds-306-310.md、rounds-311-315.md、rounds-316-320.md、rounds-321-325.md、rounds-326-330.md、rounds-331-335.md、rounds-336-340.md、rounds-341-345.md、rounds-346-350.md、rounds-351-355.md、rounds-356-360.md、rounds-361-365.md、rounds-366-370.md、rounds-371-375.md、rounds-376-380.md、rounds-381-385.md、rounds-386-390.md、rounds-391-395.md、rounds-396-400.md、rounds-401-405.md、rounds-406-410.md、rounds-411-415.md、rounds-416-420.md、rounds-421-425.md、rounds-426-430.md、rounds-431-435.md、rounds-436-440.md、rounds-441-445.md、rounds-446-450.md、rounds-451-455.md、rounds-456-460.md、rounds-461-465.md、rounds-466-470.md、rounds-471-475.md、rounds-476-480.md、rounds-481-485.md、rounds-486-490.md、rounds-491-495.md、rounds-496-500.md、rounds-501-505.md、rounds-506-510.md、rounds-511-515.md、rounds-516-520.md、rounds-521-525.md、rounds-526-530.md、rounds-531-535.md、rounds-536-540.md、rounds-541-545.md、rounds-546-550.md、rounds-551-555.md、rounds-556-560.md、rounds-561-565.md、rounds-566-570.md、rounds-571-575.md、rounds-576-580.md、rounds-581-585.md、rounds-586-590.md、rounds-591-595.md、rounds-596-600.md、rounds-601-605.md、rounds-606-610.md、rounds-611-615.md、round-22.md、rounds-17-21.md（含 TASK-01–26、AC-01–19、42 项适配器及本地结果）、rounds-12-16.md、rounds-06-11.md、两轮 code-review 台账、upstream.md、prototype.html、ssh-executor.md、模块化/UI/QA 规范。先核对真实 HEAD、工作树、后续提交和测试/授权状态，保留现有成果。R22 已同步 catalog。核对后按授权范围提交及推送/派发；本地只允单元/契约/静态/格式/构建，不使用真实外部凭据或写真实对象。

P0：接续 Windows LPAC 与 macOS WASI 离线 ACP 文字程序，补完整工作区 AppContainer/Job Object、macOS 原生程序文件/网络隔离及可靠退出，Linux 真 bwrap 与受限网络中介；独立 HOME 受信登录、恢复与清理。不可证明即 fail-closed，禁止共享宿主网络。补 CC/Codex/ACP 真实两回合、原生审批/取消/恢复、硬限额能力与双源费用、账户绑定、取消扫描；预留不得冒充严格限额。P1：接续已实现的独立 PostgreSQL、MySQL、Redis、SSH 与 SFTP 目标，优先其他数据库 Worker 会话与撤权、逐域真实适配（SSH/SFTP、数据库、对象、LSP/DAP，余域按 §0.5），保持永久禁止项；补手机真机授权接续/离线恢复、真实三模型/检查点/分步 PR/未知效果、P3 外部联调及剩余入口。逐 TASK/AC 更新证据，38 未验证适配器不得冒充支持。

在允许的本地环境执行 §3.2 的全部相关检查及两个 dev_contract 基线（已提交与工作树分开）；授权后使用匹配源码的 qa-orchestration.yml 与三端 browser/native-release、ui-contract、完整 crash-regression、cargo test --locked --test integration orchestration。展开 001–153、WS-011、MOBILE-003、MODULES-061；032 三端双模式、033 三端原生、034 仅 Linux 原生、035 仅 browser fixture（三模型、设备选择、未知票据状态；不作真实执行证据）。逐 shard 核对 selection/summary/runner receipt，另按 §0 条件补云端/数据库/SSH/IM/MCP/GitHub 与 G1–G11、签名安装升级。无登录 Codex 握手需托管预置独立二进制；不使用个人 CLI 掩盖依赖。严格区分代码、本地通过、托管验收与正式发行；缺项具名 BLOCKED，不以计划或回放签收。
```
