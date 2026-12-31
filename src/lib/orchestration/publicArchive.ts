// The main window approves an ordered projection of logical ZIP names.
// No source path, destination, extraction selector or file body can be sent.
import { current, officeWorkerApi } from "./officeWorkerApi";
import type { Audience } from "./publicWorkbook";
import { fields, uuid } from "./workerOperation";

const { send, dismiss, history, revoke } = officeWorkerApi("publicArchive");
export { dismiss as dismissArchive, history as archiveHistory, revoke as revokeArchive };
export const maxArchiveSelection = 16;
const encoder = new TextEncoder();

export interface Member { path: string; bytes: number }
export interface Inventory { name: string; bytes: number; digest: string; entries: Member[] }
export interface ChosenArchive {
  review: string;
  context: string;
  expiresAtMs: number;
  file: Inventory;
}
export interface ArchiveDisclosure extends ChosenArchive {
  proposal: string;
  runId: string;
  agentId: string;
  memberNumbers: number[];
  entries: Member[];
}

const sensitive = /credential|accesskey|private|token|secret|bearer|pass(?:word|code|phrase|wd)|auth|cookie|vault|api[_-]?key|ssh|otp|session|wallet|recovery|kubeconfig|netrc|shadow|id_(?:rsa|ecdsa|ed25519)|[0-9]{8}/i;

function stem(value: string) {
  return /^[A-Za-z0-9](?:[A-Za-z0-9_-]{0,18}[A-Za-z0-9])?$/.test(value)
    && !sensitive.test(value) && !/^(?:con|prn|aux|nul|com[1-9]|lpt[1-9])$/i.test(value)
    && !/^(?:gh[pousr]_|sk-|xox[baprs]-|AKIA|ASIA)[A-Za-z0-9_-]{8,}$/i.test(value)
    && !value.split(/[_-]/).some((part) => /^(?:env|pin|pw|pwd|key|keys|seed|mfa|jwt)$/i.test(part));
}

function inventory(file: Inventory) {
  if (!fields(file, 4) || typeof file.name !== "string" || !file.name.endsWith(".zip") || !stem(file.name.slice(0, -4))
    || !Number.isSafeInteger(file.bytes) || file.bytes < 22 || file.bytes > 4194304
    || typeof file.digest !== "string" || !/^[0-9a-f]{64}$/.test(file.digest)
    || !Array.isArray(file.entries) || file.entries.length < 1 || file.entries.length > 64) return false;
  const seen = new Set<string>();
  const folders = new Map<string, string>();
  let previous = "";
  let expanded = 0;
  let minimum = 22;
  for (const entry of file.entries) {
    if (!fields(entry, 2)) return false;
    const { path, bytes } = entry;
    if (typeof path !== "string" || path <= previous || path.length > 96
      || !Number.isSafeInteger(bytes) || bytes < 1 || bytes > 2097152
      || seen.has(path.toLowerCase()) || !/\.(?:txt|md|csv|json|toml|xml|yaml|yml)$/.test(path)) return false;
    const base = path.slice(0, path.lastIndexOf("."));
    const parts = base.split("/");
    if (base.length > 23 || parts.length > 4 || !parts.every(stem)) return false;
    for (let i = 1; i < parts.length; i++) {
      const folder = parts.slice(0, i).join("/");
      const key = folder.toLowerCase();
      if (folders.has(key) && folders.get(key) !== folder) return false;
      folders.set(key, folder);
    }
    seen.add(path.toLowerCase());
    previous = path;
    minimum += 77 + path.length * 2;
    expanded += bytes;
  }
  return expanded <= 8388608 && minimum <= file.bytes;
}

function same(left: Member[], right: Member[]) {
  return Array.isArray(left) && left.length === right.length
    && right.every((entry, i) => fields(left[i], 2) && left[i].path === entry.path && left[i].bytes === entry.bytes);
}

function original(b: Audience, item: ChosenArchive) {
  return !!b.dispatchId && !!b.runId && !!b.agentId && item.context === b.context
    && uuid(item.review) && item.review !== b.context && current(item.expiresAtMs, 120) && inventory(item.file);
}

export function archiveSubset(file: Inventory, numbers: number[]) {
  if (!Array.isArray(numbers) || numbers.length < 1 || numbers.length > maxArchiveSelection) return;
  const rows: Member[] = [];
  let previous = 0;
  for (const n of numbers) {
    if (!Number.isInteger(n) || n <= previous || n > file.entries.length) return;
    rows.push(file.entries[n - 1]);
    previous = n;
  }
  const joined = rows.map(({ path }) => path.slice(0, path.lastIndexOf(".")).replace(/[^a-z0-9]/gi, "")).join("");
  if (!sensitive.test(joined)) return rows;
}

function verify(b: Audience, choice: ChosenArchive, view: ArchiveDisclosure, selected: number[]) {
  if (!original(b, choice) || !original(b, view) || view.review !== choice.review
    || !uuid(view.proposal) || view.proposal === choice.review || view.proposal === b.context
    || view.runId !== b.runId || view.agentId !== b.agentId || !current(view.expiresAtMs, 60)
    || view.expiresAtMs > choice.expiresAtMs || view.file.name !== choice.file.name
    || view.file.digest !== choice.file.digest || view.file.bytes !== choice.file.bytes
    || !same(view.file.entries, choice.file.entries)) throw new Error();
  const rows = archiveSubset(choice.file, selected);
  if (!rows || !Array.isArray(view.memberNumbers) || view.memberNumbers.length !== selected.length
    || !selected.every((n, i) => view.memberNumbers[i] === n) || !same(view.entries, rows)) throw new Error();
}

export async function chooseArchive(b: Audience): Promise<ChosenArchive | null> {
  const reply = await send<ChosenArchive>(b, { type: "choose" }, 3);
  if (reply.status === "cancelled") return null;
  if (reply.status !== "chosen" || !original(b, reply)) throw new Error();
  return { review: reply.review, context: reply.context, expiresAtMs: reply.expiresAtMs, file: reply.file };
}

export async function reviewArchive(b: Audience, choice: ChosenArchive, selected: number[]) {
  if (!original(b, choice) || !archiveSubset(choice.file, selected)) throw new Error();
  const numbers = selected.slice();
  const view = await send<ArchiveDisclosure>(b, {
    type: "reviewArchiveMembers", review: choice.review, memberNumbers: numbers.slice(),
  }, 8);
  if (view.status !== "archiveReview") throw new Error();
  verify(b, choice, view, numbers);
  return view;
}

export async function checkArchive(b: Audience, choice: ChosenArchive, view?: ArchiveDisclosure) {
  if (!original(b, choice)) throw new Error();
  if (view) verify(b, choice, view, view.memberNumbers);
  const review = choice.review;
  const proposal = view?.proposal ?? null;
  const reply = await send<{ review: string; proposal: string | null; expiresAtMs: number }>(
    b, { type: "check", review, proposal }, 3,
  );
  if (reply.status !== "current" || reply.review !== review || reply.proposal !== proposal
    || reply.expiresAtMs !== (view ?? choice).expiresAtMs || !current(reply.expiresAtMs, view ? 60 : 120)) throw new Error();
}

const pair = ({ path, bytes }: Member) => [path, bytes];

export async function archiveDigest(b: Audience, view: ArchiveDisclosure) {
  const file = view.file;
  const raw = encoder.encode(JSON.stringify([
    "taomni.public-archive.review.v1",
    [b.generation, view.runId, b.taskId, b.dispatchId, view.agentId, b.subscriptionId, view.context,
      view.review, view.proposal, view.expiresAtMs],
    [file.name, file.digest, file.bytes, file.entries.map(pair)],
    view.memberNumbers, view.entries.map(pair),
  ]));
  try {
    const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", raw));
    return Array.from(hash, (byte) => byte.toString(16).padStart(2, "0")).join("");
  } finally {
    raw.fill(0);
  }
}

export async function approveArchive(
  b: Audience, choice: ChosenArchive, view: ArchiveDisclosure,
  consent: { content: boolean; recipient: boolean }, live: () => boolean,
) {
  if (!live() || consent.content !== true || consent.recipient !== true) throw new Error();
  verify(b, choice, view, view.memberNumbers);
  const { review, proposal, expiresAtMs } = view;
  const projectionDigest = await archiveDigest(b, view);
  if (!live() || !current(expiresAtMs, 60)) throw new Error();
  const reply = await send<{ operationId: string; review: string; proposal: string; expiresAtMs: number }>(b, {
    type: "startArchiveMembers", review, proposal, projectionDigest, confirmed: true,
    acknowledgePublicNames: true, acknowledgeRecipient: true,
  }, 4);
  if (!live() || reply.status !== "started" || !uuid(reply.operationId)
    || [b.context, review, proposal].includes(reply.operationId) || reply.review !== review || reply.proposal !== proposal
    || !current(reply.expiresAtMs, 60) || reply.expiresAtMs > expiresAtMs) throw new Error();
  return reply.operationId;
}
