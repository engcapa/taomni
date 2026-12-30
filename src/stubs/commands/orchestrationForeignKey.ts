// The browser fixture only exercises review and recovery. It cannot
// establish a PostgreSQL session or issue any Worker result.
import type { ForeignKeyTarget } from "../../lib/orchestration/databaseSession";

export const foreignKeyExample: ForeignKeyTarget = {
  id: "shape_palette", targetRef: "8".repeat(64), engine: "postgresql", environment: "test",
  host: "metadata.invalid", port: 5432, serverMajor: 16, database: "geometry", principal: "shape_reader",
  schema: "public", table: "shapes", columns: ["shape_id", "name"],
  foreignKey: {
    name: "shapes_palette_fk", table: "palettes", columns: ["external_id", "label"],
    sourceOid: 21000, targetOid: 21001, constraintOid: 21002,
  },
};

interface State {
  review?: string;
  subscriber?: string;
  expiresAtMs?: number;
  lost?: boolean;
  previous?: { started: number; state: "reading" | "ready" | "expired" | "revoked" | "unconfirmed" };
}

interface Command {
  type: string;
  foreignKeyOwner?: string;
  targetRef?: string;
  review?: string;
  route?: unknown;
  operationId?: string;
  confirmed?: boolean;
  acknowledgeForeignKey?: {
    confirmed?: boolean; bothTables?: boolean; table?: string; schema?: string; columns?: string[];
    foreignKey?: ForeignKeyTarget["foreignKey"]; targetRef?: string; foreignKeyOwner?: string;
  };
}

const operations = new WeakMap<object, State>();
export function foreignKeyFixture(args: Record<string, unknown>, generation: string, lifecycle: object) {
  const request = args.request as { generation: string; taskId: string; dispatchId: string; command: Command };
  const { taskId, dispatchId, command } = request;
  const query = new URLSearchParams(window.location.search);
  const previous = taskId === "T-142" && dispatchId === "disp-142";
  if (generation !== request.generation || (!previous && (taskId !== "T-141" || dispatchId !== "disp-141"))) throw new Error();
  const state: State = operations.get(lifecycle) ?? {};
  operations.set(lifecycle, state);
  const binding = { generation, taskId, dispatchId };
  const now = Date.now();
  if (previous) {
    const operationId = "55ab5179-dc76-4ccb-853d-0234a5a96153";
    const row = state.previous ??= { started: now - 2000, state: query.has("fkReady") ? "ready" : "reading" };
    const expiresAtMs = row.started + 90000;
    if ((row.state === "ready" || row.state === "reading") && now >= expiresAtMs) row.state = "expired";
    if (command.type === "history") {
      return { ...binding, status: "history", items: [{ operationId, dispatchId, state: row.state,
        startedAtMs: row.started, updatedAtMs: now, expiresAtMs }] };
    }
    if (command.type === "cancel" && command.operationId === operationId && (row.state === "ready" || row.state === "reading")) {
      row.state = row.state === "ready" ? "revoked" : "unconfirmed";
      return { ...binding, status: row.state === "revoked" ? "revoked" : "cancelling", operationId };
    }
    throw new Error();
  }
  if (command.type === "history") {
    const items = (state.lost ? ["unconfirmed", "permissions"] : ["permissions"]).map((reason, i) => ({
      dispatchId, state: reason, operationId: reason === "permissions"
        ? "3e881550-4141-4848-a88f-7594045c6c73" : "6563ee69-a61c-4907-8f35-9a227933188e",
      startedAtMs: now - 220000 - 110000 * i, updatedAtMs: now - 210000 - 110000 * i,
      expiresAtMs: now - 130000 - 110000 * i,
    }));
    return { ...binding, status: "history", items };
  }
  const target = structuredClone(foreignKeyExample);
  if (command.type === "list") return { ...binding, status: "catalog", targets: [target], route: { mode: "settings" } };
  if (command.type === "review" && command.targetRef === target.targetRef && command.foreignKeyOwner) {
    state.review = crypto.randomUUID();
    state.subscriber = command.foreignKeyOwner;
    state.expiresAtMs = now + 60000;
    if (query.has("fkChanged")) target.foreignKey.columns.reverse();
    return { ...binding, status: "review", route: command.route, target, foreignKeyOwner: state.subscriber,
      review: state.review, expiresAtMs: state.expiresAtMs };
  }
  if (state.review && state.review === command.review) {
    delete state.review;
    if (command.type === "dismiss") return { ...binding, status: "dismissed", review: command.review };
    const ack = command.acknowledgeForeignKey;
    if (command.type === "start" && command.confirmed && state.expiresAtMs && state.expiresAtMs > now
      && ack?.confirmed && ack.bothTables && ack.foreignKeyOwner === state.subscriber && ack.targetRef === target.targetRef
      && ack.schema === target.schema && ack.table === target.table
      && JSON.stringify(ack.columns) === JSON.stringify(target.columns)
      && JSON.stringify(ack.foreignKey) === JSON.stringify(target.foreignKey)) state.lost = true;
  }
  throw new Error("PostgreSQL TLS requires an isolated hosted fixture");
}
