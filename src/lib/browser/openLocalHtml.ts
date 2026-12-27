/**
 * Single opening transaction for local HTML files (html-migration.md §1).
 *
 * Every in-app HTML entry (openFile, workspace direct-open, Explorer, recent
 * files, associations, Markdown export, recovery cards) calls this module.
 * It owns grant issuance, Core open routing, grant consumption and the stable
 * browser reference returned to callers. It never writes layout, history,
 * recent files or recoverable web lists; callers apply their own policies only
 * after `opened | reused`.
 */
import {
  browserLocalGrant, nextBrowserRequestId, toBrowserError, type BrowserError, type BrowserOpenDisposition, type BrowserTab,
} from "../ipc/browser";
import { openBrowserLocalGrant } from "./openBrowser";
import { ensureLegacyHtmlPreferencesMigrated } from "./localHtmlPreferences";
import { documentPathKey } from "../openFile/pathIdentity";
import { applyBrowserAction, useBrowserStore } from "../../stores/browserStore";

import { openLocalHtmlWithProvider, type LocalHtmlOpenSource, type OpenLocalHtmlRequest, type LocalHtmlFailure } from "../openFile/localHtml";
export type { LocalHtmlOpenSource, OpenLocalHtmlRequest } from "../openFile/localHtml";

export interface LocalHtmlOpenSuccess {
  kind: "opened" | "reused";
  tabId: string;
  /** Stable reference safe to return from `openFile`; never a workspace viewId. */
  reference: string;
  disposition?: BrowserOpenDisposition;
  path: string;
  source: LocalHtmlOpenSource;
}

export type LocalHtmlOpenOutcome =
  | LocalHtmlOpenSuccess
  | { kind: "stale" }
  | { kind: "cancelled" }
  | { kind: "failed"; code: string; detail: string; retryable: boolean; detailId?: string };

const LOCAL_TAB_WAIT_MS = 1200;

/** Human-readable, URL-free detail for the browser error codes local HTML can return. */
export function localHtmlErrorDetail(error: BrowserError | string): { detail: string; detailId?: string } {
  if (typeof error === "string") return { detail: error };
  const detailId = error.detailId;
  switch (error.code) {
    case "NOT_FOUND":
      return { detail: "The local file could not be found. It may have been moved, renamed or deleted.", detailId };
    case "UNSUPPORTED":
      return { detail: "Only .html and .htm files can be previewed as local HTML.", detailId };
    case "TOO_LARGE":
      return {
        detail: detailId === "too-many-previews"
          ? "Too many local previews are open. Close other browser tabs and try again."
          : "This local file is too large to preview.",
        detailId,
      };
    case "POLICY_DENIED":
      return { detail: "Access to this local file was denied by the local-file policy.", detailId };
    case "SOURCE_CHANGED":
      return { detail: "The file changed on disk. Reopen it to continue.", detailId };
    case "STALE_OWNER":
      return { detail: "The local file grant expired. Try opening the file again.", detailId };
    default:
      return { detail: error.message ?? "The local HTML file could not be opened.", detailId };
  }
}

function failureFrom(error: unknown, fallbackCode = "UNAVAILABLE"): LocalHtmlFailure {
  const browserError = toBrowserError(error, fallbackCode as BrowserError["code"]);
  const { detail, detailId } = localHtmlErrorDetail(browserError);
  return { kind: "failed", code: browserError.code, detail, retryable: browserError.retryable, detailId };
}

function findLocalTab(snapshot: { group?: { tabs?: BrowserTab[] } } | null | undefined, path: string, source?: string): BrowserTab | undefined {
  const key = documentPathKey(path);
  return (snapshot?.group?.tabs ?? []).find((tab) => tab.kind === "local" && tab.local
    && documentPathKey(tab.local.path) === key
    && (!source || !tab.local.source || tab.local.source === source));
}

/** Wait briefly for the target window's mounted store to publish the created tab. */
function waitForLocalTab(
  path: string,
  source: string,
  timeoutMs: number,
  stillCurrent?: () => boolean,
): Promise<string | undefined> {
  const immediate = findLocalTab(useBrowserStore.getState().snapshot, path, source);
  if (immediate) return Promise.resolve(immediate.id);
  if (timeoutMs <= 0) return Promise.resolve(undefined);
  return new Promise((resolve) => {
    let settled = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const finish = (tabId?: string) => {
      if (settled) return;
      settled = true;
      if (timer !== undefined) clearTimeout(timer);
      unsubscribe();
      resolve(tabId);
    };
    const unsubscribe = useBrowserStore.subscribe((state) => {
      if (stillCurrent?.() === false) { finish(undefined); return; }
      const tab = findLocalTab(state.snapshot, path, source);
      if (tab) finish(tab.id);
    });
    timer = setTimeout(() => finish(undefined), timeoutMs);
    const raced = findLocalTab(useBrowserStore.getState().snapshot, path, source);
    if (raced) finish(raced.id);
  });
}

/** Test hook: the 1.2s store wait can be shortened to keep timeout tests fast. */
let localTabWaitMs = LOCAL_TAB_WAIT_MS;
export function setLocalHtmlTabWaitMsForTests(value: number): void {
  localTabWaitMs = value;
}

/** Legacy provider for the Core local HTML transaction. Only this adapter
 * observes the old renderer store or uses the old grant/open IPC family.
 * The Core transaction determines whether a result may be committed.
 */
export async function openLocalHtml(request: OpenLocalHtmlRequest): Promise<LocalHtmlOpenOutcome> {
  const result = await openLocalHtmlWithProvider({
    preparePolicy: ensureLegacyHtmlPreferencesMigrated,
    nextRequestId: () => nextBrowserRequestId("open"),
    grant: browserLocalGrant,
    existingOwner: (path, source) => findLocalTab(useBrowserStore.getState().snapshot, path, source)?.id,
    async open(grantId, requestId) {
      const out = await openBrowserLocalGrant(grantId, "local-html", requestId);
      return { ownerId: out.tabId, operationId: out.operationId, disposition: out.disposition };
    },
    waitForOwner: (path, source, disposition, current) => waitForLocalTab(
      path, source, disposition === "opened" || disposition === "queued" ? localTabWaitMs : 0, current,
    ),
    reference: id => `browser:${id}`,
    failure: error => toBrowserError(error).code === "CANCELLED" ? { kind: "cancelled" } : failureFrom(error),
  }, request);
  if (result.kind === "failed" || result.kind === "stale" || result.kind === "cancelled") return result;
  return {
    kind: result.kind, tabId: result.ownerId, reference: result.previewRef,
    disposition: result.disposition, path: result.path, source: result.source,
  };
}

/** Explicitly reopen a restored `needsOpen` local tab after re-granting the file. */
export async function reopenLocalHtmlTab(args: {
  tabId: string;
  path: string;
  source: string;
  readOnlyReason?: string;
  stillCurrent?: () => boolean;
}): Promise<LocalHtmlOpenOutcome> {
  if (!args.tabId) return { kind: "failed", code: "NOT_FOUND", detail: "The local tab is no longer available.", retryable: false };
  if (args.stillCurrent?.() === false) return { kind: "stale" };
  const migration = ensureLegacyHtmlPreferencesMigrated().catch(() => undefined);
  let grantPath = args.path;
  try {
    const grant = await browserLocalGrant({
      path: args.path,
      source: args.source,
      ...(args.source === "mail-attachment" ? {requestId:nextBrowserRequestId("reopen")} : {}),
      ...(args.readOnlyReason ? { readOnlyReason: args.readOnlyReason } : {}),
    });
    if (!grant?.grantId) {
      return { kind: "failed", code: "UNAVAILABLE", detail: "The local file could not be granted.", retryable: true };
    }
    grantPath = grant.path || args.path;
    await migration;
    if (args.stillCurrent?.() === false) return { kind: "stale" };
    const opened = await applyBrowserAction({
      type: "local.open",
      tabId: args.tabId,
      grantId: grant.grantId,
    });
    if (!opened?.accepted) {
      return {
        kind: "failed",
        code: "STALE_OWNER",
        detail: "The browser tab changed while reopening. Try again.",
        retryable: true,
      };
    }
    return { kind: "reused", tabId: args.tabId, reference: `browser:${args.tabId}`, disposition: "focused", path: grantPath, source: args.source as LocalHtmlOpenSource };
  } catch (error) {
    if (toBrowserError(error).code === "CANCELLED") return { kind: "cancelled" };
    return failureFrom(error);
  }
}
