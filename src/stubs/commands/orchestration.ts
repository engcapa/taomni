import { updateStubSlots } from "./orchestrationSlots";
/**
 * Browser preview stub for `orchestration_request`, `orchestration_subscribe`, `orchestration_unsubscribe`.
 * Never ships in Tauri builds; mirrors the Rust `OrchestrationService` wire contract for browser QA.
 */

import type {
  OrchestrationResponse,
  OrchestrationRun,
  OrchestrationTask,
} from "../../lib/orchestration/ipc";
import { directoryExample, importExample, resumeFixture, usageImportStatus } from "./orchestrationImport";
import { documentExampleReceipt, publicTextFixture } from "./orchestrationAcpDocument";
import { balanceFixture } from "./orchestrationBalance";
import { costFixture } from "./orchestrationCosts";
import { billingBatchFixture } from "./orchestrationBatch";
import { offlineOutputFixture } from "./orchestrationAcpOutput";
import { modelFilesFixture, resetModelFiles } from "./orchestrationModelFiles";
import { ocrFixture } from "./orchestrationOcr";
import { voiceFixture } from "./orchestrationVoice";
import { sessionDirectoryFixture } from "./orchestrationSessionDirectory";
import { publicProfilesFixture } from "./orchestrationPublicProfiles";
import { publicProfileFixture } from "./orchestrationPublicProfile";
import { publicArchiveFixture } from "./orchestrationPublicArchive";
import { publicWordFixture } from "./orchestrationPublicWord";
import { workbookDifferenceFixture } from "./orchestrationWorkbookDifferences";
import { publicWorkbookFixture } from "./orchestrationPublicWorkbook";
import { taskNoticeFixture } from "./orchestrationTaskNotice";
import { taskCopyFixture } from "./orchestrationTaskCopy";
import { workbookFixture } from "./orchestrationWorkbook";
import { personalFixture } from "./orchestrationPersonal";
import { indexFixture } from "./orchestrationIndex";
import { checkpointFixture } from "./orchestrationCheckpoint";
import { artifactFixture } from "./orchestrationArtifacts";
import { resetCheckoutFixture } from "./orchestrationCheckouts";
import { clineProbeExample, resetClineProbe, withClineProbe } from "./orchestrationClineProbe";
import { undoExpiryFixture } from "./orchestrationExpiry";
import { workerFixture } from "./orchestrationWorker";
import { acpControlFixture, accountCommand, isolationFixture, streamFixture, ptyFixture } from "./orchestrationAccounts";
import { wslFixture } from "./orchestrationWsl";
import { forgetSerialFixture, serialFixture } from "./orchestrationSerial";
import { forgetInterfaceFixture, interfaceFixture } from "./orchestrationInterfaces";
import { createSeedState, type StubState } from "./orchestrationSeed";
import { phoneInvitationFixture } from "./orchestrationPhoneInvitation";
import { handoffFixture, subscribeOmittedHandoff } from "./orchestrationHandoff";
import { prChecksFixture, refreshFixture, resetPrChecksFixture } from "./orchestrationPrChecks";
import { gateFixture, withGateFixture } from "./orchestrationGate";
import { raceStartFixture, withRaceStart } from "./orchestrationRaceStart";
import { compareRaceFixture, raceFixture, withRaceFixture } from "./orchestrationRace";
import { reviewFixture, withReviewFixture } from "./orchestrationReanchor";
import { branchesFixture } from "./orchestrationBranches";
import { directoryFixture, subscriptionFixture, SAMPLE_DIFF_LINES } from "./orchestrationSubscription";
import { cliFixture, localReceiptFixture, resetCliFixture } from "./orchestrationCli";
import { retentionFixture, resetRetentionFixture } from "./orchestrationRetention";
import { handleP3StubCommand, resetP3StubState } from "./orchestrationP3";
import { calendarFixture, documentHistoryFixture, billingHistoryFixture, usagePricingFixture, usageSummaryFixture } from "./orchestrationUsage";
import { handleBudgetRenewalFixture, handleAutomationFixture, resetBudgetRenewalFixture } from "./orchestrationBudget";

let state: StubState = createSeedState();

export function resetOrchestrationStub(initial: StubState = createSeedState()): void {
  state = initial;
  resetPrChecksFixture();
  resetP3StubState();
  resetBudgetRenewalFixture();
  resetRetentionFixture();
  resetCheckoutFixture();
  resetClineProbe();
  resetCliFixture();
  resetModelFiles();
}

export async function invokeOrchestration<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  if (cmd === "orchestration_private_availability") {
    const { module, generation, subscriptionId } = args;
    const query = new URLSearchParams(location.search);
    const fixture = query.get("fleetFixture");
    const mail = module === "mail" && fixture === "personal-mail";
    return { generation, subscriptionId, module,
      ...(module === "screenshot" && fixture === "personal-ocr" ? { region: true } : {}),
      enabled: mail || (module === "screenshot" && fixture === "personal-ocr")
        || (module === "ai-voice-local" && fixture === "private-voice"),
      draft: mail && query.get("drafts") !== "off",
      calendar: mail && query.get("deviceCalendar") === "1",
    } as T;
  }
  if (cmd === "orchestration_subscribe") {
    const snapshot = withRaceStart(state, subscriptionFixture(state, SAMPLE_DIFF_LINES));
    subscribeOmittedHandoff(snapshot);
    return withClineProbe(withReviewFixture(state, withRaceFixture(state, withGateFixture(state, snapshot)))) as T;
  }
  if (cmd === "orchestration_acp_background") {
    return (offlineOutputFixture(args, state) ?? acpControlFixture(args, state.generation)) as T;
  }
  if (cmd === "orchestration_model_artifacts") return modelFilesFixture(args, state.generation) as T;
  if (cmd === "orchestration_local_notice") return taskNoticeFixture(args, state) as T;
  if (cmd === "orchestration_local_ocr") return ocrFixture(args, state) as T;
  if (cmd === "orchestration_local_voice") return voiceFixture(args, state) as T;
  if (cmd === "orchestration_browser_session" && (args.request as { profile?: { type?: string } })?.profile?.type === "shareDirectory") {
    return sessionDirectoryFixture(args, state) as T;
  }
  if (cmd === "orchestration_browser_session" && (args.request as { profile?: { type?: string } })?.profile?.type === "shareNames") {
    return publicProfilesFixture(args, state) as T;
  }
  if (cmd === "orchestration_browser_session" && (args.request as { profile?: { type?: string } })?.profile?.type === "share") {
    return publicProfileFixture(args, state) as T;
  }
  if (cmd === "orchestration_workbook_session" && (args.request as { purpose?: string })?.purpose === "publicArchive") {
    return publicArchiveFixture(args, state) as T;
  }
  if (cmd === "orchestration_workbook_session" && (args.request as { purpose?: string })?.purpose === "publicWordTable") {
    return publicWordFixture(args, state) as T;
  }
  if (cmd === "orchestration_workbook_session" && (args.request as { purpose?: string })?.purpose === "differences") {
    return workbookDifferenceFixture(args, state) as T;
  }
  if (cmd === "orchestration_workbook_session") return publicWorkbookFixture(args, state) as T;
  if (cmd === "orchestration_local_workbook") return workbookFixture(args, state) as T;
  if (cmd === "orchestration_personal_mail") return personalFixture(args, state) as T;
  if (cmd === "orchestration_history_search") return indexFixture(args, state) as T;
  if (cmd === "orchestration_usage_import_directory") return directoryExample(args, state.generation) as T;
  if (cmd === "orchestration_usage_import_status") return usageImportStatus(args, state.generation, state) as T;
  if (cmd === "orchestration_artifact_retirement") {
    if (["compareWinner", "inspectWinnerFiles", "reviewWinnerCommit", "saveWinnerCommit", "checkWinnerCommit", "reviewWinnerRecovery", "confirmWinnerRecovery", "checkWinnerBranchResult"].includes((args.request as { command?: { type?: string } })?.command?.type ?? "")) return compareRaceFixture(state, args) as T;
    return artifactFixture(args, state.generation) as T;
  }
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
    forgetSerialFixture(state, args.subscriptionId);
    forgetInterfaceFixture(state, args.subscriptionId);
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
    if (command === "handoff.omitted") return handoffFixture(state, command, params, requestId) as T;
    state.seq += 1;
    const now = Date.now();
    if (command === "gate.create" || command === "gate.resolve") return gateFixture(state, command, params, requestId) as T;
    if (command === "race.select") return raceFixture(state, params, requestId) as T;
    if (command === "race.create") {
      const registration = raceStartFixture(state, params, requestId);
      if (registration) return registration as T;
    }
    const reviewAction = reviewFixture(state, command, params, requestId);
    if (reviewAction) return reviewAction as T;
    if (command === "pr.watch" && params.mode === "checks") return prChecksFixture(params, requestId) as T;
    if (command === "pr.watch" && params.mode === "manual") return refreshFixture(params, requestId) as T;
    const cline = clineProbeExample(command, params, requestId, state.seq);
    if (cline) return cline as T;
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
      if (params.worktreeInput || new URLSearchParams(location.search).get("fleetFixture") === "worktree-input") {
        return { ok: false, requestId, error: { code: "PREVIEW_STALE", messageKey: "orch.error.inputRejected" } } as T;
      }
      const planned = state.tasks.filter((t) => t.runId === runId && t.planOnly);
      const offlineApproval = decision === "approve" && planned.length === 1 && planned[0].agentId === "acp-v2"
        && typeof params.acpPeerRef === "string";
      if (decision === "approve" && planned.length === 1 && planned[0].requestedScope?.includes("model.request")) {
        const example = new URLSearchParams(location.search).get("modelPlanReply");
        if (example === "unknown") throw new Error("Preview unavailable");
        if (example === "rejected") return { ok: false, requestId, error: {
          code: "PREVIEW_STALE", retryable: false, messageKey: "orch.error.previewStale",
        } } as T;
      }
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
        ...(offlineApproval || (decision === "approve" && planned[0].requestedScope?.some((action) =>
          action === "model.request" || action === "git.list_branches")) ? { next: "observe_run" } : {}),
        result: { runId, decision, affectedTasks: planned.length,
          ...(decision === "approve" && Array.isArray(params.approvedScope) && params.approvedScope.includes("git.list_branches") ? { branchListApproved: true } : {}),
          ...(decision === "approve" && Array.isArray(params.approvedScope) && params.approvedScope.includes("fs.list") ? { directoryApproved: true } : {}),
          ...(offlineApproval && !params.acpDocumentReview && new URLSearchParams(location.search).get("acpApproval") === "unexpected-file"
            ? { acpDocumentReviewed: true } : await documentExampleReceipt(params.acpDocumentReview)) },
        ...(decision === "approve" && planned[0].requestedScope?.includes("git.list_branches")
          && new URLSearchParams(location.search).get("branchApproval") === "conflict"
          ? { error: { code: "CONFLICT", retryable: false, messageKey: "orch.error.previewStale" } } : {}),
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
      if ((params.spec as { delegateUnder?: unknown } | undefined)?.delegateUnder !== undefined) {
        // There is no current root grant or child lease in the browser.
        return { ok: false, requestId, error: { code: "PREVIEW_STALE", messageKey: "orch.error.delegatePlanChanged" } } as T;
      }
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

    if (command === "settings.update") return updateStubSlots(state, params, requestId) as T;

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
          remoteFetched: !!endpointUrl,
          preservedTrustedTable: false,
        },
      } as unknown as T;
    }

    if (command === "handoff.prepare" || command === "handoff.confirm" || command === "handoff.ack") {
      return handoffFixture(state, command, params, requestId) as unknown as T;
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
    if (command === "domain.execute" && params.action === "clipboard.write_text") return taskCopyFixture(params, requestId) as T;
    if (command === "domain.execute" && params.action === "wsl.list") return wslFixture(state, params, requestId) as T;
    if (command === "domain.execute" && params.action === "serial.list") return serialFixture(state, params, requestId) as T;
    if (command === "domain.execute" && params.action === "nettools.interface_summary") {
      return interfaceFixture(state, params, requestId) as T;
    }
    if (command === "domain.execute" && params.action === "git.list_branches") return branchesFixture(params, requestId) as T;
    if (command === "domain.execute" && params.action === "fs.list") return directoryFixture(params, requestId, state) as T;
    if (command === "run.retention") return retentionFixture(params, requestId, state.generation) as T;
    if (command === "handover.decide") {
      const phone = phoneInvitationFixture(state, params, requestId);
      if (phone) return phone as unknown as T;
    }
    if (command === "usage.billing_import" && usagePricingFixture()
      && new URLSearchParams(location.search).get("billingImport") === "extra") {
      // Deliberately impossible response for the negative renderer case.
      // No signed input is parsed or persisted in the preview.
      return { ok: true, requestId, seq: "1", result: {
        receiptId: "qa-receipt", dispatchId: "sample", revision: 1, currency: "EUR",
        totalNano: "129", budgetNano: "132", held: false,
        ceiling: { totalNanoUsd: "132", breached: false, unexpected: true },
      } } as T;
    }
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
