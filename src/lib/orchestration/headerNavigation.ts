import { hash, validHeader, type HeaderLocations, type Span } from "./languageHeader";
import type { HeadersLocations } from "./languageHeaders";
import { fields, operationApi, time, uuid, type OperationBinding } from "./workerOperation";

const api = operationApi("orchestration_workspace_job");

export type Locations = HeaderLocations | HeadersLocations;

export interface Audience extends OperationBinding {
  operationId: string;
  subscriptionId: string;
  runId: string;
  agentId: string;
  expiresAtMs: number;
}

export type Category = "origin" | "definition" | "reference";
export interface Selection {
  view: Locations["view"];
  kind: Category;
  identifier: string;
  ordinal: number;
  occurrence: number;
  line: number;
  character: number;
  sha256: string;
}

export interface Group {
  key: string;
  choices: Selection[];
}

export function navigationGroups(result: Locations): Group[] {
  const ordered: Group[] = [];
  const { identifier, position } = result.query;
  function group(key: string, kind: Category, ordinal: number, hits: Span["start"][]) {
    if (hits.length === 0) return;
    const sha256 = ordinal === 0 ? result.sha256
      : result.view === "publicHeader" ? result.headerSha256 : result.headerDigests[ordinal - 1];
    ordered.push({ key, choices: hits.map(({ line, character }, i) => ({
      kind, view: result.view, ordinal, line, character, identifier, sha256,
      occurrence: kind === "reference" ? i + 1 : 0,
    })) });
  }
  group("origin", "origin", 0, [position]);
  if (result.view === "publicHeaders") {
    group("definition", "definition", result.headerDefinition.ordinal, [result.headerDefinition.range.start]);
  } else {
    group("definition", "definition", 1, [result.headerDefinition.start]);
  }
  if (result.references) {
    group("source", "reference", 0, result.references.source.map((item) => item.start));
    const members = result.view === "publicHeaders" ? result.references.headers : [result.references.header];
    members.forEach((list, i) => group("header-" + (i + 1), "reference", i + 1, list.map((item) => item.start)));
  }
  return ordered;
}

function same(a: Selection, b: Selection) {
  return fields(a, 8) && a.view === b.view && a.kind === b.kind && a.identifier === b.identifier
    && a.ordinal === b.ordinal && a.occurrence === b.occurrence && a.line === b.line
    && a.character === b.character && a.sha256 === b.sha256;
}

export function shortLine(s: Selection) {
  return s.character >= 0 && Number.isInteger(s.character) && s.character + s.identifier.length <= 240;
}

function present(locations: Locations, choice: Selection) {
  return shortLine(choice) && hash(choice.sha256) && /^[A-Za-z][A-Za-z0-9_]{0,63}$/.test(choice.identifier)
    && Number.isInteger(choice.line) && choice.line >= 0 && choice.line < 8192
    && navigationGroups(locations).some((g) => g.choices.some((s) => same(choice, s)));
}

interface Permit {
  ticket: string;
  proof: string;
  operationId: string;
  subscriptionId: string;
  expiresAtMs: number;
}

export interface Review extends Permit {
  status: "review";
  target: {
    selection: Selection;
    fileName: string;
    manifestDigest: string;
    agentId: string;
    runId: string;
    lineSha256: string;
  };
}

export interface Display extends Permit {
  status: "visible";
  text: string;
}

function token(value: Permit, a: Audience, duration: number) {
  return value.operationId === a.operationId && value.subscriptionId === a.subscriptionId
    && uuid(value.ticket) && hash(value.proof) && time(value.expiresAtMs)
    && value.expiresAtMs <= a.expiresAtMs && value.expiresAtMs > Date.now() && value.expiresAtMs <= Date.now() + duration;
}

async function send<T>(a: Audience, command: { type: string; [k: string]: unknown }, size: number) {
  const { generation, taskId, dispatchId, subscriptionId, operationId } = a;
  if (!generation || !taskId || !dispatchId || !subscriptionId || subscriptionId.length > 128
    || !a.agentId || !a.runId || !uuid(operationId) || !time(a.expiresAtMs)
    || a.expiresAtMs <= Date.now() || a.expiresAtMs > Date.now() + 90_000) throw new Error();
  return api.request<T>({ generation, taskId, dispatchId }, {
    type: "headerNavigation", navigation: { subscriptionId, operationId, command },
  }, size);
}

// Bind the exact JS decision and its recipient. Never retain a second
// copy of the revealed line, or persist a reusable ticket.
const authority = new WeakMap<Permit, string>();
function identity(a: Audience, p: Review | Display) {
  return JSON.stringify([a, p.status, p.ticket, p.proof, p.expiresAtMs, p.operationId, p.subscriptionId,
    p.status === "review" ? p.target : null]);
}

const restricted = (s: string) =>
  /[^\x20-\x7e]|["'#\\/@\x60]|[a-f0-9]{24}|password|secret|token|cookie|bearer|credential|authkey|authorization|private_?key|api_?key|passwd|gh[pousr]_|github_pat_|lease-|sk-ant-|sk-proj-|xoxb-/i.test(s);

export async function reviewLocation(a: Audience, locations: Locations, selection: Selection): Promise<Review> {
  if (locations.operationId !== a.operationId || !present(locations, selection)) throw new Error();
  const original = JSON.stringify([a, selection]);
  const r = await send<Review>(a, { type: "review", selection: { ...selection } }, 7);
  const t = r.target;
  if (original !== JSON.stringify([a, selection]) || r.status !== "review" || !token(r, a, 20_000) || !fields(t, 6) || !same(t.selection, selection)
    || t.agentId !== a.agentId || t.runId !== a.runId || !hash(t.manifestDigest) || !hash(t.lineSha256)
    || typeof t.fileName !== "string" || restricted(t.fileName) || t.fileName.includes("..")
    || (selection.ordinal ? !validHeader("source.cpp", t.fileName)
      : !/^[a-zA-Z0-9][a-zA-Z0-9._-]{0,115}\.cpp$/.test(t.fileName))) throw new Error();
  authority.set(r, identity(a, r));
  return r;
}

function validLine(text: string, choice: Selection) {
  if (typeof text !== "string" || !text.length || text.length > 240 || restricted(text)) return false;
  const { character, identifier } = choice;
  const end = character + identifier.length;
  return text.slice(character, end) === identifier && !/[a-zA-Z0-9_$]/.test(text.charAt(character - 1))
    && !/[a-zA-Z0-9_$]/.test(text.charAt(end));
}

async function digest(text: string) {
  const hash = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
  return Array.from(new Uint8Array(hash), (b) => b.toString(16).padStart(2, "0")).join("");
}

async function check(a: Audience, permit: Review | Display, dismiss: boolean) {
  if (authority.get(permit) !== identity(a, permit) || permit.expiresAtMs <= Date.now()) throw new Error();
  if (dismiss) authority.delete(permit);
  const { ticket, proof } = permit;
  const result = await send<Permit & { status: string }>(a, {
    type: dismiss ? "dismiss" : "current", ticket, proof,
  }, 6);
  if (result.status !== (dismiss ? "dismissed" : "current")
    || result.ticket !== ticket || result.proof !== proof || result.expiresAtMs !== permit.expiresAtMs
    || !token(result, a, permit.status === "review" ? 20_000 : 10_000)
    || (!dismiss && authority.get(permit) !== identity(a, permit))) throw new Error();
}

export function dismissLocation(a: Audience, permit: Review | Display) {
  return check(a, permit, true);
}

export function locationCurrent(a: Audience, display: Display) {
  if (display.status !== "visible") return Promise.reject(new Error());
  return check(a, display, false);
}

export async function revealLocation(a: Audience, review: Review, confirmed: boolean): Promise<Display> {
  const original = identity(a, review);
  if (!confirmed || review.status !== "review" || authority.get(review) !== original
    || review.expiresAtMs <= Date.now()) throw new Error();
  authority.delete(review);
  const { ticket, proof, target } = review;
  const result = await send<Display>(a, {
    type: "show", ticket, proof, selection: target.selection, ownerOnly: true, publicLine: true,
  }, 7);
  if (identity(a, review) !== original || result.status !== "visible" || !token(result, a, 10_000) || result.ticket === ticket
    || result.proof !== proof) throw new Error();
  authority.set(result, identity(a, result));
  try {
    if (!validLine(result.text, target.selection) || await digest(result.text) !== target.lineSha256) throw new Error();
    await locationCurrent(a, result);
    if (identity(a, review) !== original) throw new Error();
    return result;
  } catch {
    void dismissLocation(a, result).catch(() => {});
    throw new Error();
  }
}
