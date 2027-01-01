import { beforeEach, expect, it, vi } from "vitest";
import { budgetRequest } from "./budgetRequest";
import contract from "../../../contracts/orchestration.v1.schema.json?raw";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));

const limit = { scopeKey: "run:demo", limitNano: "1000000000" };
const policy = { ...limit, turnNano: "250000000", turnMode: "reserve" };
const rejection = { code: "INVALID_INPUT", messageKey: "orch.error.invalidBudget", retryable: false };

function reply(fields: Record<string, unknown>) {
  invoke.mockImplementationOnce(async (_, { request }) => ({ requestId: request.requestId, ...fields }));
}

beforeEach(() => { invoke.mockReset(); });

it.each([
  { name: "an unexpected continuation", extra: { next: "unrequested" } },
  { name: "a private field", extra: { account: "private" } },
  { name: "a contradictory null error", extra: { error: null } },
  { name: "a numeric sequence", extra: { seq: 2 } },
  { name: "a padded sequence", extra: { seq: "01" } },
  { name: "a sequence above u64", extra: { seq: "18446744073709551616" } },
])("does not publish a balance with $name", async ({ extra }) => {
  reply({ ok: true, result: limit, ...extra });
  await expect(budgetRequest("budget.status", { scopeKey: limit.scopeKey })).rejects.toThrow("Unconfirmed budget response");
  expect(invoke).toHaveBeenCalledTimes(1);
});

it.each([
  { name: "a different limit", fields: { ok: true, result: { ...limit, limitNano: "999999999" } } },
  { name: "a different target", fields: { ok: true, result: { ...limit, scopeKey: "trigger:demo" } } },
  { name: "the echoed policy", fields: { ok: true, result: policy } },
  { name: "an unknown effect", fields: { ok: false, error: { ...rejection, code: "EFFECT_UNKNOWN" } } },
  { name: "a rejection with a watermark", fields: { ok: false, error: rejection, seq: "1" } },
  { name: "an unrecognized error code", fields: { ok: false, error: { ...rejection, code: "UNKNOWN_RESPONSE" } } },
  { name: "a rejection with extra fields", fields: { ok: false, error: { ...rejection, original: "private" } } },
  { name: "a missing error code", fields: { ok: false, error: { messageKey: rejection.messageKey, retryable: false } } },
  { name: "a non-boolean retry flag", fields: { ok: false, error: { ...rejection, retryable: "true" } } },
  { name: "a rejection with a result field", fields: { ok: false, error: rejection, result: null } },
])("leaves a write unconfirmed on $name", async ({ fields }) => {
  reply(fields);
  await expect(budgetRequest("budget.set", policy)).rejects.toThrow("Unconfirmed budget response");
  expect(invoke).toHaveBeenCalledTimes(1);
});

it.each([{}, { seq: "0" }, { seq: "18446744073709551615" }])("accepts a correlated limit without an echoed policy %j", async (metadata) => {
  reply({ ok: true, ...metadata, result: limit });
  const result = await budgetRequest("budget.set", policy);
  expect(result.result).toEqual(limit);
  expect(invoke).toHaveBeenCalledWith("orchestration_request", { request: expect.objectContaining({
    requestId: result.requestId, command: "budget.set", params: policy,
  }) });
});

it("preserves an explicit rejection and leaves the renewal ledger to the original period verifier", async () => {
  reply({ ok: false, error: { ...rejection, details: { reason: "closed" } } });
  const denied = await budgetRequest("budget.set", policy);
  expect(denied).toMatchObject({ ok: false, error: rejection });
  const period = { ...limit, closedPeriods: [], resetAtMs: 200 };
  reply({ ok: true, seq: "42", result: period });
  const renewed = await budgetRequest("budget.set", { ...limit, renewExpectedResetAtMs: 100, resetAtMs: 200 });
  expect(renewed.result).toEqual(period);
  expect(renewed.requestId).not.toBe(denied.requestId);
  expect(invoke).toHaveBeenCalledTimes(2);
});

it("handles the complete v1 error vocabulary without turning unknown effects into rejections", async () => {
  const codes: string[] = JSON.parse(contract).$defs.ErrorCode.enum;
  expect(codes).toContain("EFFECT_UNKNOWN");
  for (const code of codes) {
    reply({ ok: false, error: { ...rejection, code } });
    const result = budgetRequest("budget.set", policy);
    if (code === "EFFECT_UNKNOWN") await expect(result).rejects.toThrow("Unconfirmed budget response");
    else await expect(result).resolves.toMatchObject({ ok: false, error: { code } });
  }
  expect(invoke).toHaveBeenCalledTimes(codes.length);
});
