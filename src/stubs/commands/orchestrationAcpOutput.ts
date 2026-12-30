import type { StubState } from "./orchestrationSeed";

// Browser previews have no worker. The report action must never appear to succeed.
const expiry = new WeakMap<StubState, number>();

export function offlineOutputFixture(args: Record<string, unknown>, state: StubState) {
  const query = new URLSearchParams(location.search);
  const mac = query.get("fleetFixture") === "acp-macos";
  if ((!mac && query.get("fleetFixture") !== "acp-text") || query.get("output") !== "1") return undefined;
  const workspace = query.get("workspace") === "1";
  const peerRef = (workspace ? (mac ? "8" : "9") : mac ? "e" : "d").repeat(64);
  const request = args.request as Record<string, unknown> | undefined;
  const action = request?.action as { type?: string } | undefined;
  const target = { generation: state.generation, runId: "run-billing-1", taskId: "T-141",
    dispatchId: "disp-141", revision: "4", peerRef };
  if (!request || Object.keys(request).length !== 7
    || !Object.entries(target).every(([key, value]) => request[key] === value)
    || action?.type !== "readText" || Object.keys(action).length !== 1) throw new Error("Native review required");
  const expiresAtMs = expiry.get(state) ?? Date.now() + 295_000;
  expiry.set(state, expiresAtMs);
  const original = query.has("original") ? { kind: workspace ? "snapshot" : "document", files: workspace ? 3 : 1,
    release: "c".repeat(64) } : undefined;
  const last = query.get("follow") === "last";
  return { ...target, expiresAtMs, status: "textReady", review: "b".repeat(64),
    ...(query.has("follow") && (original || !workspace) ? { conversation: { turn: last ? 8 : 1,
      canFollow: !last, ...(original ? { original } : {}) } } : {}),
    messages: ["Offline example <b>plain text</b>", "Two public entries matched."] };
}
