import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { invokeOrchestration, resetOrchestrationStub } from "../../stubs/commands/orchestration";
import {
  compareConflicts, comparePackedConflicts, dismissConflicts, dismissPackedConflicts,
  inspectConflicts, inspectPackedConflicts, type ConflictReport,
} from "./retainedConflicts";
import { listCheckouts } from "./worktreeRecovery";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const target = { generation: "browser-stub-gen-1", runId: "run-billing-1" };
const owner = "main-original";
const url = location.href;
const query = "/?fleetFixture=archived-run&artifacts=1&cleanup=1&retained=1&retainedTree=1&retainedIndex=1";

beforeEach(() => {
  history.replaceState({}, "", query + "&retainedConflicts=1&retainedPackedConflicts=1");
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => history.replaceState({}, "", url));

async function source(packed = true) {
  const row = (await listCheckouts(target)).items[packed ? 4 : 8];
  const view = await (packed ? inspectPackedConflicts : inspectConflicts)(target, row, owner);
  if (view.status !== "inspection") throw new Error();
  return { row, view };
}

it("sends only exact independently confirmed inspect, compare and dismiss decisions on the packed route", async () => {
  const { view } = await source();
  expect(view.indexScope.conflicts.storage).toBe("packed");
  expect(invoke).toHaveBeenLastCalledWith("orchestration_artifact_retirement", { request: { ...target,
    command: { type: "cleanup", operation: { type: "retainedPackedConflicts", subscriptionId: owner,
      action: { type: "inspect", worktreeId: view.worktreeId } } },
  } });
  invoke.mockClear();
  const report = await comparePackedConflicts(target, view, owner);
  expect(report.status).toBe("conflictsReport");
  if (report.status !== "conflictsReport") throw new Error();
  expect(report.indexScope).toEqual(view.indexScope);
  expect(report.entries).toHaveLength(8);
  expect(report.review).toBeNull();
  expect(invoke).toHaveBeenCalledExactlyOnceWith("orchestration_artifact_retirement", { request: { ...target,
    command: { type: "cleanup", operation: { type: "retainedPackedConflicts", subscriptionId: owner,
      action: { type: "compare", worktreeId: view.worktreeId, review: view.review, confirmed: true } } },
  } });
  await expect(comparePackedConflicts(target, view, owner)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(1);
  const next = await source();
  await dismissPackedConflicts(target, next.view.review, owner);
  expect(invoke).toHaveBeenLastCalledWith("orchestration_artifact_retirement", { request: { ...target,
    command: { type: "cleanup", operation: { type: "retainedPackedConflicts", subscriptionId: owner,
      action: { type: "dismiss", review: next.view.review } } },
  } });
  await expect(comparePackedConflicts(target, next.view, owner)).rejects.toThrow();
});

it("does not use a different mode's ticket or owner, even when both capabilities exist", async () => {
  const { view } = await source();
  await expect(dismissConflicts(target, view.review, owner)).rejects.toThrow();
  await expect(dismissPackedConflicts(target, view.review, "other")).rejects.toThrow();
  invoke.mockClear();
  await expect(compareConflicts(target, view, owner)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  await dismissPackedConflicts(target, view.review, owner);
  const loose = await source(false);
  expect(loose.view.indexScope.conflicts).not.toHaveProperty("storage");
  await expect(dismissPackedConflicts(target, loose.view.review, owner)).rejects.toThrow();
  invoke.mockClear();
  await expect(comparePackedConflicts(target, loose.view, owner)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  await dismissConflicts(target, loose.view.review, owner);
  const packed = await source();
  invoke.mockClear();
  await expect(comparePackedConflicts(target, packed.view, "other")).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
});

it("requires original explicit packed storage; old loose observations and extra pack identity fields never authorize inspection", async () => {
  const { row, view } = await source();
  const { storage: _, ...loose } = view.indexScope.conflicts;
  for (const conflicts of [loose, { ...loose, storage: "loose" }, { ...loose, storage: null },
    { ...view.indexScope.conflicts, pack: "pack-hidden.pack" }, { ...view.indexScope.conflicts, oid: "0".repeat(40) }]) {
    invoke.mockResolvedValueOnce({ ...view, indexScope: { ...view.indexScope, conflicts }, subscriptionId: owner });
    await expect(inspectPackedConflicts(target, row, owner)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...view, subscriptionId: owner });
  await expect(inspectConflicts(target, row, owner)).rejects.toThrow();
  const looseRow = (await listCheckouts(target)).items[8];
  await expect(inspectPackedConflicts(target, looseRow, owner)).resolves.toMatchObject({ status: "protected", reason: "unverified" });
  await expect(inspectConflicts(target, row, owner)).resolves.toMatchObject({ status: "protected", reason: "unverified" });
});

it("rejects changed storage, foreign identity, extra raw data and new authority in a comparison result", async () => {
  const { view } = await source();
  const sample = await comparePackedConflicts(target, view, owner);
  if (sample.status !== "conflictsReport") throw new Error();
  const { storage: _, ...loose } = sample.indexScope.conflicts;
  const patches: object[] = [
    { indexScope: { ...sample.indexScope, conflicts: loose } },
    { indexScope: { ...sample.indexScope, conflicts: { ...loose, storage: "loose" } } },
    { indexScope: { ...sample.indexScope, conflicts: { ...sample.indexScope.conflicts, pack: "pack-hidden.pack" } } },
    { indexScope: { ...sample.indexScope, conflicts: { ...sample.indexScope.conflicts, mode: "merge" } } },
    { review: view.review }, { subscriptionId: "other" }, { worktreeId: "wt-d-09" }, { body: "private" },
    { entries: [{ ...sample.entries[0], text: "private" }, ...sample.entries.slice(1)] },
  ];
  for (const patch of patches) {
    const next = await source();
    const reply: ConflictReport = { ...sample, inspection: next.view.review, expiresAtMs: next.view.expiresAtMs, comparedAtMs: Date.now() };
    invoke.mockResolvedValueOnce({ ...reply, subscriptionId: owner, ...patch });
    await expect(comparePackedConflicts(target, next.view, owner)).rejects.toThrow();
  }
});

it("does not derive the new fixture route from a legacy capability or permit another operation", async () => {
  history.replaceState({}, "", query + "&retainedConflicts=1");
  const row = (await listCheckouts(target)).items[4];
  await expect(inspectPackedConflicts(target, row, owner)).rejects.toThrow();
  history.replaceState({}, "", query + "&retainedPackedConflicts=1");
  const { view } = await source();
  await expect(invokeOrchestration("orchestration_artifact_retirement", { request: { ...target,
    command: { type: "cleanup", operation: { type: "retainedPackedConflicts", subscriptionId: owner,
      action: { type: "keep", worktreeId: view.worktreeId, review: view.review, confirmed: true } } },
  } })).rejects.toThrow();
});

it("keeps a synthetic packed original unavailable to ordinary observation-save and side-copy routes", async () => {
  history.replaceState({}, "", query + "&retainedPackedConflicts=1&retainedConflicts=1&retainedIndexV4=1&stageRecovery=1&conflictRecovery=1");
  const page = await listCheckouts(target);
  const row = page.items[4];
  const { inspectRetained } = await import("./retainedCheckout");
  const { inspectIndex } = await import("./retainedIndex");
  const { inspectCompressed } = await import("./extendedIndex");
  const { inspectStage } = await import("./stageRecovery");
  await expect(inspectRetained(target, row)).resolves.toMatchObject({ status: "protected", reason: "conflict" });
  await expect(inspectIndex(target, row)).resolves.toMatchObject({ status: "protected", reason: "conflict" });
  await expect(inspectCompressed(target, row, owner)).resolves.toMatchObject({ status: "protected", reason: "conflict" });
  await expect(inspectStage({ ...target, subscriptionId: owner }, row, page.archivedAtMs, "ours")).resolves.toMatchObject({ status: "unavailable" });
});
