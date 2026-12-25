/**
 * Typed desktop IPC client for `taomni.orchestration.contract.v1` (§3.2, §9.1).
 */
import { invoke } from "@tauri-apps/api/core";
import { useAppStore } from "../../stores/appStore";

export const ORCHESTRATION_PROTOCOL_V1 = "taomni.orchestration.contract.v1" as const;

export interface OrchestrationError {
  code: string;
  retryable: boolean;
  messageKey: string;
  details?: Record<string, unknown>;
}

export interface OrchestrationResponse<T = Record<string, unknown>> {
  ok: boolean;
  requestId: string;
  seq?: string;
  result?: T;
  error?: OrchestrationError;
  next?: string;
}

export interface OrchestrationRun {
  id: string;
  projectId: string;
  baseRef: string;
  objective: string;
  leadAgent: string;
  policyVersion: string;
  state: "active" | "frozen" | "settled" | "archived";
  createdAtMs: number;
}

export interface OrchestrationTask {
  id: string;
  runId: string;
  parentTaskId?: string | null;
  title: string;
  agentId: string;
  branch: string;
  state:
    | "pending"
    | "ready"
    | "running"
    | "waiting_input"
    | "blocked_dependency"
    | "completed"
    | "failed"
    | "circuit_broken"
    | "cancelled";
  activeDispatchId?: string | null;
  attemptCount: number;
  retryFailureStreak: number;
  failureReason?: string | null;
  progressNote?: string | null;
  revision: string;
  createdAtMs: number;
  updatedAtMs: number;
  /** Optional UI projection metadata */
  uiKind?: "approve" | "ask" | "handoff" | "unknown" | "work" | "done" | "dependency";
  summary?: string;
  review?: { id: string; path: string; lines: { line: number; kind: "add" | "del" | "ctx"; text: string }[] };
  /** Disjoint normalized channels. Only single-day usage may carry observedAtMs. */
  usage?: { input: number; cached: number; cacheWrite: number; output: number; nanoUsd?: string; observedAtMs?: number };
  operationId?: string | null;
  retryBlocked?: boolean;
  handoff?: { recipient: string; fields: string[] };
  baseCommit?: string | null;
  dependsOn?: string[];
  requestedScope?: string[];
  slotHeld?: boolean | null;
  dispatchState?: string | null;
}

export interface OrchestrationApproval {
  id: string;
  runId: string;
  taskId: string;
  dispatchId: string;
  targetId: string;
  revision: string;
  state: "open" | "allowed" | "denied" | "expired";
  personOnly: boolean;
  ownerLabel: string;
  ownerRevision: number;
  expiresAtMs?: number | null;
  preview: Record<string, unknown>;
  previewHash: string;
  decision?: string | null;
  reason?: string | null;
  createdAtMs: number;
}

export interface OrchestrationQuestion {
  id: string;
  dispatchId: string;
  taskId?: string;
  body: string;
  allowedResponders: string[];
  deadlineAtMs?: number | null;
  answerBody?: string | null;
  status: "open" | "answered" | "cancelled";
  revision: string;
  createdAtMs: number;
}

export interface OrchestrationSubscriptionSnapshot {
  subscriptionId: string;
  annotations?: import("../../stores/orchestrationStore").DiffAnnotation[];
  capabilities?: string[];
  windowLabel?: string;
  generation: string;
  watermarkSeq: string;
  runs: OrchestrationRun[];
  tasks: OrchestrationTask[];
  approvals: OrchestrationApproval[];
  questions: OrchestrationQuestion[];
  settings: {
    maxConcurrentSlots: number;
    activeSlots: number;
  };
}

function nextRequestId(prefix: string): string {
  return `${prefix}-${crypto.randomUUID()}`;
}

export async function orchestrationRequest<T = Record<string, unknown>>(
  command: string,
  params: Record<string, unknown> = {},
  requestId?: string,
): Promise<OrchestrationResponse<T>> {
  return invoke<OrchestrationResponse<T>>("orchestration_request", {
    request: {
      protocol: ORCHESTRATION_PROTOCOL_V1,
      requestId: requestId ?? nextRequestId(command.replace(/\./g, "-")),
      command,
      params,
    },
  }).catch((err: unknown) => ({ ok: false, requestId: requestId ?? "", error: { code: "IPC", retryable: true, messageKey: String(err) } }));
}

export async function orchestrationSubscribe(): Promise<OrchestrationSubscriptionSnapshot> {
  return invoke<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
}

export async function orchestrationUnsubscribe(subscriptionId: string): Promise<boolean> {
  return invoke<boolean>("orchestration_unsubscribe", { subscriptionId });
}

export interface OpenFleetFeedOptions {
  profile?: string;
  runId?: string;
  taskId?: string;
}

/** Unified entry point replacing all legacy `showAgentsComingSoon` call sites (§9.1). */
export function openFleetFeed(options?: OpenFleetFeedOptions): void {
  const app = useAppStore.getState();
  app.setActiveSideTab("agents");
  app.setSidebarCollapsed(false);
  if (typeof window !== "undefined" && (options?.runId || options?.taskId)) {
    window.dispatchEvent(
      new CustomEvent("taomni:fleet-feed-select", { detail: options }),
    );
  }
}
