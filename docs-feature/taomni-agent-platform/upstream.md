# 从 Orca 与 T3 Code 到 Taomni 的源码与行为对照

> v1.2 · [架构方案](../taomni-agent-platform-design.md) · [详细设计](../taomni-agent-platform-detailed-design.md) · [任务及验收](delivery.md) · [原型](prototype.html)
>
> 采用 [Orca bdbfa462](https://github.com/stablyai/orca/tree/bdbfa4628e232be28b57bafa21fe482090d0abd9) 与 [T3 Code 8622c8c8](https://github.com/pingdotgg/t3code/tree/8622c8c80d58eb5af641dda002e712259edccf6e) 源码快照。各链接指向该版的具体实现或测试。以下来自静态阅读。复核时区分上游已写出的测试、Taomni 拟实现的行为和已执行证据。当前没有上游运行或跨项目等价性结论。

## 1. 以真实调用链组织设计

| 用户动作 | 优先参考的源码链 | Taomni 对应实现与差异 |
|---|---|---|
| 让协调者分三项工作 | Orca 派发、结算、邮箱 O1–O4，加 T3 启动限流与父子消息 T1–T2 | Task/Dispatch 是唯一运行事实。协调 CLI 和后续 delegate_task 均提交相同命令，父任务释放前台槽仍可收消息 |
| 等问题或审批 | Orca ask 早返回 O3、未证实进程 O5、T3 移动审批 T9 | 业务问题和 provider RPC 分流。先验证绑定、响应能力、控制端，再显示动作 |
| 监督与评审 | Orca Activity Inbox、Diff 注释、手机 setup O6–O8 | 单收件箱、上下文右栏、不可变评审快照。应用前复核授权，修改后复核锚点 |
| 跨模型继续工作 | T3 原生子线程、上下文构造与投递、回退准入 T3–T5 | 投影与委派分开。上下文单独授权，实际写入前持久化，恢复默认新工作树 |
| 算费用与控预算 | T3 Drivers → usageAggregation → usagePricing → usageMerge / usageLimits，见 T6–T8 | Rust 按请求对账，可复用规则和输入输出样例，额外区分已知成本、订阅和不可计量项 |
| PR 与无人值守作业 | T3 pullRequestWatch 纯判断和 Reactor 副作用、webhook 校验与去重 T10–T11 | 独立 Rust reducer 和后台作业，复用批准与效果账本。仓库内容不能授予权限 |

## 2. Orca 实现到编排契约

### O1 · 派发前导与开始不明 · TASK-05、09 / V-02、03

[coordinator-task-dispatch](https://github.com/stablyai/orca/blob/bdbfa4628e232be28b57bafa21fe482090d0abd9/src/main/runtime/orchestration/coordinator/dispatch/coordinator-task-dispatch.ts#L104-L175) 组装 taskId、dispatchId、嵌套限制和已解决 Gate，Windows 支持 brief pointer。发送后若提示已送入但无法证实开始，返回 `dispatched-unobserved`。[skill](https://github.com/stablyai/orca/blob/bdbfa4628e232be28b57bafa21fe482090d0abd9/skills/orchestration/SKILL.md) 指向与工具同版本的技能说明，并提示变更先查是否生效。

Taomni 保存 `briefRef,briefRevision,operationId,submission`，后者区分 prepared、sent_unobserved、accepted、confirmed_not_sent。长正文由授权端点读取，受权字段结构化呈现。禁止靠提示词授权或在 shell 遇拒后自动提权。只有确认未送达才重新排队。已送达但未观测时保留 attempt，查会话或收有效回传，禁止二次发送、释放槽或计为启动失败。

### O2 · 任务与尝试的原子结算 · TASK-05、08 / V-02、05

[attempt-task-settlement](https://github.com/stablyai/orca/blob/bdbfa4628e232be28b57bafa21fe482090d0abd9/src/main/runtime/orchestration/db/dispatch-context/attempt-task-settlement.ts#L15-L78) 将 Task 结算与依赖提升组合，查找并存尝试。[db-task-dispatch-races.test](https://github.com/stablyai/orca/blob/bdbfa4628e232be28b57bafa21fe482090d0abd9/src/main/runtime/orchestration/db/dispatch-context/db-task-dispatch-races.test.ts#L64-L180) 覆盖写保留、重排失败回滚、迟到失败与已完成结果冲突。

采用同一写事务保护“读当前尝试 → 迁移 → 更新依赖 → 写事件”。Taomni 在报告受理后增加停止与效果核实阶段。允许反复读取原回执。前次尝试迟来的成功不能结算新尝试，即便两次 outcome 相同。测试注入依赖更新失败，期望 Task、Dispatch、事件和幂等回执全部回滚。

### O3 · 提问与回传 · TASK-02、05、06 / V-02、04

[ask](https://github.com/stablyai/orca/blob/bdbfa4628e232be28b57bafa21fe482090d0abd9/src/main/runtime/rpc/methods/orchestration/messaging/ask-methods.ts#L143-L202) 按 Run 和报告邮箱校验问题去向，只有工作中、非 resume、`wait === false` 走早返回。[question-handler](https://github.com/stablyai/orca/blob/bdbfa4628e232be28b57bafa21fe482090d0abd9/src/cli/orchestration/messages/question-handler.ts#L130-L177) 超时继续已有问题。[question-reconcile.invariant.test](https://github.com/stablyai/orca/blob/bdbfa4628e232be28b57bafa21fe482090d0abd9/src/main/runtime/orchestration/mailbox/questions/question-reconcile.invariant.test.ts#L1-L55) 用独立世界模型与随机事件顺序验证协调逻辑。

采用稳定 questionId 与归属校验。工作中可问，已结算不再发起新问题。超时只升级通知。状态测试生成“父忙、提前回答、子取消、旧答复、重连”排列，固定 seed 并最小化失败序列。比较待答数、可投递主体、wake 数和槽占用。不存在“早返回即可向同一 stdin 继续写”的推论。

### O4 · 邮箱与消费代次 · TASK-05、06 / V-02、05

[mailbox-delivery-finalization](https://github.com/stablyai/orca/blob/bdbfa4628e232be28b57bafa21fe482090d0abd9/src/main/runtime/orchestration/db/messages/mailbox-delivery-finalization.ts#L15-L90) 在 take 事务内检查 Run、mailbox、consumer generation、fence 与消息有序子集，最终标记已读和确认。Taomni 保留代次和成员复核，将读取租约与业务处理后 ack 拆开。批次由单条 deliveryId 组合。切换接管者后，旧消费者的 ack 即使包含有效消息 ID 也不得消费新租约。过期重投不重做外部写。

### O5 · 存活与放弃 · TASK-08、09、20 / V-03、05

[session-worker-liveness](https://github.com/stablyai/orca/blob/bdbfa4628e232be28b57bafa21fe482090d0abd9/src/main/runtime/orchestration/workers/lifecycle/session-worker-liveness.ts#L135-L185) 分开 live、exited、unverifiable，退出又区分可恢复与已回收。[worker-dispatch-abandon](https://github.com/stablyai/orca/blob/bdbfa4628e232be28b57bafa21fe482090d0abd9/src/main/runtime/orchestration/db/worker-dispatch/worker-dispatch-abandon.ts#L39-L94) 撤权、关闭问题、保留原终端资源。Taomni 将用户所有终端和受管进程分开。受管进程撤权后还需请求停止、隔离目录、核对外部效果。保留窗口仅可看日志，不延续原授权。不可核实时保持资源占用告警。

### O6 · 收件箱投影 · TASK-12 / V-08

[activity-inbox-filters](https://github.com/stablyai/orca/blob/bdbfa4628e232be28b57bafa21fe482090d0abd9/src/renderer/src/components/activity/inbox/activity-inbox-filters.ts#L16-L94) 按 attention、todo、ask、已完成与检索词组合过滤，保留已读但还在查看的行。[activity-inbox-filters.test](https://github.com/stablyai/orca/blob/bdbfa4628e232be28b57bafa21fe482090d0abd9/src/renderer/src/components/activity/inbox/activity-inbox-filters.test.ts#L87-L176) 包含 NFC/NFD 工作树名。Taomni 按授权投影搜索项目、任务号、Agent、分支和 Run，不索引未授权提示正文。待审批/回答优先于普通进度。受阻与待核实保持可见。审批后保留当前结果，不把下一单自动替换到同一按钮下。用户主动改变筛选时取消隐含选择，无结果显示清除筛选入口。

### O7 · 评审快照 · TASK-13 / V-09

[diff-comment-schema](https://github.com/stablyai/orca/blob/bdbfa4628e232be28b57bafa21fe482090d0abd9/src/shared/file-review/diff-comment-schema.ts#L24-L58) 包含 worktreeId、startLine、lineNumber、oldPath、diffIdentity 与发送快照，side 限 modified。[diff-comment-draft-remap](https://github.com/stablyai/orca/blob/bdbfa4628e232be28b57bafa21fe482090d0abd9/src/renderer/src/components/diff-comments/diff-comment-draft-remap.ts#L4-L57) 用公共前后缀和行数差移动草稿，覆盖变化范围时限位。[diff-comment-draft-remap.test](https://github.com/stablyai/orca/blob/bdbfa4628e232be28b57bafa21fe482090d0abd9/src/renderer/src/components/diff-comments/diff-comment-draft-remap.test.ts#L7-L51) 覆盖重复行。

Taomni 采用前后缀做候选，再核对两侧 blob、上下文和整段范围。区分 base 与 modified，文件级用明确枚举。可以保留草稿滚动位置，禁止把限位后的行自动认作已发送标注的新锚点。r1 第 43–44 行遇 r2 内容修改应标过时，保留 r1 文本供核对。完全相同行块有两个候选时也要求手工确认。

### O8 · 移动工作树与可信 setup · TASK-08、19 / V-09、13

[created-worktree-setup-review](https://github.com/stablyai/orca/blob/bdbfa4628e232be28b57bafa21fe482090d0abd9/mobile/src/new-workspace/creation/created-worktree-setup-review.ts#L18-L92) 在建出分支内容变化时读取 `setupTrustMismatch`，比较哈希，检查主机能力后按批准版本重试。Taomni 分开“目录已建”和“setup 已运行”，二次变化继续拒绝。未验证主机仅提供查看目录和跳过。批准内容还绑定实际执行身份、环境、根与 commit，禁止把仓库自述当受信策略。

### O9 · Agent 目录与 PTY · TASK-20 / V-03、18

对照 [primary](https://github.com/stablyai/orca/blob/bdbfa4628e232be28b57bafa21fe482090d0abd9/src/renderer/src/lib/agent-catalog/agent-catalog-entries-primary.ts) 与 [secondary](https://github.com/stablyai/orca/blob/bdbfa4628e232be28b57bafa21fe482090d0abd9/src/renderer/src/lib/agent-catalog/agent-catalog-entries-secondary.ts)。两份列表各有 22、25 个 ID，42 是本产品选择的数量。维护清单列出上游 ID、平台、启动模板、所需能力、版本、Tier 和证据时间。[agent-status-osc](https://github.com/stablyai/orca/blob/bdbfa4628e232be28b57bafa21fe482090d0abd9/src/shared/agent-status/transport/agent-status-osc.ts#L33-L117) 处理分块终止符和前次未完成片段。复用增量解析思路，限制缓冲长度，畸形帧保留普通终端内容。标记只供 UI 提示，不认作审批、身份、可靠 idle 或真实退出。

## 3. T3 Code 实现到工作流

### T1 · 启动许可与公平性 · TASK-05、21 / V-02、14

[DelegateLaunches](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/orchestration-v2/DelegateLaunches.ts#L28-L31) 分开近期请求样本与启动许可，[DelegateLaunches](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/orchestration-v2/DelegateLaunches.ts#L327-L347) 从每个父线程选择队首，对重试保留顺序，跳过受限模型和等待中的 checkout。Taomni 将启动节流、前台执行槽、实际进程配额和资金预留分别建模。先做按 Run 轮转和同 Run FIFO。冷却到期仍回原队列，禁止换账号。验证长队列不饿死其他 Run，busy parent 不长期持有启动许可。

### T2 · 子任务提问和原生子线程 · TASK-05、20、21 / V-02、18

[DelegatedTaskQuestionReactor](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/orchestration-v2/DelegatedTaskQuestionReactor.ts#L191-L273) 按父线程串行处理问题与取消，避免阻塞式委派已交付的问题重复唤醒。[subagentProjection](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/packages/provider-core/src/server/subagentProjection.ts#L343-L434) 按 turn item 顺序读结果，结果发布后直到父线程跟进仍可能有未完成工作。

Taomni 以父级 mailbox + 唤醒代次串行消费，按 questionId 去重，取消时删除待投递唤醒并保留审计。`origin=provider_native` 的子线程仅投影，不分配新 Dispatch、预算或授权。相同时间戳以源序列决定顺序。`origin=taomni` 子任务必须通过调度器。父级结算检查未完成子任务和未处理回传。

### T3 · Portable handoff · TASK-18、20 / V-12、18

[ContextHandoffService](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/orchestration-v2/ContextHandoffService.ts#L126-L209) 处理可见运行和历史。[ContextHandoffBudget.test](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/orchestration-v2/ContextHandoffBudget.test.ts#L248-L445) 覆盖近期命令结果、超大多语条目、初始约束、转义和 UTF-8 大小。[ContextHandoffDelivery](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/orchestration-v2/ContextHandoffDelivery.ts#L139-L195) 记录 selected/omitted、pending/injected/inline 和原生线程。原生投递处在 pending 时再次投递报不确定。

采用 `handoffId,sourceRevision,targetThread,allowedItemIds,omittedRanges,budget,delivery`，按目标先筛授权、再算预算，按条目裁剪。原始推理、凭据和不允许的工具输出不参与。新线程插入前写意图，确认后才结转。结果不明不得自动换 inline。移交引用只供接收方申请受控续读，不继承权限。测试包含中文、emoji、超预算附件和崩溃重连。

### T4 · Checkpoint 捕获 · TASK-20 / V-18

[CheckpointStore](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/checkpointing/CheckpointStore.ts#L127-L180) 处理项目和仓库解析。[checkpointCaptureIndex](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/vcs/checkpointCaptureIndex.ts#L737-L805) 检测转换规则变化、按 tree 保存索引及配套元数据。首期采用独立临时 index 和隐藏 ref，逐次重建。先测大仓库耗时，再评估索引缓存。任何缓存须绑定 worktree、转换规则、索引和 tree。缓存不可用只影响性能，不能影响用户真实 index。

### T5 · Checkpoint 恢复 · TASK-20 / V-18

[CheckpointRestoreSafety](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/orchestration-v2/CheckpointRestoreSafety.ts#L17-L52) 要求准入与 rollback 复查。[CheckpointRestoreSafety](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/orchestration-v2/CheckpointRestoreSafety.ts#L159-L218) 查原始后台活动和祖先线程，failed 也可能仍写入。[CheckpointRestoreSafety.test](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/orchestration-v2/CheckpointRestoreSafety.test.ts#L522-L590) 覆盖软链接指向同一路径和归档线程。Taomni 比较真实根、工作树占用、待核实进程和外部操作。失败、共享、partial 或新修改均禁止原地覆盖。保留对话回退与文件恢复的独立选择，展示各自结果。

### T6 · 解析与对账 · TASK-14 / V-10

- [claudeUsage](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/provider/Drivers/claudeUsage.ts#L43-L126) 按 message/request 构造键并单列 advisor。[claudeUsage.test](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/provider/Drivers/claudeUsage.test.ts#L45-L160) 断言多个内容块、额外模型和一小时缓存。[usageAggregation](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/usage/usageAggregation.ts#L394-L433) 合并副本按通道取最大，[usageAggregation.test](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/usage/usageAggregation.test.ts#L96-L158) 验证首次桶与时区。Taomni 仅对同一请求的累计副本取最大，增量先按事件 ID 去重，再累加。advisor 单列计量类别。
- [codexUsage](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/provider/Drivers/codexUsage.ts#L262-L314) 处理 response_id、延迟归属、累计基线和 last。[codexUsage.test](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/provider/Drivers/codexUsage.test.ts#L232-L380) 含续接、压缩、重置与 fork 历史。Taomni 存储游标和解析状态，不能只保存文件偏移。复制历史不归新工作树。已出现请求明细时，累计数只用于核对该覆盖区间。
- Taomni 增加 profile、执行映射和来源质量。无法唯一归属时保留账户已知总量，Task 显示未分配。若账号也不明则隔离未知来源。

### T7 · 价表与缺值 · TASK-14 / V-10

[usagePricing](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/usage/usagePricing.ts#L517-L564) 分拆缓存写、读取、输出，推理已计入输出。[usagePricing.test](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/usage/usagePricing.test.ts#L36-L103) 测试未公布读价、自定义价、负数及真实零值。Taomni 展示估算与报告两列。估算优先用户覆盖，再用版本价表。已知输入价但缓存读写缺价时按输入价估算并标回退，cache savings 未知。1h 子集不得超过总写入。负报告无效，真实 0 保留。未定价模型不填零。

### T8 · 跨环境与限额 · TASK-14、21 / V-10、14

[usageMerge](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/packages/shared/src/usageMerge.ts#L155-L187) 将 legacy key 与 physicalSourceId 做等价合并，可识别 Windows/WSL 的同一物理目录。[usageLimits.test](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/packages/shared/src/usageLimits.test.ts#L222-L267) 与 [usageLimits.test](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/packages/shared/src/usageLimits.test.ts#L457-L535) 覆盖窗口进度、重复账号和同邮箱不同 workspace。Taomni 只在已确认的同一账号和来源集合内合并，展示层不用物理路径当公开 ID。时长进度与已消耗百分比独立。未知身份不合并，不跨账号调度。

### T9 · 移动审批 · TASK-12、19 / V-07、13

[PendingApprovalCard](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/mobile/src/features/threads/PendingApprovalCard.tsx#L37-L96) 根据 responseCapability、正在回答的请求和可用选项绘制，过长详情标出隐藏长度并保留尾段。Taomni 先求服务端有效选项交集。没有可核验的动作时仅允许拒绝或刷新，高危内容被折叠必须可核对全量。默认不提供 session 级授权。多窗口和手机并发时以服务端首个有效决议为准。

### T10 · GitHub PR babysit · TASK-20、21 / V-14、18

[pullRequestWatch](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/orchestration-v2/pullRequestWatch.ts#L390-L430) 计算 head、评论和进展，只有纯评论消耗连续计数。[PullRequestWatchReactor](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/orchestration-v2/PullRequestWatchReactor.ts#L84-L96) 与 [PullRequestWatchReactor](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/orchestration-v2/PullRequestWatchReactor.ts#L1233-L1248) 区分 30 秒 checks 与 2 分钟 sweep，读取失败阈值 8，游标失败另计。Taomni 将判定写成 `reduceWatch(previous,snapshot) → next,reason?,wake?,stop?`。网络、持久化和通知独立。限流优先。第十次纯评论后暂停，head 变化重置计数，旧 head 的迟到失败不能触发当前修复。游标异常单独回填，禁止重发已见事件。

### T11 · Webhook · TASK-21 / V-14

[webhookVerification](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/scheduledTasks/webhookVerification.ts#L24-L51) 校验原始字节及指定签名格式。[webhookDedupe](https://github.com/pingdotgg/t3code/blob/8622c8c80d58eb5af641dda002e712259edccf6e/apps/server/src/scheduledTasks/webhookDedupe.ts#L45-L113) 分开聚合窗口和立即触发。Taomni 先实现立即触发和稳定 delivery ID 去重，复用受维护的验签库，重放记录和触发意图同事务提交。缺少可验证来源及新鲜度的入口关闭。禁止用已解析再序列化的 JSON 替换签名输入。

## 4. 差异验证如何落地

先挑能暴露错误的输入，优先保留上游断言。表中的预期是 Taomni 设计值。每次变更记录来源符号、上游 SHA、输入、期望、实测、刻意差异与理由。协议数据和 UI 状态分开保存。若上游行为与权限、数据保密或桌面目标冲突，保留双份期望并注明差异。

| 向量 | 最短输入序列 | Taomni 必须断言 |
|---|---|---|
| O1/O2 | 已投递，未观测开始 → 当前结果到达 → 旧失败迟到 | 只一条启动意图、一次最终结算、一次依赖解锁 |
| O3/O4/T2 | 问 → 提前答 → 重连 → 旧代次 ack → idle → 取消 | 旧 ack 拒绝，新答复只保留一份，取消后无可执行 wake |
| O6/O7 | 组合字符分支名、已读但未答、重复行上方插入一行 | 正确检索与待处理计数，唯一映射移一行，重叠编辑显示过时 |
| T3/T5 | 注入后失联、相同线程 pending、归档子进程仍写 | 禁二次注入，禁原地恢复 |
| T6/T7 | 同键两份五通道为 (100,20,5,8,2)、(100,20,4,12,3) | 合并 (100,20,5,12,3)，合计 137，真实报告 0 与缺价不同 |
| T8/T10 | 五小时剩两小时、九次纯评论后 head 改变，再来一条评论 | 时间进度 60%，连续计数回到 1，无换号 |
| T9/T11 | 已离线许可、重复 webhook | 不显示可提交批准，触发只有一个 Run |

- **实现时**在隔离维护目录检出上述提交。先跑相应包自己的测试，再对可提取的纯函数或测试夹具导出最小 JSON。禁止在产品启动时加载上游工作区或运行其安装脚本。跨进程及真实 provider 仍按 GitHub 受信作业验证。
- **提交时**将必要的最小资产、MIT 全文、来源文件、变更记录和导出步骤放在主方案 §2.3 指定位置。TS 运行时依赖不进入 Rust 服务。未实际复制时只保留引用。断言同一结果的测试不从被测 Rust 实现反向生成。
- **升级时**按每个来源单独更新 SHA，列 diff、受影响编号、兼容矩阵、许可和回退版本。相同输入逐条比较。尚无来源端实测的样例标 `design_only`，禁止作为上游等价通过。
