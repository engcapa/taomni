import { checkoutFixture } from "./orchestrationCheckouts";
// Archive display only. A browser fixture has no Git authority.
const recentArchive = Date.now() - 86_400_000;

export function artifactFixture(args: Record<string, unknown>, generation: string) {
  const request = args.request as { generation: string; runId: string;
    command: { type: string; worktreeId?: string; after?: string; review?: string } };
  const { command, runId } = request;
  const query = new URLSearchParams(window.location.search);
  if (query.get("fleetFixture") !== "archived-run" || query.get("artifacts") !== "1"
    || generation !== request.generation || runId !== "run-billing-1") throw new Error();
  if (command.type === "cleanup") return checkoutFixture(args.request as Parameters<typeof checkoutFixture>[0], generation);
  const target = { runId, generation };
  const item = (n: number) => ({
    worktreeId: "wt-d-" + String(n).padStart(2, "0"), taskId: "T-" + (140 + n),
    dirty: n === 1, pending: n === 2, preservedAtMs: 1700000000000 + n,
  });
  if (command.type === "list" && (!command.after || command.after === item(10).worktreeId)) return {
    ...target, status: "list", archivedAtMs: query.get("artifactEarly") === "1" ? recentArchive : 1700000005000,
    contentDays: 30, backupsChanged: false,
    items: command.after ? [item(11)] : Array.from({ length: 10 }, (_, i) => item(i + 1)), more: !command.after,
  };
  if (command.type === "dismiss") return { ...target, status: "dismissed", review: command.review };
  if (command.type !== "inspect") throw new Error();
  const index = Number(command.worktreeId?.slice(-2));
  const row = item(index);
  if (row.worktreeId !== command.worktreeId || !(index >= 1 && index <= 11)) throw new Error();
  if (index > 3) return { ...target, worktreeId: row.worktreeId, status: index === 11 ? "unverified" : "protected" };
  return {
    ...target, ...row, status: "review", decision: ["", "remove", "recordAbsence", "register"][index],
    review: crypto.randomUUID(), expiresAtMs: Date.now() + 60000, backupsChanged: false,
    repoRoot: "/disposable/sample", reference: "refs/taomni/artifacts/" + row.taskId + "/" + row.worktreeId.slice(3),
    treeOid: "a".repeat(40),
  };
}
