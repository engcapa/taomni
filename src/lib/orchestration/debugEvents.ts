// Verified database, object, directory, DOCX, DAP and marked header events update private receipts. Replacing the
// subscription in response to that very receipt would revoke its owner.
// The panel reads authoritative status separately. Never infer a grant,
// a debugger result or a change of task state from a notification.
import type { OrchestrationResponse, OrchestrationRun, OrchestrationTask } from "./ipc";
import { canApproveLocal, debugStep, headerNavigation, headerRename, localAction, includeGraph, selectedDirectory, publicArchive, publicDirectory, publicWordTable } from "./localPlan";
import { databaseTask, hbaseFlagsAction, objectPathsAction, redisScoresAction, selectedDatabase } from "./databaseSession";
import { fields, time, uuid } from "./workerOperation";

interface Snapshot {
  connected: boolean;
  loading: boolean;
  error: string | null;
  windowLabel: string;
  subscriptionId: string | null;
  generation: string;
  watermarkSeq: string;
  selectedTaskId: string | null;
  tasks: OrchestrationTask[];
  runs: OrchestrationRun[];
  capabilities: string[];
}

interface Security {
  state: string;
  transitionPending: boolean;
  requiresUnlock: boolean;
  securityEpoch: number;
}

const unlocked = (v: Security) => v.state === "unlocked" && !v.transitionPending && !v.requiresUnlock;
const decimal = (value: unknown): value is string => typeof value === "string"
  && /^(?:0|[1-9][0-9]{0,18})$/.test(value) && BigInt(value) <= 9223372036854775807n;

function map(value: unknown, length: number): value is Record<string, unknown> {
  return fields(value, length);
}

const transitions = new Map<string, readonly string[]>([
  ["reading", ["ready", "cancelling", "failed", "revoked", "cancelled", "unconfirmed", "expired"]],
  ["ready", ["consumed", "revoked", "expired"]],
  ["cancelling", ["cancelled", "revoked", "failed", "unconfirmed", "expired"]],
  ["consumed", []], ["failed", []], ["revoked", []], ["cancelled", []], ["unconfirmed", []], ["expired", []],
]);

/** Return a cursor only for a complete batch for the selected active
 * owner. All omissions, redactions, mixed events and gaps require the
 * existing full refresh. An event revision is a dispatch epoch here. */
export function debugEventCursor(
  snapshot: Snapshot, current: Snapshot, vault: Security, latest: Security,
  response: OrchestrationResponse<{ events?: unknown[] }>, requestId: string,
): string | undefined {
  if (snapshot !== current || !snapshot.connected || snapshot.loading || snapshot.error
    || snapshot.windowLabel !== "main" || !snapshot.subscriptionId || !snapshot.generation
    || !decimal(snapshot.watermarkSeq) || !snapshot.selectedTaskId
    || !unlocked(vault) || !unlocked(latest) || vault.securityEpoch !== latest.securityEpoch
    || response.ok !== true || !fields(response, 4) || response.requestId !== requestId
    || !decimal(response.seq) || !fields(response.result, 1)) return;
  const events = response.result?.events;
  if (!Array.isArray(events) || events.length < 1 || events.length > 3
    || BigInt(snapshot.watermarkSeq) + BigInt(events.length) !== BigInt(response.seq)) return;
  const selected = snapshot.tasks.filter((task) => task.id === snapshot.selectedTaskId);
  const task = selected[0];
  const database = selectedDatabase(task?.requestedScope);
  const action = database === hbaseFlagsAction || database === objectPathsAction || database === redisScoresAction
    ? database : localAction(task?.requestedScope);
  const selection = action === hbaseFlagsAction || action === objectPathsAction || action === redisScoresAction;
  const preview = action === "lsp.rename";
  if (!selection && !preview && action !== publicDirectory && action !== includeGraph && action !== selectedDirectory && action !== publicArchive && action !== publicWordTable && action !== debugStep && action !== "lsp.definition" && action !== "lsp.references") return;
  const headerJob = !selection && action !== debugStep && action !== includeGraph && action !== selectedDirectory && action !== publicArchive && action !== publicWordTable && action !== publicDirectory;
  if (headerJob && !snapshot.capabilities.includes(preview ? headerRename : headerNavigation)) return;
  if (selected.length !== 1 || !task || task.planOnly || task.state !== "running" || task.dispatchState !== "active"
    || task.slotHeld !== true || !task.activeDispatchId || !task.runId || task.operationId
    || !(selection ? databaseTask(task, snapshot.capabilities)
      : canApproveLocal(task, snapshot.capabilities, action))
    || snapshot.tasks.some((item) => item !== task && item.activeDispatchId === task.activeDispatchId)
    || snapshot.runs.filter((run) => run.id === task.runId).length !== 1
    || !snapshot.runs.some((run) => run.id === task.runId && run.state === "active")) return;

  let cursor = BigInt(snapshot.watermarkSeq);
  let epoch: string | undefined;
  let operation: string | undefined;
  let view: string | undefined;
  let previous: string | undefined;
  for (const event of events) {
    cursor++;
    if (!map(event, 8) || event.seq !== String(cursor) || event.generation !== snapshot.generation
      || event.eventType !== "domain.session.operation" || event.runId !== task.runId || event.entityId !== task.activeDispatchId
      || !decimal(event.revision) || event.revision === "0" || (epoch && epoch !== event.revision)
      || typeof event.createdAtMs !== "number" || !time(event.createdAtMs)) return;
    const item = event.projection;
    if (!map(item, headerJob ? 4 : 3) || item.action !== action || typeof item.operationId !== "string" || !uuid(item.operationId)
      || (operation && operation !== item.operationId) || typeof item.state !== "string" || !transitions.has(item.state)
      || (previous && !transitions.get(previous)?.includes(item.state))) return;
    if (headerJob) {
      if (preview ? item.view !== "publicRename" : item.view !== "publicHeader" && item.view !== "publicHeaders") return;
      if (typeof item.view !== "string" || (view && view !== item.view)
        || !snapshot.capabilities.includes("lsp." + item.view)) return;
      view = item.view;
    }
    operation = item.operationId;
    previous = item.state;
    epoch = event.revision;
  }
  return String(cursor);
}
