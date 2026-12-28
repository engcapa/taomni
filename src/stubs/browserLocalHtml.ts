// Compatibility adapter for the legacy browser stub. File rendering is shared
// with the offline viewer, which manages its own URL and document lifetimes.
import { vfsReadBytes, parentOf } from "./localVfs";
import { createOfflineHtmlPage } from "./offlineHtmlPage";
import type { BrowserNetworkMode } from "../lib/ipc/browser";

export { createHtmlResourceLoader } from "./offlineHtmlPage";

export interface BrowserLocalPreviewInput {
  tabId: string;
  path: string;
  name: string;
  source: string;
  allowScripts: boolean;
  allowNetwork: boolean;
  proxyMode: BrowserNetworkMode;
  documentGeneration: number;
}

export interface BrowserLocalPreviewResult {
  url: string;
  token: string;
  allowNetwork: boolean;
  proxyMode: BrowserNetworkMode;
}

export interface BrowserLocalPreviewAdapter {
  open(input: BrowserLocalPreviewInput): Promise<BrowserLocalPreviewResult>;
  release?(tabId: string): void;
}

/** Build the opaque-origin document for one local preview session. */
export async function createLocalHtmlPage(root: string, path: string, options: {
  allowScripts: boolean;
  allowNetwork: boolean;
  proxyMode: BrowserNetworkMode;
}): Promise<BrowserLocalPreviewResult> {
  const bytes = new Uint8Array(await vfsReadBytes(path));
  const { url, token } = await createOfflineHtmlPage(bytes, root, options.allowScripts);
  return { url, token, allowNetwork: options.allowNetwork, proxyMode: options.proxyMode };
}

interface OwnedPreview { tabId: string; urls: string[]; token: string }
const owned = new Map<string, OwnedPreview>();
const ownedByTab = new Map<string, string[]>();

function revokeToken(token: string): void {
  const entry = owned.get(token);
  if (!entry) return;
  owned.delete(token);
  for (const url of entry.urls) { try { URL.revokeObjectURL(url); } catch { /* already revoked */ } }
  const tokens = ownedByTab.get(entry.tabId);
  if (tokens) {
    const remaining = tokens.filter((item) => item !== token);
    if (remaining.length) ownedByTab.set(entry.tabId, remaining);
    else ownedByTab.delete(entry.tabId);
  }
}

/** Release every blob preview owned by a tab (close, reload replacement, revoke). */
export function releaseBrowserLocalHtmlTab(tabId: string): void {
  for (const token of [...(ownedByTab.get(tabId) ?? [])]) revokeToken(token);
}

export function releaseAllLocalHtmlPages(): void {
  for (const token of [...owned.keys()]) revokeToken(token);
}

export const browserLocalPreviewAdapter: BrowserLocalPreviewAdapter = {
  async open(input) {
    // A new generation/session replaces the tab's previous preview; old tokens
    // and blob URLs must stop working immediately.
    releaseBrowserLocalHtmlTab(input.tabId);
    const result = await createLocalHtmlPage(parentOf(input.path), input.path, {
      allowScripts: input.allowScripts,
      allowNetwork: input.allowNetwork,
      proxyMode: input.proxyMode,
    });
    const ownedUrls = [result.url];
    owned.set(result.token, { tabId: input.tabId, urls: ownedUrls, token: result.token });
    ownedByTab.set(input.tabId, [...(ownedByTab.get(input.tabId) ?? []), result.token]);
    return result;
  },
  release(tabId) {
    releaseBrowserLocalHtmlTab(tabId);
  },
};

/**
 * Register this adapter with the browser stub's local bridge. Called by
 * `stubs/commands/browserLocalBridge.ts` at module load; resolves lazily so the
 * two modules can import each other without a top-level cycle.
 */
export function registerBrowserLocalPreviewAdapter(): void {
  void import("./commands/browserLocalBridge").then(({ setLocalPreviewAdapter }) => {
    setLocalPreviewAdapter(browserLocalPreviewAdapter);
  }).catch(() => undefined);
}
