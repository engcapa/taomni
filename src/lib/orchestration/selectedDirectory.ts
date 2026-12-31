// One original workspace task and owner. A Worker can supply only the
// operation ID. The folder and member names never enter session history.
import { worktreeDisclosure, type WorktreeOwner, type WorktreeRecord } from "./worktreeDisclosure";
export { awaitingCollection } from "./worktreeDisclosure";
import { sensitive } from "./publicDisclosureNames";
import { fields, time, uuid } from "./workerOperation";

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

export type DirectoryRecord = WorktreeRecord;
export type DirectoryOwner = WorktreeOwner;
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
const channel = worktreeDisclosure<DirectoryReview>("selectedList");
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

export async function inspectDirectory(b: DirectoryOwner, chosen: DirectoryChoice) {
  if (!validChoice(chosen)) throw new Error();
  const input = { ...chosen };
  return channel.inspect(b, { type: "inspect", folder: input, inspectNames: true }, 6, (reply) => {
    if (!reviewed(input, reply)) throw new Error();
    return Object.freeze({
      review: reply.review, agentId: reply.agentId, digest: reply.digest, expiresAtMs: reply.expiresAtMs,
      folder: Object.freeze(input), names: Object.freeze([...reply.names]),
    });
  });
}

export async function allowDirectory(
  b: DirectoryOwner, view: DirectoryReview, publicNames: boolean, shareOnce: boolean,
) {
  if (!publicNames || !shareOnce || b.agentId !== view.agentId || !reviewed(view.folder, view)) throw new Error();
  return channel.start(b, view, { folder: view.folder, names: view.names, publicNames: true, shareOnce: true });
}

export const dismissDirectory = channel.dismiss;
export const withdrawDirectory = channel.withdraw;
export const directoryHistory = channel.history;
