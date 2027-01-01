import { bytes, hash, oid, ordered, validHeader, validHeaderSelection, validSpan, type Span } from "./languageHeader";
import { matchesTree, proof, type HeaderProof, type HeadersPreview, type HeadersReceipt, type HeadersReview } from "./languageHeaders";
import { languageRecipes, rename, sameQuery, validQuery, type LanguageQuery } from "./languageJob";
import { fields, operationApi, time, uuid, type OperationBinding } from "./workerOperation";
import { matchesRecipe, validJobPath, type JobRecord, type Recipe } from "./workspaceJob";

const api = operationApi("orchestration_workspace_job");
const command = (subscriptionId: string, action: { type: string; [k: string]: unknown }) =>
  ({ type: "publicRename", previewOnly: true, preview: { subscriptionId, command: action } });
const validSub = (id: string) => typeof id === "string" && !!id && new TextEncoder().encode(id).length <= 128;
const count = (n: number) => n >= 1 && n <= 8;
const pending = new WeakMap<HeadersReview, string>();
const reserved = new Set((
  "alignas alignof and and_eq asm auto bitand bitor bool break case catch char char8_t " +
  "char16_t char32_t class compl concept const consteval constexpr constinit const_cast continue co_await co_return " +
  "co_yield decltype default delete do double dynamic_cast else enum explicit export extern false final float for " +
  "friend goto if import inline int long main module mutable namespace new noexcept not not_eq nullptr operator " +
  "or or_eq override private protected public register reinterpret_cast requires return short signed sizeof " +
  "static static_assert static_cast struct switch template this thread_local throw true try typedef typeid " +
  "typename union unsigned using virtual void volatile wchar_t while xor xor_eq"
).split(" "));

function allowed(word: string) {
  return !reserved.has(word) && !word.includes("__") && !/^(AKIA|ASIA|gh[ousrp]_|github_pat_)/i.test(word)
    && !/password|passwd|secret|token|credential|private_?key|api_?key|cookie|authorization|bearer|[a-f0-9]{24}/i.test(word);
}

export function validRenameQuery(q?: LanguageQuery): q is LanguageQuery & { replacement: string } {
  return validQuery(rename, q) && validHeaderSelection(q) && allowed(q.identifier)
    && typeof q.replacement === "string" && allowed(q.replacement);
}

export function validRenameSelection(path: string, names: string[], query?: LanguageQuery) {
  return validRenameQuery(query) && Array.isArray(names) && count(names.length)
    && names.every((name) => typeof name === "string" && validHeader(path, name))
    && new Set(names.map((name) => name.toLowerCase())).size === names.length;
}

export async function renameDigest(t: HeadersPreview) {
  const wire = ["taomni.public-clangd-rename-preview.v1", t.recipe, t.base, t.head, t.relativePath, t.bytes, t.sha256,
    [t.query.identifier, t.query.position.line, t.query.position.character, t.query.replacement, true],
    t.headerSet.members.map((m) => [m.ordinal, m.parent, m.relativePath, m.input, m.bytes, m.sha256])];
  const value = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(JSON.stringify(wire)));
  return Array.from(new Uint8Array(value), (v) => v.toString(16).padStart(2, "0")).join("");
}

export async function inspectRename(binding: OperationBinding, subscriptionId: string, runId: string, agentId: string,
  recipe: Recipe, relativePath: string, query: LanguageQuery | undefined, names: string[]) {
  if (!validSub(subscriptionId) || !binding.dispatchId || !runId || !agentId || recipe.action !== rename
    || !languageRecipes.some((v) => matchesRecipe(v, recipe)) || !validJobPath(relativePath, recipe)
    || !query || !validRenameSelection(relativePath, names, query)) throw new Error();
  const request = () => JSON.stringify([binding, recipe, query, names]);
  const expected = request();
  const approved = await api.request<HeadersReview>(binding, command(subscriptionId, {
    type: "inspect", recipe: recipe.recipe, relativePath, headerNames: names, query,
  }), 7);
  if (request() !== expected) throw new Error();
  return verifyRenameReview(binding, subscriptionId, runId, agentId, recipe, relativePath, query, names, approved);
}

// Both an explicit list and a fully discovered tree need the same independent
// execution manifest. Neither the index digest nor its ticket can start a job.
export async function verifyRenameReview(binding: OperationBinding, subscriptionId: string, runId: string, agentId: string,
  recipe: Recipe, relativePath: string, query: LanguageQuery, names: string[], approved: HeadersReview) {
  if (!fields(approved, 10) || !validSub(subscriptionId) || !binding.dispatchId || !runId || !agentId
    || recipe.action !== rename || !languageRecipes.some((v) => matchesRecipe(v, recipe))
    || !validJobPath(relativePath, recipe) || !validRenameSelection(relativePath, names, query)
    || binding.generation !== approved.generation || binding.taskId !== approved.taskId
    || binding.dispatchId !== approved.dispatchId) throw new Error();
  const request = () => JSON.stringify([binding, recipe, query, names]);
  const expected = request();
  const { target, review, expiresAtMs } = approved;
  const stamp = JSON.stringify(approved);
  if (approved.status !== "review" || !uuid(review) || approved.subscriptionId !== subscriptionId
    || approved.runId !== runId || approved.agentId !== agentId || !time(expiresAtMs) || expiresAtMs <= Date.now()
    || expiresAtMs > Date.now() + 60000 || !fields(target, 13) || !matchesRecipe(recipe, target)
    || !sameQuery(rename, query, target.query) || target.relativePath !== relativePath
    || !oid(target.head) || !oid(target.base) || target.timeoutMs !== 30000 || !bytes(target.bytes) || !hash(target.sha256)
    || !matchesTree(target, names) || target.headerSet.manifestDigest !== await renameDigest(target)
    || request() !== expected || JSON.stringify(approved) !== stamp || expiresAtMs <= Date.now()) throw new Error();
  pending.set(approved, stamp);
  return approved;
}

export async function startRename(binding: OperationBinding, subscriptionId: string, approved: HeadersReview,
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
  if (reply.status !== "started" || reply.view !== "publicRename" || reply.review !== review
    || reply.subscriptionId !== subscriptionId || reply.manifestDigest !== manifestDigest || !uuid(reply.operationId)
    || !time(reply.expiresAtMs) || reply.expiresAtMs <= Date.now() || reply.expiresAtMs > Date.now() + 90000) throw new Error();
  return reply.operationId;
}

export interface RenamePreview {
  operationId: string;
  view: "publicRename";
  action: typeof rename;
  recipe: "cpp-rename-preview";
  exitCode: 0;
  query: LanguageQuery & { replacement: string };
  sha256: string;
  headerDigests: string[];
  headerDefinition: { ordinal: number; range: Span };
  changes: { source: Span[]; headers: Span[][] };
  candidateDigests: string[];
}

function validChanges(info: RenamePreview) {
  const { headerDefinition: definition, changes, candidateDigests: after } = info;
  const { identifier, position } = info.query;
  const before = [info.sha256, ...info.headerDigests];
  if (!fields(changes, 2) || !Array.isArray(changes.headers) || changes.headers.length !== info.headerDigests.length
    || !Array.isArray(after) || after.length !== before.length || !after.every(hash)
    || !fields(definition, 2) || !Number.isInteger(definition.ordinal) || definition.ordinal < 1
    || definition.ordinal > info.headerDigests.length || !validSpan(definition.range, identifier.length, false)) return false;
  let remaining = 128;
  for (const [index, list] of [changes.source, ...changes.headers].entries()) {
    if (!Array.isArray(list) || list.length > remaining || !ordered(list, identifier.length, !index)
      || (!list.length) !== (after[index] === before[index])) return false;
    remaining -= list.length;
    const cursor = index === 0 ? position : index === definition.ordinal ? definition.range.start : null;
    if (cursor && !list.some(({ start }) => start.line === cursor.line && start.character === cursor.character)) return false;
  }
  return true;
}

export async function readRenamePreview(binding: OperationBinding, subscriptionId: string, row: JobRecord,
  original?: HeadersReceipt) {
  const { operationId } = row;
  if (!binding.dispatchId || !validSub(subscriptionId) || binding.dispatchId !== row.dispatchId || row.exitCode !== 0
    || (original && (original.operationId !== operationId || original.subscriptionId !== subscriptionId))
    || row.view !== "publicRename" || row.state !== "ready" || !uuid(operationId) || row.action !== rename
    || row.recipe !== "cpp-rename-preview" || !time(row.expiresAtMs)
    || row.expiresAtMs <= Date.now() || row.expiresAtMs > Date.now() + 90000) throw new Error();
  const reply = await api.request<{
    status: string; operationId: string; expiresAtMs: number; result: RenamePreview; subscriptionId: string;
  }>(binding, command(subscriptionId, { type: "locations", operationId }), 5);
  const info = reply.result;
  if (reply.status !== "locations" || reply.operationId !== operationId || reply.subscriptionId !== subscriptionId
    || reply.expiresAtMs !== row.expiresAtMs || reply.expiresAtMs <= Date.now()
    || !fields(info, 11) || info.operationId !== operationId || info.action !== rename
    || info.recipe !== row.recipe || info.view !== "publicRename" || info.exitCode !== 0
    || !hash(info.sha256) || !Array.isArray(info.headerDigests) || !count(info.headerDigests.length)
    || !info.headerDigests.every(hash) || new Set([info.sha256, ...info.headerDigests]).size !== info.headerDigests.length + 1
    || !validRenameQuery(info.query) || !validChanges(info)
    || (original && (info.sha256 !== original.source || !sameQuery(rename, original.query, info.query)
      || JSON.stringify(original.members) !== JSON.stringify(info.headerDigests)))) throw new Error();
  return info;
}
