import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { invokeOrchestration, resetOrchestrationStub } from "../../stubs/commands/orchestration";
import {
  compareConflicts, comparePackedConflicts, compareOfsConflicts, compareRefConflicts,
  dismissConflicts, dismissPackedConflicts, dismissOfsConflicts, dismissRefConflicts,
  inspectConflicts, inspectPackedConflicts, inspectOfsConflicts, inspectRefConflicts,
  type ConflictInspection, type OfsConflictInspection, type RefConflictInspection, type RefConflictReport,
} from "./retainedConflicts";
import { listCheckouts } from "./worktreeRecovery";
import { inspectRetained } from "./retainedCheckout";
import { inspectIndex } from "./retainedIndex";
import { inspectCompressed } from "./extendedIndex";
import { inspectStage } from "./stageRecovery";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const target = { generation: "browser-stub-gen-1", runId: "run-billing-1" };
const owner = "main-original";
const url = location.href;
const query = "/?fleetFixture=archived-run&artifacts=1&cleanup=1&retained=1&retainedTree=1&retainedIndex=1";
const old = "&retainedConflicts=1&retainedPackedConflicts=1&retainedPackedOfsConflicts=1";
const flags = old + "&retainedPackedRefConflicts=1";
const removed = ["checkout", "repoRoot", "branch", "head"];

beforeEach(() => {
  history.replaceState({}, "", query + flags);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => history.replaceState({}, "", url));

async function source() {
  const row = (await listCheckouts(target)).items[5];
  const view = await inspectRefConflicts(target, row, owner);
  if (view.status !== "inspection") throw new Error();
  return { row, view };
}

const operation = (action: object, extra = {}) => ({
  request: { ...target, command: { type: "cleanup", operation: {
    type: "retainedPackedRefConflicts", subscriptionId: owner, action, ...extra,
  } } },
});

it("uses only the independently approved REF route and its exact redacted original and numbered receipt", async () => {
  const { view } = await source();
  expect(view.indexScope.conflicts.storage).toBe("packedRef");
  expect(Object.keys(view)).toHaveLength(17);
  for (const key of removed) expect(view).not.toHaveProperty(key);
  expect(invoke).toHaveBeenLastCalledWith("orchestration_artifact_retirement", operation({ type: "inspect", worktreeId: view.worktreeId }));
  invoke.mockClear();
  const report = await compareRefConflicts(target, view, owner);
  if (report.status !== "conflictsReport") throw new Error();
  expect(Object.keys(report)).toHaveLength(18);
  expect(report.indexScope).toEqual(view.indexScope);
  expect(report.entries).toHaveLength(8);
  expect(report.review).toBeNull();
  for (const key of removed) expect(report).not.toHaveProperty(key);
  expect(invoke).toHaveBeenCalledExactlyOnceWith("orchestration_artifact_retirement", operation({
    type: "compare", worktreeId: view.worktreeId, review: view.review, confirmed: true,
  }));
  await expect(compareRefConflicts(target, view, owner)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(1);
  const next = await source();
  await dismissRefConflicts(target, next.view.review, owner);
  expect(invoke).toHaveBeenLastCalledWith("orchestration_artifact_retirement", operation({ type: "dismiss", review: next.view.review }));
  await expect(compareRefConflicts(target, next.view, owner)).rejects.toThrow();
});

it("does not consume the true REF approval through another mode, foreign owner or nonpositive/extra-field raw action", async () => {
  const { view } = await source();
  for (const dismiss of [dismissConflicts, dismissPackedConflicts, dismissOfsConflicts]) {
    await expect(dismiss(target, view.review, owner)).rejects.toThrow();
  }
  await expect(dismissRefConflicts(target, view.review, "other")).rejects.toThrow();
  invoke.mockClear();
  await expect(compareConflicts(target, view as unknown as ConflictInspection, owner)).rejects.toThrow();
  await expect(comparePackedConflicts(target, view as unknown as ConflictInspection, owner)).rejects.toThrow();
  await expect(compareOfsConflicts(target, view as unknown as OfsConflictInspection, owner)).rejects.toThrow();
  await expect(compareRefConflicts(target, view, "other")).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  const decision = { type: "compare", worktreeId: view.worktreeId, review: view.review, confirmed: true };
  for (const raw of [
    operation({ ...decision, confirmed: false }),
    operation({ ...decision, object: "not-an-authority" }),
    operation({ ...decision, type: "keep" }),
    operation(decision, { object: "wrong" }),
  ]) await expect(invokeOrchestration("orchestration_artifact_retirement", raw)).rejects.toThrow();
  await expect(compareRefConflicts(target, view, owner)).resolves.toMatchObject({ status: "conflictsReport" });
});

it("cannot borrow a legitimate loose, direct-packed or OFS review, even with all four flags", async () => {
  const page = await listCheckouts(target);
  const last = await listCheckouts(target, page);
  for (const [row, inspect, compare] of [
    [page.items[4], inspectPackedConflicts, comparePackedConflicts],
    [page.items[8], inspectOfsConflicts, compareOfsConflicts],
    [last.items[0], inspectConflicts, compareConflicts],
  ] as const) {
    const view = await inspect(target, row, owner);
    if (view.status !== "inspection") throw new Error();
    await expect(dismissRefConflicts(target, view.review, owner)).rejects.toThrow();
    invoke.mockClear();
    await expect(compareRefConflicts(target, view as unknown as RefConflictInspection, owner)).rejects.toThrow();
    expect(invoke).not.toHaveBeenCalled();
    // Correct original mode remains healthy and single-use.
    await expect(compare(target, view as OfsConflictInspection, owner)).resolves.toMatchObject({ status: "conflictsReport" });
  }
});

it("strictly rejects missing or swapped REF storage and all eliminated identity fields, without filling them", async () => {
  const { row, view } = await source();
  const { storage: _, ...without } = view.indexScope.conflicts;
  const raw = { ...view, subscriptionId: owner };
  for (const conflicts of [without, { ...without, storage: "packed" }, { ...without, storage: "packedOfs" },
    { ...view.indexScope.conflicts, pack: "private.pack" }, { ...view.indexScope.conflicts, baseOid: "0".repeat(40) }]) {
    invoke.mockResolvedValueOnce({ ...raw, indexScope: { ...view.indexScope, conflicts } });
    await expect(inspectRefConflicts(target, row, owner)).rejects.toThrow();
  }
  for (const patch of [
    { checkout: "/disposable/trees/unauthorized" }, { repoRoot: "/disposable/source" },
    { branch: "taomni/attempt/unknown" }, { head: "b".repeat(40) },
    { taskId: "foreign-task" }, { dispatchId: "foreign-dispatch" }, { subscriptionId: "foreign" },
    { checkpointAtMs: view.startedAtMs + 1 }, { gitStatusChecked: true }, { expiresAtMs: Date.now() - 1 },
  ]) {
    invoke.mockResolvedValueOnce({ ...raw, ...patch });
    await expect(inspectRefConflicts(target, row, owner)).rejects.toThrow();
  }
  const { gitLocked: _lock, ...missing } = raw;
  invoke.mockResolvedValueOnce({ ...missing, checkout: "/disposable/withheld" });
  await expect(inspectRefConflicts(target, row, owner)).rejects.toThrow();
  invoke.mockResolvedValueOnce(raw);
  await expect(inspectPackedConflicts(target, row, owner)).rejects.toThrow();
  invoke.mockResolvedValueOnce(raw);
  await expect(inspectOfsConflicts(target, row, owner)).rejects.toThrow();
  invoke.mockResolvedValueOnce(raw);
  await expect(inspectConflicts(target, row, owner)).rejects.toThrow();
});

it("rejects altered scope/order/owner, extra raw data and new authority in a numbered REF response", async () => {
  const { view } = await source();
  const sample = await compareRefConflicts(target, view, owner);
  if (sample.status !== "conflictsReport") throw new Error();
  const { storage: _, ...without } = sample.indexScope.conflicts;
  const patches: object[] = [
    { indexScope: { ...sample.indexScope, conflicts: without } },
    { indexScope: { ...sample.indexScope, conflicts: { ...without, storage: "packedOfs" } } },
    { indexScope: { ...sample.indexScope, conflicts: { ...sample.indexScope.conflicts, baseOid: "private-id" } } },
    { indexScope: { ...sample.indexScope, conflicts: { ...sample.indexScope.conflicts, mode: "merge" } } },
    { review: view.review }, { subscriptionId: "other" }, { worktreeId: "wt-d-05" }, { body: "private" },
    { entries: [{ ...sample.entries[0], path: "private/path" }, ...sample.entries.slice(1)] },
    { entries: [{ ...sample.entries[0], position: 2 }, ...sample.entries.slice(1)] },
  ];
  for (const patch of patches) {
    const next = await source();
    const reply: RefConflictReport = { ...sample, inspection: next.view.review, expiresAtMs: next.view.expiresAtMs, comparedAtMs: Date.now() };
    invoke.mockResolvedValueOnce({ ...reply, subscriptionId: owner, ...patch });
    await expect(compareRefConflicts(target, next.view, owner)).rejects.toThrow();
  }
});

it("keeps original REF protected in every older mode and does not expose ordinary save or side copy", async () => {
  history.replaceState({}, "", query + old);
  const row = (await listCheckouts(target)).items[5];
  await expect(inspectRefConflicts(target, row, owner)).rejects.toThrow();
  history.replaceState({}, "", query + flags + "&retainedIndexV4=1&stageRecovery=1&conflictRecovery=1");
  const page = await listCheckouts(target);
  const ref = page.items[5];
  await expect(inspectRefConflicts(target, page.items[4], owner)).resolves.toMatchObject({ status: "protected", reason: "unverified" });
  await expect(inspectRefConflicts(target, page.items[8], owner)).resolves.toMatchObject({ status: "protected", reason: "unverified" });
  const last = await listCheckouts(target, page);
  await expect(inspectRefConflicts(target, last.items[0], owner)).resolves.toMatchObject({ status: "protected", reason: "unverified" });
  await expect(inspectConflicts(target, ref, owner)).resolves.toMatchObject({ status: "protected", reason: "unverified" });
  await expect(inspectPackedConflicts(target, ref, owner)).resolves.toMatchObject({ status: "protected", reason: "unverified" });
  await expect(inspectOfsConflicts(target, ref, owner)).resolves.toMatchObject({ status: "protected", reason: "unverified" });
  await expect(inspectRetained(target, ref)).resolves.toMatchObject({ status: "protected", reason: "conflict" });
  await expect(inspectIndex(target, ref)).resolves.toMatchObject({ status: "protected", reason: "conflict" });
  await expect(inspectCompressed(target, ref, owner)).resolves.toMatchObject({ status: "protected", reason: "conflict" });
  await expect(inspectStage({ ...target, subscriptionId: owner }, ref, page.archivedAtMs, "ours")).resolves.toMatchObject({ status: "unavailable" });
});
it("keeps the exact REF fixture approval after rejecting another valid worktree with its review", async () => {
  const { view } = await source();
  expect(view.worktreeId).toBe("wt-d-06");
  // Native RefReview::consume checks the exact requested worktree before
  // taking the healthy slot. The explicit synthetic route must agree.
  await expect(invokeOrchestration("orchestration_artifact_retirement", operation({
    type: "compare", worktreeId: "wt-d-05", review: view.review, confirmed: true,
  }))).rejects.toThrow();
  await expect(compareRefConflicts(target, view, owner))
    .resolves.toMatchObject({ status: "conflictsReport", worktreeId: view.worktreeId });
});
