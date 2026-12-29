import { expect, it, vi } from "vitest";
import { validPreviousAgents, inspectPreviousAgents } from "./backupPreviousAgents";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const requestId = "862423d4-8efb-410a-b2a8-166def108a0b";
const id = "00000001-65e0-4ca7-9af2-6981a8e5bc83";
const copy = { id, files: ["orchestration.db", "orchestration.db-shm"], databaseBytes: "4096",
  changeFiles: ["orchestration.db-shm"], changeDirectory: true, outerReadShared: false };
const view = { requestId, scope: "agent-previous-list", copies: [copy], blocked: 1, empty: 2 };

it("accepts only the read-only reply for this request and unique, ordered restore IDs", () => {
  expect(validPreviousAgents(view, requestId)).toBe(true);
  const second = { ...copy, id: id.replace("00000001", "00000002") };
  expect(validPreviousAgents({ ...view, copies: [copy, second] }, requestId)).toBe(true);
  for (const change of [
    { copies: [copy, copy] }, { copies: [second, copy] }, { blocked: -1 }, { blocked: 510 },
    { empty: Number.NaN }, { empty: 0.2 }, { scope: "agent-previous" }, { requestId: id },
    { review: "a".repeat(64) }, { manifest: {} }, { agentRestoreReview: id }, { copies: { id } },
  ]) expect(validPreviousAgents({ ...view, ...change }, requestId)).toBe(false);
});

it("rejects unsafe aliases, malformed totals, noncanonical filenames and actionable metadata", () => {
  for (const change of [
    { id: id.toUpperCase() }, { id: "../previous-agent" }, { id: id.replace("-4ca7", "-5ca7") },
    { id: id.replace("-9af2", "-faf2") }, { databaseBytes: "01" }, { databaseBytes: "0" },
    { databaseBytes: "18446744073709551616" }, { databaseBytes: 4 }, { changeDirectory: 1 },
    { outerReadShared: "no" }, { files: [] }, { files: ["orchestration.db-shm"] },
    { files: [...copy.files, "orchestration.db-wal"] }, { files: [...copy.files, "orchestration.db"] },
    { files: [...copy.files, "orchestration.db:stream"] }, { files: ["ORCHESTRATION.DB"] },
    { changeFiles: ["orchestration.db-wal"] }, { changeFiles: ["../0"] }, { review: "abc" },
    { path: "private" }, { action: "restore" }, { files: ["orchestration.db", "0"] },
  ]) expect(validPreviousAgents({ ...view, copies: [{ ...copy, ...change }] }, requestId)).toBe(false);
});

it("withdraws only the original read and discards any later result", async () => {
  const abort = new AbortController();
  let finish!: (result: unknown) => void;
  invoke.mockReset().mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; })).mockResolvedValue(null);
  const request = inspectPreviousAgents(abort.signal);
  const first = invoke.mock.calls[0][1].agentPrevious;
  abort.abort();
  expect(invoke.mock.calls).toEqual([
    ["backup_inspect", { path: "", agentPrevious: { requestId: first.requestId, cancel: false } }],
    ["backup_inspect", { path: "", agentPrevious: { requestId: first.requestId, cancel: true } }],
  ]);
  finish({ ...view, requestId: first.requestId });
  await expect(request).rejects.toThrow("AGENT_PREVIOUS_UNAVAILABLE");
  await expect(inspectPreviousAgents(abort.signal)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(2);
});
