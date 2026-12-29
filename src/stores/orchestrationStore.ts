import { approveDocument, type DocumentDecision } from "../lib/orchestration/acpDocument";
import { useVaultStore } from "./vaultStore";
import { verifiedUsage } from "../lib/orchestration/usageCalendar";
import type { UsageScanState } from "../lib/orchestration/usageImport";
import { usageImportActions, type UsageImportActions } from "./usageImportActions";
/**
 * Zustand store for Taomni Agent Orchestration Platform (Fleet Feed, Diff Review, Usage).
 * Connects to desktop `orchestration_*` IPC (and browser preview stub in web QA).
 */
import { create } from "zustand";
import { canApproveLocal, localAction, localCapabilities } from "../lib/orchestration/localPlan";
import { databaseCapabilities, databaseTask, selectedDatabase } from "../lib/orchestration/databaseSession";
import { canDelegate, delegateReceipt, delegationReview, invalidDelegateReview } from "../lib/orchestration/delegatePlan";
import { planScope, type RunPlan } from "../lib/orchestration/runPlan";
import { readPtyPresets, type PtyPreset } from "../lib/orchestration/ptyReview";
import { readAcpPeer, textApproval, type AcpPeer } from "../lib/orchestration/acpPeer";
import {
  orchestrationRequest,
  orchestrationSubscribe,
  orchestrationUnsubscribe,
  type OrchestrationApproval,
  type OrchestrationQuestion,
  type OrchestrationRun,
  type OrchestrationTask,
  type P3FeatureSwitches,
  type UsageSummaryReport,
} from "../lib/orchestration/ipc";

export type FeedFilter = "all" | "action" | "running" | "blocked" | "done";
export type FleetPage = "feed" | "usage";
export type UsageRange = "7d" | "30d" | "92d" | "all";

export interface DiffAnnotation {
  id: string;
  taskId: string;
  snapshotId?: string;
  filePath: string;
  startLine: number;
  endLine: number;
  body: string;
  status: "draft" | "sent" | "outdated" | "resolved";
  baseBlob?: string;
  reviewedBlob?: string;
  originalSnippet?: string | null;
}

export interface OrchestrationUiState extends UsageImportActions {
  usageScan: UsageScanState | null;
  syncedAt: number | null;
  capabilities: string[];
  acpV2Peer: AcpPeer | null;
  ptyPresets: PtyPreset[];
  windowLabel: string;
  drafts: Record<string, { text: string; start: number; end: number }>;
  loading: boolean;
  connected: boolean;
  error: string | null;
  subscriptionId: string | null;
  generation: string;
  watermarkSeq: string;
  runs: OrchestrationRun[];
  tasks: OrchestrationTask[];
  approvals: OrchestrationApproval[];
  questions: OrchestrationQuestion[];
  maxConcurrentSlots: number;
  activeSlots: number;
  compactDetail: boolean;
  selectedTaskId: string | null;
  filter: FeedFilter;
  page: FleetPage;
  searchQuery: string;
  newRunOpen: boolean;
  settingsOpen: boolean;
  annotations: DiffAnnotation[];
  handoffConfirmedIds: string[];
  reconciledTaskIds: string[];
  usageSummary: UsageSummaryReport | null;
  usageRange: UsageRange;
  usageSource: string;
  usageLoading: boolean;
  usageFailed: boolean;
  p3Switches: P3FeatureSwitches;

  init: () => Promise<void>;
  refresh: () => Promise<void>;
  syncEventsSince: () => Promise<void>;
  dispose: () => Promise<void>;
  selectTask: (taskId: string | null) => void;
  setFilter: (filter: FeedFilter) => void;
  setPage: (page: FleetPage) => void;
  setSearchQuery: (query: string) => void;
  setNewRunOpen: (open: boolean) => void;
  setSettingsOpen: (open: boolean) => void;
  createRunWithTasks: (input: RunPlan) => Promise<boolean>;
  approvePlan: (
    runId: string,
    decision: "approve" | "cancel",
    expectedProjectId?: string,
    expectedBaseRef?: string,
    approvedScope?: string[],
    delegateReview?: string,
    attachment?: DocumentDecision,
  ) => Promise<boolean>;
  decideApproval: (approval: OrchestrationApproval, decision: "allow" | "deny") => Promise<boolean>;
  transferApprovalOwner: (approvalId: string) => Promise<boolean>;
  answerQuestion: (question: OrchestrationQuestion, body: string) => Promise<boolean>;
  confirmHandoff: (taskId: string) => Promise<void>;
  acknowledgeHandoff: (handoffId: string, recipientThread: string) => Promise<boolean>;
  fetchP3Switches: () => Promise<P3FeatureSwitches | null>;
  updateP3Switches: (patch: Partial<P3FeatureSwitches>) => Promise<boolean>;
  reconcileUnknownEffect: (taskId: string, confirmed: boolean) => Promise<void>;
  stopTask: (taskId: string) => Promise<void>;
  retryTask: (taskId: string) => Promise<void>;
  updateMaxSlots: (slots: number) => Promise<boolean>;
  addDiffAnnotation: (taskId: string, filePath: string, startLine: number, endLine: number, body: string) => boolean | Promise<boolean>;
  sendDraftAnnotations: (taskId: string) => void;
  resolveAnnotation: (annotationId: string) => void;
  discardAnnotation: (annotationId: string) => void;
  markReviewViewed: (snapshotId: string, reviewedBlob: string) => Promise<boolean>;
  fetchUsageSummary: (range?: UsageRange, source?: string) => Promise<UsageSummaryReport | null>;
  refreshUsagePricing: (opts?: {
    proxyMode?: "settings" | "custom" | "direct";
    proxyUrl?: string;
    endpointUrl?: string;
    directMode?: boolean;
  }) => Promise<boolean>;
}

let refreshVersion = 0;
let usageSummaryVersion = 0;
let pricingRefreshVersion = 0;
function invalidateUsageRequests() {
  ++usageSummaryVersion;
  ++pricingRefreshVersion;
}
let syncEventsInFlight = false;
async function saveReview(command: string, params: Record<string, unknown>): Promise<boolean> {
  const store = useOrchestrationStore.getState();
  if (!store.connected) return false;
  const result = await orchestrationRequest(command, params);
  if (store.generation !== useOrchestrationStore.getState().generation) return false;
  if (!result.ok) {
    useOrchestrationStore.setState({ error: result.error?.messageKey ?? "Review failed" });
    return false;
  }
  await store.refresh();
  return true;
}

const release = async (id: string | null) => {
  if (id) await orchestrationUnsubscribe(id).catch(() => false);
};

export const useOrchestrationStore = create<OrchestrationUiState>((set, get) => ({
  syncedAt: null,
  capabilities: [],
  acpV2Peer: null,
  ptyPresets: [],
  windowLabel: "main",
  drafts: {},
  loading: false,
  connected: false,
  error: null,
  subscriptionId: null,
  generation: "",
  watermarkSeq: "0",
  runs: [],
  tasks: [],
  approvals: [],
  questions: [],
  maxConcurrentSlots: 3,
  activeSlots: 0,
  compactDetail: false,
  selectedTaskId: null,
  filter: "all",
  page: "feed",
  searchQuery: "",
  newRunOpen: false,
  settingsOpen: false,
  annotations: [],
  handoffConfirmedIds: [],
  reconciledTaskIds: [],
  usageSummary: null,
  usageScan: null,
  usageRange: "7d",
  usageFailed: false,
  usageSource: "all",
  usageLoading: false,
  p3Switches: { sshEnvEnabled: false, imBotEnabled: false, externalMcpEnabled: false },

  init: () => get().refresh(),

  refresh: async () => {
    const version = ++refreshVersion;
    set({ loading: true, error: null });
    try {
      const snap = await orchestrationSubscribe();
      const previous = get();
      const changed = !!previous.generation && previous.generation !== snap.generation;
      if (version !== refreshVersion || (!changed && BigInt(snap.watermarkSeq) < BigInt(previous.watermarkSeq))) {
        if (version === refreshVersion) {
          invalidateUsageRequests();
          set({ loading: false, connected: false, usageLoading: false, error: "orch.error.resyncRequired" });
        }
        if (snap.subscriptionId !== previous.subscriptionId) await release(snap.subscriptionId);
        return;
      }
      if (changed || !previous.connected) {
        invalidateUsageRequests();
        set({ usageLoading: false });
      }
      if (changed) set({
        annotations: [], drafts: {}, handoffConfirmedIds: [], reconciledTaskIds: [], compactDetail: false,
        selectedTaskId: null, newRunOpen: false, settingsOpen: false, searchQuery: "", page: "feed", filter: "all",
        usageSummary: null, usageScan: null, usageFailed: false,
      });
      if (previous.subscriptionId !== snap.subscriptionId) void release(previous.subscriptionId);
      const prevSelected = get().selectedTaskId;
      const nextSelected =
        prevSelected && snap.tasks.some((t) => t.id === prevSelected)
          ? prevSelected
          : (snap.tasks[0]?.id ?? null);
      set({
        loading: false,
        connected: true,
        syncedAt: Date.now(),
        subscriptionId: snap.subscriptionId,
        capabilities: localCapabilities(databaseCapabilities(snap.capabilities ?? [], snap.windowLabel, snap.settings),
          snap.windowLabel, snap.settings),
        ptyPresets: snap.windowLabel === "main" ? readPtyPresets(snap.settings.ptyPresets) : [],
        acpV2Peer: snap.windowLabel === "main" ? readAcpPeer(snap.settings.acpV2Peer) : null,
        windowLabel: snap.windowLabel ?? "main",
        annotations: snap.annotations ?? get().annotations,
        generation: snap.generation,
        watermarkSeq: snap.watermarkSeq,
        runs: snap.runs,
        tasks: snap.tasks.map((task) => {
          const open = snap.approvals.some((a) => a.taskId === task.id && a.dispatchId === task.activeDispatchId && a.state === "open");
          const ask = snap.questions.some((q) => q.dispatchId === task.activeDispatchId && q.status === "open");
          return { ...task, uiKind: open ? "approve" : ask ? "ask" :
            task.operationId || task.failureReason === "EFFECT_UNKNOWN" ? "unknown" : task.uiKind };
        }),
        approvals: snap.approvals,
        questions: snap.questions,
        maxConcurrentSlots: snap.settings.maxConcurrentSlots,
        activeSlots: snap.settings.activeSlots,
        selectedTaskId: nextSelected,
      });
    } catch (err) {
      if (version !== refreshVersion) return;
      invalidateUsageRequests();
      set({
        loading: false,
        connected: false,
        usageLoading: false,
        error: err instanceof Error ? err.message : String(err),
      });
    }
  },

  syncEventsSince: async () => {
    const state = get();
    if (!state.connected || !state.generation || state.loading || syncEventsInFlight) return;
    syncEventsInFlight = true;
    try {
      const resp = await orchestrationRequest<{ events?: { seq: string }[] }>("events.since", {
        generation: state.generation,
        afterSeq: state.watermarkSeq,
      });
      if (state.generation !== get().generation) return;
      if (resp.ok) {
        const events = resp.result?.events ?? [];
        if (events.length > 0) {
          await get().refresh();
        }
        return;
      }
      const code = resp.error?.code;
      if (code === "RESYNC_REQUIRED" || code === "PROFILE_CHANGED") {
        await get().refresh();
      }
    } finally {
      syncEventsInFlight = false;
    }
  },

  dispose: async () => {
    ++refreshVersion;
    invalidateUsageRequests();
    const subId = get().subscriptionId;
    set({ subscriptionId: null, capabilities: [], acpV2Peer: null, ptyPresets: [], loading: false, usageLoading: false });
    await release(subId);
  },

  selectTask: (taskId) => set({ selectedTaskId: taskId, page: "feed", compactDetail: !!taskId }),
  setFilter: (filter) => set({ filter }),
  setPage: (page) => set({ page }),
  setSearchQuery: (searchQuery) => set({ searchQuery }),
  setNewRunOpen: (newRunOpen) => set({ newRunOpen }),
  setSettingsOpen: (settingsOpen) => set({ settingsOpen }),

  createRunWithTasks: async (input) => {
    const { continuationOf, acpPeerRef, ptyPeerRef, objective, projectId, baseRef, leadAgent } = input;
    const trimmed = objective.trim();
    const trimmedProject = projectId.trim();
    if (!trimmed || !trimmedProject || !get().connected || !get().subscriptionId) return false;
    const generation = get().generation;
    const atomic = get().capabilities.includes("run.plan");
    if (continuationOf && (!atomic || get().windowLabel !== "main" || continuationOf.generation !== generation
      || !get().runs.some((r) => r.id === continuationOf.runId && r.createdAtMs === continuationOf.createdAtMs && r.state === "frozen"))) return false;
    const requestedScope = planScope(input, get());
    if (!requestedScope) return false;
    const runResp = await orchestrationRequest<{ runId: string; taskId?: string; continuedFrom?: string }>(atomic ? "run.plan" : "run.create", {
      ...(atomic ? { requestedScope } : {}),
      ...(acpPeerRef ? { acpPeerRef } : {}),
      ...(ptyPeerRef ? { ptyPeerRef } : {}),
      ...(input.delegateBudget ? { delegateBudget: input.delegateBudget } : {}),
      ...(continuationOf ? { continuationOf } : {}),
      projectId: trimmedProject,
      baseRef: baseRef.trim() || "main",
      objective: trimmed,
      leadAgent: leadAgent.trim() || "Claude Code",
    });
    if (generation !== get().generation) return false;
    if (!runResp.ok || !runResp.result?.runId || (continuationOf && (
      runResp.result.continuedFrom !== continuationOf.runId || runResp.result.runId === continuationOf.runId || !runResp.result.taskId))) {
      set({ error: runResp.error?.messageKey ?? "Failed to create run" });
      return false;
    }
    const runId = runResp.result.runId;
    if (atomic) {
      await get().refresh();
      if (generation !== get().generation) return false;
      set({ compactDetail: true, selectedTaskId: runResp.result.taskId ?? null, page: "feed", filter: "all", searchQuery: "", newRunOpen: false });
      return true;
    }
    const t1 = await orchestrationRequest<{ taskId: string }>("task.create", {
      runId,
      title: `Analyze & scope: ${trimmed.slice(0, 48)}`,
      agentId: leadAgent,
      dependsOn: [],
      spec: { phase: "analyze" },
      requestedScope: ["worktree:read"],
    });
    if (!t1.ok || !t1.result?.taskId) {
      set({ error: t1.error?.messageKey ?? "Failed to create task" });
      return false;
    }
    const firstId = t1.result.taskId;
    const t2 = await orchestrationRequest<{ taskId: string }>("task.create", {
      runId,
      title: `Implement changes for ${projectId || "workspace"}`,
      agentId: leadAgent,
      dependsOn: [firstId],
      spec: { phase: "implement" },
      requestedScope: ["worktree:read"],
    });
    if (!t2.ok || !t2.result?.taskId) {
      set({ error: t2.error?.messageKey ?? "Failed to create task" });
      return false;
    }
    const secondId = t2.result.taskId;
    const t3 = await orchestrationRequest<{ taskId: string }>("task.create", {
      runId,
      title: "Verify tests & diff review",
      agentId: "Codex",
      dependsOn: [secondId],
      spec: { phase: "verify" },
      requestedScope: ["worktree:read"],
    });
    if (!t3.ok || !t3.result?.taskId) {
      set({ error: t3.error?.messageKey ?? "Failed to create task" });
      return false;
    }
    set({ newRunOpen: false, filter: "all", searchQuery: "" });
    await get().refresh();
    if (firstId) set({ compactDetail: true, selectedTaskId: firstId, page: "feed" });
    return true;
  },

  approvePlan: async (runId, decision, expectedProjectId, expectedBaseRef, approvedScope, delegateReview, attachment) => {
    const state = get();
    if (!state.connected) return false;
    const generation = state.generation;
    const params: Record<string, unknown> = { runId, decision };
    const database = decision === "approve" && selectedDatabase(approvedScope);
    const planned = state.tasks.filter((task) => task.runId === runId && task.planOnly);
    const job = decision === "approve" && localAction(approvedScope);
    const branchEpoch = useVaultStore.getState().securityEpoch;
    const branches = decision === "approve" && planned.some((task) => task.requestedScope?.includes("git.list_branches"));
    if (branches || (decision === "approve" && approvedScope?.includes("git.list_branches"))) {
      const vault = useVaultStore.getState();
      const run = state.runs.find((item) => item.id === runId);
      if (!branches || state.windowLabel !== "main" || state.loading || !state.capabilities.includes("git.list_branches")
        || state.error === "orch.error.branchListReceiptMissing" || planned.length !== 1 || vault.state === "locked"
        || vault.transitionPending || vault.requiresUnlock || !run || run.state !== "active"
        || run.projectId !== expectedProjectId || run.baseRef !== expectedBaseRef || !run.projectId.startsWith("/")
        || planned[0].requestedScope?.length !== 2 || !planned[0].requestedScope.includes("worktree:read")
        || approvedScope?.length !== 2 || !approvedScope.includes("git.list_branches")
        || !approvedScope.includes("worktree:read") || delegateReview || attachment) return false;
    }
    const directory = decision === "approve" && approvedScope?.includes("fs.list");
    if (directory) {
      const vault = useVaultStore.getState();
      if (state.windowLabel !== "main" || state.loading || !planned.length || !state.capabilities.includes("fs.list")
        || state.error === "orch.error.directoryReceiptMissing" || !approvedScope?.includes("worktree:read")
        || vault.state === "locked" || vault.requiresUnlock || vault.transitionPending
        || planned.some((task) => !task.requestedScope?.includes("fs.list") || !task.requestedScope.includes("worktree:read"))) return false;
    }
    const text = decision === "approve" ? planned.map((item) => textApproval(item, state.acpV2Peer))
      .find((peer) => peer !== undefined) : undefined;
    if (text !== undefined) {
      if (!text || state.windowLabel !== "main" || state.loading || planned.length !== 1 || delegateReview
        || state.error === "orch.error.acpUnsynchronized"
        || approvedScope?.length !== 1 || approvedScope[0] !== "worktree:read") return false;
      params.acpPeerRef = text.peerRef;
    }
    if (attachment) {
      const vault = useVaultStore.getState();
      if (!text || !generation || !state.capabilities.includes("acp.document")
        || vault.state === "locked" || vault.requiresUnlock || vault.transitionPending) return false;
      const review = approveDocument(attachment, {
        generation, taskId: planned[0].id, runId, peerRef: text.peerRef,
      }, planned[0].revision, vault.securityEpoch);
      if (!review) return false;
      params.acpDocumentReview = review;
    }
    if (decision === "approve" && (job || planned.some((task) => localAction(task.requestedScope)))) {
      if (!job || state.windowLabel !== "main" || state.loading || planned.length !== 1
        || !canApproveLocal(planned[0], state.capabilities, job) || state.error === "orch.error.sessionReadUnavailable"
        || approvedScope?.length !== 2 || !approvedScope.includes("worktree:read")) return false;
    }
    if (database) {
      if (state.windowLabel !== "main" || state.loading || planned.length !== 1 || !databaseTask(planned[0], state.capabilities)
        || selectedDatabase(planned[0].requestedScope) !== database
        || approvedScope?.length !== 2 || !approvedScope.includes("worktree:read")) return false;
    }
    if (decision === "approve" && (delegateReview || approvedScope?.includes("delegate.task"))) {
      const tasks = state.tasks.filter((task) => task.runId === runId && task.planOnly);
      if (state.windowLabel !== "main" || invalidDelegateReview(state.error) || state.loading
        || tasks.length !== 1 || !canDelegate(tasks[0].agentId, state.capabilities)
        || !delegateReview || delegationReview(tasks[0])?.review !== delegateReview
        || approvedScope?.length !== 2 || !approvedScope.includes("worktree:read") || !approvedScope.includes("delegate.task")) return false;
      params.delegateReview = delegateReview;
    }
    if (approvedScope) params.approvedScope = approvedScope;
    if (expectedProjectId) params.expectedProjectId = expectedProjectId;
    if (expectedBaseRef) params.expectedBaseRef = expectedBaseRef;
    const resp = await orchestrationRequest("run.approve", params);
    if (generation !== get().generation) return false;
    if (branches && resp.ok && (resp.result?.runId !== runId || resp.result?.decision !== decision
      || get().windowLabel !== "main" || !get().capabilities.includes("git.list_branches")
      || useVaultStore.getState().securityEpoch !== branchEpoch || useVaultStore.getState().transitionPending
      || useVaultStore.getState().requiresUnlock || useVaultStore.getState().state === "locked"
      || resp.result?.affectedTasks !== 1 || resp.result?.branchListApproved !== true)) {
      set({ error: "orch.error.branchListReceiptMissing" });
      return false;
    }
    if (directory && resp.ok && (resp.result?.runId !== runId || resp.result?.decision !== decision
      || resp.result?.affectedTasks !== planned.length || resp.result?.directoryApproved !== true)) {
      set({ error: "orch.error.directoryReceiptMissing" });
      return false;
    }
    const missingFile = attachment && (resp.result as { acpDocumentReviewed?: unknown } | undefined)?.acpDocumentReviewed !== true;
    if ((text || database || job || delegateReview) && resp.ok && (missingFile || !delegateReceipt(resp.result, runId, decision))) {
      set({ error: text ? "orch.error.acpUnsynchronized" : database || job ? "orch.error.sessionReadUnavailable" : "orch.error.delegateReceiptMissing" });
      return false;
    }
    if (!resp.ok) {
      set({ error: resp.error?.messageKey ?? "orch.error.planApproveFailed" });
      return false;
    }
    await get().refresh();
    return true;
  },

  decideApproval: async (approval, decision) => {
    const resp = await orchestrationRequest("approval.decide", {
      approvalId: approval.id,
      expectedRevision: Number(approval.revision),
      expectedOwnerLabel: approval.ownerLabel,
      previewHash: approval.previewHash,
      decision,
    });
    if (!resp.ok) {
      set({ error: resp.error?.messageKey ?? "Approval decision failed" });
      return false;
    }
    await get().refresh();
    return true;
  },

  transferApprovalOwner: async (approvalId) => {
    const state = get();
    if (!state.connected) return false;
    const resp = await orchestrationRequest("approval.transfer", {
      approvalId,
      newOwnerLabel: state.windowLabel,
    });
    if (!resp.ok) {
      set({ error: resp.error?.messageKey ?? "Transfer ownership failed" });
      return false;
    }
    await get().refresh();
    return true;
  },

  answerQuestion: async (question, body) => {
    const trimmed = body.trim();
    if (!trimmed) return false;
    const resp = await orchestrationRequest("question.answer", {
      questionId: question.id,
      dispatchId: question.dispatchId,
      revision: question.revision,
      body: trimmed,
    });
    if (!resp.ok) {
      set({ error: resp.error?.messageKey ?? "Failed to submit answer" });
      return false;
    }
    await get().refresh();
    return true;
  },

  confirmHandoff: async (taskId) => {
    const state = get();
    const generation = state.generation;
    const task = state.tasks.find((t) => t.id === taskId);
    if (!task?.handoff?.recipient || !task.handoff.fields.length) {
      set({ error: "orch.error.handoffPreviewMissing" });
      return;
    }
    let handoffId = task.handoff.handoffId;
    let targetThread = task.handoff.recipient;
    let previewHash = task.handoff.previewHash;
    if (!handoffId || !previewHash) {
      const prep = await orchestrationRequest<{
        handoffId: string;
        targetThread: string;
        previewHash: string;
      }>("handoff.prepare", {
        sourceTaskId: task.id,
        sourceRevision: Number(task.revision) || 1,
        targetThread: task.handoff.recipient,
        budgetBytes: 16_384,
        items: task.handoff.fields.map((field, idx) => ({
          itemId: `${task.id}-field-${idx}`,
          kind: "diagnostic_field",
          label: "internal",
          content: `${field}: ${task.summary ?? task.title}`,
          priority: Math.max(1, 10 - idx),
        })),
      });
      if (generation !== get().generation) return;
      if (!prep.ok || !prep.result?.handoffId || !prep.result?.previewHash) {
        set({ error: prep.error?.messageKey ?? "orch.error.handoffPrepareFailed" });
        return;
      }
      handoffId = prep.result.handoffId;
      targetThread = prep.result.targetThread;
      previewHash = prep.result.previewHash;
    }
    const response = await orchestrationRequest("handoff.confirm", {
      handoffId,
      targetThread,
      previewHash,
      runId: task.runId,
      deliveryMode: "native",
    });
    if (generation !== get().generation) return;
    if (!response.ok) return set({ error: response.error?.messageKey });
    set((s) => ({ handoffConfirmedIds: [...s.handoffConfirmedIds, taskId] }));
    await get().refresh();
  },

  acknowledgeHandoff: async (handoffId, recipientThread) => {
    const state = get();
    if (!state.connected) return false;
    const generation = state.generation;
    const resp = await orchestrationRequest("handoff.ack", { handoffId, recipientThread });
    if (generation !== get().generation) return false;
    if (!resp.ok) {
      set({ error: resp.error?.messageKey ?? "orch.error.handoffAckFailed" });
      return false;
    }
    await get().refresh();
    return true;
  },

  fetchP3Switches: async () => {
    if (!get().connected) return null;
    const resp = await orchestrationRequest<P3FeatureSwitches>("remote.settings_get", {});
    if (!resp.ok || !resp.result) return null;
    const next: P3FeatureSwitches = {
      sshEnvEnabled: Boolean(resp.result.sshEnvEnabled),
      imBotEnabled: Boolean(resp.result.imBotEnabled),
      externalMcpEnabled: Boolean(resp.result.externalMcpEnabled),
    };
    set({ p3Switches: next });
    return next;
  },

  updateP3Switches: async (patch) => {
    const state = get();
    if (!state.connected) return false;
    const generation = state.generation;
    const resp = await orchestrationRequest<P3FeatureSwitches>("remote.settings_update", patch);
    if (generation !== get().generation) return false;
    if (!resp.ok || !resp.result) {
      set({ error: resp.error?.messageKey ?? "orch.error.p3SettingsFailed" });
      return false;
    }
    set({
      p3Switches: {
        sshEnvEnabled: Boolean(resp.result.sshEnvEnabled),
        imBotEnabled: Boolean(resp.result.imBotEnabled),
        externalMcpEnabled: Boolean(resp.result.externalMcpEnabled),
      },
    });
    return true;
  },

  reconcileUnknownEffect: async (taskId, confirmed) => {
    const operationId = get().tasks.find((t) => t.id === taskId)?.operationId;
    const generation = get().generation;
    const response = await orchestrationRequest("effect.reconcile", { taskId, operationId, confirmed });
    if (generation !== get().generation) return;
    if (!response.ok) return set({ error: response.error?.messageKey });
    set((state) => ({ reconciledTaskIds: [...state.reconciledTaskIds, taskId] }));
    await get().refresh();
  },

  stopTask: async (taskId) => {
    const response = await orchestrationRequest("worker.stop", { taskId });
    if (!response.ok) return set({ error: response.error?.messageKey });
    await get().refresh();
  },

  retryTask: async (taskId) => {
    const response = await orchestrationRequest("worker.retry", { taskId });
    if (!response.ok) return set({ error: response.error?.messageKey });
    await get().refresh();
  },

  updateMaxSlots: async (slots) => {
    const generation = get().generation;
    if (!get().connected || !Number.isInteger(slots) || slots < 1 || slots > 16) return false;
    const resp = await orchestrationRequest("settings.update", { maxConcurrentSlots: slots });
    if (generation !== get().generation) return false;
    if (!resp.ok || !Number.isInteger(resp.result?.maxConcurrentSlots)) {
      set({ error: resp.error?.messageKey ?? "Settings update failed" });
      return false;
    }
    set({ maxConcurrentSlots: Number(resp.result?.maxConcurrentSlots), settingsOpen: false });
    return true;
  },

  addDiffAnnotation: (taskId, filePath, startLine, endLine, body) => {
    const trimmed = body.trim();
    if (!trimmed) return false;
    const snapshotId = get().tasks.find((task) => task.id === taskId)?.review?.id;
    const ann: DiffAnnotation = {
      id: crypto.randomUUID(),
      snapshotId,
      taskId,
      filePath,
      startLine: Math.min(startLine, endLine),
      endLine: Math.max(startLine, endLine),
      body: trimmed,
      status: "draft",
    };
    if (get().capabilities.includes("plan-review")) {
      const { id, startLine, endLine, body } = ann;
      return saveReview("review.annotate", { id, taskId, snapshotId, startLine, endLine, body });
    }
    set((state) => ({ annotations: [...state.annotations, ann] }));
    return true;
  },

  sendDraftAnnotations: (taskId) => {
    if (get().capabilities.includes("plan-review")) {
      const snapshotId = get().tasks.find((task) => task.id === taskId)?.review?.id;
      const ids = get().annotations.filter((a) => a.taskId === taskId && a.snapshotId === snapshotId && a.status === "draft").map((a) => a.id);
      void saveReview("review.send", { taskId, snapshotId, ids });
      return;
    }
    set((state) => ({
      annotations: state.annotations.map((a) =>
        a.taskId === taskId && a.status === "draft" ? { ...a, status: "sent" } : a,
      ),
    }));
  },

  discardAnnotation: (annotationId) => {
    const note = get().annotations.find((a) => a.id === annotationId && a.status === "draft");
    if (!note || !get().connected) return;
    if (get().capabilities.includes("plan-review")) {
      void saveReview("review.discard", { id: note.id, taskId: note.taskId, snapshotId: note.snapshotId });
    } else {
      set((state) => ({ annotations: state.annotations.filter((a) => a.id !== annotationId) }));
    }
  },

  resolveAnnotation: (annotationId) => {
    if (get().capabilities.includes("plan-review")) {
      const note = get().annotations.find((a) => a.id === annotationId);
      if (note) void saveReview("review.resolve", { id: note.id, taskId: note.taskId, snapshotId: note.snapshotId });
      return;
    }
    set((state) => ({
      annotations: state.annotations.map((a) =>
        a.id === annotationId ? { ...a, status: "resolved" } : a,
      ),
    }));
  },

  markReviewViewed: async (snapshotId, reviewedBlob) => {
    const state = get();
    if (!state.connected) return false;
    const resp = await orchestrationRequest("review.viewed", { snapshotId, reviewedBlob });
    if (!resp.ok) {
      set({ error: resp.error?.messageKey ?? "Mark viewed failed" });
      return false;
    }
    set((s) => ({
      tasks: s.tasks.map((t) =>
        t.review?.id === snapshotId ? { ...t, review: { ...t.review, viewed: true } } : t,
      ),
    }));
    if (state.capabilities.includes("diff-review")) await get().refresh();
    return true;
  },

  fetchUsageSummary: async (range, source) => {
    const state = get();
    if (!state.connected) return null;
    const version = ++usageSummaryVersion;
    const nextRange = range ?? state.usageRange;
    const nextSource = source ?? state.usageSource;
    const named = state.capabilities.includes("usage.calendar");
    set({ usageRange: nextRange, usageSource: nextSource, usageLoading: true,
      usageFailed: state.usageFailed && nextRange === state.usageRange && nextSource === state.usageSource,
      ...(named || nextRange !== state.usageRange || nextSource !== state.usageSource ? { usageSummary: null } : {}) });
    const days = nextRange === "7d" ? 7 : nextRange === "30d" ? 30 : nextRange === "92d" ? 92 : null;
    const sourceParam = nextSource === "all" ? {} : { source: nextSource };
    const query = { timezoneName: Intl.DateTimeFormat().resolvedOptions().timeZone, calendarDays: days, ...sourceParam };
    const params = named ? query : {
      timezoneOffsetMinutes: -new Date().getTimezoneOffset(), ...sourceParam,
      ...(days === null ? {} : { fromMs: Date.now() - days * 86_400_000 }),
    };
    const requestId = "usage-summary-" + crypto.randomUUID();
    const resp = await orchestrationRequest<UsageSummaryReport>("usage.summary", params, requestId);
    if (version !== usageSummaryVersion || state.generation !== get().generation || !get().connected) return null;
    if (!resp?.ok || !resp.result || (named && (resp.requestId !== requestId || !verifiedUsage(resp.result, query)))) {
      set({ usageLoading: false, usageFailed: true, usageSummary: null });
      return null;
    }
    set({ usageSummary: resp.result, usageLoading: false, usageFailed: false });
    return resp.result;
  },

  ...usageImportActions(set, get),

  refreshUsagePricing: async (opts) => {
    const state = get();
    if (!state.connected) return false;
    const version = ++pricingRefreshVersion;
    const isCurrent = () => version === pricingRefreshVersion
      && state.generation === get().generation && get().connected;
    // R3-15: When called without explicit options (e.g. Usage retry/refresh), send `{}` so the
    // backend reuses the SQLite-persisted `usage_pricing_route` without clobbering custom proxy/endpoint!
    const params: Record<string, unknown> = {};
    if (opts) {
      const proxyMode = opts.proxyMode ?? (opts.directMode ? "direct" : "settings");
      params.proxyMode = proxyMode;
      params.directMode = proxyMode === "direct";
      if (proxyMode === "custom" && opts.proxyUrl?.trim()) {
        params.proxyUrl = opts.proxyUrl.trim();
      }
      if (opts.endpointUrl !== undefined) {
        params.endpointUrl = opts.endpointUrl.trim() || null;
      }
    }
    const resp = await orchestrationRequest("usage.pricing_refresh", params);
    if (!isCurrent()) return false;
    if (!resp.ok) {
      set({ error: resp.error?.messageKey ?? "Pricing refresh failed" });
      return false;
    }
    await get().fetchUsageSummary();
    return isCurrent();
  },
}));
