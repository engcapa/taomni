// Renderer-only example. Never open a socket or return a successful read.
export const databaseFixtureTarget = {
  id: "geometry", targetRef: "d".repeat(64), engine: "postgresql", environment: "test",
  host: "metadata.invalid", port: 5432, serverMajor: 16, database: "geometry", principal: "shape_reader",
  schema: "public", table: "shapes", columns: ["shape_id", "name"],
} as const;

export function databaseFixture(args: Record<string, unknown>, generation: string,
  lifecycle: { dbCancelRequested?: boolean } = {}) {
  const request = args.request as { taskId: string; dispatchId: string; generation: string;
    command: { type: string; operationId?: string; review?: string; route?: unknown; targetRef?: string } };
  const { taskId, dispatchId, command } = request;
  if (new URLSearchParams(window.location.search).get("fleetFixture") !== "postgres-session"
    || generation !== request.generation) throw new Error();
  const binding = { generation, taskId, dispatchId };
  if (taskId === "T-142" && dispatchId === "disp-142") {
    const operationId = "56c313b9-99ba-4266-80ad-421c341c8cee";
    if (command.type === "history") {
      const now = Date.now();
      return { ...binding, status: "history", items: [{ operationId, dispatchId,
        state: lifecycle.dbCancelRequested ? "unconfirmed" : "reading",
        startedAtMs: now - 2000, updatedAtMs: now, expiresAtMs: now + 70000 }] };
    }
    if (command.type === "cancel" && operationId === command.operationId && !lifecycle.dbCancelRequested) {
      lifecycle.dbCancelRequested = true;
      return { ...binding, status: "cancelling", operationId };
    }
  }
  if (taskId !== "T-141" || dispatchId !== "disp-141") throw new Error();
  const review = "430bd130-fa2f-4561-8e1f-a4bdc35f1252";
  if (command.type === "history") return { ...binding, status: "history", items: [] };
  if (command.type === "list") {
    return { ...binding, status: "catalog", targets: [structuredClone(databaseFixtureTarget)], route: { mode: "settings" } };
  }
  if (command.type === "review" && command.targetRef === databaseFixtureTarget.targetRef) {
    return { ...binding, status: "review", review, target: structuredClone(databaseFixtureTarget),
      expiresAtMs: Date.now() + 60000, route: command.route };
  }
  if (command.type === "dismiss" && command.review === review) return { ...binding, status: "dismissed", review };
  throw new Error("orch.error.sessionReadUnavailable");
}
