import { safeModelText as safeGeminiText } from "./plainModelText";
import type { ModelTarget, ModelTicket } from "./modelReview";
import type { DeepSeekResult } from "./deepSeekReview";

export const geminiAgent = "ACP · Gemini";
export const geminiProvider = "google-gemini";
export { safeGeminiText };

export type DialogOffer = { review: string; prompt: string; limitNano: string };
export type GeminiResult = {
  dialog?: DialogOffer;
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

export function geminiTicket(value: ModelTicket) {
  return value.provider === geminiProvider && modelName(value.model)
    && (value.responseStream === true
      ? value.endpoint === `https://generativelanguage.googleapis.com/v1beta/models/${value.model}:streamGenerateContent?alt=sse`
      : value.responseStream === false && value.verifiedBytes === 0
        && value.endpoint === `https://generativelanguage.googleapis.com/v1beta/models/${value.model}:generateContent`)
    && (value.ceiling == null || value.ceiling.requests === 1)
    && (!Object.hasOwn(value, "contextReview") || (typeof value.contextReview === "string"
      && /^[0-9a-f]{64}$/.test(value.contextReview) && value.contextReview !== value.review && value.ceiling?.requests === 1))
    && typeof value.availabilityCheck === "boolean" && !value.exercise;
}

// Rebuilding the compact value also rejects a duplicate key discarded by JSON.parse.
export function geminiBody(raw: string, body: unknown, context = false): boolean {
  if (!keys(body, ["contents", "generationConfig"]) || JSON.stringify(body) !== raw) return false;
  const { contents, generationConfig: config } = body;
  if (!keys(config, ["candidateCount", "maxOutputTokens", "responseMimeType"])
    || config.candidateCount !== 1 || config.responseMimeType !== "text/plain"
    || typeof config.maxOutputTokens !== "number" || !Number.isInteger(config.maxOutputTokens)
    || config.maxOutputTokens < 1 || config.maxOutputTokens > 8192
    || !Array.isArray(contents) || contents.length !== (context ? 3 : 1)) return false;
  return contents.every((row, i) => {
    if (!keys(row, ["role", "parts"]) || row.role !== (i === 1 ? "model" : "user")) return false;
    const parts = row.parts;
    return Array.isArray(parts) && parts.length === 1 && keys(parts[0], ["text"])
      && safeGeminiText(parts[0].text, i === 1 ? 32768 : i === 2 ? 4096 : 16384);
  });
}

export function validGeminiResult(result: GeminiResult, target: ModelTarget): boolean {
  const hasDialog = Object.hasOwn(result, "dialog");
  const dialog = result.dialog;
  if (hasDialog && (!keys(dialog, ["review", "prompt", "limitNano"]) || typeof dialog.review !== "string"
    || !/^[0-9a-f]{64}$/.test(dialog.review) || dialog.review === result.review
    || typeof dialog.limitNano !== "string" || !/^[1-9][0-9]{0,17}$/.test(dialog.limitNano)
    || !safeGeminiText(dialog.prompt, 16384))) return false;
  return target.agentId === geminiAgent && keys(result, ["status", "dispatchId", "generation", "taskId",
    "revision", "operationId", "provider", "model", "accountAlias", "text", "review", "expiresAtMs", ...(hasDialog ? ["dialog"] : [])])
    && result.taskId === target.taskId && result.provider === geminiProvider && modelName(result.model)
    && typeof result.review === "string" && /^[0-9a-f]{64}$/.test(result.review)
    && typeof result.revision === "string" && /^[1-9]\d{0,18}$/.test(result.revision)
    && BigInt(result.revision) < (1n << 63n)
    && typeof result.accountAlias === "string" && /^[0-9a-f]{16}$/.test(result.accountAlias)
    && Number.isSafeInteger(result.expiresAtMs) && result.expiresAtMs > 0
    && result.expiresAtMs <= Date.now() + 300_000
    && safeGeminiText(result.text, 32768);
}

type OwnerAnswer = GeminiResult | DeepSeekResult;

export function ownerDecision(result: OwnerAnswer, accepted: boolean) {
  const { operationId, taskId, revision, review } = result;
  return { operationId, taskId, revision, review, accepted, confirmed: true };
}

export function ownerReceipt(reply: unknown, result: OwnerAnswer, accepted: boolean) {
  return keys(reply, ["generation", "dispatchId", "operationId", "review", "status", "taskId", "outcome"])
    && reply.generation === result.generation && reply.dispatchId === result.dispatchId
    && reply.operationId === result.operationId && reply.taskId === result.taskId && reply.review === result.review
    && reply.status === "reportAccepted" && reply.outcome === (accepted ? "succeeded" : "failed");
}

export function sameOwnerAnswer(a: OwnerAnswer, b: OwnerAnswer) {
  return a.status === b.status && a.provider === b.provider
    && a.review === b.review && a.operationId === b.operationId && a.model === b.model
    && a.accountAlias === b.accountAlias && a.text === b.text && a.expiresAtMs === b.expiresAtMs
    && a.revision === b.revision && a.taskId === b.taskId && a.generation === b.generation
    && a.dispatchId === b.dispatchId && a.dialog?.review === b.dialog?.review
    && a.dialog?.prompt === b.dialog?.prompt && a.dialog?.limitNano === b.dialog?.limitNano;
}

export { ownerDecision as geminiDecision, ownerReceipt as geminiReceipt, sameOwnerAnswer as sameGeminiResult };

export function validNextQuestion(value: string, answer: GeminiResult) {
  return !!answer.dialog && value !== answer.text && value === value.trim() && safeGeminiText(value, 4096)
    && !/(?:password|passwd|secret|token|api[_-]?key|access[_-]?key|authorization|cookie)["']?\s*[:=]\s*\S/i.test(value)
    && !/\b(?:bearer|basic)\s+\S+|vault:|:\/\/[^/\s@]+:[^/\s@]+@|[\ud800-\udfff]/iu.test(value);
}

export function nextPlan(result: GeminiResult, question: string) {
  if (!validNextQuestion(question, result) || !result.dialog || Date.now() >= result.expiresAtMs) throw new Error();
  const { review, limitNano } = result.dialog;
  return {
    ...ownerDecision(result, true),
    next: { review, limitNano, question, approveLimit: true, sharePair: true, createPlan: true },
  };
}

export function nextReceipt(raw: unknown, result: GeminiResult, question: string) {
  if (!result.dialog || !keys(raw, ["generation", "dispatchId", "operationId", "review", "status", "taskId", "outcome", "next"])) return null;
  const { next, ...prior } = raw;
  if (!ownerReceipt(prior, result, true) || !keys(next, ["status", "review", "contextReview", "runId", "taskId", "question", "expiresAtMs", "limitNano"])
    || next.status !== "planned" || next.review !== result.dialog.review || next.limitNano !== result.dialog.limitNano
    || typeof next.contextReview !== "string" || !/^[0-9a-f]{64}$/.test(next.contextReview)
    || [result.review, result.dialog.review].includes(next.contextReview)
    || typeof next.runId !== "string" || !/^run-[a-f0-9]{32}$/.test(next.runId)
    || typeof next.taskId !== "string" || !/^task-[a-f0-9]{32}$/.test(next.taskId) || result.taskId === next.taskId
    || next.expiresAtMs !== result.expiresAtMs || result.expiresAtMs <= Date.now()
    || next.question !== question || !validNextQuestion(question, result)) return null;
  return { runId: next.runId, taskId: next.taskId };
}
