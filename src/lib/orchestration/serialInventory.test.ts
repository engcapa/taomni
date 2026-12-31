import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { localCapabilities } from "./localPlan";
import {
  cancelSerial, compareSerial, listSerial, reviewSerial, SerialFailure, validRegistrations,
  type SerialReview,
} from "./serialInventory";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const subscriptionId = "sub-" + crypto.randomUUID().replaceAll("-", "");
const owner = { generation: "g", subscriptionId };
const bound = { ...owner, action: "serial.list" as const, review: crypto.randomUUID() };
let plan: SerialReview;

function reply(result?: unknown, extra?: Record<string, unknown>) {
  invoke.mockImplementationOnce(async (_, { request }) => ({ ok: true, requestId: request.requestId, result, ...extra }));
}
function command() {
  return invoke.mock.calls.at(-1)?.[1].request;
}

beforeEach(() => {
  invoke.mockReset();
  plan = { ...bound, limit: 32, intervalMs: 3000, checkLimit: 9, expiresAtMs: Date.now() + 28000 };
});

afterEach(() => { vi.restoreAllMocks(); });

it("requires an explicit setting in the main window even with an injected raw action", () => {
  const settings = { maxConcurrentSlots: 2, activeSlots: 0 };
  const yes = { ...settings, serialInventory: true };
  const both = ["wsl.list", "serial.list", "serial.list"];
  expect(localCapabilities(both, undefined, yes)).not.toContain("serial.list");
  expect(localCapabilities(both, "extra", yes)).not.toContain("serial.list");
  expect(localCapabilities(both, "main", settings)).not.toContain("serial.list");
  expect(localCapabilities(both, "main", { ...yes, serialInventory: false })).not.toContain("serial.list");
  expect(localCapabilities(both, "main", yes).filter((v) => v === "serial.list")).toEqual(["serial.list"]);
  expect(localCapabilities(both, "main", yes)).not.toContain("wsl.list");
  expect(localCapabilities(both, "main", { ...yes, wslInventory: true })).toContain("wsl.list");
});

it("allows a genuine empty registration list and bounded canonical numeric order only", () => {
  expect(validRegistrations([])).toBe(true);
  expect(validRegistrations(["ttyACM0", "ttyACM4095", "ttyUSB0", "ttyUSB2", "ttyUSB10"])).toBe(true);
  expect(validRegistrations(Array.from({ length: 32 }, (_, index) => "ttyUSB" + index))).toBe(true);
  for (const raw of [
    undefined, null, {}, "ttyUSB0", [true], ["ttyACM"], ["ttyUSB1\n"], ["ttyUSB-1"], ["ttyUSB4096"],
    ["ttyACM00"], ["ttyUSB０"], ["ttyACM10 "], ["ttyUSB1", "ttyUSB1"], ["ttyACM10", "ttyACM2"],
    ["ttyUSB2", "ttyACM1"], ["ttyS1"], ["ttyACM0/ttyUSB0"], ["/dev/ttyUSB0"], ["ttyUSB\u2066"],
    [{ port: "ttyACM0" }], Array.from({ length: 33 }, (_, index) => "ttyACM" + index),
  ]) expect(validRegistrations(raw)).toBe(false);
});

it("rejects absent generations and non-canonical owner subscription IDs before IPC", async () => {
  await expect(reviewSerial({ ...owner, generation: "" })).rejects.toThrow(SerialFailure);
  for (const id of ["", "sub", "browser", "sub-" + crypto.randomUUID(), subscriptionId.toUpperCase(), subscriptionId + "\n"]) {
    await expect(reviewSerial({ ...owner, subscriptionId: id })).rejects.toThrow(SerialFailure);
  }
  expect(invoke).not.toHaveBeenCalled();
});

it("sends four exact local-only commands and never sends a port, proof, path or input text", async () => {
  reply(plan);
  await expect(reviewSerial(owner)).resolves.toEqual(plan);
  expect(command().command).toBe("domain.execute");
  expect(command().params).toEqual({ ...owner, action: bound.action, command: { type: "review" } });
  reply({ ...bound, expiresAtMs: plan.expiresAtMs, names: ["ttyUSB10"] });
  await expect(listSerial(plan)).resolves.toEqual(["ttyUSB10"]);
  expect(command().params).toEqual({ ...owner, action: bound.action,
    command: { type: "list", review: bound.review, confirmed: true, compareWhileVisible: true } });
  reply({ ...bound, expiresAtMs: plan.expiresAtMs, current: true, checksLeft: 8 });
  await expect(compareSerial(plan, 9)).resolves.toBe(8);
  expect(command().params).toEqual({ ...owner, action: bound.action, command: { type: "check", review: bound.review } });
  reply({ ...bound, cancelled: true });
  await cancelSerial(plan);
  expect(command().params).toEqual({ ...owner, action: bound.action, command: { type: "cancel", review: bound.review } });
  expect(new Set(invoke.mock.calls.map(([, arg]) => arg.request.requestId)).size).toBe(4);
});

it("rejects incorrect review lifetime, capability and all forms of identity drift", async () => {
  for (const mismatch of [
    { action: "wsl.list" }, { generation: "old" }, { subscriptionId: "sub-other" }, { review: "bad" },
    { checkLimit: 10 }, { limit: 64 }, { intervalMs: 2000 }, { expiresAtMs: Date.now() + 60000 },
    { expiresAtMs: Date.now() - 1 }, { expiresAtMs: 1.5 }, { names: [] }, { token: "private" },
  ]) {
    reply({ ...plan, ...mismatch });
    await expect(reviewSerial(owner)).rejects.toThrow(SerialFailure);
  }
});

it("never follows pagination or a mismatched response or unwarranted success", async () => {
  for (const extra of [{ next: "more" }, { next: "" }, { requestId: "different" }, { ok: "true" }, { error: {} }]) {
    reply(plan, extra);
    await expect(reviewSerial(owner)).rejects.toThrow(SerialFailure);
  }
});

it("rejects a malformed result as a group and refuses names from a different ticket", async () => {
  for (const patch of [
    { review: crypto.randomUUID() }, { subscriptionId: "another" }, { generation: "old" }, { expiresAtMs: plan.expiresAtMs + 1 },
    { driver: "private" }, { names: null }, { names: ["ttyACM1", "ttyUSB00"] }, { names: ["ttyUSB1", "ttyUSB1"] },
  ]) {
    reply({ ...bound, expiresAtMs: plan.expiresAtMs, names: ["ttyUSB1"], ...patch });
    await expect(listSerial(plan)).rejects.toThrow(SerialFailure);
  }
});

it("rejects new names, repeated counters or unknown flags from a comparison", async () => {
  for (const patch of [{ current: false }, { current: "true" }, { checksLeft: 9 }, { checksLeft: 7 },
    { base: "unknown" }, { names: ["ttyACM1"] }, { expiresAtMs: plan.expiresAtMs + 1 }]) {
    reply({ ...bound, expiresAtMs: plan.expiresAtMs, current: true, checksLeft: 8, ...patch });
    await expect(compareSerial(plan, 9)).rejects.toThrow(SerialFailure);
  }
});

it("only cancellation is valid with an expired ticket and never accepts a counterfeit cancellation", async () => {
  for (const remaining of [0, 10, 1.1, Number.NaN]) await expect(compareSerial(plan, remaining)).rejects.toThrow();
  const expired = { ...plan, expiresAtMs: Date.now() - 1 };
  await expect(listSerial(expired)).rejects.toThrow("serialExpired");
  await expect(compareSerial(expired, 2)).rejects.toThrow("serialExpired");
  expect(invoke).not.toHaveBeenCalled();
  reply({ ...bound, cancelled: false });
  await expect(cancelSerial(expired)).rejects.toThrow(SerialFailure);
  reply({ ...bound, cancelled: true });
  await expect(cancelSerial(expired)).resolves.toBeUndefined();
});

it("maps known failures and never surfaces a raw native diagnostic or context", async () => {
  for (const [messageKey, problem] of [
    ["orch.error.serialChanged", "serialChanged"], ["orch.error.serialLimit", "serialLimit"],
    ["serial /private/label", "serialUnavailable"],
  ]) {
    reply(undefined, { ok: false, error: { messageKey, details: { internal: "private" } } });
    await expect(listSerial(plan)).rejects.toMatchObject({ message: problem, problem });
  }
  invoke.mockRejectedValueOnce(new Error("never show /private/label"));
  await expect(listSerial(plan)).rejects.toThrow("serialUnavailable");
});
