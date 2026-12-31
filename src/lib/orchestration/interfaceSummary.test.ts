import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { localCapabilities } from "./localPlan";
import {
  interfaces, checkedCounts, interfaceStates, InterfaceFailure, type InterfaceReview,
} from "./interfaceSummary";
import { cancelSerial, listSerial, type SerialReview, SerialFailure } from "./serialInventory";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const subscriptionId = "sub-" + crypto.randomUUID().replaceAll("-", "");
const owner = { generation: "g", subscriptionId };
const action = "nettools.interface_summary" as const;
const bound = { ...owner, action, review: crypto.randomUUID() };
const empty = { enabled: 0, disabled: 0, up: 0, down: 0, lowerLayerDown: 0, dormant: 0, testing: 0, notPresent: 0, unknown: 0 };
const counts = { ...empty, enabled: 2, disabled: 3, up: 1, unknown: 1 };
let plan: InterfaceReview;

function reply(result?: unknown, extra?: Record<string, unknown>) {
  invoke.mockImplementationOnce(async (_, { request }) => ({ ok: true, requestId: request.requestId, result, ...extra }));
}
function command() {
  return invoke.mock.calls.at(-1)?.[1].request;
}

beforeEach(() => {
  invoke.mockReset();
  plan = { ...bound, limit: 64, intervalMs: 3000, checkLimit: 9, expiresAtMs: Date.now() + 28000 };
});
afterEach(() => { vi.restoreAllMocks(); });

it("requires a dedicated setting on main and removes any injected raw action elsewhere", () => {
  const settings = { maxConcurrentSlots: 2, activeSlots: 0, serialInventory: true };
  const yes = { ...settings, interfaceSummary: true };
  const forged = ["wsl.list", "serial.list", action, action];
  for (const label of [undefined, "", "other"]) expect(localCapabilities(forged, label, yes)).not.toContain(action);
  expect(localCapabilities(forged, "main", settings)).not.toContain(action);
  expect(localCapabilities(forged, "main", { ...yes, interfaceSummary: false })).not.toContain(action);
  expect(localCapabilities(forged, "main", yes).filter((v) => v === action)).toEqual([action]);
  expect(localCapabilities(forged, "main", yes)).toContain("serial.list");
  expect(localCapabilities([], "main", { ...yes, serialInventory: false })).not.toContain("serial.list");
});

it("accepts loopback only, disabled only, and all seven enabled states at the exact limit", () => {
  expect(checkedCounts(empty)).toEqual(empty);
  expect(checkedCounts({ ...empty, disabled: 63 }).disabled).toBe(63);
  for (const state of interfaceStates) {
    const result = { ...empty, enabled: 62, disabled: 1, [state]: 62 };
    expect(checkedCounts(result)).toEqual(result);
  }
  const projected = checkedCounts(counts);
  expect(projected).toEqual(counts);
  expect(projected).not.toBe(counts);
});

it("rejects unknown fields, prototypes and any incomplete or unbalanced aggregate", () => {
  const { up, ...partial } = counts;
  const inherited = Object.assign(Object.create({ up }), partial, { other: 0 });
  for (const invalid of [
    null, undefined, [], {}, partial, inherited, { ...counts, interfaceName: "private" },
    { ...counts, unknown: 0 }, { ...counts, down: 1 }, { ...counts, disabled: 62 },
    { ...counts, enabled: 64, up: 63 }, { ...counts, ...{ up: undefined } },
  ]) expect(() => checkedCounts(invalid)).toThrow(InterfaceFailure);
  for (const key of Object.keys(counts)) {
    for (const value of [true, -0, -1, "1", 1.5, Number.NaN, Number.POSITIVE_INFINITY, 64]) {
      expect(() => checkedCounts({ ...counts, [key]: value })).toThrow("interfacesUnavailable");
    }
  }
});

it("sends exactly four source-bound verbs with no path, address, label or arbitrary arguments", async () => {
  reply(plan);
  await expect(interfaces.review(owner)).resolves.toEqual(plan);
  expect(command().command).toBe("domain.execute");
  expect(command().params).toEqual({ ...owner, action, command: { type: "review" } });
  reply({ ...bound, expiresAtMs: plan.expiresAtMs, counts });
  await expect(interfaces.disclose(plan)).resolves.toEqual(counts);
  expect(command().params).toEqual({ ...owner, action, command: {
    type: "summarize", review: plan.review, confirmed: true, compareWhileVisible: true,
  } });
  reply({ ...bound, expiresAtMs: plan.expiresAtMs, current: true, checksLeft: 8 });
  await expect(interfaces.compare(plan, 9)).resolves.toBe(8);
  expect(command().params).toEqual({ ...owner, action, command: { type: "check", review: plan.review } });
  reply({ ...bound, cancelled: true });
  await interfaces.cancel(plan);
  expect(command().params).toEqual({ ...owner, action, command: { type: "cancel", review: plan.review } });
  expect(new Set(invoke.mock.calls.map(([, arg]) => arg.request.requestId)).size).toBe(4);
});

it("does not authorize a serial inventory with an interface plan in either direction", async () => {
  const foreign: SerialReview = { ...plan, limit: 32, action: "serial.list" };
  await expect(listSerial(plan as unknown as SerialReview)).rejects.toThrow(SerialFailure);
  await expect(cancelSerial(plan as unknown as SerialReview)).rejects.toThrow(SerialFailure);
  await expect(interfaces.disclose(foreign as unknown as InterfaceReview)).rejects.toThrow(InterfaceFailure);
  await expect(interfaces.cancel(foreign as unknown as InterfaceReview)).rejects.toThrow(InterfaceFailure);
  await expect(interfaces.compare(foreign as unknown as InterfaceReview, 9)).rejects.toThrow(InterfaceFailure);
  expect(invoke).not.toHaveBeenCalled();
});

it("refuses missing or non-canonical owners before IPC and never trusts an altered offer", async () => {
  for (const invalid of [{ generation: "" }, { subscriptionId: "sub-extra" }, { subscriptionId: subscriptionId + "\n" }]) {
    await expect(interfaces.review({ ...owner, ...invalid })).rejects.toThrow(InterfaceFailure);
  }
  expect(invoke).not.toHaveBeenCalled();
  for (const mismatch of [
    { action: "serial.list" }, { generation: "old" }, { subscriptionId: "other" }, { review: "bad" },
    { checkLimit: 10 }, { limit: 32 }, { intervalMs: 1 }, { expiresAtMs: Date.now() + 60000 },
    { expiresAtMs: Date.now() - 1 }, { counts }, { name: "private" },
  ]) {
    reply({ ...plan, ...mismatch });
    await expect(interfaces.review(owner)).rejects.toThrow(InterfaceFailure);
  }
});

it("refuses paging, mismatched identities and non-affirmative result envelopes", async () => {
  for (const extra of [{ next: "more" }, { next: "" }, { requestId: "different" }, { ok: "true" }, { error: {} }]) {
    reply(plan, extra);
    await expect(interfaces.review(owner)).rejects.toThrow(InterfaceFailure);
  }
  for (const patch of [
    { review: crypto.randomUUID() }, { subscriptionId: "other" }, { generation: "old" }, { expiresAtMs: plan.expiresAtMs + 1 },
    { names: [] }, { counts: { ...counts, ip: "private" } }, { counts: null },
  ]) {
    reply({ ...bound, expiresAtMs: plan.expiresAtMs, counts, ...patch });
    await expect(interfaces.disclose(plan)).rejects.toThrow(InterfaceFailure);
  }
});

it("never accepts replacement counts, drift, repeated comparisons or skipped counter steps", async () => {
  for (const patch of [{ current: false }, { current: "true" }, { checksLeft: 9 }, { checksLeft: 7 },
    { action: "serial.list" }, { counts: empty }, { expiresAtMs: plan.expiresAtMs + 1 }]) {
    reply({ ...bound, expiresAtMs: plan.expiresAtMs, current: true, checksLeft: 8, ...patch });
    await expect(interfaces.compare(plan, 9)).rejects.toThrow(InterfaceFailure);
  }
});

it("allows only explicit cancellation with an expired receipt and rejects a false acknowledgement", async () => {
  for (const n of [0, 10, 1.5, Number.NaN]) await expect(interfaces.compare(plan, n)).rejects.toThrow();
  const expired = { ...plan, expiresAtMs: Date.now() - 1 };
  await expect(interfaces.disclose(expired)).rejects.toThrow("interfacesExpired");
  await expect(interfaces.compare(expired, 2)).rejects.toThrow("interfacesExpired");
  expect(invoke).not.toHaveBeenCalled();
  reply({ ...bound, cancelled: false });
  await expect(interfaces.cancel(expired)).rejects.toThrow(InterfaceFailure);
  reply({ ...bound, cancelled: true });
  await expect(interfaces.cancel(expired)).resolves.toBeUndefined();
});

it("maps only its own terminal errors and drops native diagnostics and serial errors", async () => {
  for (const [messageKey, problem] of [
    ["orch.error.interfacesChanged", "interfacesChanged"], ["orch.error.interfacesLimit", "interfacesLimit"],
    ["orch.error.serialChanged", "interfacesUnavailable"], ["private address", "interfacesUnavailable"],
  ]) {
    reply(undefined, { ok: false, error: { messageKey, details: { internal: "private" } } });
    await expect(interfaces.disclose(plan)).rejects.toMatchObject({ message: problem, problem });
  }
  invoke.mockRejectedValueOnce(new Error("private label"));
  await expect(interfaces.disclose(plan)).rejects.toThrow("interfacesUnavailable");
});
