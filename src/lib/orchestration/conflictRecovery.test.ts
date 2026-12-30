import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { invokeOrchestration, resetOrchestrationStub } from "../../stubs/commands/orchestration";
import { compareConflicts, inspectConflicts } from "./retainedConflicts";
import {
  conflictSides, dismissStage, inspectStage, isConflictSide, reviewStage, saveStage, type ConflictSide,
} from "./stageRecovery";
import { listCheckouts } from "./worktreeRecovery";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const owner = { generation: "browser-stub-gen-1", runId: "run-billing-1", subscriptionId: "original-main" };
const initial = location.href;
const path = "/?fleetFixture=archived-run&artifacts=1&cleanup=1&retained=1&retainedTree=1&retainedIndex=1"
  + "&stageRecovery=1&retainedConflicts=1&conflictRecovery=1";

beforeEach(() => {
  window.history.replaceState({}, "", path);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => { window.history.replaceState({}, "", initial); });

async function inspect(side: ConflictSide = "ours") {
  const page = await listCheckouts(owner);
  const row = page.items[4];
  const scope = await inspectStage(owner, row, page.archivedAtMs, side);
  if (scope.status !== "scope") throw new Error();
  return { row, scope, page };
}

function alter(change: Record<string, unknown>) {
  invoke.mockImplementationOnce(async (cmd, args) => ({
    ...await invokeOrchestration<Record<string, unknown>>(cmd, args), ...change,
  }));
}

it("binds each original index side to a distinct one-use recovery and preserves the ordinary endpoint", async () => {
  const saved = new Set<string>();
  for (const side of conflictSides) {
    const { scope } = await inspect(side);
    expect(scope.stored).toBeNull();
    expect(Object.isFrozen(scope)).toBe(true);
    const view = await reviewStage(owner, scope, side);
    expect(Object.isFrozen(view)).toBe(true);
    expect(view.status).toBe("preview");
    expect(saved.has(view.operationId)).toBe(false);
    const receipt = await saveStage(owner, scope, view, side);
    expect(receipt.operationId).toBe(view.operationId);
    expect(receipt.sourceChanged).toBe(false);
    expect(receipt.quarantined).toBe(true);
    expect(invoke.mock.calls.at(-1)![1].request.command.operation).toEqual({
      type: "conflictRecovery", subscriptionId: owner.subscriptionId, side, action: {
        type: "save", review: view.review, worktreeId: scope.worktreeId, operationId: view.operationId,
        position: scope.position, confirmed: true, acknowledgePublic: true, acknowledgePrivateCopy: true,
      },
    });
    saved.add(receipt.operationId);
    const count = invoke.mock.calls.length;
    await expect(saveStage(owner, scope, view, side)).rejects.toThrow();
    expect(invoke.mock.calls).toHaveLength(count);
    const reopened = await inspect(side);
    expect(reopened.scope.stored).toBe(view.operationId);
    const back = await reviewStage(owner, reopened.scope, side);
    expect(back.status).toBe("opened");
    expect(back.text).toBe(view.text);
    expect(back.storedAtMs).toBe(receipt.storedAtMs);
    await expect(saveStage(owner, reopened.scope, back, side)).rejects.toThrow();
    expect(JSON.stringify(invoke.mock.calls)).not.toContain(view.text);
  }
  expect(saved.size).toBe(3);
  const page = await listCheckouts(owner);
  const old = await inspectStage(owner, page.items[6], page.archivedAtMs);
  expect(old.status).toBe("scope");
  expect(invoke.mock.calls.at(-1)![1].request.command.operation.type).toBe("stageRecovery");
  expect(JSON.stringify(invoke.mock.calls)).not.toMatch(/report\.public|public\.txt|objectId|repoRoot|destination|\.git/);
});

it("rejects unknown roles, a missing side and personal records without a conflict byte witness", async () => {
  for (const bad of ["", "stage0", "Base", "2", "index", "all", "theirs "]) expect(isConflictSide(bad)).toBe(false);
  const page = await listCheckouts(owner);
  const older = await listCheckouts(owner, page);
  const denied = await Promise.all([
    inspectStage(owner, page.items[8], page.archivedAtMs, "ours"),
    inspectStage(owner, older.items[0], older.archivedAtMs, "base"),
    inspectStage(owner, page.items[5], page.archivedAtMs, "theirs"),
    inspectStage(owner, page.items[4], page.archivedAtMs),
  ]);
  for (const item of denied) {
    expect(item.status).toBe("unavailable");
    expect(item).not.toHaveProperty("review");
  }
  await expect(inspectStage(owner, page.items[0], page.archivedAtMs, "base")).rejects.toThrow();
  await expect(inspectStage(owner, { ...page.items[4], quarantined: false }, page.archivedAtMs, "base")).rejects.toThrow();
});

it("refuses source substitution, old ordinary replies and any side or identity mismatch before disclosure", async () => {
  const { row, scope, page } = await inspect();
  for (const change of [{ side: "base" }, { side: null }, { side: undefined }, { side: "theirs" },
    { runId: "other" }, { worktreeId: "wt-d-03" }, { taskId: "T-141" }, { subscriptionId: "other" },
    { dispatchId: "d-03" }, { generation: "other" }, { position: 0 }, { format: 5 }, { position: 129 },
    { path: "untrusted" }, { text: "unexpected" }, { expiresAtMs: Date.now() - 1000 }, { quarantined: false }]) {
    invoke.mockResolvedValueOnce({ ...scope, side: "ours", ...change });
    await expect(inspectStage(owner, row, page.archivedAtMs, "ours")).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(scope);
  await expect(inspectStage(owner, row, page.archivedAtMs, "ours")).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...scope, side: "ours" });
  await expect(inspectStage(owner, row, page.archivedAtMs)).rejects.toThrow();
});

it("never borrows the original scope, a copied review or a proposal from an unrelated stage", async () => {
  const { scope } = await inspect();
  const count = invoke.mock.calls.length;
  for (const side of ["base", "theirs", undefined] as const) {
    await expect(reviewStage(owner, scope, side)).rejects.toThrow();
  }
  await expect(reviewStage(owner, { ...scope }, "ours")).rejects.toThrow();
  expect(invoke.mock.calls).toHaveLength(count);
  const draft = await reviewStage(owner, scope, "ours");
  await expect(reviewStage(owner, scope, "ours")).rejects.toThrow();
  await expect(saveStage(owner, scope, draft, "base")).rejects.toThrow();
  await expect(saveStage(owner, scope, draft)).rejects.toThrow();
  await expect(saveStage(owner, scope, { ...draft }, "ours")).rejects.toThrow();
  await expect(saveStage(owner, { ...scope }, draft, "ours")).rejects.toThrow();
  await expect(saveStage({ ...owner, subscriptionId: "other" }, scope, draft, "ours")).rejects.toThrow();
  expect(invoke.mock.calls).toHaveLength(count + 1);
  await dismissStage(owner, draft.review!, "ours");
  await expect(saveStage(owner, scope, draft, "ours")).rejects.toThrow();
  await expect(dismissStage(owner, draft.review!, "ours")).rejects.toThrow();
});

it("keeps the read-only conflict comparison and ordinary stage inspection distinct from private creation", async () => {
  const { scope, row, page } = await inspect();
  const inspection = await inspectConflicts(owner, row, owner.subscriptionId);
  if (inspection.status !== "inspection") throw new Error();
  await expect(reviewStage(owner, scope, "ours")).rejects.toThrow();
  const report = await compareConflicts(owner, inspection, owner.subscriptionId);
  expect(report.status).toBe("conflictsReport");
  const pending = await inspect("theirs");
  const ordinary = await inspectStage(owner, page.items[6], page.archivedAtMs);
  if (ordinary.status !== "scope") throw new Error();
  await expect(reviewStage(owner, pending.scope, "theirs")).rejects.toThrow();
  await expect(reviewStage(owner, ordinary, "theirs")).rejects.toThrow();
  const regular = await reviewStage(owner, ordinary);
  expect(regular.text).toContain("Public paragraph in the staged version");
  await expect(saveStage(owner, ordinary, regular, "base")).rejects.toThrow();
});

it("rejects PDF, binary, oversized or hidden text and altered evidence before displaying any body", async () => {
  for (const text of ["%PDF-1.4", "header\n%%EOF", "MZ file", "data:image", "#!shell", "javascript:run",
    "a\u0000b", "\x1b[31m", "a\u202eb", " ", "file.public.txt", ".git", "a/b", "token", "x".repeat(8193), "\udc00"]) {
    const { scope } = await inspect();
    alter({ text, bytes: new TextEncoder().encode(text).length });
    await expect(reviewStage(owner, scope, "ours")).rejects.toThrow();
  }
  for (const change of [{ side: "base" }, { side: undefined }, { checkout: "hidden" }, { object: "id" },
    { inspection: crypto.randomUUID() }, { format: 2 }, { position: 2 }, { bytes: 1 }, { storedAtMs: 10 },
    { reference: "private" }, { quarantined: false }, { expiresAtMs: Date.now() + 150000 }]) {
    const { scope } = await inspect();
    alter(change);
    await expect(reviewStage(owner, scope, "ours")).rejects.toThrow();
  }
});

it("does not present a false success or retry after an uncertain approved write", async () => {
  for (const change of [{ side: "ours" }, { side: undefined }, { runId: "other" }, { operationId: crypto.randomUUID() },
    { review: "unrelated" }, { sourceChanged: true }, { bytes: 1 }, { onlyStaged: true }, { storedAtMs: 1 },
    { path: "untrusted" }, { text: "hidden" }, { position: 2 }, { format: 2 }, { quarantined: false }]) {
    resetOrchestrationStub();
    const { scope } = await inspect("theirs");
    const draft = await reviewStage(owner, scope, "theirs");
    alter(change);
    await expect(saveStage(owner, scope, draft, "theirs")).rejects.toThrow();
    const count = invoke.mock.calls.length;
    await expect(saveStage(owner, scope, draft, "theirs")).rejects.toThrow();
    expect(invoke.mock.calls).toHaveLength(count);
    const fresh = await inspect("theirs");
    expect(fresh.scope.stored).toBe(draft.operationId);
  }
});

it("requires the exact original side on cancellation, unknown reservation and protected responses", async () => {
  const { scope, page, row } = await inspect("base");
  await expect(dismissStage(owner, scope.review, "ours")).rejects.toThrow();
  alter({ side: "theirs" });
  await expect(dismissStage(owner, scope.review, "base")).rejects.toThrow();
  for (const data of [{ status: "unavailable" }, { status: "uncertain", operationId: crypto.randomUUID() }]) {
    invoke.mockResolvedValueOnce({ ...owner, ...data, side: "ours", worktreeId: row.worktreeId });
    await expect(inspectStage(owner, row, page.archivedAtMs, "base")).rejects.toThrow();
  }
});
