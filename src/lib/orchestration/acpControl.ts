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
}

const uuid = (s: unknown) => typeof s === "string" && /^[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/.test(s);
const ordinal = (n: number) => Number.isSafeInteger(n) && n > 0 && n <= 4096;

function same(view: AcpTarget, target: AcpTarget) {
  return !!view && view.taskId === target.taskId && view.dispatchId === target.dispatchId && view.generation === target.generation;
}

export function acpView(value: unknown, target: AcpTarget): AcpView | null {
  const view = value as AcpView;
  if (!same(view, target) || Object.keys(view).length !== 7 || view.status !== "available"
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
  return view;
}

export function acpReceipt(raw: unknown, view: AcpView, item: AcpItem): "accepted" | "sent" | "unconfirmed" {
  const receipt = raw as AcpTarget & { status: string; review: string; ordinal: number; kind: string; operationId: string };
  if (same(receipt, view) && Object.keys(receipt).length === 8 && !item.attempted
    && receipt.review === view.review && receipt.kind === item.kind
    && receipt.ordinal === item.ordinal && uuid(receipt.operationId)) {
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
    ? view : null;
}

export function interruptSent(raw: unknown, view: InterruptionReview) {
  const reply = raw as AcpTarget & { status: string; review: string; ordinal: number; kind: string; operationId: string };
  return same(reply, view) && Object.keys(reply).length === 8 && reply.review === view.review
    && reply.kind === "foreground" && reply.ordinal === 1 && reply.status === "sent"
    && uuid(reply.operationId) && reply.operationId !== view.review;
}
