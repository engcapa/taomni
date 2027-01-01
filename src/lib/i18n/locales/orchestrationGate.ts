export const gateEN = {
  gateTitle: "Task scheduling",
  gatePause: "Pause scheduling",
  gateAllow: "Allow scheduling",
  gateReady: "Task {taskId} has no dispatch yet. You can pause it before a worker takes it.",
  gateHeld: "Scheduling is paused for {taskId}. Only release this hold when the task may be scheduled.",
  gateReview: "Pause scheduling for task {taskId} in run {runId} at revision {taskRevision}? This affects only this task before its first dispatch. It does not stop running work.",
  gateRelease: "Release scheduling hold {gateId} on task {taskId} in run {runId} at revision {taskRevision}? A worker may start immediately. No operation is approved and no previous permission is restored.",
  gateWorking: "Checking the scheduling change and the latest task state.",
  gatePaused: "Scheduling paused for {taskId}. No running work was stopped.",
  gateReleased: "Scheduling hold released for {taskId}. Other dependencies and approvals still apply.",
  gateUnverified: "Could not verify the scheduling change. It may already have taken effect. Refresh the task before taking further action.",
  gateRefresh: "A scheduling change was submitted on this snapshot. Refresh to check the latest task state.",
};

export const gateZHCN: typeof gateEN = {
  gateTitle: "任务调度",
  gatePause: "暂停调度",
  gateAllow: "允许调度",
  gateReady: "任务 {taskId} 尚未派发。可以在执行者领取前暂停调度。",
  gateHeld: "任务 {taskId} 已暂停调度。确认可以安排执行后，再解除本次暂停。",
  gateReview: "确认暂停运行 {runId} 中任务 {taskId} 的调度？当前任务版本为 {taskRevision}。仅影响该任务的首次派发，不会停止正在执行的工作。",
  gateRelease: "确认解除运行 {runId} 中任务 {taskId} 的调度暂停 {gateId}？当前任务版本为 {taskRevision}。执行者可能立即开始工作。本次不批准任何操作，也不恢复旧权限。",
  gateWorking: "正在核对调度变更和任务的最新状态。",
  gatePaused: "任务 {taskId} 已暂停调度。未停止任何正在执行的工作。",
  gateReleased: "任务 {taskId} 已解除调度暂停。其他依赖和审批条件仍然有效。",
  gateUnverified: "无法核实调度变更，操作可能已生效。请先刷新任务再核对。",
  gateRefresh: "此快照已提交过调度变更。请刷新后核对最新任务状态。",
};
