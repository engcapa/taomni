export const delegateEN = {
  delegateStatusRequest: "Let this coordinator check the status and outcome of its own direct children. Task text and tool output stay private.",
  delegateStatusConfirm: "Allow {agent} to check only the child tasks it created in this dispatch, using each original creation key.",
  delegateRequest: "Let this agent coordinate read-only child tasks",
  delegateLimit: "Run budget (USD)",
  delegateTurn: "Reserve per turn (USD)",
  delegateHint: "The coordinator can create read-only tasks for the same agent through local MCP. Each child reserves the same amount. These reservations do not guarantee a provider charge limit.",
  delegateInvalid: "Enter positive USD amounts with up to nine decimal places. The budget must cover the coordinator and at least one child.",
  delegateReview: "Allow {agent} to delegate read-only work. Run budget USD {total}, reserve USD {turn} per turn.",
  delegateStale: "The delegation plan or its budget changed. Check the original plan before creating another.",
  delegateMissing: "The approval receipt could not be verified. Refresh the task before taking another action.",
  delegateStep: "Coordinate read-only analysis",
};

export const delegateZHCN: typeof delegateEN = {
  delegateStatusRequest: "允许协调者查询自己直接创建的子任务状态和结果类别。不会返回任务正文或工具输出。",
  delegateStatusConfirm: "允许 {agent} 使用每次创建时的原始标识，仅查询本次派发中自己直接创建的子任务。",
  delegateRequest: "允许此 Agent 协调只读子任务",
  delegateLimit: "运行预算（美元）",
  delegateTurn: "每回合预留（美元）",
  delegateHint: "协调者可通过本机 MCP 为同一 Agent 创建只读任务。每个子任务预留相同金额。预留不能保证服务商的最终收费上限。",
  delegateInvalid: "请填写正数金额，最多保留九位小数。预算至少要能覆盖协调任务和一个子任务。",
  delegateReview: "允许 {agent} 委派只读工作。运行预算为 {total} 美元，每回合预留 {turn} 美元。",
  delegateStale: "委派计划或预算已变更。请先核对原计划，再决定是否新建。",
  delegateMissing: "无法核实批准回执，请先刷新任务，再决定下一步操作。",
  delegateStep: "协调只读分析",
};
