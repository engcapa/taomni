import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { invokeOrchestration, resetOrchestrationStub } from "../../stubs/commands/orchestration";
import { compareCompressed, dismissCompressed, inspectCompressed, keepCompressed, dismissExtended, inspectExtended } from "./extendedIndex";
import { dismissIndex, inspectIndex } from "./retainedIndex";
import { listCheckouts } from "./worktreeRecovery";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const target = { generation: "browser-stub-gen-1", runId: "run-billing-1" };
const owner = "original-main";
const url = window.location.href;
const query = "/?fleetFixture=archived-run&artifacts=1&cleanup=1&retained=1&retainedTree=1&retainedIndex=1&retainedIndexV3=1&retainedIndexV4=1";

beforeEach(() => {
  window.history.replaceState({}, "", query);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  window.history.replaceState({}, "", url);
});

async function source() {
  const row = (await listCheckouts(target)).items[4];
  const view = await inspectCompressed(target, row, owner);
  if (view.status !== "inspection") throw new Error();
  return { view, row };
}

async function sample() {
  const { view } = await source();
  const data = await compareCompressed(target, view, owner);
  if (data.status !== "indexV4Report" || !data.review) throw new Error();
  return { view, data };
}

it("binds v4 to its authenticated subscriber and never accepts a v2 or v3 source or decision", async () => {
  const { row, view } = await source();
  expect(view.indexScope.format).toBe(4);
  await expect(dismissIndex(target, view.review)).rejects.toThrow();
  await expect(dismissExtended(target, view.review, owner)).rejects.toThrow();
  await expect(dismissCompressed(target, view.review, "other")).rejects.toThrow();
  await dismissCompressed(target, view.review, owner);
  await expect(compareCompressed(target, view, owner)).rejects.toThrow();
  const older = await inspectExtended(target, row, owner);
  if (older.status !== "inspection") throw new Error();
  await expect(dismissCompressed(target, older.review, owner)).rejects.toThrow();
  await dismissExtended(target, older.review, owner);
  const legacy = await inspectIndex(target, row);
  if (legacy.status !== "inspection") throw new Error();
  await expect(dismissCompressed(target, legacy.review, owner)).rejects.toThrow();
  await dismissIndex(target, legacy.review);
  for (const patch of [
    { generation: "other" }, { subscriptionId: "other" }, { runId: "new" }, { worktreeId: "wt-d-04" },
    { indexScope: { ...view.indexScope, format: 3 } }, { indexScope: { ...view.indexScope, hold: "uncertain" } },
    { indexScope: { ...view.indexScope, limitBytes: 131073 } }, { archivedAtMs: 1 }, { gitStatusChecked: true },
  ]) {
    invoke.mockResolvedValueOnce({ ...view, subscriptionId: owner, ...patch });
    await expect(inspectCompressed(target, row, owner)).rejects.toThrow();
  }
});

it("validates anonymous positions against all counts and rejects unsupported states, names and entry collisions", async () => {
  const { view, data } = await sample();
  const list = data.staging.details;
  expect(list).toHaveLength(8);
  const wrong = async (details: unknown) => {
    invoke.mockResolvedValueOnce({ ...data, subscriptionId: owner, staging: { ...data.staging, details } });
    await expect(compareCompressed(target, view, owner)).rejects.toThrow();
  };
  for (const invalid of [undefined, null, "file", {}, [], [...list, list[0]], list.slice(1),
    list.map((row) => ({ ...row, position: 1 })), Array.from({ length: 257 }, () => list[0])]) {
    await wrong(invalid);
  }
  for (const invalid of [
    { name: "private" }, { oid: "0".repeat(40) }, { position: 1.5 }, { position: "1" },
    { state: "present" }, { state: "indexOnly" }, { role: "intent" }, { role: "skipped" },
    { state: "missing", role: "intent" }, { role: "disk", state: "diskOnly" },
    { state: "constructor" }, { role: "__proto__" }, { role: "upload" },
  ]) await wrong([{ ...list[0], ...invalid }, ...list.slice(1)]);
  const misplaced = [list[7], ...list.slice(0, 7)].map((row, i) => ({ ...row, position: i + 1 }));
  await wrong(misplaced);
  for (const change of [
    { status: "indexV3Report" }, { status: "indexReport" }, { files: 5 }, { expiresAtMs: 1 },
    { comparison: data.review }, { review: view.review }, { gitLocked: false }, { subscriptionId: "other" },
    { indexScope: { ...data.indexScope, format: 3 } }, { observation: "same" }, { bytes: 16777217 },
  ]) {
    invoke.mockResolvedValueOnce({ ...data, subscriptionId: owner, ...change });
    await expect(compareCompressed(target, view, owner)).rejects.toThrow();
  }
});

it("reconciles the upper bound of 128 staged and 128 disjoint disk files without accepting a 257th item", async () => {
  const { view, data } = await sample();
  const details = Array.from({ length: 256 }, (_, i) => ({
    position: i + 1, role: i < 128 ? "ordinary" : "disk", state: i < 128 ? "indexOnly" : "diskOnly",
  }));
  const counts = { unchanged: 0, contentOnly: 0, modeOnly: 0, contentAndMode: 0, indexOnly: 0 };
  const receipt = {
    ...data, files: 128, subscriptionId: owner,
    staging: { ...data.staging, staged: 128, details, coverage: {
      ordinary: { ...counts, indexOnly: 128 }, skipped: counts, intentPresent: 0, intentMissing: 0, diskOnly: 128,
    } },
  };
  invoke.mockResolvedValueOnce(receipt);
  expect((await compareCompressed(target, view, owner)).status).toBe("indexV4Report");
  details.push({ position: 257, role: "disk", state: "diskOnly" });
  invoke.mockResolvedValueOnce(receipt);
  await expect(compareCompressed(target, view, owner)).rejects.toThrow();
});

it("returns the exact full ordered projection for a single decision even when summary counts stay the same", async () => {
  const { view, data } = await sample();
  const details = data.staging.details;
  const rearranged = details.map((row, i) => {
    if (i === 0) return { ...details[3], position: 1 };
    if (i === 3) return { ...details[0], position: 4 };
    return row;
  });
  await expect(keepCompressed(target, view, { ...data, staging: { ...data.staging, details: rearranged } }, owner)).rejects.toThrow();
  const fresh = await sample();
  const saved = await keepCompressed(target, fresh.view, fresh.data, owner);
  const op = invoke.mock.calls.at(-1)?.[1].request.command.operation;
  expect(op).toEqual({ type: "retainedIndexV4", subscriptionId: owner, action: {
    type: "keep", worktreeId: fresh.view.worktreeId, confirmed: true, review: fresh.data.review,
  }, reviewedEntries: fresh.data.staging.details });
  expect(saved.status).toBe("indexV4Observed");
  await expect(keepCompressed(target, fresh.view, fresh.data, owner)).rejects.toThrow();
  const next = await source();
  const prior = await compareCompressed(target, next.view, owner);
  if (prior.status !== "indexV4Report") throw new Error();
  expect(prior.observation).toBe("same");
  expect(prior.review).toBeNull();
  await expect(keepCompressed(target, next.view, prior, owner)).rejects.toThrow();
});

it("does not release an observation after a substituted receipt, cross-owner result or expired snapshot", async () => {
  const { view, data } = await sample();
  invoke.mockClear();
  for (const patch of [
    { review: null }, { expiresAtMs: 1 }, { staging: { ...data.staging, details: [] } },
    { staged: 1 }, { quarantined: false as const }, { files: 1 }, { previousAtMs: 1 },
  ]) {
    await expect(keepCompressed(target, view, { ...data, ...patch } as typeof data, owner)).rejects.toThrow();
  }
  expect(invoke).not.toHaveBeenCalled();
  const saved = await keepCompressed(target, view, data, owner);
  for (const patch of [
    { taskId: "other" }, { subscriptionId: "new" }, { dispatchId: "d-06" }, { review: view.review },
    { recordedAtMs: data.expiresAtMs }, { files: data.files + 1 }, { bytes: data.bytes - 1 }, { format: 3 },
    { status: "indexV3Observed" }, { quarantined: false }, { cleanupPending: false }, { checkout: "hidden" },
  ]) {
    invoke.mockResolvedValueOnce({ ...saved, subscriptionId: owner, ...patch });
    await expect(keepCompressed(target, view, data, owner)).rejects.toThrow();
  }
});
