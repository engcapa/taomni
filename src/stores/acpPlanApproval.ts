import type { StoreApi } from "zustand";
import { acknowledgedDocument, approveDocument, type DocumentDecision } from "../lib/orchestration/acpDocument";
import { readAcpPeer, textApproval, workspaceAvailable, workspacePeer } from "../lib/orchestration/acpPeer";
import {
  orchestrationRequest, type OrchestrationResponse, type OrchestrationSubscriptionSnapshot, type OrchestrationTask,
} from "../lib/orchestration/ipc";
import { fields } from "../lib/orchestration/workerOperation";
import { withObservedOwner } from "./observedOwner";
import type { OrchestrationUiState as State } from "./orchestrationStore";
import { useVaultStore as vault } from "./vaultStore";

function sequence(value: unknown): value is string {
  return typeof value === "string" && /^(0|[1-9]\d{0,19})$/.test(value) && BigInt(value) <= 0xffffffffffffffffn;
}

function eligible(task: OrchestrationTask) {
  return task.planOnly === true && task.parentTaskId == null && (task.state === "ready" || task.state === "pending")
    && task.attemptCount === 0 && task.activeDispatchId == null && sequence(task.revision);
}

// The native offline command permits both Empty and Unlocked. Switching
// between the two still ends the original decision.
function authorized() {
  const user = vault.getState();
  return (user.state === "empty" || user.state === "unlocked") && !user.transitionPending && !user.requiresUnlock;
}

// Keep the picker and text-only approval on the same visible, pending root.
// Core independently verifies the program, checkout and file handles.
export function acpPlanOwner(state: State, taskId: string) {
  if (!state.connected || state.loading || state.error !== null || !state.subscriptionId || !state.generation
    || state.windowLabel !== "main" || state.selectedTaskId !== taskId || state.page !== "feed"
    || state.newRunOpen || state.settingsOpen || typeof document === "undefined" || document.hidden
    || !authorized() || !sequence(state.watermarkSeq) || !state.capabilities.includes("run.approve")) return null;
  const matching = state.tasks.filter((task) => task.id === taskId);
  const task = matching[0];
  if (matching.length !== 1 || !task || !eligible(task)
    || state.tasks.some((row) => row.id !== taskId && row.runId === task.runId)) return null;
  const peer = textApproval(task, state.acpV2Peer);
  if (!peer || !workspaceAvailable(peer, state.capabilities)) return null;
  const rows = state.runs.filter((run) => run.id === task.runId);
  const run = rows[0];
  if (rows.length !== 1 || !run || run.state !== "active" || run.leadAgent !== task.agentId) return null;
  const security = vault.getState();
  return JSON.stringify([state.generation, state.subscriptionId, security.state, security.securityEpoch,
    run.id, run.createdAtMs, run.projectId, run.baseRef, run.objective, run.policyVersion,
    task.id, task.createdAtMs, task.revision, task.baseCommit, task.state, task.title, task.branch, peer.peerRef,
    peer.name, peer.version, peer.isolation]);
}

export function acpDocumentOwner(state: State, taskId: string) {
  if (!state.capabilities.includes("acp.document")
    || (workspacePeer(state.acpV2Peer) && !state.capabilities.includes("acp.workspaceSnapshot"))) return null;
  return acpPlanOwner(state, taskId);
}

interface Check {
  generation: string;
  runId: string;
  taskId: string;
  status: "pending" | "received" | "unknown";
  acceptedSeq?: string;
}

export type AcpPlanChecks = Readonly<Record<string, Check>>;
export const acpPlanKey = (generation: string, runId: string) => JSON.stringify([generation, runId]);

// A view can disappear before a decision returns. Retain only the IDs and
// status, never a peer, ticket, selection, file contents or capability.
export function reconcileAcpPlans(
  started: AcpPlanChecks, current: AcpPlanChecks, snap: OrchestrationSubscriptionSnapshot, previous: string | null,
): AcpPlanChecks {
  if (!Object.keys(current).length) return current;
  const allowed = authorized() && snap.windowLabel === "main" && !!snap.subscriptionId && snap.subscriptionId !== previous
    && snap.capabilities?.includes("run.approve") && sequence(snap.watermarkSeq);
  return Object.fromEntries(Object.entries(current).filter(([key, check]) => {
    if (check.status === "pending") return true;
    if (check.generation !== snap.generation) return false;
    if (!allowed || started[key] !== check) return true;
    const rows = snap.tasks.filter((row) => row.id === check.taskId);
    const task = rows[0];
    if (rows.length !== 1 || !task || task.runId !== check.runId || task.agentId !== "acp-v2") return true;
    if (check.status === "received") {
      return task.planOnly !== false || !check.acceptedSeq || BigInt(snap.watermarkSeq) < BigInt(check.acceptedSeq);
    }
    if (task.planOnly === false) return false;
    const peer = textApproval(task, readAcpPeer(snap.settings.acpV2Peer));
    return !eligible(task) || !peer || !workspaceAvailable(peer, snap.capabilities ?? []);
  }));
}

const unknown = "orch.error.acpUnsynchronized";

function receipt(
  reply: OrchestrationResponse, requestId: string, runId: string, before: string, expected?: Pick<DocumentDecision, "workspace">,
) {
  if (reply?.requestId !== requestId) return unknown;
  const result = reply.result;
  const error = reply.error;
  if (expected && reply.ok === false && fields(reply, 3) && error && error.retryable === false
    && ((error.code === "PREVIEW_STALE" && error.messageKey === "orch.error.acpDocumentChanged")
      || (error.code === "SCOPE_DENIED" && error.messageKey === "orch.error.acpDocumentDenied"))) return error.messageKey;
  if (reply.ok !== true || !fields(reply, 5) || reply.next !== "observe_run"
    || !sequence(reply.seq) || BigInt(reply.seq) <= BigInt(before)
    || !result || !fields(result, expected?.workspace ? 5 : expected ? 4 : 3)
    || result.runId !== runId || result.decision !== "approve" || result.affectedTasks !== 1
    || !acknowledgedDocument(result, expected)) return unknown;
  return null;
}

export async function approveAcpPlan(
  store: StoreApi<State>, runId: string, project?: string, base?: string, scope?: string[], attachment?: DocumentDecision,
) {
  const state = store.getState();
  const id = state.selectedTaskId;
  const run = state.runs.find((row) => row.id === runId);
  const task = state.tasks.find((row) => row.id === id && row.runId === runId);
  const peer = textApproval(task, state.acpV2Peer);
  if (!id || !task || !run || !peer || run.projectId !== project || run.baseRef !== base
    || scope?.length !== 1 || scope[0] !== "worktree:read") return false;
  const read = () => (attachment ? acpDocumentOwner : acpPlanOwner)(store.getState(), id);
  const original = read();
  const key = acpPlanKey(state.generation, runId);
  if (!original || state.acpPlanChecks[key]) return false;
  const review = attachment && approveDocument(attachment, {
    generation: state.generation, taskId: id, runId, peerRef: peer.peerRef,
  }, task.revision, vault.getState().securityEpoch, workspacePeer(peer));
  if (attachment && !review) return false;
  const bundle = attachment?.workspace;
  const expected = attachment && { workspace: bundle && { reviewRef: bundle.reviewRef, entries: [...bundle.entries] } };
  const entry: Check = { generation: state.generation, runId, taskId: id, status: "pending" };
  store.setState({ acpPlanChecks: { ...state.acpPlanChecks, [key]: entry } });
  let outcome = null;
  try {
    if (read() === original) {
      outcome = await withObservedOwner(store.subscribe, read, async () => {
        const requestId = "approve-acp-" + crypto.randomUUID();
        const reply = await orchestrationRequest("run.approve", {
          runId, decision: "approve", expectedProjectId: project, expectedBaseRef: base,
          approvedScope: [...scope], acpPeerRef: peer.peerRef, ...(review ? { acpDocumentReview: review } : {}),
        }, requestId);
        return { error: receipt(reply, requestId, runId, state.watermarkSeq, expected), seq: reply?.seq };
      });
    }
  } catch {
    // A transport failure is never evidence of rejection or authority to retry.
  }
  const current = store.getState();
  if (current.acpPlanChecks[key] !== entry) return false;
  const checks = { ...current.acpPlanChecks };
  const here = read() === original;
  if (!here || !outcome) {
    if (state.generation !== current.generation) delete checks[key];
    else checks[key] = { ...entry, status: "unknown" };
    store.setState({ acpPlanChecks: checks });
    return false;
  }
  if (outcome.error) {
    checks[key] = { ...entry, status: "unknown" };
    store.setState({ acpPlanChecks: checks, error: outcome.error });
    return false;
  }
  checks[key] = { ...entry, status: "received", acceptedSeq: outcome.seq };
  store.setState({ acpPlanChecks: checks });
  if (read() !== original) return false;
  await store.getState().refresh();
  return true;
}
