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
  const action = request?.action as Record<string, unknown> | undefined;
  const target = { generation: state.generation, runId: "run-billing-1", taskId: "T-141",
    dispatchId: "disp-141", revision: "4", peerRef };
  if (!request || Object.keys(request).length !== 7
    || !Object.entries(target).every(([key, value]) => request[key] === value)
    || !action) throw new Error("Native review required");
  const expiresAtMs = expiry.get(state) ?? Date.now() + 295_000;
  expiry.set(state, expiresAtMs);
  const original = query.has("original") ? { kind: workspace ? "snapshot" : "document", files: workspace ? 3 : 1,
    release: "c".repeat(64) } : undefined;
  const last = query.get("follow") === "last";
  const fixture = query.get("turnFile");
  const prior = fixture === "known";
  const first = { turn: 2, release: "f".repeat(64), bytes: 51 };
  const series = query.has("turnSeries");
  const documents = series && fixture === "many" ? [first, { turn: 4, release: "1".repeat(64), bytes: 207 }] : undefined;
  const earlier = documents ?? (prior ? [first] : []);
  const added = earlier.length ? { turn: documents ? 6 : 3, release: "2".repeat(64), bytes: 51 } : first;
  if (fixture && (!earlier.length || series) && !last && action.review === "b".repeat(64)) {
    const pick = earlier.length ? action.type === "pickFollowingFile" && Object.keys(action).length === 3
      && JSON.stringify(action.known) === JSON.stringify(earlier)
      : action.type === "pickTurnFile" && Object.keys(action).length === 2;
    if (pick) {
      // Keep a native cancellation distinct from the undefined fallback.
      if (fixture === "cancel") return Promise.resolve(null);
      return { ...target, status: "turnFileReady", added, review: action.review,
        expiresAtMs: Math.min(expiresAtMs, Date.now() + 117_000),
        relative: "examples/summary.md", text: "Public example <b>plain text</b>\nSecond line 文字",
        digest: fixture === "mismatch" ? "a".repeat(64) : "1d3645585396e03ea50e94e85bb0691c5b1ba18d4ccdd4b0d1d72bcd533f8c87" };
    }
    if (action.type === "dismissTurnFile" && Object.keys(action).length === 3 && action.release === added.release) {
      return { dismissed: true };
    }
  }
  if (action.type !== "readText" || Object.keys(action).length !== 1) throw new Error("Native review required");
  return { ...target, expiresAtMs, status: "textReady", review: "b".repeat(64),
    ...(query.has("follow") && (original || !workspace) ? { conversation: { turn: last ? 8 : documents ? 5 : prior ? 2 : 1,
      ...(documents ? { documents } : prior ? { added: first } : {}),
      canFollow: !last, ...(original ? { original } : {}) } } : {}),
    messages: ["Offline example <b>plain text</b>", "Two public entries matched."] };
}
