/**
 * Zustand store for Taomni Agent Orchestration Platform (Fleet Feed, Diff Review, Usage).
 * Connects to desktop `orchestration_*` IPC (and browser preview stub in web QA).
 */
import { create } from "zustand";
import {
  orchestrationRequest,
  orchestrationSubscribe,
  orchestrationUnsubscribe,
  type OrchestrationApproval,
  type OrchestrationQuestion,
  type OrchestrationRun,
  type OrchestrationTask,
} from "../lib/orchestration/ipc";

export type FeedFilter = "all" | "action" | "running" | "done";
export type FleetPage = "feed" | "usage";

export interface DiffAnnotation {
  id: string;
  taskId: string;
  filePath: string;
  startLine: number;
  endLine: number;
  body: string;
  status: "draft" | "sent" | "outdated" | "resolved";
}

export interface OrchestrationUiState {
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
  selectedTaskId: string | null;
  filter: FeedFilter;
  page: FleetPage;
  searchQuery: string;
  newRunOpen: boolean;
  settingsOpen: boolean;
  annotations: DiffAnnotation[];
  handoffConfirmedIds: string[];
  reconciledTaskIds: string[];

  init: () => Promise<void>;
  refresh: () => Promise<void>;
  dispose: () => Promise<void>;
  selectTask: (taskId: string | null) => void;
  setFilter: (filter: FeedFilter) => void;
  setPage: (page: FleetPage) => void;
  setSearchQuery: (query: string) => void;
  setNewRunOpen: (open: boolean) => void;
  setSettingsOpen: (open: boolean) => void;
  createRunWithTasks: (input: {
    objective: string;
    projectId: string;
    baseRef: string;
    leadAgent: string;
  }) => Promise<boolean>;
  decideApproval: (approval: OrchestrationApproval, decision: "allow" | "deny") => Promise<boolean>;
  answerQuestion: (question: OrchestrationQuestion, body: string) => Promise<boolean>;
  confirmHandoff: (taskId: string) => void;
  reconcileUnknownEffect: (taskId: string, confirmed: boolean) => Promise<void>;
  stopTask: (taskId: string) => Promise<void>;
  retryTask: (taskId: string) => Promise<void>;
  updateMaxSlots: (slots: number) => Promise<boolean>;
  addDiffAnnotation: (taskId: string, filePath: string, startLine: number, endLine: number, body: string) => void;
  sendDraftAnnotations: (taskId: string) => void;
  resolveAnnotation: (annotationId: string) => void;
}

export const useOrchestrationStore = create<OrchestrationUiState>((set, get) => ({
  loading: false,
  connected: true,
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
  selectedTaskId: null,
  filter: "all",
  page: "feed",
  searchQuery: "",
  newRunOpen: false,
  settingsOpen: false,
  annotations: [],
  handoffConfirmedIds: [],
  reconciledTaskIds: [],

  init: async () => {
    if (get().subscriptionId) {
      await get().refresh();
      return;
    }
    await get().refresh();
  },

  refresh: async () => {
    set({ loading: true, error: null });
    try {
      const snap = await orchestrationSubscribe();
      const prevSelected = get().selectedTaskId;
      const nextSelected =
        prevSelected && snap.tasks.some((t) => t.id === prevSelected)
          ? prevSelected
          : (snap.tasks[0]?.id ?? null);
      set({
        loading: false,
        connected: true,
        subscriptionId: snap.subscriptionId,
        generation: snap.generation,
        watermarkSeq: snap.watermarkSeq,
        runs: snap.runs,
        tasks: snap.tasks,
        approvals: snap.approvals,
        questions: snap.questions,
        maxConcurrentSlots: snap.settings.maxConcurrentSlots,
        activeSlots: snap.settings.activeSlots,
        selectedTaskId: nextSelected,
      });
    } catch (err) {
      set({
        loading: false,
        connected: false,
        error: err instanceof Error ? err.message : String(err),
      });
    }
  },

  dispose: async () => {
    const subId = get().subscriptionId;
    if (subId) {
      try {
        await orchestrationUnsubscribe(subId);
      } catch {
        // Ignore teardown errors.
      }
      set({ subscriptionId: null });
    }
  },

  selectTask: (taskId) => set({ selectedTaskId: taskId, page: "feed" }),
  setFilter: (filter) => set({ filter }),
  setPage: (page) => set({ page }),
  setSearchQuery: (searchQuery) => set({ searchQuery }),
  setNewRunOpen: (newRunOpen) => set({ newRunOpen }),
  setSettingsOpen: (settingsOpen) => set({ settingsOpen }),

  createRunWithTasks: async ({ objective, projectId, baseRef, leadAgent }) => {
    const trimmed = objective.trim();
    if (!trimmed) return false;
    const runResp = await orchestrationRequest<{ runId: string }>("run.create", {
      projectId: projectId.trim() || "workspace",
      baseRef: baseRef.trim() || "main",
      objective: trimmed,
      leadAgent: leadAgent.trim() || "Claude Code",
    });
    if (!runResp.ok || !runResp.result?.runId) {
      set({ error: runResp.error?.messageKey ?? "Failed to create run" });
      return false;
    }
    const runId = runResp.result.runId;
    const t1 = await orchestrationRequest<{ taskId: string }>("task.create", {
      runId,
      title: `Analyze & scope: ${trimmed.slice(0, 48)}`,
      agentId: leadAgent,
      dependsOn: [],
      spec: { phase: "analyze" },
      requestedScope: ["worktree:read"],
    });
    const firstId = t1.result?.taskId;
    const t2 = await orchestrationRequest<{ taskId: string }>("task.create", {
      runId,
      title: `Implement changes for ${projectId || "workspace"}`,
      agentId: leadAgent,
      dependsOn: firstId ? [firstId] : [],
      spec: { phase: "implement" },
      requestedScope: ["worktree:read", "worktree:write"],
    });
    const secondId = t2.result?.taskId;
    await orchestrationRequest("task.create", {
      runId,
      title: "Verify tests & diff review",
      agentId: "Codex",
      dependsOn: secondId ? [secondId] : [],
      spec: { phase: "verify" },
      requestedScope: ["worktree:read"],
    });
    set({ newRunOpen: false });
    await get().refresh();
    if (firstId) set({ selectedTaskId: firstId, page: "feed" });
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

  confirmHandoff: (taskId) => {
    set((state) => ({
      handoffConfirmedIds: state.handoffConfirmedIds.includes(taskId)
        ? state.handoffConfirmedIds
        : [...state.handoffConfirmedIds, taskId],
      tasks: state.tasks.map((t) =>
        t.id === taskId ? { ...t, state: "completed", uiKind: "done" } : t,
      ),
    }));
  },

  reconcileUnknownEffect: async (taskId, confirmed) => {
    set((state) => ({
      reconciledTaskIds: state.reconciledTaskIds.includes(taskId)
        ? state.reconciledTaskIds
        : [...state.reconciledTaskIds, taskId],
      tasks: state.tasks.map((t) =>
        t.id === taskId
          ? { ...t, state: confirmed ? "completed" : "failed", uiKind: confirmed ? "done" : "unknown" }
          : t,
      ),
    }));
  },

  stopTask: async (taskId) => {
    await orchestrationRequest("worker.stop", { taskId });
    await get().refresh();
  },

  retryTask: async (taskId) => {
    await orchestrationRequest("worker.retry", { taskId });
    await get().refresh();
  },

  updateMaxSlots: async (slots) => {
    const clamped = Math.max(1, Math.min(16, Math.round(slots)));
    const resp = await orchestrationRequest("settings.update", { maxConcurrentSlots: clamped });
    if (!resp.ok) return false;
    set({ maxConcurrentSlots: clamped, settingsOpen: false });
    return true;
  },

  addDiffAnnotation: (taskId, filePath, startLine, endLine, body) => {
    const trimmed = body.trim();
    if (!trimmed) return;
    const ann: DiffAnnotation = {
      id: `ann-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
      taskId,
      filePath,
      startLine: Math.min(startLine, endLine),
      endLine: Math.max(startLine, endLine),
      body: trimmed,
      status: "draft",
    };
    set((state) => ({ annotations: [...state.annotations, ann] }));
  },

  sendDraftAnnotations: (taskId) => {
    set((state) => ({
      annotations: state.annotations.map((a) =>
        a.taskId === taskId && a.status === "draft" ? { ...a, status: "sent" } : a,
      ),
    }));
  },

  resolveAnnotation: (annotationId) => {
    set((state) => ({
      annotations: state.annotations.map((a) =>
        a.id === annotationId ? { ...a, status: "resolved" } : a,
      ),
    }));
  },
}));
