import { beforeEach, expect, it, vi } from "vitest";
import type { OrchestrationApproval } from "./ipc";
import { sqliteReceipt, sqliteTickets, type SqliteTicket } from "./sqliteReceipt";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const born = Date.now() - 2000;
const row: OrchestrationApproval = {
  id: "appr-" + "b".repeat(32), taskId: "task", dispatchId: "dispatch", runId: "run",
  personOnly: true, ownerLabel: "main", ownerRevision: 1, createdAtMs: born, expiresAtMs: born + 60000,
  targetId: "example.db / items", state: "allowed", decision: "allow", revision: "2", previewHash: "a".repeat(64),
  preview: {
    receiptVersion: 1, scope: "sqlite.table.metadata.once", target: "example.db / items",
    summary: "private-column-projection", branch: "worktree",
  },
  reason: "private-reason",
};
const tickets = (rows: OrchestrationApproval[]) => sqliteTickets(rows, "gen", "owner", "run", "task");
const [ticket] = tickets([row]);
const proof = "c".repeat(64);
const pending = {
  generation: "gen", subscriptionId: "owner", taskId: "task", dispatchId: "dispatch", runId: "run",
  approvalId: row.id, revision: "2", ownerRevision: 1, previewHash: row.previewHash, state: "pending", review: proof,
  createdAtMs: born, expiresAtMs: row.expiresAtMs, recordedAtMs: born + 100,
};

beforeEach(() => { invoke.mockReset(); });

it("projects an owner status request without the schema, ticket reason or any Worker selector", async () => {
  invoke.mockResolvedValueOnce(pending);
  const result = await sqliteReceipt({ ...ticket, privateText: "do not share" } as SqliteTicket);
  expect(result).toEqual({ state: "pending", review: proof, recordedAtMs: pending.recordedAtMs, revision: "2" });
  const { expected, ...fields } = ticket;
  expect(expected).toBe("allowed");
  expect(invoke).toHaveBeenCalledWith("orchestration_database_session", { request: {
    ...fields, sqliteApproval: { type: "status" },
  } });
  const raw = JSON.stringify(invoke.mock.calls);
  for (const value of ["private-column-projection", "private-reason", "do not share", "command", "sqlQuery", proof]) {
    expect(raw).not.toContain(value);
  }
});

it("requires a unique versioned owner approval and never upgrades a legacy preview or another dispatch", () => {
  const other = { ...row, id: "appr-" + "d".repeat(32), dispatchId: "older", createdAtMs: born - 10, expiresAtMs: born + 250 };
  expect(tickets([other, row]).map((x) => x.dispatchId)).toEqual(["dispatch", "older"]);
  expect(tickets([row, other, { ...row, runId: "another" }]).map((x) => x.dispatchId)).toEqual(["older"]);
  for (const delta of [
    { id: "foreign" }, { taskId: "unknown" }, { runId: "foreign" }, { dispatchId: "" },
    { ownerLabel: "other" }, { personOnly: false }, { previewHash: row.previewHash.toUpperCase() },
    { preview: { ...row.preview, receiptVersion: undefined } }, { preview: { ...row.preview, scope: "document.edit.once" } },
    { preview: { ...row.preview, branch: "a\u202eb" } }, { preview: { ...row.preview, target: "swapped" } },
    { revision: "1" }, { revision: "3" }, { decision: "deny" }, { ownerRevision: 2 },
    { expiresAtMs: born }, { expiresAtMs: born + 60001 }, { createdAtMs: Number.NaN },
  ]) expect(tickets([{ ...row, ...delta }])).toEqual([]);
});

it("rejects every substituted receipt field, stale proof and extra private output", async () => {
  for (const [key, value] of Object.entries(pending)) {
    const invalid = typeof value === "number" ? value + 1 : "substituted";
    invoke.mockResolvedValueOnce({ ...pending, [key]: key === "recordedAtMs" ? born - 1 : invalid });
    await expect(sqliteReceipt(ticket)).rejects.toThrow();
  }
  for (const delta of [
    { columns: [] }, { delivered: true }, { state: "consumed" }, { review: null },
    { recordedAtMs: pending.expiresAtMs }, { review: proof.toUpperCase() }, { state: "withdrawn", review: null },
    { state: "expired", revision: "4", review: null }, { state: "inactive", revision: "3", review: null },
  ]) {
    invoke.mockResolvedValueOnce({ ...pending, ...delta });
    await expect(sqliteReceipt(ticket)).rejects.toThrow();
  }
});

it("validates withdrawal only against a version-three terminal receipt and treats consumption separately", async () => {
  const consumed = { ...pending, state: "consumed", review: null };
  const withdrawn = { ...consumed, state: "withdrawn", revision: "3" };
  for (const bad of [pending, consumed, { ...withdrawn, review: proof }]) {
    invoke.mockResolvedValueOnce(bad);
    await expect(sqliteReceipt(ticket, proof)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(withdrawn);
  await expect(sqliteReceipt(ticket, proof)).resolves.toMatchObject({ state: "withdrawn", review: null });
  expect(invoke.mock.calls[3][1].request.sqliteApproval).toEqual({ type: "withdraw", confirmed: true, review: proof });
  invoke.mockResolvedValueOnce(consumed).mockResolvedValueOnce(withdrawn);
  await expect(sqliteReceipt(ticket)).resolves.toMatchObject({ state: "consumed" });
  await expect(sqliteReceipt(ticket)).resolves.toMatchObject({ state: "withdrawn" });
});

it("never sends an expired, closed or short review and rejects a live claim for an older terminal version", async () => {
  const [final] = tickets([{ ...row, revision: "3", state: "denied", decision: "withdrawn" }]);
  const [expired] = tickets([{ ...row, revision: "3", state: "expired" }]);
  await expect(sqliteReceipt(final, proof)).rejects.toThrow();
  await expect(sqliteReceipt(expired, proof)).rejects.toThrow();
  await expect(sqliteReceipt({ ...ticket, expiresAtMs: born }, proof)).rejects.toThrow();
  await expect(sqliteReceipt(ticket, "bad")).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  invoke.mockResolvedValueOnce(pending).mockResolvedValueOnce({ ...pending, state: "withdrawn", review: null, revision: "3" });
  await expect(sqliteReceipt(final)).rejects.toThrow();
  await expect(sqliteReceipt(expired)).rejects.toThrow();
});
