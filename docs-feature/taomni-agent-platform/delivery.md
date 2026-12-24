# Taomni Agent 平台任务拆分与验收计划

> v1.2 · [架构方案](../taomni-agent-platform-design.md) · [实现详细设计](../taomni-agent-platform-detailed-design.md) · [Orca / T3 Code 源码对照](upstream.md) · [离线原型](prototype.html)
>
> 当前为设计交接。所有 TASK、AC、V 和拟新增用例初始为**未实现、待执行、无产品回执**。序号用于关联工作包，执行顺序由依赖决定。本文不修改产品、用例目录或发布工作流。

<a id="spike"></a>
## 1. 七个工作日的实验

**Conditional Go**。只验证决定后续是否值得投入的几条路径。按一名熟悉 Rust 运行时的工程师，配合可用的 CI 与 QA 支持估算。D1 先登记缺口。需要固定 CC 版本、授权测试账号、一次性仓库、独立 QA profile 和能执行真实子进程的 GitHub runner。没有对应条件时记录 blocked，继续独立实验，七天到期按证据裁决。CI 排队、账号接入和新增 runner 能力可能延长日历时间。

下列 `spike_*`、`orchestration_spike` 和 `TC-ORCH-*` 均为**拟新增验收入口**。不要在当前文档分支直接照跑。D1/D7 的 Rust 单元使用内存和模拟时钟。D2–D6 的跨进程步骤通过拟新增的 hosted native 用例和受信作业运行。示例命令的工作目录为仓库根。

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

## 2. 工作包

路径约定 `core/` 指 `src-tauri/src/`，`orch/` 指其下拟新增 `orchestration/`。UI 为 `src/`，移动为 `mobile-web/`。下表括号内两位数字表示前置 TASK。S 为约 1–3 人日，M 为 4–7，L 为 8–15，XL 是须按所列子项独立估算的多个包。仅供排序，Spike 后按平台和 provider 实测修订。各包连同失败、恢复测试和必要的契约变更一起交付。不得把测试推到最后一个包。

### 2.1 关键路径与 P0

| 工作包 / 负责人 | 依赖 / 量级 | 交付、边界及完成标志 | 验收 |
|---|---|---|---|
| TASK-01 实验模型 · Core | 无 / D1–2 | `orch/spike/`、`runtime/bootstrap` 测试接缝。无窗口、单写、事件和停止最小闭环 | AC-01、02 |
| TASK-02 真实回合 · Provider | 01 / D3–4 | `agent/cc_bridge/` 中提取一次受控试验路径，保存脱敏协议序列，验证一槽轮换 | AC-02、03、07 |
| TASK-03 故障与通信 · 平台 | 01、02 / D5–7 | 一次性效果目标、CLI probe、平台拒绝日志、裁决报告。移除实验专用绕行或限制在测试构建 | AC-04、05 |
| TASK-04 运行时与契约 · Core | 03 / L | `runtime/`、`state/core.rs`、`orch/{service,contract,store}/`。引导、writer、事务与 schema 导出，同步 TS、CLI、技能和漂移检查。只读客户端无调度权 | AC-01、04 |
| TASK-05 编排 · Core | 04 / L | `orch/{scheduler,mailbox,questions,gates}/`。DAG、组播、父子深度、启动熔断、attempt 结算和接续队列。按 O1–O4、T1–T2 验证 | AC-02、05 |
| TASK-06 身份与 CLI · 平台 | 04 / L | 拟新增 `src-tauri/crates/taomni-cli/` 与 `orch/ipc/`。实现发现、配对、代理租约、角色、请求证明、错误和 JSON 帮助。三端负例同测 | AC-04 |
| TASK-07 权限底座 · 安全 | 04 / XL | 7a 主体和范围求交，7b 审批、owner、Vault epoch，7c 文件和命令受控执行及各平台能力探测。落点 `orch/{policy,approval,executor}/`。缺一项关闭相应能力 | AC-06、07 |
| TASK-08 工作树与效果 · Git / Core | 04、05、07 / L | `git/linked_worktrees.rs`、`orch/{worktrees,effects,recovery}/`。隔离目录、setup 审核、工作日志、取消、失联资源与对账，不能误清理用户树 | AC-05、09 |
| TASK-09 主力适配 · Provider | 05–08 / XL | 9a P0a CC 单 writer、result、权限和 resume。9b P0b Codex thread、三路读取与原请求决议。拆 `agent/{cc_bridge,codex_bridge}/` 和 `chat/stream/` 包装。保留原聊天 | AC-02、03、07 |
| TASK-10 ACP · Provider | 05–08 / L | `agent/acp_bridge/` 实测至少一项 v1 长尾配置、驻留与 load 缺失。v2 单独做能力协商和证据，未验证时拒绝冒充 v1 | AC-03 |
| TASK-11 数据迁移 · 存储 | 04、07、08 / M | `orch/migrations/` 和备份协调。迁移旧记录、损坏隔离、还原换代、回滚演练。旧入口保持可用 | AC-01、17 |
| TASK-12 收件箱 · 桌面 | 04 可开 mock，05、07、09、10 联调 / L | 首页等五处入口、`components/agents/`、`lib/`、`stores/`、`stubs/`。列表、详情、运行、审批、设置、窗口归属、双语和响应布局，依照 O6 与 T9 | AC-07、08 |
| TASK-13 Diff · 桌面 / Git | 08、12 / L | `orch/reviews/` 与 `components/agents/review/`。固化双侧锚点、草稿、多行、批次、重锚与修订证据。O7 | AC-09 |
| TASK-14 Usage · 计量 | 04 后建账，09、12 后全量对接 / L | 14a P0a `core/usage/` 解析、游标、对账、价表与代理。14b P0b 双 provider UI、未计量与迟到修正。T6–T8 | AC-10 |
| TASK-15 CLI 随包 · 发行 | 06、11 / L | `tauri.conf.json`、NSIS、`scripts/`、发布 workflow。三端安装、shim、升级、回滚、签名验证和卸载 | AC-04、17 |

P0a 最小集为 04–08、09a、11、14a。P0b 补 09b、10、12–15 和 25 的 P0 验收。D1 即可准备 CI fixture。组装演示必须经真实入口建立三个独立 Task，出现一次普通询问、一次拒绝和一次允许，完成两轮修订与用量对账。任一高危能力未证实则在 UI 标注缺项并禁用。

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

章节号指[实现详细设计](../taomni-agent-platform-detailed-design.md)。B 为 GitHub browser，N 为 GitHub native，默认 Windows、macOS、Linux 分开取证。U 为本地单元或契约。N 观察真实进程、IPC、磁盘、网络和系统输入，涉及真实 provider、数据库或签名时需受信作业。以下 `TC-ORCH-*` 为**计划 ID**，落地时为每条工作流建立 `cases/TC-<id>-<slug>.testcase.yaml`，拆分用例同步登记独立 ID。每一行状态均为待实现和待执行。

| AC / 详细设计 | 前置、动作 → 必须观察到的结果 | 验证 / 拟建 case / 最小证据 | 工作包 |
|---|---|---|---|
| AC-01 §2、11 | 无显示启动、第二 writer、主窗关闭、备份恢复 → 一个调度者，视图关闭不停止，退出静默，旧代次拒绝 | V-01 U/N TC-ORCH-001，lease、子进程和事件水位 | TASK-01、04、11 |
| AC-02 §4 | 一槽、三任务、父子询问、Gate 冲突与取消 → 早答不插队，依赖一次解锁，三次启动失败后熔断，取消不再唤醒 | V-02 U/N TC-ORCH-001，确定性事件时间线及峰值 | TASK-01、02、05、09、21 |
| AC-03 §5 | 固定 CC、Codex、ACP v1 分别执行两回合、拒绝原生写、恢复失败 → 原请求应答，缺能力明示，旧事件无效，丢历史不静默换会话 | V-03 U/N TC-ORCH-005，版本、脱敏协议帧、目标文件前后。v2 独立能力报告 | TASK-02、09、10、20 |
| AC-04 §3 | 两 profile、两个 OS 主体、旧租约、伪角色和错误 audience → 读写被拒，无秘密进环境或日志。有效请求 stdout、退出码可解析 | V-04 U/N TC-ORCH-003，ACL、对端和重定向记录 | TASK-03、04、06、15、24 |
| AC-05 §4 | 重复 done、遗失 ack、外发后崩溃、断流、abandon → 原回执可查，序号补齐，无重复副作用，孤儿及目录保持隔离 | V-05 U/N TC-ORCH-004，WAL 恢复后实体、目标计数、进程证据 | TASK-03、05、08 |
| AC-06 §5、6 | 子权限扩大、未认证隔离、Vault 锁定、一次认证重用、cursor 换主体 → 拒绝且无敏感正文，headless 显示阻塞 | V-06 U/N TC-ORCH-006，合成标记在模型、日志和摘要的检查结果与拒绝码 | TASK-07、17、18、22 |
| AC-07 §6、9 | 预览后目标变化、两个决策端冲突、并回、超时 → 一个可操作桌面 owner，一次合法消费，过期无写，person_only 拒普通渠道 | V-07 U/B/N TC-ORCH-002，窗口截图、决议和效果计数 | TASK-02、07、09、12、19 |
| AC-08 §9 | 五入口、筛选、切任务与断线 → 同一 Run，1280×800 有右栏，1150 收起，800×600 可打开详情，移动返回保留草稿和选择 | V-08 U/B/N TC-ORCH-009，双语、主题、两端字号、键盘与窗口证据 | TASK-12 |
| AC-09 §7、9 | 两根目录并发、setup 变化、双侧多行批注、修订与重命名 → 未授权不执行，批次不重发，重复行不错误重锚 | V-09 U/B/N TC-ORCH-007，工作树、原 index、双版本截图 | TASK-08、13 |
| AC-10 §8 | CC/Codex 多源、半行轮转、fork、夏令时、过期价表 → 同一笔不重计，推理不加两次，未知和真实 0 分开 | V-10 U/B/N TC-ORCH-010，T6–T8 向量、游标、重算差量 | TASK-14 |
| AC-11 §6.4 | 每个引擎/连接器在一次性库中用受限账号读取、取消、重连、越权写 → 目标未变，连接释放，证据不足时自由查询关闭 | V-11 U/N TC-ORCH-008，身份、版本、服务端限制与写前后快照 | TASK-16、17 |
| AC-12 §6.3、7 | 生产受限读 → 核对字段 → 独立代码工作树 → GitHub 预览。变更收件人、撤销或夹带原文 → 拒绝，授权仅达指定目标 | V-12 U/B/N TC-ORCH-011，真实出站接收清单、独立历史和效果 | TASK-18、20、22 |
| AC-13 §10.2 | 受信设备配对、建工作区、提交、接续、撤销与重连 → 草稿可复核，无离线批准，撤销后旧端不再获取事件 | V-13 B/N TC-ORCH-012，手机与桌面回执、仓库 head、设备状态 | TASK-19 |
| AC-14 §8、10 | 同时抢预算、重复 webhook、夏令时、PR 连续评论和读取失败 → 无重复触发，80% 提醒，超限停新任务，10/8 阈值可重现 | V-14 U/N TC-ORCH-013，可控时钟、服务端事件与预留流水 | TASK-21 |
| AC-15 §10、11 | 新旧 Core × 清单/目录/离线包、模块禁用及升级 → 旧目录可用，签名与权限下限生效，前端模块无 host 调用 | V-15 U/N TC-ORCH-014，签名包、目录序列、拒绝日志 | TASK-23、26 |
| AC-16 §10 | 远端断线、来源不明 IM、外部 MCP 过期 → 状态待核实，不能接管内部操作、批准本人动作或跨资源 | V-16 U/N TC-ORCH-015，远端状态与通道审计 | TASK-24 |
| AC-17 §11 | 旧数据升级两次、还原、降版、卸载 → 无重复历史、无活动授权恢复、CLI 版本配对、外部 PATH 项保留 | V-17 U/N TC-ORCH-016，安装清单、迁移样本及回滚记录 | TASK-11、15、23、26 |
| AC-18 §5、7、10 | 42 项逐一声明支持级别，PTY 分帧、原生子任务、三模型竞速、断点移交、部分 checkpoint、手动 PR → 无重复调度，未知状态明示，未选树不误删 | V-18 U/B/N TC-ORCH-017，按子项拆用例，兼容表、Git 对照和 PR 证据 | TASK-20 |
| AC-19 §6.5、10 | 域操作切 tab、取消、代理故障、下载重启、插件停用 → 不串目标、不回退直连、取消停 I/O，续传失败明确重启，禁用动作无法发现或执行 | V-19 U/B/N TC-ORCH-018，逐域拆用例，目标记录、网络轨迹与残留清单 | TASK-17、22 |

### 3.1 基线、用例与证据

先在实现 PR 的基线读取并执行相应现有用例，再记录预期变化。不要将已有用例的范围扩大解释为已覆盖新品。

| 现有 case / 功能 | 有意变化与保留断言 | 验证衔接 |
|---|---|---|
| `TC-WS-011-agents-worktree-orchestrator-and-global-search` / F-WS-6 | 占位提示变为真实入口。保留全局搜索、工作区和其他入口的可用性 | V-08、09，修改原用例对应步骤并补新流程 |
| `TC-TAO-HOME-027-native-coding-agent-handoff` | 保留既有 ACP handoff 目标与会话选择，不因编排默认值扩权 | V-03、12，原生复核历史路径 |
| `TC-AI-869-01-approval-window-routing-browser`、`TC-AI-869-02-detached-window-approval-native`、`TC-AI-869-03-closed-owner-fallback-native`、`TC-AI-869-04-pending-owner-reattach-native` | 原审批归属、并回与关闭恢复不退化，额外覆盖过期、撤销和新主体 | V-07，保留旧 chat 与新入口两套结果 |
| `TC-MOBILE-003-headless-no-display` | 现有 Linux 无显示启动。新增验证调度、连接与静默退出，另建 Windows、macOS 支持证据 | V-01、13，手机使用真实配对与授权会话 |

- 实现 PR 同步 [cases](../../qa-ui-auto-tests/cases/)、[policy](../../qa-ui-auto-tests/ci/policy.yaml)、[dependencies](../../qa-ui-auto-tests/ci/dependencies.yaml)、[feature-list](../../qa-ui-auto-tests/feature-list.md) 和 testid catalog。新增功能 ID 拟用 F-ORCH，核对既有 F-WS-6、F-AI-2.4、F-MOBILE-1 和 F1.11 影响。补稳定 id、covers、fixtures、modes、前置能力及清扫步骤。
- 桌面用例在 `ui_standard` 把详细设计 §9.2 的规则映射到每个观察步骤。原生真实 IPC、OS 键盘、IME、分离窗口、Vault、文件与签名各自采证。stub 只证明 renderer，协议回放只证明解析与排序。测试凭据、日志和截图禁止真实秘密。
- 三端均在隔离的 `com.taomni.app.qa`、一次性 profile 和无秘密示例仓库执行。同一环境串行。Windows 核对 NSIS、控制台、管道登录主体、文件锁和 Ctrl+Enter。macOS 核对两架构、签名与系统菜单、红绿灯、⌘Enter、输入法。Linux 核对无 DISPLAY 的 headless、UDS 权限、X11/Wayland、AppImage 和终端 Ctrl。每端均执行桌面、分离、并回、断线、停止、重启及旧版本恢复。
- 走查顺序为打开首页 → 新建 Run → 等待三 Task → 查看右栏 → 切窄窗打开运行详情 → 分离后回答和审批 → 变更目标拒绝旧预览 → 复核新预览 → 标注发回 → 查看用量 → 中断再接续。保存每次决议主体、原目标和效果数量。收尾核对进程、端口、临时目录、租约及测试服务端资源。未核实目录保留隔离标识。
- 性能以基线同机同仓库的 1/3/5 worker 比较，记录启动、首条状态、问题送达、批准到执行、恢复耗时 p50/p95、CPU/RSS、磁盘和 WAL 峰值。先量化再定阈值。不得以无样本或遗漏失败运行作基准。

### 3.2 检查命令与发行

未来产品实现迭代只跑对应单元、静态及构建检查。命令示例使用 Node 22、pnpm 10、Rust 1.94+。拟新增文件及 filter 就绪后核对匹配数。改动尚未提交时另查工作区，开发契约检查只比较已提交差异。运行目录为仓库根。

```bash
pnpm exec vitest run src/components/agents
(cd src-tauri && cargo test --lib orchestration && cargo test --lib usage)
(cd src-tauri && cargo fmt -- --check)
pnpm test:tools
pnpm check:refactor
pnpm build
git diff --check
git status --short
export PYTHONPATH=.agents/skills/qa-ui-auto/scripts
python .agents/skills/qa-ui-auto/scripts/qa_ui_auto/dev_contract.py --base origin/main --head HEAD
python -m qa_ui_auto.audit --gate
python -m qa_ui_auto.ci plan --scope selected --case-ids TC-ORCH-002,TC-ORCH-009 --native-release
```

实际 PR 基线替换 `origin/main`。涉及模块 renderer 单独用对应 production Vite 配置构建。`cargo test --test integration orchestration` 从 `src-tauri/` 在 CI 运行。产品验收按 [GitHub QA 工作流](../../qa-ui-auto-tests/ci/README.md) 执行对应 ID，完整 `ui-contract` 和 `crash-regression` 在 browser/native 同步覆盖。§1 的 `exact_cases=true` 不自动补两套套件。PR 不含 signed-* 及其依赖时，匹配源码的 trusted selected 使用明确 case_ids、`modes=browser,native`、`native_release=true` 补齐。实机、跨进程、升级与签名只在工作流执行。

每个 V 保存 source SHA、工作流、runner 镜像、平台、模式、case digest、二进制/包身份、provider/驱动版本、样本和原始证据链接。按 shard 对照 `selection.json`、`ci-summary.json`、`summary.json` 与 `runner_receipt.json`。区分通过、失败、跳过、未跑和能力缺失。失败保留原始记录，修复后取最新匹配结果。计划或静态检查不作为执行凭证。

涉及模块与发布时，按[模块化方案 §5.0 和 §13.4](../taomni-modular-split-design.md)逐门禁归档。

| 门禁 | 额外证据 |
|---|---|
| G1、G2、G3、G4 | macOS 固定 Core/host 身份、Gatekeeper、TCC；Windows Authenticode、Defender 开启实跑下载 host；Linux noexec 及可恢复错误。沿用主线公证与安装件签名政策 |
| G5 | 同 SHA `core-only` 和 `full` 跑 crash-regression，full native 提供 `first_release_run`。full 加 `case_ids=TC-RDPS-PERF-01-performance-budget` 和 `modular_rdp_p95=true`，记录实测 p95、130ms 上限、首帧、帧率、带宽及样本完整性 |
| G6、G7、G8 | 强退孤儿清理、热升级与回滚、签名和路径拒绝。禁用或卸载保留 data，永久删除需本人确认 |
| G9、G10、G11 | core-only 依赖闭包，RPC 不兼容、超时、重复和取消，profile 租约、还原静默、GUI/headless 与 re-exec 回归 |

单模块及批量发布保留其他条目和冻结 legacyUpgrade，递增目录序列，所有平台的包、签名和 SHA256SUMS 先于签名目录。Core-only 沿用已验证目录，独立模块包留在安装器外。模块、目录、更新签名均须验证，最后发布 latest.json。缺任一适用证据保持该项未关闭。
