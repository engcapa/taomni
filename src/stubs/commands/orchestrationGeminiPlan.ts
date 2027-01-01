// Preview-only renderer cases. No approval, cancellation or successful
// replacement is simulated by this browser entry point.
import type { OrchestrationSubscriptionSnapshot } from "../../lib/orchestration/ipc";

const taskId = "task-" + "a".repeat(32);
const runId = "run-" + "b".repeat(32);
const question = "Explain the public <b>release</b> in one sentence.";
let current: { subscriptionId: string; expiresAtMs: number; reads: number } | null = null;

export function subscribeGeminiPlan(snapshot: OrchestrationSubscriptionSnapshot) {
  current = { subscriptionId: snapshot.subscriptionId, expiresAtMs: Date.now() + 300_000, reads: 0 };
  snapshot.windowLabel = "main";
  snapshot.capabilities = ["run.plan", "run.approve", "model.review", "model.gemini", "model.geminiDialog", "model.geminiQuestionOnly"];
  snapshot.runs = [{
    id: runId, state: "active", leadAgent: "ACP · Gemini", projectId: "demo-safe", baseRef: "main",
    objective: question, policyVersion: "supervised.v1", createdAtMs: Date.now(),
  }];
  snapshot.tasks = [{
    id: taskId, runId, agentId: "ACP · Gemini", attemptCount: 0, retryFailureStreak: 0, slotHeld: false,
    revision: "1", state: "ready", planOnly: true, title: "Review this Gemini question", branch: "question-preview",
    requestedScope: ["worktree:read", "model.request"], createdAtMs: Date.now(), updatedAtMs: Date.now(), uiKind: "work",
  }];
  snapshot.approvals = [];
  snapshot.questions = [];
  snapshot.settings.activeSlots = 0;
}

export function geminiPlanPreview(request: Record<string, unknown> | undefined, generation: string) {
  const query = new URLSearchParams(location.search);
  const detail = request?.followup as Record<string, unknown> | undefined;
  if (!current || query.get("fleetFixture") !== "gemini-plan" || !request || request.generation !== generation
    || request.runId !== runId || request.taskId !== taskId || request.revision !== "1"
    || request.subscriptionId !== current.subscriptionId || Object.keys(request).length !== 6
    || detail?.action !== "review" || Object.keys(detail).length !== 1) throw new Error("Native plan writer required");
  const mode = query.get("projection");
  const target = { subscriptionId: current.subscriptionId, runId, taskId, revision: "1", generation };
  if (mode === "ordinary") return { ...target, status: "ordinary" };
  const data = { ...target, question, expiresAtMs: current.expiresAtMs, limitNano: "20000000",
    model: "gemini-example", provider: "google-gemini", accountAlias: "c".repeat(16) };
  if (mode === "single") return { ...data, status: "questionOnly",
    previousTaskId: "task-" + "d".repeat(32), previousRunId: "run-" + "e".repeat(32) };
  const changed = mode === "changed" && ++current.reads > 1;
  return { ...data, status: "paired", review: (changed ? "1" : "2").repeat(64),
    previousQuestionBytes: 27, previousAnswerBytes: 71, ...(mode === "wrong" ? { revision: "2" } : {}) };
}
