import { fields, operationApi, time, uuid, type OperationBinding } from "./workerOperation";
import { languageRecipes, rename, sameQuery, validQuery, type LanguageQuery } from "./languageJob";
import { matchesRecipe, validJobPath, type Preview, type Recipe } from "./workspaceJob";
import {
  bytes, hash, headerAction, oid, validHeader, validHeaderSelection, verifyHeaderReview, type ReviewReply,
} from "./languageHeader";
import { validRenameQuery, verifyRenameReview } from "./languageHeaderRename";
import { verifyHeadersReview, type HeadersReview } from "./languageHeaders";

const api = operationApi("orchestration_workspace_job");
export interface DiscoverySource {
  binding: OperationBinding;
  subscriptionId: string;
  agentId: string;
  runId: string;
  recipe: Recipe;
  query: LanguageQuery;
  relativePath: string;
}
export interface DiscoveryContext extends DiscoverySource {
  limit: number;
}
interface Dependency {
  name: string;
  ordinal: number;
  parent: number;
}
interface Reviewed extends Dependency {
  bytes: number;
  sha256: string;
}
export interface DependencyPreview extends Preview {
  query: LanguageQuery;
  discovery: {
    limit: number;
    deadline: number;
    reviewed: Reviewed[];
    next: Dependency | null;
    indexDigest: string;
  };
}
export interface DiscoveryReview extends OperationBinding {
  status: "dependencies";
  subscriptionId: string;
  runId: string;
  agentId: string;
  review: string;
  target: DependencyPreview;
  expiresAtMs: number;
}
export type DiscoveredHeaders =
  | { view: "publicHeader"; approval: ReviewReply }
  | { view: "publicHeaders" | "publicRename"; approval: HeadersReview };

const claims = new WeakMap<DiscoveryReview, string>();
const stamp = (context: DiscoveryContext, review?: DiscoveryReview) => JSON.stringify([context, review]);
const action = ({ subscriptionId, recipe }: DiscoveryContext, command: { type: string; [k: string]: unknown }) =>
  ({ type: "headerDiscovery", discovery: { subscriptionId, command, ...(recipe.action === rename ? { previewOnly: true } : {}) } });

function validContext(c: DiscoveryContext) {
  const { binding, recipe, relativePath, query, subscriptionId } = c;
  return fields(binding, 3) && !!binding.generation && !!binding.taskId && !!binding.dispatchId
    && typeof subscriptionId === "string" && !!subscriptionId && new TextEncoder().encode(subscriptionId).length <= 128
    && !!c.agentId && !!c.runId && languageRecipes.some((r) => matchesRecipe(r, recipe))
    && (recipe.action === rename ? validRenameQuery(query)
      : headerAction(recipe.action) && validQuery(recipe.action, query) && validHeaderSelection(query))
    && validJobPath(relativePath, recipe)
    && relativePath.endsWith(".cpp") && Number.isInteger(c.limit) && c.limit >= 1 && c.limit <= 8;
}

export async function discoveryDigest(subscriptionId: string, t: DependencyPreview) {
  const { limit, deadline, reviewed, next } = t.discovery;
  const preview = t.action === rename;
  const domain = preview ? "taomni.clangd.rename-include-index.v1" : "taomni.clangd.include-index.v1";
  const wire = [domain, subscriptionId, t.recipe, t.base, t.head, t.relativePath, t.bytes, t.sha256,
    [t.query.identifier, t.query.position.line, t.query.position.character, ...(preview ? [t.query.replacement, t.query.dryRun] : [])],
    limit, deadline, reviewed.map((m) => [m.ordinal, m.parent, m.name, m.bytes, m.sha256]),
    next ? [next.ordinal, next.parent, next.name] : null];
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(JSON.stringify(wire)));
  return Array.from(new Uint8Array(digest), (part) => part.toString(16).padStart(2, "0")).join("");
}

function sameEntry(a: Preview, b: Preview) {
  return a.sha256 === b.sha256 && a.bytes === b.bytes && a.head === b.head && a.base === b.base;
}

function sameLink(a: Dependency, b: Dependency) {
  return a.name === b.name && a.ordinal === b.ordinal && a.parent === b.parent;
}

function orderedIndex(t: DependencyPreview, prior?: DependencyPreview) {
  const { reviewed, next, limit, deadline } = t.discovery;
  const previous = prior?.discovery;
  if (!Array.isArray(reviewed) || reviewed.length > limit || (next !== null && !fields(next, 3))
    || (next && reviewed.length === limit) || (!next && !reviewed.length)) return false;
  if (!previous && reviewed.length) return false;
  if (previous && (deadline !== previous.deadline || !previous.next || !sameEntry(t, prior!)
    || reviewed.length !== previous.reviewed.length + 1)) return false;
  const ancestors = [0];
  const names = new Set<string>();
  const hashes = new Set([t.sha256]);
  let total = t.bytes;
  let rootCount = 0;
  function check(link: Dependency, index: number) {
    const parent = ancestors.indexOf(link.parent);
    if (parent < 0 || link.ordinal !== index + 1 || typeof link.name !== "string"
      || !validHeader(t.relativePath, link.name) || names.has(link.name.toLowerCase())
      || /token|passwd|authorization|authkey|api_?key|cookie|bearer|[0-9a-f]{24}/i.test(link.name)) return false;
    ancestors.splice(parent + 1, ancestors.length, link.ordinal);
    names.add(link.name.toLowerCase());
    if (link.parent === 0) rootCount++;
    return rootCount <= t.query.position.line;
  }
  for (const [i, file] of reviewed.entries()) {
    if (!fields(file, 5) || !check(file, i) || !bytes(file.bytes) || !hash(file.sha256) || hashes.has(file.sha256)) return false;
    const old = previous?.reviewed[i];
    if (old ? (!sameLink(old, file) || !sameEntryBytes(old, file)) : (!previous?.next || !sameLink(previous.next, file))) return false;
    hashes.add(file.sha256);
    total += file.bytes;
  }
  return total <= 512 * 1024 && (!next || check(next, reviewed.length));
}

function sameEntryBytes(a: { bytes: number; sha256: string }, b: { bytes: number; sha256: string }) {
  return a.bytes === b.bytes && a.sha256 === b.sha256;
}

async function inspect(c: DiscoveryContext, cmd: Parameters<typeof action>[1], prior?: DiscoveryReview) {
  const original = stamp(c, prior);
  const row = await api.request<DiscoveryReview>(c.binding, action(c, cmd), 7);
  const snapshot = stamp(c, row);
  const { target: t, expiresAtMs } = row;
  if (row.status !== "dependencies" || !uuid(row.review) || row.review === prior?.review || row.runId !== c.runId
    || row.subscriptionId !== c.subscriptionId || row.agentId !== c.agentId || !time(expiresAtMs)
    || expiresAtMs <= Date.now() || expiresAtMs > Date.now() + 60000 || !fields(t, 13)
    || !matchesRecipe(c.recipe, t) || (!headerAction(c.recipe.action) && c.recipe.action !== rename)
    || !sameQuery(c.recipe.action, c.query, t.query)
    || t.relativePath !== c.relativePath || t.timeoutMs !== 30000 || !hash(t.sha256)
    || !oid(t.head) || !oid(t.base) || !bytes(t.bytes) || !fields(t.discovery, 5)
    || t.discovery.limit !== c.limit || !time(t.discovery.deadline) || t.discovery.deadline > Date.now() + 180000
    || expiresAtMs > t.discovery.deadline || !hash(t.discovery.indexDigest) || !orderedIndex(t, prior?.target)
    || t.discovery.indexDigest !== await discoveryDigest(c.subscriptionId, t)
    || snapshot !== stamp(c, row) || stamp(c, prior) !== original
    || (prior && prior.expiresAtMs <= Date.now()) || expiresAtMs <= Date.now()) throw new Error();
  claims.set(row, snapshot);
  return row;
}

function consume(c: DiscoveryContext, row: DiscoveryReview) {
  const expected = claims.get(row);
  claims.delete(row);
  if (!expected || stamp(c, row) !== expected || row.expiresAtMs <= Date.now() || !validContext(c)) throw new Error();
  return { review: row.review, indexDigest: row.target.discovery.indexDigest };
}

export async function inspectEntry(c: DiscoveryContext, publicSource: boolean) {
  if (publicSource !== true || !validContext(c)) throw new Error();
  return inspect(c, { type: "begin", recipe: c.recipe.recipe, relativePath: c.relativePath, query: c.query,
    limit: c.limit, publicSource });
}

export async function readMember(c: DiscoveryContext, row: DiscoveryReview, publicHeader: boolean) {
  const { next } = row.target.discovery;
  if (!next || publicHeader !== true) throw new Error();
  return inspect(c, { type: "read", ...consume(c, row), ordinal: next.ordinal,
    parent: next.parent, name: next.name, publicHeader }, row);
}

export async function discardDiscovery(c: DiscoveryContext, row: DiscoveryReview) {
  const cmd = action(c, { type: "discard", ...consume(c, row) });
  const reply = await api.request<{ status: string; review: string; subscriptionId: string }>(c.binding, cmd, 3);
  if (reply.status !== "discarded" || reply.review !== row.review || reply.subscriptionId !== c.subscriptionId) throw new Error();
}

// This exchanges a completed index for a separate, unapproved execution review.
// Starting clangd still requires the corresponding header or rename consent.
export async function finishDiscovery(c: DiscoveryContext, row: DiscoveryReview, confirmedIndex: boolean): Promise<DiscoveredHeaders> {
  const { reviewed, next } = row.target.discovery;
  if (next || !reviewed.length || confirmedIndex !== true) throw new Error();
  const original = stamp(c, row);
  const cmd = action(c, { type: "finish", ...consume(c, row), confirmedIndex });
  const { binding, subscriptionId, runId, agentId, recipe, relativePath, query } = c;
  const args = [binding, subscriptionId, runId, agentId, recipe, relativePath, query] as const;
  const valid = (approval: ReviewReply | HeadersReview) => stamp(c, row) === original && row.expiresAtMs > Date.now()
    && approval.review !== row.review && sameEntry(row.target, approval.target);
  const preview = recipe.action === rename;
  if (!preview && reviewed.length === 1) {
    const approval = await verifyHeaderReview(...args, reviewed[0].name, await api.request<ReviewReply>(binding, cmd, 7));
    if (!valid(approval) || !sameEntryBytes(reviewed[0], approval.target.header)) throw new Error();
    return { view: "publicHeader", approval };
  }
  const approval = await (preview ? verifyRenameReview : verifyHeadersReview)(...args, reviewed.map((file) => file.name),
    await api.request<HeadersReview>(binding, cmd, 7));
  if (!valid(approval) || !reviewed.every((f, i) => {
    const m = approval.target.headerSet.members[i];
    return f.ordinal === m.ordinal && f.parent === m.parent && sameEntryBytes(f, m);
  })) throw new Error();
  return { view: preview ? "publicRename" : "publicHeaders", approval };
}
