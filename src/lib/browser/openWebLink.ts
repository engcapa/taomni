/**
 * Unified dispatch for ordinary HTTP(S) web links (design §3.4, contract §6,
 * verification V-09).
 *
 * Callers only describe the frozen link and its source. This module:
 * - validates the complete absolute HTTP(S) URL (never turns text into a
 *   search, never opens file paths, mailto, anchors or app routes);
 * - resolves the default opening target from the committed browser preference
 *   (only `link_target`, cached and refreshed by `browser://preferences`);
 * - routes `internal` to `browser_request_open` and `system` to the existing
 *   `open_external_url` boundary, applying a one-time override when asked;
 * - keeps failures in place with a localised reason and explicit retry, never
 *   silently switching to the other outlet;
 * - suppresses duplicate dispatch from one gesture via `requestId` (or a short
 *   source+href window when the caller has no gesture id);
 * - builds the shared "open internal / open system / copy link" context-menu
 *   items and a small React hook that renders them through `ContextMenu`.
 *
 * Error text never includes URL parameters. `reason` is a redacted diagnostic
 * code/message safe for support output; callers may display the host name from
 * `webLinkHostLabel()` as safe context.
 */
import { useCallback, useRef } from "react";
import { useContextMenu, type MenuItem } from "../../components/ContextMenu";
import { useAppStore } from "../../stores/appStore";
import { writeText } from "../clipboard";
import { t as translate, type TranslateFn } from "../i18n";
import {
  browserLinkTargetRead,
  browserRequestOpen,
  listenBrowserPreferences,
  nextBrowserRequestId,
  type BrowserLinkTarget,
  type BrowserOpenResult,
} from "../ipc/browser";
import { openExternalUrl } from "../sftp";
import { applyBrowserOpenDisposition } from "./openBrowser";
import { displayHost, validateWebUrl, type AddressErrorReason } from "./url";

export type WebLinkTarget = "default" | "internal" | "system";
export type ResolvedWebLinkTarget = "internal" | "system";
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

export type OpenWebLinkResult = OpenWebLinkSuccess | OpenWebLinkFailure;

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
  /** Last confirmed preference, or the documented `internal` default. */
  target: BrowserLinkTarget;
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

/** Short window for callers that cannot supply a gesture id (double click). */
export const LINK_DEDUPE_WINDOW_MS = 300;
/** Same gesture id suppresses repeated click/keydown/menu dispatch. */
export const REQUEST_DEDUPE_WINDOW_MS = 1_500;

const MAX_REASON_LENGTH = 240;
const URL_IN_TEXT = /\b(?:https?|ftp|file|mailto|javascript|data|blob|tauri|taomni-[a-z-]+):[^\s"'<>]+/gi;

export const BROWSER_PREFERENCES_DOM_EVENT = "taomni:browser-preferences";

let cachedLinkTarget: BrowserLinkTarget | null = null;
let refreshInFlight: Promise<LinkTargetState> | null = null;
let preferenceListenerInstalled = false;
let preferenceGeneration = 0;
let preferenceDomListener: (() => void) | null = null;

interface DedupeEntry {
  promise: Promise<OpenWebLinkResult>;
  result?: OpenWebLinkResult;
  settled: boolean;
  timer?: ReturnType<typeof setTimeout>;
}

const dedupeEntries = new Map<string, DedupeEntry>();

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

function applyLinkTarget(value: unknown): BrowserLinkTarget | null {
  return value === "internal" || value === "system" ? value : null;
}

async function readLinkTargetState(): Promise<LinkTargetState> {
  try {
    const response = await browserLinkTargetRead();
    const target = applyLinkTarget(response?.linkTarget);
    if (!target) throw new Error("invalid link target response");
    cachedLinkTarget = target;
    return { target, confirmed: true, stale: false };
  } catch (error) {
    const fallback = cachedLinkTarget;
    return {
      target: fallback ?? "internal",
      confirmed: false,
      stale: fallback !== null,
      error: tr("links.preferencesFailed"),
      retryable: true,
    };
  }
}

async function refreshLinkTargetCache(): Promise<void> {
  try {
    const response = await browserLinkTargetRead();
    const target = applyLinkTarget(response?.linkTarget);
    // Keep the last confirmed value when a background refresh fails.
    if (target) cachedLinkTarget = target;
  } catch {
    // Preference events are advisory; the next open reads explicitly.
  }
}

function ensurePreferenceSubscription(): void {
  if (typeof window === "undefined") return;
  const generation = preferenceGeneration;
  // The main window listens to the Tauri event directly; shells that forward it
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
    const pending: Promise<() => void> = listenBrowserPreferences(() => {
      if (generation === preferenceGeneration) void refreshLinkTargetCache();
    });
    void pending
      .then((unlisten) => {
        if (generation !== preferenceGeneration) {
          try { unlisten(); } catch { /* stale listener */ }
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
export function getCachedLinkTarget(): BrowserLinkTarget | null {
  return cachedLinkTarget;
}

/** Sync default for menus/labels: cached value or the documented `internal` default. */
export function getDefaultLinkTarget(): BrowserLinkTarget {
  return cachedLinkTarget ?? "internal";
}

/** Start a background read once so menus can mark the current default accurately. */
export function primeWebLinkTarget(): void {
  if (cachedLinkTarget !== null || refreshInFlight !== null) return;
  void refreshDefaultLinkTarget();
}

/**
 * Read the committed opening preference. Never rejects: a failed read keeps the
 * last confirmed value (`stale: true`) and otherwise reports the documented
 * default with `confirmed: false`, so callers can retry without guessing.
 */
export function refreshDefaultLinkTarget(): Promise<LinkTargetState> {
  ensurePreferenceSubscription();
  if (!refreshInFlight) {
    refreshInFlight = readLinkTargetState().finally(() => { refreshInFlight = null; });
  }
  return refreshInFlight;
}

/** Resolve a request target: explicit override first, otherwise the preference. */
export async function resolveWebLinkTarget(target?: WebLinkTarget): Promise<{
  target: ResolvedWebLinkTarget;
  state?: LinkTargetState;
}> {
  if (target === "internal" || target === "system") return { target };
  const state = await refreshDefaultLinkTarget();
  return { target: state.target, state };
}

/** Clear cached preference, listener, in-flight read and gesture dedupe (tests). */
export function resetWebLinkState(): void {
  preferenceGeneration += 1;
  preferenceListenerInstalled = false;
  if (preferenceDomListener && typeof window !== "undefined") {
    window.removeEventListener(BROWSER_PREFERENCES_DOM_EVENT, preferenceDomListener);
  }
  preferenceDomListener = null;
  cachedLinkTarget = null;
  refreshInFlight = null;
  for (const entry of dedupeEntries.values()) {
    if (entry.timer) clearTimeout(entry.timer);
  }
  dedupeEntries.clear();
}

// ── Duplicate suppression ────────────────────────────────────────────────────

async function runDeduped(
  key: string,
  windowMs: number,
  execute: () => Promise<OpenWebLinkResult>,
): Promise<OpenWebLinkResult> {
  const existing = dedupeEntries.get(key);
  if (existing) {
    const shared = existing.settled ? existing.result : await existing.promise;
    if (shared) return { ...shared, deduplicated: true };
  }
  const entry = { settled: false } as DedupeEntry;
  const promise = execute()
    .then((result) => {
      entry.result = result;
      entry.settled = true;
      if (result.ok) {
        entry.timer = setTimeout(() => {
          if (dedupeEntries.get(key) === entry) dedupeEntries.delete(key);
        }, windowMs);
      } else if (dedupeEntries.get(key) === entry) {
        // A failed gesture stays retryable immediately (same requestId or new).
        dedupeEntries.delete(key);
      }
      return result;
    })
    .catch((error: unknown) => {
      if (dedupeEntries.get(key) === entry) dedupeEntries.delete(key);
      const failure: OpenWebLinkFailure = {
        ok: false,
        error: tr("links.openFailed"),
        code: "internal-failed",
        retryable: true,
        reason: redactWebLinkReason(error),
      };
      entry.result = failure;
      entry.settled = true;
      return failure;
    });
  entry.promise = promise;
  dedupeEntries.set(key, entry);
  return promise;
}

function dedupeKeyFor(request: OpenWebLinkRequest, href: string): { key: string; windowMs: number } {
  const supplied = typeof request.requestId === "string" ? request.requestId.trim() : "";
  if (supplied) return { key: `id:${supplied}`, windowMs: REQUEST_DEDUPE_WINDOW_MS };
  const source = typeof request.source === "string" ? request.source : "";
  // An explicit target is a distinct intent (for example a menu choice), so it
  // is part of the fallback key; repeated plain clicks share the default key.
  const target = request.target === "internal" || request.target === "system" ? request.target : "default";
  return { key: JSON.stringify([request.moduleId, source, target, href]), windowMs: LINK_DEDUPE_WINDOW_MS };
}

// ── Dispatch ─────────────────────────────────────────────────────────────────

type DispatchArgs = OpenWebLinkRequest & { requestId: string };

async function dispatchInternal(args: DispatchArgs): Promise<OpenWebLinkResult> {
  try {
    const request = {
      requestId: args.requestId,
      source: args.source,
      resource: { kind: "web" as const, url: args.href },
    };
    const result = args.moduleId
      ? await browserRequestOpen(request, { moduleId: args.moduleId })
      : await browserRequestOpen(request);
    applyBrowserOpenDisposition(result);
    return { ok: true, target: "internal", result, requestId: args.requestId };
  } catch (error) {
    const browserError = readBrowserError(error);
    return {
      ok: false,
      error: tr("links.internalFailed"),
      code: "internal-failed",
      retryable: browserError.retryable,
      target: "internal",
      requestId: args.requestId,
      reason: browserError.reason,
    };
  }
}

async function dispatchSystem(args: DispatchArgs): Promise<OpenWebLinkResult> {
  try {
    await openExternalUrl(args.href);
    return { ok: true, target: "system", requestId: args.requestId };
  } catch (error) {
    return {
      ok: false,
      error: tr("links.systemFailed"),
      code: "system-failed",
      retryable: true,
      target: "system",
      requestId: args.requestId,
      reason: redactWebLinkReason(error) || "system-open-failed",
    };
  }
}

function readBrowserError(error: unknown): { retryable: boolean; reason: string } {
  if (error && typeof error === "object" && "code" in error && "retryable" in error) {
    const candidate = error as { code?: unknown; retryable?: unknown; detailId?: unknown };
    if (typeof candidate.code === "string") {
      return {
        retryable: typeof candidate.retryable === "boolean" ? candidate.retryable : true,
        reason: typeof candidate.detailId === "string" && candidate.detailId && !/[:/]/.test(candidate.detailId)
          ? `${candidate.code}:${candidate.detailId}`
          : candidate.code,
      };
    }
  }
  return { retryable: true, reason: redactWebLinkReason(error) || "internal-open-failed" };
}

async function executeOpen(args: DispatchArgs): Promise<OpenWebLinkResult> {
  let target: ResolvedWebLinkTarget;
  if (args.target === "internal" || args.target === "system") {
    target = args.target;
  } else {
    const state = await refreshDefaultLinkTarget();
    if (!state.confirmed && !state.stale) {
      // No confirmed preference and no cached value: fail in place rather than
      // silently choosing a different outlet than the user committed.
      return {
        ok: false,
        error: state.error ?? tr("links.preferencesFailed"),
        code: "preferences-failed",
        retryable: state.retryable ?? true,
        requestId: args.requestId,
        reason: "preferences-unavailable",
      };
    }
    target = state.target;
  }
  return target === "internal" ? dispatchInternal(args) : dispatchSystem(args);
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
  const requestId = suppliedId || nextBrowserRequestId("web-link");
  const source = typeof request.source === "string" && request.source ? request.source : "workspace";
  const { key, windowMs } = dedupeKeyFor(request, validated.href);
  return runDeduped(key, windowMs, () =>
    executeOpen({ href: validated.href, source, target: request.target, requestId, moduleId: request.moduleId }),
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
  defaultTarget: BrowserLinkTarget;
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
 * "Open in built-in browser" (marked default when applicable), "Open in system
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
    : nextBrowserRequestId("web-link");
  const sourceValid = () => (args.isValid ? args.isValid() : true);

  const dispatch = (target: ResolvedWebLinkTarget) => {
    if (!sourceValid()) {
      args.onError?.(sourceChangedFailure(target, requestId, translateFn));
      return;
    }
    void openWebLink({ href: args.href, source: args.source, target, requestId }).then((result) => {
      if (result.deduplicated) return;
      if (result.ok) args.onOpen?.(result);
      else args.onError?.(result);
    });
  };

  const internalDefault = args.defaultTarget === "internal";
  const items: MenuItem[] = [
    {
      label: tr("links.openInternal", translateFn),
      testId: WEB_LINK_MENU_TEST_IDS.openInternal,
      role: "menuitemradio",
      checked: internalDefault,
      detail: internalDefault ? tr("links.default", translateFn) : undefined,
      title: internalDefault ? tr("links.defaultInternal", translateFn) : undefined,
      onClick: () => dispatch("internal"),
    },
    {
      label: tr("links.openSystem", translateFn),
      testId: WEB_LINK_MENU_TEST_IDS.openSystem,
      role: "menuitemradio",
      checked: !internalDefault,
      detail: !internalDefault ? tr("links.default", translateFn) : undefined,
      // External opens use the system browser's own network and sign-in state.
      title: internalDefault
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
  defaultTarget?: BrowserLinkTarget;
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
// the target cache before the next menu opens. Tauri's `browser://preferences`
// listener is attached lazily by the first read/menu open.
attachDomPreferenceListener();
