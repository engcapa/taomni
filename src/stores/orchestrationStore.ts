import { reviewCapabilities } from "../lib/orchestration/reanchor";
import { slotLimitActions, slotSnapshot, type SlotLimitActions } from "./slotLimitActions";
import { inputAcknowledged, inputGrant, inputTarget, sameInput, type InputDecision } from "../lib/orchestration/worktreeInput";
import { acknowledgedDocument, approveDocument, type DocumentDecision } from "../lib/orchestration/acpDocument";
import { useVaultStore } from "./vaultStore";
import { watchResidentSnapshots } from "./residentSnapshot";
import { watchFeedLinks } from "./feedLinkOwner";
import { watchTaskFlows } from "./taskFlowOwner";
import { watchRaceArtifacts } from "./raceArtifactOwner";
import { watchPtyExits, withoutPtyExit, type PtyExitHistory } from "./ptyExitOwner";
import { withoutRaceArtifact, type RaceArtifacts } from "../lib/orchestration/raceArtifact";
import { withoutTaskFlow, type TaskFlows } from "../lib/orchestration/taskFlow";
import { withoutFeedLinks, type FeedRegistry } from "../lib/orchestration/feedLinks";
import { approveModelPlan, reconcileModelPlans, type ModelPlanChecks } from "./modelPlanOwner";
import { approveBranchPlan } from "./branchPlanOwner";
import { checkpointCursor } from "./checkpointOwner";
import { captureTaskDecision } from "./taskDecisionEvents";
import { createEventCatchup, type EventHint } from "./eventCatchup";
import { debugEventCursor } from "../lib/orchestration/debugEvents";
import {
  clearPrivateUsage, invalidateUsageRequests, usageSummaryActions, type UsageSummaryActions,
} from "./usageSummaryActions";
import type { UsageScanState } from "../lib/orchestration/usageImport";
import { usagePricingActions, type UsagePricingActions } from "./usagePricingActions";
import { usageImportActions, type UsageImportActions } from "./usageImportActions";
/**
 * Zustand store for Taomni Agent Orchestration Platform (Fleet Feed, Diff Review, Usage).
 * Connects to desktop `orchestration_*` IPC (and browser preview stub in web QA).
 */
import { create } from "zustand";
import { canApproveLocal, localAction, localCapabilities } from "../lib/orchestration/localPlan";
import { databaseCapabilities, databaseTask, selectedDatabase, remoteSessionAction } from "../lib/orchestration/databaseSession";
import { canDelegate, delegateReceipt, delegateScope, delegationReview, invalidDelegateReview } from "../lib/orchestration/delegatePlan";
import { blockedPlanPreset } from "../lib/orchestration/planPreset";
import { planScope, type RunPlan } from "../lib/orchestration/runPlan";
import { ptyProgramOwner, ptyRequest, ptyScopes, ptyTaskOwner, terminalTask } from "./ptyOwner";
import { ownedRequest, withObservedOwner } from "./observedOwner";
import { refreshRemote, remotePlanOwner, remoteTaskOwner } from "./remoteSessionOwner";
import { readPtyPresets, type PtyPreset } from "../lib/orchestration/ptyReview";
import { readAcpPeer, textApproval, workspaceAvailable, workspacePeer, type AcpPeer } from "../lib/orchestration/acpPeer";
import {
  orchestrationRequest,
  orchestrationSubscribe,
  orchestrationUnsubscribe,
  type OrchestrationApproval,
  type OrchestrationQuestion,
  type OrchestrationRun,
  type OrchestrationTask,
  type P3FeatureSwitches,
} from "../lib/orchestration/ipc";

export type FeedFilter = "all" | "action" | "running" | "blocked" | "done";
export type FleetPage = "feed" | "usage";
export type { UsageRange } from "./usageSummaryActions";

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

export interface OrchestrationUiState extends UsagePricingActions, UsageImportActions, UsageSummaryActions, SlotLimitActions {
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
  modelPlanChecks: ModelPlanChecks;
  approvals: OrchestrationApproval[];
  questions: OrchestrationQuestion[];
  maxConcurrentSlots: number;
  activeSlots: number;
  compactDetail: boolean;
  selectedTaskId: string | null;
  filter: FeedFilter;
  page: FleetPage;
  searchQuery: string;
  feedRegistry: FeedRegistry | null;
  taskFlows: TaskFlows | null;
  raceArtifacts: RaceArtifacts | null;
  ptyExits: PtyExitHistory;
  newRunOpen: boolean;
  settingsOpen: boolean;
  annotations: DiffAnnotation[];
  reconciledTaskIds: string[];
  p3Switches: P3FeatureSwitches;

  init: () => Promise<void>;
  refresh: () => Promise<void>;
  syncEventsSince: (hint?: EventHint) => Promise<void>;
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
    input?: InputDecision,
  ) => Promise<boolean>;
  decideApproval: (approval: OrchestrationApproval, decision: "allow" | "deny") => Promise<boolean>;
  transferApprovalOwner: (approvalId: string) => Promise<boolean>;
  answerQuestion: (question: OrchestrationQuestion, body: string) => Promise<boolean>;
  fetchP3Switches: () => Promise<P3FeatureSwitches | null>;
  updateP3Switches: (patch: Partial<P3FeatureSwitches>) => Promise<boolean>;
  reconcileUnknownEffect: (taskId: string, confirmed: boolean) => Promise<void>;
  stopTask: (taskId: string) => Promise<void>;
  retryTask: (taskId: string) => Promise<void>;
  addDiffAnnotation: (taskId: string, filePath: string, startLine: number, endLine: number, body: string) => boolean | Promise<boolean>;
  sendDraftAnnotations: (taskId: string) => void;
  resolveAnnotation: (annotationId: string) => void;
  discardAnnotation: (annotationId: string) => void;
  markReviewViewed: (snapshotId: string, reviewedBlob: string) => Promise<boolean>;
}

let refreshVersion = 0;
export function currentRefreshVersion() { return refreshVersion; }
const catchup = createEventCatchup();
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

export const useOrchestrationStore = create<OrchestrationUiState>((set, get, api) => ({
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
  modelPlanChecks: {},
  approvals: [],
  questions: [],
  ...slotLimitActions(set, get),
  maxConcurrentSlots: 3,
  activeSlots: 0,
  compactDetail: false,
  selectedTaskId: null,
  filter: "all",
  page: "feed",
  searchQuery: "",
  feedRegistry: null,
  taskFlows: null,
  raceArtifacts: null,
  ptyExits: null,
  newRunOpen: false,
  settingsOpen: false,
  annotations: [],
  reconciledTaskIds: [],
  usageSummary: null,
  usageAttributionEpoch: null,
  usageScan: null,
  usageRange: "7d",
  usageFailed: false,
  usageSource: "all",
  usageLoading: false,
  p3Switches: { sshEnvEnabled: false, imBotEnabled: false, externalMcpEnabled: false },

  init: () => get().refresh(),

  refresh: async () => {
    const version = ++refreshVersion;
    catchup.reset();
    const residentTasks = residentSnapshots.begin();
    const readLinks = feedLinks.begin();
    const readFlows = flowOwner.begin();
    const readRaceArtifacts = artifactOwner.begin();
    const readPtyExits = ptyExitOwner.begin();
    const checks = get().modelPlanChecks;
    set({ loading: true, error: null });
    try {
      const snap = await orchestrationSubscribe();
      const previous = get();
      const changed = !!previous.generation && previous.generation !== snap.generation;
      if (version !== refreshVersion || (!changed && BigInt(snap.watermarkSeq) < BigInt(previous.watermarkSeq))) {
        if (version === refreshVersion) {
          invalidateUsageRequests();
          set({ ...clearPrivateUsage(previous), loading: false, connected: false, slotReview: null, slotReceiptSeq: null, pendingSlotRequest: null, usageLoading: false, error: "orch.error.resyncRequired" });
        }
        if (snap.subscriptionId !== previous.subscriptionId) await release(snap.subscriptionId);
        return;
      }
      if (changed || !previous.connected) {
        invalidateUsageRequests();
        set({ ...clearPrivateUsage(previous), usageLoading: false });
      }
      if (changed) set({
        annotations: [], drafts: {}, reconciledTaskIds: [], compactDetail: false, pendingSlotRequest: null,
        selectedTaskId: null, newRunOpen: false, settingsOpen: false, searchQuery: "", page: "feed", filter: "all",
        usageSummary: null, usageAttributionEpoch: null, usageScan: null, usageFailed: false,
      });
      if (previous.subscriptionId !== snap.subscriptionId) void release(previous.subscriptionId);
      const prevSelected = get().selectedTaskId;
      const nextSelected =
        prevSelected && snap.tasks.some((t) => t.id === prevSelected)
          ? prevSelected
          : (snap.tasks[0]?.id ?? null);
      const feedRegistry = readLinks(snap);
      const capabilities = snap.capabilities?.filter((c) => (feedRegistry || c !== "feed.links")
        && (snap.windowLabel === "main" || !["race.create", "race.select", "race.compareArtifact", "gate.create", "handoff.omitted"].includes(c)));
      set({
        loading: false,
        connected: true,
        feedRegistry,
        taskFlows: readFlows(snap),
        raceArtifacts: readRaceArtifacts(snap),
        ptyExits: readPtyExits(snap),
        ...((snap.windowLabel !== "main" || !snap.capabilities?.includes("usage.dispatchAttribution")
          || !snap.capabilities.includes("usage.calendar")) ? clearPrivateUsage(previous) : {}),
        syncedAt: Date.now(),
        subscriptionId: snap.subscriptionId,
        capabilities: localCapabilities(databaseCapabilities(reviewCapabilities(snap, capabilities), snap.windowLabel, snap.settings),
          snap.windowLabel, snap.settings),
        ptyPresets: snap.windowLabel === "main" ? readPtyPresets(snap.settings.ptyPresets) : [],
        acpV2Peer: snap.windowLabel === "main" ? readAcpPeer(snap.settings.acpV2Peer) : null,
        windowLabel: snap.windowLabel ?? "main",
        annotations: snap.annotations ?? get().annotations,
        generation: snap.generation,
        watermarkSeq: snap.watermarkSeq,
        runs: snap.runs,
        tasks: residentTasks(snap, snap.tasks.map((task) => {
          const open = snap.approvals.some((a) => a.taskId === task.id && a.dispatchId === task.activeDispatchId && a.state === "open");
          const ask = snap.questions.some((q) => q.dispatchId === task.activeDispatchId && q.status === "open");
          const ordinary = withoutPtyExit(withoutRaceArtifact(withoutFeedLinks(withoutTaskFlow(task))));
          return { ...ordinary, uiKind: open ? "approve" : ask ? "ask" :
            task.operationId || task.failureReason === "EFFECT_UNKNOWN" ? "unknown" : task.uiKind };
        })),
        modelPlanChecks: reconcileModelPlans(checks, get().modelPlanChecks, snap),
        approvals: snap.approvals,
        questions: snap.questions,
        ...slotSnapshot(snap, previous),
        activeSlots: snap.settings.activeSlots,
        selectedTaskId: nextSelected,
      });
    } catch (err) {
      if (version !== refreshVersion) return;
      invalidateUsageRequests();
      set({
        ...clearPrivateUsage(get()),
        loading: false,
        connected: false, slotReview: null, slotReceiptSeq: null, pendingSlotRequest: null,
        usageLoading: false,
        error: err instanceof Error ? err.message : String(err),
      });
    } finally {
      if (version === refreshVersion) {
        const pending = catchup.finish(get());
        if (pending) void get().syncEventsSince(pending);
      }
    }
  },

  syncEventsSince: async (hint) => {
    const state = get();
    const read = catchup.begin(state, hint);
    if (read === "refresh") return state.refresh();
    if (!read) return;
    try {
      const requestId = "events-since-" + crypto.randomUUID();
      const version = refreshVersion;
      const decision = captureTaskDecision();
      const vault = useVaultStore.getState();
      const resp = await orchestrationRequest<{ events?: { seq: string }[] }>("events.since", {
        generation: state.generation,
        afterSeq: state.watermarkSeq,
      }, requestId);
      if (version !== refreshVersion || !catchup.current(read, get())) return;
      if (resp.ok) {
        const events = resp.result?.events ?? [];
        if (events.length > 0) {
          const readback = decision?.(state, get(), resp, requestId);
          if (readback) return await readback;
          const cursor = checkpointCursor(state, get(), resp, requestId)
            ?? debugEventCursor(state, get(), vault, useVaultStore.getState(), resp, requestId);
          if (cursor !== undefined) set({ watermarkSeq: cursor, syncedAt: Date.now() });
          else await get().refresh();
        }
        return;
      }
      const code = resp.error?.code;
      if (code === "RESYNC_REQUIRED" || code === "PROFILE_CHANGED") {
        await get().refresh();
      }
    } finally {
      const pending = catchup.finish(get(), read);
      if (pending) void get().syncEventsSince(pending);
    }
  },

  dispose: async () => {
    ++refreshVersion;
    catchup.reset();
    invalidateUsageRequests();
    const subId = get().subscriptionId;
    set({ ...clearPrivateUsage(get()), subscriptionId: null, slotReview: null, slotReceiptSeq: null, pendingSlotRequest: null, capabilities: [], acpV2Peer: null, ptyPresets: [], loading: false, usageLoading: false });
    await release(subId);
  },

  selectTask: (taskId) => set({ selectedTaskId: taskId, page: "feed", compactDetail: !!taskId }),
  setFilter: (filter) => set({ filter }),
  setPage: (page) => set({ page }),
  setSearchQuery: (searchQuery) => set({ searchQuery }),
  setNewRunOpen: (newRunOpen) => set({ newRunOpen }),
  setSettingsOpen: (settingsOpen) => {
    if (settingsOpen !== get().settingsOpen) set({ settingsOpen, pendingSlotRequest: null });
  },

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
    const epoch = useVaultStore.getState().securityEpoch;
    const remote = remoteSessionAction(input.remoteCheck) ? input.remoteCheck : undefined;
    const beforeRemote = remote ? get() : null;
    const terminal = ptyPeerRef !== undefined;
    const program = terminal ? ptyProgramOwner(get(), leadAgent, false) : null;
    if (terminal && !program) return false;
    const boundPlan = !!remote || terminal;
    const available = () => {
      const vault = useVaultStore.getState();
      return vault.securityEpoch === epoch && (boundPlan ? vault.state === "unlocked" : vault.state !== "locked")
        && !vault.requiresUnlock && !vault.transitionPending;
    };
    if ((input.delegateBudget || boundPlan) && !available()) return false;
    const subscription = get().subscriptionId;
    const currentPlan = () => !!get().subscriptionId && get().connected && available() && !!planScope(input, get());
    const submit = (requestId?: string) => orchestrationRequest<{ runId: string; taskId?: string; continuedFrom?: string }>(atomic ? "run.plan" : "run.create", {
      ...(atomic ? { requestedScope } : {}),
      ...(acpPeerRef ? { acpPeerRef } : {}),
      ...(ptyPeerRef ? { ptyPeerRef } : {}),
      ...(input.delegateBudget ? { delegateBudget: input.delegateBudget } : {}),
      ...(continuationOf ? { continuationOf } : {}),
      projectId: trimmedProject,
      baseRef: baseRef.trim() || "main",
      objective: trimmed,
      leadAgent: leadAgent.trim() || "Claude Code",
    }, requestId);
    const runResp = terminal ? await ptyRequest(api.subscribe, () => ptyProgramOwner(get(), leadAgent), submit)
      : remote ? await ownedRequest(api.subscribe, () => remotePlanOwner(get(), leadAgent, remote), "remote-plan-", submit)
      : await submit();
    if (!runResp || generation !== get().generation) return false;
    if (boundPlan && (get().subscriptionId !== subscription || !currentPlan())) return false;
    if (!runResp.ok || !runResp.result?.runId || (continuationOf && (
      runResp.result.continuedFrom !== continuationOf.runId || runResp.result.runId === continuationOf.runId || !runResp.result.taskId))) {
      set({ error: runResp.error?.messageKey ?? "Failed to create run" });
      return false;
    }
    const runId = runResp.result.runId;
    if (atomic) {
      if (terminal) {
        const refreshed = await withObservedOwner(api.subscribe, () => ptyProgramOwner(get(), leadAgent, false), async () => {
          await get().refresh();
          return true;
        });
        if (!refreshed) return false;
      } else if (remote) {
        if (!runResp.result.taskId || beforeRemote?.runs.some((r) => r.id === runId)
          || beforeRemote?.tasks.some((t) => t.id === runResp.result?.taskId || t.runId === runId)
          || !await refreshRemote(api.subscribe, get, leadAgent, remote)) return false;
      } else await get().refresh();
      if (generation !== get().generation || (boundPlan && !currentPlan())) return false;
      if (boundPlan) {
        const latest = get();
        const id = runResp.result.taskId;
        const task = latest.tasks.find((item) => item.id === id);
        const run = latest.runs.find((item) => item.id === runId);
        if (!id || !task?.planOnly || task.runId !== runId || task.agentId !== leadAgent
          || run?.projectId !== trimmedProject || run.objective !== trimmed || run.baseRef !== (baseRef.trim() || "main")
          || (remote ? selectedDatabase(task.requestedScope) !== remote || !remoteTaskOwner(latest, id, false)
            : !ptyTaskOwner(latest, id, false) || ptyProgramOwner(latest, leadAgent, false) !== program)) return false;
      }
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

  approvePlan: async (runId, decision, expectedProjectId, expectedBaseRef, approvedScope, delegateReview, attachment, input) => {
    const state = get();
    if (!state.connected) return false;
    const generation = state.generation;
    const params: Record<string, unknown> = { runId, decision };
    if (decision === "approve" && (state.error === "orch.error.inputReceiptMissing" || blockedPlanPreset(state, runId))) return false;
    if (input) {
      const target = inputTarget(state, useVaultStore.getState(), input.target.taskId);
      const grant = inputGrant(input, target);
      if (!grant || !target || runId !== target.runId || expectedProjectId !== target.projectId
        || expectedBaseRef !== target.baseRef || decision !== "approve" || attachment || delegateReview
        || approvedScope?.length !== 1 || approvedScope[0] !== "worktree:read") return false;
      params.worktreeInput = grant;
    }
    const database = decision === "approve" && selectedDatabase(approvedScope);
    const planned = state.tasks.filter((task) => task.runId === runId && task.planOnly);
    const model = approvedScope?.includes("model.request") || planned.some((item) =>
      (item.state === "ready" || item.state === "pending") && item.requestedScope?.includes("model.request"));
    if (decision === "approve" && model) {
      if (input || attachment || delegateReview != null) return false;
      return approveModelPlan(api, runId, expectedProjectId, expectedBaseRef, approvedScope);
    }
    const job = decision === "approve" && localAction(approvedScope);
    const remote = decision === "approve" && (approvedScope?.some(remoteSessionAction)
      || planned.some((task) => task.requestedScope?.some(remoteSessionAction)));
    const originalRemote = remote && planned.length === 1 ? remoteTaskOwner(state, planned[0].id) : null;
    if (remote) {
      const run = state.runs.find((item) => item.id === runId);
      if (!database || !remoteSessionAction(database) || planned.length !== 1 || !originalRemote
        || state.error === "orch.error.sessionReadUnavailable" || !run || run.state !== "active"
        || run.projectId !== expectedProjectId || run.baseRef !== expectedBaseRef
        || input || delegateReview || attachment) return false;
    }
    if (decision === "approve" && (approvedScope?.includes("git.list_branches")
      || planned.some((task) => task.requestedScope?.includes("git.list_branches")))) {
      if (input || attachment || delegateReview != null) return false;
      return approveBranchPlan(api, runId, expectedProjectId, expectedBaseRef, approvedScope);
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
      if (!text || !workspaceAvailable(text, state.capabilities) || state.windowLabel !== "main" || state.loading || planned.length !== 1 || delegateReview
        || state.error === "orch.error.acpUnsynchronized"
        || approvedScope?.length !== 1 || approvedScope[0] !== "worktree:read") return false;
      params.acpPeerRef = text.peerRef;
    }
    if (attachment) {
      const vault = useVaultStore.getState();
      if (!text || !generation || !state.capabilities.includes("acp.document")
        || vault.state === "locked" || vault.requiresUnlock || vault.transitionPending) return false;
      const snapshot = workspacePeer(text);
      if (snapshot && !state.capabilities.includes("acp.workspaceSnapshot")) return false;
      const review = approveDocument(attachment, {
        generation, taskId: planned[0].id, runId, peerRef: text.peerRef,
      }, planned[0].revision, vault.securityEpoch, snapshot);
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
    const delegates = (v: string) => v === "delegate.task" || v === "delegate.status";
    if (decision === "approve" && (delegateReview || approvedScope?.some(delegates)
      || planned.some((task) => task.requestedScope?.some(delegates)))) {
      const plan = delegationReview(planned[0]);
      const vault = useVaultStore.getState();
      const run = state.runs.find((item) => item.id === runId);
      if (state.windowLabel !== "main" || invalidDelegateReview(state.error) || state.loading
        || vault.state === "locked" || vault.requiresUnlock || vault.transitionPending
        || !run || run.state !== "active" || run.projectId !== expectedProjectId || run.baseRef !== expectedBaseRef
        || planned.length !== 1 || !canDelegate(planned[0].agentId, state.capabilities)
        || !delegateReview || !plan || plan.review !== delegateReview || !delegateScope(approvedScope, plan.budget)
        || (plan.budget.childStatus && !state.capabilities.includes("delegate.status"))) return false;
      params.delegateReview = delegateReview;
    }
    if (approvedScope) params.approvedScope = approvedScope;
    if (expectedProjectId) params.expectedProjectId = expectedProjectId;
    if (expectedBaseRef) params.expectedBaseRef = expectedBaseRef;
    const terminal = decision === "approve" && (planned.some(terminalTask) || approvedScope?.includes("pty.review"));
    const submit = (requestId?: string) => orchestrationRequest("run.approve", params, requestId);
    if (terminal) {
      const run = state.runs.find((row) => row.id === runId);
      if (planned.length !== 1 || !run || run.projectId !== expectedProjectId || run.baseRef !== expectedBaseRef
        || !ptyScopes(approvedScope) || input || delegateReview || attachment || !ptyTaskOwner(state, planned[0].id)) return false;
    }
    const resp = terminal ? await ptyRequest(api.subscribe, () => ptyTaskOwner(get(), planned[0].id), submit)
      : remote ? await ownedRequest(api.subscribe, () => remoteTaskOwner(get(), planned[0].id), "remote-approve-", submit)
      : await submit();
    if (!resp) return false;
    if (terminal && resp.ok && (resp.result?.runId !== runId || resp.result.decision !== "approve"
      || resp.result.affectedTasks !== 1)) {
      await get().refresh();
      return false;
    }
    if (generation !== get().generation || (remote && originalRemote !== remoteTaskOwner(get(), planned[0].id))) return false;
    if (input && (resp.error?.code === "IPC" || (resp.ok && (!inputAcknowledged(input, resp.result)
      || !sameInput(input.target, inputTarget(get(), useVaultStore.getState(), input.target.taskId)))))) {
      set({ error: "orch.error.inputReceiptMissing" });
      return false;
    }
    if (directory && resp.ok && (resp.result?.runId !== runId || resp.result?.decision !== decision
      || resp.result?.affectedTasks !== planned.length || resp.result?.directoryApproved !== true)) {
      set({ error: "orch.error.directoryReceiptMissing" });
      return false;
    }
    const missingFile = !acknowledgedDocument(resp.result, attachment);
    if ((text || database || job || delegateReview) && resp.ok && (missingFile || !delegateReceipt(resp.result, runId, decision))) {
      set({ error: text ? "orch.error.acpUnsynchronized" : database || job ? "orch.error.sessionReadUnavailable" : "orch.error.delegateReceiptMissing" });
      return false;
    }
    if (!resp.ok) {
      set({ error: input ? "orch.error.inputRejected" : resp.error?.messageKey ?? "orch.error.planApproveFailed" });
      return false;
    }
    if (remote && database) return !!await refreshRemote(api.subscribe, get, planned[0].agentId, database, planned[0].id);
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

  ...usageSummaryActions(set, get, api.subscribe),
  ...usagePricingActions(set, get, api.subscribe),
  ...usageImportActions(set, get, api.subscribe),
}));

const residentSnapshots = watchResidentSnapshots(useOrchestrationStore);
import.meta.hot?.dispose(residentSnapshots.dispose);
const feedLinks = watchFeedLinks(useOrchestrationStore);
import.meta.hot?.dispose(feedLinks.dispose);
const flowOwner = watchTaskFlows(useOrchestrationStore);
import.meta.hot?.dispose(flowOwner.dispose);
const artifactOwner = watchRaceArtifacts(useOrchestrationStore);
import.meta.hot?.dispose(artifactOwner.dispose);
const ptyExitOwner = watchPtyExits(useOrchestrationStore);
import.meta.hot?.dispose(ptyExitOwner.dispose);
