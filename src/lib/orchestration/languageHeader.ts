import { fields, operationApi, time, uuid, type OperationBinding } from "./workerOperation";
import { definition, references, languageRecipes, sameQuery, validQuery, type LanguageQuery } from "./languageJob";
import { matchesRecipe, validJobPath, type Preview, type JobRecord, type Recipe } from "./workspaceJob";

const api = operationApi("orchestration_workspace_job");
export const hash = (v: string) => typeof v === "string" && /^[a-f0-9]{64}$/.test(v) && !/^0+$/.test(v);
export const oid = (v: string) => typeof v === "string" && /^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(v) && !/^0+$/.test(v);
export const bytes = (v: number) => Number.isInteger(v) && v > 0 && v <= 131072;
const validSub = (v: string) => !!v && v.length <= 128;
const command = (subscriptionId: string, action: { type: string; [k: string]: unknown }) =>
  ({ type: "publicHeader", pair: { subscriptionId, command: action } });

type Action = typeof definition | typeof references;

export function headerAction(value: string): value is Action {
  return value === definition || value === references;
}

export function sibling(source: string, name: string) {
  return source.slice(0, source.lastIndexOf("/") + 1) + name;
}

export function validHeader(source: string, name: string) {
  return /^[A-Za-z][a-zA-Z0-9_-]{0,63}\.(h|hpp)$/.test(name)
    && !/(ghp_|github_pat_|^gh[ousr]_|^(AKIA|ASIA)|password|secret|credential|private[-_]?key)/i.test(name)
    && sibling(source, name).length <= 512 && source.endsWith(".cpp");
}

export function validHeaderSelection(query?: LanguageQuery) {
  return !!query && query.position.line > 0 && !/^(AKIA|ASIA|gh[ousrp]_|github_pat_)/i.test(query.identifier);
}

export interface HeaderPreview extends Preview {
  header: { relativePath: string; input: string; bytes: number; sha256: string; manifestDigest: string };
  query: LanguageQuery;
}

export async function headerDigest(t: HeaderPreview) {
  const header = t.header;
  const payload = ["taomni.public-clangd-pair.v1", t.recipe, t.base, t.head, t.relativePath, t.bytes, t.sha256,
    header.relativePath, header.bytes, header.sha256, [t.query.identifier, t.query.position.line, t.query.position.character]];
  const value = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(JSON.stringify(payload)));
  return Array.from(new Uint8Array(value), (v) => v.toString(16).padStart(2, "0")).join("");
}

export interface ReviewReply extends OperationBinding {
  status: "review";
  target: HeaderPreview;
  review: string;
  expiresAtMs: number;
  agentId: string;
  runId: string;
  subscriptionId: string;
}

export async function inspectHeader(binding: OperationBinding, subscriptionId: string, runId: string, agentId: string,
  recipe: Recipe, relativePath: string, query: LanguageQuery | undefined, headerName: string) {
  if (!validSub(subscriptionId) || !binding.dispatchId || !runId || !agentId || !headerAction(recipe.action)
    || !languageRecipes.some((v) => matchesRecipe(v, recipe)) || !validQuery(recipe.action, query) || !validHeaderSelection(query)
    || !validJobPath(relativePath, recipe) || !validHeader(relativePath, headerName)) throw new Error();
  const reply = await api.request<ReviewReply>(binding, command(subscriptionId, {
    type: "inspect", recipe: recipe.recipe, relativePath, headerName, query,
  }), 7);
  return verifyHeaderReview(binding, subscriptionId, runId, agentId, recipe, relativePath, query, headerName, reply);
}

export async function verifyHeaderReview(binding: OperationBinding, subscriptionId: string, runId: string, agentId: string,
  recipe: Recipe, relativePath: string, query: LanguageQuery, headerName: string, reply: ReviewReply) {
  if (!fields(reply, 10) || reply.generation !== binding.generation || reply.taskId !== binding.taskId
    || reply.dispatchId !== binding.dispatchId) throw new Error();
  if (!validSub(subscriptionId) || !binding.dispatchId || !runId || !agentId || !headerAction(recipe.action)
    || !languageRecipes.some((v) => matchesRecipe(v, recipe)) || !validQuery(recipe.action, query) || !validHeaderSelection(query)
    || !validJobPath(relativePath, recipe) || !validHeader(relativePath, headerName)) throw new Error();
  const { target, review, expiresAtMs } = reply;
  if (reply.status !== "review" || !uuid(review) || reply.subscriptionId !== subscriptionId
    || reply.runId !== runId || reply.agentId !== agentId || !time(expiresAtMs) || expiresAtMs <= Date.now()
    || expiresAtMs > Date.now() + 60000 || !fields(target, 13) || !matchesRecipe(recipe, target)
    || !sameQuery(recipe.action, query, target.query) || target.relativePath !== relativePath
    || !oid(target.head) || !oid(target.base) || target.timeoutMs !== 30000 || !bytes(target.bytes) || !hash(target.sha256)
    || !fields(target.header, 5) || target.header.relativePath !== sibling(relativePath, headerName)
    || target.header.input !== "/review/" + headerName || !bytes(target.header.bytes) || !hash(target.header.sha256)
    || target.sha256 === target.header.sha256 || !hash(target.header.manifestDigest)
    || target.header.manifestDigest !== await headerDigest(target) || expiresAtMs <= Date.now()) throw new Error();
  return reply;
}

export async function startHeader(binding: OperationBinding, subscriptionId: string, approved: ReviewReply) {
  const { review, target, expiresAtMs } = approved;
  const manifestDigest = target.header.manifestDigest;
  if (!binding.dispatchId || binding.generation !== approved.generation || binding.taskId !== approved.taskId
    || binding.dispatchId !== approved.dispatchId || !uuid(review) || !validSub(subscriptionId) || approved.subscriptionId !== subscriptionId
    || !hash(manifestDigest) || !time(expiresAtMs) || expiresAtMs <= Date.now() || expiresAtMs > Date.now() + 60000) throw new Error();
  const reply = await api.request<{
    status: string; operationId: string; expiresAtMs: number; review: string; manifestDigest: string; subscriptionId: string;
  }>(binding, command(subscriptionId, { type: "start", review, manifestDigest, confirmed: true, publicSources: true }), 6);
  if (reply.status !== "started" || reply.review !== review || reply.subscriptionId !== subscriptionId
    || reply.manifestDigest !== manifestDigest || !uuid(reply.operationId) || !time(reply.expiresAtMs)
    || reply.expiresAtMs <= Date.now() || reply.expiresAtMs > Date.now() + 90000) throw new Error();
  return reply.operationId;
}

type Position = LanguageQuery["position"];
export type Span = { start: Position; end: Position };

export interface HeaderLocations {
  operationId: string;
  view: "publicHeader";
  action: Action;
  recipe: string;
  exitCode: 0;
  query: LanguageQuery;
  sha256: string;
  headerSha256: string;
  headerDefinition: Span;
  references?: { source: Span[]; header: Span[] };
}

export function validSpan(row: Span, size: number, source: boolean) {
  if (!fields(row, 2) || !fields(row.start, 2) || !fields(row.end, 2)) return false;
  const { start, end } = row;
  return Number.isInteger(start.line) && start.line >= Number(source) && start.line < 8192
    && Number.isInteger(start.character) && start.character >= 0 && end.line === start.line
    && end.character === start.character + size && end.character <= 8192;
}

export function ordered(rows: Span[], size: number, source: boolean) {
  return rows.every((v, i) => {
    if (!validSpan(v, size, source)) return false;
    if (!i) return true;
    const prev = rows[i - 1].end;
    return prev.line < v.start.line || (prev.line === v.start.line && prev.character <= v.start.character);
  });
}

export async function readHeaderLocations(binding: OperationBinding, subscriptionId: string, row: JobRecord) {
  const { operationId, action } = row;
  if (!binding.dispatchId || !validSub(subscriptionId) || binding.dispatchId !== row.dispatchId || row.exitCode !== 0
    || row.view !== "publicHeader" || row.state !== "ready" || !uuid(operationId) || !headerAction(action)
    || !languageRecipes.some((r) => r.action === action && r.recipe === row.recipe)
    || !time(row.expiresAtMs) || row.expiresAtMs <= Date.now() || row.expiresAtMs > Date.now() + 90000) throw new Error();
  const reply = await api.request<{
    status: string; operationId: string; expiresAtMs: number; result: HeaderLocations; subscriptionId: string;
  }>(binding, command(subscriptionId, { type: "locations", operationId }), 5);
  const info = reply.result;
  if (reply.status !== "locations" || reply.operationId !== operationId || reply.subscriptionId !== subscriptionId
    || reply.expiresAtMs !== row.expiresAtMs || reply.expiresAtMs <= Date.now()
    || !fields(info, action === definition ? 9 : 10) || info.operationId !== operationId || info.action !== action
    || info.recipe !== row.recipe || info.view !== "publicHeader" || info.exitCode !== 0
    || !hash(info.sha256) || !hash(info.headerSha256) || info.sha256 === info.headerSha256
    || !validQuery(action, info.query) || !validHeaderSelection(info.query)
    || !validSpan(info.headerDefinition, info.query.identifier.length, false)) throw new Error();
  if (action === references) {
    const ranges = info.references;
    const { identifier, position } = info.query;
    if (!ranges || !fields(ranges, 2) || !Array.isArray(ranges.source) || !Array.isArray(ranges.header)
      || ranges.source.length + ranges.header.length > 128 || !ordered(ranges.source, identifier.length, true)
      || !ordered(ranges.header, identifier.length, false)
      || !ranges.source.some((r) => position.line === r.start.line && position.character === r.start.character)) throw new Error();
  } else if (info.references !== undefined) throw new Error();
  return info;
}
