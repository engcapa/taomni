export const raceEN = {
  raceSelection: "Choose a race winner",
  raceContest: "Race · {raceId}",
  raceCandidate: "Completed task",
  raceNoChoice: "Choose a task to review",
  raceUnavailable: "Unavailable",
  raceBlocked: "No verified successful dispatch. Refresh after a contestant finishes.",
  selectWinner: "Select winner",
  raceWorking: "Checking the winner and the updated race. Please keep the tools open.",
  raceConfirm: "Confirm winner",
  raceReview: "Run {runId} · Race {raceId}\nTask {winnerTaskId} · Dispatch {expectedDispatchId}\nRecord this winner and close the race? Other existing worktrees are preserved. No merge or publication.",
  raceVerified: "Race {raceId} · Winner {winnerTaskId} · Dispatch {expectedDispatchId}\nPreserved worktrees · {count}. No merge or publication.",
  raceUnverified: "Could not verify the selection. It may already have taken effect. Refresh and check the race before taking further action.",
};

export const raceZHCN: typeof raceEN = {
  raceSelection: "选择竞速胜者",
  raceContest: "竞速 · {raceId}",
  raceCandidate: "已完成的任务",
  raceNoChoice: "请选择要核对的任务",
  raceUnavailable: "不可选",
  raceBlocked: "没有已核实的成功派发。请在参赛任务完成后刷新。",
  selectWinner: "选择胜者",
  raceWorking: "正在核对胜者和更新后的竞速记录，请保持工具窗口打开。",
  raceConfirm: "确认胜者",
  raceReview: "运行 {runId} · 竞速 {raceId}\n任务 {winnerTaskId} · 派发 {expectedDispatchId}\n确认记录此胜者并结束竞速？保留现有的其他工作树，不会合并或发布。",
  raceVerified: "竞速 {raceId} · 胜者 {winnerTaskId} · 派发 {expectedDispatchId}\n已保留的工作树 · {count}。未合并或发布。",
  raceUnverified: "无法核实选择结果，选择可能已经生效。请先刷新并核对竞速状态。",
};
