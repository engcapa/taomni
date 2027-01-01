// Handoff previews belong to one source and one receiving task. A list
// refresh may replace its subscription after prepare, but only the actual
// review for this pair can continue on that new subscription. The
// MariaDB picker also requires the original subscription in useTaskHandoff.
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import {
  handoffFields, handoffRecipientIdentity, handoffSourceAllowed, handoffSourceFields, handoffTarget, type HandoffPreview,
} from "../../lib/orchestration/taskHandoff";
import type { useOrchestrationStore } from "../../stores/orchestrationStore";

type State = ReturnType<typeof useOrchestrationStore.getState>;

export function taskBinding(task: OrchestrationTask) {
  return JSON.stringify([task.runId, task.id, task.revision, task.createdAtMs, task.updatedAtMs, task.state,
    task.agentId, task.activeDispatchId, task.attemptCount, task.slotHeld, task.dispatchState, task.requestedScope,
    task.handoffSource, task.handoffTarget, task.operationId, task.parentTaskId, task.planOnly, task.failureReason]);
}

function unique(tasks: OrchestrationTask[], task: OrchestrationTask) {
  return tasks.filter((row) => row.id === task.id).length === 1 &&
    (!task.activeDispatchId || !tasks.some((row) => row.id !== task.id && row.activeDispatchId === task.activeDispatchId));
}

export function handoffOwner(state: State, source: OrchestrationTask, generation: string | null) {
  if (!generation || !state.connected || !state.subscriptionId || state.error || state.generation !== generation ||
    state.windowLabel !== "main" || state.page !== "feed" || state.selectedTaskId !== source.id ||
    !handoffSourceAllowed(source) || !unique(state.tasks, source)) return false;
  const runs = state.runs.filter((row) => row.id === source.runId);
  const current = state.tasks.find((row) => row.id === source.id);
  return runs.length === 1 && runs[0].state === "active" && !!current && taskBinding(current) === taskBinding(source);
}

export function handoffRecipients(tasks: OrchestrationTask[], source: OrchestrationTask) {
  const ids = new Set<string>();
  const dispatches = new Set<string>();
  const duplicateIds = new Set<string>();
  const duplicateDispatches = new Set<string>();
  for (const row of tasks) {
    if (ids.has(row.id)) duplicateIds.add(row.id);
    ids.add(row.id);
    if (row.activeDispatchId) {
      if (dispatches.has(row.activeDispatchId)) duplicateDispatches.add(row.activeDispatchId);
      dispatches.add(row.activeDispatchId);
    }
  }
  return tasks.filter((row) => !duplicateIds.has(row.id) &&
    (!row.activeDispatchId || !duplicateDispatches.has(row.activeDispatchId)) && handoffTarget(source, row));
}

export function matchingRecipient(state: State, source: OrchestrationTask, targetId: string, binding: string) {
  const target = state.tasks.find((row) => row.id === targetId);
  return !!target && unique(state.tasks, target) && handoffTarget(source, target) && taskBinding(target) === binding;
}

type Summary = OrchestrationTask["handoff"];

export function precedingSummary(state: State, summary: Summary) {
  return JSON.stringify([state.subscriptionId, summary ?? null]);
}

export function observedReview(summary: Summary, preview: HandoffPreview) {
  const fields = preview.selection.fields;
  return !!summary && summary.handoffId === preview.handoffId && summary.sourceTaskId === preview.sourceTaskId &&
    summary.recipient === preview.targetThread && summary.deliveryState === "awaiting_confirmation" &&
    summary.deliveryId == null && Array.isArray(summary.fields) && summary.fields.length === fields.length &&
    fields.every((field, index) => summary.fields[index] === field) &&
    (summary.omittedCount === undefined || summary.omittedCount === preview.omittedRanges.length);
}

// Keep only a bounded identity for the approved field IDs. Never retain
// field values, issue details, source operation or review text on lock.
const identifiers: readonly string[] = [...handoffFields, "readIssue", "mysqlReadIssue", "mariadbReadIssue"];

export function fieldMask(fields: readonly string[]) {
  if (!Array.isArray(fields) || !fields.length || fields.length > handoffFields.length + 1) return 0;
  let mask = 0;
  let last = -1;
  for (const field of fields) {
    const index = identifiers.indexOf(field);
    // All three diagnostic fields occupy one mutually exclusive slot.
    if (index <= last || last >= handoffFields.length) return 0;
    mask |= 1 << index;
    last = index;
  }
  return mask;
}

export interface ExpectedDelivery {
  mask: number;
  handoffId: string;
  recipient: string;
  deliveryId?: string;
}

// The list projects only one row. Retain a bounded set of identities for
// this mounted source, even across gaps. Only its latest receipt can recur.
export function rememberAcknowledgment(recent: ExpectedDelivery[], summary: NonNullable<Summary>) {
  if (!summary.handoffId || !summary.deliveryId || summary.handoffId === recent[0]?.handoffId) return;
  recent.unshift({ handoffId: summary.handoffId, deliveryId: summary.deliveryId,
    recipient: summary.recipient, mask: fieldMask(summary.fields) });
  if (recent.length > 20) recent.pop();
}

export function conflictsWithAcknowledgment(source: OrchestrationTask, summary: Summary,
  recent: readonly ExpectedDelivery[], tasks: OrchestrationTask[]) {
  if (!summary) return false;
  const prior = recent.find((entry) =>
    summary.handoffId === entry.handoffId || summary.deliveryId === entry.deliveryId);
  return !!prior && (prior !== recent[0] || summary.deliveryState !== "injected" ||
    !matchingDelivery(source, summary, prior, tasks));
}

// A subscription event can beat the command reply. Check both identifiers
// when a receipt was already observed. Never render unverified delivery text.
export function matchingDelivery(source: OrchestrationTask, summary: Summary, expected: ExpectedDelivery | null,
  tasks: OrchestrationTask[]) {
  const sourceId = source.id;
  const mask = summary && fieldMask(summary.fields);
  if (!mask || (summary?.omittedCount !== undefined && summary.omittedCount !== 0)) return false;
  if (!summary || summary.sourceTaskId !== sourceId || typeof summary.handoffId !== "string" ||
    !/^ho-[a-f0-9]{32}$/.test(summary.handoffId) || typeof summary.deliveryId !== "string" ||
    !/^del-[a-f0-9]{32}$/.test(summary.deliveryId) || typeof summary.recipient !== "string" ||
    !summary.recipient || summary.recipient === sourceId ||
    (summary.deliveryState !== "pending" && summary.deliveryState !== "injected")) return false;
  const recipients = tasks.filter((row) => row.id === summary.recipient);
  if (recipients.length !== 1 || !handoffRecipientIdentity(source, recipients[0])) return false;
  const allowed: readonly string[] = handoffSourceFields(source);
  if (!summary.fields.every((field) => allowed.includes(field))) return false;
  return !expected || (mask === expected.mask && summary.handoffId === expected.handoffId && summary.recipient === expected.recipient &&
    (!expected.deliveryId || summary.deliveryId === expected.deliveryId));
}
