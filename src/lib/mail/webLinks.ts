/**
 * Mail web-link host boundary (design §3.4, contract §6).
 *
 * The Mail renderer is an independently built, signed bundle: it cannot import
 * the application's `openWebLink` implementation. It receives a deliberately
 * narrow callback through the renderer host (`__taomniMailRendererHost.webLinks`):
 * open one validated HTTP(S) link with the current default or a one-time target,
 * and report the current default target for menu labels. Only a user click or
 * explicit menu activation calls it; loading a message body or remote images
 * never does.
 *
 * Published Mail packages built before this boundary keep their direct external
 * behaviour. A new renderer running on an older host (no `webLinks` service)
 * falls back to the previous system-browser behaviour, so mixed old/new
 * installations remain compatible.
 */
import {
  copyWebLink,
  getDefaultLinkTarget,
  openWebLink,
} from "../browser/openWebLink";

export type MailWebLinkTarget = "default" | "internal" | "system";
export type MailWebLinkSource = "mail" | string;

export interface MailWebLinkResult {
  ok: boolean;
  target?: "internal" | "system";
  error?: string;
  code?: string;
  retryable?: boolean;
  deduplicated?: boolean;
}

export interface MailWebLinkCopyResult {
  ok: boolean;
  error?: string;
}

/** Restricted service exposed by the host; never exposes history/proxy/etc. */
export interface MailWebLinkHostService {
  openMailWebLink: (
    href: string,
    source?: MailWebLinkSource,
    target?: MailWebLinkTarget,
    requestId?: string,
  ) => Promise<MailWebLinkResult>;
  getMailWebLinkDefaultTarget: () => "internal" | "system";
  isMailWebLinkHostAvailable: () => boolean;
  copyMailWebLink?: (href: string) => Promise<MailWebLinkCopyResult>;
}

export const MAIL_WEB_LINK_TEST_IDS = {
  openInternal: "context-menu-item-web-open-internal",
  openSystem: "context-menu-item-web-open-system",
  copyLink: "context-menu-item-web-copy-link",
} as const;

export const MAIL_WEB_LINK_INVALID_ERROR = "This link is not a valid web address.";
export const MAIL_WEB_LINK_SYSTEM_ERROR = "Could not open the link in the system browser.";

function hostWebLinks(): MailWebLinkHostService | undefined {
  const host = (globalThis as {
    __taomniMailRendererHost?: { webLinks?: MailWebLinkHostService };
  }).__taomniMailRendererHost;
  return host?.webLinks;
}

function isHttpWebLink(href: string): boolean {
  return /^https?:\/\//i.test(href.trim());
}

/** Previous Mail behaviour: hand the URL to the system browser (plugin-shell). */
async function openInSystemBrowser(href: string): Promise<MailWebLinkResult> {
  const trimmed = typeof href === "string" ? href.trim() : "";
  if (!isHttpWebLink(trimmed)) {
    return { ok: false, error: MAIL_WEB_LINK_INVALID_ERROR, code: "invalid-url", retryable: false };
  }
  try {
    const { open } = await import("@tauri-apps/plugin-shell");
    await open(trimmed);
    return { ok: true, target: "system" };
  } catch {
    return { ok: false, target: "system", error: MAIL_WEB_LINK_SYSTEM_ERROR, code: "system-failed", retryable: true };
  }
}

// ── Renderer-facing API (replaced by the host service in the signed build) ──

/**
 * Open a mail web link. Prefers the host callback; when an older host has no
 * `webLinks` service, keeps the previous external-browser behaviour. A present
 * callback that fails is reported as a failure and never silently rerouted.
 */
export async function openMailWebLink(
  href: string,
  source: MailWebLinkSource = "mail",
  target: MailWebLinkTarget = "default",
  requestId?: string,
): Promise<MailWebLinkResult> {
  const service = hostWebLinks();
  if (service && typeof service.openMailWebLink === "function") {
    try {
      return await service.openMailWebLink(href, source, target, requestId);
    } catch {
      return { ok: false, error: "Could not open the link.", code: "open-failed", retryable: true };
    }
  }
  return openInSystemBrowser(href);
}

/** Default target for menu labels; old hosts have no preference boundary → system. */
export function getMailWebLinkDefaultTarget(): "internal" | "system" {
  const service = hostWebLinks();
  if (!service || typeof service.getMailWebLinkDefaultTarget !== "function") return "system";
  try {
    return service.getMailWebLinkDefaultTarget() === "internal" ? "internal" : "system";
  } catch {
    return "system";
  }
}

/** Whether the host can open links in the built-in browser (one-time override). */
export function isMailWebLinkHostAvailable(): boolean {
  const service = hostWebLinks();
  if (!service) return false;
  if (typeof service.isMailWebLinkHostAvailable === "function") {
    try {
      return service.isMailWebLinkHostAvailable();
    } catch {
      return false;
    }
  }
  return typeof service.openMailWebLink === "function";
}

export async function copyMailWebLink(href: string): Promise<MailWebLinkCopyResult> {
  const service = hostWebLinks();
  if (service && typeof service.copyMailWebLink === "function") {
    try {
      return await service.copyMailWebLink(href);
    } catch {
      return { ok: false, error: "Could not copy the link." };
    }
  }
  const copied = await copyWebLink(href);
  return copied.ok ? { ok: true } : { ok: false, error: copied.error };
}

// ── Host-side implementations exposed through rendererHost.webLinks ─────────

/** Host callback: route a user-activated mail link through the unified dispatcher. */
export async function openMailWebLinkViaHost(
  href: string,
  source: MailWebLinkSource = "mail",
  target: MailWebLinkTarget = "default",
  requestId?: string,
): Promise<MailWebLinkResult> {
  const result = await openWebLink({
    href,
    source: source || "mail",
    moduleId: "taomni-plugin-mail",
    target,
    requestId,
  });
  if (result.ok) {
    return {
      ok: true,
      target: result.target,
      ...(result.deduplicated ? { deduplicated: true } : {}),
    };
  }
  return {
    ok: false,
    error: result.error,
    code: result.code,
    retryable: result.retryable,
    ...(result.target ? { target: result.target } : {}),
    ...(result.deduplicated ? { deduplicated: true } : {}),
  };
}

/** Host callback: current committed target for mail link menu labels. */
export function getMailWebLinkDefaultTargetViaHost(): "internal" | "system" {
  return getDefaultLinkTarget();
}

export function isMailWebLinkHostAvailableViaHost(): boolean {
  return true;
}

export async function copyMailWebLinkViaHost(href: string): Promise<MailWebLinkCopyResult> {
  const copied = await copyWebLink(href);
  return copied.ok ? { ok: true } : { ok: false, error: copied.error };
}
