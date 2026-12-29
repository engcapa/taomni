/**
 * Browser preview stub for `orchestration_request`, `orchestration_subscribe`, `orchestration_unsubscribe`.
 * Never ships in Tauri builds; mirrors the Rust `OrchestrationService` wire contract for browser QA.
 */

import type {
  OrchestrationApproval,
  OrchestrationQuestion,
  OrchestrationResponse,
  OrchestrationRun,
  OrchestrationTask,
} from "../../lib/orchestration/ipc";
import { directoryExample, importExample, resumeFixture, usageImportStatus } from "./orchestrationImport";
import { documentExampleReceipt, publicTextFixture } from "./orchestrationAcpDocument";
import { balanceFixture } from "./orchestrationBalance";
import { costFixture } from "./orchestrationCosts";
import { billingBatchFixture } from "./orchestrationBatch";
import { modelFilesFixture, resetModelFiles } from "./orchestrationModelFiles";
import { ocrFixture } from "./orchestrationOcr";
import { personalFixture } from "./orchestrationPersonal";
import { indexFixture } from "./orchestrationIndex";
import { checkpointFixture } from "./orchestrationCheckpoint";
import { artifactFixture } from "./orchestrationArtifacts";
import { undoExpiryFixture } from "./orchestrationExpiry";
import { workerFixture } from "./orchestrationWorker";
import { acpControlFixture, accountCommand, isolationFixture, streamFixture, ptyFixture } from "./orchestrationAccounts";
import { wslFixture } from "./orchestrationWsl";
import { prChecksFixture } from "./orchestrationPrChecks";
import { branchesFixture } from "./orchestrationBranches";
import { directoryFixture, subscriptionFixture, SAMPLE_DIFF_LINES } from "./orchestrationSubscription";
import { cliFixture, localReceiptFixture, resetCliFixture } from "./orchestrationCli";
import { retentionFixture, resetRetentionFixture } from "./orchestrationRetention";
import { handleP3StubCommand, resetP3StubState } from "./orchestrationP3";
import { calendarFixture, documentHistoryFixture, billingHistoryFixture, usagePricingFixture, usageSummaryFixture } from "./orchestrationUsage";
import { handleBudgetRenewalFixture, handleAutomationFixture, resetBudgetRenewalFixture } from "./orchestrationBudget";

interface StubHandoff {
  handoffId: string;
  sourceTaskId: string;
  targetThread: string;
  previewHash: string;
  deliveryState: "awaiting_confirmation" | "pending" | "injected";
}

interface StubState {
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
  runs: OrchestrationRun[];
  tasks: OrchestrationTask[];
  approvals: OrchestrationApproval[];
  questions: OrchestrationQuestion[];
  handoffs: StubHandoff[];
  p3Switches: { sshEnvEnabled: boolean; imBotEnabled: boolean; externalMcpEnabled: boolean };
  savedPricingRoute: { proxyMode: string; proxyUrl?: string; endpointUrl?: string };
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
        handoff: { recipient: "Codex · checkout", fields: ["operation", "durationBucket", "errorCategory"] },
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

let state: StubState = createSeedState();

export function resetOrchestrationStub(): void {
  state = createSeedState();
  resetP3StubState();
  resetBudgetRenewalFixture();
  resetRetentionFixture();
  resetCliFixture();
  resetModelFiles();
}

export async function invokeOrchestration<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  if (cmd === "orchestration_subscribe") {
    return subscriptionFixture(state, SAMPLE_DIFF_LINES) as T;
  }
  if (cmd === "orchestration_acp_background") return acpControlFixture(args, state.generation) as T;
  if (cmd === "orchestration_model_artifacts") return modelFilesFixture(args, state.generation) as T;
  if (cmd === "orchestration_local_ocr") return ocrFixture(args, state) as T;
  if (cmd === "orchestration_personal_mail") return personalFixture(args, state) as T;
  if (cmd === "orchestration_history_search") return indexFixture(args, state) as T;
  if (cmd === "orchestration_usage_import_directory") return directoryExample(args, state.generation) as T;
  if (cmd === "orchestration_usage_import_status") return usageImportStatus(args, state.generation, state) as T;
  if (cmd === "orchestration_artifact_retirement") return artifactFixture(args, state.generation) as T;
  if (cmd === "orchestration_document_expiry") return undoExpiryFixture(args, state.generation, state) as T;
  const worker = workerFixture(cmd, args, state);
  if (worker !== undefined) return worker as T;
  if (cmd === "orchestration_pty_review") return ptyFixture(args, state.generation) as T;
  if (cmd === "orchestration_model_review") return streamFixture(args, state.generation, state) as T;
  if (cmd === "orchestration_provider_accounts") return accountCommand(args, state.generation) as T;
  if (cmd === "orchestration_document_recover") throw new Error("Native recovery required");
  if (cmd === "orchestration_document_history") return documentHistoryFixture(args, state.generation) as T;
  if (cmd === "orchestration_acp_document") return publicTextFixture(args, state) as T;
  if (cmd === "orchestration_subscription_balance") return balanceFixture(args, state) as T;
  if (cmd === "orchestration_cost_report") return costFixture(args, state) as T;
  if (cmd === "orchestration_billing_batch") return billingBatchFixture(args, state) as T;
  if (cmd === "orchestration_billing_history") return billingHistoryFixture(args, state.generation, state) as T;
  if (cmd === "orchestration_cli_receipt") return localReceiptFixture(args) as T;
  if (cmd === "orchestration_cli") return cliFixture(args) as T;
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
    if (command === "pr.watch" && params.mode === "checks") return prChecksFixture(params, requestId) as T;
    const isolation = isolationFixture(command, requestId);
    if (isolation) return isolation as T;
    const automationFixture = handleAutomationFixture(command, params, requestId);
    if (automationFixture) return automationFixture as T;
    if (command === "trigger.list") {
      // No real automation jobs or external objects exist in browser preview.
      return { ok: true, requestId, seq: String(state.seq), result: { triggers: [] } } as T;
    }

    if (command === "run.plan") {
      const runId = `run-${state.seq}`;
      const objective = String(params.objective ?? "");
      const projectId = String(params.projectId ?? "workspace");
      const baseRef = String(params.baseRef ?? "main");
      const leadAgent = String(params.leadAgent ?? "Claude Code");
      state.runs.unshift({
        id: runId,
        projectId,
        baseRef,
        objective,
        leadAgent,
        policyVersion: "supervised.v1",
        state: "active",
        createdAtMs: now,
      });
      const taskId = `T-${1 + Math.max(140, ...state.tasks.map((task) => Number(task.id.slice(2)) || 140))}`;
      state.tasks.unshift({
        id: taskId,
        runId,
        title: `Analyze & scope: ${objective.slice(0, 48)}`,
        agentId: leadAgent,
        branch: `task/${taskId.toLowerCase()}`,
        requestedScope: Array.isArray(params.requestedScope) ? params.requestedScope.map(String) : ["worktree:read"],
        ...(params.delegateBudget ? { delegatePlan: {
          budget: params.delegateBudget as import("../../lib/orchestration/delegatePlan").DelegateBudget, review: "d".repeat(64),
        } } : {}),
        dependsOn: [],
        planOnly: true,
        state: "ready",
        attemptCount: 0,
        retryFailureStreak: 0,
        revision: "1",
        createdAtMs: now,
        updatedAtMs: now,
        uiKind: "work",
        summary: objective,
      });
      return {
        ok: true,
        requestId,
        seq: String(state.seq),
        result: { runId, taskId, continuedFrom: (params.continuationOf as { runId?: string } | undefined)?.runId },
      } as unknown as T;
    }

    if (command === "run.approve") {
      const runId = String(params.runId ?? "");
      const decision = String(params.decision ?? "approve");
      const run = state.runs.find((r) => r.id === runId);
      if (!run) {
        return {
          ok: false,
          requestId,
          error: { code: "NOT_FOUND", retryable: false, messageKey: "orch.error.runNotFound" },
        } as unknown as T;
      }
      const planned = state.tasks.filter((t) => t.runId === runId && t.planOnly);
      if (decision === "approve" && planned.some((task) => task.delegatePlan)) {
        return { ok: false, requestId, error: { code: "PREVIEW_STALE", messageKey: "orch.error.delegatePlanChanged" } } as T;
      }
      if (planned.length === 0) {
        return {
          ok: false,
          requestId,
          error: { code: "CONFLICT", retryable: false, messageKey: "orch.error.planAlreadyDecided" },
        } as unknown as T;
      }
      if (decision === "cancel") {
        for (const t of planned) {
          t.planOnly = false;
          t.state = "cancelled";
          t.retryBlocked = true;
          t.failureReason = "PLAN_CANCELLED_UNAPPROVED";
          t.uiKind = "done";
          t.revision = String(Number(t.revision) + 1);
        }
        run.state = "settled";
      } else {
        for (const t of planned) {
          if (Array.isArray(params.approvedScope)) {
            t.requestedScope = t.requestedScope?.filter((item) => (params.approvedScope as string[]).includes(item));
          }
          t.planOnly = false;
          t.revision = String(Number(t.revision) + 1);
        }
      }
      return {
        ok: true,
        requestId,
        seq: String(state.seq),
        result: { runId, decision, affectedTasks: planned.length,
          ...(decision === "approve" && Array.isArray(params.approvedScope) && params.approvedScope.includes("git.list_branches") ? { branchListApproved: true } : {}),
          ...(decision === "approve" && Array.isArray(params.approvedScope) && params.approvedScope.includes("fs.list") ? { directoryApproved: true } : {}),
          ...(await documentExampleReceipt(params.acpDocumentReview)) },
      } as unknown as T;
    }

    if (command === "remote.settings_get") {
      return {
        ok: true,
        requestId,
        seq: String(state.seq),
        result: { ...state.p3Switches },
      } as unknown as T;
    }

    if (command === "remote.settings_update") {
      if (typeof params.sshEnvEnabled === "boolean") state.p3Switches.sshEnvEnabled = params.sshEnvEnabled;
      if (typeof params.imBotEnabled === "boolean") state.p3Switches.imBotEnabled = params.imBotEnabled;
      if (typeof params.externalMcpEnabled === "boolean") state.p3Switches.externalMcpEnabled = params.externalMcpEnabled;
      return {
        ok: true,
        requestId,
        seq: String(state.seq),
        result: { ...state.p3Switches },
      } as unknown as T;
    }

    const p3Result = handleP3StubCommand(command, params, requestId, state.seq, state.p3Switches);
    if (p3Result) {
      return p3Result as unknown as T;
    }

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
      const taskId = `T-${1 + Math.max(140, ...state.tasks.map((task) => Number(task.id.slice(2))))}`;
      const deps = Array.isArray(params.dependsOn) ? params.dependsOn : [];
      const task: OrchestrationTask = {
        id: taskId,
        runId: String(params.runId ?? ""),
        title: String(params.title ?? "Untitled task"),
        agentId: String(params.agentId ?? "Claude Code"),
        branch: String(params.branch ?? `task/${taskId.toLowerCase()}`),
        dependsOn: deps.map(String),
        requestedScope: ["worktree:read"],
        state: deps.length > 0 ? "pending" : "ready",
        attemptCount: 0,
        retryFailureStreak: 0,
        revision: "1",
        createdAtMs: now,
        updatedAtMs: now,
        uiKind: deps.length > 0 ? "dependency" : "work",
      };
      const document = JSON.stringify({
        agent: task.agentId, branch: task.branch, run: task.runId, task: task.id, title: task.title,
      }, null, 2);
      task.review = {
        id: `plan-${task.id}`, path: "plan.json",
        lines: document.split("\n").map((text, index) => ({ line: index + 1, text, kind: "ctx" })),
      };
      const end = state.tasks.map((row) => row.runId).lastIndexOf(task.runId);
      state.tasks.splice(end + 1, 0, task);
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
      if (task && !state.approvals.some((a) => a.dispatchId === item.dispatchId && a.state === "open")) {
        task.uiKind = "work";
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

    if (command === "approval.transfer") {
      const approvalId = String(params.approvalId ?? "");
      const newOwnerLabel = String(params.newOwnerLabel ?? "main");
      const item = state.approvals.find((a) => a.id === approvalId);
      if (!item || item.state !== "open") {
        return {
          ok: false,
          requestId,
          error: { code: "CONFLICT", retryable: false, messageKey: "orch.error.approvalNotOpen" },
        } as unknown as T;
      }
      item.ownerLabel = newOwnerLabel;
      item.ownerRevision += 1;
      return {
        ok: true,
        requestId,
        seq: String(state.seq),
        result: { approvalId, ownerLabel: newOwnerLabel, ownerRevision: item.ownerRevision },
      } as unknown as T;
    }

    if (command === "review.viewed") {
      const snapshotId = String(params.snapshotId ?? "");
      const taskItem = state.tasks.find((t) => (t.review?.id ?? t.id) === snapshotId);
      if (taskItem) {
        const cur = taskItem.review ?? {
          id: taskItem.id,
          path: "src/payments/callback.ts",
          baseBlob: "blob-base-1",
          reviewedBlob: `blob-rev-${taskItem.id}`,
          viewed: false,
          lines: SAMPLE_DIFF_LINES,
        };
        taskItem.review = { ...cur, viewed: true };
      }
      return {
        ok: true,
        requestId,
        seq: String(state.seq),
        result: { snapshotId, viewed: true },
      } as unknown as T;
    }

    if (command === "usage.summary") {
      return {
        ok: true,
        requestId,
        seq: String(state.seq),
        result: params.timezoneName ? calendarFixture(params, state) : usageSummaryFixture(params),
      } as unknown as T;
    }

    if (command === "usage.scan") {
      if (importExample()) return resumeFixture(params, requestId) as T;
      return {
        ok: true,
        requestId,
        seq: String(state.seq),
        result: { filesScanned: 1, recordsUpserted: 2, cancelled: false },
      } as unknown as T;
    }

    if (command === "usage.scan_cancel") {
      // Preview has no file scanner. The immediate fixture result is already complete.
      return { ok: true, requestId, result: { cancelRequested: false } } as unknown as T;
    }

    if (command === "usage.pricing_refresh") {
      const proxyMode =
        typeof params.proxyMode === "string" && params.proxyMode.trim()
          ? params.proxyMode.trim()
          : params.directMode === true
            ? "direct"
            : state.savedPricingRoute.proxyMode;
      const proxyUrl =
        typeof params.proxyUrl === "string" && params.proxyUrl.trim()
          ? params.proxyUrl.trim()
          : proxyMode === "custom"
            ? state.savedPricingRoute.proxyUrl
            : undefined;
      const endpointUrl = params.endpointUrl === undefined
        ? state.savedPricingRoute.endpointUrl
        : typeof params.endpointUrl === "string" && params.endpointUrl.trim()
          ? params.endpointUrl.trim()
          : undefined;
      if (proxyMode === "custom" && !proxyUrl) {
        return {
          ok: false,
          requestId,
          error: { code: "INVALID_INPUT", retryable: false, messageKey: "orch.error.missingCustomProxyUrl" },
        } as unknown as T;
      }
      state.savedPricingRoute = { proxyMode, proxyUrl, endpointUrl };
      return {
        ok: true,
        requestId,
        seq: String(state.seq),
        result: {
          pricingVersion: usagePricingFixture() ? "qa-unverified-price" : "taomni-builtin-2026-12-25",
          modelCount: 4,
          proxyMode,
          directMode: proxyMode === "direct",
        },
      } as unknown as T;
    }

    if (command === "handoff.prepare") {
      const sourceTaskId = String(params.sourceTaskId ?? "");
      const targetThread = String(params.targetThread ?? "");
      if (!sourceTaskId || !targetThread) {
        return {
          ok: false,
          requestId,
          error: { code: "INVALID_INPUT", retryable: false, messageKey: "orch.error.missingField" },
        } as unknown as T;
      }
      const handoffId = `ho-stub-${state.seq}`;
      const previewHash = `sha256-stub-${sourceTaskId}-${targetThread}-${state.seq}`;
      state.handoffs.push({
        handoffId,
        sourceTaskId,
        targetThread,
        previewHash,
        deliveryState: "awaiting_confirmation",
      });
      return {
        ok: true,
        requestId,
        seq: String(state.seq),
        result: {
          handoffId,
          sourceTaskId,
          sourceRevision: Number(params.sourceRevision ?? 1),
          targetThread,
          previewHash,
          selectedItems: Array.isArray(params.items) ? params.items : [],
          omittedRanges: [],
          totalBytes: 128,
          budgetBytes: Number(params.budgetBytes ?? 16_384),
          deliveryState: "awaiting_confirmation",
        },
      } as unknown as T;
    }

    if (command === "handoff.confirm") {
      const handoffId = String(params.handoffId ?? "");
      const targetThread = String(params.targetThread ?? "");
      const previewHash = String(params.previewHash ?? "");
      const runId = String(params.runId ?? "");
      if (!handoffId || !targetThread || !previewHash || !runId) {
        return {
          ok: false,
          requestId,
          error: { code: "INVALID_INPUT", retryable: false, messageKey: "orch.error.missingField" },
        } as unknown as T;
      }
      const entry = state.handoffs.find((h) => h.handoffId === handoffId);
      if (!entry) {
        return {
          ok: false,
          requestId,
          error: { code: "NOT_FOUND", retryable: false, messageKey: "orch.error.handoffNotFound" },
        } as unknown as T;
      }
      if (entry.deliveryState !== "awaiting_confirmation") {
        return {
          ok: false,
          requestId,
          error: { code: "CONFLICT", retryable: false, messageKey: "orch.error.handoffAlreadyDelivered" },
        } as unknown as T;
      }
      if (entry.targetThread !== targetThread || entry.previewHash !== previewHash) {
        return {
          ok: false,
          requestId,
          error: { code: "PREVIEW_STALE", retryable: false, messageKey: "orch.error.previewStale" },
        } as unknown as T;
      }
      entry.deliveryState = "pending";
      const srcTask = state.tasks.find((row) => row.id === entry.sourceTaskId);
      if (srcTask) {
        srcTask.handoff = {
          handoffId: entry.handoffId,
          recipient: entry.targetThread,
          deliveryState: "pending",
          previewHash: entry.previewHash,
          fields: srcTask.handoff?.fields ?? [],
        };
        srcTask.revision = String(Number(srcTask.revision) + 1);
      }
      return {
        ok: true,
        requestId,
        seq: String(state.seq),
        result: { handoffId, deliveryState: "pending" },
      } as unknown as T;
    }

    if (command === "handoff.ack") {
      const handoffId = String(params.handoffId ?? "");
      const recipientThread = String(params.recipientThread ?? "");
      const entry = state.handoffs.find((h) => h.handoffId === handoffId);
      if (!entry || entry.targetThread !== recipientThread || entry.deliveryState !== "pending") {
        return {
          ok: false,
          requestId,
          error: { code: "CONFLICT", retryable: false, messageKey: "orch.error.handoffInvalidTransition" },
        } as unknown as T;
      }
      entry.deliveryState = "injected";
      const srcTask = state.tasks.find((row) => row.id === entry.sourceTaskId);
      if (srcTask) {
        if (srcTask.handoff) srcTask.handoff.deliveryState = "injected";
        srcTask.state = "completed";
        srcTask.uiKind = "done";
        srcTask.revision = String(Number(srcTask.revision) + 1);
      }
      return {
        ok: true,
        requestId,
        seq: String(state.seq),
        result: { handoffId, deliveryState: "injected" },
      } as unknown as T;
    }

    if (command === "events.since") {
      return {
        ok: true,
        requestId,
        seq: String(state.seq),
        result: { events: [] },
      } as unknown as T;
    }

    if ((command === "checkpoint.capture" || command === "checkpoint.restore")
      && new URLSearchParams(window.location.search).get("fleetFixture") === "checkpoint-quota") {
      return checkpointFixture(params, requestId) as T;
    }
    if (command === "domain.execute" && params.action === "wsl.list") return wslFixture(state, params, requestId) as T;
    if (command === "domain.execute" && params.action === "git.list_branches") return branchesFixture(params, requestId) as T;
    if (command === "domain.execute" && params.action === "fs.list") return directoryFixture(params, requestId) as T;
    if (command === "run.retention") return retentionFixture(params, requestId, state.generation) as T;
    const budgetFixture = handleBudgetRenewalFixture(command, params, requestId);
    if (budgetFixture) return budgetFixture as unknown as T;

    if (command === "race.create" || command === "handover.decide" || command === "trigger.register" ||
      command === "budget.status" || command === "budget.set" || command === "usage.billing_import" ||
      (command === "domain.execute" && ["session.grant.status", "session.grant.revoke", "redis.info_readonly", "git.branch", "db.describe_table", "viewer.read_docx", "fs.stat", "document.edit"].includes(String(params.action)))) {
      return { ok: false, requestId, error: { code: "TOOL_UNAVAILABLE", retryable: false,
        messageKey: "orch.error.previewOnly" } } as T;
    }

    const task = state.tasks.find((row) => row.id === params.taskId);
    if (task && command === "worker.stop" && ["running", "waiting_input"].includes(task.state)) {
      task.state = "cancelled";
      task.uiKind = "done";
      task.activeDispatchId = null;
    } else if (task && command === "worker.retry" && ["failed", "cancelled", "circuit_broken"].includes(task.state) && !task.failureReason && !task.retryBlocked && !task.planOnly) {
      const run = state.runs.find((row) => row.id === task.runId);
      if (!run || (run.state !== "active" && run.state !== "settled") || new URLSearchParams(window.location.search).get("fleetFixture") === "frozen-run") {
        return { ok: false, requestId, error: { code: "CONFLICT", messageKey: "orch.error.runNotActive" } } as T;
      }
      run.state = "active";
      task.state = "ready";
      task.uiKind = "work";
    } else if (task && command === "effect.reconcile" && task.failureReason === "EFFECT_UNKNOWN") {
      task.state = params.confirmed ? "completed" : "failed";
      task.uiKind = params.confirmed ? "done" : "work";
      task.failureReason = null;
      task.activeDispatchId = null;
    } else {
      return { ok: false, requestId, error: { code: "CONFLICT", messageKey: "orch.error.unavailable" } } as T;
    }
    task.revision = String(Number(task.revision) + 1);
    return { ok: true, requestId, seq: String(state.seq), result: { state: task.state } } as T;
  }
  throw new Error(`Unhandled orchestration stub command: ${cmd}`);
}
