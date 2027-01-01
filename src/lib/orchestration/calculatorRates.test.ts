import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
  calculatorBinding, cancelRates, newRatesOperation, readRates, reviewRates, type RatesOperation,
} from "./calculatorRates";

import manifest from "../../../src-tauri/plugins/calculator/module.json";

it("pins the reviewed Calculator manifest without accepting arbitrary new releases", () => {
  expect(manifest.version).toBe("0.1.2");
  expect(calculatorBinding).toEqual({
    moduleId: manifest.id, pluginSlug: manifest.slug, version: manifest.version,
    command: "calculator/rates/read", operationKind: "read_data",
  });
  expect(manifest.commands).toContain(calculatorBinding.command);
  expect(manifest.permissions).toEqual(["fs.dataDir", "network.egress"]);
  expect(manifest.vaultFixedKeys).toEqual([]);
});

const request = vi.hoisted(() => vi.fn());
vi.mock("./ipc", () => ({ orchestrationRequest: request }));
const owner = "sub-1234567890ab4def8899001122334455";
const consent = "182f0f85-0083-4c2c-8706-56c513bc940d";
const summary = { base: "EUR", date: "2026-11-30", currencyCount: 8 };
let op: RatesOperation;
const review = () => ({ confirmationId: consent, expiresAtMs: Date.now() + 30_000 });
function reply(phase: string, payload: Record<string, unknown>, envelope: Record<string, unknown> = {}) {
  request.mockImplementationOnce((_cmd, _params, requestId) => Promise.resolve({
    ok: true, requestId, seq: "0", result: { ...calculatorBinding, operationId: op.operationId, phase, ...payload },
    ...envelope,
  }));
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date("2026-12-01T09:00:00Z"));
  let serial = 0;
  vi.spyOn(crypto, "randomUUID").mockImplementation(() =>
    ("df00ff06-2ca0-42d0-a110-" + String(++serial).padStart(12, "0")) as ReturnType<Crypto["randomUUID"]>);
  request.mockReset();
  op = newRatesOperation(owner);
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
});

it("uses one narrow review, one explicit receipt and independent cancellation without a payload", async () => {
  const reviewed = review();
  reply("review", reviewed);
  expect(await reviewRates(op)).toEqual(reviewed);
  reply("checked", { snapshot: summary });
  expect(await readRates(op, reviewed)).toEqual(summary);
  reply("cancelled", {});
  await cancelRates(op);
  const route = { action: "plugin.invoke", ...calculatorBinding, ...op };
  expect(request.mock.calls.map(([name, params]) => [name, params])).toEqual([
    ["domain.execute", { ...route, phase: "review" }],
    ["domain.execute", { ...route, phase: "confirm", approved: true, confirmationId: consent }],
    ["domain.execute", { ...route, phase: "cancel" }],
  ]);
  expect(new Set(request.mock.calls.map(([, , id]) => id)).size).toBe(3);
});

it("rejects bad owner IDs, copied operation IDs and expired permission before invocation", async () => {
  expect(() => newRatesOperation("sub-1")).toThrow();
  await expect(readRates(op, { ...review(), expiresAtMs: Date.now() })).rejects.toThrow();
  await expect(readRates(op, { ...review(), confirmationId: op.operationId })).rejects.toThrow();
  await expect(readRates(op, { ...review(), confirmationId: "replay" })).rejects.toThrow();
  await expect(reviewRates({ ...op, operationId: "moved" })).rejects.toThrow();
  await expect(cancelRates({ ...op, subscriptionId: "other" })).rejects.toThrow();
  expect(request).not.toHaveBeenCalled();
});

it("will not accept stale generations of the same module or widen a signed operation", async () => {
  for (const change of [
    { moduleId: "different" }, { pluginSlug: "other" }, { version: "0.1.1" }, { version: "0.1.3" }, { operationKind: "write_data" },
    { command: "calculator/rates/accept" }, { phase: "checked" }, { operationId: "stale" },
    { expiresAtMs: Date.now() + 45_001 }, { expiresAtMs: Date.now() }, { confirmationId: "wrong" },
    { confirmationId: op.operationId }, { snapshot: summary }, { path: "secret" },
  ]) {
    reply("review", { ...review(), ...change });
    await expect(reviewRates(op)).rejects.toThrow();
  }
});

it("requires a fresh full envelope with no extra diagnostics on success", async () => {
  for (const change of [
    { requestId: "previous" }, { ok: false }, { seq: null }, { seq: "00" },
    { error: { messageKey: "sensitive" } }, { next: "mock" },
  ]) {
    reply("review", review(), change);
    await expect(reviewRates(op)).rejects.toThrow();
  }
  reply("review", review());
  await expect(cancelRates(op)).rejects.toThrow();
  reply("cancelled", { snapshot: null });
  await expect(cancelRates(op)).rejects.toThrow();
});

it("distinguishes absent local data from malformed replies and never returns rates", async () => {
  reply("checked", { snapshot: null });
  await expect(readRates(op, review())).resolves.toBeNull();
  for (const snapshot of [
    undefined, [], {}, { ...summary, rates: { USD: "1.23" } }, { ...summary, base: "USD" },
    { ...summary, date: "2026-11-29" }, { ...summary, date: "2026-11-31" },
    { ...summary, date: "2026-12-02" }, { ...summary, date: "2026-11-30T00:00:00Z" },
    ...[1, 2.2, 65, "3"].map((currencyCount) => ({ ...summary, currencyCount })),
  ]) {
    reply("checked", { snapshot });
    await expect(readRates(op, review())).rejects.toThrow();
  }
  reply("checked", { snapshot: summary, confirmationId: consent });
  await expect(readRates(op, review())).rejects.toThrow();
  reply("checked", { snapshot: { ...summary, currencyCount: 64 } });
  await expect(readRates(op, review())).resolves.toEqual({ ...summary, currencyCount: 64 });
});
