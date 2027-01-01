/** A per-actor number never doubles as a protocol ID or a write capability. */
export interface AcpTarget {
  generation: string;
  taskId: string;
  dispatchId: string;
}

export interface AcpItem {
  ordinal: number;
  kind: "toolCall" | "terminal" | "subagent";
  parent: number;
  attempted: boolean;
}

export interface AcpView extends AcpTarget {
  status: "available";
  review: string;
  expiresAtMs: number;
  items: AcpItem[];
  tree?: AcpTreeView;
  unavailable?: AcpCounts;
}

export interface AcpCounts {
  reported: boolean;
  terminals: number;
  toolCalls: number;
  subagents: number;
  other: number;
}

export interface AcpTreeArchive {
  originalLevels: number;
  root: AcpCounts;
  total: AcpCounts;
}

export interface AcpTreeSummary {
  version: 1 | 2 | 3;
  closed?: AcpTreeArchive;
  levels: number;
  root: AcpCounts;
  total: AcpCounts;
}

export interface AcpTreeNode extends Omit<AcpItem, "attempted"> {
  mode: "ready" | "requested" | "unavailable" | "waiting";
}

export interface AcpTreeView {
  version: 1 | 2 | 3;
  closed?: AcpTreeArchive;
  nodes: AcpTreeNode[];
}

interface DirectScope {
  history: AcpCounts;
  live: AcpCounts;
}

interface TreeScope {
  summary: AcpTreeSummary;
  live: AcpCounts;
}

const categories = ["terminals", "toolCalls", "subagents"] as const;
const countKey = { terminal: "terminals", toolCall: "toolCalls", subagent: "subagents" } as const;

export function treeSize(counts: AcpCounts) {
  return counts.terminals + counts.toolCalls + counts.subagents;
}

function validCounts(raw: AcpCounts, empty = false) {
  return !!raw && Object.keys(raw).length === 5 && raw.other === 0
    && categories.every((key) => Number.isSafeInteger(raw[key]) && raw[key] >= 0 && raw[key] <= 32)
    && treeSize(raw) >= (empty ? 0 : 1) && treeSize(raw) <= 32 && raw.reported === (treeSize(raw) > 0);
}

function topology(root: AcpCounts, total: AcpCounts, levels: number) {
  return validCounts(root) && validCounts(total) && categories.every((k) => root[k] <= total[k])
    && Number.isSafeInteger(levels) && levels >= 0 && levels <= 4 && levels <= total.subagents
    && (root.subagents === 0 ? levels === 0 && treeSize(root) === treeSize(total)
      : levels >= 1 && (total.subagents === root.subagents) === (levels === 1)
        && total.subagents - root.subagents + 1 >= levels);
}

function exactArchive(value: AcpTreeArchive | undefined, expected: AcpTreeArchive) {
  return !!value && Object.keys(value).length === 3 && value.originalLevels === expected.originalLevels
    && validCounts(value.root, true) && validCounts(value.total)
    && categories.every((k) => value.root[k] === expected.root[k] && value.total[k] === expected.total[k]);
}

function combine(a: AcpCounts, b: AcpCounts): AcpCounts {
  return { reported: true, other: 0, terminals: a.terminals + b.terminals,
    toolCalls: a.toolCalls + b.toolCalls, subagents: a.subagents + b.subagents };
}

export function validTreeSummary(summary: AcpTreeSummary, live: AcpCounts) {
  if (!summary || !validCounts(live)) return false;
  const { levels, root, total, closed } = summary;
  if (!topology(root, total, levels) || !categories.every((k) => live[k] <= root[k])) return false;
  if (summary.version === 1) return Object.keys(summary).length === 4 && !("closed" in summary);
  // A retained tree with only direct work still needs every closed
  // child. It cannot use a flat history or a v2 mixed-tree receipt.
  const supported = (summary.version === 2 && levels > 0)
    || (summary.version === 3 && levels === 0 && root.subagents === 0
      && !!closed?.root && closed.root.subagents > 0 && closed.originalLevels > 0);
  return supported && Object.keys(summary).length === 5
    && !!closed && Object.keys(closed).length === 3 && validCounts(closed.root, true) && validCounts(closed.total)
    && categories.every((k) => closed.root[k] <= closed.total[k]) && closed.originalLevels >= levels
    && closed.originalLevels - levels <= closed.total.subagents
    && topology(combine(root, closed.root), combine(total, closed.total), closed.originalLevels);
}

/** Local ordinals only. A non-actionable parent stays in the path. */
export function treePath(tree: AcpTreeView, id: number): AcpTreeNode[] {
  const result: AcpTreeNode[] = [];
  const seen = new Set<number>();
  while (id !== 0) {
    const node = tree.nodes.find((row) => row.ordinal === id);
    if (!node || seen.has(id) || (result.length > 0 && node.kind !== "subagent") || result.length > 4) return [];
    seen.add(id);
    result.unshift(node);
    id = node.parent;
  }
  return result;
}

function verifyTree(view: AcpView, scope: TreeScope) {
  const tree = view.tree;
  if (!tree || !validTreeSummary(scope.summary, scope.live) || tree.version !== scope.summary.version
    || !Array.isArray(tree.nodes) || tree.nodes.length < 1 || tree.nodes.length > treeSize(scope.summary.total)) return false;
  const closed = scope.summary.closed;
  if (closed ? Object.keys(tree).length !== 3 || !exactArchive(tree.closed, closed)
    : Object.keys(tree).length !== 2 || "closed" in tree) return false;
  let prior = 0;
  const root = { terminals: 0, toolCalls: 0, subagents: 0 };
  const all = { ...root };
  let count = 0;
  for (const row of tree.nodes) {
    if (!row || Object.keys(row).length !== 4 || !ordinal(row.ordinal) || row.ordinal <= prior || row.ordinal > 32
      || !["terminal", "toolCall", "subagent"].includes(row.kind)
      || !["ready", "requested", "unavailable", "waiting"].includes(row.mode)
      || (row.parent !== 0 && (!ordinal(row.parent) || row.parent > 32 || row.parent === row.ordinal))) return false;
    // Archived identities never receive ordinals in a replacement.
    if (closed && row.ordinal > treeSize(scope.summary.total)) return false;
    prior = row.ordinal;
    all[countKey[row.kind]]++;
    if (!row.parent) root[countKey[row.kind]]++;
    if (row.mode === "ready" || row.mode === "requested") {
      const item = view.items[count++];
      if (!item || item.ordinal !== row.ordinal || item.parent !== row.parent || item.kind !== row.kind
        || item.attempted !== (row.mode === "requested")) return false;
    }
  }
  if (view.items.length !== count || !categories.every((k) =>
    root[k] === scope.live[k] && all[k] <= scope.summary.total[k])) return false;
  for (const row of tree.nodes) {
    const path = treePath(tree, row.ordinal);
    if (path.length === 0 || path.filter((step) => step.kind === "subagent").length > scope.summary.levels
      || row.mode === "waiting" && (row.kind !== "subagent" || !tree.nodes.some((n) => n.parent === row.ordinal))) return false;
  }
  return true;
}


const uuid = (s: unknown) => typeof s === "string" && /^[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/.test(s);
const ordinal = (n: number) => Number.isSafeInteger(n) && n > 0 && n <= 4096;

function same(view: AcpTarget, target: AcpTarget) {
  return !!view && view.taskId === target.taskId && view.dispatchId === target.dispatchId && view.generation === target.generation;
}

// After a mixed replay the root can still list a finished item or one
// without a cancellation option. Only a current, per-kind accounting from
// the inspecting actor can explain missing controls. History never does.
function directMembers(view: AcpView, { live, history }: DirectScope) {
  if (!validCounts(live) || !validCounts(history) || treeSize(live) + treeSize(history) > 32) return false;
  const visible = { terminals: 0, toolCalls: 0, subagents: 0 };
  for (const item of view.items) {
    if (item.parent !== 0 || item.ordinal > 32) return false;
    visible[countKey[item.kind]]++;
  }
  return categories.every((kind) => live[kind] === visible[kind] + (view.unavailable?.[kind] ?? 0));
}

export function acpView(value: unknown, target: AcpTarget, scope?: TreeScope | DirectScope): AcpView | null {
  const view = value as AcpView;
  if (!same(view, target)) return null;
  const tree = scope && "summary" in scope ? scope : undefined;
  const direct = scope && "history" in scope ? scope : undefined;
  const missing = Object.hasOwn(view, "unavailable");
  if ((tree && direct) || (missing && (!direct || !view.unavailable || !validCounts(view.unavailable)))) return null;
  if (Object.keys(view).length !== (tree || missing ? 8 : 7) || view.status !== "available"
    || !uuid(view.review) || !Number.isSafeInteger(view.expiresAtMs) || view.expiresAtMs < 0
    || view.expiresAtMs > Date.now() + 60_000 || !Array.isArray(view.items) || view.items.length > 4096) return null;
  const seen = new Map<number, AcpItem>();
  for (const item of view.items) {
    if (!item || Object.keys(item).length !== 4 || !ordinal(item.ordinal) || seen.has(item.ordinal)
      || typeof item.attempted !== "boolean" || !["terminal", "toolCall", "subagent"].includes(item.kind)
      || (item.parent !== 0 && (!ordinal(item.parent) || item.parent === item.ordinal))) return null;
    seen.set(item.ordinal, item);
  }
  // A parent without its own cancel permission need not appear in the list.
  for (const item of view.items) {
    let parent = seen.get(item.parent);
    let depth = 0;
    while (parent) {
      if (parent.kind !== "subagent" || ++depth >= seen.size) return null;
      parent = seen.get(parent.parent);
    }
  }
  if (tree && !verifyTree(view, tree)) return null;
  if (direct && !directMembers(view, direct)) return null;
  return structuredClone(view);
}

export function acpReceipt(raw: unknown, view: AcpView, item: AcpItem): "accepted" | "sent" | "unconfirmed" {
  const receipt = raw as AcpTarget & { status: string; review: string; ordinal: number; kind: string; operationId: string };
  if (same(receipt, view) && Object.keys(receipt).length === 8 && !item.attempted
    && receipt.review === view.review && receipt.kind === item.kind
    && receipt.ordinal === item.ordinal && uuid(receipt.operationId) && receipt.operationId !== view.review) {
    if (item.kind === "subagent" && receipt.status === "sent") return "sent";
    if (item.kind !== "subagent" && receipt.status === "accepted") return "accepted";
  }
  return "unconfirmed";
}

export interface InterruptionReview extends AcpTarget {
  expiresAtMs: number;
  review: string;
  status: "running";
}

export function interruptReview(raw: unknown, target: AcpTarget, now: number): InterruptionReview | null {
  const view = raw as InterruptionReview;
  return same(view, target) && Object.keys(view).length === 6 && view.status === "running" && uuid(view.review)
    && Number.isSafeInteger(view.expiresAtMs) && view.expiresAtMs > now && view.expiresAtMs <= now + 60_000
    ? { ...view } : null;
}

export function interruptSent(raw: unknown, view: InterruptionReview) {
  const reply = raw as AcpTarget & { status: string; review: string; ordinal: number; kind: string; operationId: string };
  return same(reply, view) && Object.keys(reply).length === 8 && reply.review === view.review
    && reply.kind === "foreground" && reply.ordinal === 1 && reply.status === "sent"
    && uuid(reply.operationId) && reply.operationId !== view.review;
}
