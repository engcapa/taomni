import { expect, it, vi } from "vitest";
import { inspectRestoreParents, validPreviousAgents, validRestoreParents } from "./backupPreviousAgents";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const requestId = "862423d4-8efb-410a-b2a8-166def108a0b";
const id = "00000001-65e0-4ca7-9af2-6981a8e5bc83";
const item = {
  id, files: ["orchestration.db", "orchestration.db-shm"], databaseBytes: "4096",
  numberedFiles: 3, numberedBytes: "18446744073709551615", changeDirectory: true,
};
const view = {
  scope: "agent-restore-parent-list", requestId, parents: [item],
  backupsReadShared: false, blocked: 2, needsPrevious: 1, empty: 0,
};

it("admits one ordered list for this caller and keeps it separate from previous-copy inspection", () => {
  const other = { ...item, id: id.replace("00000001", "00000002") };
  expect(validRestoreParents(view, requestId)).toBe(true);
  expect(validRestoreParents({ ...view, parents: [item, other], blocked: 509 }, requestId)).toBe(true);
  expect(validPreviousAgents(view, requestId)).toBe(false);
  expect(validRestoreParents({ ...view, parents: [], blocked: 0, needsPrevious: 0, backupsReadShared: true }, requestId)).toBe(true);
  for (const change of [
    { scope: "agent-previous-list" }, { requestId: id }, { requestId: "" }, { parents: [other, item] },
    { parents: [item, item] }, { parents: null }, { backupsReadShared: 1 }, { backupsReadShared: true },
    { needsPrevious: 510 }, { empty: 509 }, { blocked: -1 }, { needsPrevious: 0.5 }, { blocked: Number.NaN },
    { parents: [], backupsReadShared: true }, { copies: [] }, { agentRestoreReview: id }, { review: "a".repeat(64) },
    { approved: true }, { path: "sensitive" }, { restoreAuthorized: false }, { numbered: [] },
  ]) expect(validRestoreParents({ ...view, ...change }, requestId)).toBe(false);
});

it("rejects a wrong family, unbounded totals, unexpected ordinal details and mutation authority", () => {
  const valid = (change: unknown) => validRestoreParents({ ...view, parents: [change] }, requestId);
  expect(valid({ ...item, numberedFiles: 0, numberedBytes: "0" })).toBe(true);
  expect(valid({ ...item, numberedFiles: 256 })).toBe(true);
  for (const change of [
    { numberedFiles: 257 }, { numberedFiles: -1 }, { numberedFiles: 0 }, { numberedFiles: 0.5 },
    { numberedFiles: "1" }, { numberedBytes: 512 }, { numberedBytes: "00" }, { numberedBytes: "+1" },
    { numberedBytes: "18446744073709551616" }, { databaseBytes: "0" }, { databaseBytes: "01" }, { databaseBytes: -1 },
    { id: id.toUpperCase() }, { id: id.replace("-4ca7", "-1ca7") }, { id: "../previous-agent" },
    { changeDirectory: 1 }, { changeFiles: [] }, { files: [] }, { files: [item.files[1]] }, { files: [...item.files, "0"] },
    { files: [...item.files, "orchestration.db-wal"] }, { files: ["orchestration.db:private"] },
    { files: [...item.files, item.files[1]] }, { ordinal: 0 }, { sid: "secret" }, { review: id }, { path: "private" },
  ]) expect(valid({ ...item, ...change })).toBe(false);
});

it("sends a separate lookup and withdraws only the original parent request", async () => {
  let finish!: (value: unknown) => void;
  const pending = new AbortController();
  invoke.mockReset().mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; })).mockResolvedValue(null);
  const read = inspectRestoreParents(pending.signal);
  const first = invoke.mock.calls[0][1].agentPrevious;
  pending.abort();
  const original = { requestId: first.requestId, lookup: "restoreParents" };
  expect(invoke.mock.calls).toEqual([
    ["backup_inspect", { path: "", agentPrevious: { ...original, cancel: false } }],
    ["backup_inspect", { path: "", agentPrevious: { ...original, cancel: true } }],
  ]);
  finish({ ...view, requestId: first.requestId });
  await expect(read).rejects.toThrow("AGENT_PREVIOUS_UNAVAILABLE");
  await expect(inspectRestoreParents(pending.signal)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(2);
});

it("does not interpret an older backend response as an empty set of private folders", async () => {
  const signal = new AbortController().signal;
  type Input = { agentPrevious: { requestId: string } };
  invoke.mockReset().mockImplementationOnce(async (_: string, { agentPrevious }: Input) => ({
    scope: "agent-previous-list", requestId: agentPrevious.requestId, copies: [], empty: 0, blocked: 0,
  })).mockImplementationOnce(async (_: string, { agentPrevious }: Input) => ({ ...view, requestId: agentPrevious.requestId }));
  await expect(inspectRestoreParents(signal)).rejects.toThrow("AGENT_PREVIOUS_UNAVAILABLE");
  expect((await inspectRestoreParents(signal)).parents).toEqual(view.parents);
});
