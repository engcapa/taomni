import { validCeiling, type ChargeCeiling } from "./chargeCeiling";

export type ModelTarget = { generation: string; taskId: string; dispatchId: string };
export type ModelRoute = { mode: "settings" | "direct" } | { mode: "custom"; url: string };

type Base = { generation: string; dispatchId: string };
type Identified = Base & { operationId: string };
export type ModelTicket = Identified & {
  review: string;
  ceiling?: ChargeCeiling | null;
  taskId: string;
  model: string;
  endpoint: string;
  accountAlias: string;
  expiresAtMs: number;
  previewOnly?: boolean;
  exercise?: boolean;
};
export type ModelPreview = ModelTicket & {
  status: "pending";
  body: string;
  beta: string | null;
  route: ModelRoute;
};
export type ModelReport = ModelPreview | (ModelTicket & { status: "sending" })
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

const uuid = /^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/;

export function validReport(report: ModelReport, target: ModelTarget): boolean {
  if (!report || report.generation !== target.generation || report.dispatchId !== target.dispatchId) return false;
  if (report.status === "idle") return true;
  if (typeof report.operationId !== "string" || !uuid.test(report.operationId)) return false;
  if (report.status !== "pending" && report.status !== "sending") {
    return ["dispatched", "confirmed", "failed", "unknown"].includes(report.status);
  }
  if (!validCeiling(report.ceiling) || report.taskId !== target.taskId || report.endpoint !== "https://api.anthropic.com/v1/messages"
    || typeof report.review !== "string" || !/^[a-f0-9]{64}$/.test(report.review)
    || typeof report.model !== "string" || !/^claude-[a-z0-9.-]{1,89}$/.test(report.model)
    || typeof report.accountAlias !== "string" || !/^[a-f0-9]{16}$/.test(report.accountAlias)
    || !Number.isSafeInteger(report.expiresAtMs)
    || (report.exercise !== undefined && typeof report.exercise !== "boolean")
    || (report.exercise && !report.previewOnly)
    || (report.previewOnly !== undefined && typeof report.previewOnly !== "boolean")) return false;
  if (report.status === "sending") return true;
  if (!validModelRoute(report.route) || typeof report.body !== "string" || !report.body
    || new TextEncoder().encode(report.body).length > 512 * 1024
    || (report.beta !== null && (typeof report.beta !== "string" || !/^[a-zA-Z0-9,. -]{1,1024}$/.test(report.beta)))) return false;
  try {
    const body = JSON.parse(report.body);
    return body.model === report.model && Array.isArray(body.messages) && body.messages.length > 0
      && Number.isSafeInteger(body.max_tokens) && body.max_tokens > 0 && body.max_tokens <= 65536;
  } catch {
    return false;
  }
}

export function accepted(reply: unknown, ticket: ModelTicket, allow: boolean) {
  if (!reply || typeof reply !== "object") return false;
  const value = reply as Record<string, unknown>;
  return value.dispatchId === ticket.dispatchId && value.operationId === ticket.operationId
    && value.generation === ticket.generation && value.status === (allow ? "accepted" : "cancelRequested");
}
