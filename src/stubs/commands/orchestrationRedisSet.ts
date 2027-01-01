// Disposable browser-only example. Never connects to a server, issues a
// worker lease or returns actual results to either caller.
export const setFixture = {
  id: "shipping_methods", targetRef: "5".repeat(64), engine: "redis", environment: "test",
  host: "methods.invalid", port: 6379, serverMajor: 7, principal: "set_reader", classification: "public",
  redis: { projection: "setMembers", databaseIndex: 0, runId: "a".repeat(40), serverVersion: "7.0.15",
    rootSha256: "b".repeat(64), keys: ["public_set:shipping"],
    publicSet: { allMembersPublic: true, members: ["standard", "express", "pickup"] } },
};

interface State {
  ticket?: { review: string; owner: string; expiresAtMs: number };
  previous?: number;
  uncertain?: number;
  conflicting?: boolean;
  pending?: { started: number; updated: number; state: "ready" | "reading" | "unconfirmed" | "revoked" | "expired" };
}

interface Command {
  type: string;
  setOwner?: string;
  targetRef?: string;
  route?: unknown;
  operationId?: string;
  review?: string;
  confirmed?: boolean;
  acknowledgePublicSet?: {
    setOwner?: string; key?: string; members?: string[];
    allMembersPublic?: boolean; confirmed?: boolean; targetRef?: string;
  };
}

const fixtures = new WeakMap<object, State>();

export function redisSetFixture(args: Record<string, unknown>, generation: string, lifecycle: object) {
  const query = new URLSearchParams(window.location.search);
  const request = args.request as { generation: string; taskId: string; dispatchId: string; command: Command };
  const { taskId, dispatchId, command } = request;
  const active = taskId === "T-142" && dispatchId === "disp-142";
  if (generation !== request.generation || (!active && (taskId !== "T-141" || dispatchId !== "disp-141"))) throw new Error();
  const binding = { generation, taskId, dispatchId };
  const state: State = fixtures.get(lifecycle) ?? {};
  fixtures.set(lifecycle, state);
  const now = Date.now();
  if (active) {
    const operationId = "4e35223e-9792-404f-b1a7-d53798d8261f";
    const row = state.pending ??= { started: now - 2000, updated: now, state: query.get("setState") === "ready" ? "ready" : "reading" };
    const expiresAtMs = row.started + 90000;
    if ((row.state === "ready" || row.state === "reading") && now >= expiresAtMs) {
      row.state = "expired";
      row.updated = now;
    }
    if (command.type === "history") {
      const status = state.conflicting ? "consumed" : row.state;
      state.conflicting = false;
      const items = [{ operationId, dispatchId, state: status, startedAtMs: row.started, updatedAtMs: row.updated, expiresAtMs }];
      if (query.get("setReceipt") === "other") items.push({
        operationId: "8aec21a5-8727-4373-b57b-8cfc71fca43f", dispatchId: "previous", state: "ready",
        startedAtMs: row.started - 500, updatedAtMs: row.started, expiresAtMs: expiresAtMs - 500,
      });
      return { ...binding, status: "history", items };
    }
    if (command.type === "cancel" && command.operationId === operationId && (row.state === "reading" || row.state === "ready")) {
      row.state = row.state === "ready" ? "revoked" : "unconfirmed";
      row.updated = now;
      state.conflicting = row.state === "revoked" && query.get("setReceipt") === "cancelConflict";
      return { ...binding, status: row.state === "revoked" ? "revoked" : "cancelling", operationId };
    }
    throw new Error();
  }
  if (command.type === "history") {
    const previous = state.previous ??= now - 205000;
    const items = ["failed", "permissions"].map((reason, index) => ({
      state: reason, dispatchId,
      operationId: reason === "failed" ? "f986a041-dfd1-477f-940a-d98bdcab574d" : "32743112-9e4a-4d83-8fba-c88a9f08cb06",
      startedAtMs: previous - index * 120000, updatedAtMs: previous + 5000 - index * 120000,
      expiresAtMs: previous + 90000 - index * 120000,
    }));
    if (state.uncertain) items.unshift({
      state: "unconfirmed", dispatchId, operationId: "32f6b95c-729e-400a-82d2-ec2a3eb9ff5a",
      startedAtMs: state.uncertain, updatedAtMs: state.uncertain, expiresAtMs: state.uncertain + 90000,
    });
    return { ...binding, status: "history", items };
  }
  const target = structuredClone(setFixture);
  if (command.type === "list") return { ...binding, status: "catalog", targets: [target], route: { mode: "settings" } };
  if (command.type === "review" && command.setOwner && command.targetRef === target.targetRef) {
    const review = crypto.randomUUID();
    const expiresAtMs = now + 60000;
    state.ticket = { review, owner: command.setOwner, expiresAtMs };
    if (query.has("setStale")) target.redis.publicSet.members.reverse();
    return { ...binding, status: "review", review, expiresAtMs, target, route: command.route, setOwner: command.setOwner };
  }
  const ticket = state.ticket;
  if (ticket && command.review === ticket.review) {
    delete state.ticket;
    if (command.type === "dismiss") return { ...binding, status: "dismissed", review: ticket.review };
    const ack = command.acknowledgePublicSet;
    if (command.type === "start" && command.confirmed && ticket.expiresAtMs > now && ack?.confirmed && ack.allMembersPublic
      && ack.setOwner === ticket.owner && ack.targetRef === target.targetRef && ack.key === target.redis.keys[0]
      && JSON.stringify(ack.members) === JSON.stringify(target.redis.publicSet.members)) state.uncertain = now;
  }
  throw new Error("Redis TLS evidence requires an isolated hosted session");
}
