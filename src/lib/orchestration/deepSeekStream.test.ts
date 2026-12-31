import { describe, expect, it } from "vitest";
import { deepSeekAgent, type DeepSeekResult } from "./deepSeekReview";
import { streamUpdate, validReport, type ModelPreview, type ModelReport } from "./modelReview";

const target = { generation: "gen", dispatchId: "dispatch", taskId: "task", agentId: deepSeekAgent };
const { generation, dispatchId, taskId } = target;
const operationId = "831e1516-1000-4000-8000-000000000000";
const accountAlias = "b".repeat(16);
const provider = "deepseek";
const model = "deepseek-flash";
const ids = { generation, dispatchId, taskId, operationId, accountAlias, model, provider } as const;
const body = {
  model, max_tokens: 8192, messages: [{ role: "user", content: "Read one question." }],
  thinking: { type: "disabled" }, stream: true, stream_options: { include_usage: true },
};
const ticket = {
  ...ids, responseStream: true, availabilityCheck: false, verifiedBytes: 0,
  endpoint: "https://api.deepseek.com/chat/completions", review: "a".repeat(64),
  expiresAtMs: Date.now() + 120_000, ceiling: { requests: 1, requestNanoUsd: "10", totalNanoUsd: "10" },
};
const preview: ModelPreview = {
  ...ticket, status: "pending", beta: null, route: { mode: "settings" }, body: JSON.stringify(body),
};
const sending = { ...ticket, status: "sending", verifiedBytes: 128 } as const;
const result: DeepSeekResult = {
  ...ids, revision: "4", review: "c".repeat(64), expiresAtMs: Date.now() + 120_000,
  status: "deepSeekResult", text: "Final answer.",
};

describe("signed personal DeepSeek streams", () => {
  it("requires exactly the usage option and agrees with the signed transport in either direction", () => {
    expect(validReport(preview, target)).toBe(true);
    expect(validReport({ ...preview, responseStream: false }, target)).toBe(false);
    expect(validReport({ ...preview, verifiedBytes: 1 }, target)).toBe(false);
    for (const patch of [
      { stream: false }, { stream_options: undefined }, { stream_options: {} }, { stream_options: null },
      { stream_options: { include_usage: false } }, { stream_options: { include_usage: true, other: true } },
      { tools: [] }, { thinking: { type: "enabled" } }, { messages: [...body.messages, ...body.messages] },
    ]) expect(validReport({ ...preview, body: JSON.stringify({ ...body, ...patch }) }, target)).toBe(false);
    expect(validReport({ ...preview, body: preview.body.replace('"include_usage":true',
      '"include_usage":false,"include_usage":true') }, target)).toBe(false);
  });

  it("polls only the original operation and accepts monotonic byte counters without content", () => {
    expect(validReport(sending, target)).toBe(true);
    expect(streamUpdate(sending, sending, target)).toBe(true);
    expect(streamUpdate(sending, { ...sending, verifiedBytes: 8 * 1024 * 1024 }, target)).toBe(true);
    for (const patch of [
      { verifiedBytes: 127 }, { verifiedBytes: NaN }, { verifiedBytes: 8 * 1024 * 1024 + 1 },
      { verifiedBytes: undefined }, { verifiedBytes: -1 }, { verifiedBytes: 133.2 }, { key: "private" },
      { accountAlias: "a".repeat(16) }, { responseStream: false, verifiedBytes: 0 }, { availabilityCheck: true },
      { ceiling: { ...ticket.ceiling, requestNanoUsd: "11", totalNanoUsd: "11" } },
      { taskId: "stale" }, { generation: "stale" }, { model: "deepseek-v4-pro" }, { dispatchId: "other" },
      { review: "c".repeat(64) }, { text: "private" }, { delta: {} }, { body: preview.body }, { previewOnly: true },
    ]) expect(streamUpdate(sending, { ...sending, ...patch } as ModelReport, target)).toBe(false);
  });

  it("rejects changed or expired answer identity and permits an idle barrier without exposing text", () => {
    const wait = { status: "awaitingDeepSeekIdle", operationId, generation, dispatchId } as const;
    expect(streamUpdate(sending, wait, target)).toBe(true);
    expect(streamUpdate(sending, { ...wait, text: "private" } as ModelReport, target)).toBe(false);
    expect(streamUpdate(sending, result, target)).toBe(true);
    expect(streamUpdate({ ...sending, responseStream: false }, result, target)).toBe(false);
    expect(streamUpdate({ ...sending, provider: "google-gemini" }, result, target)).toBe(false);
    for (const patch of [
      { status: "geminiResult" }, { operationId: crypto.randomUUID() }, { review: ticket.review },
      { verifiedBytes: 65 }, { model: "deepseek-v4-pro" }, { accountAlias: "d".repeat(16) },
      { expiresAtMs: Date.now() - 1 }, { revision: "0" }, { text: "sk-denied" }, { reasoning_content: "private" },
    ]) expect(streamUpdate(sending, { ...result, ...patch } as ModelReport, target)).toBe(false);
  });
});
