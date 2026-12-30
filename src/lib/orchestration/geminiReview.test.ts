import { expect, it, vi } from "vitest";
import { parseBillingBatch } from "./billingBatch";
import { geminiAgent, geminiReceipt, nextPlan, nextReceipt, validNextQuestion, type GeminiResult } from "./geminiReview";
import { accepted, canReviewModel, validReport, type ModelPreview, type ModelReport } from "./modelReview";
import { accountProvider } from "./periodRollover";
import { readAccountEvidence } from "./providerAccountEvidence";
import { matches, type Catalog } from "./providerAccounts";
import { validLimit } from "./providerLimit";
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

const pair = { review: "b".repeat(64), prompt: "review", limitNano: "3000" };
const follow: GeminiResult = {
  ...ids, operationId, model, accountAlias, provider, status: "geminiResult", dialog: pair,
  text: "First public answer", revision: "4", review, expiresAtMs: Date.now() + 300_000,
};

it("accepts only a bounded three-entry exchange with a distinct context reference and strict price", () => {
  const contents = [...body.contents, { role: "model", parts: [{ text: follow.text }] },
    { role: "user", parts: [{ text: "New question" }] }];
  const report = { ...preview, body: JSON.stringify({ ...body, contents }), contextReview: "f".repeat(64) };
  expect(validReport(report, target)).toBe(true);
  for (const changed of [
    { contextReview: undefined }, { contextReview: review }, { contextReview: "0" }, { ceiling: null },
    { body: preview.body }, { text: "unexpected" },
    ...[contents.slice(0, 2), [...contents, contents[0]], [contents[1], contents[0], contents[2]],
      [contents[0], { ...contents[1], thought: true }, contents[2]],
      [contents[0], { ...contents[1], parts: [{ text: "ghp_example" }] }, contents[2]],
      [contents[0], contents[1], { role: "user", parts: [{ text: "字".repeat(1400) }] }],
    ].map((items) => ({ body: JSON.stringify({ ...body, contents: items }) })),
  ]) expect(validReport({ ...report, ...changed } as ModelReport, target)).toBe(false);
});

it("never echoes the former prompt, answer or credentials when creating a separate plan", () => {
  expect(validReport(follow, target)).toBe(true);
  for (const change of [
    { review }, { review: "short" }, { prompt: "" }, { text: follow.text }, { prompt: "a\u202eb" },
    { limitNano: "0" }, { limitNano: 2 }, { limitNano: "1".repeat(19) },
  ]) expect(validReport({ ...follow, dialog: { ...pair, ...change } } as GeminiResult, target)).toBe(false);
  const question = "海".repeat(1365) + "?";
  expect(validNextQuestion(question, follow)).toBe(true);
  for (const text of [question + "!", follow.text, " blank", "x\u202ey", "api_key=example", "token=hidden", "\udfff"]) {
    expect(() => nextPlan(follow, text)).toThrow();
  }
  expect(nextPlan(follow, question)).toEqual({ taskId: follow.taskId, revision: "4", operationId, review,
    confirmed: true, accepted: true, next: {
      review: pair.review, limitNano: pair.limitNano, question, approveLimit: true, createPlan: true, sharePair: true,
    } });
});

it("does not turn an ordinary acceptance or another plan into a follow-up receipt", () => {
  const question = "Explain the public example";
  const record = { ...ids, operationId, review, status: "reportAccepted", outcome: "succeeded" };
  const next = { status: "planned", question, expiresAtMs: follow.expiresAtMs, review: pair.review, contextReview: "e".repeat(64),
    limitNano: "3000", taskId: "task-" + "d".repeat(32), runId: "run-" + "f".repeat(32) };
  expect(nextReceipt({ ...record, next }, follow, question)).toEqual({ taskId: next.taskId, runId: next.runId });
  expect(nextReceipt(record, follow, question)).toBeNull();
  expect(geminiReceipt({ ...record, next }, follow, true)).toBe(false);
  for (const change of [
    { question: "Different" }, { expiresAtMs: 1 }, { review }, { contextReview: review }, { limitNano: "3100" },
    { taskId: target.taskId }, { runId: "run" }, { status: "started" }, { answer: follow.text },
  ]) expect(nextReceipt({ ...record, next: { ...next, ...change } }, follow, question)).toBeNull();
});

it("accepts quota details only for the verified Google endpoint and never an early release", () => {
  const limit = { phase: "waiting" as const, cause: "resourceQuota" as const, revision: operationId,
    source: "generateContent" as const, observedAtMs: Date.now() - 2000, retryAtMs: Date.now() + 60000,
    expiresAtMs: null };
  expect(matches({ ...catalog, items: [{ ...entry, limit }] }, "gen", provider)).toBe(true);
  expect(validLimit(limit, provider, false)).toBe(false);
  for (const phase of ["review", "checking", "reading", "armed"] as const) {
    expect(validLimit({ ...limit, phase }, provider, true)).toBe(false);
  }
  for (const source of ["messages", "responses"] as const) {
    const agent = source === "messages" ? "claude-code" : "codex";
    expect(validLimit({ ...limit, source }, agent, true)).toBe(false);
    expect(validLimit({ ...limit, source, cause: "unknown", phase: "reading" }, agent, true)).toBe(false);
  }
  expect(validLimit({ ...limit, phase: "review", retryAtMs: Date.now() - 100 }, provider, true)).toBe(true);
  expect(validLimit({ ...limit, phase: "reading", cause: "unknown", retryAtMs: null }, provider, true)).toBe(true);
});
