import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { invokeOrchestration, resetOrchestrationStub } from "../../stubs/commands/orchestration";
import { dismissCompressed, inspectCompressed } from "./extendedIndex";
import { compareConflicts, dismissConflicts, inspectConflicts, type ConflictReport } from "./retainedConflicts";
import { dismissIndex } from "./retainedIndex";
import { listCheckouts } from "./worktreeRecovery";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const target = { generation: "browser-stub-gen-1", runId: "run-billing-1" };
const subscriptionId = "main-original";
const url = window.location.href;
const query = "/?fleetFixture=archived-run&artifacts=1&cleanup=1&retained=1&retainedTree=1&retainedIndex=1"
  + "&retainedIndexV4=1&retainedConflicts=1";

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
  const view = await inspectConflicts(target, row, subscriptionId);
  if (view.status !== "inspection") throw new Error();
  return { row, view };
}

async function sample() {
  const { view } = await source();
  const report = await compareConflicts(target, view, subscriptionId);
  if (report.status !== "conflictsReport") throw new Error();
  return report;
}

async function refused(report: ConflictReport, patch: object) {
  const { view } = await source();
  invoke.mockResolvedValueOnce({ ...report, inspection: view.review, expiresAtMs: view.expiresAtMs,
    comparedAtMs: Date.now(), subscriptionId, ...patch });
  await expect(compareConflicts(target, view, subscriptionId)).rejects.toThrow();
}

it("requires the original protected, archived identity and explicit multi-stage evidence", async () => {
  const { row, view } = await source();
  const { indexScope } = view;
  const { conflicts } = indexScope;
  expect(view.indexScope.conflicts.groups).toEqual(4);
  for (const patch of [
    { generation: "next" }, { runId: "other" }, { subscriptionId: "next" }, { taskId: "T-141" }, { dispatchId: "d-01" },
    { checkout: "/mnt/other" }, { branch: "master" }, { head: "0".repeat(40) }, { quarantined: false },
    { review: "token" }, { previousAtMs: view.startedAtMs }, { gitStatusChecked: true }, { body: "untrusted" },
    { expiresAtMs: Date.now() - 1 }, { checkpointAtMs: Date.now() }, { indexScope: { ...indexScope, hold: "overlap" } },
    { indexScope: { ...indexScope, recorded: false } }, { indexScope: { ...indexScope, observedAtMs: Date.now() } },
    ...[{ format: 1 }, { format: "4" }, { records: 129 }, { groups: 0 }, { groups: 7 },
      { mode: "rebase" }, { blobs: 0 }, { blobs: 13 }, { identities: ["path"] }].map((extra) =>
      ({ indexScope: { ...indexScope, conflicts: { ...conflicts, ...extra } } })),
  ]) {
    invoke.mockResolvedValueOnce({ ...view, subscriptionId, ...patch });
    await expect(inspectConflicts(target, row, subscriptionId)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...view, subscriptionId });
  await expect(inspectConflicts(target, { ...row, state: "check" }, subscriptionId)).rejects.toThrow();
});

it("never promotes an old reader, modified inspection or different subscription into an owner comparison", async () => {
  const { view, row } = await source();
  await expect(dismissIndex(target, view.review)).rejects.toThrow();
  await expect(dismissCompressed(target, view.review, subscriptionId)).rejects.toThrow();
  await dismissConflicts(target, view.review, subscriptionId);
  await expect(compareConflicts(target, view, subscriptionId)).rejects.toThrow();
  const old = await inspectCompressed(target, row, subscriptionId);
  if (old.status !== "inspection") throw new Error();
  await expect(dismissConflicts(target, old.review, subscriptionId)).rejects.toThrow();
  await dismissCompressed(target, old.review, subscriptionId);
  const first = await source();
  invoke.mockClear();
  await expect(compareConflicts(target, structuredClone(first.view), subscriptionId)).rejects.toThrow();
  await expect(compareConflicts(target, first.view, "other")).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  const next = await source();
  invoke.mockClear();
  next.view.indexScope.conflicts.mode = "merge";
  await expect(compareConflicts(target, next.view, subscriptionId)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
});

it("sends exactly one read decision without a path or object selector and never returns an authorization to keep", async () => {
  const { view } = await source();
  invoke.mockClear();
  const report = await compareConflicts(target, view, subscriptionId);
  expect(report.status).toBe("conflictsReport");
  if (report.status !== "conflictsReport") throw new Error();
  expect(report.entries).toHaveLength(8);
  expect(report.review).toBeNull();
  expect(report.files).toBe(6);
  expect(report.entries[2]).toEqual({
    position: 3, role: "unmerged", base: "indexOnly", ours: "absent", theirs: "indexOnly",
  });
  expect(invoke).toHaveBeenCalledWith("orchestration_artifact_retirement", {
    request: { ...target, command: { type: "cleanup", operation: {
      type: "retainedConflicts", subscriptionId, action: { type: "compare", worktreeId: view.worktreeId,
        review: view.review, confirmed: true },
    } } },
  });
  await expect(compareConflicts(target, view, subscriptionId)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(1);
});

it("rejects foreign scope, stale inspection, authority-bearing and content-bearing responses", async () => {
  const report = await sample();
  for (const patch of [
    { status: "indexV4Report" }, { worktreeId: "wt-d-06" }, { runId: "other" }, { generation: "other" },
    { subscriptionId: "other" }, { inspection: "other" }, { review: report.inspection }, { comparedAtMs: 1 },
    { expiresAtMs: Date.now() }, { checkout: "/private" }, { checkpointAtMs: report.checkpointAtMs + 1 },
    { previousAtMs: Date.now() }, { omittedDirectories: 1 }, { gitStatusChecked: true }, { quarantined: false },
    { files: 5 }, { files: 7 }, { bytes: -1 }, { bytes: 16777217 }, { gitLocked: !report.gitLocked },
    { indexScope: { ...report.indexScope, conflicts: { ...report.indexScope.conflicts, mode: "index" } } },
    { status: "protected", reason: "busy" },
  ]) await refused(report, patch);
});

it("rejects incomplete, reordered, duplicated, unrecognized or physically inconsistent stage rows", async () => {
  const report = await sample();
  const { entries } = report;
  const rest = entries.slice(1);
  for (const change of [
    { position: 2 }, { role: "ordinary" }, { path: "hidden" }, { object: "0".repeat(40) }, { ours: "missing" },
    { theirs: "present" }, { base: "indexOnly" }, { base: "absent", theirs: "absent" },
    { base: "absent", ours: "absent", theirs: "absent" },
  ]) await refused(report, { entries: [{ ...entries[0], ...change }, ...rest] });
  for (const invalid of [
    [], entries.slice(1), [...entries].reverse(), entries.slice(0, -1),
    [entries[0], entries[0], ...rest.slice(1)], [...entries, { position: 9, role: "intent", state: "missing" }],
    entries.map((entry) => entry.position === 6 ? { ...entry, state: "present" } : entry),
    entries.map((entry) => entry.position === 7 ? { ...entry, state: "unchanged" } : entry),
    entries.map((entry) => entry.position === 8 ? { ...entry, state: "indexOnly" } : entry),
  ]) await refused(report, { entries: invalid });
});

it("validates physical record and unique object bounds independently of per-path counts", async () => {
  const report = await sample();
  for (const counts of [{ records: 11 }, { records: 13 }, { groups: 3 }, { blobs: 9 }, { blobs: 1 }, { format: 2 }]) {
    const { view } = await source();
    const indexScope = { ...view.indexScope, conflicts: { ...view.indexScope.conflicts, ...counts } };
    invoke.mockResolvedValueOnce({ ...view, subscriptionId, indexScope });
    const row = { taskId: view.taskId, worktreeId: view.worktreeId, quarantined: true, state: "protected" } as const;
    const forged = await inspectConflicts(target, row, subscriptionId);
    if (forged.status !== "inspection") throw new Error();
    invoke.mockResolvedValueOnce({ ...report, subscriptionId, indexScope, expiresAtMs: forged.expiresAtMs,
      inspection: forged.review, comparedAtMs: Date.now() });
    await expect(compareConflicts(target, forged, subscriptionId)).rejects.toThrow();
  }
});

it.each(["cherryPick", "cherryPickAuto", "revert", "revertAuto"])(
  "does not substitute the target operation, optional tree or stage-only evidence for a %s review", async (mode) => {
    window.history.replaceState({}, "", query + "&replayMarker=" + mode);
    const report = await sample();
    expect(report.indexScope.conflicts.mode).toBe(mode);
    for (const changed of ["index", "autoMerge", "merge", "rebase", "cherryPick", "cherryPickAuto",
      "revert", "revertAuto", null, { mode }]) {
      if (changed === mode) continue;
      await refused(report, { indexScope: {
        ...report.indexScope, conflicts: { ...report.indexScope.conflicts, mode: changed },
      } });
    }
  },
);

it.each(["multiMerge", "multiMergeAuto"])("ties the %s consent to a bounded incoming count and operation", async (mode) => {
  window.history.replaceState({}, "", query + "&replayMarker=" + mode);
  const report = await sample();
  const { indexScope } = report;
  const { conflicts } = indexScope;
  expect(conflicts).toMatchObject({ mode, heads: 3 });
  for (const patch of [
    { mode: "merge" }, { mode: mode === "multiMerge" ? "multiMergeAuto" : "multiMerge" },
    { commits: [] }, { heads: 1 }, { heads: 2 }, { heads: 4 }, { heads: 9 },
    { heads: 3.1 }, { heads: "3" }, { heads: null }, { heads: undefined },
  ]) await refused(report, { indexScope: { ...indexScope, conflicts: { ...conflicts, ...patch } } });
  const { view, row } = await source();
  const { heads: _, ...absent } = conflicts;
  for (const change of [absent, { ...conflicts, heads: 9 }, { ...conflicts, heads: 1 }, { ...conflicts, mode: "index" }]) {
    invoke.mockResolvedValueOnce({ ...view, subscriptionId, indexScope: { ...indexScope, conflicts: change } });
    await expect(inspectConflicts(target, row, subscriptionId)).rejects.toThrow();
  }
});
