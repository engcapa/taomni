import { beforeEach, expect, it, vi } from "vitest";
import {
  applyDirectory, completeDirectory, directoryStatus, dismissDirectory, reviewDirectory,
  type DirectoryBinding, type DirectoryChoice, type DirectoryStatus,
} from "./directoryLimit";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const binding: DirectoryBinding = {
  runId: "run", taskId: "task", dispatchId: "dispatch", generation: "g", subscriptionId: "owner", revision: "2",
};
const prior: DirectoryStatus = {
  mode: "plan", receipt: "a".repeat(64), recordedAtMs: Date.now() - 2000, canRestrict: true, entries: null,
};
const current = { ...binding, ...prior, phase: "status" };
const sample = {
  action: "fs.list", runId: binding.runId, taskId: binding.taskId, dispatchId: binding.dispatchId,
  offset: 0, nextOffset: null, review: "f".repeat(64), path: "examples",
  entries: [{ name: "readme", kind: "regular-file" as const }],
};
const choice = completeDirectory(binding, sample)!;
const reviewed = {
  ...binding, phase: "review", action: "restrict", previous: prior.receipt, entries: 1,
  review: "d".repeat(64), expiresAtMs: Date.now() + 59000,
};
const committed = {
  ...binding, phase: "committed", action: reviewed.action, previous: reviewed.previous, entries: 1,
  review: reviewed.review, recordedAtMs: Date.now() - 100, receipt: "b".repeat(64),
};
const final = {
  ...current, mode: "restricted", canRestrict: false, entries: 1,
  recordedAtMs: committed.recordedAtMs, receipt: committed.receipt,
};
beforeEach(() => { invoke.mockReset(); });

it("accepts only one complete directory listing for the exact source including zero and 32 entries", () => {
  expect(completeDirectory(binding, { ...sample, entries: [] })?.entries).toEqual([]);
  const entries = Array.from({ length: 32 }, (_, i) => ({ kind: "directory" as const, name: String(10 + i) }));
  expect(completeDirectory(binding, { ...sample, entries })?.entries).toEqual(entries);
  expect(completeDirectory(binding, { ...sample, entries, nextOffset: 32 })).toBeNull();
  expect(completeDirectory(binding, { ...sample, entries: [...entries, { name: "42", kind: "directory" }] })).toBeNull();
  expect(completeDirectory(binding, { ...sample, offset: 32 })).toBeNull();
  expect(completeDirectory({ ...binding, dispatchId: "new" }, sample)).toBeNull();
  for (const name of ["credentials.json", "folder/item", ".private", "note\u202efile"]) {
    expect(completeDirectory(binding, { ...sample, entries: [{ name, kind: "regular-file" }] })).toBeNull();
  }
});

it("rejects a stale owner, unknown fields, false permission state or invalid restriction count", async () => {
  invoke.mockResolvedValueOnce(current);
  await expect(directoryStatus(binding)).resolves.toEqual(prior);
  for (const delta of [
    { generation: "bad" }, { subscriptionId: "bad" }, { taskId: "bad" }, { runId: "bad" },
    { revision: "1" }, { dispatchId: "bad" }, { receipt: "bad" }, { recordedAtMs: Number.NaN },
    { entries: 0 }, { phase: "review" }, { mode: "unsupported" }, { path: "omitted" }, { canRestrict: 1 },
    { mode: "restricted", entries: 1 }, { mode: "restricted", canRestrict: false, entries: 33 },
    { mode: "withdrawn", canRestrict: true },
  ]) {
    invoke.mockResolvedValueOnce({ ...current, ...delta });
    await expect(directoryStatus(binding)).rejects.toThrow();
  }
});

it("never sends extra selectors or hidden rows for an unauthorized or malformed review", async () => {
  await expect(reviewDirectory(binding, { ...prior, canRestrict: false }, choice)).rejects.toThrow();
  await expect(reviewDirectory(binding, { ...prior, mode: "withdrawn" }, { type: "withdraw" })).rejects.toThrow();
  for (const bad of [
    { ...choice, cursor: "missing" }, { ...choice, entries: choice.entries.concat(choice.entries) },
    { ...choice, path: "../top" }, { ...choice, names: ["extra"] }, { type: "withdraw", command: {} },
  ]) await expect(reviewDirectory(binding, prior, bad as DirectoryChoice)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
});

it("uses a one-time exact review and verifies the committed scope with a second status read", async () => {
  invoke.mockResolvedValueOnce(reviewed).mockResolvedValueOnce(committed).mockResolvedValueOnce(final);
  const source = structuredClone(choice);
  const hold = await reviewDirectory(binding, prior, source);
  source.path = "changed";
  await expect(applyDirectory(hold)).resolves.toMatchObject({
    mode: "restricted", entries: 1, receipt: final.receipt, canRestrict: false,
  });
  await expect(applyDirectory(hold)).rejects.toThrow();
  expect(invoke.mock.calls.map(([cmd, args]) => [cmd, args.request.directoryScope])).toEqual([
    ["orchestration_workspace_job", { type: "review", receipt: prior.receipt, choice }],
    ["orchestration_workspace_job", { type: "apply", receipt: prior.receipt, choice, confirmed: true, review: reviewed.review }],
    ["orchestration_workspace_job", { type: "status" }],
  ]);
});

it("prevents reuse of dismissed, copied or locally altered approval tickets", async () => {
  invoke.mockResolvedValueOnce(reviewed).mockResolvedValueOnce({ ...binding, phase: "dismissed", review: reviewed.review });
  const first = await reviewDirectory(binding, prior, choice);
  await expect(applyDirectory({ ...first })).rejects.toThrow();
  await dismissDirectory(first);
  await dismissDirectory(first);
  await expect(applyDirectory(first)).rejects.toThrow();
  invoke.mockResolvedValueOnce(reviewed);
  const next = await reviewDirectory(binding, prior, choice);
  next.choice = { type: "withdraw" };
  await expect(applyDirectory(next)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(3);
});

it("never equates an inconsistent commitment, action, expiry or readback with success", async () => {
  for (const change of [
    { previous: "unused" }, { revision: "3" }, { action: "withdraw" }, { expiresAtMs: Date.now() - 1 },
    { expiresAtMs: Date.now() + 120000 }, { entries: 0 }, { review: "bad" }, { results: [] },
  ]) {
    invoke.mockResolvedValueOnce({ ...reviewed, ...change });
    await expect(reviewDirectory(binding, prior, choice)).rejects.toThrow();
  }
  for (const change of [
    { previous: final.receipt }, { receipt: prior.receipt }, { entries: 3 }, { taskId: "other" },
    { review: "b".repeat(64) }, { recordedAtMs: prior.recordedAtMs - 1 }, { action: "withdraw" },
  ]) {
    invoke.mockResolvedValueOnce(reviewed).mockResolvedValueOnce({ ...committed, ...change });
    const proof = await reviewDirectory(binding, prior, choice);
    await expect(applyDirectory(proof)).rejects.toThrow();
    await expect(applyDirectory(proof)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(reviewed).mockResolvedValueOnce(committed).mockResolvedValueOnce(current);
  const proof = await reviewDirectory(binding, prior, choice);
  await expect(applyDirectory(proof)).rejects.toThrow();
});
