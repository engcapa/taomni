// Only the original caller can open or approve a selection. An owner
// looking up an interrupted receipt may inspect metadata or withdraw it.
import { invoke } from "@tauri-apps/api/core";
import { readDatabaseHistory } from "./databaseSession";
import { receiptStates, type Audience, type WorkbookRecord } from "./publicWorkbook";
import { fields, time, uuid, type OperationBinding } from "./workerOperation";

export function current(expires: number, seconds: number) {
  const now = Date.now();
  return time(expires) && expires > now && expires <= now + seconds * 1000;
}

type Envelope = OperationBinding & {
  purpose: string;
  status: string;
  context: string;
  subscriptionId: string;
};
type Command = { type: string; [key: string]: unknown };


export function officeWorkerApi(purpose: "publicArchive" | "differences" | "publicWordTable") {
  const endpoint = "orchestration_workbook_session";
  async function send<T>(b: Audience, command: Command, extra: number) {
    const { generation, taskId, dispatchId, subscriptionId, context } = b;
    if (!generation || !subscriptionId || !taskId || !uuid(context)
      || (!dispatchId && command.type !== "history")) throw new Error();
    const reply = await invoke<T & Envelope>(endpoint, {
      request: { generation, taskId, dispatchId, subscriptionId, context, purpose, command },
    });
    const count = command.type === "choose" && reply?.status === "cancelled" ? 0 : extra;
    if (!fields(reply, 7 + count) || reply.purpose !== purpose || reply.context !== context
      || reply.subscriptionId !== subscriptionId || reply.generation !== generation
      || reply.taskId !== taskId || reply.dispatchId !== dispatchId) throw new Error();
    return reply;
  }

  async function dismiss(b: Audience, review?: string) {
    if (review !== undefined && !uuid(review)) throw new Error();
    const reply = await send<{ review: string | null }>(b, review ? { type: "dismiss", review } : { type: "dismiss" }, 1);
    if (reply.status !== "dismissed" || reply.review !== (review ?? null)) throw new Error();
  }

  async function history(b: Audience) {
    const rows = await readDatabaseHistory(b, async <T>(_binding: OperationBinding, command: Command, count: number) => {
      if (command.type !== "history" || count !== 2) throw new Error();
      return send<T>(b, command, 1);
    });
    if (!rows.every((item): item is WorkbookRecord => Object.hasOwn(receiptStates, item.state)
      && item.updatedAtMs >= item.startedAtMs && item.expiresAtMs - item.startedAtMs <= 60000
      && (item.state !== "ready" || item.updatedAtMs < item.expiresAtMs))) throw new Error();
    return rows;
  }

  async function revoke(b: Audience, operationId: string) {
    if (!uuid(operationId)) throw new Error();
    const reply = await send<{ operationId: string }>(b, { type: "cancel", operationId }, 1);
    if (reply.operationId !== operationId || (reply.status !== "revoked" && reply.status !== "cancelling")) throw new Error();
    return reply.status;
  }
  return { send, dismiss, history, revoke };
}
