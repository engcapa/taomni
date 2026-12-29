/** Core-owned ordinary HTTP(S) link dispatch. The historical import path
 * stays stable for existing callers. The browser engine is never invoked.
 * Default requests are prepared and consumed by the same native WebView.
 * Context menus freeze their URL and retain the original source guard.
 */
import { useCallback, useRef } from "react";
import { useContextMenu, type MenuItem } from "../../components/ContextMenu";
import { useAppStore } from "../../stores/appStore";
import { writeText } from "../clipboard";
import { LinkGestures } from "../webLinks/gestures";
export { LINK_DEDUPE_WINDOW_MS, REQUEST_DEDUPE_WINDOW_MS } from "../webLinks/gestures";
import { t as translate, type TranslateFn } from "../i18n";
import { webLinkAppDialog } from "../appDialogs";
import { openSettingsSection } from "../settingsNavigation";
import { captureLinkWindow } from "../webLinks/window";
import { decideWebLink, listenWebLinkPreference, prepareWebLink, readWebLinkPreference, type LinkPreference } from "../webLinks/client";
import type { BrowserOpenResult } from "../ipc/browser";
import { displayHost, validateWebUrl, type AddressErrorReason } from "./url";

export type WebLinkTarget = "default" | "internal" | "plugin" | "system";
export type ResolvedWebLinkTarget = LinkPreference | "internal";
export type WebLinkSource =
  | "workspace"
  | "markdown"
  | "terminal"
  | "notepad"
  | "settings"
  | "reference"
  | "mail"
  | "browser-local"
  | "explorer"
  | "legacy-browser-session"
  | string;

export type WebLinkErrorCode =
  | "invalid-url"
  | "preferences-failed"
  | "internal-failed"
  | "system-failed"
  | "source-changed"
  | "copy-failed";

export interface OpenWebLinkRequest {
  /** Raw link target; must be a complete absolute HTTP(S) URL. */
  href: string;
  /** Origin surface, used for logging/QA and dedupe isolation. */
  source: WebLinkSource;
  /** Host-supplied registration ID. Core verifies the caller and enabled manifest. */
  moduleId?: string;
  /** Omit or `"default"` to follow the preference; explicit values override once. */
  target?: WebLinkTarget;
  /** Gesture id shared by click/keyboard/menu handlers for duplicate suppression. */
  requestId?: string;
  /** Rechecked after every asynchronous decision. */
  isValid?: () => boolean;
  signal?: AbortSignal;
}

export interface OpenWebLinkSuccess {
  ok: true;
  target: ResolvedWebLinkTarget;
  requestId: string;
  result?: BrowserOpenResult;
  /** True when this call was suppressed as a repeat of the same gesture. */
  deduplicated?: boolean;
}

export interface OpenWebLinkFailure {
  ok: false;
  /** Localised failure text; never contains the URL or its parameters. */
  error: string;
  code: WebLinkErrorCode;
  retryable: boolean;
  target?: ResolvedWebLinkTarget;
  requestId?: string;
  /** Redacted diagnostic code/message (never the raw URL). */
  reason?: string;
  deduplicated?: boolean;
}

/** An explicit cancellation, clipboard copy or module-store visit is not
 * a successful handoff and must never make a bookmark recent. */
export interface OpenWebLinkHandled {
  ok: true;
  handled: "copy" | "manage" | "cancel";
  requestId: string;
  deduplicated?: boolean;
  result?: never;
  target?: never;
}

export type OpenWebLinkResult = OpenWebLinkSuccess | OpenWebLinkFailure | OpenWebLinkHandled;

export interface CopyWebLinkSuccess {
  ok: true;
}

export interface CopyWebLinkFailure {
  ok: false;
  error: string;
  code: WebLinkErrorCode;
  retryable: boolean;
  reason?: string;
}

export type CopyWebLinkResult = CopyWebLinkSuccess | CopyWebLinkFailure;

export interface LinkTargetState {
  /** Last confirmed preference, or ask if the read failed. */
  target: LinkPreference;
  /** False when the read failed and `target` is a cached/default value. */
  confirmed: boolean;
  /** True when `target` is the last confirmed value kept after a failed read. */
  stale: boolean;
  error?: string;
  retryable?: boolean;
}

export interface ValidatedWebLink {
  ok: true;
  /** Canonical absolute URL (whitespace trimmed, normalized by URL). */
  href: string;
  url: URL;
}

export interface InvalidWebLink {
  ok: false;
  reason: AddressErrorReason;
  error: string;
}

export type WebLinkValidation = ValidatedWebLink | InvalidWebLink;

const MAX_REASON_LENGTH = 240;
const URL_IN_TEXT = /\b(?:https?|ftp|file|mailto|javascript|data|blob|tauri|taomni-[a-z-]+):[^\s"'<>]+/gi;

function nextRequestId(): string {
  return `web-link-${crypto.randomUUID()}`;
}

export const BROWSER_PREFERENCES_DOM_EVENT = "taomni:browser-preferences";

let cachedLinkTarget: LinkPreference | null = null;
let refreshInFlight: Promise<LinkTargetState> | null = null;
let preferenceListenerInstalled = false;
let preferenceGeneration = 0;
let preferenceDomListener: (() => void) | null = null;

const gestures = new LinkGestures<OpenWebLinkResult>();
let targetEpoch = 0;
let stopListening: (() => void) | undefined;

function tr(key: string, translateFn?: TranslateFn): string {
  return (translateFn ?? translate)(key);
}

/** Remove control characters and URL/parameter text from diagnostic reasons. */
export function redactWebLinkReason(value: unknown): string {
  const raw = value instanceof Error ? value.message : typeof value === "string" ? value : String(value ?? "");
  return raw
    .replace(/[\u0000-\u001f\u007f]+/g, " ")
    .replace(URL_IN_TEXT, "[url]")
    .replace(/\s+/g, " ")
    .trim()
    .slice(0, MAX_REASON_LENGTH);
}

/**
 * Validate a complete absolute HTTP(S) link. Credentials, control characters,
 * reserved app/metadata addresses, file paths, anchors and every non-HTTP(S)
 * scheme are rejected; invalid input is never converted into a search.
 */
export function validateWebLinkHref(raw: string): WebLinkValidation {
  const checked = validateWebUrl(typeof raw === "string" ? raw : "");
  if (!checked.ok) return { ok: false, reason: checked.reason, error: tr("links.invalidUrl") };
  return { ok: true, href: checked.url.href, url: checked.url };
}

/** True only for a complete, valid absolute HTTP(S) web link. */
export function isWebLinkHref(raw: string): boolean {
  return validateWebLinkHref(raw).ok;
}

/** True for `mailto:` links, which keep their own external/composer path. */
export function isMailtoHref(raw: string): boolean {
  return /^mailto:/i.test(raw.trim());
}

/** Safe context for error/status text: the host name only, never path/query. */
export function webLinkHostLabel(raw: string): string {
  const checked = validateWebURLLike(raw);
  return checked ? displayHost(checked) : "";
}

function validateWebURLLike(raw: string): string | null {
  const validated = validateWebLinkHref(raw);
  return validated.ok ? validated.href : null;
}

// ── Default link target (cached, refreshed by preference events) ─────────────

async function readLinkTargetState(epoch: number): Promise<LinkTargetState> {
  try {
    const response = await readWebLinkPreference();
    if (epoch !== targetEpoch) throw new Error("LINK_STALE");
    cachedLinkTarget = response.target;
    return { target: response.target, confirmed: !response.warning, stale: false,
      ...(response.warning ? { error: tr("webLinks.warning") } : {}) };
  } catch {
    if (epoch === targetEpoch) cachedLinkTarget = null;
    return { target: "ask", confirmed: false, stale: false, error: tr("webLinks.warning"), retryable: true };
  }
}

function refreshLinkTargetCache(): void {
  // Retire the previous read immediately. Its completion cannot update the
  // cache, clear a newer promise, or dispatch to the previous destination.
  targetEpoch += 1;
  refreshInFlight = null;
  for (const [controller, followsPreference] of inFlight) {
    if (followsPreference) controller.abort();
  }
  void readCurrentTarget();
}

function readCurrentTarget(): Promise<LinkTargetState> {
  if (!refreshInFlight) {
    const pending = readLinkTargetState(targetEpoch).finally(() => {
      if (refreshInFlight === pending) refreshInFlight = null;
    });
    refreshInFlight = pending;
  }
  return refreshInFlight;
}

function ensurePreferenceSubscription(): void {
  if (typeof window === "undefined") return;
  const generation = preferenceGeneration;
  // The main window listens to the Core event. Legacy shells that forward it
  // as a window event (detached browser window / preview) are covered too.
  if (!preferenceDomListener) {
    preferenceDomListener = () => {
      if (generation === preferenceGeneration) void refreshLinkTargetCache();
    };
    window.addEventListener(BROWSER_PREFERENCES_DOM_EVENT, preferenceDomListener);
  }
  if (preferenceListenerInstalled) return;
  preferenceListenerInstalled = true;
  try {
    const pending: Promise<() => void> = listenWebLinkPreference(() => {
      if (generation === preferenceGeneration) void refreshLinkTargetCache();
    });
    void pending
      .then((unlisten) => {
        if (generation !== preferenceGeneration) {
          try { unlisten(); } catch { /* stale listener */ }
        } else {
          stopListening = unlisten;
        }
      })
      .catch(() => {
        // Keep the DOM-event listener active and allow a later open to retry
        // attaching the Tauri listener.
        if (generation === preferenceGeneration) preferenceListenerInstalled = false;
      });
  } catch {
    if (generation === preferenceGeneration) preferenceListenerInstalled = false;
  }
}

/**
 * A forwarded preference event (`taomni:browser-preferences`) already updates
 * the cache even before the first link open; attach this cheap DOM listener at
 * module load so a settings change is reflected by the next menu without an
 * eager backend read on every mounted surface.
 */
function attachDomPreferenceListener(): void {
  if (typeof window === "undefined" || preferenceDomListener) return;
  const generation = preferenceGeneration;
  preferenceDomListener = () => {
    if (generation === preferenceGeneration) void refreshLinkTargetCache();
  };
  window.addEventListener(BROWSER_PREFERENCES_DOM_EVENT, preferenceDomListener);
}

/** Last confirmed preference target when known; `null` before the first read. */
export function getCachedLinkTarget(): LinkPreference | null {
  return cachedLinkTarget;
}

/** Sync default for menus/labels: cached value or the safe ask default. */
export function getDefaultLinkTarget(): LinkPreference {
  return cachedLinkTarget ?? "ask";
}

/** Start a background read once so menus can mark the current default accurately. */
export function primeWebLinkTarget(): void {
  if (cachedLinkTarget !== null || refreshInFlight !== null) return;
  void refreshDefaultLinkTarget();
}

/**
 * Read the committed opening preference. Failed reads always require a decision.
 */
export function refreshDefaultLinkTarget(): Promise<LinkTargetState> {
  ensurePreferenceSubscription();
  return readCurrentTarget();
}

/** Resolve a request target: explicit override first, otherwise the preference. */
export async function resolveWebLinkTarget(target?: WebLinkTarget): Promise<{
  target: ResolvedWebLinkTarget;
  state?: LinkTargetState;
}> {
  if (target === "internal" || target === "plugin") return { target: "plugin" };
  if (target === "system") return { target };
  const state = await refreshDefaultLinkTarget();
  return { target: state.target, state };
}

/** Clear cached preference, listener, in-flight read and gesture dedupe (tests). */
export function resetWebLinkState(): void {
  preferenceGeneration += 1;
  targetEpoch += 1;
  try { stopListening?.(); } catch { /* window already closed */ }
  stopListening = undefined;
  preferenceListenerInstalled = false;
  if (preferenceDomListener && typeof window !== "undefined") {
    window.removeEventListener(BROWSER_PREFERENCES_DOM_EVENT, preferenceDomListener);
  }
  preferenceDomListener = null;
  cachedLinkTarget = null;
  refreshInFlight = null;
  for (const operation of inFlight.keys()) operation.abort();
  inFlight.clear();
  gestures.clear();
}

function changedIntent(requestId: string): OpenWebLinkFailure {
  return {
    ok: false, code: "source-changed", retryable: false,
    error: tr("links.sourceChanged"), requestId,
  };
}

type DispatchArgs = OpenWebLinkRequest & { requestId: string };
const inFlight = new Map<AbortController, boolean>();

function ended(requestId: string, handled: "cancel" | "copy" | "manage"): OpenWebLinkHandled {
  return { ok: true, handled, requestId };
}

async function executeOpen(args: DispatchArgs): Promise<OpenWebLinkResult> {
  const target = args.target === "internal" || args.target === "plugin" ? "plugin"
    : args.target === "system" ? "system" : "default";
  const epoch = targetEpoch;
  const owner = captureLinkWindow();
  const controller = new AbortController();
  const abort = () => controller.abort();
  const valid = () => !args.signal?.aborted && !controller.signal.aborted && owner.current() && args.isValid?.() !== false &&
    (target !== "default" || epoch === targetEpoch);
  const expires = Date.now() + 115_000;
  let token: string | undefined;
  inFlight.set(controller, target === "default");
  args.signal?.addEventListener("abort", abort, { once: true });
  owner.lifetime?.addEventListener("abort", abort, { once: true });
  owner.document.defaultView?.addEventListener("pagehide", abort, { once: true });
  try {
    if (!valid()) return changedIntent(args.requestId);
    if (target === "default") ensurePreferenceSubscription();
    const offer = await prepareWebLink({
      href: args.href, source: args.source, requestId: args.requestId, target, moduleId: args.moduleId,
    });
    token = offer.token;
    if (!valid()) return changedIntent(args.requestId);
    if (target === "default") cachedLinkTarget = offer.target;
    const action = offer.target === "system" && !offer.warning ? "system" : await webLinkAppDialog({
      href: offer.href, origin: owner.document, pluginUnavailable: offer.target === "plugin",
      warning: offer.warning, signal: controller.signal, expires,
    });
    if (action === "cancel") return ended(args.requestId, "cancel");
    if (!valid() || Date.now() >= expires) return changedIntent(args.requestId);
    const issued = token;
    token = undefined;
    const receipt = await decideWebLink(issued, action);
    if (action === "system") return { ok: true, target: "system", requestId: args.requestId };
    if (!valid()) return changedIntent(args.requestId);
    if (action === "manage") {
      if (receipt.main) openSettingsSection("module-store");
      return ended(args.requestId, "manage");
    }
    const copied = await copyWebLink(offer.href);
    if (!copied.ok) return { ...copied, requestId: args.requestId };
    if (valid()) useAppStore.getState().setStatusMessage(tr("links.copied"));
    return ended(args.requestId, "copy");
  } catch (error) {
    const code = error instanceof Error ? error.message : String(error);
    if (code === "LINK_STALE" || code === "LINK_DENIED") return changedIntent(args.requestId);
    const failedSystem = code === "LINK_SYSTEM_FAILED";
    return {
      ok: false, code: failedSystem ? "system-failed" : "preferences-failed",
      error: tr(failedSystem ? "links.systemFailed" : "webLinks.failed"),
      retryable: true, requestId: args.requestId,
      ...(failedSystem ? { target: "system" as const } : {}),
      reason: failedSystem ? "system-open-failed" : "link-service-unavailable",
    };
  } finally {
    inFlight.delete(controller);
    args.signal?.removeEventListener("abort", abort);
    owner.lifetime?.removeEventListener("abort", abort);
    owner.document.defaultView?.removeEventListener("pagehide", abort);
    if (token) await decideWebLink(token, "cancel").catch(() => undefined);
  }
}

/**
 * Open one ordinary HTTP(S) web link. Never throws and never falls back to a
 * different outlet on failure. Call again (same requestId after failure, or a
 * fresh one) to retry explicitly.
 */
export async function openWebLink(request: OpenWebLinkRequest): Promise<OpenWebLinkResult> {
  const hrefInput = typeof request?.href === "string" ? request.href : "";
  const validated = validateWebLinkHref(hrefInput);
  if (!validated.ok) {
    const suppliedId = typeof request?.requestId === "string" ? request.requestId.trim() : "";
    return {
      ok: false,
      error: validated.error,
      code: "invalid-url",
      retryable: false,
      requestId: suppliedId || undefined,
      reason: validated.reason,
    };
  }
  const suppliedId = typeof request.requestId === "string" ? request.requestId.trim() : "";
  const requestId = suppliedId || nextRequestId();
  const source = typeof request.source === "string" && request.source ? request.source : "workspace";
  const args = {
    href: validated.href, source, target: request.target, requestId,
    moduleId: request.moduleId, isValid: request.isValid, signal: request.signal,
  };
  return gestures.run(
    args, suppliedId, () => executeOpen(args), () => changedIntent(requestId),
    (error) => ({
      ok: false, code: "internal-failed", retryable: true,
      error: tr("links.openFailed"), reason: redactWebLinkReason(error), requestId,
    }),
  );
}

// ── Copy link ────────────────────────────────────────────────────────────────

/** Copy the frozen link to the clipboard; failures stay retryable with a reason. */
export async function copyWebLink(href: string): Promise<CopyWebLinkResult> {
  const text = typeof href === "string" ? href.trim() : "";
  if (!text) {
    return { ok: false, error: tr("links.copyFailed"), code: "copy-failed", retryable: false };
  }
  const clipboard = typeof navigator !== "undefined" ? navigator.clipboard : undefined;
  if (clipboard && typeof clipboard.writeText === "function") {
    try {
      await clipboard.writeText(text);
      return { ok: true };
    } catch {
      // Fall through to the shared native clipboard helper.
    }
  }
  try {
    await writeText(text);
    return { ok: true };
  } catch (error) {
    return {
      ok: false,
      error: tr("links.copyFailed"),
      code: "copy-failed",
      retryable: true,
      reason: redactWebLinkReason(error) || "clipboard-unavailable",
    };
  }
}

// ── Context-menu construction ────────────────────────────────────────────────

export interface BuildWebLinkMenuItemsArgs {
  href: string;
  source: WebLinkSource;
  defaultTarget: ResolvedWebLinkTarget;
  /** Frozen gesture id shared by every item (defaults to a fresh id). */
  requestId?: string;
  /** Optional extra check performed when an item is activated. */
  isValid?: () => boolean;
  onOpen?: (result: OpenWebLinkSuccess) => void;
  onError?: (failure: OpenWebLinkFailure) => void;
  onCopied?: () => void;
  onCopyError?: (message: string) => void;
  extraItems?: MenuItem[];
  translate?: TranslateFn;
}

export const WEB_LINK_MENU_TEST_IDS = {
  openInternal: "context-menu-item-web-open-internal",
  openSystem: "context-menu-item-web-open-system",
  copyLink: "context-menu-item-web-copy-link",
} as const;

function sourceChangedFailure(
  target: ResolvedWebLinkTarget,
  requestId: string,
  translateFn?: TranslateFn,
): OpenWebLinkFailure {
  return {
    ok: false,
    error: tr("links.sourceChanged", translateFn),
    code: "source-changed",
    retryable: false,
    target,
    requestId,
  };
}

/**
 * Build the shared link menu rows for the existing `ContextMenu`:
 * "Browser module options", "Open in system
 * browser", "Copy link", then any caller-owned `extraItems`.
 *
 * The href, source, target and gesture id are frozen when the menu opens. Each
 * open row overrides the preference for that single activation only. When
 * `isValid()` reports the source disappeared after the menu opened, the row
 * becomes a no-op (the caller's menu closes) and the current selection is
 * never substituted.
 */
export function buildWebLinkMenuItems(args: BuildWebLinkMenuItemsArgs): MenuItem[] {
  const translateFn = args.translate;
  const requestId = typeof args.requestId === "string" && args.requestId.trim()
    ? args.requestId.trim()
    : nextRequestId();
  const sourceValid = () => (args.isValid ? args.isValid() : true);

  const dispatch = (target: "internal" | "system") => {
    if (!sourceValid()) {
      args.onError?.(sourceChangedFailure(target, requestId, translateFn));
      return;
    }
    void openWebLink({ href: args.href, source: args.source, target, requestId, isValid: args.isValid }).then((result) => {
      if (result.deduplicated || "handled" in result) return;
      if (result.ok) args.onOpen?.(result);
      else args.onError?.(result);
    });
  };

  const internalDefault = args.defaultTarget === "plugin";
  const systemDefault = args.defaultTarget === "system";
  const items: MenuItem[] = [
    {
      label: tr("webLinks.pluginMenu", translateFn),
      testId: WEB_LINK_MENU_TEST_IDS.openInternal,
      role: "menuitemradio",
      checked: internalDefault,
      detail: internalDefault ? tr("links.default", translateFn) : undefined,
      title: tr("webLinks.unavailable", translateFn),
      onClick: () => dispatch("internal"),
    },
    {
      label: tr("links.openSystem", translateFn),
      testId: WEB_LINK_MENU_TEST_IDS.openSystem,
      role: "menuitemradio",
      checked: systemDefault,
      detail: systemDefault ? tr("links.default", translateFn) : undefined,
      // External opens use the system browser's own network and sign-in state.
      title: !systemDefault
        ? tr("links.systemNetworkHint", translateFn)
        : `${tr("links.defaultSystem", translateFn)} — ${tr("links.systemNetworkHint", translateFn)}`,
      onClick: () => dispatch("system"),
    },
    { label: "", separator: true },
    {
      label: tr("links.copyLink", translateFn),
      testId: WEB_LINK_MENU_TEST_IDS.copyLink,
      onClick: () => {
        if (!sourceValid()) {
          args.onError?.(sourceChangedFailure(internalDefault ? "internal" : "system", requestId, translateFn));
          return;
        }
        void copyWebLink(args.href).then((result) => {
          if (result.ok) args.onCopied?.();
          else if (args.onCopyError) args.onCopyError(result.error);
          else args.onError?.({ ok: false, error: result.error, code: "copy-failed", retryable: true, requestId });
        });
      },
    },
  ];
  if (args.extraItems && args.extraItems.length > 0) {
    items.push({ label: "", separator: true }, ...args.extraItems);
  }
  return items;
}

/** Nearest anchor target for DOM link surfaces. */
export function webLinkAnchorFromTarget(target: EventTarget | null): HTMLAnchorElement | null {
  if (typeof Element === "undefined" || !(target instanceof Element)) return null;
  return target.closest<HTMLAnchorElement>("a[href]");
}

/** Raw href of the nearest anchor target, if any. */
export function webLinkHrefFromTarget(target: EventTarget | null): string | null {
  return webLinkAnchorFromTarget(target)?.getAttribute("href") ?? null;
}

/** Anchor covered by the current DOM selection, optionally scoped to a root. */
export function webLinkAnchorFromSelection(doc: Document, root?: Element | null): HTMLAnchorElement | null {
  const selection = doc.getSelection();
  if (!selection || selection.rangeCount === 0) return null;
  const node = selection.focusNode ?? selection.anchorNode;
  if (!node) return null;
  const element = node.nodeType === 1 ? node as Element : node.parentElement;
  const anchor = element?.closest<HTMLAnchorElement>("a[href]") ?? null;
  if (!anchor) return null;
  return root && !root.contains(anchor) ? null : anchor;
}

/** True for the keyboard gestures that open a context menu (Shift+F10 / ContextMenu). */
export function isWebLinkMenuKeyEvent(event: {
  key: string;
  shiftKey?: boolean;
  ctrlKey?: boolean;
  metaKey?: boolean;
  altKey?: boolean;
  isComposing?: boolean;
}): boolean {
  if (event.isComposing || event.ctrlKey || event.metaKey || event.altKey) return false;
  return event.key === "ContextMenu" || (event.shiftKey === true && event.key === "F10");
}

/** Menu anchor point for keyboard-invoked menus (Shift+F10 / ContextMenu key). */
export function webLinkMenuPointForAnchor(anchor: Element): { x: number; y: number } {
  const rect = anchor.getBoundingClientRect();
  return {
    x: Math.round(rect.left + Math.min(12, Math.max(0, rect.width))),
    y: Math.round(rect.bottom),
  };
}

// ── React hook around ContextMenu ─────────────────────────────────────────────

export interface WebLinkMenuArgs {
  href: string;
  source: WebLinkSource;
  defaultTarget?: ResolvedWebLinkTarget;
  requestId?: string;
  isValid?: () => boolean;
  extraItems?: MenuItem[];
  onOpen?: (result: OpenWebLinkSuccess) => void;
  onError?: (failure: OpenWebLinkFailure) => void;
  onCopied?: () => void;
  translate?: TranslateFn;
}

export interface ShowWebLinkMenuArgs extends WebLinkMenuArgs {
  event: {
    clientX: number;
    clientY: number;
    preventDefault(): void;
    stopPropagation(): void;
  };
}

export interface WebLinkMenuOptions {
  /** Overrides the default app status-message reporting for failures/copy. */
  report?: (message: string) => void;
}

/**
 * Shared React wiring: `const menu = useWebLinkMenu();` then `menu.showWebLink({event, href, source})`
 * inside a contextmenu handler and `{menu.render}` where the menu should appear.
 */
export function useWebLinkMenu(options: WebLinkMenuOptions = {}) {
  const menu = useContextMenu();
  const reportRef = useRef(options.report);
  reportRef.current = options.report;

  const showWebLinkAt = useCallback((x: number, y: number, args: WebLinkMenuArgs) => {
    const report = (message: string) => {
      if (reportRef.current) reportRef.current(message);
      else useAppStore.getState().setStatusMessage(message);
    };
    const translateFn = args.translate;
    const defaultTarget = args.defaultTarget ?? getDefaultLinkTarget();
    void primeWebLinkTarget();
    const items = buildWebLinkMenuItems({
      href: args.href,
      source: args.source,
      defaultTarget,
      requestId: args.requestId,
      isValid: args.isValid,
      extraItems: args.extraItems,
      translate: translateFn,
      onOpen: args.onOpen,
      onError: (failure) => {
        if (args.onError) args.onError(failure);
        else if (failure.code !== "source-changed") report(failure.error);
      },
      onCopied: args.onCopied ?? (() => report(tr("links.copied", translateFn))),
      onCopyError: (message) => report(message),
    });
    menu.showAt(x, y, items);
  }, [menu]);

  const showWebLink = useCallback((args: ShowWebLinkMenuArgs) => {
    args.event.preventDefault();
    args.event.stopPropagation();
    showWebLinkAt(args.event.clientX, args.event.clientY, args);
  }, [showWebLinkAt]);

  return { ...menu, showWebLink, showWebLinkAt };
}

// Installed at load (no backend call): a settings preference broadcast updates
// the target cache before the next menu opens. Tauri's `core://web-link-policy`
// listener is attached lazily by the first read/menu open.
attachDomPreferenceListener();
