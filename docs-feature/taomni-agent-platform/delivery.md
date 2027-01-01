# Taomni Agent 平台任务拆分与验收计划

> v1.5 · [架构方案](../taomni-agent-platform-design.md) · [实现详细设计](../taomni-agent-platform-detailed-design.md) · [Orca / T3 Code 源码对照](upstream.md) · [离线原型](prototype.html)
>
> **2026-12-25 · 已推送基线 [aa0f33eb6](https://github.com/engcapa/taomni/commit/aa0f33eb656291870e03faee9660c0caff7df30c)**。本页 §0 维护任务状态，§1–3 保留设计验收标准。参见[修复后复核与本机证据](../../docs-issue/taomni-agent-platform-review-20261225.md#verified-baseline)和[下一位 Agent 提示词](#handoff)。

<a id="progress"></a>
## 0. 进度与下一步

**主线 0d67fa60f 合并核对**　接入飞书共享存储和模块升级，Mail 保留本分支较新的 0.1.63。通用固定凭据入口同时拒绝存储设备密钥、Oracle 与 HBase 专用令牌。存储密钥不可删除，服务令牌仍可单独撤回。TC-AGENT-ORACLE-03、TC-AGENT-HBASE-FLAGS-03 补充两类凭据共存时的真实核对。签名构建、Vault、原生权限及服务端行为待验。

**本批逐项复核**。[43 行 TASK、19 个 AC、19 个业务域和 42 个预设](review-1531-1575.md)逐行标明生产入口、相关用例与剩余开发项。八组队列另列跨平台和供应商实测要求。

**逐项定位**　运行 `python3 -B scripts/check-orchestration-coverage.py --review-index` 可导出 123 条记录，分别保留复核表和证据表的行号、用例及模式。队列列沿用复核表中的 1 至 8 或 P3。预设没有该列，索引为 `null`，并另列传输方式、支持级别、调度边界和 `independentCheck` 独立检查要求。任务、AC 和业务域的 `pending` 按原表分别导出 `development`、`hosted`、`external`。同一条可以有多类待办，同类的多段记录也分别保留。未列某类不表示该类已经完成。任一检查失败都不输出部分索引。用例引用不能证明实际通过。

**最新回归记录**　[R2221–R2300](verification-2221-2300.md)逐项对应 16 组改动、一次主线合并、原始反例与复跑。六种构建目标、独立单元、托管运行和真实供应商验收分别列出。

**前次分轮记录**。[R2111–R2220](verification-2111-2220.md)列出 22 组实现、复核索引的更新、首轮反例和对应的复测范围。开发缺口与外部验收仍分列。

**上批回归记录**。[R1946–R2110](verification-1946-2110.md)列出 33 组分轮实现、3 次主线合并和 3 项额外修正，分别记录本地测试、Core 编译问题及仍待取得的原始证据。

**前批回归**。[R1891–R1945 与三次主线合入](verification-1891-1945.md)记录 152 个文件共 2,365 项前端测试、245 项 Core 单元、5 项存储与同步单元和 96 项 QA 脚本测试通过。必跑清单 2,886 项均已登记，其中 236 项在本次 Core 选跑中实际执行。三平台真实验收待完成。

**前次回归记录**。[R1806–R1890 的八组复测与主线合并](verification-1806-1890.md) 区分合并前 875 项 Core 单元和合并后 173 项前端定向回归。首轮扩测失败与后续重跑单列，三端验证仍开放。

**上一阶段**。[R1791–R1805 的检查点与 CLI 复测](verification-1791-1805.md)以 `84e547bff` 为准。90 个前端测试文件共 1,581 项、Linux Core 选跑去重 726 项通过。三端真实执行、签名和发行仍待取证。

**近期回归记录**。[R1761–R1790 的提交、失败与复测](verification-1761-1790.md)记录 Linux Core 选跑 716 项和前端 1,439 项。托管执行和签名验收仍待取证。

**后续回归记录**。[R1591–R1760 的逐轮提交与复测](verification-1591-1760.md)列出八组开发缺口、授权环境待验项及本地失败和复测。

**本批回归记录**。[R1531–R1590 提交、失败与复测](verification-1531-1590.md)列出各次变更和检查范围。Linux Core 选跑 216 项全部通过，真实环境验收仍缺回执。

**主线 d5c1c8f09 的模块版本**。本人审批只接受 TaOffice Image 0.2.5、PDF 0.3.47 与 Visio 0.4.11。较早轮次标注开发时版本。Windows、Linux 与 macOS 均列出 x86_64 和 aarch64，签名、安装和重启须按目标分别取证。详见[模块版本复核](rounds-2256-2260.md#release-0615)。

**R2316–R2320 · 区分驻留进程的当前和既往交付**。[按提供方、模型名称与原尝试核对](rounds-2316-2320.md)。撤权时清除旧交付计数。只有原尝试仍可核对且没有待交付项时才保留重试前的历史信息。TC-AGENT-131、141、143，供应商实测另验。

**R2311–R2315 · 独立读取的终态跨短暂缺失仍有效**。[保留当前派发最近 20 条已核实终态](rounds-2311-2315.md)。撤回或领取记录从历史短暂消失后，不能以同号重新就绪。允许真实新申请和历史正常滚动。TC-AGENT-MARIADB-01、SCORES-01、OBJECT-PATHS-02，真实领取与服务另验。

**R2306–R2310 · 同一 Linux 启动周期的性能对照**。[将两次独立运行的原始日志按并发组配对](rounds-2306-2310.md)。配对时核对宿主时钟、仓库树、采样源码和 Worker，再列出候选与基线的有符号差值。TC-AGENT-019、318，实测、系统负载与阈值另验。

**R2301–R2305 · 按产生用量的登录核对本页账单**。[区分同账户不同实例和凭据代次](rounds-2301-2305.md)。主登录、后继登录与已核实的历史来源分列。按原登录筛选后可再按入账状态核对，页内暂估、入账和配对差额分开。TC-AGENT-103，真实账单仍待核验。

**R2296–R2300 · ACP 跨轮核对两种 CSV 原件**。[按两个顺序分别确认本轮表格和旧历史](rounds-2296-2300.md)。修复历史请求带入本轮审批字段的问题。保留原六组，新增逐批撤回、重选和删除源文件后的复用。TC-AGENT-294、CSV-01，外部进程仍待托管验证。

**R2291–R2295 · 分别核准 Word 和 PowerPoint 编辑器**。[逐项核对原版签名包、权限和启用回执](rounds-2291-2295.md)。主窗口本人可以逐次核对 Word 0.6.55 或 PowerPoint 0.3.65，不能互用批准或沿用 Image 的停用权。TC-AGENT-MODULE-04、05、06，签名、原生重启及系统键盘另验。

**R2286–R2290 · 公开网页提纲的领取和撤回**。[核实网页复核票据、派发和领取期限](rounds-2286-2290.md)。首次启动和后续历史按同一笔操作核对。撤权、过期或记录矛盾后不提示领取。TC-AGENT-106、108，真实代理和 Worker 交付另验。

**R2281–R2285 · 六种桌面构建目标的隔离报告**。[明确区分当前 Core 架构和已核验的能力](rounds-2281-2285.md)。避免把 Windows ARM64 误报为 x86_64，保留旧 macOS 未标明架构的报告。TC-AGENT-043，原生隔离和各目标的发布验收另取证。

**R2276–R2280 · 现场日志移除后的原件核对**。[用独立提交记录只读核对 Windows 编号副本](rounds-2276-2280.md)。仅在三个控制对象都已移除、另存有原始日志与独立提交摘要时核对。复验当前代次、完整发布和各副本。不给出权限令牌或还原结论。TC-AGENT-337，真实 NTFS 权限和并发另验。

**R2271–R2275 · 独立核对带双引号的 ACP 测量表**。[保留逐字段引号与原始字节](rounds-2271-2275.md)。全字段带双引号的公开 CSV 有独立选择和确认。区分历史与当轮表格，保留原权限与字节限制。TC-AGENT-294、CSV-01，真实进程及终端另验。

**R2266–R2270 · 按连续审批单独替换一名出资人**。[核对唯一退出户的跨期记录及每笔出资](rounds-2266-2270.md)。仅允许 2 至 12 次原审批内其余成员始终不变的情况。回归者只用本人剩余额度，离开户另行同意。TC-AGENT-352，真实签发和并发结算另验。

**R2261–R2265 · 保存中断后核对原暂存副本**。[按原操作号核实已保存、待补记与无法确认三种结果](rounds-2261-2265.md)。只读核对原工作树和冲突侧，重新打开须再次同意。同号待补记走独立审批，不重发保存。TC-AGENT-STAGE-01，真实故障及落盘另验。

**R2256–R2260 · 主窗口核对 Visio 模块启用**。[核对已签名且明确停用的图表编辑器](rounds-2256-2260.md)。仅允许原版 TaOffice Visio 0.4.10，核对文件类型、备份目录和只读文件权限。取消或失权后重新检查，不开放停用、安装或文件访问。TC-AGENT-MODULE-02、03，真实签名和重启持久性另验。

**R2251–R2255 · Codex 本页暂估与签名账单对照**。[按同一批可归属请求比较参考价和预算入账](rounds-2251-2255.md)。单列有完整依据的无日志暂估，区分入账高于或低于参考价的回合，即使差额相抵也可筛选。TC-AGENT-332、338，真实签发和计量另验。

**R2246–R2250 · 内置只读检查的仓库与基线**。[核对主窗口、Linux 检查能力和本地仓库](rounds-2246-2250.md)。仅为内置预设提供本地目录选择和单目录拖放，提交前复核路径、基线及授权，禁止叠加可写工作树和外部工具。TC-AGENT-023，真实系统对话框与 Git 读取另验。

**R2241–R2245 · 独立日期的扫描与结转**。[撤回失效的签发方及触发器确认](rounds-2241-2245.md)。暂停后续读、点击结转及回执均核对原权限。点击时重读期限。TC-AGENT-101，真实并发结算另验。

**R2236–R2240 · 工作树目录回翻与收窄**。[核对同一目录快照中的前后页](rounds-2236-2240.md)。拒绝重叠、逆序、回翻内容不符和伪造末页。收窄后仍须匹配已核准条数。TC-AGENT-085、228，真实文件系统和权限撤回另验。

**R2231–R2235 · 共用账期的连续授权**。[跨项目结转从首次读取持续核对到回执](rounds-2231-2235.md)。短暂失去必要权限即撤回未提交的扫描。转交写入后失权不确认结果，不发送第二次写入。TC-AGENT-148，原始签发和实际结账另验。

**R2226–R2230 · 运行历史的索引状态和词项上限**。[同一修订按来源核对完整计数](rounds-2226-2230.md)。勾选的任一来源发生矛盾即撤下本次结果。按词项及 UTF-8 字节检查输入。TC-AGENT-070，真实数据、并发变更和权限另验。

**R2221–R2225 · 下级协调员的授权与重复提交**。[回到原任务时核对未决创建](rounds-2221-2225.md)。父任务、修订和原派发须一致。短暂失权或目标变化后重新确认。TC-AGENT-158、207，真实派发与进程重启另验。

**R2216–R2220 · Windows 发布前副本的独立复核**。[区分首次预览与权限变更后的回执](rounds-2216-2220.md)。选择确切编号和主库或伴随文件，核对原始记录及独立只读历史后才显示单项模板。TC-AGENT-144、150、156、337、342，Windows 原机权限及恢复另验。

**R2211–R2215 · 归档清理的后续预览**。[在全页未核验时继续检查下一批](rounds-2211-2215.md)。游标仅保存在 Core。预览不执行删除，新一批须单独同意。TC-AGENT-015，原生归档清理和恢复另验。

**R2206–R2210 · 公开笔记复核与撤权**。[核对当前版本与可见副本的创建决定](rounds-2206-2210.md)。撤销与重做均核对同页来源和授权时间。窗口隐藏或失权后清除临时草稿与确认。TC-AGENT-154、315，真实笔记库写入及备份另验。

**R2201–R2205 · 宿主隔离检查与 Cline 本人确认**。[分开核验隔离报告和离线会话授权](rounds-2201-2205.md)。按宿主版本区分被动说明、Linux 主动检查及独立辅助检查。窗口隐藏后撤回旧审批。TC-AGENT-043、270，各平台和真实 Cline 进程另验。

**R2196–R2200 · 三个并发组的磁盘采样**。[四个阶段核对工作树和运行目录](rounds-2196-2200.md)。Linux 性能报告 v3 区分实际占用块与普通文件长度，核对基线、全部等待批准、结算与重开。TC-AGENT-019、318，托管实测和全盘占用另验。

**R2191–R2195 · 本人邮件与日历的签名宿主**。[Windows 邮件入口与各项能力分离](rounds-2191-2195.md)。核对各平台 Mail 的原始入口，保留历史版本各自允许的范围。TC-AGENT-087、088、089、092、146、199、224、310，真实签名包、保留数据和系统权限另验。

**R2186–R2190 · 本地 OCR 的平台入口和权限**。[文件和框选区域共同核验截图模块](rounds-2186-2190.md)。签名宿主名称须与平台一致，额外命令或权限拒绝。TC-AGENT-096、261，原生选择、捕获与离线资源另验。

**R2181–R2185 · 诊断交接的来源和收件**。[交接前复核原始读取，收件后核实回执](rounds-2181-2185.md)。预览及投递前逐项回读原诊断，保留独立撤销入口。原收件记录不能作为后续执行证明。TC-AGENT-286、347，真实数据库和跨进程收取另验。

**R2176–R2180 · 同一回合账单的版本和登录归属**。[登录切换后复核最近签名账单](rounds-2176-2180.md)。允许首次补票和更正版，禁止已见签名账单消失、退版或同版改额。TC-AGENT-332、338，真实签发和无日志估算另验。

**R2171–R2175 · 42 项预设的层级与待批计划**。[分开查看预设目录和本次计划候选](rounds-2171-2175.md)。层级、协议、执行状态和文本可组合筛选。只统计实际返回的预设，独立检查不改变等级。TC-AGENT-298、TC-AGENT-CATALOG-01，程序版本与原生运行另验。

**R2166–R2170 · SSH 专项认证的签名宿主**。[绑定 MFA 包与当前挑战](rounds-2166-2170.md)。固定审核过的 0.1.6 包、平台入口和原始目标。SSH 代理仍仅有单次专用操作。TC-AGENT-180，真实签名包、Vault、主机和挑战另验。

**R2161–R2165 · 本地语音文件和模型的独立核对**。[同一签名宿主的文件复核与模型检查](rounds-2161-2165.md)。0.1.1 只允许审核过的两个命令，按平台核对宿主。模型通过不能替代音频授权。TC-AGENT-165、172，签名包和本地语音另验。

**R2156–R2160 · 汇率缓存的精确版本和跨版本撤回**。[签名计算器更新后的只读摘要](rounds-2156-2160.md)。核对 0.1.2 的唯一只读方法。旧版批准不能重用，撤回记录不能因版本更新消失。TC-AGENT-268、TC-AGENT-RATES-01，真实签名包及升级另验。

**R2151–R2155 · SSH 目录树的原操作与撤回**。[整树、子目录的期限与回执复查](rounds-2151-2155.md)。撤回后的矛盾历史不能重开操作，原派发、订阅和名额变化时保留只读说明。TC-AGENT-339，原生远端和 Worker 实际送达另验。

**R2146–R2150 · 跨项目结转与付款账户**。[分别核对运行主控、出资和重新授权](rounds-2146-2150.md)。逐条展示真实主控，拒绝与本人 API 计划不匹配的运行。登录轮换时撤回旧选择和票据。TC-AGENT-138、142，真实账户与账期另验。

**R2141–R2145 · 受控终端逐次写入和退出**。[同一派发的首行、写入下限与最终画面](rounds-2141-2145.md)。仅接受原任务首行，结束后复查退出和最终画面，不能通过切换任务重开输入或重复报告。TC-AGENT-048，真实隔离、逐项程序与跨进程运行另验。

**R2136–R2140 · 未归属的编号副本和缺失主库**。[Windows 恢复停止时保留原空位和独立完成记录](rounds-2136-2140.md)。区分主库原本缺席和意外丢失，未选中有效选项时不显示权限命令。TC-AGENT-337，真实 Windows 文件和重启另验。

**R2131–R2135 · 长账单回翻和原末页核对**。[超出整批授权后保留原末页与近期账单的检查](rounds-2131-2135.md)。回翻遇到账号更换或原序列增减则清空本次读取。TC-AGENT-BILLING-01，真实签发与并发更正另验。

**R2126–R2130 · Gemini 追问仅保留本轮问题**。[原计划仍待批准且没有冲突时才可替换](rounds-2126-2130.md)。失权清除选择，替换未返回时禁止重新提交，其他运行保持独立。TC-AGENT-274，真实两轮对话与供应商另验。

**R2121–R2125 · 保全工作树的原始记录和取消**。[保全依据须在原探测开始时已经存在](rounds-2121-2125.md)。核对原页、隔离意图、检查点与位置长度，撤回中失权不重复发送。TC-AGENT-127，真实隔离目录及恢复另验。

**R2116–R2120 · Redis 公开集合的独立授权和撤回**。[逐项确认集合成员，按回执核对当前操作](rounds-2116-2120.md)。暂时失权后重新选择，失去名额时保留允许的撤回。TC-AGENT-208，真实 Redis、Worker 和取消记录另验。

**R2111–R2115 · Codex 分窗口的用量上限**。[总价相等时也核对各窗口的最低整 token 数](rounds-2111-2115.md)。不同请求的输出名额和不同价表窗口的 token 不得重复计算。TC-AGENT-346，真实计量、签发及实扣另验。

**R2106–R2110 · ACP 前台中断和后台单项取消**。[原派发等待期间防止重复提交](rounds-2106-2110.md)。换页和权限恢复后仍须核对原操作，未获确认时显式复核。TC-AGENT-049、079，真实对端取消、跨进程及退出另验。

**R2101–R2105 · 订阅账期继续读取前的票据检查**。[统一核对七个入口的原期限和下一页位置](rounds-2101-2105.md)。暂停后过期、早于签发、已读完或页位置无效时不再发出继续请求。TC-AGENT-099，真实签发、跨进程与挂起恢复另验。

**R2096–R2100 · 归档暂存后的文档审批与重启**。[复查每次重启请求的原窗口和 Vault](rounds-2096-2100.md)。文档退出决定后再次检查，回执不明时停止重复提交并隐藏内部错误。TC-AGENT-110，真实 Windows 权限、重启和磁盘恢复另验。

**R2091–R2095 · 跨登录核对 Codex 暂估与补录归属**。[对照最初读取的账户、实例和凭据代次](rounds-2091-2095.md)。按当前清单核对已见回合，支持同一账户的后续登录与正式计量。来源冲突时整页撤下。TC-AGENT-338，真实供应商和账单另验。

**R2086–R2090 · 原账户比较到期后的续期决定**。[复查原比较、后续复核和确认的各自期限](rounds-2086-2090.md)。个人限额和共同续期均受原比较期限约束，窗口暂停后点击须先复查。到期清除旧数据，回拨时间也须重新查询。TC-AGENT-162、176，真实账期与原生恢复另验。

**R2081–R2085 · 工作树清理回执的签发时刻**。[按探测起点和原页核对清理证据](rounds-2081-2085.md)。翻页、替换和提交消耗旧决定，迟到的回执不能引入签发后才出现的证据。保留过期撤回和仅登记缺失。TC-AGENT-100，真实仓库与中断另验。

**R2076–R2080 · 对象领取资格与到期**。[撤下旧派发及失效的领取提示](rounds-2076-2080.md)。原执行者失去名额后保留本人的撤回入口。已观察到期后，时钟回拨不能恢复原提示。TC-AGENT-OBJECT-PATHS-02，真实存储和 Worker 竞态另验。

**R2071–R2075 · 主窗口的一次性模型审批**。[发送前复查原派发、凭据和路线](rounds-2071-2075.md)。隐藏、失权、切换任务或输入变化即撤回旧决定。回答已交付时仍允许原主窗口按权限读取。TC-AGENT-042、229，真实 Provider、隔离与原生主窗口另验。

**R2066–R2070 · 独立 SSH 子目录核对**。[仅比对 HEAD 中预设的 Git 子树](rounds-2066-2070.md)。按操作员预设的相对路径取得单条目录记录，用户确认精确路径。Worker 仅能按原视图领取一次比对结果与零退出码。TC-AGENT-339，真实 OpenSSH 与 Git 另验。

**R2061–R2065 · 按当前计划筛选协调者**。[核对目录、候选程序和访问权](rounds-2061-2065.md)。42 项声明与本次候选分开。文件核对失败或程序被替换后撤下对应 PTY，失去目录权限后重新读取。TC-AGENT-255、298，真实程序与主窗口另验。

**R2056–R2060 · 数据库目录的读取与撤回**。[复查启动期限、状态与撤回](rounds-2056-2060.md)。八类 SQL 列目录、PostgreSQL 统计、Redis 公开评分与 HBase 公开状态组复核同一操作。到期停止显示可领取。TC-AGENT-MARIADB-01、TC-AGENT-SCORES-01，真实引擎与独立 Worker 另验。

**R2051–R2055 · 指定对象版本的读取与撤回**。[按原操作核对对象读取历史](rounds-2051-2055.md)。绑定派发、领取期限和每次状态。撤回已确认后，冲突记录不能改写原结果。TC-AGENT-OBJECT-PATHS-02，真实版本与存储另验。

**R2046–R2050 · 扩展账单历史核对至第八页**。[锁外验签并在返回前核对全部原件](rounds-2046-2050.md)。独立授权支持 49 至 96 笔，保留原入口 48 笔限制。TC-AGENT-BILLING-01，真实签发、并发和入账另验。

**R2041–R2045 · 终端历史回翻和取消**。[按原读屏核对历史正文与游标](rounds-2041-2045.md)。对重叠文字按字节核对，回翻时复查已读内容。迟到游标只由原订阅和原读屏清理。TC-AGENT-197，真实 Linux PTY 另验。

**R2036–R2040 · Agent 归档复核与重启交接**。[在原窗口核对预检、暂存及重启](rounds-2036-2040.md)。失权即撤回原窗口的待用决定，结果未确认则停止自动重启。TC-AGENT-110，实际恢复与系统重启另验。

**R2031–R2035 · 单张外币账单按原始报价核算**。[逐笔验证抵扣与汇率](rounds-2031-2035.md)。本地拒收与提交后回执未确认使用不同提示。保留旧版美元入口。TC-AGENT-098、130，原生审验和入账另验。

**R2026–R2030 · 批量粘贴外币账单时核对逐笔汇率**。[分别核对原币毛额和净额](rounds-2026-2030.md)。按本次账单的原始报价核对旧版净额和更正差额。错误的第二行阻止整批送审。TC-AGENT-071，签发和原生入账另验。

**R2021–R2025 · Codex 用量按实际可归属的类别核对**。[核对基线、争议和匿名增量](rounds-2021-2025.md)。总量相符时仍核对分组，无法还原逐条归属时保留不确定性。TC-AGENT-307，真实账户和累计用量仍须另验。

**R2016–R2020 · 归档 Git 引用按原页复核保留期**。[在签发时刻核对原条目](rounds-2016-2020.md)。未到期限的预览不展示私有路径，换页和已消费的复核不能提交。过期仍可撤回。TC-AGENT-062，实际 Git 回执另验。

**R2011–R2015 · 私有 ZIP 按批准范围解压**。[逐项检查清单和未选路径](rounds-2011-2015.md)。单选与整包共用同一份清单，仅缺省选项允许整包。TC-AGENT-264 的浏览器步骤仅覆盖公开入口，私有解压另验。

**R2006–R2010 · 离线工作区追问前再核对已共享的文件**。[复核原审批的文件次序与进程](rounds-2006-2010.md)。本人确认后重读原回答和已分享材料的回执，核对失败即撤下草稿，不发起追问。TC-AGENT-355、356，原生交付另验。

**R2001–R2005 · 独立会话目录从原审批恢复页数**。[逐页回查授权和交付记录](rounds-2001-2005.md)。上限和顺序与原任务绑定，回退或缺失时显示进度未核实，保留撤回。TC-AGENT-358、240、SESSIONS-01 另需实际进程和重启取证。

**R1996–R2000 · 公开工作表跨格检查**。[单区与双表逐列核对](rounds-1996-2000.md)。单表、每个对照表和两侧交错文字均核对拆分标签。保留数值、布尔和空白单元格的类型。TC-AGENT-171、214 的原生授权与领取仍待取证。

**R1991–R1995 · 一户退出后连续保留其余付款人**。[从唯一退出追溯到最近一次续期](rounds-1991-1995.md)。只接受原户和准确的 2 至 12 次审批，分别核对原付款与未使用上限，禁止移用旧同意。TC-AGENT-357，真实签发和回滚另验。

**R1986–R1990 · 旧日志恢复拒绝乱序清理**。[按原数据库组核对剩余文件](rounds-1986-1990.md)。指令已移除时先核对笔记、会话和 Agent 数据的清理顺序，发现断档即保留现场，不补发旧凭据。TC-AGENT-342 须另验原生权限与重启。

**R1981–R1985 · 跨页账单核对已读修订**。[逐笔确认已读账单](rounds-1981-1985.md)。在同一游标下拒绝换户、乱序或更改原始计价。预留状态按同次读事务重新计算。TC-AGENT-BILLING-01 仍待真实签发及并发验证。

**R1976–R1980 · 逐文件确认原始换行**。[复核行数与换行](rounds-1976-1980.md)。预览和确认同时标出记录数、LF 或 CRLF 与末行状态。TC-AGENT-353、355 逐份核对，三端隔离程序的六组工作区回执仍待实测。

**R1971–R1975 · 离线工作区逐行核验 NDJSON**。[原始换行与独立授权](rounds-1971-1975.md)。公开测量记录每行均须结束，在同一会话先后选择 JSON Lines 和 NDJSON 时，追问要分别复核。TC-AGENT-355、356 须另验原生程序和真实窗口。

**R1966–R1970 · 离线工作区权限**。[按原配对模式公布工作区权限](rounds-1966-1970.md)，去除 Linux 固定追加的三项测量格式。无工作区时仍保留原单文件路径。TC-AGENT-354 增加纯文本回归。

**R1961–R1965 · 收起在途账单**。[撤回正在读取的账单](rounds-1961-1965.md)后可重新打开。旧结果和清理回调均不得改变新账单、焦点或忙碌状态。TC-AGENT-BILLING-01 增加等待期间按 Esc 的情形。

**R1956–R1960 · 跨页核对**。[核验 13 至 48 笔账单](rounds-1956-1960.md)时从末页发起一次只读重验。只汇总同一账本快照的最新修订，明细不全则拒绝。更长历史保留逐页查看。TC-AGENT-BILLING-01 已登记。

**R1951–R1955 · 返回已读账单**。[向前翻页时重读原账单](rounds-1951-1955.md)，按原页的位置核对前一页，出现新修订时停止，允许手动刷新。TC-AGENT-130 增加回翻和键盘检查。合并主线至 `1ea47ac43`。

**R1946–R1950 · 核对折扣与超限**。[本页分账明细](rounds-1946-1950.md)分别列出已入账和待核对的毛额、折扣、订阅抵扣、签名上限及曾超限笔数。无法核验的记录不参与。TC-AGENT-130 已补充，真实更正及扣款仍待核验。

**R1941–R1945 · 写入结果未知**。[预算回执与明确拒绝](rounds-1941-1945.md)区分请求被拒与写入结果待核对。TC-AGENT-081 核对两次独立的归档计划限额变更，逐次主动重读。真实账本和主写端审计待取证。

**R1936–R1940 · 单笔账单确认**。[导入前后对照原回执](rounds-1936-1940.md)拒绝额外字段和非法事件序号。单笔、批量与历史共用上限校验。TC-AGENT-098 补入输入保留与手动清空，真实签名及账本验证待完成。

**R1931–R1935 · 续期逐期核对旧账**。[核对保留期和更早期间的账目](rounds-1931-1935.md)防止合计不变但扣款归属变化。短历史也核对原结账限额。TC-AGENT-067 补入错期回执与主动重读，实际换期和并发取证待完成。

**R1926–R1930 · SFTP 启动与历史复查**。[公开发布信息和公开文本](rounds-1926-1930.md)核对原派发、操作号、时间和状态。矛盾时暂停轮询，刷新不会代替正文交付审批。TC-AGENT-159、177 增加旧编号回执。真实服务器、连接与交付次数待核验。

**R1921–R1925 · 账单历史分账与续页核对**。[本页已核验的账单](rounds-1921-1925.md)按原账户、币种、账期及计划分别列出已入账和待核对小计。拒绝超出原记录范围的续页，保留重复号的明细。TC-AGENT-130 增加出错后手动恢复。真实签发、换算和撤权待实测。

**R1916–R1920 · SSH 目录树启动回执复查**。[R1916–R1920](rounds-1916-1920.md) 独立核对启动编号、时间和历史记录，旧回执与矛盾的后续状态均不显示。手动刷新只查历史。

**R1911–R1915 · 归档清理按原清单逐项核对**。[R1911–R1915](rounds-1911-1915.md) 已合入主线 c770396a4。桌面拒绝跨运行或换代后的分页、检查和确认。无法证明归档时间或原提交时不更新记录。

**R1906–R1910 · 预算回执和原始选择逐笔核对**。[R1906–R1910](rounds-1906-1910.md) 运行、计划与组合账户核实请求编号和预算范围。拒绝相互矛盾的结果，失去写入确认时只重新读取。

**R1901–R1905 · 费用报表拒绝连续换单**。[R1901–R1905](rounds-1901-1905.md) 刷新出错后继续核对原项目、日期、请求与路由。已完成报表逐日核对金额，丢失的提交回执只查状态，不自动重发。

**R1896–R1900 · 写入信箱前复核原诊断时间**。[R1896–R1900](rounds-1896-1900.md) 预览和发送共用来源、读取、失效与确认时间约束。原任务创建时间变化时，旧批准不能进入信箱。原始时间不随摘要发送。

**R1891–R1895 · 移交回执重新核对来源与收件人**。[R1891–R1895](rounds-1891-1895.md) 查询同一运行的历史移交时核对收件任务类别和数据库操作。早于来源任务创建的读取不能进入预览。已结束的合法收件任务可回查，不能据此再次发送。

**R1886–R1890 · 归档复核与主线 0.6.14 合并**。[R1886–R1890](rounds-1886-1890.md) 合并 `35772ac59`，普通恢复与中断续接逐项核对原归档和 Agent 授权。保留退役浏览器数据的校验与排除规则。离线加密草稿改用 TC-MOBILE-024。三端实测、Windows ACL、独立升级与签名仍未签收。

**R1881–R1885 · 单次运行索引在返回前核对每项原记录**。[R1881–R1885](rounds-1881-1885.md) 同一事务内复核归属、已索引字段和隐藏的第 21 条。任一来源不符时整组拒绝。旧会话名仍只可用于原运行。

**R1876–R1880 · 运行历史索引在撤权时立即关闭**。[R1876–R1880](rounds-1876-1880.md) 使确认、续页、选择及结果仅对原任务和原订阅有效。复查 D09，单次运行可选多个独立来源，跨运行的 Worker 授权仍有缺口。

**R1871–R1875 · 从目录生成交付清单**。[R1871–R1875](rounds-1871-1875.md) 去掉旧的 343 截止值，覆盖当前所有 Agent 用例及 22 项跨模块流程。选择计划和各平台执行报告分别核对。

**R1866–R1870 · 核对 Core 和 CLI 的完整测试日志**。[R1866–R1870](rounds-1866-1870.md) 按实际程序和用例区间核对目标、数量、唯一结果与结束汇总。拒绝截断、拼接及用其他程序补足记录。托管执行与发行取证仍开放。

**R1861–R1865 · 发行时核对独立 DeepSeek API 计费身份**。[R1861–R1865](rounds-1861-1865.md) 修复发行准备脚本遗漏 Core 第四种计费提供方。默认信任清单仍为空，真实签发方、签名制品和单次请求验收仍开放。

**R1856–R1860 · 预算对账区分整轮扣款和响应估算**。[R1856–R1860](rounds-1856-1860.md) 有额外日志或派发未归属用量时暂停比较整轮差额。本页只汇总已结算回合，按有无签名账单分列。真实原件与跨账期验收仍开放。

**R1851–R1855 · 文档撤销记录与本人恢复确认**。[R1851–R1855](rounds-1851-1855.md) 只在当前任务显示有效决策，按原路径与时间核对。窗口失权立即撤回，写入在途不自动重试。TC-AGENT-037 的真实工作树与进程中断验收待取证。

**R1846–R1850 · 按执行边界核对 42 项预设与独立终端程序**。[R1846–R1850](rounds-1846-1850.md) 允许按协议和执行范围筛选，仅对同一预设列出已配置 PTY 版本。TC-AGENT-255、298、343、CATALOG-01 的真实窗口和程序取证未完成。

**R1841–R1845 · 逐项核对移交预览与收件回执**。[R1841–R1845](rounds-1841-1845.md) 根据原任务复算四种事实，交付还需匹配批准字段及收件人。TC-AGENT-266、286、347 的实际生产读取、开发树和消费证据另验。

**R1836–R1840 · 早期计划映射与性能回执把关**。[R1836–R1840](rounds-1836-1840.md) 核对 18 个计划编号、19 项 AC 和实际用例模式。托管性能报告须能追溯整个串行集成任务。不新增实测或时延阈值。

**R1831–R1835 · 公开名称的独立授权与历史核对**。[单项和成组交付](rounds-1831-1835.md)。两条入口和目录共用失权检查，不复用权限、预览和勾选。TC-AGENT-184、210、NAMES-01 待真实窗口和配套进程验证。

**R1826–R1830 · 会话目录失权后的回执复核**。[会话目录的中断与回读](rounds-1826-1830.md)。短暂失权或隐藏窗口后丢弃旧页面和操作，人工刷新才能继续。授权与撤回分别核对原回执。TC-AGENT-240、SESSIONS-01 仍需真实 Worker 交付。

**R1821–R1825 · 离线 ACP 逐行复核公开测量记录**。[JSON Lines 选择与历史同意](rounds-1821-1825.md)。原工作区可另选 2 至 8 份 .jsonl 文件。逐行检查且保留原始文本，后续追问仍须逐类批准。TC-AGENT-353、354 需各系统实际隔离程序和原生窗口验证。

**R1816–R1820 · 按提交时的原件接续清理**。[剩余文件与目录](rounds-1816-1820.md)。新日志把每个原件和目录绑定到本次已提交的还原。原指令移除后重启，只接续清理顺序中剩下的原件。保留旧日志兼容性。TC-AGENT-342 等待 Windows 中断和重启实测。

**R1811–R1815 · 原出资人一户退出，一户回归**。[共同续期与逐户确认](rounds-1811-1815.md)。支持两至六户中一户退出，同时核对上次退出的唯一原成员。修复桌面同时支持自愿退出时普通回归不可见的问题。TC-AGENT-201、280、352 需真实签发、扣款与跨重启验证。

**R1806–R1810 · 批量补回价表原件**。[原始审计与签发交接](rounds-1806-1810.md)。新签名包可携带 1 至 32 份原件。跨签发方时逐项按发行配置复核原来源。保留原冻结，TC-AGENT-030、336、338、340、344、346 需真实签发和隔离恢复。

**R1801–R1805 · 快捷命令与本机回执**。[重新检查随包 CLI](rounds-1801-1805.md)。失权后移除本机路径、历史请求与决定。快捷命令的结果须符合原选择。TC-AGENT-008、263、265、267、269、271。

[R1201–R1800 交付索引](history-1201-1800.md)保留 120 条分轮摘要和原始台账链接。

[R601–R1200 交付索引](history-601-1200.md)保留 122 条分轮摘要，覆盖 120 份台账。

[R86–R600 交付索引](history-86-600.md)保留 121 条分轮摘要、对应实现和验收边界。继续开发请先查阅[终审中的八组开发队列](final-p0-p2-audit.md)。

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

R31 本地 checkpoint `7ae287b53`，`753ce1e95` 测试编译修正、`0091d7a55` 三项回归整改后定向 Rust 23/23 通过，integration 编译通过，D5 原跨进程回归待托管复测。R32 `322856b18` 补强真实 Windows 管道双向身份与权限检查（独立 Windows GNU CLI 交叉类型检查），并有驻留 Provider 续轮的绑定复核增量；R34 接入 Unix 当前受管工作树 branch/HEAD 引用，R36 补强跨 Run revision 的预算绑定；它们仅是部分生产接入，其他 R33–R39 开发仍未完成。R32 后续接续（基线 `960933f2b`）落实 Windows discovery 文件真实所有者/保护 ACL、持久 ACL 卷与受信目录句柄、原子发布及 CLI 读取复核；仅 Windows 目标交叉类型检查，真实 Windows 生命周期与完整 profile ACL 尚未签收。R35 冷离线只恢复设备加密答复草稿、重新连接手动核对并提交，已确认设备撤销持久清理；mobile-web 本地全套 111/111，TC-MOBILE-024 托管 browser 待执行，进一步接入每设备持久能力 revision/回复 epoch 与主动私有 WebSocket 通知，拒绝旧 snapshot/草稿；最新 mobile 与 Fleet 定向 Vitest 156/156；真实真机/权限并发及剩余开发未签收。R38 现有桌面 HOTP 接入原子推进/持久防重复，独立实际 Engine 26/26（原代码确定性红测）；未新增 Agent OTP 或认证 broker、签名宿主未验收。R33 新增 Unix 受管工作树静态 SQLite 单表结构投影，Worker 独立内存只读连接与主窗口一次精确审批、实时撤权、CLI/产品 UI，不替代远程 11 类数据库。同批 R37 新增有界真实 DOCX 直接正文段落读取与 Core/CLI/UI，完整 Viewer/Notes/Undo 仍未完。R34 新增 Unix 当前工作树单普通文件 `fs.stat` 元数据、显式双权限与真实主桌面/CLI，不等于完整文件/SFTP/FTP 域。R36 补强有界价表、checked 计价、过期与未验证估算不释放 hold；真实账单身份、续期和 hard cap 仍未接通。R39 具名源码再核查见最终审计 §5.1，所有 AC 仍开放。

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
| `CR-13` | P1 | `77adf41d1`、R1176–R1180 | 修正首次准备需要已有投影的问题，限定真实来源与原接收任务，核对字段后再确认。TC-AGENT-010、031、266 待同源托管回执 |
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
- [ ] **TASK-15 · CLI 随包及主窗口用户入口已接入，三端安装与签名待取证**。R63 通过发布专用 Tauri 配置按目标架构暂存、验证配对版本和协议摘要。R64 的 Fleet 设置支持复制 CLI 绝对路径和手动管理当前配置下的快捷命令，不更改 PATH。R1161–R1165 在同一窗口核对该 CLI 的离线公开构建信息。R1171–R1175 Linux 先核对所在挂载、有效权限和文件身份。R1181–R1185 可在原主窗口只读测量 CLI 并按具体包格式核对。R1191–R1195 扩展到 Windows 的原句柄和双安装器。R1201–R1205 增加 macOS 应用内的原件复核和临时位置限制。私有记录和脚本必须完全匹配，拒绝临时 AppImage 挂载及同名外来文件。R66 仅凭原请求证明查询最小回执。R70 按桶清理过期证明，R80 支持离线预览与清理旧记录，R73 主窗口本人可跨重启查阅同一代次的本机请求登记。仍需验证正式安装、升级后旧 shell、移动应用、降版、卸载归属和签名。
- [ ] **P0 集成 · TASK-25、TASK-26**。本机 Rust 去重 133/133（含真实 Fleet 入口 E2E 与 1/3/5 Worker 性能基线）+ 前端 Vitest 62/62 + 浏览器 QA 27/27 + 隔离 `Xvfb :10` 原生 QA 11/11 + `pnpm check:refactor` + `pnpm build` 全部通过；待 Windows/macOS 托管 runner、已登录云端账号与 G1–G11 发行验收。

### 0.3 P1

- [ ] **TASK-16 · R129–R135 新增 Linux 独立 PostgreSQL 与 MySQL 固定投影，当前版本实测仍待托管。历史本地 11 引擎策略表及 SQLite / Redis 7.4.1 / MariaDB 12.1.2 / PostgreSQL 10.0 实机只读与服务端取消资格证明已完成，待其余 7 种数据库实机实例取证**。新增 `src-tauri/src/orchestration/db_qualification.rs` 与 `db_qualification_probes.rs`：固化全部 10 种业务引擎 + SQLite 的服务端只读策略矩阵（明确 `sqlserver` `ApplicationIntent=ReadOnly` 仅作路由提示、`oracle` 需关闭 autocommit 并先声明只读事务、`hbase` 仅开放类型化 get/scan 且严禁 shell、无实证引擎默认关闭 `db.freeform_query` 仅开放固定元数据操作），并实机启动本机一次性 **Redis 7.4.1**（`taomni_ro` ACL 允许 `GET`/`SCAN`、拒绝 `SET` 返回 `NoPerm`、前后快照一致）、**MariaDB 12.1.2**（`taomni_ro` + `SET SESSION TRANSACTION READ ONLY` 允许 `SELECT`、拒绝 `INSERT`、真实 `KILL QUERY` + `PROCESSLIST` 服务端取消确认、`rows=1 == rows=1`）、**PostgreSQL 10.0**（`taomni_ro` 只读事务允许 `SELECT`、拒绝 `INSERT`、真实 `pg_cancel_backend` + `pg_stat_activity` 服务端取消确认）及 **SQLite**（从实际连接派生身份 + `SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only=ON`）全部验证通过。缺口：PanWeiDB、Oracle、SQL Server、StarRocks、ClickHouse、Presto/Trino、HBase 实机实例取证（无证明保持关闭自由查询）。
- [ ] **TASK-17a–c · 部分接入，已可核对固定 SSH 版本和只读 SFTP 文件，交互终端与远端写入待实现，见 §0.5**。新增 `src-tauri/src/orchestration/domain_exec.rs`（零 WebView 副作用回调），覆盖固定会话 SSH exec/terminal/SFTP 绑定（切换 UI tab 无法劫持目标会话）、Workspace/Git/LSP/已验证 DB 分派、FTS 本地检索脱敏 + `CaptureCursor` 限量分页、每 dispatch 滑动窗口通知限频与需人工确认的 `clipboard.write_text`（严格禁止 `clipboard.read`）；接入 `domain.probe`。
- [ ] **TASK-18 · 首次选择与任务事实已接入，生产诊断来源和真实后续执行仍开放**。R1176–R1180 撤掉前端标题和摘要拼接，原运行双方修订及字段在确认时重新核对。完整原生链待验。既有 `src-tauri/src/orchestration/handoff_rt.rs` 并接入 `handoff.prepare` / `handoff.confirm`：入库前拦截提示注入指令与秘密原文、按敏感标签白名单与 UTF-8 字节预算冻结目标与字段到 SQLite `handoffs`、强制 `person_only` 确认、目标变更返 `PreviewStale`、单次投递到独立目标邮箱、撤销失效、`pending` 重连返 `EffectUnknown` 禁止静默降级 inline。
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
  - R296–R300 域 19 增加 `domain.execute` 的 `wsl.list` 受限分支。用户可在 Windows x64 主窗口的 Agent 设置中本人复核、停止或清除名称。当时串口和 nettools 保持禁用。串口后续受限读取见 R1456–R1460，网络接口计数见 R1466–R1470。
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
| **真实可执行（Real Executable）** | `workspace.read`、`worktree.write`（受控原子文件执行器、路径/审批/Vault 绑定；不同于外部 Provider 的 bwrap）、`git.status`/`git.log`、Git Diff/Checkpoint/Race、SQLite 真实只读查询（`db.qualify_sqlite`/`db.query`/`db.list_tables`/`db.describe_table`）、`search.local`（授权工作树实际遍历/脱敏）、`search.history`（独立授权当前 Run 的临时 FTS5 元数据，无个人正文）、`orchestration_history_search`（R202–R206 主窗口本人逐来源持久索引，限定运行内四类元数据）、`notification.send`（持久化并发射真实 `domain.notification` 总线事件）、人审 `clipboard.write_text`、`backup.status`/`backup.trigger`（区分缺失/未知、不以存在作完整性证明；一致性脱敏 SQLite 备份、摘要、无覆盖）、`document.edit`/`notes.write`（授权工作树文本、Unix 私有快照、本人批准提案、原路径一次性撤销与恢复核对，R67–R78）、`notes.search`/`notes.read`（R254–R258 本机独立 Core Notes 公开标题及单条正文，Linux 受管单次授权）、`viewer.read`（真实 Core ScopedRoot 文本）、`archive.list`/`archive.extract`（ZIP 根句柄、摘要、独立 private stage；Windows 无可靠 stage 时提取禁用）、`plugin.list`（真实 registry 精确范围）、R1186–R1190 本人 `plugin.invoke`（Calculator 0.1.2 只读汇率缓存摘要，其他宿主调用仍拒绝）、`server.start/status/stop`（限人工确认的回环 HTTP 纯文本快照）、两步+收件人证明 `handoff.prepare/confirm/ack`、手动 `pr.preview`、`pr.delivery`（本地暂存提交已单测，GitHub 推送和建 PR 待联调）、`handover.decide`、移动 `/api/v1/orchestration/*`、P3 `ssh.*` **环境/远端执行器**（需 Vault、已固定指纹和 v1 执行器；非 `domain.execute ssh.exec`）、P3 `im.*`、P3 `mcp.*`（真实回环 JSON-RPC `/mcp`） | **已接入执行路径，具体测试范围见分轮记录** | 执行前核对当前授权、工作树归属和审批绑定。P3 的本地证据限于测试服务与回环传输，外部条件见 §0.4a |
| **Redis 独立有限读取** | `redis.list_keys`、`redis.get` | Linux 具名 ACL、0 号库、逐次审批、仅指定键名或布尔值 | 其他类型、通用分页及真实实例证据待补，见 [R136–R138](rounds-136-138.md) |
| **独立 MySQL 元数据** | `db.mysql.describe` | Linux 逐列核对账号、版本、服务器 UUID 及 TLS，独立只读事务与取消 | 逐版本及实际托管证据见 [R133–R135](rounds-133-135.md) |
| **WSL 注册名称** | `wsl.list` | Windows x64 主窗口，核实当前账户下至多 64 个名称，单次授权最长 30 秒，关闭清屏。无 Worker 或 shell 入口 | [R296–R300](rounds-296-300.md) 注册 API 与真实 IPC 待验证 |
| **独立 PostgreSQL 元数据** | `session.list/get`（仅当前派发的操作）、`db.postgres.describe`（列名、类型分类、可空性） | Linux 主窗口、单独审批、独立 TLS 连接、只读事务与一次领取 | 仅限定测试或开发环境表列。实际版本及托管准入证据见 [R129–R132](rounds-129-132.md) |
| **受限会话读取** | `db.list_tables`/`db.describe_table`（8 类 SQL 会话，有限表/列元数据）、`redis.info_readonly`（版本）、`lsp.symbols`/`lsp.diagnostics`、`sftp.list`/`sftp.read`（home 顶层可见项/UTF-8 小文件）、`storage.list_buckets`/`storage.list_objects`/`storage.head_object`/`storage.get`（S3/Azure，最多 16 KiB UTF-8 预览）、`dap.threads`（数量） | 主窗口人工确认并指定真实已连接会话，见 [live_reads.rs](../../src-tauri/src/orchestration/live_reads.rs) | 无会话或目标/权限不匹配拒绝。仅 Redis 版本快照可单次释放给当前 Worker，60 秒过期；支持 `session.grant.status`/`session.grant.revoke`，签发/使用/查询求交现有范围。独立 Worker 实会话、各服务实例取证仍待办 |
| **实际执行器，业务入口待接** | `run_controlled_command`（Linux bwrap、断网、显式 argv、取消与限量输出） | 真实可调用 Rust 执行器和隔离探针，托管本原生用例 | 通用 Fleet 终端/构建 `domain.execute` 路径尚无生产调用者；不能以执行器测试冒充业务闭环。外部 Provider 另走 `provider_guard.rs` |
| **仅探针 / 策略闸门（Probe / Policy-Gate Only）** | `browser.navigate`（旧入口只校验目录与跳转策略。R376–R380 独立 `browser.snapshot` 仅按事先列出的公开章节执行）、`capture.screenshot`、`voice.transcribe`（本人/Vault/选择候选和明确本地/云出口策略），通用 `ocr.recognize` 不向 Worker 开放，R326–R330 接入独立本人入口，R671–R675 纠正该入口的本机权限误拒并接入签名本地语音模块。两个媒体入口仅供本人，通用派发保持拒绝。`mfa.authorize_authentication` 通用域仍只做策略检查。R746–R750 仅专用主窗口 IPC 能批准原 SSH 连接上的 TOTP，HOTP 未接入 | **仅策略/探针（未宣称宿主副作用闭环）** | 策略拦截与权限下限已单测验证；宿主外设与其他插件 RPC 待后续对应模块原生适配 |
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
| TASK-10 ACP · Provider | 05–08 / L | R1196–R1200 可在原主窗口检查 Cline 受信副本的离线 v1 空会话。`agent/acp_bridge/` 实测至少一项 v1 长尾配置、驻留与 load 缺失。v2 单独做能力协商和证据，未验证时拒绝冒充 v1 | AC-03 |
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
| TASK-18 数据移交 · 安全 | 07、12、16 / L | `orch/{projection,handoff}/`。按字段脱敏、冻结目标、本人一次确认、独立上下文投递。R1176–R1180 接入首个任务事实预览、过期和撤销。复用 T3 的 pending 语义 | AC-06、12 |
| TASK-19 手机 · 移动 | 07、11、12，业务动作依赖 17 / XL | 19a `mobile/`、`mobile-web/` 的设备权限、订阅、监督与决议。19b 建项目、克隆、提交、Hand over 与重连草稿，保留移动远控原权限。R1206–R1210 主窗口本人撤回尚待手机答复的邀请。O8、T9 | AC-07、13 |
| TASK-20 扩展体验 · 分包交付 | P0b，按子项依赖 / XL | 20a `agent/` 注册表、PTY、原生子线程投影（O5、O9、T2）。20b `git/` 检查点和独立竞速（T4–T5）。20c 依赖 18 的 portable handoff（T3）。20d 依赖 17 的 GitHub PR/CI 交互，自动 watch 留给 21 | AC-03、12、18 |
| TASK-21 自动化 · 调度 / 计量 | 05、14，PR 依赖 20d / XL | 21a 限额、预留、熔断（T1、T8）。21b 在 21a 后接 cron、webhook、PR babysit（T10–T11）。21c `delegate_task` 使用既有父子语义和取消（T2） | AC-02、14 |
| TASK-22 能力补全 · 域维护者 | 17、18，插件域另依赖 23 / XL | 22a 对象、文档、DAP、本地服务与模型下载。22b 邮件、日历、联系人。22c 空 profile 浏览器。22d 截图、OCR、语音和 MFA。按主方案 §5.2 逐动作准入，未实现项不注册 | AC-06、12、19 |
| TASK-23 插件映射 · 插件 / 发行 | 07、11 / L，清单演进独立评估 | R1476–R1480 仅本人在独占会话停用未用的签名 Image，安装与数据保留。`plugin/host/`、`plugin/services.rs`、`plugin/download/`。Core 白名单、命令权限下限、禁用清理、旧目录矩阵。R1186–R1190 通过现有 ReadData 许可和原签名宿主核对计算器缓存摘要。保留模块 schema | AC-15、17 |
| TASK-24 外部入口 · 远端 | 17、18、21 / XL | 24a SSH environment 和失联对账。24b `mobile/im_adapter/` 白名单、去重与普通审批。24c 外部 MCP scope、独立监听、撤销和过期。独立开关 | AC-04、16 |
| TASK-25 测试与性能 · QA | 每一期同步 / 每波 M 起 | `qa-ui-auto-tests/`、`src-tauri/tests/integration/`、相关 workflow。按下表先基线后变更，真实磁盘、网络、provider、双主题和崩溃回归，形成差异清单 | 对应期全部 AC |
| TASK-26 发行与退场 · 发行 / 数据 | 本期 25、15，涉及模块时 23 / 每波 M 起 | 更新兼容契约、发布清单和回滚包。旧入口无剩余调用且历史可读后清除模拟与旧协议，记录签名与回执 | AC-15、17 |

**切包规则**。每个字母子项单独提交和验收。每个新业务动作用一张卡记录主体、输入、实际对象、授权、预览、效果、输出、取消、审计、恢复、三端支持和失败降级。没有证据时保持隐藏或只读。P2 触发器只能使用已准入环境，SSH 远端执行等 24a。P1 只读诊断和写代码分别验收后再串接跨域场景。

<a id="test-cases"></a>
## 3. 验收条件、层级与观测

[早期计划与实际登记入口逐项对照](acceptance-plan-map.md)保留各项未覆盖的原始要求。TC-ORCH-001 同时用于 V-01 和 V-02。执行时只选已登记用例，并分别核对要求的运行环境与证据。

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
| AC-12 §6.3、7 | 生产受限读 → 核对字段 → 独立代码工作树 → GitHub 预览。变更收件人、撤销或夹带原文 → 拒绝，授权仅达指定目标 | V-12 U/B/N TC-ORCH-011、TC-AGENT-010/031/266，真实出站接收清单、独立历史和效果 | TASK-18、20、22 | 本地单元与 Vitest 通过：接管与重连提升消费代次，`mail.ack` 同事务完成对应交接并拒绝旧消费者（R5-05）、源端 UI 仅入 `pending`、`github_pr` 预览；外网真仓库取证 **BLOCKED** |
| AC-13 §10.2 | 受信设备配对、建工作区、提交、接续、撤销与重连 → 草稿可复核，无离线批准，撤销后旧端不再获取事件 | V-13 B/N TC-ORCH-012，手机与桌面回执、仓库 head、设备状态 | TASK-19 | R1206–R1210 桌面撤回与答复互斥，v12 双向持久化交接；R26 实际设备锁/代次/规范审批目标、单次本人证明、设备加密草稿、clone/create 原子不覆盖及撤权后禁止发布。真机授权、即时取消网络、重连、三端 Git 和接续同 SHA 托管未验。 |
| AC-14 §8、10 | 同时抢预算、重复 webhook、夏令时、PR 连续评论和读取失败 → 无重复触发，80% 提醒，超限停新任务，10/8 阈值可重现 | V-14 U/N TC-ORCH-013，可控时钟、服务端事件与预留流水 | TASK-21 | R27 多 scope 原子预算、80%、周期到期停止、unknown 不视为零；Cron/DST/重叠和签名 Webhook 防重放；PR 三游标与 head 复核/旧计划失效，10/8 逻辑保留；R30 完整父授权链收窄/撤销/期限挡住排队与恢复。预留不等价于严格硬 cap；真实 Provider 账单、GitHub 长跑与完整 UI/CLI 待开发/托管。 |
| AC-15 §10、11 | R1476–R1480 独占会话停用闲置 Image 需验证互斥、撤权与读回。新旧 Core × 清单/目录/离线包、模块禁用及升级 → 旧目录可用，签名与权限下限生效，前端模块无 host 调用 | V-15 U/N TC-ORCH-014，签名包、目录序列、拒绝日志 | TASK-23、26 | R28 真实 registry 有限清单、稳定版本权限下限、字面 slug 撤权与锁顺序整改，前端模块隔离。R280–R285 单独映射已签名 Mail 的所属权、标题和联系人读取，通用执行和管理仍需开发。真实启停/离线签名、三端旧目录矩阵待取证。 |
| AC-16 §10 | 远端断线、来源不明 IM、外部 MCP 过期 → 状态待核实，不能接管内部操作、批准本人动作或跨资源 | V-16 U/N TC-ORCH-015，远端状态与通道审计 | TASK-24 | 三独立 P3 配置面板主动刷新、错误/状态未知、旧代次响应保护；已有 Linux SSH v1 参考执行器。外部 SSH、租户 IM、第三方 MCP 和三端签名回执待验。 |
| AC-17 §11 | 旧数据升级两次、还原、降版、卸载 → 无重复历史、无活动授权恢复、CLI 版本配对、外部 PATH 项保留 | V-17 U/N TC-ORCH-016，安装清单、迁移样本及回滚记录 | TASK-11、15、23、26 | v12 旧交接代次兼容，v13 Webhook/Cron 列重复迁移安全；R28 真实提交态备份、scrub/VACUUM/quick_check/无覆盖，R30 换代/还原冻结旧 Run/撤销临时授权、历史及备份域回执脱敏保留幂等 fence、普通同代次重启保留。旧包真实升级/降版、恢复授权 UI/CLI 与签名托管待验。 |
| AC-18 §5、7、10 | 42 项逐一声明支持级别，PTY 分帧、原生子任务、三模型竞速、断点移交、部分 checkpoint、手动 PR → 无重复调度，未知状态明示，未选树不误删 | V-18 U/B/N TC-ORCH-017，按子项拆用例，兼容表、Git 对照和 PR 证据 | TASK-20 | 42 预设分项依旧保留：3 外部协议路径需受管前置、1 本地检查、38 个裸 ID 不可派发。R119–R121 增加受管 PTY 独立入口。R30 additive executionBoundary 与 UI 代次/连接失效保护；既有 2/3 模型去重、checkpoint、保全、分步 PR，真实三模型/原生子任务/PTY/v2/远端效果对账尚未完成。 |
| AC-19 §6.5、10 | 域操作切 tab、取消、代理故障、下载重启、插件停用 → 不串目标、不回退直连、取消停 I/O，续传失败明确重启，禁用动作无法发现或执行 | V-19 U/B/N TC-ORCH-018，逐域拆用例，目标记录、网络轨迹与残留清单 | TASK-17、22 | R28 真实受限 Core Viewer/文档/ZIP/备份/插件 inventory、严格下载 primitive；R29 敏感域拒绝合成回执；R30 Run metadata FTS5、ZIP 根句柄与备份状态拒绝未知；领域回执在当前完整 Grant 祖先链与 Vault 代次下重放，读取仅保存最小标记、重新读取需新 request ID，祖先撤销阻止待执行/恢复，模型零占位摘要在传输前拒绝。独立业务会话见各轮。R280–R285 Mail 固定本地读取和停用撤销已接入，R286–R290 仅为本人选择的单封邮件开通独立正文读取。R291–R295 加入只读日历及导入拒绝。R296–R300 主窗口单次读取 WSL 注册名称。R306–R310 本人固定账户新建本地草稿、回读及核对未知结果。R326–R330 本人选择 PNG 后使用签名截图模块本地识别。R671–R675 修正原单目标误拒，本人另行选择一份本地短语音由签名模块离线转写。R746–R750 固定 SSH 版本比对可由本人批准一次 TOTP。R861–R865 本人可经独立专用 SSH 隧道查询固定开发服务的就绪状态。其余插件操作、外设/Browser/其他 MFA、安全模型管理/代理/取消/断点全链路与三端 QA 未完成。 |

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

在仓库根目录运行 `python3 -B src-tauri/tests/fixtures/test_orchestration_receipts.py`，核对托管核心筛选是否包含四份清单中的每个测试。笔记备份、DOCX 和 Oracle、HBase 的 Vault 检查共 9 项原先无法进入 `unit-regressions.log`，现已补入。这里只能确认名称可被选中，仍须在匹配的托管运行中逐条核实成功回执。

实现迭代先跑对应单元、静态及构建检查。命令示例使用 Node 22、pnpm 10、Rust 1.94+。核对过滤器实际匹配数。本地按下列过滤器选择单元测试。`wire_flows_tests::lifecycle_tests` 的三个用例会在一次性目录调用 Git，保留在托管 `orchestration` 全集。全量编排、移动、启动、Git、跨进程与外部测试留给受信 runner，需匹配的 CLI 二进制与 `TAOMNI_QA_CLI`。无登录的真实 Codex 握手只在托管环境明确提供 native CLI (`TAOMNI_QA_CODEX_BINARY`) 后，由受管隔离路径验证；禁止使用个人 HOME 的默认 CLI 代替。改动尚未提交时另查工作区，开发契约检查只比较已提交差异。运行目录为仓库根。

```bash
pnpm exec vitest run src/components/agents/__tests__/ src/lib/orchestration/ src-tauri/plugins/screenshot/renderer/index.test.ts src-tauri/plugins/mfa/renderer src/lib/appDialogs.test.tsx src/stores/orchestrationPricing.test.ts src/stores/notesContentStore.test.ts src/stores/notesTaskStore.test.ts src/stores/notesEditorOwnership.test.tsx src/components/notes/{FloatingNotesPanel,NotesPanel,NotesWorkspaceDocument}.test.tsx src/stores/sessionStore.test.ts src/stores/pluginFrontendStore.test.ts src/lib/{pluginLoader,pluginRegistry,pluginFrontendHost,pluginTabWindow,pluginTabs}.test.ts src/components/settings/BackupSettingsPanel.test.tsx src/lib/backupPreviousAgents.test.ts src/components/settings/backup/BackupPreviousAgents.test.tsx src/components/settings/backup/BackupRestoreParents.test.tsx src/components/settings/backup/BackupJournalGuide.test.tsx src/components/settings/backup/BackupRotationGuide.test.tsx src/components/settings/backup/BackupPublishedGuide.test.tsx src/components/settings/backup/BackupUncommittedGuide.test.tsx src/components/settings/backup/BackupReplacedGuide.test.tsx src/components/settings/backup/BackupClosedGuide.test.tsx src/components/settings/backup/BackupStagedRemainderGuide.test.tsx src/components/settings/backup/BackupStagedCompanionGuide.test.tsx src/components/settings/backup/BackupStagedTailGuide.test.tsx src/components/settings/backup/BackupStagedGroupGuide.test.tsx src/components/settings/backup/BackupStagedOrdinalGuide.test.tsx src/lib/backupRestoreParents.test.ts src/stores/backupStore.test.ts src/stubs/backupRestoreStub.test.ts mobile-web/src/{OrchestrationPanel.test.tsx,WorkspaceActions.test.tsx,orchDrafts.test.ts,InstanceView.test.tsx,live.test.tsx} src/components/settings/AppProxyPanel*.test.tsx --maxWorkers=4
(cd src-tauri && cargo test --locked --lib -p taomni-mfa-api -p taomni-plugin-mfa -p taomni-mfa-engine)
(cd src-tauri && cargo test --locked --lib -- \
  r1541_ r1542_ r1543_ r1544_ r1545_ r1546_ r1547_ r1548_ r1549_ r1551_ r1552_ r1556_ \
  r1586_ r1587_ ssh_flows::text::r731_ ssh_flows::authentication_flows::r746_ r1566_ r1567_ r1571_ r1572_ r1573_ r1574_ r741_ r806_ r826_ r866_ \
  r1396_ r1531_ r1536_ r1526_ r52_ r53_ usage_pricing_tests usage_pricing_cmd \
  budget_cycle_tests orchestration::budget_store:: store::upgrade automation_rt::tests \
  r48_ orchestration::pricing_fetch r3_16_every_wire_command \
  orchestration::store::restore_tests orchestration::store::backup orchestration::schema_export r55_ \
  orchestration::provider_home:: r56_ r57_ r59_ \
  r60_ r61_ r62_ handle_ipc_envelope_enforces_handshake_and_lease \
  r63_ r64_ r65_ r66_ \
  r67_ r68_ r71_ r72_ \
  r73_ r74_ r77_ r79_ \
  r83_ r84_ r85_ r87_ r88_ r90_ r91_ r92_ r95_ r96_ r98_ r99_ r101_ r103_ r104_ r106_ r110_ r113_ r115_ r117_ r119_ r122_ r125_ r127_ r129_ r133_ r136_ r139_ r141_ r147_ r150_ r154_ r158_ r162_ r166_ r170_ r174_ r178_ r182_ r186_ r190_ r194_ r198_ r202_ r207_ r212_ r217_ r221_ r226_ r231_ r235_ r240_ r245_ r250_ r254_ r259_ r264_ r269_ r274_ r280_ r286_ r291_ r296_ r301_ r306_ r311_ r316_ r321_ r326_ r331_ r341_ r346_ r351_ r356_ r361_ r366_ r371_ r376_ r381_ r386_ r391_ r396_ r401_ r406_ r411_ r416_ r421_ r426_ r431_ r436_ r441_ r446_ r451_ r456_ r461_ r466_ r471_ r476_ r481_ r486_ r491_ r496_ r501_ r506_ r511_ r516_ r521_ r526_ r531_ r536_ r541_ r546_ r551_ r556_ r561_ r566_ r571_ r576_ r581_ r586_ r591_ r596_ r601_ r606_ r611_ r616_ r621_ r626_ r631_ r636_ r641_ r646_ r651_ r656_ r661_ r666_ r671_ r676_ r681_ r686_ r691_ r696_ r701_ r706_ r711_ r716_ r721_ r726_ r731_ r736_ r741_ r746_ r751_ r756_ r761_ r766_ r771_ r776_ r781_ r786_ r791_ r796_ r801_ r806_ r811_ r816_ r821_ r826_ r831_ r836_ r841_ r846_ r851_ r856_ r861_ r866_ r871_ r876_ r881_ r886_ r891_ r896_ r901_ r906_ r911_ r916_ r921_ r926_ r931_ r936_ r941_ r946_ r951_ r956_ r961_ r966_ r971_ r976_ r981_ r986_ r991_ r996_ r1001_ r1006_ r1011_ r1016_ r1021_ r1026_ r1031_ r1036_ r1041_ r1046_ r1051_ r1056_ r1061_ r1066_ r1071_ r1076_ r1081_ r1086_ r1091_ r1096_ r1101_ r1106_ r1111_ r1116_ r1121_ r1126_ r1131_ r1136_ r1141_ r1146_ r1151_ r1156_ r1161_ r1166_ r1171_ r1176_ r1181_ r1186_ r1191_ r1196_ r1201_ r1206_ r1211_ r1216_ r1221_ r1226_ r1231_ r1236_ r1241_ r1246_ r1251_ r1256_ r1261_ r1266_ r1271_ r1276_ r1281_ r1286_ r1291_ r1296_ r1301_ r1306_ r1311_ r1316_ r1321_ r1326_ r1331_ r1336_ r1341_ r1346_ r1351_ r1356_ r1361_ r1366_ r1371_ r1376_ r1381_ r1386_ r1391_ r1396_ r1401_ r1406_ r1411_ r1416_ r1421_ r1426_ r1431_ r1436_ r1441_ r1446_ r1451_ r1456_ r1461_ r1466_ r1471_ r1476_ r1481_ r1486_ r1491_ r1496_ r1501_ r1506_ r1516_ r1521_ r1526_ domain_download::tests::range_requires_exact plugin_bridge::tests:: domain_download::tests::unsatisfied_range_requires domain_download::tests::completed_partial domain_download::tests::placeholder_digest domain_download::tests::cancelled_before plugin::dispatch::tests::renderer_cancel_maps_to_scoped_wire_id plugin::dispatch::tests::blocking_caller_cancellation_during_registration backup::compat_tests backup::generation_tests backup::tests::test_backup_restore_ backup::plugins::restore_tests:: fleet_search::tests search_notifications_rate_limit_and_clipboard_policy_enforced r3_08_budget_blocked usage_scanner::tests usage_scan_io::tests usage_scan_jobs::tests git_branch_read::tests::git_branch_reads git_branch_read::tests::git_branch_denies source_revision_checks_real_aba r44_stale_rejection provider_private::tests base_sandbox_never_mounts_the_host_root_or_home r82_ retry_preserves_unknown_effect_reason file_stat::tests:: sqlite_object_service::tests \
  approval_enforces_owner_preview r5_03_domain_dispatch_unified_auth local_document::tests domain_receipt_replay_rechecks_live_authority \
  opaque_ids_are_selected acp_v1_v2_split_and_osc r5_02_cross_run ordinary_creation_budget_tests \
  internal_delegate_task_attenuates vault::tests:: orchestration::cc_frame::permission_tests:: notes::db:: session::models:: session::resume:: backup::restore::archive_review::tests:: backup::restore::mixed_tests:: r1886_ r1887_ r1888_ \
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
round_base=c69a20ad7
pr_base=origin/main
if ! git diff --quiet "$round_base" HEAD; then python -m qa_ui_auto.dev_contract --base "$round_base" --head HEAD; fi
python -m qa_ui_auto.dev_contract --base "$pr_base" --head HEAD
python -m qa_ui_auto.audit --gate
python -m qa_ui_auto.ui_contract_gen --check
case_ids="$(python3 -B scripts/check-orchestration-coverage.py --case-ids)" || exit 1
test -n "$case_ids" || exit 1
python -m qa_ui_auto.ci plan --scope selected --case-ids "$case_ids" --native-release
```

按实际分支重新核对两个基线。上例按 R1531 后端接续基线及本地 origin/main 编写。HEAD 仍是接续基线时，须将已跟踪差异与未跟踪文件合并后单独调用 `qa_ui_auto.dev_contract.evaluate`。受保护 testid catalog 须按规范生成；临时预览审计不代替最终本地 gate。涉及模块 renderer 单独用对应 production Vite 配置构建。新增对应集成测试后，在 CI 从 `src-tauri/` 运行 `cargo test --locked --test integration orchestration` 并核对非零匹配数。产品验收按 [GitHub QA 工作流](../../qa-ui-auto-tests/ci/README.md) 执行对应 ID，完整 `ui-contract` 和 `crash-regression` 在 browser/native 同步覆盖。§1 的 `exact_cases=true` 不自动补两套套件。主线 0.6.14 的 Platforms 只由人工或定时任务触发，push 和 PR 不触发该矩阵。人工 selected 选择匹配的提交、明确 case_ids、`modes=browser,native`、`native_release=true`。selected 和 all 按分片依赖构建签名包，仍需逐份核实来源与运行结果。实机、跨进程、升级与签名只在工作流执行。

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
在 feat/agent-platform-design 从 e69d24131 及后续提交接续 R2316–R2320，逐项检查未决和验收结论。先读 AGENTS.md、verification-1891-1945.md、rounds-1941-1945.md、rounds-1936-1940.md、rounds-1931-1935.md、rounds-1926-1930.md、rounds-1921-1925.md、rounds-1916-1920.md、rounds-1911-1915.md、rounds-1906-1910.md、rounds-1901-1905.md、rounds-1896-1900.md、rounds-1891-1895.md、rounds-1886-1890.md、rounds-1881-1885.md、rounds-1876-1880.md、rounds-1871-1875.md、rounds-1866-1870.md、rounds-1861-1865.md、rounds-1856-1860.md、rounds-1851-1855.md、rounds-1846-1850.md、rounds-1841-1845.md、rounds-1836-1840.md、rounds-1831-1835.md、rounds-1826-1830.md、rounds-1821-1825.md、rounds-1816-1820.md、rounds-1811-1815.md、rounds-1806-1810.md、verification-1791-1805.md、rounds-1801-1805.md、rounds-1796-1800.md、rounds-1791-1795.md、verification-1761-1790.md、rounds-1786-1790.md、rounds-1781-1785.md、rounds-1776-1780.md、rounds-1771-1775.md、rounds-1766-1770.md、rounds-1761-1765.md、rounds-1756-1760.md、rounds-1751-1755.md、rounds-1746-1750.md、rounds-1741-1745.md、rounds-1736-1740.md、rounds-1731-1735.md、rounds-1726-1730.md、rounds-1721-1725.md、rounds-1716-1720.md、rounds-1711-1715.md、rounds-1706-1710.md、rounds-1701-1705.md、rounds-1696-1700.md、rounds-1691-1695.md、rounds-1686-1690.md、rounds-1681-1685.md、rounds-1676-1680.md、rounds-1671-1675.md、rounds-1666-1670.md、rounds-1661-1665.md、rounds-1656-1660.md、rounds-1651-1655.md、rounds-1646-1650.md、rounds-1641-1645.md、rounds-1636-1640.md、rounds-1631-1635.md、rounds-1626-1630.md、rounds-1621-1625.md、rounds-1616-1620.md、rounds-1611-1615.md、rounds-1606-1610.md、rounds-1601-1605.md、rounds-1596-1600.md、rounds-1591-1595.md、verification-1531-1590.md、review-1531-1575.md、rounds-1586-1590.md、rounds-1581-1585.md、rounds-1576-1580.md、rounds-1571-1575.md、rounds-1566-1570.md、rounds-1561-1565.md、rounds-1556-1560.md、rounds-1551-1555.md、rounds-1546-1550.md、rounds-1541-1545.md、rounds-1531-1535.md、rounds-1536-1540.md、产品架构/详细设计、delivery.md §0/§0.4a/§0.5/§2–4、final-p0-p2-audit.md §5/§5.1、rounds-52-56.md、rounds-57-61.md、rounds-62-68.md、rounds-69-79.md、rounds-80-82.md、rounds-83-85.md、history-86-600.md、history-601-1200.md、rounds-1201-1205.md、rounds-1206-1210.md、rounds-1211-1215.md、rounds-1216-1220.md、rounds-1221-1225.md、rounds-1226-1230.md、rounds-1231-1235.md、rounds-1236-1240.md、rounds-1241-1245.md、rounds-1246-1250.md、rounds-1251-1255.md、rounds-1256-1260.md、rounds-1261-1265.md、rounds-1266-1270.md、rounds-1271-1275.md、rounds-1276-1280.md、rounds-1281-1285.md、rounds-1286-1290.md、rounds-1291-1295.md、rounds-1296-1300.md、rounds-1301-1305.md、rounds-1306-1310.md、rounds-1311-1315.md、rounds-1316-1320.md、rounds-1321-1325.md、rounds-1326-1330.md、rounds-1331-1335.md、rounds-1336-1340.md、rounds-1341-1345.md、rounds-1346-1350.md、rounds-1351-1355.md、rounds-1356-1360.md、rounds-1361-1365.md、rounds-1366-1370.md、rounds-1371-1375.md、rounds-1376-1380.md、rounds-1381-1385.md、rounds-1386-1390.md、rounds-1391-1395.md、rounds-1396-1400.md、rounds-1401-1405.md、rounds-1406-1410.md、rounds-1411-1415.md、rounds-1416-1420.md、rounds-1421-1425.md、rounds-1426-1430.md、rounds-1431-1435.md、rounds-1436-1440.md、rounds-1441-1445.md、rounds-1446-1450.md、rounds-1451-1455.md、rounds-1456-1460.md、rounds-1461-1465.md、rounds-1466-1470.md、rounds-1471-1475.md、rounds-1476-1480.md、rounds-1481-1485.md、rounds-1486-1490.md、rounds-1491-1495.md、rounds-1496-1500.md、rounds-1501-1505.md、rounds-1506-1510.md、rounds-1511-1515.md、rounds-1516-1520.md、rounds-1521-1525.md、rounds-1526-1530.md、round-22.md、rounds-17-21.md（含 TASK-01–26、AC-01–19、42 项适配器及本地结果）、rounds-12-16.md、rounds-06-11.md、两轮 code-review 台账、upstream.md、prototype.html、ssh-executor.md、模块化/UI/QA 规范。先核对真实 HEAD、工作树、后续提交和测试/授权状态，保留现有成果。R22 已同步 catalog。核对后按授权范围提交及推送/派发；本地只允单元/契约/静态/格式/构建，不使用真实外部凭据或写真实对象。

P0：接续 Windows LPAC 与 macOS WASI 离线 ACP 文字程序，补完整工作区 AppContainer/Job Object、macOS 原生程序文件/网络隔离及可靠退出，Linux 真 bwrap 与受限网络中介；独立 HOME 受信登录、恢复与清理。不可证明即 fail-closed，禁止共享宿主网络。补 CC/Codex/ACP 真实两回合、原生审批/取消/恢复、硬限额能力与双源费用、账户绑定、取消扫描；预留不得冒充严格限额。P1：接续已实现的独立 PostgreSQL、MySQL、Redis、SSH 与 SFTP 目标，优先其他数据库 Worker 会话与撤权、逐域真实适配（SSH/SFTP、数据库、对象、LSP/DAP，余域按 §0.5），保持永久禁止项；补手机真机授权接续/离线恢复、真实三模型/检查点/分步 PR/未知效果、P3 外部联调及剩余入口。逐 TASK/AC 更新证据，38 未验证适配器不得冒充支持。

在允许的本地环境执行 §3.2 的全部相关检查及两个 dev_contract 基线（已提交与工作树分开）；授权后使用匹配源码的 qa-orchestration.yml 与三端 browser/native-release、ui-contract、完整 crash-regression、cargo test --locked --test integration orchestration。按用例目录展开全部 TC-AGENT-*（本次 001–354 及 37 个具名用例），以及 `scripts/check-orchestration-coverage.py --case-ids` 列出的 22 个配套用例（含 MOBILE-003、MOBILE-024、VOICE-003、WS-011、MODULES-061）；032 三端双模式、033 三端原生、034 仅 Linux 原生、035 仅 browser fixture（三模型、设备选择、未知票据状态；不作真实执行证据）。逐 shard 核对 selection/summary/runner receipt，另按 §0 条件补云端/数据库/SSH/IM/MCP/GitHub 与 G1–G11、签名安装升级。无登录 Codex 握手需托管预置独立二进制；不使用个人 CLI 掩盖依赖。严格区分代码、本地通过、托管验收与正式发行；缺项具名 BLOCKED，不以计划或回放签收。
```
