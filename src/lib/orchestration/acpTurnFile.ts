import { invoke } from "@tauri-apps/api/core";
import { addedInput, knownFiles, validOutput, validFollowUp, type AddedInput, type OfflineAnswer } from "./acpOutput";
import { safeModelText } from "./plainModelText";

const command = "orchestration_acp_background";
const encoder = new TextEncoder();

export type TurnPreview = {
  relative: string;
  digest: string;
  text: string;
  added: AddedInput;
  expiresAtMs: number;
};

export function canAttach(capabilities: string[]) {
  return ["acp.textOutput", "acp.textFollowup", "acp.document", "acp.contextFollowup", "acp.turnDocument"]
    .every((cap) => capabilities.includes(cap));
}

function target(answer: OfflineAnswer) {
  const { generation, runId, taskId, dispatchId, peerRef, revision } = answer;
  return { generation, runId, taskId, dispatchId, peerRef, revision };
}

export function canExtend(capabilities: string[]) {
  return canAttach(capabilities) && capabilities.includes("acp.turnDocumentSeries");
}

function active(answer: OfflineAnswer, series: boolean) {
  return validOutput(answer, answer) && answer.conversation?.canFollow === true && (series || knownFiles(answer).length === 0)
    && answer.conversation.turn < 8 && answer.expiresAtMs > Date.now();
}

function relative(path: unknown): path is string {
  if (!safeModelText(path, 512) || !/\.(txt|md)$/.test(path) || /[\\:*?"<>|\p{Cc}\p{Cf}]/u.test(path)) return false;
  const parts = path.split("/");
  return parts.length <= 16 && parts.every((part) => part && part === part.trim()
    && !part.startsWith(".") && !part.endsWith(".") && encoder.encode(part).length <= 160);
}

function safeText(text: unknown): text is string {
  return safeModelText(text, 4096) && !/[\u2028\u2029\ud800-\udfff]|\r(?!\n)/u.test(text)
    && !/(?:password|passwd|secret|token|api[_-]?key|access[_-]?key|authorization|cookie)["']?\s*[:=]\s*\S/i.test(text)
    && !/\b(?:basic|bearer)\s+\S+|vault:|:\/\/[^/\s@]+:[^/\s@]+@|(?:gh[pousr]_|sk-|xox[baprs]-|AKIA|ASIA)[\w-]{8,}/i.test(text)
    && !/\beyJ[\w-]{6,}\.[\w-]{8,}\.[\w-]{8,}|[?&](?:sig|x-amz-signature|x-goog-signature|access_token)=/i.test(text);
}

export async function pickTurnFile(answer: OfflineAnswer, series = false): Promise<TurnPreview | null> {
  if (!active(answer, series)) throw new Error();
  const scope = target(answer);
  const known = knownFiles(answer);
  const action = known.length ? { type: "pickFollowingFile", review: answer.review, known }
    : { type: "pickTurnFile", review: answer.review };
  const reply = await invoke<Record<string, unknown> | null>(command, {
    request: { ...scope, action },
  });
  if (reply === null) return null;
  if (!reply || typeof reply !== "object" || Array.isArray(reply)
    || Object.keys(reply).length !== 13
    || !Object.entries(scope).every(([key, value]) => Object.hasOwn(reply, key) && reply[key] === value)
    || !["status", "review", "relative", "text", "added", "digest", "expiresAtMs"].every((key) => Object.hasOwn(reply, key))
    || reply.status !== "turnFileReady" || reply.review !== answer.review) throw new Error();
  const { text, digest, relative: name, expiresAtMs, added } = reply;
  if (!addedInput(added, answer.conversation!.turn + 1) || added.turn !== answer.conversation!.turn + 1
    || added.release === answer.conversation?.original?.release || added.release === answer.review
    || known.some((item) => item.release === added.release)) throw new Error();
  try {
    if (!safeText(text) || !relative(name) || typeof digest !== "string" || !/^[a-f0-9]{64}$/.test(digest)
      || typeof expiresAtMs !== "number" || !Number.isSafeInteger(expiresAtMs)
      || expiresAtMs > Math.min(answer.expiresAtMs, Date.now() + 120_000)) throw new Error();
    const data = encoder.encode(text);
    if (added.bytes !== data.length) throw new Error();
    const sum = new Uint8Array(await crypto.subtle.digest("SHA-256", data));
    if (Array.from(sum, (b) => b.toString(16).padStart(2, "0")).join("") !== digest
      || expiresAtMs <= Date.now() || !active(answer, series)) throw new Error();
    return { relative: name, text, digest, added, expiresAtMs };
  } catch {
    void dismissTurnFile(answer, added.release);
    throw new Error();
  }
}

// Revocation is deliberately narrow. A late response cannot cancel a fresh
// selection, and an already queued transfer cannot be replayed or withdrawn here.
export async function dismissTurnFile(answer: OfflineAnswer, release: string) {
  try {
    const ack = await invoke<{ dismissed: boolean }>(command, {
      request: { ...target(answer), action: { type: "dismissTurnFile", review: answer.review, release } },
    });
    return ack?.dismissed === true && Object.keys(ack).length === 1;
  } catch {
    return false;
  }
}

export function turnAction(answer: OfflineAnswer, text: string, preview?: TurnPreview, series = false) {
  const original = answer.conversation?.original;
  const prior = knownFiles(answer);
  if (!validOutput(answer, answer) || !answer.conversation?.canFollow || !validFollowUp(text) || answer.expiresAtMs <= Date.now()) throw new Error();
  if (preview || prior.length) {
    if (!series && (prior.length > 1 || (preview && prior.length))) throw new Error();
    if (preview && (!active(answer, series) || preview.expiresAtMs <= Date.now()
      || preview.expiresAtMs > answer.expiresAtMs || !addedInput(preview.added, answer.conversation.turn + 1)
      || preview.added.turn !== answer.conversation.turn + 1 || preview.added.release === original?.release
      || prior.some((item) => item.release === preview.added.release))) throw new Error();
    const approval = preview
      ? { ...(prior.length ? { kind: "extend", known: prior } : { kind: "add" }),
        added: preview.added, digest: preview.digest, confirmed: true }
      : prior.length > 1 ? { kind: "reuseAll", known: prior, confirmed: true }
        : { kind: "reuse", added: prior[0], confirmed: true };
    return { type: "followTurnFile", review: answer.review, text, confirmed: true, useOriginal: !!original,
      ...(original ? { original } : {}), approval };
  }
  return original
    ? { type: "followContext", review: answer.review, text, confirmed: true, useOriginal: true, original }
    : { type: "followText", review: answer.review, text, confirmed: true };
}
