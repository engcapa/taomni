import type { ModelTarget, ModelTicket } from "./modelReview";

export const geminiAgent = "ACP · Gemini";
export const geminiProvider = "google-gemini";
const bytes = (text: string) => new TextEncoder().encode(text).length;

export type GeminiResult = {
  status: "geminiResult";
  dispatchId: string;
  generation: string;
  taskId: string;
  revision: string;
  operationId: string;
  provider: typeof geminiProvider;
  model: string;
  accountAlias: string;
  text: string;
  review: string;
  expiresAtMs: number;
};

function keys(value: unknown, names: string[]): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value)
    && names.length === Object.keys(value).length && names.every((name) => Object.hasOwn(value, name));
}

function modelName(value: string): boolean {
  return typeof value === "string" && /^gemini-[a-z0-9.-]{0,88}[a-z0-9]$/.test(value)
    && !value.includes("..");
}

export function safeGeminiText(text: unknown, limit: number): text is string {
  return typeof text === "string" && text.trim().length > 0 && bytes(text) <= limit
    && !/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f-\u009f\u061c\u200b-\u200f\u202a-\u202e\u2060-\u206f\ufeff]/.test(text)
    && !/-----begin |sk-ant-|sk-proj-|ghp_|github_pat_|xoxb-|bearer eyj|lease-[a-f0-9]{32}/i.test(text)
    && !text.includes("AIza");
}

export function geminiTicket(value: ModelTicket) {
  return value.provider === geminiProvider && modelName(value.model)
    && value.endpoint === `https://generativelanguage.googleapis.com/v1beta/models/${value.model}:generateContent`
    && value.responseStream === false && value.verifiedBytes === 0
    && (value.ceiling == null || value.ceiling.requests === 1)
    && typeof value.availabilityCheck === "boolean" && !value.exercise;
}

// Rebuilding the compact value also rejects a duplicate key discarded by JSON.parse.
export function geminiBody(raw: string, body: unknown): boolean {
  if (!keys(body, ["contents", "generationConfig"]) || JSON.stringify(body) !== raw) return false;
  const { contents, generationConfig: config } = body;
  if (!keys(config, ["candidateCount", "maxOutputTokens", "responseMimeType"])
    || config.candidateCount !== 1 || config.responseMimeType !== "text/plain"
    || typeof config.maxOutputTokens !== "number" || !Number.isInteger(config.maxOutputTokens)
    || config.maxOutputTokens < 1 || config.maxOutputTokens > 8192
    || !Array.isArray(contents) || contents.length !== 1 || !keys(contents[0], ["role", "parts"])
    || contents[0].role !== "user") return false;
  const parts = contents[0].parts;
  return Array.isArray(parts) && parts.length === 1 && keys(parts[0], ["text"])
    && safeGeminiText(parts[0].text, 16384);
}

export function validGeminiResult(result: GeminiResult, target: ModelTarget): boolean {
  return target.agentId === geminiAgent && keys(result, ["status", "dispatchId", "generation", "taskId",
    "revision", "operationId", "provider", "model", "accountAlias", "text", "review", "expiresAtMs"])
    && result.taskId === target.taskId && result.provider === geminiProvider && modelName(result.model)
    && typeof result.review === "string" && /^[0-9a-f]{64}$/.test(result.review)
    && typeof result.revision === "string" && /^[1-9]\d{0,18}$/.test(result.revision)
    && BigInt(result.revision) < (1n << 63n)
    && typeof result.accountAlias === "string" && /^[0-9a-f]{16}$/.test(result.accountAlias)
    && Number.isSafeInteger(result.expiresAtMs) && result.expiresAtMs > 0
    && result.expiresAtMs <= Date.now() + 300_000
    && safeGeminiText(result.text, 32768);
}

export function geminiDecision(result: GeminiResult, accepted: boolean) {
  const { operationId, taskId, revision, review } = result;
  return { operationId, taskId, revision, review, accepted, confirmed: true };
}

export function geminiReceipt(reply: unknown, result: GeminiResult, accepted: boolean) {
  return keys(reply, ["generation", "dispatchId", "operationId", "review", "status", "taskId", "outcome"])
    && reply.generation === result.generation && reply.dispatchId === result.dispatchId
    && reply.operationId === result.operationId && reply.taskId === result.taskId && reply.review === result.review
    && reply.status === "reportAccepted" && reply.outcome === (accepted ? "succeeded" : "failed");
}

export function sameGeminiResult(a: GeminiResult, b: GeminiResult) {
  return a.review === b.review && a.operationId === b.operationId && a.model === b.model
    && a.accountAlias === b.accountAlias && a.text === b.text && a.expiresAtMs === b.expiresAtMs
    && a.revision === b.revision && a.taskId === b.taskId && a.generation === b.generation
    && a.dispatchId === b.dispatchId;
}
