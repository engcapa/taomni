import { bookmarkFixture } from "./orchestrationLibraryCopy";
import { validDevLabel, validDevPort, type DevEntry, type ProfileInfo } from "../../lib/orchestration/developmentProfiles";

// Render an isolated example. A browser cannot certify that a new session
// reached the desktop database or launch a development service.
type State = { generation: string };
const pending = new WeakMap<State, { subscription: string; review: string }>();
const first = "10000000-0000-4000-8000-000000000001";

function example(label: string, port: number): DevEntry {
  return { name: "Dev · " + label, protocol: "Browser", address: `http://127.0.0.1:${port}/`,
    port, developmentOnly: true, hasCredentials: false };
}

export function devProfileFixture(args: Record<string, unknown>, state: State) {
  if ((args.request as Record<string, unknown> | undefined)?.publicCopy) return bookmarkFixture(args, state);
  if (new URLSearchParams(location.search).get("fleetFixture") !== "dev-profiles") return undefined;
  const fail = (): never => { throw new Error("Desktop library required"); };
  const request = args.request as Record<string, unknown> | undefined;
  const choice = request?.profile as Record<string, unknown> | undefined;
  if (!request || request.generation !== state.generation || typeof request.subscriptionId !== "string"
    || !request.subscriptionId || !choice) return fail();
  const target = { generation: state.generation, subscriptionId: request.subscriptionId };
  const original: ProfileInfo = { operationId: first, action: "session.create", authorizedAtMs: 1700000000000,
    originalOperationId: null, entry: example("Local demo", 5173), source: "d".repeat(64) };
  const summary = (index: number) => ({
    operationId: index ? first.slice(0, -3) + String(index + 1).padStart(3, "0") : first,
    authorizedAtMs: original.authorizedAtMs - index * 1000, action: original.action,
    ...(index ? { status: "unavailable" } : { status: "matches", name: original.entry.name }),
  });
  const active = pending.get(state);
  pending.delete(state);
  if (choice.type === "session.list") {
    if (choice.after === null) return { ...target, status: "profiles", items: Array.from({ length: 10 }, (_, i) => summary(i)),
      more: true, after: null };
    if (choice.after === summary(9).operationId) return { ...target, status: "profiles", items: [summary(10)],
      more: false, after: choice.after };
    return fail();
  }
  if (choice.type === "session.get" && choice.operationId === first) {
    return { ...target, status: "profile", profile: original };
  }
  if (choice.type === "dismiss" && active?.subscription === target.subscriptionId && active.review === choice.review) {
    return { ...target, status: "dismissed", review: active.review };
  }
  const copy = choice.type === "session.duplicate";
  if ((!copy && choice.type !== "session.create") || !validDevLabel(choice.label)
    || choice.label.toLowerCase() === "local demo") return fail();
  if (copy && (choice.source !== original.source || choice.operationId !== first || "port" in choice)) return fail();
  const port = copy ? original.entry.port : choice.port;
  if (typeof port !== "number" || !validDevPort(String(port))) return fail();
  const review = crypto.randomUUID();
  pending.set(state, { review, subscription: target.subscriptionId });
  return { ...target, status: "review", review, action: choice.type, operationId: crypto.randomUUID(),
    entry: example(choice.label, port), original: copy ? original : null, expiresAtMs: Date.now() + 85_000 };
}
