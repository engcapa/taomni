import { expect, it, vi } from "vitest";
import { deepSeekAgent, deepSeekCapability, safeDeepSeekText, type DeepSeekResult } from "./deepSeekReview";
import { ownerDecision, ownerReceipt, sameOwnerAnswer } from "./geminiReview";
import { accepted, canReviewModel, validReport, type ModelPreview, type ModelReport } from "./modelReview";
import { billingProvider } from "./billingProvider";
import { accountProvider } from "./periodRollover";
import { readAccountEvidence } from "./providerAccountEvidence";
import { matches, type Catalog } from "./providerAccounts";
import { validLimit, type ProviderLimit } from "./providerLimit";
import { planScope } from "./runPlan";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const ids = { generation: "gen", taskId: "t", dispatchId: "d" };
const target = { ...ids, agentId: deepSeekAgent };
const provider = "deepseek";
const review = "c".repeat(64);
const operationId = "10000000-0000-4000-8000-000000000000";
const accountAlias = "e".repeat(16);
const model = "deepseek-flash";
const ceiling = { requests: 1, requestNanoUsd: "3000", totalNanoUsd: "3000" };
const common = { ...ids, operationId, accountAlias, model, review, expiresAtMs: Date.now() + 200_000 };
const body = { model, messages: [{ role: "user", content: "A single question" }],
  thinking: { type: "disabled" }, max_tokens: 8192, stream: false };
const preview: ModelPreview = {
  ...common, status: "pending", provider, ceiling, availabilityCheck: false, responseStream: false, verifiedBytes: 0,
  beta: null, route: { mode: "settings" }, body: JSON.stringify(body), endpoint: "https://api.deepseek.com/chat/completions",
};
const answer: DeepSeekResult = { ...common, status: "deepSeekResult", provider, revision: "4", text: "Read this." };
const item = { active: true, modelBroker: true, slotRef: "d".repeat(64), credentialGeneration: "3",
  instanceAlias: "b".repeat(16), accountAlias, ceiling };
const catalog: Catalog = { generation: "gen", provider, review, requiresSelection: false, unavailable: 0, items: [item] };

it("requires the dedicated reviewed API action and disallows a generic, restored or writable dispatch", () => {
  const capabilities = ["run.plan", "model.review", deepSeekCapability];
  const context = { capabilities, windowLabel: "main", acpV2Peer: null, ptyPresets: [] };
  const input = { objective: "question", projectId: "fixture", baseRef: "main", leadAgent: deepSeekAgent, requestModel: true };
  expect(planScope(input, context)).toEqual(["worktree:read", "model.request"]);
  for (const patch of [{ requestModel: false }, { leadAgent: "deepseek api" }, { leadAgent: " DeepSeek API " },
    { continuationOf: { runId: "old", createdAtMs: 1, generation: "gen" } }, { allowWrite: true }, { requestDirectory: true }, { requestFileStat: true },
    { objective: "hello sk-secret" }, { objective: "A".repeat(16385) }]) {
    expect(planScope({ ...input, ...patch }, context), JSON.stringify(patch).slice(0, 80)).toBeNull();
  }
  expect(planScope(input, { ...context, windowLabel: "detached" })).toBeNull();
  for (const label of ["DeepSeek", "DeepSeek CLI", "pty:deepseek-coder", "deepseek", "ACP · DeepSeek"]) {
    expect(canReviewModel(label, capabilities)).toBe(false);
  }
  expect(canReviewModel(deepSeekAgent, ["model.gemini", "model.review"])).toBe(false);
  expect(canReviewModel(deepSeekAgent, [deepSeekCapability])).toBe(false);
});

it("measures UTF-8 bytes and refuses malformed characters and secret markers", () => {
  expect(safeDeepSeekText("🧭".repeat(4096), 16384)).toBe(true);
  for (const value of ["", "\ud800", "ok \udfff", "🔑".repeat(4097), "prefix:SK-unsafe", "a\u2066b",
    "lease-" + "0".repeat(32), "hello\u0008", "ghp_example"]) expect(safeDeepSeekText(value, 16384)).toBe(false);
});

it("binds one compact request to the approved model and endpoint with no fallback", () => {
  expect(validReport(preview, target)).toBe(true);
  const pro = "deepseek-v4-pro";
  expect(validReport({ ...preview, model: pro, body: JSON.stringify({ ...body, model: pro }) }, target)).toBe(true);
  for (const patch of [
    { provider: "google-gemini" }, { model: pro }, { model: "deepseek-chat" }, { beta: "x" }, { review: "a" },
    { endpoint: preview.endpoint + "?bypass" }, { endpoint: "https://api.deepseek.com/v1/chat/completions" },
    { dispatchId: "other" }, { previewOnly: false }, { exercise: true, previewOnly: true }, { availabilityCheck: undefined },
    { route: { mode: "direct", url: "unexpected" } }, { route: { mode: "custom", url: "https://user@proxy.invalid" } },
    { verifiedBytes: 1 }, { responseStream: true }, { contextReview: "a".repeat(64) },
    { ceiling: null }, { ceiling: { ...ceiling, requests: 2, totalNanoUsd: "6000" } },
    { ceiling: { ...ceiling, hint: "extra" } }, { ceiling: { ...ceiling, totalNanoUsd: "2999" } },
    { body: preview.body.replace('"stream":false', '"stream":true,"stream":false') },
    { body: " " + preview.body }, { auth: "redacted" },
  ]) expect(validReport({ ...preview, ...patch } as ModelReport, target)).toBe(false);
  for (const agentId of ["ACP · Gemini", "DeepSeek CLI", "Codex", "Claude Code"]) {
    expect(validReport(preview, { ...target, agentId })).toBe(false);
  }
});

it("rejects hidden instructions, tools, history and content that cannot be shown verbatim", () => {
  for (const patch of [
    { tools: [] }, { stream: true }, { thinking: {} }, { thinking: { type: "enabled" } }, { max_tokens: 8193 },
    { max_tokens: 1.5 }, { max_tokens: 0 }, { messages: [body.messages[0], body.messages[0]] },
    { messages: [{ role: "assistant", content: "data" }] }, { messages: [{ ...body.messages[0], extra: false }] },
    { messages: [{ role: "user", content: "sk-hidden" }] }, { messages: [{ role: "user", content: ["not text"] }] },
  ]) expect(validReport({ ...preview, body: JSON.stringify({ ...body, ...patch }) }, target)).toBe(false);
});

it("does not publish a body while sending or accept the wrong response protocol", () => {
  const { body: _, beta: __, route: ___, ...ticket } = preview;
  const sending = { ...ticket, status: "sending" as const };
  const waiting = { status: "awaitingDeepSeekIdle" as const, generation: ids.generation, dispatchId: ids.dispatchId, operationId };
  expect(validReport(sending, target)).toBe(true);
  expect(validReport(waiting, target)).toBe(true);
  for (const extra of [{ body: "body" }, { extra: "unexpected" }]) {
    expect(validReport({ ...waiting, ...extra }, target)).toBe(false);
    expect(validReport({ ...sending, ...extra }, target)).toBe(false);
  }
  expect(validReport({ ...waiting, status: "awaitingGeminiIdle" }, target)).toBe(false);
  expect(validReport({ ...sending, previewOnly: true }, target)).toBe(false);
  const reply = { ...waiting, status: "accepted" };
  expect(accepted(reply, preview, true)).toBe(true);
  expect(accepted({ ...reply, key: "private" }, preview, true)).toBe(false);
});

it("keeps answers single-use and rejects a context carry or a substituted receipt", () => {
  expect(validReport(answer, target)).toBe(true);
  for (const patch of [
    { review: "x" }, { accountAlias: "alias" }, { provider: "google-gemini" }, { revision: "0" },
    { revision: "9223372036854775808" }, { taskId: "other" }, { model: "deepseek-reasoner" },
    { expiresAtMs: Date.now() + 360_000 }, { text: "sk-private" }, { dialog: null }, { dialog: {} }, { next: {} },
  ]) expect(validReport({ ...answer, ...patch } as ModelReport, target)).toBe(false);
  expect(sameOwnerAnswer(answer, { ...answer, text: "changed" })).toBe(false);
  for (const accept of [false, true]) {
    const decision = ownerDecision(answer, accept);
    expect(decision).toEqual({ accepted: accept, confirmed: true, review, taskId: "t", operationId, revision: "4" });
    const receipt = { ...ids, operationId, review, status: "reportAccepted", outcome: accept ? "succeeded" : "failed" };
    expect(ownerReceipt(receipt, answer, accept)).toBe(true);
    expect(ownerReceipt(receipt, answer, !accept)).toBe(false);
    expect(ownerReceipt({ ...receipt, next: {} }, answer, accept)).toBe(false);
    expect(ownerReceipt({ ...receipt, review: "e".repeat(64) }, answer, accept)).toBe(false);
  }
});

it("requires an attested broker and exactly one fully bounded request", () => {
  expect(matches(catalog, "gen", provider)).toBe(true);
  for (const patch of [{ modelBroker: false }, { ceiling: null }, { ceiling: { ...ceiling, requests: 2, totalNanoUsd: "6000" } }]) {
    expect(matches({ ...catalog, items: [{ ...item, ...patch }] } as Catalog, "gen", provider)).toBe(false);
  }
  expect(billingProvider(provider)).toBe(true);
  expect(accountProvider("acct:one|src:deepseek|env:local|run:r|reset:20", "r", 20)).toBe(provider);
  for (const wrong of ["DeepSeek API", "deepseek-coder", "DeepSeek", "deepseek "]) expect(billingProvider(wrong)).toBe(false);
  const limit: ProviderLimit = { revision: operationId, phase: "review", cause: "rate", observedAtMs: Date.now() - 3000,
    source: "chatCompletions", expiresAtMs: null, retryAtMs: Date.now() - 2000 };
  expect(validLimit(limit, provider, true)).toBe(true);
  for (const patch of [{ cause: "resourceQuota" }, { source: "generateContent" }, { source: "messages" },
    { phase: "reading" }, { outage: { status: 529, seenAtMs: limit.observedAtMs } }]) {
    expect(validLimit({ ...limit, ...patch } as ProviderLimit, provider, true)).toBe(false);
  }
});

it("shows only one fully measured, consistent cache and output record", async () => {
  const usage = { requests: 1, measured: 1, inputTokens: 17, outputTokens: 9, cacheRead: 0, cacheWrite: null, reasoning: null };
  const row = { turnRef: review, credentialGeneration: "3", instanceAlias: item.instanceAlias, sameCredential: true,
    bound: true, unassignedOnDispatch: false, records: 0, scopes: 1, heldScopes: 1, maxHoldNano: "3000",
    status: "reserved", settledNano: null, invoice: null };
  const read = (patch: object) => {
    invoke.mockResolvedValueOnce({ generation: "gen", provider, review, slotRef: item.slotRef, accountAlias,
      offset: 0, total: 1, items: [{ ...row, gatewayUsage: { ...usage, ...patch } }], next: null });
    return readAccountEvidence(catalog, item);
  };
  expect((await read({})).items[0].gatewayUsage).toEqual(usage);
  for (const patch of [{ measured: 0 }, { cacheRead: null }, { cacheRead: 18 }, { outputTokens: 8193 },
    { inputTokens: 393217 }, { requests: 2, measured: 2 }, { cacheWrite: 0 }, { reasoning: 0 }]) {
    await expect(read(patch)).rejects.toThrow();
  }
});
