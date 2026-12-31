// Renderer model only. The native implementation owns signature checks,
// actual WebView identity, SQLite persistence and operating system handoff.
import { validateWebUrl } from "../lib/webLinks/url";
import type { LinkOffer, WebLinkPreference } from "../lib/webLinks/client";
import { recordExternalOpen } from "./externalOpens";
import { emitTo } from "./tauri-event";

export const LEGACY_LINK_KEY = "taomni.browser.stub.state.v1";
const KEY = "taomni.core.webLinks.v1";
interface Pending {
  href: string;
  requestId: string;
  expiresAt: number;
  preference?: WebLinkPreference;
}

const pending = new Map<string, Pending>();
const used = new Map<string, number>();

function preference(): WebLinkPreference {
  const raw = localStorage.getItem(KEY);
  if (raw !== null) {
    const value = JSON.parse(raw);
    if (value && ["ask", "plugin", "system"].includes(value.target) &&
        Number.isSafeInteger(value.revision) && value.revision > 0) {
      return { target: value.target, revision: `choice:${value.revision}`, warning: false };
    }
    throw new Error("LINK_STORAGE");
  }
  try {
    const previous = JSON.parse(localStorage.getItem(LEGACY_LINK_KEY) ?? "null");
    const old = previous?.preferences?.linkTarget;
    if (old === undefined || old === "internal" || old === "system") {
      const target = old === "system" ? "system" : "ask";
      return { target, revision: `legacy:${target}`, warning: false };
    }
  } catch { /* An uncertain legacy choice always needs confirmation. */ }
  return { target: "ask", revision: "legacy:unknown", warning: true };
}

function effective(): WebLinkPreference {
  try {
    return preference();
  } catch {
    return { target: "ask", revision: "unavailable", warning: true };
  }
}

function deny(): never { throw new Error("LINK_DENIED"); }
function stale(): never { throw new Error("LINK_STALE"); }

export function webLinkStub(input: unknown): unknown {
  if (!input || typeof input !== "object") return deny();
  const request = input as Record<string, unknown>;
  const now = Date.now();
  for (const [id, value] of pending) if (value.expiresAt <= now) pending.delete(id);
  for (const [id, expires] of used) if (expires <= now) used.delete(id);
  switch (request.op) {
    case "read": return preference();
    case "save": {
      const current = preference();
      if (request.target !== "ask" && request.target !== "system") return deny();
      if (current.revision !== request.expected) return { accepted: false, preference: current };
      const revision = current.revision.startsWith("choice:") ? Number(current.revision.slice(7)) + 1 : 1;
      if (!Number.isSafeInteger(revision)) return deny();
      localStorage.setItem(KEY, JSON.stringify({ target: request.target, revision }));
      const saved = preference();
      void emitTo("*", "core://web-link-policy", null);
      return { accepted: true, preference: saved };
    }
    case "prepare": {
      const { href, target, source, requestId } = request;
      if (typeof href !== "string" || !validateWebUrl(href).ok ||
          typeof source !== "string" || !source || typeof requestId !== "string" || !requestId ||
          requestId.length > 128 || request.moduleId !== undefined ||
          source === "signed-module" || source === "mail") return deny();
      if (used.has(requestId) || pending.size >= 64 ||
          Array.from(pending.values()).some(row => row.requestId === requestId)) return stale();
      if (target !== "default" && target !== "system" && target !== "plugin") return deny();
      if (source === "browser-local" && target === "default") return deny();
      const saved = target === "default" ? effective() : undefined;
      const token = crypto.randomUUID().replaceAll("-", "");
      pending.set(token, { href, preference: saved, requestId, expiresAt: now + 120_000 });
      const offer: LinkOffer = { token, href, target: target === "default" ? saved!.target : target, warning: saved?.warning ?? false };
      return offer;
    }
    case "decide": {
      if (typeof request.token !== "string") return deny();
      const ticket = pending.get(request.token);
      if (!ticket) return stale();
      pending.delete(request.token);
      if (request.action === "cancel") return null;
      if (ticket.preference && JSON.stringify(ticket.preference) !== JSON.stringify(effective())) return stale();
      if (request.action === "system") recordExternalOpen(ticket.href);
      else if (request.action !== "copy" && request.action !== "manage") return deny();
      used.set(ticket.requestId, now + 1500);
      return { main: true };
    }
    default: return deny();
  }
}
