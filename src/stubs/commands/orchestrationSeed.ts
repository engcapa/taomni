import type {
  OrchestrationApproval,
  OrchestrationQuestion,
  OrchestrationRun,
  OrchestrationTask,
} from "../../lib/orchestration/ipc";

import type { StubHandoff } from "./orchestrationHandoff";

export interface StubState {
  fixtureApplied?: string;
  dbCancelRequested?: boolean;
  importStatusRead?: boolean;
  calendarRead?: boolean;
  streamRead?: number;
  copyPreview?: string;
  jobStopRequested?: boolean;
  generation: string;
  seq: number;
  maxConcurrentSlots: number;
  slotRevision?: number;
  slotConflictDone?: boolean;
  runs: OrchestrationRun[];
  tasks: OrchestrationTask[];
  approvals: OrchestrationApproval[];
  questions: OrchestrationQuestion[];
  handoffs: StubHandoff[];
  p3Switches: { sshEnvEnabled: boolean; imBotEnabled: boolean; externalMcpEnabled: boolean };
  savedPricingRoute: { proxyMode: string; proxyUrl?: string; endpointUrl?: string };
}

export function createSeedState(): StubState {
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
        requestedScope: ["worktree:read", "worktree:write"],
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
        handoffSource: true,
        requestedScope: ["db.describe_table"],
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
        handoffSource: true,
        requestedScope: [],
        usage: { input: 27300, cached: 12000, cacheWrite: 3800, output: 4800, nanoUsd: "640000000", observedAtMs: now },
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
      {
        id: "T-147",
        runId: "run-checkout-2",
        title: "Review checkout changes",
        agentId: "Codex",
        branch: "task/checkout-review",
        state: "ready",
        handoffTarget: true,
        requestedScope: ["worktree:read"],
        attemptCount: 0,
        retryFailureStreak: 0,
        revision: "1",
        createdAtMs: now - 540_000,
        updatedAtMs: now - 540_000,
        uiKind: "work",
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
          summary: "+2 −1 · idempotency guard",
          scope: "file.edit.once",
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
    handoffs: [],
    p3Switches: { sshEnvEnabled: false, imBotEnabled: false, externalMcpEnabled: false },
    savedPricingRoute: { proxyMode: "settings" },
  };
}
