// Rendering and consent use the same complete, immutable numbered graph.
// File names and stamps remain local. The Worker receives only count, direct
// edges and transitive impact rows for an independently confirmed project.
import { sensitive } from "./publicDisclosureNames";
import { fields } from "./workerOperation";
import { worktreeDisclosure, type SealedReview, type WorktreeOwner } from "./worktreeDisclosure";

export const graphStates = {
  reading: "orchestration.includeGraphReading",
  ready: "orchestration.includeGraphReady",
  consumed: "orchestration.includeGraphConsumed",
  cancelling: "orchestration.includeGraphCancelling",
  cancelled: "orchestration.includeGraphCancelled",
  revoked: "orchestration.includeGraphRevoked",
  expired: "orchestration.includeGraphExpired",
  interrupted: "orchestration.includeGraphInterrupted",
  failed: "orchestration.includeGraphFailed",
  unconfirmed: "orchestration.includeGraphUnknown",
} as const;

export interface GraphChoice {
  readonly entries: readonly string[];
  readonly maximum: number;
}
interface GraphFile {
  readonly relative: string;
  readonly bytes: number;
  readonly sha256: string;
}
type Rows = readonly (readonly number[])[];
export interface DependencyGraph {
  readonly entries: number;
  readonly maximum: number;
  readonly files: readonly GraphFile[];
  readonly pending: readonly string[];
  readonly links: Rows;
  readonly impacts: Rows;
}
export interface GraphReview extends SealedReview {
  readonly graph: DependencyGraph;
}
const channel = worktreeDisclosure<GraphReview>("includeGraph");
const forbidden = /vendor|target|node_modules|build|generated|ghp_|github_pat_|bearer|^gh[sour]_|^(?:akia|asia)|[a-f0-9]{24}/i;

function path(value: string, entry: boolean): boolean {
  if (typeof value !== "string" || value.length > 160 || !/^[a-zA-Z0-9_./-]+$/.test(value)) return false;
  const parts = value.split("/");
  const leaf = parts.pop() ?? "";
  if (parts.length > 4 || (entry ? !/\.cpp$/.test(leaf) : !/\.h(?:pp)?$/.test(leaf))) return false;
  parts.push(leaf.slice(0, leaf.lastIndexOf(".")));
  return parts.every((part) => /^[a-zA-Z][a-zA-Z0-9_-]{0,63}$/.test(part)
    && !forbidden.test(part) && !sensitive.test(part));
}

function distinct(values: readonly string[]) {
  const names = new Set<string>();
  const directories = new Map<string, string>();
  for (const name of values) {
    if (names.has(name.toLowerCase())) return false;
    names.add(name.toLowerCase());
    let parent = "";
    for (const dir of name.split("/").slice(0, -1)) {
      parent += dir + "/";
      const lower = parent.toLowerCase();
      if ((directories.get(lower) ?? parent) !== parent) return false;
      directories.set(lower, parent);
    }
  }
  return true;
}

export function validEntries(names: readonly string[]) {
  return Array.isArray(names) && names.length >= 2 && names.length <= 4
    && Array.from(names).every((n) => path(n, true)) && distinct(names);
}

export function validGraphChoice(choice: GraphChoice) {
  return fields(choice, 2) && validEntries(choice.entries)
    && Number.isInteger(choice.maximum) && choice.maximum >= 1 && choice.maximum <= 8;
}

function same(left: readonly number[], right: readonly number[]) {
  return Array.isArray(right) && left.length === right.length && left.every((v, i) => v === right[i]);
}

function numbered(graph: DependencyGraph, names: readonly string[]) {
  const { links, entries, impacts, files } = graph;
  if (!Array.isArray(links) || links.length !== files.length
    || !Array.isArray(impacts) || impacts.length !== names.length - entries) return false;
  let next = entries;
  for (const [i, row] of links.entries()) {
    if (i >= next || !Array.isArray(row) || row.length > 8 || (i < entries && row.length === 0)
      || new Set(row).size !== row.length) return false;
    const prefix = names[i].slice(0, names[i].lastIndexOf("/") + 1);
    for (const number of row) {
      if (!Number.isInteger(number) || number <= entries || number > names.length || number > next + 1
        || !names[number - 1].startsWith(prefix)) return false;
      if (number > next) next++;
    }
  }
  if (next !== names.length) return false;

  // A later file can refer to an earlier one. Recompute the reachability
  // of each source separately and reject cycles or missing impact entries.
  const verified = names.slice(entries).map((): number[] => []);
  for (let unit = 0; unit < entries; unit++) {
    const seen = new Set<number>();
    const opening = new Set<number>();
    function visit(node: number): boolean {
      if (opening.has(node)) return false;
      if (seen.has(node)) return true;
      seen.add(node);
      opening.add(node);
      for (const child of graph.links[node] ?? []) if (!visit(child - 1)) return false;
      opening.delete(node);
      return true;
    }
    if (!visit(unit)) return false;
    verified.forEach((row, i) => { if (seen.has(i + entries)) row.push(unit + 1); });
  }
  if (!verified.every((row, i) => same(row, impacts[i]))) return false;
  if (graph.pending.length) return true;
  const linked = new Set([1]);
  for (let i = 1; i < entries; i++) {
    for (const row of verified) if (row.some((id) => linked.has(id))) row.forEach((id) => linked.add(id));
  }
  return linked.size === entries;
}

function matches(graph: DependencyGraph, choice: GraphChoice, prior?: GraphReview) {
  if (!fields(graph, 6) || graph.entries !== choice.entries.length || graph.maximum !== choice.maximum
    || !Array.isArray(graph.files) || !Array.isArray(graph.pending)
    || graph.files.length !== (prior ? prior.graph.files.length + 1 : graph.entries)
    || graph.files.length + graph.pending.length > graph.entries + graph.maximum) return false;
  let total = 0;
  for (const f of graph.files) {
    if (!fields(f, 3) || !Number.isInteger(f.bytes) || f.bytes < 1 || f.bytes > 131072
      || typeof f.sha256 !== "string" || !/^[0-9a-f]{64}$/.test(f.sha256)) return false;
    total += f.bytes;
  }
  const names = [...graph.files.map((f) => f.relative), ...graph.pending];
  if (total > 524288 || !names.every((name, i) => path(name, i < graph.entries))
    || !distinct(names) || !choice.entries.every((name, i) => names[i] === name) || !numbered(graph, names)) return false;
  if (!prior) return true;
  const previous = prior.graph;
  return previous.pending.length > 0
    && previous.pending.every((name, i) => names[previous.files.length + i] === name)
    && previous.files.every((f, i) => f.relative === graph.files[i].relative
      && f.bytes === graph.files[i].bytes && f.sha256 === graph.files[i].sha256
      && same(previous.links[i], graph.links[i]));
}

function immutable(rows: Rows) {
  return Object.freeze(rows.map((row) => Object.freeze([...row])));
}

function confirm(reply: GraphReview, choice: GraphChoice, prior?: GraphReview): GraphReview {
  const { graph, review, digest, agentId, expiresAtMs } = reply;
  if (!matches(graph, choice, prior)) throw new Error();
  return Object.freeze({
    review, digest, agentId, expiresAtMs,
    graph: Object.freeze({
      entries: graph.entries, maximum: graph.maximum,
      files: Object.freeze(graph.files.map((f) => Object.freeze({ ...f }))),
      pending: Object.freeze([...graph.pending]), links: immutable(graph.links), impacts: immutable(graph.impacts),
    }),
  });
}

export async function beginGraph(b: WorktreeOwner, choice: GraphChoice) {
  if (!validGraphChoice(choice)) throw new Error();
  const input = { entries: [...choice.entries], maximum: choice.maximum };
  return channel.inspect(b, { type: "begin", ...input, inspectEntries: true }, 5, (reply) => confirm(reply, input));
}

function eligible(b: WorktreeOwner, view: GraphReview) {
  return b.agentId === view.agentId && view.expiresAtMs > Date.now() && view.expiresAtMs <= Date.now() + 60000;
}

export async function inspectHeader(b: WorktreeOwner, view: GraphReview) {
  const { graph, digest, review } = view;
  if (!eligible(b, view) || !graph.pending.length) throw new Error();
  const choice = { maximum: graph.maximum, entries: graph.files.slice(0, graph.entries).map((f) => f.relative) };
  return channel.inspect(b, {
    type: "read", review, digest, ordinal: graph.files.length + 1, relative: graph.pending[0], inspectHeader: true,
  }, 5, (reply) => confirm(reply, choice, view), view);
}

export async function shareGraph(b: WorktreeOwner, view: GraphReview, publicGraph: boolean, shareOnce: boolean) {
  if (!eligible(b, view) || view.graph.pending.length || !publicGraph || !shareOnce) throw new Error();
  return channel.start(b, view, { graph: view.graph, publicGraph: true, shareOnce: true });
}

export const dismissGraph = channel.dismiss;
export const graphHistory = channel.history;
export const revokeGraph = channel.withdraw;
