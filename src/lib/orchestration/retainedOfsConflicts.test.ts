import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { invokeOrchestration, resetOrchestrationStub } from "../../stubs/commands/orchestration";
import {
  compareConflicts, comparePackedConflicts, compareOfsConflicts,
  dismissConflicts, dismissPackedConflicts, dismissOfsConflicts,
  inspectConflicts, inspectPackedConflicts, inspectOfsConflicts,
  type OfsConflictInspection, type OfsConflictReport,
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
const flags = "&retainedConflicts=1&retainedPackedConflicts=1&retainedPackedOfsConflicts=1";

beforeEach(() => {
  history.replaceState({}, "", query + flags);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => history.replaceState({}, "", url));

async function source() {
  const row = (await listCheckouts(target)).items[8];
  const view = await inspectOfsConflicts(target, row, owner);
  if (view.status !== "inspection") throw new Error();
  return { row, view };
}

it("requires the exact OFS route, reads only the separately approved numbered result and retires the original ticket", async () => {
  const { view } = await source();
  expect(view.indexScope.conflicts.storage).toBe("packedOfs");
  expect(invoke).toHaveBeenLastCalledWith("orchestration_artifact_retirement", { request: { ...target,
    command: { type: "cleanup", operation: { type: "retainedPackedOfsConflicts", subscriptionId: owner,
      action: { type: "inspect", worktreeId: view.worktreeId } } },
  } });
  invoke.mockClear();
  const report = await compareOfsConflicts(target, view, owner);
  if (report.status !== "conflictsReport") throw new Error();
  expect(report.indexScope).toEqual(view.indexScope);
  expect(report.entries).toHaveLength(8);
  expect(report.review).toBeNull();
  expect(invoke).toHaveBeenCalledExactlyOnceWith("orchestration_artifact_retirement", { request: { ...target,
    command: { type: "cleanup", operation: { type: "retainedPackedOfsConflicts", subscriptionId: owner,
      action: { type: "compare", worktreeId: view.worktreeId, review: view.review, confirmed: true } } },
  } });
  await expect(compareOfsConflicts(target, view, owner)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(1);
  const next = await source();
  await dismissOfsConflicts(target, next.view.review, owner);
  expect(invoke).toHaveBeenLastCalledWith("orchestration_artifact_retirement", { request: { ...target,
    command: { type: "cleanup", operation: { type: "retainedPackedOfsConflicts", subscriptionId: owner,
      action: { type: "dismiss", review: next.view.review } } },
  } });
  await expect(compareOfsConflicts(target, next.view, owner)).rejects.toThrow();
});

it("does not borrow or retire a loose, direct-packed or foreign owner ticket", async () => {
  const { view } = await source();
  await expect(dismissConflicts(target, view.review, owner)).rejects.toThrow();
  await expect(dismissPackedConflicts(target, view.review, owner)).rejects.toThrow();
  await expect(dismissOfsConflicts(target, view.review, "other")).rejects.toThrow();
  invoke.mockClear();
  await expect(compareConflicts(target, view, owner)).rejects.toThrow();
  await expect(comparePackedConflicts(target, view, owner)).rejects.toThrow();
  await expect(compareOfsConflicts(target, view, "other")).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  await expect(compareOfsConflicts(target, view, owner)).resolves.toMatchObject({ status: "conflictsReport" });
  const page = await listCheckouts(target);
  const direct = await inspectPackedConflicts(target, page.items[4], owner);
  if (direct.status !== "inspection") throw new Error();
  await expect(dismissOfsConflicts(target, direct.review, owner)).rejects.toThrow();
  invoke.mockClear();
  await expect(compareOfsConflicts(target, direct as OfsConflictInspection, owner)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  await expect(comparePackedConflicts(target, direct, owner)).resolves.toMatchObject({ status: "conflictsReport" });
  const last = await listCheckouts(target, page);
  const loose = await inspectConflicts(target, last.items[0], owner);
  if (loose.status !== "inspection") throw new Error();
  await expect(dismissOfsConflicts(target, loose.review, owner)).rejects.toThrow();
  invoke.mockClear();
  await expect(compareOfsConflicts(target, loose as OfsConflictInspection, owner)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  await expect(compareConflicts(target, loose, owner)).resolves.toMatchObject({ status: "conflictsReport" });
});

it("strictly verifies original OFS storage and refuses an extra pack path, object identity or missing scope", async () => {
  const { row, view } = await source();
  const { storage: _, ...without } = view.indexScope.conflicts;
  for (const conflicts of [without, { ...without, storage: "packed" }, { ...without, storage: "loose" },
    { ...view.indexScope.conflicts, pack: "private.pack" }, { ...view.indexScope.conflicts, oid: "0".repeat(40) }]) {
    invoke.mockResolvedValueOnce({ ...view, indexScope: { ...view.indexScope, conflicts }, subscriptionId: owner });
    await expect(inspectOfsConflicts(target, row, owner)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...view, subscriptionId: owner });
  await expect(inspectPackedConflicts(target, row, owner)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...view, subscriptionId: owner });
  await expect(inspectConflicts(target, row, owner)).rejects.toThrow();
  const direct = (await listCheckouts(target)).items[4];
  await expect(inspectOfsConflicts(target, direct, owner)).resolves.toMatchObject({ status: "protected", reason: "unverified" });
  await expect(inspectConflicts(target, row, owner)).resolves.toMatchObject({ status: "protected", reason: "unverified" });
  await expect(inspectPackedConflicts(target, row, owner)).resolves.toMatchObject({ status: "protected", reason: "unverified" });
});

it("refuses changed scope, foreign owner, extra private data or a new approval on a redacted report", async () => {
  const { view } = await source();
  const sample = await compareOfsConflicts(target, view, owner);
  if (sample.status !== "conflictsReport") throw new Error();
  const { storage: _, ...without } = sample.indexScope.conflicts;
  const patches: object[] = [
    { indexScope: { ...sample.indexScope, conflicts: without } },
    { indexScope: { ...sample.indexScope, conflicts: { ...without, storage: "packed" } } },
    { indexScope: { ...sample.indexScope, conflicts: { ...sample.indexScope.conflicts, pack: "private.pack" } } },
    { indexScope: { ...sample.indexScope, conflicts: { ...sample.indexScope.conflicts, mode: "mergeAuto" } } },
    { review: view.review }, { subscriptionId: "other" }, { worktreeId: "wt-d-05" }, { body: "private" },
    { entries: [{ ...sample.entries[0], text: "private" }, ...sample.entries.slice(1)] },
  ];
  for (const patch of patches) {
    const next = await source();
    const reply: OfsConflictReport = { ...sample, inspection: next.view.review, expiresAtMs: next.view.expiresAtMs, comparedAtMs: Date.now() };
    invoke.mockResolvedValueOnce({ ...reply, subscriptionId: owner, ...patch });
    await expect(compareOfsConflicts(target, next.view, owner)).rejects.toThrow();
  }
});

it("does not infer the OFS fixture from other capabilities or allow Keep, ordinary evidence or conflict copy", async () => {
  history.replaceState({}, "", query + "&retainedConflicts=1&retainedPackedConflicts=1");
  const row = (await listCheckouts(target)).items[8];
  await expect(inspectOfsConflicts(target, row, owner)).rejects.toThrow();
  history.replaceState({}, "", query + flags + "&retainedIndexV4=1&stageRecovery=1&conflictRecovery=1");
  const { view } = await source();
  await expect(invokeOrchestration("orchestration_artifact_retirement", { request: { ...target,
    command: { type: "cleanup", operation: { type: "retainedPackedOfsConflicts", subscriptionId: owner,
      action: { type: "keep", worktreeId: view.worktreeId, review: view.review, confirmed: true } } },
  } })).rejects.toThrow();
  const page = await listCheckouts(target);
  const ofs = page.items[8];
  await expect(inspectRetained(target, ofs)).resolves.toMatchObject({ status: "protected", reason: "conflict" });
  await expect(inspectIndex(target, ofs)).resolves.toMatchObject({ status: "protected", reason: "conflict" });
  await expect(inspectCompressed(target, ofs, owner)).resolves.toMatchObject({ status: "protected", reason: "conflict" });
  await expect(inspectStage({ ...target, subscriptionId: owner }, ofs, page.archivedAtMs, "theirs")).resolves.toMatchObject({ status: "unavailable" });
});
