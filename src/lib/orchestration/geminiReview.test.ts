import { expect, it, vi } from "vitest";
import { parseBillingBatch } from "./billingBatch";
import { geminiAgent, geminiReceipt, type GeminiResult } from "./geminiReview";
import { accepted, canReviewModel, validReport, type ModelPreview, type ModelReport } from "./modelReview";
import { accountProvider } from "./periodRollover";
import { readAccountEvidence } from "./providerAccountEvidence";
import { matches, type Catalog } from "./providerAccounts";
import { planScope } from "./runPlan";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const target = { generation: "gen", dispatchId: "d", taskId: "task", agentId: geminiAgent };
const { agentId, ...ids } = target;
const model = "gemini-test-2.1";
const review = "0".repeat(64);
const operationId = "10000000-0000-4000-8000-000000000000";
const accountAlias = "c".repeat(16);
const provider = "google-gemini";
const body = {
  contents: [{ role: "user", parts: [{ text: "review" }] }],
  generationConfig: { candidateCount: 1, maxOutputTokens: 32, responseMimeType: "text/plain" },
};
const ceiling = { requests: 1, requestNanoUsd: "3000", totalNanoUsd: "3000" };
const preview: ModelPreview = {
  ...ids, status: "pending", provider, ceiling, operationId, accountAlias, model, review,
  availabilityCheck: false, responseStream: false, verifiedBytes: 0, beta: null, expiresAtMs: Date.now() + 65000,
  body: JSON.stringify(body), endpoint: "https://generativelanguage.googleapis.com/v1beta/models/" + model + ":generateContent",
  route: { mode: "settings" },
};
const entry = {
  slotRef: "a".repeat(64), credentialGeneration: "3", instanceAlias: "d".repeat(16), accountAlias,
  active: true, modelBroker: true, ceiling,
};
const catalog: Catalog = { provider, generation: "gen", review, unavailable: 0, requiresSelection: false, items: [entry] };

it("does not widen an ordinary ACP or v2 session or a resumed, delegated or writable plan", () => {
  const capabilities = ["run.plan", "model.review", "model.gemini"];
  const context = { capabilities, windowLabel: "main", acpV2Peer: null, ptyPresets: [] };
  const input = { objective: "one line", projectId: "fixture", baseRef: "main", leadAgent: agentId, requestModel: true };
  expect(planScope(input, context)).toEqual(["worktree:read", "model.request"]);
  expect(planScope({ ...input, requestModel: false }, context)).toEqual(["worktree:read"]);
  expect(canReviewModel(agentId, ["model.gemini"])).toBe(false);
  expect(canReviewModel(agentId, ["model.review", "model.responses"])).toBe(false);
  for (const lead of ["acp", "ACP", "Gemini", "gemini-test", "acp-v2", "ACP · Gemini "]) {
    expect(canReviewModel(lead, capabilities)).toBe(false);
  }
  for (const patch of [
    { continuationOf: { runId: "r", createdAtMs: 100, generation: "gen" } }, { requestFileStat: true },
    { allowWrite: true }, { objective: "a\u202ez" }, { objective: "a".repeat(16385) }, { objective: "AIza-secret" },
  ]) expect(planScope({ ...input, ...patch }, context)).toBeNull();
  expect(planScope(input, { ...context, windowLabel: "detached" })).toBeNull();
});

it("pins the destination, original model, one output and canonical prompt", () => {
  const valid = (patch: object) => validReport({ ...preview, ...patch } as ModelReport, target);
  expect(valid({})).toBe(true);
  for (const agentId of ["Codex", "Claude Code", "acp-v2"]) {
    expect(validReport(preview, { ...target, agentId })).toBe(false);
  }
  for (const patch of [
    { provider: "codex" }, { key: "secret" }, { model: "gemini-other" }, { beta: "external" },
    { endpoint: preview.endpoint + "?key=value" }, { responseStream: true }, { verifiedBytes: 1 },
    { ceiling: { ...ceiling, requests: 2, totalNanoUsd: "6000" } }, { exercise: true, previewOnly: true },
    { body: preview.body.replace('"text":', '"text":"other","text":') },
  ]) expect(valid(patch)).toBe(false);
  for (const change of [
    { tools: [] }, { systemInstruction: "" }, { contents: [] }, { contents: [...body.contents, ...body.contents] },
    { contents: [{ role: "system", parts: body.contents[0].parts }] },
    { contents: [{ role: "user", parts: [{ text: "x", functionCall: {} }] }] },
    ...[{ maxOutputTokens: 8193 }, { responseMimeType: "text/html" }, { candidateCount: 2 }, { stops: [] }]
      .map((patch) => ({ generationConfig: { ...body.generationConfig, ...patch } })),
  ]) expect(valid({ body: JSON.stringify({ ...body, ...change }) })).toBe(false);
  const sent = { dispatchId: "d", generation: "gen", operationId, status: "accepted" };
  expect(accepted(sent, preview, true)).toBe(true);
  expect(accepted({ ...sent, key: "credential" }, preview, true)).toBe(false);
  expect(accepted({ ...sent, status: "confirmed" }, preview, true)).toBe(false);
});

it("never confuses the original one-time request, in-memory answer and final report", () => {
  const result: GeminiResult = { ...ids, operationId, model, accountAlias, provider, status: "geminiResult",
    review: "a".repeat(64), text: "answer", revision: "4", expiresAtMs: Date.now() + 300000 };
  expect(validReport(result, target)).toBe(true);
  for (const patch of [
    { revision: "04" }, { taskId: "other" }, { expiresAtMs: Date.now() + 360000 }, { thoughtSignature: "x" },
    { text: " " }, { text: "text\0" }, { text: "a\u200dz" }, { text: "我".repeat(10923) }, { body: {} },
    { key: "secret" }, { model: "gemini-model/other" }, { responseId: "id" },
  ]) expect(validReport({ ...result, ...patch } as ModelReport, target)).toBe(false);
  const receipt = { ...ids, operationId, review: result.review, status: "reportAccepted", outcome: "failed" };
  expect(geminiReceipt(receipt, result, false)).toBe(true);
  expect(geminiReceipt(receipt, result, true)).toBe(false);
  for (const change of [{ generation: "old" }, { taskId: "other" }, { revision: "4" }, { review },
    { operationId: "other" }, { dispatchId: "other" }, { status: "confirmed" }, { text: "answer" }]) {
    expect(geminiReceipt({ ...receipt, ...change }, result, false)).toBe(false);
  }
});

it("requires a dedicated signed account, exact limit scope and one request per charge guarantee", () => {
  expect(matches(catalog, "gen", provider)).toBe(true);
  const limit = {
    phase: "waiting" as const, cause: "unknown" as const, revision: operationId, source: "generateContent" as const,
    observedAtMs: 2000, retryAtMs: 62000, expiresAtMs: null,
  };
  expect(matches({ ...catalog, items: [{ ...entry, limit }] }, "gen", provider)).toBe(true);
  for (const change of [{ modelBroker: false }, { modelBroker: undefined },
    { ceiling: { ...ceiling, requests: 2, totalNanoUsd: "6000" } },
    { limit: { ...limit, source: "messages" } }, { limit: { ...limit, cause: "quota" } }]) {
    expect(matches({ ...catalog, items: [{ ...entry, ...change }] } as Catalog, "gen", provider)).toBe(false);
  }
});

it("accepts a measured Gemini turn only when all token categories fit in a single complete response", async () => {
  const usage = { requests: 1, measured: 1, inputTokens: 17, outputTokens: 9, cacheRead: 3, cacheWrite: null, reasoning: 5 };
  const row = { turnRef: review, credentialGeneration: "3", instanceAlias: entry.instanceAlias, sameCredential: true,
    bound: true, unassignedOnDispatch: false, records: 0, scopes: 1, heldScopes: 1, maxHoldNano: "3000",
    status: "reserved", settledNano: null, invoice: null };
  const read = (change: object) => {
    invoke.mockResolvedValueOnce({ generation: "gen", provider, review, slotRef: entry.slotRef, accountAlias,
      offset: 0, total: 1, items: [{ ...row, gatewayUsage: { ...usage, ...change } }], next: null });
    return readAccountEvidence(catalog, entry);
  };
  expect((await read({})).items[0].gatewayUsage).toEqual(usage);
  for (const change of [{ requests: 2 }, { measured: 0 }, { inputTokens: 0 }, { cacheWrite: 0 }, { cacheRead: 18 },
    { reasoning: 9 }, { outputTokens: 8193 }, { inputTokens: 0xffff_ffff }]) {
    await expect(read(change)).rejects.toThrow();
  }
});

it("accepts only the signed provider name in draft charge groups and exact composite periods", () => {
  const item = (id: string, source: string) => JSON.stringify({ signatureHex: "a".repeat(128),
    payload: JSON.stringify({ identity: { provider: source, account: "one", issuer: "test", keyId: "test" },
      receiptId: "receipt-" + id, dispatchId: "d-" + id, reservationTurnId: "turn-1", profileGeneration: "gen",
      revision: 1, totalNano: "30", grossNano: "31", discountNano: "1", cycleStartMs: 10, cycleEndMs: 20,
      meteredAtMs: 15, currency: "USD" }) });
  const batch = (one: string, two: string) => parseBillingBatch("gen", item("1", one) + "\n" + item("2", two));
  const scope = (name: string) => accountProvider("acct:one|src:" + name + "|env:local|run:r|reset:20", "r", 20);
  expect(batch(provider, provider)?.group.provider).toBe(provider);
  expect(scope(provider)).toBe(provider);
  expect(batch(provider, "codex")).toBeUndefined();
  for (const value of ["acp", "gemini", "ACP · Gemini", "google-gemini-v1", ""]) {
    expect(scope(value)).toBeUndefined();
    expect(batch(value, value)).toBeUndefined();
  }
});
