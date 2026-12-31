// One original window, task, dispatch and subscription. Each channel has
// its own in-memory tickets, IPC command and field for typed decisions.
import { liveRecord, readDatabaseHistory, type DatabaseRecord } from "./databaseSession";
import { operationApi, time, uuid, type OperationBinding } from "./workerOperation";

const states = ["reading", "ready", "consumed", "cancelling", "cancelled", "revoked", "expired", "interrupted", "failed", "unconfirmed"] as const;
export type WorktreeRecord = DatabaseRecord & { state: typeof states[number] };
export const awaitingCollection = liveRecord;
export type WorktreeOwner = OperationBinding & {
  subscriptionId: string;
  runId: string;
  revision: string;
  agentId: string;
};
export interface SealedReview {
  readonly review: string;
  readonly digest: string;
  readonly agentId: string;
  readonly expiresAtMs: number;
}
interface OwnerReply {
  subscriptionId: string;
  revision: string;
  runId: string;
  status: string;
}
type Command = { type: string; [key: string]: unknown };
const api = operationApi("orchestration_workspace_job");

function audience(b: WorktreeOwner) {
  return JSON.stringify([b.generation, b.runId, b.taskId, b.revision, b.dispatchId, b.subscriptionId, b.agentId]);
}

export function worktreeDisclosure<R extends SealedReview>(kind: "selectedList" | "includeGraph") {
  const held = new WeakMap<R, string>();

  async function send<T>(b: WorktreeOwner, step: Command, payloadSize: number) {
    const { generation, taskId, dispatchId, revision, subscriptionId, runId, agentId } = b;
    if (!generation || !taskId || !agentId || !subscriptionId || !runId || !/^[1-9][0-9]{0,18}$/.test(revision)
      || BigInt(revision) > 9223372036854775807n || (!dispatchId && step.type !== "history")) throw new Error();
    const envelope = { revision, subscriptionId, runId, step };
    const command = kind === "includeGraph" ? { type: kind, graph: envelope } : { type: kind, selection: envelope };
    const reply = await api.request<T & OwnerReply>({ generation, taskId, dispatchId }, command, 4 + payloadSize);
    if (reply.revision !== revision || reply.runId !== runId || reply.subscriptionId !== subscriptionId) throw new Error();
    return reply;
  }

  async function dismissToken(b: WorktreeOwner, review: string) {
    const answer = await send<{ review: string }>(b, { type: "dismiss", review }, 1);
    if (answer.status !== "dismissed" || answer.review !== review) throw new Error();
  }

  function take(b: WorktreeOwner, view: R) {
    if (held.get(view) !== audience(b)) throw new Error();
    held.delete(view);
  }

  async function inspect(
    b: WorktreeOwner, step: Command, payloadSize: number, validate: (reply: R) => R, prior?: R,
  ) {
    const expected = audience(b);
    if (prior) take(b, prior);
    const reply = await send<R>(b, step, payloadSize);
    try {
      if (reply.status !== "review" || expected !== audience(b) || reply.agentId !== b.agentId
        || !uuid(reply.review) || typeof reply.digest !== "string" || !/^[0-9a-f]{64}$/.test(reply.digest)
        || !time(reply.expiresAtMs) || reply.expiresAtMs <= Date.now() || reply.expiresAtMs > Date.now() + 60000
        || (prior && (prior.review === reply.review || prior.digest === reply.digest
          || prior.expiresAtMs !== reply.expiresAtMs))) throw new Error();
      const view = validate(reply);
      held.set(view, expected);
      return view;
    } catch {
      if (reply.status === "review" && uuid(reply.review) && expected === audience(b)) {
        void dismissToken(b, reply.review).catch(() => undefined);
      }
      throw new Error();
    }
  }

  async function dismiss(b: WorktreeOwner, view: R) {
    take(b, view);
    await dismissToken(b, view.review);
  }

  async function start(b: WorktreeOwner, view: R, evidence: Record<string, unknown>) {
    take(b, view);
    const { review, digest } = view;
    const answer = await send<{ review: string; digest: string; operationId: string; expiresAtMs: number }>(
      b, { ...evidence, type: "start", review, digest }, 4,
    );
    if (answer.status !== "started" || answer.review !== review || answer.digest !== digest
      || !uuid(answer.operationId) || !time(answer.expiresAtMs) || answer.expiresAtMs <= Date.now()
      || answer.expiresAtMs > view.expiresAtMs) throw new Error();
    return answer.operationId;
  }

  async function withdraw(b: WorktreeOwner, operationId: string) {
    if (!uuid(operationId)) throw new Error();
    const reply = await send<{ operationId: string }>(b, { type: "cancel", operationId }, 1);
    if ((reply.status !== "revoked" && reply.status !== "cancelling") || reply.operationId !== operationId) throw new Error();
    return reply.status;
  }

  async function history(b: WorktreeOwner) {
    const rows = await readDatabaseHistory(b, async <T>(_binding: OperationBinding, command: Command, count: number) => {
      if (command.type !== "history" || count !== 2) throw new Error();
      return send<T>(b, command, 1);
    });
    if (!rows.every((row, index): row is WorktreeRecord => states.some((s) => s === row.state)
      && row.updatedAtMs >= row.startedAtMs && row.expiresAtMs - row.startedAtMs <= 60000
      && (index === 0 || rows[index - 1].updatedAtMs >= row.updatedAtMs)
      && (!liveRecord(row) || row.dispatchId === b.dispatchId)
      && (!(row.state === "ready" || row.state === "consumed") || row.updatedAtMs < row.expiresAtMs))) throw new Error();
    return rows;
  }

  return { inspect, dismiss, start, withdraw, history };
}
