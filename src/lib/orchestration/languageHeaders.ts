import {
  bytes, hash, headerAction, oid, ordered, sibling, validHeader, validHeaderSelection, validSpan, type Span,
} from "./languageHeader";
import { definition, languageRecipes, references, sameQuery, validQuery, type LanguageQuery } from "./languageJob";
import { fields, operationApi, time, uuid, type OperationBinding } from "./workerOperation";
import { matchesRecipe, validJobPath, type JobRecord, type Preview, type Recipe } from "./workspaceJob";

const api = operationApi("orchestration_workspace_job");
const command = (subscriptionId: string, action: { type: string; [k: string]: unknown }) =>
  ({ type: "publicHeaders", set: { subscriptionId, command: action } });
const validSub = (id: string) => typeof id === "string" && !!id && new TextEncoder().encode(id).length <= 128;
const count = (n: number) => n >= 2 && n <= 8;

export interface HeaderProof {
  ordinal: number;
  parent: number;
  bytes: number;
  sha256: string;
}

interface Member extends HeaderProof {
  relativePath: string;
  input: string;
}

export interface HeadersPreview extends Preview {
  headerSet: { members: Member[]; manifestDigest: string };
  query: LanguageQuery;
}

export interface HeadersReview extends OperationBinding {
  status: "review";
  target: HeadersPreview;
  review: string;
  expiresAtMs: number;
  agentId: string;
  runId: string;
  subscriptionId: string;
}

// Only a receipt verified by this renderer instance can be submitted once.
// Server-side checks independently enforce the original subscriber and lease.
const pending = new WeakMap<HeadersReview, string>();

export function validHeaders(path: string, names: string[]) {
  return Array.isArray(names) && count(names.length)
    && names.every((name) => typeof name === "string" && validHeader(path, name))
    && new Set(names.map((name) => name.toLowerCase())).size === names.length;
}

export async function headersDigest(t: HeadersPreview) {
  const wire = ["taomni.public-clangd-headers.v1", t.recipe, t.base, t.head, t.relativePath, t.bytes, t.sha256,
    [t.query.identifier, t.query.position.line, t.query.position.character],
    t.headerSet.members.map((m) => [m.ordinal, m.parent, m.relativePath, m.input, m.bytes, m.sha256])];
  const value = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(JSON.stringify(wire)));
  return Array.from(new Uint8Array(value), (v) => v.toString(16).padStart(2, "0")).join("");
}

export function matchesTree(target: HeadersPreview, names: string[]) {
  const { headerSet, query } = target;
  if (!fields(headerSet, 2) || !hash(headerSet.manifestDigest) || !Array.isArray(headerSet.members)
    || headerSet.members.length !== names.length) return false;
  const hashes = new Set([target.sha256]);
  const ancestors = [0];
  let size = target.bytes;
  let rootIncludes = 0;
  for (const [index, file] of headerSet.members.entries()) {
    if (!fields(file, 6) || file.ordinal !== index + 1 || !bytes(file.bytes) || !hash(file.sha256)
      || hashes.has(file.sha256) || file.relativePath !== sibling(target.relativePath, names[index])
      || file.input !== "/review/" + names[index]) return false;
    const parent = ancestors.indexOf(file.parent);
    if (parent < 0) return false;
    ancestors.splice(parent + 1, ancestors.length, file.ordinal);
    if (!file.parent) rootIncludes++;
    size += file.bytes;
    hashes.add(file.sha256);
  }
  return size <= 512 * 1024 && query.position.line >= rootIncludes;
}

export async function inspectHeaders(binding: OperationBinding, subscriptionId: string, runId: string, agentId: string,
  recipe: Recipe, relativePath: string, query: LanguageQuery | undefined, names: string[]) {
  if (!validSub(subscriptionId) || !binding.dispatchId || !runId || !agentId || !headerAction(recipe.action)
    || !languageRecipes.some((v) => matchesRecipe(v, recipe)) || !validQuery(recipe.action, query)
    || !validHeaderSelection(query) || !validJobPath(relativePath, recipe) || !validHeaders(relativePath, names)) throw new Error();
  const approved = await api.request<HeadersReview>(binding, command(subscriptionId, {
    type: "inspect", recipe: recipe.recipe, relativePath, headerNames: names, query,
  }), 7);
  return verifyHeadersReview(binding, subscriptionId, runId, agentId, recipe, relativePath, query, names, approved);
}

export async function verifyHeadersReview(binding: OperationBinding, subscriptionId: string, runId: string, agentId: string,
  recipe: Recipe, relativePath: string, query: LanguageQuery, names: string[], approved: HeadersReview) {
  if (!fields(approved, 10) || approved.generation !== binding.generation || approved.taskId !== binding.taskId
    || approved.dispatchId !== binding.dispatchId) throw new Error();
  if (!validSub(subscriptionId) || !binding.dispatchId || !runId || !agentId || !headerAction(recipe.action)
    || !languageRecipes.some((v) => matchesRecipe(v, recipe)) || !validQuery(recipe.action, query)
    || !validHeaderSelection(query) || !validJobPath(relativePath, recipe) || !validHeaders(relativePath, names)) throw new Error();
  const { target, review, expiresAtMs } = approved;
  if (approved.status !== "review" || !uuid(review) || approved.subscriptionId !== subscriptionId
    || approved.runId !== runId || approved.agentId !== agentId || !time(expiresAtMs) || expiresAtMs <= Date.now()
    || expiresAtMs > Date.now() + 60000 || !fields(target, 13) || !matchesRecipe(recipe, target)
    || !sameQuery(recipe.action, query, target.query) || target.relativePath !== relativePath
    || !oid(target.head) || !oid(target.base) || target.timeoutMs !== 30000 || !bytes(target.bytes) || !hash(target.sha256)
    || !matchesTree(target, names) || target.headerSet.manifestDigest !== await headersDigest(target)
    || expiresAtMs <= Date.now()) throw new Error();
  pending.set(approved, JSON.stringify(approved));
  return approved;
}

export const proof = ({ ordinal, parent, bytes, sha256 }: HeaderProof): HeaderProof => ({ ordinal, parent, bytes, sha256 });

export async function startHeaders(binding: OperationBinding, subscriptionId: string, approved: HeadersReview,
  reviewedHeaders: HeaderProof[]) {
  const snapshot = pending.get(approved);
  pending.delete(approved);
  const { review, target, expiresAtMs } = approved;
  if (!snapshot || snapshot !== JSON.stringify(approved) || !binding.dispatchId || binding.generation !== approved.generation
    || binding.taskId !== approved.taskId || binding.dispatchId !== approved.dispatchId
    || subscriptionId !== approved.subscriptionId || expiresAtMs <= Date.now()
    || JSON.stringify(reviewedHeaders) !== JSON.stringify(target.headerSet.members.map(proof))) throw new Error();
  const { manifestDigest } = target.headerSet;
  const reply = await api.request<{
    status: string; review: string; subscriptionId: string; manifestDigest: string; operationId: string;
    view: string; expiresAtMs: number;
  }>(binding, command(subscriptionId, { type: "start", review, manifestDigest, reviewedHeaders,
    confirmed: true, publicSources: true }), 7);
  if (reply.status !== "started" || reply.view !== "publicHeaders" || reply.review !== review
    || reply.subscriptionId !== subscriptionId || reply.manifestDigest !== manifestDigest || !uuid(reply.operationId)
    || !time(reply.expiresAtMs) || reply.expiresAtMs <= Date.now() || reply.expiresAtMs > Date.now() + 90000) throw new Error();
  return reply.operationId;
}

export interface HeadersLocations {
  operationId: string;
  view: "publicHeaders";
  action: typeof definition | typeof references;
  recipe: string;
  exitCode: 0;
  query: LanguageQuery;
  sha256: string;
  headerDigests: string[];
  headerDefinition: { ordinal: number; range: Span };
  references?: { source: Span[]; headers: Span[][] };
}

function validRanges(info: HeadersLocations) {
  const ranges = info.references;
  if (info.action === definition) return ranges === undefined;
  const { identifier, position } = info.query;
  if (!ranges || !fields(ranges, 2) || !Array.isArray(ranges.source) || !Array.isArray(ranges.headers)
    || ranges.headers.length !== info.headerDigests.length || ranges.source.length > 128
    || !ordered(ranges.source, identifier.length, true)
    || !ranges.source.some((r) => position.line === r.start.line && position.character === r.start.character)) return false;
  let total = ranges.source.length;
  for (const list of ranges.headers) {
    if (!Array.isArray(list) || list.length + total > 128 || !ordered(list, identifier.length, false)) return false;
    total += list.length;
  }
  return true;
}

export interface HeadersReceipt {
  operationId: string;
  subscriptionId: string;
  source: string;
  query: LanguageQuery;
  members: string[];
}

export async function readHeadersLocations(binding: OperationBinding, subscriptionId: string, row: JobRecord,
  original?: HeadersReceipt) {
  const { operationId, action } = row;
  if (!binding.dispatchId || !validSub(subscriptionId) || binding.dispatchId !== row.dispatchId || row.exitCode !== 0
    || (original && (original.operationId !== operationId || original.subscriptionId !== subscriptionId))
    || row.view !== "publicHeaders" || row.state !== "ready" || !uuid(operationId) || !headerAction(action)
    || !languageRecipes.some((r) => r.action === action && r.recipe === row.recipe)
    || !time(row.expiresAtMs) || row.expiresAtMs <= Date.now() || row.expiresAtMs > Date.now() + 90000) throw new Error();
  const reply = await api.request<{
    status: string; operationId: string; expiresAtMs: number; result: HeadersLocations; subscriptionId: string;
  }>(binding, command(subscriptionId, { type: "locations", operationId }), 5);
  const info = reply.result;
  if (reply.status !== "locations" || reply.operationId !== operationId || reply.subscriptionId !== subscriptionId
    || reply.expiresAtMs !== row.expiresAtMs || reply.expiresAtMs <= Date.now()
    || !fields(info, action === definition ? 9 : 10) || info.operationId !== operationId || info.action !== action
    || info.recipe !== row.recipe || info.view !== "publicHeaders" || info.exitCode !== 0
    || !hash(info.sha256) || !Array.isArray(info.headerDigests) || !count(info.headerDigests.length)
    || !info.headerDigests.every(hash) || new Set([info.sha256, ...info.headerDigests]).size !== info.headerDigests.length + 1
    || !validQuery(action, info.query) || !validHeaderSelection(info.query)
    || !fields(info.headerDefinition, 2) || !Number.isInteger(info.headerDefinition.ordinal)
    || info.headerDefinition.ordinal < 1 || info.headerDefinition.ordinal > info.headerDigests.length
    || !validSpan(info.headerDefinition.range, info.query.identifier.length, false) || !validRanges(info)
    || (original && (info.sha256 !== original.source || !sameQuery(action, original.query, info.query)
      || JSON.stringify(original.members) !== JSON.stringify(info.headerDigests)))) throw new Error();
  return info;
}
