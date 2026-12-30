import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { invokeOrchestration, resetOrchestrationStub } from "../../stubs/commands/orchestration";
import { compareExtended, dismissExtended, inspectExtended, keepExtended } from "./extendedIndex";
import { dismissIndex, inspectIndex } from "./retainedIndex";
import { listCheckouts } from "./worktreeRecovery";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const target = { generation: "browser-stub-gen-1", runId: "run-billing-1" };
const owner = "original-main";
const url = window.location.href;
const query = "/?fleetFixture=archived-run&artifacts=1&cleanup=1&retained=1&retainedTree=1&retainedIndex=1&retainedIndexV3=1";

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
  const view = await inspectExtended(target, row, owner);
  if (view.status !== "inspection") throw new Error();
  return { view, row };
}

async function sample() {
  const { view } = await source();
  const data = await compareExtended(target, view, owner);
  if (data.status !== "indexV3Report" || !data.review) throw new Error();
  return { view, data };
}

it("binds inspection to the current subscription, index version and exact archived location", async () => {
  const { view, row } = await source();
  for (const patch of [
    { subscriptionId: "other" }, { runId: "foreign" }, { generation: "new" }, { previousAtMs: 1 }, { gitStatusChecked: true },
    { taskId: "other" }, { worktreeId: "wt-d-06" }, { checkout: "/wrong/trees/other/d-05" }, { bytes: 1 },
    { indexScope: { ...view.indexScope, format: 2 } }, { indexScope: { ...view.indexScope, limitBytes: 131073 } },
    { indexScope: { ...view.indexScope, observedAtMs: 1 } }, { indexScope: { ...view.indexScope, hold: "another" } },
    { indexScope: { ...view.indexScope, observedAtMs: Date.now(), recorded: false } },
  ]) {
    invoke.mockResolvedValueOnce({ ...view, subscriptionId: owner, ...patch });
    await expect(inspectExtended(target, row, owner)).rejects.toThrow();
  }
  await expect(dismissExtended(target, view.review, "replacement")).rejects.toThrow();
  await expect(dismissIndex(target, view.review)).rejects.toThrow();
  await dismissExtended(target, view.review, owner);
  await expect(compareExtended(target, view, owner)).rejects.toThrow();
  const legacy = await inspectIndex(target, row);
  if (legacy.status !== "inspection") throw new Error();
  await expect(dismissExtended(target, legacy.review, owner)).rejects.toThrow();
  await dismissIndex(target, legacy.review);
});

it("rejects unknown counts, ambiguous intent placeholders, inconsistent stages and forged matches", async () => {
  const { view, data } = await sample();
  const { staging } = data;
  const { coverage } = staging;
  const bad = async (patch: unknown) => {
    invoke.mockResolvedValueOnce(patch);
    await expect(compareExtended(target, view, owner)).rejects.toThrow();
  };
  const original = { ...data, subscriptionId: owner };
  for (const patch of [
    { inspection: data.review }, { review: view.review }, { review: null }, { subscriptionId: "other" }, { files: 5 },
    { omittedDirectories: 1 }, { bytes: 16777217 }, { observation: "same" }, { status: "indexReport" }, { gitLocked: false },
    { expiresAtMs: data.expiresAtMs + 1 }, { comparedAtMs: 1 }, { generation: "other" }, { paths: ["redacted"] },
    { indexScope: { ...view.indexScope, recorded: false } }, { indexScope: { ...view.indexScope, observedAtMs: Date.now() } },
  ]) await bad({ ...original, ...patch });
  for (const patch of [
    { original: "changed" }, { original: "unavailable" }, { staged: 4 }, { staged: 6 }, { staged: 129 },
    { knownEntriesMatchPublished: true }, { diskMatchesPublished: false }, { oid: "private" },
  ]) await bad({ ...original, staging: { ...staging, ...patch } });
  for (const patch of [
    { intentPresent: 0 }, { intentMissing: 128 }, { intentMissing: -1 }, { diskOnly: 0 }, { diskOnly: 1.5 }, { path: "secret" },
    { skipped: { ...coverage.skipped, contentOnly: 0 } }, { skipped: { ...coverage.skipped, bytes: 1 } },
    { ordinary: { ...coverage.ordinary, unchanged: -1 } }, { ordinary: { ...coverage.ordinary, indexOnly: 5 } },
  ]) await bad({ ...original, staging: { ...staging, coverage: { ...coverage, ...patch } } });
});

it("never offers a record for unverified input, an expired report or a previous observation", async () => {
  const { view, data } = await sample();
  invoke.mockClear();
  for (const patch of [
    { review: null }, { review: data.inspection }, { expiresAtMs: 1 }, { worktreeId: "wt-other" }, { gitLocked: false },
    { previousAtMs: 1 }, { observedAtMs: Date.now() }, { bytes: -1 }, { indexScope: { ...view.indexScope, recorded: false } },
    { staging: { ...data.staging, diskMatchesPublished: false } },
  ]) {
    await expect(keepExtended(target, view, { ...data, ...patch }, owner)).rejects.toThrow();
  }
  expect(invoke).not.toHaveBeenCalled();
  await expect(keepExtended(target, view, data, "other")).rejects.toThrow();
  const saved = await keepExtended(target, view, data, owner);
  expect(saved.status).toBe("indexV3Observed");
  await expect(keepExtended(target, view, data, owner)).rejects.toThrow();
  const next = await source();
  const checked = await compareExtended(target, next.view, owner);
  if (checked.status !== "indexV3Report") throw new Error();
  expect(checked.review).toBeNull();
  await expect(keepExtended(target, next.view, checked, owner)).rejects.toThrow();
});

it("accepts only a matching observation receipt with unchanged pending cleanup and continued quarantine", async () => {
  const { view, data } = await sample();
  const saved = await keepExtended(target, view, data, owner);
  if (saved.status !== "indexV3Observed") throw new Error();
  for (const patch of [
    { taskId: "other" }, { subscriptionId: "new" }, { dispatchId: "d-06" }, { review: data.inspection },
    { recordedAtMs: data.expiresAtMs }, { files: data.files + 1 }, { bytes: data.bytes - 1 }, { format: 2 },
    { status: "kept" }, { quarantined: false }, { cleanupPending: false }, { gitLocked: false }, { file: "guide" },
  ]) {
    invoke.mockResolvedValueOnce({ ...saved, subscriptionId: owner, ...patch });
    await expect(keepExtended(target, view, data, owner)).rejects.toThrow();
  }
});
