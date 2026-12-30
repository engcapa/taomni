// Browser renderer sample only. The real receipt comes from the local
// approval, event and audit records after the Worker transaction finishes.
import type { OrchestrationApproval, OrchestrationSubscriptionSnapshot } from "../../lib/orchestration/ipc";

type Outcome = "pending" | "expired" | "inactive" | "withdrawn" | "consumed";
type Example = { state: Outcome; at: number; review?: string };
type Sample = {
  subscriptionId: string;
  approvals: OrchestrationApproval[];
  entries: Map<string, Example>;
};
type Owner = { generation: string };
const sessions = new WeakMap<Owner, Sample>();
const query = () => new URLSearchParams(location.search);

export const exampleSqliteId = (n: number) => "appr-" + String(n).padStart(32, "0");

function prepare(snapshot: OrchestrationSubscriptionSnapshot) {
  const now = Date.now();
  const task = snapshot.tasks.find((t) => t.id === "T-141")!;
  const entries = new Map<string, Example>();
  const approvals = Array.from({ length: 12 }, (_, index): OrchestrationApproval => {
    const table = ["items", "orders", "reports", "profiles"][index] ?? "archived_" + String(index + 1);
    const target = "samples/public.db / " + table;
    const createdAtMs = now - 1000 - index * 500;
    const id = exampleSqliteId(index + 1);
    const status = index < 2 ? "pending" : index === 3 ? "inactive" : index === 4 ? "expired" : "consumed";
    entries.set(id, { state: status, at: createdAtMs + 100 });
    return {
      id, taskId: task.id, runId: task.runId, targetId: target,
      dispatchId: index > 4 ? "disp-old-" + index : task.activeDispatchId!,
      revision: !index ? "1" : status === "expired" ? "3" : "2",
      state: !index ? "open" : status === "expired" ? "expired" : "allowed",
      ownerLabel: "main", ownerRevision: 1, personOnly: true, decision: index ? "allow" : undefined,
      previewHash: (index + 1).toString(16).repeat(64),
      preview: {
        branch: task.branch, target, scope: "sqlite.table.metadata.once", receiptVersion: 1,
        summary: JSON.stringify({ columnCount: 1, columns: [{ name: "id", affinity: "INTEGER", primaryKeyOrder: 1 }] }),
      },
      createdAtMs, expiresAtMs: createdAtMs + 60_000,
    };
  });
  return { subscriptionId: snapshot.subscriptionId, entries, approvals };
}

export function subscribeSqliteReceipts(state: Owner & { approvals: OrchestrationApproval[] }, snapshot: OrchestrationSubscriptionSnapshot) {
  const sample = sessions.get(state) ?? prepare(snapshot);
  sessions.set(state, sample);
  sample.subscriptionId = snapshot.subscriptionId;
  state.approvals = sample.approvals;
  for (const item of state.approvals) {
    if (item.revision === "1" && item.state !== "open") {
      item.revision = "2";
      const entry = sample.entries.get(item.id)!;
      entry.at = Math.min(Date.now(), item.expiresAtMs! - 1);
    }
    delete sample.entries.get(item.id)!.review;
  }
  snapshot.windowLabel = "main";
  snapshot.capabilities = ["sqlite.ownerReceipt"];
  snapshot.approvals = structuredClone(state.approvals);
  const task = snapshot.tasks.find((t) => t.id === "T-141")!;
  task.requestedScope = ["worktree:read", "db.describe_table"];
  task.dispatchState = "active";
  task.slotHeld = true;
}

export function sqliteOwnerFixture(args: Record<string, unknown>, state: Owner) {
  const request = args.request as {
    approvalId: string; revision: string; generation: string; subscriptionId: string;
    sqliteApproval: { type: string; confirmed?: boolean; review?: string };
  };
  const sample = sessions.get(state);
  const item = sample?.approvals.find((row) => row.id === request.approvalId);
  const entry = sample?.entries.get(request.approvalId);
  if (!sample || !item || !entry || item.state === "open" || item.decision === "deny"
    || query().get("fleetFixture") !== "sqlite-receipts" || state.generation !== request.generation
    || sample.subscriptionId !== request.subscriptionId) throw new Error();
  const command = request.sqliteApproval;
  const now = Date.now();
  if (entry.state === "pending" && item.expiresAtMs! <= now) entry.state = "expired";
  const mode = query().get("failure");
  if (command.type === "withdraw") {
    if (request.revision !== "2" || item.revision !== "2" || entry.state !== "pending"
      || !command.confirmed || !entry.review || entry.review !== command.review) throw new Error();
    delete entry.review;
    entry.at = now;
    if (mode === "consumed") {
      entry.state = "consumed";
      throw new Error();
    }
    item.state = "denied";
    item.decision = "withdrawn";
    item.revision = "3";
    entry.state = "withdrawn";
    if (mode === "lost") throw new Error();
  } else if (command.type !== "status") throw new Error();

  if (entry.state === "pending") entry.review = "d".repeat(64);
  return {
    generation: state.generation, subscriptionId: sample.subscriptionId, runId: item.runId, taskId: item.taskId,
    dispatchId: item.dispatchId, approvalId: item.id, revision: item.revision, ownerRevision: item.ownerRevision,
    createdAtMs: item.createdAtMs, expiresAtMs: item.expiresAtMs, previewHash: item.previewHash,
    state: entry.state, recordedAtMs: entry.at, review: entry.state === "pending" ? entry.review : null,
    ...(mode === "extra" ? { unrequested: true } : {}),
  };
}
