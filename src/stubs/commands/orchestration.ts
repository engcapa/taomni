/**
 * Browser preview stub for `orchestration_request`, `orchestration_subscribe`, `orchestration_unsubscribe`.
 * Never ships in Tauri builds; mirrors the Rust `OrchestrationService` wire contract for browser QA.
 */

import type {
  OrchestrationApproval,
  OrchestrationQuestion,
  OrchestrationResponse,
  OrchestrationRun,
  OrchestrationSubscriptionSnapshot,
  OrchestrationTask,
} from "../../lib/orchestration/ipc";

interface StubState {
  generation: string;
  seq: number;
  maxConcurrentSlots: number;
  runs: OrchestrationRun[];
  tasks: OrchestrationTask[];
  approvals: OrchestrationApproval[];
  questions: OrchestrationQuestion[];
}

function createSeedState(): StubState {
  const now = Date.now();
  return {
    generation: "browser-stub-gen-1",
    seq: 12,
    maxConcurrentSlots: 3,
    runs: [
      {
        id: "run-billing-1",
        projectId: "billing-api",
        baseRef: "main",
        objective: "Fix payment callback idempotency",
        leadAgent: "Claude Code",
        policyVersion: "supervised.v1",
        state: "active",
        createdAtMs: now - 600_000,
      },
      {
        id: "run-checkout-2",
        projectId: "checkout",
        baseRef: "main",
        objective: "Investigate settlement latency",
        leadAgent: "Codex",
        policyVersion: "supervised.v1",
        state: "active",
        createdAtMs: now - 900_000,
      },
    ],
    tasks: [
      {
        id: "T-141",
        runId: "run-billing-1",
        title: "Fix duplicate payment callback ledger write",
        agentId: "Claude Code",
        branch: "task/fix-callback",
        state: "running",
        activeDispatchId: "disp-141",
        attemptCount: 1,
        retryFailureStreak: 0,
        revision: "1",
        createdAtMs: now - 120_000,
        updatedAtMs: now - 60_000,
        uiKind: "approve",
        summary: "Add regression test for duplicate callback, then guard ledger write with composite idempotency key.",
      },
      {
        id: "T-142",
        runId: "run-billing-1",
        title: "Confirm retry window duration",
        agentId: "Codex",
        branch: "task/retry-window",
        state: "waiting_input",
        activeDispatchId: "disp-142",
        attemptCount: 1,
        retryFailureStreak: 0,
        revision: "1",
        createdAtMs: now - 240_000,
        updatedAtMs: now - 180_000,
        uiKind: "ask",
        summary: "Should the retry cap stay at 24 hours or align with the gateway 72-hour window?",
      },
      {
        id: "T-143",
        runId: "run-billing-1",
        title: "Verify event consumer ordering",
        agentId: "ACP · Gemini",
        branch: "task/event-order",
        state: "running",
        activeDispatchId: "disp-143",
        attemptCount: 1,
        retryFailureStreak: 0,
        revision: "1",
        createdAtMs: now - 30_000,
        updatedAtMs: now - 10_000,
        uiKind: "work",
        summary: "Checking queue partition ordering and idempotency key scope.",
      },
      {
        id: "T-145",
        runId: "run-checkout-2",
        title: "Verify sanitized diagnostic handoff summary",
        agentId: "Local Analyzer",
        branch: "task/diagnose",
        state: "waiting_input",
        activeDispatchId: "disp-145",
        attemptCount: 1,
        retryFailureStreak: 0,
        revision: "1",
        createdAtMs: now - 360_000,
        updatedAtMs: now - 300_000,
        uiKind: "handoff",
        summary: "Read-only production analysis complete. Raw rows, logs, and credentials stay local.",
      },
      {
        id: "T-146",
        runId: "run-checkout-2",
        title: "Reconcile external release outcome",
        agentId: "Claude Code",
        branch: "task/release",
        state: "failed",
        activeDispatchId: "disp-146",
        attemptCount: 1,
        retryFailureStreak: 1,
        failureReason: "EFFECT_UNKNOWN",
        revision: "1",
        createdAtMs: now - 540_000,
        updatedAtMs: now - 480_000,
        uiKind: "unknown",
        summary: "Connection dropped after release request was dispatched. Old grant revoked; process exit and remote result need verification.",
      },
    ],
    approvals: [
      {
        id: "appr-141",
        runId: "run-billing-1",
        taskId: "T-141",
        dispatchId: "disp-141",
        targetId: "src/payments/callback.ts",
        revision: "1",
        state: "open",
        personOnly: true,
        ownerLabel: "main",
        ownerRevision: 1,
        expiresAtMs: now + 600_000,
        preview: {
          target: "src/payments/callback.ts",
          branch: "task/fix-callback",
          summary: "+4 -1 lines (idempotency guard)",
        },
        previewHash: "stub-hash-141-v1",
        createdAtMs: now - 60_000,
      },
    ],
    questions: [
      {
        id: "q-142",
        dispatchId: "disp-142",
        taskId: "T-142",
        body: "Should the retry cap stay at 24 hours or align with the gateway 72-hour window?",
        allowedResponders: ["human", "coordinator"],
        status: "open",
        revision: "1",
        createdAtMs: now - 180_000,
      },
    ],
  };
}

let state: StubState = createSeedState();

export function resetOrchestrationStub(): void {
  state = createSeedState();
}

export async function invokeOrchestration<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  if (cmd === "orchestration_subscribe") {
    const activeSlots = state.tasks.filter((t) => t.state === "running").length;
    const snapshot: OrchestrationSubscriptionSnapshot = {
      subscriptionId: `sub-browser-${Date.now()}`,
      generation: state.generation,
      watermarkSeq: String(state.seq),
      runs: state.runs.slice(),
      tasks: state.tasks.slice(),
      approvals: state.approvals.slice(),
      questions: state.questions.slice(),
      settings: {
        maxConcurrentSlots: state.maxConcurrentSlots,
        activeSlots,
      },
    };
    return snapshot as unknown as T;
  }
  if (cmd === "orchestration_unsubscribe") {
    return true as unknown as T;
  }
  if (cmd === "orchestration_request") {
    const req = (args.request ?? {}) as {
      requestId?: string;
      command?: string;
      params?: Record<string, unknown>;
    };
    const requestId = req.requestId ?? "stub-req";
    const command = req.command ?? "";
    const params = req.params ?? {};
    state.seq += 1;
    const now = Date.now();

    if (command === "run.create") {
      const runId = `run-${state.seq}`;
      const run: OrchestrationRun = {
        id: runId,
        projectId: String(params.projectId ?? "workspace"),
        baseRef: String(params.baseRef ?? "main"),
        objective: String(params.objective ?? ""),
        leadAgent: String(params.leadAgent ?? "Claude Code"),
        policyVersion: String(params.policyRef ?? "supervised.v1"),
        state: "active",
        createdAtMs: now,
      };
      state.runs.unshift(run);
      const resp: OrchestrationResponse = {
        ok: true,
        requestId,
        seq: String(state.seq),
        result: { runId, resolvedBase: run.baseRef, state: "active" },
      };
      return resp as unknown as T;
    }

    if (command === "task.create") {
      const taskId = `T-${140 + state.tasks.length + 1}`;
      const deps = Array.isArray(params.dependsOn) ? params.dependsOn : [];
      const task: OrchestrationTask = {
        id: taskId,
        runId: String(params.runId ?? ""),
        title: String(params.title ?? "Untitled task"),
        agentId: String(params.agentId ?? "Claude Code"),
        branch: String(params.branch ?? `task/${taskId.toLowerCase()}`),
        state: deps.length > 0 ? "pending" : "ready",
        attemptCount: 0,
        retryFailureStreak: 0,
        revision: "1",
        createdAtMs: now,
        updatedAtMs: now,
        uiKind: deps.length > 0 ? "dependency" : "work",
      };
      state.tasks.unshift(task);
      const resp: OrchestrationResponse = {
        ok: true,
        requestId,
        seq: String(state.seq),
        result: { taskId, state: task.state },
      };
      return resp as unknown as T;
    }

    if (command === "approval.decide") {
      const approvalId = String(params.approvalId ?? "");
      const decision = String(params.decision ?? "deny");
      const item = state.approvals.find((a) => a.id === approvalId);
      if (!item || item.state !== "open") {
        return {
          ok: false,
          requestId,
          error: { code: "CONFLICT", retryable: false, messageKey: "orch.error.approvalNotOpen" },
        } as unknown as T;
      }
      item.state = decision === "allow" ? "allowed" : "denied";
      item.decision = decision;
      const task = state.tasks.find((t) => t.id === item.taskId);
      if (task) {
        task.uiKind = decision === "allow" ? "work" : "unknown";
        task.state = decision === "allow" ? "running" : "failed";
      }
      return {
        ok: true,
        requestId,
        seq: String(state.seq),
        result: { approvalId, state: item.state },
      } as unknown as T;
    }

    if (command === "question.answer") {
      const qid = String(params.questionId ?? "");
      const body = String(params.body ?? "");
      const q = state.questions.find((item) => item.id === qid);
      if (q) {
        q.status = "answered";
        q.answerBody = body;
        const task = state.tasks.find((t) => t.activeDispatchId === q.dispatchId);
        if (task) {
          task.state = "running";
          task.uiKind = "work";
        }
      }
      return {
        ok: true,
        requestId,
        seq: String(state.seq),
        result: { questionId: qid, state: "answered", wake: "queued" },
      } as unknown as T;
    }

    if (command === "settings.update") {
      const slots = Math.max(1, Math.min(16, Number(params.maxConcurrentSlots ?? 3)));
      state.maxConcurrentSlots = slots;
      return {
        ok: true,
        requestId,
        seq: String(state.seq),
        result: { maxConcurrentSlots: slots },
      } as unknown as T;
    }

    return {
      ok: true,
      requestId,
      seq: String(state.seq),
      result: {},
    } as unknown as T;
  }
  throw new Error(`Unhandled orchestration stub command: ${cmd}`);
}
