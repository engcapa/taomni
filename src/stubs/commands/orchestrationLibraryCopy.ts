import { loopback, validCopyChoice, type CopyChoice, type CopySource } from "../../lib/orchestration/libraryCopy";
import type { ProfileTarget } from "../../lib/orchestration/developmentProfiles";

// Preview-only renderer. There is no library commit or matching operation
// in a browser. The ordinary Session editor supplies the selected bookmark.
type Desktop = { generation: string };
type Pending = ProfileTarget & CopyChoice & {
  status: "source" | "copy";
  review: string;
  operationId: string;
  copyId: string;
  issuedAtMs: number;
  binding: string;
};
const held = new WeakMap<Desktop, Pending>();

function stage(p: Pending) {
  const { operationId, copyId, issuedAtMs, binding, generation, subscriptionId, review, status, selected } = p;
  const address = loopback(selected.port);
  return {
    generation, subscriptionId, status, review, expiresAtMs: issuedAtMs + 90_000,
    receipt: { operationId, copyId, issuedAtMs, binding },
    entry: { name: "Dev · " + p.label, port: selected.port, protocol: "Browser",
      address, hasCredentials: false, developmentOnly: true },
    source: { sessionId: selected.sessionId, createdAt: selected.createdAt, port: selected.port,
      address, protocol: "Browser", name: "Dev " + selected.label, tag: "public-development", lastConnectedAt: null },
    opened: false, overwroteExisting: false, aiWriteDisabled: true, workerGrant: false,
  };
}

export function bookmarkFixture(args: Record<string, unknown>, state: Desktop) {
  const request = args.request as Record<string, unknown> | undefined;
  const action = request?.publicCopy as Record<string, unknown> | undefined;
  if (!action) return undefined;
  const fail = (): never => { throw new Error("Native approval required"); };
  if (new URLSearchParams(location.search).get("fleetFixture") !== "library-copy"
    || !request || request.generation !== state.generation || typeof request.subscriptionId !== "string"
    || !request.subscriptionId || request.profile || request.command) return fail();
  const target = { generation: state.generation, subscriptionId: request.subscriptionId };
  if (action.type === "inspect") {
    const choice = { selected: action.selected as CopySource, label: action.label as string };
    if (!validCopyChoice(choice)) return fail();
    const pending: Pending = {
      ...target, ...choice, review: crypto.randomUUID(), status: "source",
      operationId: crypto.randomUUID(), copyId: crypto.randomUUID(), binding: "d".repeat(64), issuedAtMs: Date.now(),
    };
    held.set(state, pending);
    if (new URLSearchParams(location.search).get("delayCopy") === "1") {
      return new Promise<ReturnType<typeof stage>>((resolve) => {
        window.setTimeout(() => resolve(stage(pending)), 1200);
      });
    }
    return stage(pending);
  }
  const current = held.get(state);
  if (!current || current.review !== action.review || current.operationId !== action.operationId
    || current.subscriptionId !== target.subscriptionId || current.generation !== target.generation) return fail();
  held.delete(state);
  if (action.type === "dismiss") {
    return { ...target, status: "dismissed", review: current.review, operationId: current.operationId };
  }
  if (action.type !== "approveSource" || current.status !== "source" || action.binding !== current.binding
    || action.publicDevelopment !== true || action.acknowledgeHistory !== true || Date.now() >= current.issuedAtMs + 90_000) {
    return fail();
  }
  const next: Pending = { ...current, review: crypto.randomUUID(), status: "copy" };
  held.set(state, next);
  return stage(next);
}
