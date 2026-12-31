// One original workspace task and owner. A Worker can supply only the
// operation ID. The folder and member names never enter session history.
import { liveRecord, readDatabaseHistory, type DatabaseRecord } from "./databaseSession";
import { sensitive } from "./publicDisclosureNames";
import { fields, operationApi, time, uuid, type OperationBinding } from "./workerOperation";

export const selectedListStates = {
  reading: "orchestration.selectedListReading",
  ready: "orchestration.selectedListReady",
  consumed: "orchestration.selectedListConsumed",
  cancelling: "orchestration.selectedListCancelling",
  cancelled: "orchestration.selectedListCancelled",
  revoked: "orchestration.selectedListRevoked",
  expired: "orchestration.selectedListExpired",
  interrupted: "orchestration.selectedListInterrupted",
  failed: "orchestration.selectedListFailure",
  unconfirmed: "orchestration.selectedListUnknown",
} as const;

export type DirectoryRecord = DatabaseRecord & { state: keyof typeof selectedListStates };
export const awaitingCollection = liveRecord;
export type DirectoryOwner = OperationBinding & {
  subscriptionId: string;
  runId: string;
  revision: string;
  agentId: string;
};
export type Category = "regular-file" | "directory";
export interface DirectoryChoice { relative: string; kind: Category; maximum: number }
export interface DirectoryReview {
  readonly review: string;
  readonly digest: string;
  readonly agentId: string;
  readonly expiresAtMs: number;
  readonly folder: Readonly<DirectoryChoice>;
  readonly names: readonly string[];
}
interface OwnerReply {
  subscriptionId: string;
  revision: string;
  runId: string;
  status: string;
}
type Command = { type: string; [key: string]: unknown };
const api = operationApi("orchestration_workspace_job");
const held = new WeakMap<DirectoryReview, string>();
const secret = /secret|key|token|password|passphrase|passwd|credential|private|accesscode|auth|vault|cookie|session|ssh|wallet|netrc|kubeconfig|shadow|id_rsa|id_ecdsa|id_ed25519|ghp_|github_pat_|sk-|bearer|xoxb|aiza|\.(?:p12|pfx|env|jks|kdbx|pem)/i;

function name(raw: unknown): raw is string {
  return typeof raw === "string" && /^[A-Za-z0-9][A-Za-z0-9._-]{0,95}$/.test(raw)
    && !raw.includes("..") && !raw.endsWith(".") && !secret.test(raw);
}

export function validChoice(choice: DirectoryChoice): boolean {
  return fields(choice, 3) && (choice.relative === "." || name(choice.relative))
    && (choice.kind === "regular-file" || choice.kind === "directory")
    && Number.isInteger(choice.maximum) && choice.maximum >= 1 && choice.maximum <= 32;
}

function publicSeries(values: readonly string[]) {
  let full = "";
  let stems = "";
  for (const text of values) {
    if (sensitive.test(text)) return false;
    const end = text.lastIndexOf(".");
    full += text.replace(/[^a-z0-9]/gi, "");
    stems += (end < 0 ? text : text.slice(0, end)).replace(/[^a-z0-9]/gi, "");
  }
  return !sensitive.test(full) && !sensitive.test(stems);
}

function reviewed(input: DirectoryChoice, result: DirectoryReview) {
  const folder = result.folder;
  return uuid(result.review) && typeof result.digest === "string" && /^[0-9a-f]{64}$/.test(result.digest)
    && time(result.expiresAtMs) && result.expiresAtMs > Date.now() && result.expiresAtMs <= Date.now() + 60000
    && validChoice(folder) && folder.relative === input.relative && folder.kind === input.kind && folder.maximum === input.maximum
    && Array.isArray(result.names) && result.names.length <= folder.maximum
    && Array.from(result.names).every((n, i) => name(n) && (!i || result.names[i - 1] < n))
    && publicSeries(result.names);
}

function audience(b: DirectoryOwner) {
  return JSON.stringify([b.generation, b.runId, b.taskId, b.revision, b.dispatchId, b.subscriptionId, b.agentId]);
}

async function send<T>(b: DirectoryOwner, step: Command, payloadSize: number) {
  const { generation, taskId, dispatchId, revision, subscriptionId, runId, agentId } = b;
  if (!generation || !taskId || !agentId || !subscriptionId || !runId || !/^[1-9][0-9]{0,18}$/.test(revision)
    || BigInt(revision) > 9223372036854775807n || (!dispatchId && step.type !== "history")) throw new Error();
  const reply = await api.request<T & OwnerReply>({ generation, taskId, dispatchId }, {
    type: "selectedList", selection: { revision, subscriptionId, runId, step },
  }, 4 + payloadSize);
  if (reply.revision !== revision || reply.runId !== runId || reply.subscriptionId !== subscriptionId) throw new Error();
  return reply;
}

async function dismissToken(b: DirectoryOwner, review: string) {
  const answer = await send<{ review: string }>(b, { type: "dismiss", review }, 1);
  if (answer.status !== "dismissed" || answer.review !== review) throw new Error();
}

export async function inspectDirectory(b: DirectoryOwner, chosen: DirectoryChoice) {
  if (!validChoice(chosen)) throw new Error();
  const input = { ...chosen };
  const expected = audience(b);
  const reply = await send<DirectoryReview>(b, { type: "inspect", folder: input, inspectNames: true }, 6);
  if (reply.status !== "review" || expected !== audience(b) || reply.agentId !== b.agentId || !reviewed(input, reply)) {
    if (reply.status === "review" && uuid(reply.review) && expected === audience(b)) {
      void dismissToken(b, reply.review).catch(() => undefined);
    }
    throw new Error();
  }
  const view: DirectoryReview = Object.freeze({
    review: reply.review, agentId: reply.agentId, digest: reply.digest, expiresAtMs: reply.expiresAtMs,
    folder: Object.freeze(input), names: Object.freeze([...reply.names]),
  });
  held.set(view, expected);
  return view;
}

function take(b: DirectoryOwner, view: DirectoryReview) {
  if (held.get(view) !== audience(b)) throw new Error();
  held.delete(view);
}

export async function dismissDirectory(b: DirectoryOwner, view: DirectoryReview) {
  take(b, view);
  await dismissToken(b, view.review);
}

export async function allowDirectory(
  b: DirectoryOwner, view: DirectoryReview, publicNames: boolean, shareOnce: boolean,
) {
  if (!publicNames || !shareOnce || b.agentId !== view.agentId || !reviewed(view.folder, view)) throw new Error();
  take(b, view);
  const { review, digest, folder, names } = view;
  const answer = await send<{ review: string; digest: string; operationId: string; expiresAtMs: number }>(
    b, { type: "start", review, digest, folder, names, publicNames: true, shareOnce: true }, 4,
  );
  if (answer.status !== "started" || answer.review !== review || answer.digest !== digest
    || !uuid(answer.operationId) || !time(answer.expiresAtMs) || answer.expiresAtMs <= Date.now()
    || answer.expiresAtMs > view.expiresAtMs) throw new Error();
  return answer.operationId;
}

export async function withdrawDirectory(b: DirectoryOwner, operationId: string) {
  if (!uuid(operationId)) throw new Error();
  const reply = await send<{ operationId: string }>(b, { type: "cancel", operationId }, 1);
  if ((reply.status !== "revoked" && reply.status !== "cancelling") || reply.operationId !== operationId) throw new Error();
  return reply.status;
}

export async function directoryHistory(b: DirectoryOwner) {
  const rows = await readDatabaseHistory(b, async <T>(_binding: OperationBinding, command: Command, count: number) => {
    if (command.type !== "history" || count !== 2) throw new Error();
    return send<T>(b, command, 1);
  });
  if (!rows.every((row, index): row is DirectoryRecord => Object.hasOwn(selectedListStates, row.state)
    && row.updatedAtMs >= row.startedAtMs && row.expiresAtMs - row.startedAtMs <= 60000
    && (index === 0 || rows[index - 1].updatedAtMs >= row.updatedAtMs)
    && (!liveRecord(row) || row.dispatchId === b.dispatchId)
    && (!(row.state === "ready" || row.state === "consumed") || row.updatedAtMs < row.expiresAtMs))) throw new Error();
  return rows;
}
