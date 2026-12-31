import { geminiAgent, geminiBody, geminiProvider, geminiTicket, validGeminiResult, type GeminiResult } from "./geminiReview";
import {
  deepSeekAgent, deepSeekBody, deepSeekCapability, deepSeekProvider, deepSeekTicket,
  validDeepSeekResult, type DeepSeekResult,
} from "./deepSeekReview";
import type { BillingProvider } from "./billingProvider";
import { validCeiling, type ChargeCeiling } from "./chargeCeiling";

export type ModelTarget = { agentId: string; generation: string; taskId: string; dispatchId: string };
export type ModelRoute = { mode: "settings" | "direct" } | { mode: "custom"; url: string };

type Base = { generation: string; dispatchId: string };
type Identified = Base & { operationId: string };
export type ModelTicket = Identified & {
  review: string;
  ceiling?: ChargeCeiling | null;
  contextReview?: string;
  taskId: string;
  provider?: BillingProvider;
  model: string;
  endpoint: string;
  accountAlias: string;
  expiresAtMs: number;
  responseStream?: boolean;
  codexTransport?: "bufferedJson";
  verifiedBytes?: number;
  availabilityCheck?: boolean;
  previewOnly?: boolean;
  exercise?: boolean;
};
export type ModelPreview = ModelTicket & {
  status: "pending";
  body: string;
  beta: string | null;
  route: ModelRoute;
};
export type ModelReport = ModelPreview | GeminiResult | DeepSeekResult
  | (Identified & { status: "awaitingDeepSeekIdle" }) | (Identified & { status: "awaitingGeminiIdle" })
  | (ModelTicket & { status: "sending" })
  | (Identified & { status: "confirmed" | "failed" | "unknown" | "dispatched" })
  | (Base & { status: "idle" });

export function validModelRoute(route: ModelRoute): boolean {
  if (!route) return false;
  if (route.mode === "settings" || route.mode === "direct") return true;
  if (route.mode !== "custom" || typeof route.url !== "string" || route.url.length > 512
    || /[\s@\\?#]/.test(route.url)) return false;
  try {
    const parsed = new URL(route.url);
    return ["http:", "https:", "socks5:", "socks5h:"].includes(parsed.protocol)
      && !!parsed.hostname && !parsed.username && !parsed.password
      && (parsed.pathname === "/" || !parsed.pathname) && parsed.port !== "0"
      && (!parsed.protocol.startsWith("socks") || !!parsed.port);
  } catch {
    return false;
  }
}

export function canReviewModel(agent: string | undefined, capabilities: readonly string[]): boolean {
  return capabilities.includes("model.review")
    && (agent === "Claude Code" || (agent === "Codex" && capabilities.includes("model.responses"))
      || (agent === deepSeekAgent && capabilities.includes(deepSeekCapability))
      || (agent === geminiAgent && capabilities.includes("model.gemini")));
}

function matchesProvider(report: ModelTicket, target: ModelTarget) {
  if (typeof report.model !== "string") return false;
  if (target.agentId === geminiAgent) return geminiTicket(report);
  if (target.agentId === deepSeekAgent) return deepSeekTicket(report);
  if ("contextReview" in report) return false;
  if (target.agentId === "Codex") {
    return report.provider === "codex" && report.endpoint === "https://api.openai.com/v1/responses"
      && /^gpt-[a-z0-9.-]{1,92}$/.test(report.model);
  }
  return target.agentId === "Claude Code" && (report.provider === undefined || report.provider === "claude-code")
    && report.endpoint === "https://api.anthropic.com/v1/messages"
    && /^claude-[a-z0-9.-]{1,89}$/.test(report.model);
}

function responsesBody(body: Record<string, unknown>, buffered: boolean): boolean {
  if (!Object.keys(body).every((k) => ["model", "stream", "store", "max_output_tokens", "input", "tools",
    "tool_choice", "parallel_tool_calls", "reasoning", "instructions"].includes(k))) return false;
  const limit = body.max_output_tokens;
  if (body.instructions !== undefined && typeof body.instructions !== "string") return false;
  if (body.reasoning !== undefined && (!body.reasoning || typeof body.reasoning !== "object"
    || Object.keys(body.reasoning).join() !== "effort" || !("effort" in body.reasoning)
    || typeof body.reasoning.effort !== "string"
    || !["none", "minimal", "low", "medium", "high", "xhigh"].includes(body.reasoning.effort))) return false;
  return body.stream === !buffered && body.store === false && body.parallel_tool_calls === false
    && body.tool_choice === "none" && Array.isArray(body.tools) && !body.tools.length
    && typeof limit === "number" && Number.isSafeInteger(limit) && limit > 0 && limit <= (buffered ? 8192 : 65536)
    && Array.isArray(body.input) && body.input.length > 0 && body.input.length <= 1024
    && body.input.every((item) => item?.type === "message" && Object.keys(item).length === 3
      && ["user", "system", "developer", "assistant"].includes(item.role)
      && Array.isArray(item.content) && item.content.length > 0 && item.content.length <= 1024
      && item.content.every((block: Record<string, unknown>) => typeof block?.text === "string"
        && Object.keys(block).length === 2
        && (block.type === "input_text" || (item.role === "assistant" && block.type === "output_text"))));
}

const uuid = /^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/;

export function validReport(report: ModelReport, target: ModelTarget): boolean {
  if (!report || report.generation !== target.generation || report.dispatchId !== target.dispatchId) return false;
  if ("codexTransport" in report && (target.agentId !== "Codex"
    || (report.status !== "pending" && report.status !== "sending")
    || report.codexTransport !== "bufferedJson")) return false;
  const deepSeek = target.agentId === deepSeekAgent;
  if (report.status === "idle") return !deepSeek || Object.keys(report).length === 3;
  if (typeof report.operationId !== "string" || !uuid.test(report.operationId)) return false;
  if (report.status === "deepSeekResult") return validDeepSeekResult(report, target);
  if (report.status === "awaitingDeepSeekIdle") return deepSeek && Object.keys(report).length === 4;
  if (report.status === "geminiResult") return validGeminiResult(report, target);
  if (report.status === "awaitingGeminiIdle") return target.agentId === geminiAgent && Object.keys(report).length === 4;
  if (report.status !== "pending" && report.status !== "sending") {
    return (!deepSeek || Object.keys(report).length === 4) && ["dispatched", "confirmed", "failed", "unknown"].includes(report.status);
  }
  if (!validCeiling(report.ceiling) || report.taskId !== target.taskId || !matchesProvider(report, target)
    || typeof report.review !== "string" || !/^[a-f0-9]{64}$/.test(report.review)
    || typeof report.accountAlias !== "string" || !/^[a-f0-9]{16}$/.test(report.accountAlias)
    || !Number.isSafeInteger(report.expiresAtMs)
    || (report.responseStream !== undefined && typeof report.responseStream !== "boolean")
    || (report.responseStream === undefined && report.verifiedBytes !== undefined)
    || (report.responseStream !== undefined && (!Number.isSafeInteger(report.verifiedBytes)
      || typeof report.verifiedBytes !== "number" || report.verifiedBytes < 0 || report.verifiedBytes > 8 * 1024 * 1024
      || ((!report.responseStream || report.status === "pending") && report.verifiedBytes !== 0)))
    || (report.availabilityCheck !== undefined && typeof report.availabilityCheck !== "boolean")
    || (report.exercise !== undefined && typeof report.exercise !== "boolean")
    || (report.exercise && !report.previewOnly)
    || (report.previewOnly !== undefined && typeof report.previewOnly !== "boolean")) return false;
  const buffered = report.codexTransport === "bufferedJson";
  if (buffered) {
    if (report.responseStream !== false || report.verifiedBytes !== 0 || report.ceiling?.requests !== 1
      || Object.keys(report.ceiling).length !== 3 || typeof report.availabilityCheck !== "boolean"
      || ("exercise" in report && (report.status !== "pending" || report.previewOnly !== true || report.exercise !== true))) return false;
  } else if (target.agentId === "Codex" && report.responseStream === false) return false;
  if (deepSeek || buffered || (target.agentId === geminiAgent && (report.responseStream || report.contextReview))) {
    const allowed = ["taskId", "dispatchId", "generation", "status", "review", "operationId", "provider", "model",
      "endpoint", "ceiling", "accountAlias", "expiresAtMs", "responseStream", "verifiedBytes", "availabilityCheck", "previewOnly"];
    if (buffered) allowed.push("codexTransport", "exercise");
    else if (!deepSeek) allowed.push("contextReview");
    if (report.status === "pending") allowed.push("body", "beta", "route");
    if (!Object.keys(report).every((k) => allowed.includes(k))) return false;
  }
  if (report.status === "sending") return !("body" in report || "key" in report || "route" in report);
  if (!validModelRoute(report.route) || typeof report.body !== "string" || !report.body
    || new TextEncoder().encode(report.body).length > 512 * 1024
    || (report.beta !== null && (typeof report.beta !== "string" || !/^[a-zA-Z0-9,. -]{1,1024}$/.test(report.beta)))) return false;
  try {
    const body = JSON.parse(report.body);
    if (deepSeek) {
      return report.beta === null && Object.keys(report.route).length === (report.route.mode === "custom" ? 2 : 1)
        && deepSeekBody(report.body, body, report.model, report.responseStream === true);
    }
    if (target.agentId === geminiAgent) {
      return report.beta === null && !("key" in report) && !("text" in report) && geminiBody(report.body, body, !!report.contextReview);
    }
    if (body?.model !== report.model || (report.responseStream !== undefined && report.responseStream !== (body.stream === true))) return false;
    if (target.agentId === "Codex") {
      if (buffered && (JSON.stringify(body) !== report.body
        || Object.keys(report.route).length !== (report.route.mode === "custom" ? 2 : 1))) return false;
      return report.beta === null && responsesBody(body, buffered);
    }
    return Array.isArray(body.messages) && body.messages.length > 0
      && Number.isSafeInteger(body.max_tokens) && body.max_tokens > 0 && body.max_tokens <= 65536;
  } catch {
    return false;
  }
}

export function accepted(reply: unknown, ticket: ModelTicket, allow: boolean) {
  if (!reply || typeof reply !== "object") return false;
  const value = reply as Record<string, unknown>;
  if ((ticket.provider === geminiProvider || ticket.provider === deepSeekProvider) && Object.keys(value).length !== 4) return false;
  return value.dispatchId === ticket.dispatchId && value.operationId === ticket.operationId
    && value.generation === ticket.generation && value.status === (allow ? "accepted" : "cancelRequested");
}

export function streamUpdate(previous: ModelTicket, next: ModelReport, target: ModelTarget) {
  if (previous.dispatchId !== target.dispatchId || previous.generation !== target.generation
    || previous.taskId !== target.taskId || !validReport(next, target) || next.status === "pending" || next.status === "idle"
    || next.operationId !== previous.operationId || !previous.responseStream) return false;
  if (target.agentId === deepSeekAgent && !deepSeekTicket(previous)) return false;
  if (next.status === "deepSeekResult" || next.status === "awaitingDeepSeekIdle") {
    if (target.agentId !== deepSeekAgent) return false;
    return next.status === "awaitingDeepSeekIdle" || (next.model === previous.model
      && next.accountAlias === previous.accountAlias && next.review !== previous.review && next.expiresAtMs > Date.now());
  }
  if (next.status === "geminiResult" || next.status === "awaitingGeminiIdle") {
    if (target.agentId !== geminiAgent || !geminiTicket(previous)) return false;
    return next.status === "awaitingGeminiIdle" || (next.model === previous.model
      && next.accountAlias === previous.accountAlias && next.review !== previous.review && next.expiresAtMs > Date.now());
  }
  if (next.status !== "sending") return ["confirmed", "unknown", "failed"].includes(next.status)
    && !("body" in next || "key" in next || "verifiedBytes" in next);
  return next.responseStream === true && next.review === previous.review && next.accountAlias === previous.accountAlias
    && next.contextReview === previous.contextReview && next.provider === previous.provider && next.model === previous.model && next.endpoint === previous.endpoint
    && next.expiresAtMs === previous.expiresAtMs && next.availabilityCheck === previous.availabilityCheck
    && next.ceiling?.totalNanoUsd === previous.ceiling?.totalNanoUsd
    && next.ceiling?.requestNanoUsd === previous.ceiling?.requestNanoUsd
    && (next.verifiedBytes ?? -1) >= (previous.verifiedBytes ?? 0);
}
