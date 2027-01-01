import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { OrchestrationTask } from "./ipc";
import { copyReviewedId, copyTarget } from "./taskReference";

const send = vi.hoisted(() => vi.fn());
vi.mock("./ipc", () => ({ orchestrationRequest: send }));

const task = { id: "task-22222222222242229222222222222222", runId: "run-11111111111141118111111111111111",
  revision: "7", createdAtMs: 100, updatedAtMs: 120 } as OrchestrationTask;
const ref = copyTarget(task, "gen", "sub")!;
const receipt = { written: true, sanitized: false, bytes: 37 };

beforeEach(() => {
  vi.spyOn(Date, "now").mockReturnValue(61_000);
  send.mockReset();
});
afterEach(() => { vi.restoreAllMocks(); });

it("accepts only canonical Core-generated identifiers with ordered safe clocks and an exact revision", () => {
  expect(ref).toEqual({ generation: "gen", subscriptionId: "sub", revision: "7", runId: task.runId,
    createdAtMs: 100, updatedAtMs: 120 });
  for (const change of [
    { id: task.id + "\n" }, { id: "T-141" }, { id: task.id.replace("4", "5") },
    { id: task.id.replace("9", "c") }, { id: task.id.toUpperCase() }, { runId: task.id },
    { revision: "07" }, { revision: "0" }, { revision: "9007199254740992" },
    { createdAtMs: 0 }, { updatedAtMs: 99 }, { updatedAtMs: 61_001 }, { updatedAtMs: 120.1 },
  ]) expect(copyTarget({ ...task, ...change }, "gen", "sub")).toBeNull();
  expect(copyTarget(task, "", "sub")).toBeNull();
  expect(copyTarget(task, "gen", "")).toBeNull();
});

it("rejects a replaced revision and backward, expired or fractional review clocks without sending", async () => {
  for (const at of [119, 1_000, 61_001, 60_000.5, NaN]) {
    expect(await copyReviewedId(task, ref, at)).toBe("expired");
  }
  expect(await copyReviewedId({ ...task, revision: "8" }, ref, 60_000)).toBe("expired");
  expect(send).not.toHaveBeenCalled();
});

it("requires an exact correlated non-redacted receipt and never tries again on an ambiguous result", async () => {
  const attempt = async (override: Record<string, unknown>) => {
    send.mockImplementationOnce(async (_, __, requestId) => ({ ok: true, requestId, seq: "18446744073709551615",
      result: receipt, ...override }));
    return copyReviewedId(task, ref, 1_001);
  };
  expect(await attempt({})).toBe("written");
  const invalid = [{ ok: false }, { requestId: "other" }, { seq: "0" }, { seq: "01" }, { seq: 1 },
    { seq: "18446744073709551616" }, { error: null }, { result: null }, { result: [] },
    { result: { ...receipt, sanitized: true } }, { result: { ...receipt, written: false } },
    { result: { ...receipt, bytes: 38 } }, { result: { ...receipt, text: task.id } }];
  for (const bad of invalid) expect(await attempt(bad)).toBe("unknown");
  expect(send).toHaveBeenCalledTimes(invalid.length + 1);
});
