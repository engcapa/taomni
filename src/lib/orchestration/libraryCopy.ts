import { invoke } from "@tauri-apps/api/core";
import type { SessionConfig } from "../ipc";
import { validDevLabel, validDevPort, type ProfileTarget } from "./developmentProfiles";

export type CopySource = { sessionId: string; label: string; port: number; createdAt: number };
export type CopyChoice = { selected: CopySource; label: string };
export type CopyReceipt = { operationId: string; copyId: string; binding: string; issuedAtMs: number };
export type CopyReview = {
  status: "source" | "copy";
  review: string;
  target: ProfileTarget;
  choice: CopyChoice;
  expiresAtMs: number;
  receipt: CopyReceipt;
};
export type CopyResult = { status: "saved" | "matched"; receipt: CopyReceipt };

const sourceOptions = '{"customIcon":"","autoConnect":false,"shortcut":"","description":"","tags":"public-development","disableAiWrite":true}';
const keys = ["id", "name", "session_type", "group_path", "host", "port", "username", "auth_method",
  "options_json", "created_at", "updated_at", "last_connected_at", "sort_order"];
const fields = (value: unknown, names: string[]): value is Record<string, unknown> =>
  !!value && typeof value === "object" && !Array.isArray(value)
  && Object.keys(value).length === names.length && names.every((name) => Object.hasOwn(value, name));
const same = (data: unknown, expected: object) =>
  fields(data, Object.keys(expected)) && Object.entries(expected).every(([key, value]) => data[key] === value);
const uuid = (value: unknown): value is string => typeof value === "string" && value.length === 36
  && /^[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/.test(value);
const label = (value: unknown): value is string => validDevLabel(value)
  && /^[A-Za-z][A-Za-z0-9_-]{0,23}$/.test(value)
  && !/(?:^|[-_])(?:gh[pousr]_|github_pat_|sk-|xox[baprs]-|AKIA|ASIA)[a-z0-9_-]{8,}/i.test(value);
const unixSeconds = (value: unknown): value is number =>
  typeof value === "number" && Number.isSafeInteger(value) && value > 0 && value <= Math.floor(Date.now() / 1000);
const reject = (): never => { throw new Error("Unverified local copy"); };
export const loopback = (port: number) => "http://127.0.0.1:" + port + "/";

// The desktop session store already holds the selected record. Project
// only this narrow shape. Never serialize the session object across IPC.
export function publicBookmark(row: SessionConfig | undefined): CopySource | undefined {
  if (!row || !fields(row, keys) || row.session_type !== "Browser" || !uuid(row.id)
    || row.port !== 0 || row.group_path !== null || row.username !== null || row.auth_method !== "None"
    || row.last_connected_at !== null || !unixSeconds(row.created_at) || row.updated_at !== row.created_at
    || row.options_json !== sourceOptions || row.sort_order !== 0 || typeof row.name !== "string"
    || !row.name.startsWith("Dev ") || !label(row.name.slice(4)) || typeof row.host !== "string") return;
  const port = /^http:\/\/127\.0\.0\.1:([1-9]\d{3,4})\/$/.exec(row.host)?.[1];
  if (!port || !validDevPort(port) || loopback(Number(port)) !== row.host) return;
  return { sessionId: row.id, label: row.name.slice(4), port: Number(port), createdAt: row.created_at };
}

function validSource(value: unknown): value is CopySource {
  return fields(value, ["sessionId", "label", "port", "createdAt"]) && uuid(value.sessionId) && label(value.label)
    && typeof value.port === "number" && Number.isSafeInteger(value.port) && validDevPort(String(value.port))
    && unixSeconds(value.createdAt);
}

export function validCopyChoice(choice: CopyChoice) {
  return fields(choice, ["selected", "label"]) && validSource(choice.selected) && label(choice.label)
    && choice.label.toLowerCase() !== choice.selected.label.toLowerCase();
}

function verifiedReceipt(value: unknown, source: CopySource): value is CopyReceipt {
  return fields(value, ["operationId", "copyId", "binding", "issuedAtMs"])
    && uuid(value.operationId) && uuid(value.copyId)
    && new Set([value.operationId, value.copyId, source.sessionId]).size === 3
    && typeof value.binding === "string" && value.binding.length === 64 && /^[a-f0-9]{64}$/.test(value.binding)
    && typeof value.issuedAtMs === "number" && Number.isSafeInteger(value.issuedAtMs)
    && value.issuedAtMs >= source.createdAt * 1000 && value.issuedAtMs <= Date.now();
}

async function send(target: ProfileTarget, publicCopy: object) {
  const { generation, subscriptionId } = target;
  if (!generation || !subscriptionId) return reject();
  return invoke<unknown>("orchestration_browser_session", { request: { generation, subscriptionId, publicCopy } });
}

function verify(
  data: unknown, target: ProfileTarget, choice: CopyChoice, status: CopyReview["status"] | CopyResult["status"],
  extras: string[], previous?: CopyReview,
): Record<string, unknown> & { receipt: CopyReceipt } {
  const { selected, label: name } = choice;
  const address = loopback(selected.port);
  if (!fields(data, ["status", "generation", "subscriptionId", "source", "entry", "receipt", "opened",
    "overwroteExisting", "aiWriteDisabled", "workerGrant", ...extras])
    || data.status !== status || data.generation !== target.generation || data.subscriptionId !== target.subscriptionId
    || data.opened !== false || data.overwroteExisting !== false || data.workerGrant !== false || data.aiWriteDisabled !== true
    || !same(data.source, {
      sessionId: selected.sessionId, name: "Dev " + selected.label, createdAt: selected.createdAt,
      protocol: "Browser", address, port: selected.port, tag: "public-development", lastConnectedAt: null,
    })
    || !same(data.entry, {
      name: "Dev · " + name, address, port: selected.port, protocol: "Browser", hasCredentials: false, developmentOnly: true,
    })
    || !verifiedReceipt(data.receipt, selected) || (previous && !same(data.receipt, previous.receipt))) return reject();
  return { ...data, receipt: data.receipt };
}

function reviewReply(data: unknown, target: ProfileTarget, choice: CopyChoice, previous?: CopyReview): CopyReview {
  const status = previous ? "copy" : "source";
  const { review, expiresAtMs, receipt } = verify(data, target, choice, status, ["review", "expiresAtMs"], previous);
  if (!uuid(review) || review === previous?.review || review === receipt.operationId || review === receipt.copyId
    || review === choice.selected.sessionId || typeof expiresAtMs !== "number"
    || expiresAtMs !== receipt.issuedAtMs + 90_000 || expiresAtMs <= Date.now()
    || (previous && previous.expiresAtMs !== expiresAtMs)) return reject();
  return { status, review, expiresAtMs, receipt,
    target: { generation: target.generation, subscriptionId: target.subscriptionId },
    choice: { selected: { ...choice.selected }, label: choice.label },
  };
}

export async function reviewBookmark(target: ProfileTarget, choice: CopyChoice): Promise<CopyReview> {
  if (!validCopyChoice(choice)) return reject();
  const reply = await send(target, { type: "inspect", selected: choice.selected, label: choice.label });
  return reviewReply(reply, target, choice);
}

function applies(target: ProfileTarget, choice: CopyChoice, view: CopyReview) {
  return target.generation === view.target.generation && target.subscriptionId === view.target.subscriptionId
    && choice.label === view.choice.label && same(choice.selected, view.choice.selected);
}

function decision(target: ProfileTarget, choice: CopyChoice, view: CopyReview, stage: CopyReview["status"]) {
  if (!validCopyChoice(choice) || !applies(target, choice, view) || !verifiedReceipt(view.receipt, choice.selected) || !uuid(view.review)
    || stage !== view.status || view.expiresAtMs !== view.receipt.issuedAtMs + 90_000
    || Date.now() >= view.expiresAtMs) return reject();
  return { review: view.review, operationId: view.receipt.operationId, binding: view.receipt.binding };
}

export async function approveBookmark(
  target: ProfileTarget, choice: CopyChoice, view: CopyReview, publicDevelopment: boolean, acknowledgeHistory: boolean,
): Promise<CopyReview> {
  if (!publicDevelopment || !acknowledgeHistory) return reject();
  const reply = await send(target, {
    type: "approveSource", ...decision(target, choice, view, "source"), publicDevelopment, acknowledgeHistory,
  });
  return reviewReply(reply, target, choice, view);
}

export async function saveBookmark(
  target: ProfileTarget, choice: CopyChoice, view: CopyReview, consent: boolean,
): Promise<CopyResult> {
  if (!consent) return reject();
  const reply = await send(target, {
    type: "confirm", ...decision(target, choice, view, "copy"), saveInLibrary: true, noConnection: true,
  });
  const saved = verify(reply, target, choice, "saved", ["review"], view);
  if (saved.review !== view.review) return reject();
  return { status: "saved", receipt: saved.receipt };
}

export async function checkBookmark(
  target: ProfileTarget, choice: CopyChoice, view: CopyReview,
): Promise<CopyResult> {
  if (!validCopyChoice(choice) || !applies(target, choice, view) || !verifiedReceipt(view.receipt, choice.selected) || view.status !== "copy") return reject();
  const reply = await send(target, {
    type: "readBack", selected: choice.selected, label: choice.label, receipt: view.receipt,
  });
  const matched = verify(reply, target, choice, "matched", [], view);
  return { status: "matched", receipt: matched.receipt };
}

export async function dismissBookmark(target: ProfileTarget, view: CopyReview) {
  const { review, receipt: { operationId } } = view;
  if (!applies(target, view.choice, view) || !uuid(review) || !uuid(operationId)) return reject();
  const answer = await send(target, { type: "dismiss", review, operationId });
  if (!same(answer, {
    generation: target.generation, subscriptionId: target.subscriptionId, status: "dismissed", review, operationId,
  })) return reject();
}
