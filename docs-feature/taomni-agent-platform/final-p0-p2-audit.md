# P0–P2 源码核查与未签收清单（R30 基线、R31–R400 局部开发增量）

基线：`91be7244e`（R22），分轮提交、实际验证与缺口见 [R23–R30 台账](rounds-23-30.md)。
依据 [总体方案](../taomni-agent-platform-design.md) §5.2–5.4、§6–11、§14.0–14.3、附录 C；
[详细方案](../taomni-agent-platform-detailed-design.md)；[TASK / AC](delivery.md)；[R22](round-22.md) 及 [历史复审](rounds-17-21.md)。
当前架构文档不存在编号 §16；以实际附录 C 的需求定稿核对功能清单，不虚构章节。

**验收结论：未达 P0/P1/P2 全量签收。** 下列“接入”只表示有实际生产调用链；“受限”表示仅列明的操作/主体可用；“探针”没有业务副作用；“未接通”不允许执行；“禁止”是设计永久禁止项。单元、构建、QA 审计/计划不是 hosted browser/native/签名验收。旧 SHA 的证据不能作为当前签收证据。TASK-24a/b/c、AC-16 属于 P3，不纳入本轮完成统计；既有外部 SSH、IM、MCP 回归保留，P1 固定会话 SSH 和 P2 内部委派仍在本范围。

**R31 增量（从 `5a22afdd4` 接续）**：详见 [最新问题整改](../../docs-issue/taomni-agent-platform-code-review-20261227-r31.md) 与 [分轮台账](rounds-31-39.md)。TASK-05/07a/07b/11/12/19b/20d/21a/21b/21c 及 AC-02/05/06/07/08/13/14 的运行时、权限、重试、预算/自动化和移动 clone 路径有修补；TASK-22a 下载底层及 AC-19 增加续传恢复保护。真实账户归属、实际外部 Provider、多域独立 session、系统隔离及签名发行依然是开发或验收缺口。R31-07 仅部分实现，不能将保守账户限额计作精准多账户 ledger；R31-10 不等同模型管理器，R31-11 不等同三端真机验收。以下历史矩阵仍保留未签收项；本轮没有新增 Agent 预设支持等级、外部 DB 引擎资格或可派发个人域。

**R32 增量（部分实施）**：TASK-03/06 的 Windows Named Pipe 生产入口现通过共享 Win32 token 检查双方 SID、登录 AuthenticationId LUID、session 和实际管道精确受保护 DACL，限制一个实例；实际 pipe writer token 在处理帧前复核，CLI 发送 lease 前复核服务端。Windows GNU CLI 交叉类型检查不是 Windows 原生执行。后续 Windows discovery 文件/受信根目录 ACL、新建私有 DACL、句柄相对原子替换与 CLI 实查已接入；完整 profile ACL、AppContainer、macOS/Linux 隔离、真实 Provider 身份/协议仍待开发，AC-04/06 未签收。见 [分轮台账](rounds-31-39.md#4-r32-实际增量--windows-ipc)。

**R48–R51 增量**。见[复审整改与验证](rounds-48-51.md)。补充授权代次、恢复预算、触发器重启和换代、手机提交基线及显式核验。遇到非完整发布、未知来源回执或工作树变化仍保留未决状态。真实 Git、提供商和三端托管证据待取得。

**R396–R400 · 继续上次已解压的 Agent 还原**。[完整暂存与缺失指令](rounds-396-400.md)仅在无进行中日志、原归档及全部文件均通过复核后提供单独确认，重启前后核对同一份现场。TC-AGENT-110 已登记。残缺目录处置和三端真实重启仍待完成。

**R391–R395 · Windows 上次还原前的 Agent 安全副本**。[离线收紧与主窗口复核](rounds-391-395.md)单独核对滚动副本，归档审核按本人、实例、完整清单和 Vault 世代限时交付一次。含 Agent 数据须由真实主写者确认，已有恢复现场不覆盖。TC-AGENT-109 已登记，真实 Windows 权限和重启待托管验证。

**R386–R390 · 核对起始网页上的相邻章节链接**。[单次文本链接导航](rounds-386-390.md)要求独立 `browser.click` 计划。本人核对两个网址和方向，第一份文档的链接验证通过后才允许访问第二份文档。TC-AGENT-108 已登记。托管隔离和实际网络待验。

**R381–R385 · 同名会话的计量归属**。[请求、回合与原登录共同复核](rounds-381-385.md)要求本机证据一致才会关联原派发。迟到证据明确排除原归属时保留冲突并复核预留，不能移到另一账户。主窗口按日期和来源核对三类计数，TC-AGENT-107 已登记。真实双账户计量和正式凭证仍待验。

**R376–R380 · Linux 公开文档提纲**。[已批准页面的隔离文本浏览](rounds-376-380.md)仅接受内置 Rust 教程章节，一次 HTTPS 读取，不跟随跳转。独立临时目录中的 HTML5 解析器只输出有限标题，限原只读 Worker 领取一次。TC-AGENT-106 已登记。真实网络和隔离待验。

**R371–R375 · Unix 本机分支列表**。[单独审批和按页读取](rounds-371-375.md)限制在原仓库、原任务和活跃派发。变更引用、撤权和锁定都会阻止继续查看。TC-AGENT-105 已登记。真实链接工作树和托管桌面待取证。

**R366–R370 · Linux 离线模型答复**。[单独批准一个公开问题](rounds-366-370.md)使用固定数据文件、配套 CPU 解码器和无网络隔离。原只读 Worker 仅能按编号领取已批准的一次答复。TC-AGENT-104 和可选的托管推理场景已登记。真实模型、进程、跨平台和签名包待取证。

**R361–R365 · 逐户复核历史回合**。[原始登录和派发证明](rounds-361-365.md)在 Linux 主窗口区分现用与候选账户。每页最多 8 个回合，对同一回合多个预算来源去重，保留原币、美元、冻结和缺失用量的区别。TC-AGENT-103 覆盖登录换代、限流账户、账单与过期页。真实登录和正式计量仍待取证。

**R356–R360 · 本地模型数据管理**。[固定版本、代理、后台任务和校验](rounds-356-360.md)在主窗口复核 3 个独立的 Qwen GGUF 文件。只保存核验过的模型数据，支持取消、重开、重启后续传、完整文件重验和单独确认移除。TC-AGENT-102 及三端回环网络取证步骤已登记。旧版零摘要包仍拒绝。真实下载、隔离执行与推理证据未取。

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

## 1 · TASK 拆项复核

**R44–R47 增量（不改变全量未签收）**：TASK-06/07/09/14/21a/21c 对入口与 writer/commit 实时 Vault 代次、实际 actor handoff 与退出、移动 Git worktree/index/持久 operation、独立归档 trigger 管理、凭据准入、v17 fenced 全轮费用完整性、Settings 代理修订发布进行了接续修补。映射及验证边界见 [复审](../../docs-issue/taomni-agent-platform-code-review-ddf9b14ef.md) 与 [台账](rounds-44-47.md)。真实最终费用 receipt 的生产 connector 尚无，保守拒绝释放未知费用；真实三端、配对移动端、provider 账户、外部域及签名交付仍需适用证据。补充复核：旧缺失凭据意图需 owner 明确确认并保持暂停，再单独恢复；移动提交在 ref CAS 前保存候选 HEAD/真实索引摘要，并复核最终 HEAD/ref；迟到过时 actor 拒绝不暂停整个 Core。独立源码补审另修 IPC lease 前捕获代次、exit/stop/shutdown 实际 actor 及交接、无长设备锁 Git inspect、跨 native-turn receipt 冲突与迟到恢复未知 hold。末轮追加 owner 受权 Session/Vault SQLite 版本保护与 clone unknown ID 保留；真实跨端/故障恢复仍开放。未关闭任何完整 AC，不扩大 P3。

**R40–R43 增量证据**：在 `bc6e0b9d5` 基线之后，针对审批与 writer 权限、移动端授权/恢复、周期预算和价格一致性进行了十项复审整改，涉及 TASK-06/07/14/21 等。独立问题、生产实现、验证状态与遗留边界参见 [复审记录](../../docs-issue/taomni-agent-platform-code-review-bc6e0b9d5.md) 与 [分轮台账](rounds-40-43.md)。本节及下文不因这些风险降低而自动关闭 TASK 或 AC；未取得真实退出/付费账户/签发与跨端托管证据的能力继续保守阻塞。

| TASK | 实际代码范围（含基线保留与本轮新增） | 仍未完成的开发或验收条件 |
|---|---|---|
| 01 · Spike | Run/Task、单写者、无窗口入口与 WAL；R23 锁身份/普通文件、排他 listener；R30 容量测试 | D2 无 WebView 真实启动、第二 writer、清理，三端匹配 SHA 托管证据 |
| 02 · Provider Spike | 原 CC 双向协议、单槽、询问/审批，Linux 有限 Messages / Responses 人工放行，Windows 和 macOS 指定 ACP v2 离线文字 | D3/D4 指定真实版本、已登录隔离账号、允许/拒绝、A/B/A 两回合与驻留恢复证据；隔离网络中介未完成 |
| 03 · 故障/通信 Spike | 代次/epoch、故障核对、R23 UID/session transport；R30 还原刷新；R32 Windows 管道真实 SID/LUID/session 和实际 DACL 双向核验、discovery 文件身份和实际 ACL。R391–R395 Windows 离线复核固定的还原安全目录。R396–R400 按原实例复核完整目录与缺失指令 | D5 真进程异常、D6 跨 SID/UID、D7 独立 provider 协议实证；完整隔离与其他 Profile 数据/租约 ACL 仍待开发 |
| 04 · 运行时/契约 | 单 writer、CLI/事件；72 条命令，v29 DB，R24 `usage.scan_cancel` 跨 writer 取消 | 三端运行时及 ABI 验收；旧 Core 遇新 schema 不写，仍需正式升级/降版验证 |
| 05 · 编排 | DAG/邮箱/阻塞/公平性、预算 scope、内部委派、真实持久化槽位与停止后释放，R71 精确工作树清理意图与中断保护 | 真三 Task 询问/拒绝/允许/二次改码、真实进程停止和重启恢复；1/3/5 actual Worker 性能 |
| 06 · 身份/CLI | UID/登录 session 约束、实例发现、私有 proof/租约，严格拒绝代次/epoch；R32 Windows 管道及 discovery 文件身份/权限实查、驻留续轮前重新核验持久化绑定，R54 Windows 私有数据库权限，R63 配对，R66 同实例 24h 最小回执，R70 按桶回收，R73 主窗口跨重启查阅，R80 离线预览和清理，R145–R146 Windows 旧派发目录分批核对，R190–R193 在授权截止前对当前进程的原租约做限时续租。R391–R395 独立的 Windows 安全副本权限预览与受控收紧 | Windows 真实 profile ACL 与服务签名身份、旧证明清理与重启查阅实证、三端安装/权限负例 |
| 07a · 授权 | 已有 grant/人类/worker 交集、Vault epoch，R25/26/27 逐动作复核；R30 完整祖先链、撤销/收窄/换代重放 fence 与最小回执，R254–R258 笔记独立授权与逐次领取 | 每个真实业务域独立 session/object 授权、出口和注销；不能沿用主窗口身份 |
| 07b · 审批 | owner/preview hash/dispatch/budget/device generation 检查，R30 恢复时冻结，R75–R78 文档提案仅本人可批，多票据选择 | 多窗口/IME、本人真实认证轮次与副作用并发实测；无 MFA broker |
| 07c · OS 隔离 | Linux bwrap 独立网络、独立 HOME/退出证明、R98–R100 受签 Claude Code 与 R110–R112 Codex 纯文本逐次审批网络出口，R106 单进程 LPAC 辅助检查、R108 macOS 单独签名的 App Sandbox 辅助程序检查，R182–R185 将隔离检测、挂起核对及清理用于 Windows 单程序离线 ACP v2 文字任务，R186–R189 在签名 macOS App Sandbox 辅助程序内解释受限标准流模块，R221–R225 两端只允许本人逐次选择的公开文字进入首个提示。R391–R395 Windows 旧安全副本限固定对象及同一登录身份 | Windows 其他外部进程及工作区 ACL、macOS 通用工作区与原生程序隔离、Linux 其他 Provider 与协议的目的端控制，均是开发缺口，不是仅缺凭据；缺项关闭 |
| 08 · Git/工作树效果 | 命名隔离树、Git ref/树 OID、checkpoint/保全、未知结果、不覆盖，R28 本地文件/归档；R34 当前 Unix 受管工作树分支/HEAD 引用及 base OID 核验（非对象完整性），R371–R375 本人明确批准后的本地分支清单 | setup 审核实际执行，完整三端孤儿核对、真实取消/资源回收，保留而非盲删；Windows/reftable、分支其他动作尚未接通 |
| 09a · Claude Code | stream_json 协议/turn 权限适配、旧聊天保留、Linux 主窗口受限 Messages 请求、R166 起分段响应及受权签发人全包费用控制 | 已登录受管真实两回合、决策/退出/恢复、硬限额真账单；跨平台隔离链 |
| 09b · Codex | JSON-RPC typed id、thread/turn、批准一次，普通模式保留 reserve，R166 起受签纯文本 Responses 按段核对，需独立签发全包限额才可严格准入 | 真实 app-server 版本双回合、断流/恢复、请求与账单一致性 |
| 10 · ACP | v1 协商/session/permission；R60 v2 独立协商、回放同步、消息插入和实时状态，R115–R116 后台列表、跟进状态和根会话关闭，R117–R118 版本和双摘要准入，R122–R124 当前能力与后台对象单独取消，R182–R185 Windows x64 仅限指定的离线文字程序，R186–R189 macOS 为独立签名进程下的专用离线 WASI 文字程序，R221–R225 逐文件复核与首次提示放行，R240–R244 Linux 只读根回合逐次中断、重新打开核对与确认退出，R259–R263 Linux 已确认只读首回合可在同一派发内重连一次，R316–R320 显式启用后可在原驻留派发的后续答复回合使用该次机会 | 至少一个真实 v1 登录/驻留/load，ACP v2 指定版本运行与真实交互、重启后恢复和后台活动恢复仍缺 |
| 11 · 迁移 | 旧线程幂等/损坏隔离，v12 设备授权代次，v13 automation；R28 SQLite 安全备份，R30 换代冻结 Run / 撤销待决，R62 受管历史清理，R65 还原时精确重核本地删除决定，R147–R149 归档撤销副本保留与中断核对，R174–R177 归档 Git 产物逐项复核及备份隔离。R391–R395 完整归档限时复核，按原写入租约和 Vault 世代发布。R396–R400 单独批准继续已完整解压的归档 | 任务详情已显示冻结状态并关闭旧授权操作；R56 已能从本人冻结历史另建待批 Run，旧授权不恢复；三端旧包升级/回滚/真实备份 |
| 12 · 收件箱/UI | 五入口既有 Fleet、审批/Run tools、Usage 扫描取消、三模型与移动接续，R30 catalog 实际边界、旧代次恢复及冻结 Run 只读历史，R64 增加 CLI 路径与快捷命令 | 三端 native/browser、双语主题/字号、分离窗口和 IME；完整旧聊天/多屏和崩溃回归 |
| 13 · Diff | 基线的多行锚点、重命名、快照/二次修订、检查点，R150–R153 按仓库定位相同树对象与配额复核 | 多仓同 SHA、重命名重复行、实际批注二轮改码和 UI 证据 |
| 14a · 用量 | R24 真实 scan job/cancel、分来源去重、代理、R27 严格 ledger/未知/迟到，R52 签名参考价，R55 受证账单导入，R61 派发账户绑定，R69 发布配置校验，R74 计费身份续代，R83–R85 多币种、订阅抵扣与未决账单，R87 核对挂载凭据，R96–R97 多账户选择及 R113–R114 到期轮换，R154–R157 将日志读取移出写锁，按批保存和本人显式续扫，R158–R161 按 IANA 时区计算日界及计量汇总，R207–R211 本人复核同账户多笔签名更正，R212–R216 按项目或工作区读取公开 API 的费用汇总，R226–R230 按独立签名和本机账户核对订阅权益，R245–R249 按账户核对本机签名增量页与进度。R361–R365 经本人选中的可信账户回查原派发、预算回合和实际账单。R381–R385 对复用会话的请求和回合取共同归属并核对冲突统计 | 真实账户订阅与正式签发来源、跨进程中断、长日志实际吞吐和竞争写入 |
| 14b · 用量 UI | 双 provider 投影、九位精度、取消、未知与周期结束清晰，签名发票及复合周期继承入口，R79 主窗口实时预警及本期查询，R81 查看结账记录与核对续期回执，R84 账单历史及 R102 超额显示，R154–R157 重新打开设置核对导入进度、继续与取消，R158–R161 核对时间窗、按来源制图并拒绝空来源回退，R226–R230 确认余额修订和逐期抵扣差异 | 真实发票/账户/fork/轮转对照，不以模拟费用签收 |
| 15 · CLI 随包 | R23 跨主体发现约束，R63 正式配置按目标打包、版本同步与配对，R64 主窗口路径和自愿快捷命令，R109 macOS 配套程序与更新包一致性检查 | 安装/同版本配对/升级/回滚/卸载保护 PATH、三端签名包实际验证 |
| 16 · DB | R25 SQLite 独立只读连接/身份/authorizer/时限/限制；八种 SQL 桌面已连目录、Redis 版本；R33 Unix 当前工作树静态 SQLite 普通表的独立有界 schema 投影，精确本人一次审批/撤权与 CLI。R139–R140 拒绝多余 PostgreSQL 业务对象或列权限，持久化权限与路由失败分类。R136–R138 Redis 指定键的存在性和单一布尔值。R129–R135 Linux 独立 PostgreSQL 与 MySQL 受限角色、核对目标和固定列、回滚、取消与一次领取 | 11 类逐实例/版本/只读身份与取消重连；更多远程独立 Worker session、完整对象级权限、DDL/stats/分页导出缺失；未获资格禁自由 SQL |
| 17a · session/terminal/SSH/SFTP | 工作树受控执行器、主窗口固定会话读、SFTP 限读、R129–R138 PostgreSQL、MySQL 及受限 Redis 独立会话与本派发状态；R34 Unix 明确相对普通文件的 `fs.stat` 真实有界元数据，R269–R273 新增当前派发独立 `fs.list` 分页、撤权和目录版本复核；R178–R181 Linux 独立固定会话 SSH 版本及 SFTP 文件核对、连接中止和主机密钥变化后复核。P3 远端原路径不扩展 | P1 其他固定 SSH 命令、PTY、远端停止确认、SFTP/FTP 写入、传输/审批/逐目标撤权实际入口未完 |
| 17b · workspace/Git/LSP | workspace.read/write、Git status/log/checkpoint/Diff、固定 LSP symbols/diagnostics 与有限数据库读，R141–R144 单文件离线编译与测试，R274–R279 单独审批的 Linux C++ 定义、引用和重命名预览 | 项目级构建/测试/SDK、更多语言、跨文件 LSP 与 refactor、Git 其他操作以及可取消 bounded executor 统一接线未完 |
| 17c · 搜索/通知/剪贴板 | 授权树 `search.local`、R30 `search.history` 授权 Run 的临时 FTS5、R202–R206 整条来源排除、稳定文件检查及 v28 主窗口授权运行目标、任务、事件类型与会话元数据持久索引、真实通知、本人确认 clipboard 写 | 工作树与跨运行持久索引、授权撤回、完整隐私投影及源刷新；剪贴板读取永久禁止 |
| 18 · 移交 | 既有脱敏 handoff.prepare/confirm/ack、收件人/代次、一次 Redis 版本票据 | 完整真实生产诊断 → 本人批准 → 独立代码任务 → 实际构建测试 → 远端交付；源正文不允许跨上下文 |
| 19a · 手机 | 配对、设备级 capability/epoch、精确 generation/审批 target、一用证明、R35 确认配对撤销的持久草稿围栏、设备级主动通知/回复 epoch、跨标签不可覆盖代次标记、旧快照停用及 UI 清除 | 真机能力选择/撤权并发、各端窗口与观察者，真实浏览器兼容 |
| 19b · 手机 | 设备加密草稿、R35 冷离线只恢复本机文字/手动重绑、旧匿名草稿隔离，create/clone 暂存授权发布、固定 HTTPS origin、已有关联 commit | SSH/各端 Git executable、安全 clone 即时网络取消、未知副作用对账、双向真机任务接续 |
| 20a · 适配器 | 42 项目录、3 协议路径、1 本地检查、Linux 37 个 PTY 名称均可单独指定程序、逐行核对及退出后手动报告，R170 起可独立配置最多八行，R259–R263 可重连已插入且仍运行的 ACP v2 只读首回合，R264–R268 可重新读取同一存活 PTY 的主屏或备用屏及独立文字尾部 | 各版本实机兼容、进程重启后的交互式终端恢复、其他平台隔离、ACP v2 后续回合的后台恢复与原生子任务完整投影待补 |
| 20b · 竞速 | 既有 2/3 模型独立 worktree、checkpoint 和保全路径 | 真三 Provider/环境、安全恢复、未选树生命周期完整托管证据 |
| 20c · portable handoff | 既有两步 handoff/receiver 证明，R26 mobile 移交与权限复查 | 跨上下文投影、真实后续执行与回执全链、外部受信验证 |
| 20d · PR/CI | 分步 review/commit/push/create、旧 head 验证，R27 三组真实评论轮询读路径 | 真实有权 GitHub PR review/comment/checks/logs 用户入口及未知写入核对未完；无外部写权限、不自动合并 |
| 21a · 预算 | 多 scope 原子预留、检查溢出、未知费用不归零、精确 80%、周期到期 fail-closed、父子求交；R36 持久化原始 Run 修订链预算与派发时原子匹配；严格价表版本/来源/时间验证与未知估算 hold；v14 稳定 scope 主桌面人工闭合周期、历史保留与迟到正差额，R53 复合策略继承、R55 账单修订及 R61 预留前核验，R79 结算、更正及下调限额越线同事务预警，R92–R93 在途冻结结转，R101–R102 单价和次数上限、超额入账并暂停签发密钥，R162–R165 限流等待与操作级复核，R194–R197 跨期追加与下调单独核验、旧账翻页，R207–R211 跨派发更正与整批阈值检查，R226–R230 签名权益与真实预留隔离，R231–R234 连续两期凭证核验与精确时间继承，R245–R249 每页更正与本机进度同事务，R250–R253 逐轮匹配运行和独立定时预算的签名账期。R301–R305 复核同源多账户的日期及每笔唯一终账记录。R311–R315 可按独立定时或 Webhook 登记、触发记录和原派发凭据核对，R331–R335 分段复核同源 1,024 笔以内的整期预留。R381–R385 新证据排除旧归属时重新冻结，拒绝跨登录转移 | 多账户真实发票、正式价格来源、真实账期、跨周期在途及严格硬 cap；不能将 reserve 宣称硬限额 |
| 21b · 自动化 | Cron/DST/重叠/漏跑、签名 envelope/时间窗/限流、阻塞/恢复，PR 三游标/head/退避 | 真实服务 Webhook 兼容签发、长跑/10/8 阈值托管，完整运行时/UI/CLI 设置与异常对账 |
| 21c · 内部委派 | 真实 `delegate.task` 父子范围、同 Run/账号、原子创建预留/接管、级联取消；R30 全祖先 scope/expiry/revoke 复核，R59 受管协调者本地 stdio 封装，R125–R128 独立用途凭据、Codex 与 ACP v2 配置、只读协调计划与预算复核 | 真 Provider 父子并发/取消、预算和工具投影多层原生证据 |
| 22a · 能力补全 | R28 bounded 文档文件编辑/私有 undo 快照、R67–R78 Unix 文件提案、本人审批、原路径撤销和状态核对、Core Viewer 真实授权文本读取、真实 ZIP 目录/摘要与原子提取（R30 根句柄+私有暂存）、安全 backup、有限插件目录，模型传输底层（全零 digest 在 URL/文件/网络访问前拒绝）；R37 Unix worktree DOCX 直接正文段落真实文本读取、显式 scope 与 Core/CLI/UI，R198–R201、R235–R239 Linux 独立 S3、MinIO 及 Azure Blob 单对象大小与比对、受限前缀列举，R254–R258 Linux 独立 Core Notes 公开标题搜索与单条正文 | Core Notes 写入、其他格式/完整非文本 Viewer/其他中断状态与 Windows 撤销、完整对象列举、上传、删除、签名 GET、DAP/隧道、R366–R370 单个 Linux 只读 Worker 可一次领取本机 CPU 生成的公开问题答复。其他平台和通用对话未完。R356–R360 已补单独的模型数据 UI/IPC、持久代理和重启续传 |
| 22b · 个人通信 | R29 grant 独立个人上下文（无代码工作树、未知出口或其他动作）、草稿/本人、跨 dispatch 未知发送阻断。R280–R285 主窗口单独确认，签名 Mail 模块返回本地最近 32 封中匹配的标题或至多 8 位联系人。R286–R290 独立本人批准读取一条无附件的缓存正文。R291–R295 仅向本人显示已归属本机日历中的近期日程。R306–R310 仅在已归属的 Mail 草稿库中本人批准新建，回读核验并可核对中断记录 | 日历创建、远程同步、更广搜索、附件、远端草稿、发送与投递核对尚需开发；未经本人批准不发送 |
| 22c · 浏览器 | R29 profile/真实 Core 数据根/空目录/HTTPS 精确域与跳转等政策 | R376–R380 支持 Linux 只读 `browser.snapshot`，精确网址、独立代理、空临时目录、无脚本 HTML5 标题提纲。R386–R390 核对受限上一章或下一章链接后，可独立领取目标提纲。动态交互、截图与真实凭据隔离验收未完成 |
| 22d · 媒体/MFA | R29 本人及选择/本地优先/无明文门控；撤销无真实认证的模拟回执；R38 现有桌面 HOTP 同事务原子计数及失败拒绝，R326–R330 单张本机 PNG 的主窗口复核、签名模块离线 OCR 和结果清除 | 窗口选择、选区采集、ASR host、实际 target/round MFA broker、Agent HOTP 一次消费及跨代次恢复防重放与审计未实现，拒绝而非模拟成功 |
| 23 · 插件 | 实际 Core registry、最低稳定 SemVer/权限、精准撤权、受限真实 `plugin.list`。R280–R285 仅为独立个人入口绑定已安装 Mail 的所有权、标题及联系人查询，主窗口签发、宿主实例变更时拒绝。R286–R290 增加文件夹核对和选中邮件的单次正文。R291–R295 仅允许日历协议中的读状态和有界列举。R306–R310 本机新建草稿须独立写许可，禁止导入与远程操作。保留共享 schema | 其他 scoped RPC、签名/启停升级/离线包的 Fleet 权限、旧目录兼容与操作 drain 托管证据 |
| 25 · 测试性能 | 局部真实文件/SQLite/回环单元，静态检查、原用例保留、1/3/5 slot store、R58 受控 Worker 取证脚本；R31 增加 2 个 Cron 控件且 catalog 已同步；验证记录见分轮 | 三端 browser/native、完整 crash-regression/ui-contract、真实 Worker 性能与托管 receipts 未取证；最新 Rust 回归及失败修复见分轮 |
| 26 · 发行 | 72 wire/v29、旧数据/模块边界保留，拒绝无签名、无执行证明 | 未签发、未推送、未发布；三端包与 CLI 兼容、签名发行/G1–G11 未完成 |

## 2 · AC-01–15、17–19（全部保持开放）

| AC | 实际保护 / 开发增量 | 尚需真实验收 |
|---|---|---|
| 01 | writer、实例发现、v21；还原冻结旧代次 | 无 WebView、桌面/headless 互斥、关闭/升级、三端原生无残留 |
| 02 | 公平调度、单槽/1/3/5 容量、父子取消、预算、受限委派计划 | 真三 Task 允许/拒绝/二轮改码，一槽 A/B/A、熔断 |
| 03 | CC/Codex/ACP v1 状态机、严格 id/epoch、v2 禁降级、实时后台对象逐项取消及只读前台回合的本人中断，R259–R263 及 R316–R320 受限重连时不重发原提示或历史答复 | 指定真实版本，两回合，原请求、断线和无重复/权限副作用 |
| 04 | Unix UID/文件身份、Windows 首管道/双向实际 SID/LUID/session/DACL、CLI discovery、配对和最小回执、72 commands、活动租约与独立委派受众续租 | Win 跨主体/私有 discovery 原生证明、完整 Profile ACL、三端 CLI 负例、lease/argv/环境泄漏检查 |
| 05 | 故障和 unknown、孤儿保全、R28/R30 no-overwrite/restore，R259–R263 ACP 断线后维持原预留及新旧进程事件隔离，R371–R375 分支快照变化或撤权后旧页失效。R391–R395 恢复意图和失配暂存目录拒绝覆盖 | R346–R350 已有原回执与缺失分流，仍需真四断点 kill/restart、资源和效果计数、对账/退出证明 |
| 06 | grant/Vault/SQLite/目标绑定、严格不可用；全祖先链及当前授权回执重放检查、读取不存正文；R269–R273 目录页交付重验和计划批准凭证；MFA 无模拟成功，Windows ACP 文字任务按独立批准和实际容器复核 | AppContainer/macOS/Linux 网络隔离、逐域越权/出口/原生目标、副作用与缓存泄漏检查 |
| 07 | 预览/owner/版本、R78 同派发票据切换、手机精确目标/代次/单次证明、私有主动权限通知与旧回复 epoch 围栏 | 双窗口竞争/关闭并回、真机、IME、本人认证、超时无写 |
| 08 | 五入口与 Run Tools、扫描取消、catalog 准入声明及旧代次清理 | 三端两语言/主题/字号/尺寸、快捷键/IME/分离窗口、真实断线 |
| 09 | Diff 锚/工作树保全、ZIP/文档 no-overwrite 额外保护；R89–R91 文档核对与部分中断恢复，R34 Unix 受管工作树精确分支/HEAD ref 与 base 比较、单普通文件元数据，R371–R375 绑定原公共目录的分支列表 | 两仓并发、setup、锚点重命名与真实修订、原 index/未选树保全；完整 Git 真机及 Windows |
| 10 | 有界双源 ledger、歧义拒绝、可取消扫描、未知 ≠ 0；R36 checked 成本、过期或未验证估算不作结算，R83–R85 受签多币种核对，R336–R340 桌面币种和回执核验、R101 超额账单核对，R154–R161 增量续扫、IANA 夏令时和报告零值 | CC/Codex 实际日志/账单/真实账户/价格、轮转/fork、长扫描重启 |
| 11 | SQLite 资格/只读身份和 8 SQL 固定目录，Redis 版号释放；R33 明确单表审批/独立静态 schema 投影。R129–R135 PostgreSQL 与 MySQL 逐次确认、固定列目录与回收，R136–R138 Redis 受限键读取 | 全 11 引擎实例只读资格、取消/重连/禁写、逐对象独立 Worker |
| 12 | handoff 预览/脱敏/收件人、代码/个人域互斥 | 实际生产诊断→独立代码任务→测试/交付，收件人变更/撤销拒绝及出站清单 |
| 13 | v12、精确设备/target、加密草稿、设备独立 capability revision/回复 epoch、clone 原子发布 | 授权/观察者真机、建项目/clone/commit/双向接续、撤权重连 |
| 14 | 多 scope unknown/80%/周期停止、Cron/DST、Webhook 防重放、PR head/三游标、祖先授权撤销挡住排队与恢复；R36 原始 Run 修订链真实预算约束，R79 批量结算与更正后检查 80%，R82 写入前校验结账摘要，R250–R253 以签名逐轮发票核对运行、定时归属与连续账期。R301–R305 增加同源多账户的共同日期、脱敏审计和写入前复查。R311–R315 独立触发预算的批准与原运行隔离。R351–R355 跨来源逐户同意，R361–R365 保留原派发登录见证与未归属费用提示。R381–R385 分开核对已关联、未关联和冲突的 token 与记录数 | 真实并发/成本、Webhook 真实入口/长跑，10/8/退避/恢复与 hard-cap |
| 15 | 真实 registry 与稳定版本/权限、精准撤权，实际 inventory projection。R280–R285 Mail 固定只读 RPC、签名宿主检查与撤权 | 签名旧新目录/离线包/模块安装启停升级、其他 scoped host 操作与真实 drain |
| 17 | v21 迁移、在线备份 scrub/check/no-overwrite，generation 冻结，R396–R400 启动时重新校验原暂存 | 旧数据升级两次、实际还原与重新授权、降版/卸载及三端签名 CLI |
| 18 | 42 项逐项边界、代次/连接结果失效、2/3 竞速、portable handoff、分步 PR、R264–R268 存活 PTY 重新核对当前画面 | 38 个裸 ID 禁派，受管 PTY 逐版本核验、实际原生子任务、三模型与恢复、Remote PR 独立审批/未知效果 |
| 19 | 真实有限域/策略探针诚实区分，R356–R360 固定模型下载、校验、代理、撤销、重启续传和本地管理，R37 有界 DOCX 直接正文读取，R178–R181 独立 SSH 和 SFTP 只返回受限核对结果，不可用不注册，R254–R258 两种受限 Core Notes 读取。R280–R285 个人邮件独立上下文只投影标题或联系人，取消/过期/模块变更撤回。R286–R290 一封缓存邮件读取前后核对原消息，其他选择失效。R291–R295 日历核对同步状态、账户配置和原定时间范围。R296–R300 WSL 限本人读取注册名称。R306–R310 草稿新建后按原账户、隐式随机编号及本人确认的文本回读，未知结果只允许独立核对 | R366–R370 Linux 单次本地模型执行需匹配的 CLI、真实 GGUF 和隔离取证，剩余域真实 connector、live tab scope、代理、下载真实网络与断点恢复证据、模块禁用时取消与清理 |

## 3 · §5.2 全部 19 域：实际动作、主体和剩余边界

| 域 | 已接入的实际子集/等级 | 未接通、禁止或还需独立认证 |
|---|---|---|
| 1 会话管理 | **受限** `live_reads` 主窗口已连对象；Redis 版本一次票据和目标级 revoke/status，Linux 已有独立 PostgreSQL、MySQL、Redis、SSH 与 SFTP 操作的 session.list/get 与领取 | 通用 session.list/get/create/duplicate/quick_connect 及独立 worker session；production 修改/删除禁止，秘密永不返回 |
| 2 终端/SSH | **受限** Linux 断网执行器与独立 SSH 的固定 Git HEAD 比对，核对主机指纹及通道退出码。P3 远端保留 | P1 其他固定命令、PTY/尾部/capture/端口转发独立身份未接通；工作区仅 Linux 受限单文件入口；无可靠隔离不启动 |
| 3 文件/SFTP/FTP | **接入** 工作树限制读/原子写、R34 Unix 当前 worktree 明确授权 `fs.stat` 非枚举无内容元数据，R269–R273 单独授权 `fs.list` 只读目录直接子项名称与类型；**受限** 已连接主窗口 SFTP 顶层/小 UTF-8 read；R178–R181 独立 SFTP 核对根下单个文件长度和摘要 | 根句柄逐组件与同 UID 恶意竞争残余；超限目录及跨平台 list/stat、移动/删除、SFTP 上传/下载/写、FTP scope/取消未全接入 |
| 4 代码工作区 | **接入** workspace.read、worktree.write、授权树搜索、隔离 Git 工作树，R141–R144 在 Linux 审批 `workspace.build` 或 `workspace.test`，仅固定命令、一个文件与退出码。R221–R225 可另为 Windows 和 macOS 离线文字任务选择单个公开源文件。R274–R279 复用单文件隔离支持精确标识符查询 | 项目与依赖、SDK、跨平台沙箱、受控产物和真实结果检查未完 |
| 5 LSP/DAP | **受限** 主窗口 symbols/diagnostics、DAP 线程数量。R274–R279 Linux 独立 clangd 18 单个 C++ 文件的 definition/references/rename dry-run | 跨文件、其他语言、refactor、受控 DAP 启停/断点/step/variables/evaluate 未接通；真实 LSP 位置与退出待取证 |
| 6 Git/PR/CI | **接入** status/log、Diff/Review、checkout/checkpoint/race、分步交付；R34 Unix 受管链接树精确当前分支/HEAD 引用读取，不启动 Git、不声称对象验证；PR watcher 三类评论 API 读取需可信连接，R150–R153 检查点配额及确认后条件替换，R174–R177 归档产物引用按原对象条件删除，R371–R375 Unix 链接树按页列出受限本机分支名 | blame/branch write/stash/rebase 等通用域、Windows 与其他 ref layout 未完整；实际 PR review/comment/checks/logs、push/create 及未知写核对待真实凭据和适配；禁止自主 `pr.merge` |
| 7 数据库 | **接入受限** SQLite 静态只读具名文件；R33 Unix Worker 精确本人一次审批的静态普通表结构独立投影；**受限** 8 SQL 已连会话固定 table/column。R129–R135 PostgreSQL 和 MySQL 独立只读会话及主窗口审批 | 其余远程独立 Worker、Catalog/index/stats/DDL/分页/取消与重连的各 engine 资格；资格缺失自由 SQL 关闭 |
| 8 Redis/HBase | **受限** Redis 公共版号、一次独立票据与撤销。R136–R138 Linux 增加具名账号的指定键存在性与单键布尔值 | Redis 其他类型、通用分页、set/del、HBase catalog/get/scan 未接；禁止任意命令/shell；无生产写 |
| 9 搜索与本地数据 | **接入受限** `search.local` 实际授权树查找、链接和文件变化检测、敏感文档与 Git 标题排除、条数和字节限量。`search.history` 仍限独立授权。R202–R206 增加本人主窗口分来源 FTS5、暂停续建、版本失效与删除，仅返回引用 | 更多本地来源、跨运行和历史权限、完整秘密筛查、持久工作树索引、真实升级与中断取证 |
| 10 S3/Azure | **受限** 实际桌面连接 list bucket/list object/head/16KiB UTF-8 get，R198–R201 Linux 独立会话、本人复核服务与桶/前缀/单对象、只读大小或流式摘要匹配、代理与撤销。R235–R239 另有前缀固定、最多四页和三十二项的相对名称与字节数 | Worker 通用列举及内容投影、put/delete/本人短期 GET 签名链接、STS 及其他提供方配置尚未接入，真实服务待证 |
| 11 笔记/文档/归档 | **接入受限** 授权工作树文本 notes.write/document.edit、私有 undo、Unix 主窗口逐文件提案审批、原路径单次撤销与只读恢复核对、Unix 归档后逐项清理（Windows 旧文件无 ACL 证明拒绝）；`viewer.read` 实际 Core ScopedRoot、文本 codec、完整 SHA-256；`archive.list` 实字节摘要/条目，批准后原子不覆盖提取（R30 Core 根句柄和私有暂存，Windows ACL 未证则拒绝）；R37 Unix 当前工作树 DOCX 直接正文段落文本，明确授权、实际 ZIP/XML、无外部资源，R254–R258 Linux 独立 Core Notes 数据库、仅公开标签、最多八条标题或单条正文、临时核对与本人撤回 | Core Notes 写入、广泛检索、完整非文本 Viewer 文档与独立撤销历史 UI、跨盘与崩溃恢复、各种格式、全面路径竞争隔离未完 |
| 12 邮件/日历/联系人 | **接入受限** Confidential/local:personal、独立上下文、draft/person/跨 dispatch 未知发送阻断。R280–R285 仅主窗口限时 `mail.search`（单文件夹标题）和 `contacts.search`（姓名与地址），验证启用模块、账户、Vault 和宿主实例。R286–R290 可选复核 IMAP 文件夹代次与头信息，再批准一次 `mail.read`。R291–R295 `calendar.list` 限已归属的 CalDAV 缓存、近期有确定时刻的标题与开始时间。R306–R310 `mail.draft` 单次新建本地草稿及原记录核对 | 全文检索、附件、日历创建与同步、远程草稿及发送未接通。未授予 Worker 访问权，未向模型或外部发送 |
| 13 浏览器 | **接入受限** R376–R380 Linux 原任务单独批准公开 HTTPS 章节，主进程限制网络，独立只读文本浏览器提取有限标题，禁止个人 Cookie，R386–R390 限定公开章节间实际链接的 `browser.click` | 通用 open/navigate、动态点击、输入、截图、其他平台和托管隔离实测仍缺。旧 `browser.navigate` 仍只做策略检查 |
| 14 截图/OCR/语音 | **接入受限** R326–R330 主窗口在原生文件选择后本人批准单个 PNG，清除隐藏像素，签名截图模块本地识别中英文，先核验原授权再显示有限文字 | 可信窗口或选区采集、语音和 ASR、完整脱敏与三端实证未完成。未授予 Worker 读取权 |
| 15 隧道/代理/本地服务 | **受限接入** 回环 HTTP 固定纯文本预览 start/status/stop + TTL，非任意服务；实际 cron | 独立 tunnel.list/start/stop、SSH 受限隧道及安全取消未接通；公开绑定、高危服务、SocksCap 永久禁止 |
| 16 Vault/MFA | **接入边界** Vault epoch/锁定撤权；**探针** MFA 本人、目标、认证轮次与禁空值；R38 实际桌面 HOTP 原子推进/持久防重复（非 Agent） | 真实认证 broker、Agent 一次授权与 HOTP 目标/轮次仍未绑定，无成功模拟回执，无 secret/OTP/明文填入 Agent |
| 17 通知/剪贴板/备份/LLM | **接入** notification 实际事件、确认 clipboard.write_text、backup.status/trigger 安全一致性脱敏发布（区分缺失与未知状态，存在不代表完整性验证）；R356–R360 由 Core 固定 3 个独立的 Qwen GGUF 版本、摘要与长度，主窗口确认下载、三种代理、进度、暂停、续传、重新校验、移除及锁定失效。R366–R370 Linux 的 `llm.chat` 以隔离子进程处理经人确认的一个问题，按原租约交付一次 | 其他平台隔离执行、实际模型推理、三端实际下载、通知/剪贴板各端实测；B-MODEL-DIGEST 3 个模型与 3 个平台 sidecar 缺真实可信摘要；clipboard.read 与 backup.restore/delete 禁止 |
| 18 插件 | **接入受限** `plugin.list` 实际已安装 registry 投影（worker 仅授权 slug）。R280–R285 按具体权限和固定命令限定已签名 Mail 只读调用、取消与撤权。R291–R295 支持 Mail 日历的一次性本机传输，拒绝任何导入请求。R306–R310 对已归属的 Mail 草稿仅发指定编号查询及单次本机保存。保留 schema | 通用 `plugin.invoke` 无 scoped RPC，安装/启停/升级的 Fleet 审批及签名取证缺失，不能将 host 存在视为可执行 |
| 19 WSL/串口/nettools | **接入受限** R296–R300 `wsl.list` 只向 Windows x64 主窗口本人披露当前用户的已注册名称。双次观察、注册 API 核验、限时及单次确认 | 不提供 Worker 或启动入口。真实 Windows 账户、IPC 和无启动证据见 B-WSL。串口/nettools 仍无后端，按设计保持禁用 |

### 3.1 · 11 类数据库逐引擎边界

| engine policy | 当前 fleet 实际可用 | 自由查询 / 必需证据 |
|---|---|---|
| sqlite | 静态普通文件、独立只读连接，固定目录；桌面资格查询；R33 Unix 当前 worktree 内通过独立内存只读 SQLite 投影特定普通表列及类型亲和性，一次精确本人授权；禁止 WAL/journal/链接、替换作废 | 已有 R25 实文件单测；R33 核心单元已在后续过滤回归中运行，原生跨进程验收仍待托管。Worker 非任意查询，Windows、WAL 和全量跨平台快照/隔离未完成 |
| postgres | 已连主窗口固定目录。R129–R132 另有 Linux 独立受限角色、TLS、逐次审批、只读列元数据、单次领取及取消状态。R139–R140 增加实际列数、其他对象与授权转授核对 | PG16 一次性实例托管脚本待运行，其他版本、实际部署角色、写拒绝/取消/重连与代理待独立取证 |
| panweidb | 同上（依实际驱动/连接） | 同上；具名实例与版本/账号欠缺 |
| mysql（含 MariaDB） | 已连主窗口固定目录。R133–R135 Linux MySQL 8.0/8.4 新增独立只读列授权、精确实例与账号核对、协议级取消 | 真实角色/版本、代理、取消及重连待托管。MariaDB 独立读取仍待实现 |
| oracle | 已连主窗口固定目录 | disposable 实例、最小权限/只读证明、取消/重连 |
| sqlserver | 已连主窗口固定目录 | disposable 实例、最小权限/只读证明、取消/重连 |
| starrocks | 已连主窗口固定目录 | disposable 实例、查询限制与取消/重连证据 |
| clickhouse | 已连主窗口固定目录 | readonly profile / 限对象 / cancel reconnect 证据 |
| presto_trino | 已连主窗口固定目录 | 逐 catalog 角色/版本与取消/重连；不假定两方兼容证据 |
| redis | 固定公开版号与一次 Worker 释放，R136–R138 独立 TLS、具名 ACL、受限清单及布尔读取 | 服务端完整最小 ACL、Redis 7/8 实例拒绝、断线和撤权待验证。未实现其他类型、集群、通用分页和写入 |
| hbase | 无独立 Fleet 实际查询 | 独立目标 ACL、catalog/get/scan 分页与取消；禁止 shell |

历史 PostgreSQL、MariaDB、Redis 实例记录仅参考。不得将方言政策表、静态目录或旧 SHA 资格视为本轮实例验收。

## 4 · 42 项 Agent 预设（真实准入层次）

`agent_catalog()` 返回适配器 `support` 和单独 `executionBoundary`；UI 不再单靠 `Supported` 宣称此主机可运行。
三条外部协议为 `managed_prerequisites`（要求可靠隔离/受信凭据与网络，缺条件不启动）；一条 Built-in 为 `local_inspection`（不生成外部 actor）；剩余 38 个裸 ID 为 `not_dispatchable`。R119–R121 不更改目录的支持声明。仅在 Linux 主窗口指定并核对独立程序摘要与版本后，可使用表中的显式入口开展一次断网、只读的人工复核。均未签收真实版本。

| # | ID | 传输 | 实际支持 |
|---:|---|---|---|
| 1 | claude-code | stream_json | 协议接入；真实登录两回合/严格 cap 与隔离网络待证 |
| 2 | codex | json_rpc | 协议与 Linux 受签纯文本入口接入；真实登录/断线恢复、reserve 与签名上限账单待证 |
| 3 | acp-gemini | acp_v1 | 协议接入；真实版本、session/permission 和受管环境待证 |
| 4 | acp-v2-preview | acp_v2 | Unverified，不可派发；不得回落 v1 |
| 5 | builtin-llm | builtin | 受控本地检查/计划，不是任意模型或外部 actor |
| 6 | aider | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:aider` 待实测 |
| 7 | amp | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:amp` 待实测 |
| 8 | augment | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:augment` 待实测 |
| 9 | cline | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:cline` 待实测 |
| 10 | continue | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:continue` 待实测 |
| 11 | copilot-cli | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:copilot-cli` 待实测 |
| 12 | cody | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:cody` 待实测 |
| 13 | cursor-agent | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:cursor-agent` 待实测 |
| 14 | devin-cli | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:devin-cli` 待实测 |
| 15 | droid | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:droid` 待实测 |
| 16 | goose | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:goose` 待实测 |
| 17 | junie | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:junie` 待实测 |
| 18 | kilo-code | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:kilo-code` 待实测 |
| 19 | kiro | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:kiro` 待实测 |
| 20 | mentat | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:mentat` 待实测 |
| 21 | opencode | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:opencode` 待实测 |
| 22 | openhands | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:openhands` 待实测 |
| 23 | plandex | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:plandex` 待实测 |
| 24 | q-cli | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:q-cli` 待实测 |
| 25 | qwen-code | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:qwen-code` 待实测 |
| 26 | roo-code | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:roo-code` 待实测 |
| 27 | sweep | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:sweep` 待实测 |
| 28 | swe-agent | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:swe-agent` 待实测 |
| 29 | tabby-agent | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:tabby-agent` 待实测 |
| 30 | trae | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:trae` 待实测 |
| 31 | windsurf-cli | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:windsurf-cli` 待实测 |
| 32 | zed-agent | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:zed-agent` 待实测 |
| 33 | mistral-vibe | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:mistral-vibe` 待实测 |
| 34 | deepseek-coder | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:deepseek-coder` 待实测 |
| 35 | kimi-cli | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:kimi-cli` 待实测 |
| 36 | glm-code | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:glm-code` 待实测 |
| 37 | minimax-agent | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:minimax-agent` 待实测 |
| 38 | doubao-code | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:doubao-code` 待实测 |
| 39 | tongyi-lingma | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:tongyi-lingma` 待实测 |
| 40 | baidu-comate | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:baidu-comate` 待实测 |
| 41 | tencent-codebuddy | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:tencent-codebuddy` 待实测 |
| 42 | custom-pty | pty | Unverified · 裸 ID 禁派，Linux 受限入口 `pty:custom-pty` 待实测 |

## 5 · 具名 BLOCKED（环境 / 外部授权），与开发缺口分开

| ID | 缺失条件 / 影响 | 解除和复测 |
|---|---|---|
| B-PROV-CC | 隔离条件满足后的合法测试账号、固定 Claude Code 版本、真实价格/账单；AC-02/03/07/10/14 | 受信 runner，专用一次性仓库与账号，记录两回合、允许/拒绝、取消、用量实际数额与硬限额；先完成网络/OS 隔离开发 |
| B-PROV-CX | 专用 Codex app-server 账号／固定版本；AC-03/10/18 | 同样隔离确认后，真实绝对路径启动、双向 RPC 两回合、断线恢复和真实账单；不得声称 reserve=硬限额 |
| B-PROV-ACP | 已登录且支持至少一个 v1 的 provider/固定实际版本；AC-03/18 | v1 驻留与 load/权限真实证据；v2 版本与隔离 PTY 已有受管子集，需实机版本证据。后台恢复和其余平台实现仍待开发 |
| B-WIN / B-MAC | 可用 Windows/macOS 受信原生 runner、真实 ACL/SID/AppContainer、文件和网络证明；AC-01/04/05/06 | 先完成隔离实现，再针对匹配 SHA 的 QA 原生包验证进程树、跨主体、失效、网络与文件边界；禁止共享宿主网络降级 |
| B-WSL | 已注册至少一个处于停止状态的测试发行版、真实 API、一次性 Windows x64 用户。当前环境为 Linux | 仅授权后以 `wsl_inventory=true` 采集同 SHA 的注册表、系统清单和运行状态对照。另验锁定/换代、注册变更与未安装系统、无启动和无磁盘内容读取、主窗口 IPC。AC-19 |
| B-DB-11 | 全部 11 engine 一次性实例、版本、独立只读账号和受控取消/重连 fixture；其中 SQLite 本地静态文件有实测 | 同 SHA 受限身份、服务端 RO、读/取消/重连、写尝试前后 checksum；真实 fixture 独立于个人数据库；AC-11 |
| B-SSH-SFTP / B-FTP | 封闭测试固定会话/独立最小权限账号与临时远端目录，无个人凭据；AC-06/11/19 | SSH 与 SFTP 只读核对需托管 OpenSSH 及正式受控服务端的身份、目标和清理/取消证据，FTP 尚需开发。P3 外部环境单独保持历史 |
| B-MODEL-DIGEST | 随包 `src-tauri/resources/models.manifest.json` 的 3 个 GGUF 模型与 3 个 llama-server sidecar 均为全零 SHA-256 占位符；无受信发行摘要/模型和实际隔离 sidecar；AC-06/19 | 由正式发行来源发布、核验版本固定的非占位摘要及可信模型/sidecar 包；R356–R360 新增独立的 3 个有公开元数据的 GGUF，不代替原清单。以授权测试环境检查完整模型实际字节、选定代理、Range、取消、重启和原生权限，再为本地执行提供单独的受信运行时与隔离证据；不得将已存在文件当作校验。 |
| B-OBJECT | 一次性 S3/Azure bucket/container 精确 prefix、受限 credentials、可核对上传/删除与短期签名；AC-06/19 | 先完成独立 Worker connector 与批准/目标绑定，再测严格 ACL 和未知效果，不向个人对象写入 |
| B-GITHUB | 授权真实测试组织/仓库、PR、粒度化 GitHub credential；禁止本轮未经授权 push/PR/workflow | 真实评论、Review/Checks/logs、30s/2min 长跑、10/8、head 变更与失败恢复；分步批准、绝不自动合并；AC-12/14/18 |
| B-MOBILE | 合法测试配对设备、三端匹配 QA app 与移动真机/网络/离线 fixture；AC-07/08/13 | 真机操作/观察者负例、撤权/重连、草稿、真实 repo clone/commit/双向接续；保留精确代次证据 |
| B-PERSONAL | 专用测试邮件/日历/联系人、独立 browser/profile 和本地 OCR/ASR 模型、授权 MFA 目标；无个人凭据或真实消息写入 | R326–R330 需同 SHA 签名 Screenshot 0.1.6、选择器和真实离线识别。R280–R295 和 R306–R310 需同 SHA 签名 Mail 包与迁移样例、主窗口 IPC、模块停用、草稿中断及无上传/发件副作用证据。其余 broker 完成后逐目标托管；明确本人选择/批准、数据与代码隔离、模拟外部效果不能验收；AC-06/12/19 |
| B-QA-HOSTED | 用户未授权推送或触发 GitHub 工作流；无当前 SHA runner receipts | 授权后按 [当前 120 项选择](delivery.md) 精确核对，三端 browser/native-release、ui-contract 与完整 crash-regression；取 selection/ci-summary/runner_receipt/source SHA/case digest；AC 全部 |
| B-SIGN-RELEASE | 签名与发布专用凭据、三端包、正式升级/回滚、G1–G11；无本轮发行授权 | 同 SHA core-only/full crash-regression，`first_release_run`、signed capabilities 受信 dispatch、平台/包身份/签名清单和审计；AC-15/17 |
| B-PERF | 真实 1/3/5 Worker、固定 Provider/隔离环境、对比 baseline、同 SHA 托管指标 | 记录 startup、event/DB、slot、取消延迟、p95/资源峰值、进程终态与负例；本机 store 计数/时间不是生产性能验收 |

**独立开发缺口**：表 1、3 已逐项写明；特别是各平台强隔离和网络中介、ACP v2/37 PTY、独立业务 Worker session/connector、真实模型 manager/下载 IPC、mail/calendar/contact/browser/media/MFA broker、真实 scoped plugin RPC、跨域 UI/CLI 与恢复授权流程。即使提供全部账号和 runner，也不能立即把这些项签收。

<a id="development-queue"></a>

### 5.1 · R39 再核查及 R40–R400 更新：可实施开发优先队列（非环境 BLOCKED）

以下按安全/正确性与依赖排序，依据实际生产入口与最新设计 §5–8、10–11，而非再抄历史完成声明。这里列出的项目均仍属**未完成开发**；其现有子集及已实现待验证的测试条件见各具体分轮、表 1–4。不应因无账号或 runner 跳过本地可编码、可单元验证的部分。

| 优先 / TASK | 生产源码实查与可实施下一步 | 已有证据 / 必需新测试及依赖 |
|---|---|---|
| 1 · 21a/14a · 价表与预算可信度 | R52 签名价表校验与不可变来源窗口、R55 最终账单及修订、R69 签发目录按源码与摘要检查已接入。R83–R84 已支持外部签发的多币种单轮对账与历史复核。R99 在缺少可证明上界时拒绝在线严格模式。R101–R102 增加受权签发人全包单价、任务次数控制、超额实际入账和密钥暂停。R110 在同一上界条件下增加 Codex 文本请求。R154–R157 分离用量日志读取与 SQLite 写入，按批更新账本、断点与恢复票据。R158–R161 统一自然日范围和各维度计量核验。R162–R165 受管网关对真实 429 走账户等待、一次性复核和原预算再次核验。R207–R211 已接入最多 16 笔同组签名更正、试算与原子提交。R212–R216 增加 OpenAI 项目与 Claude Console 工作区费用接口、原始十进制解析和逐日空缺。聚合值无权解除单轮冻结。R226–R230 本人可登记独立签名的订阅余额，核验账期、原币、签发时点以及最新本机发票并分列未决和后到修订。R245–R249 增加签发人本机文件增量投递的消费端，按页核验签名和前序摘要。R301–R305 签名账期逐轮重查终账的服务商、会话、原生回合、回执、版本与美元净额。R311–R315 逐一核验独立触发器的任务祖先、发生记录和原登录证明。R321–R325 新增单独消费当前账期私有订阅报告的入口，复核来源、文件身份、最新版本与实际回读。R336–R340 核对前后端 19 个币种，单张导入按实际请求与原币金额关联，异常历史页不显示。R341–R345 权益登记后可按独立票据复核最多 1,024 张已签账单的本机抵扣，分列冻结及晚到笔数。R381–R385 对后补的请求及回合逐项复查，冲突时保留原登录。仍需真实订阅报告、其他币种、签发服务端自动交付与全部适配器严格限额。 | 需对照签发、撤销、过期、错误模型、上报费用和真实账期回执。 |
| 2 · 21a · 周期续订/结转 | R53 可选择过期复合策略与明确继承旧边界，未决或未知费用继续保全。R79 按批次最终总额核对阈值，迟到正差额计入当前周期。R81 显示最近 20 期结账记录并核对回执。R82 在写事务内核对结账金额摘要。R85 将高于预留的签名净额计入未决下限。R92–R93 可在主窗口显式确认当期在途冻结，保留原始拆分并全额计入下一周期。R103 逐轮核对当前金额、正差额、下调和未决金额，阻止合计相同的明细更正沿用旧确认。R194–R197 新增 v27 结账下调额、全部早期账目分页和跨页五类金额一致性验证。R207–R211 批量更正先落全组证明，再按全部目标派发重算，按周期最终金额触发告警。R226–R230 独立记录签发方订阅账期，不自动改变预算边界。R231–R234 可选用同签发方、同套餐连续两期的当前结束时间，保持独立预算和结转确认。R245–R249 逐页接收签名更正。R250–R253 按每个预留的署名订阅账单复核运行与独立定时任务，沿用明确的限额及结转审批。R301–R305 最多 8 个同提供商和签发人的账户、128 个回合，在共同签名账期上分别核验并审计。R311–R315 根据独立 Cron 或 Webhook 配置核验时隙或入站记录，原运行归档后仍可核对，拒绝与运行批准混用。R321–R325 可从私有目录登记订阅报告，不自动调整预算。R331–R335 对 129 至 1,024 笔按每次 16 笔验签，核对变更后再写入，不接受部分账期。R341–R345 将权益核对与预算日期复核分开，独立停止和重验。R351–R355 可对连续两期精确对齐的多个提供商或签发方逐户确认和撤回，限于同一预算范围、真实派发链和独立触发器。R381–R385 相同会话的新证据排除原派发时复核已结算或释放的预留。仍需其他预算来源、异步账期、持续变更与更大规模、原始计量取证和真实签发方持续交付。 | 已有复合周期和保守 hold 测试，需延迟账单、在途撤销和真实周期切换记录。 |
| 3 · 03/06/07c · Windows 全私有 profile | R54 增加 Windows 私有目录、锁、SQLite 文件集和受控句柄的权限检查。宽权限旧文件拒绝直接接管。R66 同实例最小回执已接入。R70 清理同桶过期证明，R73 支持同代次跨重启本人核对。R80 增加低频桶和旧平铺证明的离线预览与清理。R86 支持私有目录内旧文件的离线权限迁移。R94–R95 支持本人只读共享数据根目录的离线迁移及桌面引导。R104–R105 增加新 Worker 租约私有发布、跨代次清理保护和最多 512 个规范旧目录的离线收紧。R145–R146 增加完整清单至 16,384 个目录的逐批确认、全部成员复核及父目录最后收紧。超出上限不修改。R217–R220 在快照和重启恢复时分别检查 SQLite 家族、实际目录及更换前后的访问控制。R391–R395 覆盖上次还原前固定安全副本和已有意图的 Windows 只读共享收紧，明确复核原始归档和写入租约。曾允许写入的数据仍需可信备份恢复及真实系统权限取证。 | 仅交叉检查不能证明系统权限。需原生 SID/LUID、ACL、替换、链接和 WAL 重开日志。 |
| 4 · 02/07c/09/10 · 强隔离与真实 Provider | `provider_guard::sandbox` 非 Linux 直接拒绝；R96 删除 Linux 公共沙箱共享主机网络开关，明确拒绝 `network=true`，已证明的断网不等于出站授权。R98–R100 已接入 Linux 主窗口单一 Claude Code 只读计划、受签清单、逐请求确认、限目标 HTTPS 及取消。R106–R107 增加 Windows 受限辅助进程单独检查、Linux 回环正负例及检查超时。R108–R109 增加 macOS 独立签名辅助程序的 App Sandbox 检查及签名包对照。R110–R112 增加限模型、关闭工具的 Codex Responses 逐次审批。R166–R169 两种受签网关按段返回已核验文本，终态在完整响应复核后释放，慢读可撤销，主窗口显示已核对字节。R182–R185 增加 Windows x64 明确指认的离线 ACP 文字程序，以独立批准、双摘要、实际 LPAC 及 Job 和回收核验约束运行。R186–R189 使用单独签名的 App Sandbox 辅助程序运行指定的 macOS WASI 文字程序，标准流以外默认拒绝。R190–R193 增加原进程与登录绑定的到期前续租。R221–R225 在两个专用离线环境支持一次性公开文本投递，不授予宿主路径。仍需其他协议、真实 CLI 兼容、撤权实测、登录换代，扩展 Windows 工作区、macOS 受支持隔离及专用受控执行器；不允许 host network、主凭据或 naked fallback。 | `provider_home`/`provider_guard` 驻留重验、`cc_d4_tests.rs`/`codex_actor_tests.rs`/`acp_actor_tests.rs` 有协议/受控 fixture，缺真实 provider 文件/网络/凭据三端负例及实际两轮恢复。开发独立于个人账号；仅 TLS/真实登录、供应商两轮/限额及系统原生取证属外部条件。 |
| 5 · 14/21a · 多账户与归属 | R55 实现凭据证明与最终账单，R61 增加派发前账户匹配、受管登录种子复核和自动化实例绑定。R74 依据既有预留阻止计费实例回退及跨账号变更。未受证的会话标签不得享受账户豁免。R87 核验实际 HOME 副本后再绑定会话。R96–R97 新增 Linux 主窗口签名账户选择、启动与恢复期间的原位置核验、备份暂停和同编号替换拒绝。R113–R114 已实现提前复核指定签名后继、到期调度时再次核对并自动切换或暂停、本人取消及恢复清除。R162–R165 按服务端、签发方和账户保留限流状态，换代不解除限制。R207–R211 批量更正逐笔核对凭据身份并拒绝跨账户混用。R212–R216 按独立项目或工作区请求费用报表，未把组织账目自动分配给 CLI 账户。R226–R230 复核独立账户的签名权益与对应会话。R301–R305 分户列出计费币种、套餐和回合数，禁止从部分账户推断整个预算周期。R311–R315 独立触发器按实际派发时身份和本机凭证证明归属。R321–R325 从可信账户选择私有投递来源，按账户分别核验修订与前序签发。R351–R355 逐户核对不同签发来源，分别确认日期、保留原币，拒绝在不同运行或部分账户间拼接证明。R361–R365 从实际登录选择核对本机派发和历史实例，用量和终账分别复核，不把多个预算范围重复计费。R381–R385 对同一来源和会话的请求、回合和登录取一致证据，冲突不自动重分配。仍需供应商侧续签接入、跨平台配置及实际计量订阅。 | 核查同会话跨账户归属、过期、撤销、实例换代、无 usage 时重算及实际账单。 |
| 6 · 10/20a/21c · ACP v2、PTY、内部 MCP | R59 增加内部 stdio 委派与真实 CLI 托管场景，R60 分离 ACP v2 协商、回放、权限、当前状态和插入响应。R88 为显式 v2 增加绝对可执行路径约束、协议分派和驻留版本检查。R115–R116 对后台清单未清空或未知的派发保留执行槽，并接入根会话关闭。R117–R118 复核宿主指定的程序与 CLI 摘要、名称与版本、审批及恢复时的版本绑定。R119–R121 Linux 指定 PTY 的单次隔离、输入与退出复核接入。R122–R124 对当前后台终端、工具调用与子会话前台提供单项取消，分别核对回放边界、当前能力和宿主权限。R125–R128 为内部 MCP 签发独立的受限租约，新增 Codex 与 ACP v2 会话配置和主窗口只读委派。支持恢复的协调者换代先核对退出。R170–R173 支持经宿主明确配置的 PTY 最多八行输入，逐次核对画面、预算、效果与退出。R190–R193 复核同一活跃执行者并原子延长 CLI 和已配置的内部委派受众。R221–R225 增加原生选择、绑定至本人审批的首次文字提示及写前复核。R240–R244 接入 Linux 前台只读回合中断与重开后的结果核对。R259–R263 支持同一主写者、固定 Linux 程序、只读首回合在干净 EOF 后重建确切活动状态。R264–R268 保留同一受管终端在切换视图期间的主屏、备用屏、光标和独立文字历史，重新读取会轮换复核凭证。R316–R320 增加同一只读派发的后续答复回合恢复，限额由整个派发共用。仍需后台活动、仅驻留适配器的可靠重连、应用或监督进程重启后终端恢复和其他平台支持。维持 P3 边界。 | 需同源 CLI、跨进程撤销和取消、ACP v1/v2 真实回合与后台实体生命周期、37 项 PTY 独立兼容及退出证据。 |
| 7 · 16–22 · 独立域执行先于连接器扩张 | R33 SQLite 独立单表审批与 R37 DOCX 是真实有界子集；`live_reads.rs` 多数调用现有桌面对象，`db_qualification` 资格不等于 Worker 身份；`controlled_exec` 仅底层、`domain_dispatch_p2` 个人域 fail-closed，`domain_dispatch::plugin.invoke` 有 registry 权限校验但无真实 scoped RPC。R129–R132 Linux 已加入独立会话管理、精确本人审核、只读 PostgreSQL 固定列、撤销、一次领取及持久状态。R133–R135 增加 MySQL 受限角色的精确服务器核对、列投影与跨引擎拒绝。R136–R138 增加独立 Redis 键存在性与单一布尔值，禁止全库扫描。R139–R140 增加 PostgreSQL 授权范围和多引擎失败分类核对。R178–R181 增加 Linux 独立 SSH 与 SFTP 固定比对、主机变更复核和取消，仍需远端停止证据与其他受控操作。R198–R201 在 Linux 复核 S3、MinIO 和 Azure 的准确对象与服务，隔离读取后只交付一次大小或匹配结果。R235–R239 补充独立前缀授权、每页校验与超出上限标识。R254–R258 增加独立本机笔记连接、公开标签、全文核对、单次领取及撤回。R269–R273 允许 Unix 工作树按目录、按页读取安全名称，在主窗口和 Worker CLI 分别核实计划、范围与结果。R202–R206 主窗口可按运行和来源分别授权、暂停、重建或删除元数据索引，授权树即时搜索加强文件和内容筛查。仍缺跨运行与工作树持久索引。R67–R78 已接入 Unix 文件提案、同文件撤销和中断状态查询，R89–R90 增加按任务核对、取消暂存和补回执。R141–R144 增加工作树单文件构建/测试，隔离输入、时限、撤销和一次领取退出码。R274–R279 Linux 独立工作树语言服务只在获批的 C++ 单文件内返回核实过的位置，禁止编辑和命令。R280–R285 从主窗口独立读取已验证 Mail 宿主中的有限本地标题和联系人，未向通用插件入口和 Worker 开放。R286–R290 本人可另批一条缓存正文，逐次校验存储身份、授权和返回字段。R291–R295 主窗口可只读检查已配置和已归属本机缓存中的部分近期日程。R296–R300 主窗口按当前 Windows 账户只读核验 WSL 注册清单。R306–R310 已归属的签名 Mail 本机草稿支持单次创建、精确回读与中断后核对。R326–R330 实现单个本人批准 PNG 的本机文字识别，签名资源、文件身份和显示许可分别校验。R356–R360 单独编入 3 个版本固定的 GGUF 目录项，提供主窗口数据下载、断点、校验与清理。R366–R370 Linux 隔离执行一个单独批准的公开问题，只允许原只读 Worker 领取一次。R371–R375 本地分支列表按原工作树和授权分页，变动后须重新确认。R376–R380 公开章节用独立网络路径与离线文本浏览器分开读取，原 Worker 单次领取提纲。R386–R390 独立链接授权核对两个固定目标，复核原 DOM 证明再访问相邻章节。仍需其他平台本地推理、其他中断状态、Windows 和项目级 build/test，不能以策略门控、主窗口共享 session、任意命令透传冒充功能。 | 已有 SQLite 单次与 DOCX 有界投影真实新回归（实际 Core 运行须取证）、R30 FTS、Git 分支 unit；需各目标的具体入口/取消/结果/重连/泄漏负例与独立真实 fixture。仅远程真实实例/凭据、模型摘要、真实签名 broker 属 B-*；connector 与生命周期仍开发。 |
| 8 · 11/12/25/26 · 恢复、保留/清理与发行准备 | R56 接续本人冻结历史生成独立待批 Run，R57 新增归档内容、审计及计量保留预览和事务清理，R58 建设 1/3/5 个真实受控 Worker 的采样与结果校验。R62 受管历史清理、R63–R64 随包 CLI 配对与快捷命令、R65 本机恢复策略复核已接入。R71 在取消与失败路径增加工作树清理保护。R91 保护未完成撤销现场。R147–R149 按内容保留期单独复核 Unix 私有副本，分开删除与缺失登记。R150–R153 增加检查点来源证明、按时间选择、依赖保护、逐次复核和 Git 条件事务。R174–R177 对具有受管移除凭证的归档产物逐项核对，支持旧引用单独登记、条件删除及中断后登记缺失。R217–R220 补入私有快照和可续办的安全副本轮换。R346–R350 增加本人归档的中断清单、原派发和本机 Git 成功回执核对、仅登记缺失与旧记录保留。R391–R395 在桌面暂存前检查此前的安全副本及原归档，旧归档同样不覆盖已有现场。R396–R400 原归档逐件复核完整暂存后，单独同意补写缺失的启动指令。仍需其他异常清单人工对账、无原始凭证的遗留现场鉴别、完整中断恢复与安装证据。 | 核查冻结授权、原派发退出、嵌套引用、审批失效、崩溃恢复和并发性能原始样本；签名与三端证据另列。 |

**仅缺外部验证与未开发应分别登记**：上表各生产子集（Windows discovery + pipe、Unix SQLite 单表、Git HEAD 引用与单文件 stat、Unix DOCX 文本、移动离线草稿/capability epoch、桌面 HOTP 原子计数、R36 有界价格表和 unknown settlement）若最终 source 合并且单元/构建通过，仍为“已实现待验证”，其真实 Windows/各平台/浏览器/设备/签名回执属于 B-WIN/B-MAC/B-MOBILE/B-QA-HOSTED/B-SIGN-RELEASE 等。尚无独立 connector/session/network/账单身份/IPC 的动作则是“未完成开发”，不能归入 B-*。R39 未签收任何完整 TASK/AC；本次复核为源码审计，不新增执行证据。

## 6 · 本地检查、托管验证、正式发行

本地增量见 [R396–R400](rounds-396-400.md)、[R391–R395](rounds-391-395.md)、[R386–R390](rounds-386-390.md)、[R381–R385](rounds-381-385.md)、[R376–R380](rounds-376-380.md)、[R371–R375](rounds-371-375.md)、[R366–R370](rounds-366-370.md)、[R361–R365](rounds-361-365.md)、[R356–R360](rounds-356-360.md)、[R351–R355](rounds-351-355.md)、[R346–R350](rounds-346-350.md)、[R341–R345](rounds-341-345.md)、[R336–R340](rounds-336-340.md)、[R331–R335](rounds-331-335.md)、[R326–R330](rounds-326-330.md)、[R321–R325](rounds-321-325.md)、[R316–R320](rounds-316-320.md)、[R311–R315](rounds-311-315.md)、[R306–R310](rounds-306-310.md)、[R301–R305](rounds-301-305.md)、[R296–R300](rounds-296-300.md)、[R291–R295](rounds-291-295.md)、[R286–R290](rounds-286-290.md)、[R280–R285](rounds-280-285.md)、[R274–R279](rounds-274-279.md)、[R269–R273](rounds-269-273.md)、[R264–R268](rounds-264-268.md)、[R259–R263](rounds-259-263.md)、[R254–R258](rounds-254-258.md)、[R250–R253](rounds-250-253.md)、[R245–R249](rounds-245-249.md)、[R240–R244](rounds-240-244.md)、[R235–R239](rounds-235-239.md)、[R231–R234](rounds-231-234.md)、[R226–R230](rounds-226-230.md)、[R221–R225](rounds-221-225.md)、[R217–R220](rounds-217-220.md)、[R212–R216](rounds-212-216.md)、[R207–R211](rounds-207-211.md)、[R202–R206](rounds-202-206.md)、[R198–R201](rounds-198-201.md)、[R194–R197](rounds-194-197.md)、[R190–R193](rounds-190-193.md)、[R186–R189](rounds-186-189.md)、[R182–R185](rounds-182-185.md)、[R178–R181](rounds-178-181.md)、[R174–R177](rounds-174-177.md)、[R170–R173](rounds-170-173.md)、[R166–R169](rounds-166-169.md)、[R162–R165](rounds-162-165.md)、[R158–R161](rounds-158-161.md)、[R154–R157](rounds-154-157.md)、[R150–R153](rounds-150-153.md)、[R147–R149](rounds-147-149.md)、[R145–R146](rounds-145-146.md)、[R141–R144](rounds-141-144.md)、[R139–R140](rounds-139-140.md)、[R136–R138](rounds-136-138.md)、[R133–R135](rounds-133-135.md)、[R129–R132](rounds-129-132.md)、[R125–R128](rounds-125-128.md)、[R122–R124](rounds-122-124.md)、[R119–R121](rounds-119-121.md)、[R117–R118](rounds-117-118.md)、[R115–R116](rounds-115-116.md)、[R113–R114](rounds-113-114.md)、[R110–R112](rounds-110-112.md)、[R108–R109](rounds-108-109.md)、[R106–R107](rounds-106-107.md)、[R104–R105](rounds-104-105.md)、[R101–R103](rounds-101-103.md)、[R98–R100](rounds-98-100.md)、[R96–R97](rounds-96-97.md)、[R94–R95](rounds-94-95.md)、[R91–R93](rounds-91-93.md)、[R89–R90](rounds-89-90.md)、[R86–R88](rounds-86-88.md) 与 [R83–R85](rounds-83-85.md)，其余分轮见本文顶部的记录。以下为历史基线。

精确结果和分轮 SHA 见 [R23–R30 台账](rounds-23-30.md)。 R30 最终 Rust 196 passed / 0 failed / 11 ignored（含 8 mobile）、CLI 8/8、integration 仅编译通过，Fleet 20/20、tools 230/0/4；`pnpm build`、`check:refactor`、QA 静态 audit 通过。全仓格式检查仍有 55 个未改基线差异。 全量 Vitest 期间发现飞书与 ASR 的独立代理设置回归；已将 `91be7244e` 原始 tracked 源码以 Git archive 提取到隔离临时目录，复用同一安装依赖单独运行 `FeishuAdapterSettings.test.tsx`、`AsrPanel.test.tsx`，结果 17 passed / 2 failed，复现相同两个失败（代理字段为空与找不到 Connected 状态）。本轮不改设置模块或弱化断言；全量 `pnpm test` 9057 passed / 5 failed / 23 skipped，4/1091 文件失败。当前两编辑器文件组合复测 254 passed / 1 failed / 19 skipped，TypeScript 导航与未保存 buffer 恢复通过，Java 导航仍失败；基线 R22 WorkspaceEditorLifecycle 13/13、导航定向 2/2 通过；R22 完整 CodeWorkspaceTab 241 passed / 1 failed / 19 skipped，失败项不同（项目级配置切换）。当前 Java/TypeScript 导航独立定向最终 2/2，不能认定组合运行失败是同一既有基线或已解决；不得将定向结果替换原全量结果。Fleet 20/20 定向通过，工具契约 230/0/4、三端 38 IDs 静态规划 9 entries / 0 gaps / 0 unreviewed；精确最终 Rust、CLI、构建与编译记录见台账。基线复现不等于正式签收。本机严格限单元/契约/静态/格式/构建；integration 只编译，未执行托管或签名用例。计划与审计不能算验收。若当前 HEAD 未获对应 hosted receipts，视所有 AC 未签收。P3 原能力不扩展，仍需既有回归。
