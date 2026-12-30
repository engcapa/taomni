// Browser-only review and receipt examples. No credentials, connection,
// successful read, worker result or delivery acknowledgement are simulated.
export const hashFixture = {
  id: "checkout_flags", targetRef: "4".repeat(64), engine: "redis", environment: "test",
  host: "flags.invalid", port: 6379, serverMajor: 7, principal: "hash_reader", classification: "public",
  redis: { projection: "hashFlags", databaseIndex: 0, runId: "b".repeat(40), serverVersion: "7.0.15",
    rootSha256: "c".repeat(64), keys: ["public_flags:checkout"],
    publicHash: { allFieldsPublic: true, fields: ["preview", "new_cart"] } },
};

interface State {
  review?: string;
  owner?: string;
  lost?: boolean;
  pending?: { started: number; state: "reading" | "ready" | "revoked" | "unconfirmed" | "expired" };
}
const examples = new WeakMap<object, State>();

export function redisHashFixture(args: Record<string, unknown>, generation: string, lifecycle: object) {
  const query = new URLSearchParams(window.location.search);
  const request = args.request as { taskId: string; dispatchId: string; generation: string;
    command: { type: string; operationId?: string; review?: string; route?: unknown; targetRef?: string;
      confirmed?: boolean; hashOwner?: string; acknowledgePublicHash?: {
        targetRef?: string; hashOwner?: string; confirmed?: boolean; key?: string; fields?: string[];
      } } };
  const { taskId, dispatchId, command } = request;
  const second = taskId === "T-142" && dispatchId === "disp-142";
  if (generation !== request.generation || (!second && (taskId !== "T-141" || dispatchId !== "disp-141"))) throw new Error();
  const binding = { generation, taskId, dispatchId };
  const state: State = examples.get(lifecycle) ?? {};
  examples.set(lifecycle, state);
  const now = Date.now();
  if (second) {
    const operationId = "56c313b9-99ba-4266-80ad-421c341c8cee";
    const row = state.pending ??= { started: now - 2000, state: query.get("hashState") === "ready" ? "ready" : "reading" };
    const expiresAtMs = row.started + 90000;
    if ((row.state === "reading" || row.state === "ready") && now >= expiresAtMs) row.state = "expired";
    if (command.type === "history") return { ...binding, status: "history", items: [{ operationId, dispatchId,
      state: row.state, startedAtMs: row.started, updatedAtMs: now, expiresAtMs }] };
    if (command.type === "cancel" && command.operationId === operationId && (row.state === "ready" || row.state === "reading")) {
      row.state = row.state === "ready" ? "revoked" : "unconfirmed";
      return { ...binding, status: row.state === "revoked" ? "revoked" : "cancelling", operationId };
    }
    throw new Error();
  }
  if (command.type === "history") {
    const states = state.lost ? ["unconfirmed", "failed", "permissions"] : ["failed", "permissions"];
    const items = states.map((status, index) => ({
      state: status, dispatchId, operationId: status === "unconfirmed" ? "430bd130-fa2f-4561-8e1f-a4bdc35f1252"
        : status === "failed" ? "c8bfb4fd-daac-4857-977d-0ebc77db7491" : "b2c277ba-76f2-4d51-ae62-af6649794ab7",
      startedAtMs: now - 205000 - index * 120000, updatedAtMs: now - 200000 - index * 120000,
      expiresAtMs: now - 115000 - index * 120000,
    }));
    return { ...binding, status: "history", items };
  }
  const target = structuredClone(hashFixture);
  if (command.type === "list") return { ...binding, status: "catalog", targets: [target], route: { mode: "settings" } };
  if (command.type === "review" && command.hashOwner && command.targetRef === target.targetRef) {
    state.review = crypto.randomUUID();
    state.owner = command.hashOwner;
    if (query.has("hashStale")) target.redis.publicHash.fields.reverse();
    return { ...binding, status: "review", review: state.review, expiresAtMs: now + 60000,
      target, route: command.route, hashOwner: command.hashOwner };
  }
  if (state.review && command.review === state.review) {
    const review = state.review;
    delete state.review;
    if (command.type === "dismiss") return { ...binding, status: "dismissed", review };
    const ack = command.acknowledgePublicHash;
    if (command.type === "start" && command.confirmed && ack?.confirmed && ack.hashOwner === state.owner
      && ack.targetRef === target.targetRef && ack.key === target.redis.keys[0]
      && JSON.stringify(ack.fields) === JSON.stringify(target.redis.publicHash.fields)) {
      state.lost = true;
    }
  }
  throw new Error("A real Redis TLS session is required");
}
