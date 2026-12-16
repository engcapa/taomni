/**
 * Bridge between the browser-mode IPC stub and the local-HTML preview adapter.
 *
 * The adapter (VFS-backed sandboxed blob preview, resource loader, object URL
 * release) lives in `src/stubs/browserLocalHtml.ts` and is owned by html-dev.
 * The stub calls `openBrowserLocalPreview` / `releaseBrowserLocalPreview`; tests can
 * inject a deterministic adapter with `setLocalPreviewAdapter`.
 */
import {
  browserLocalPreviewAdapter,
  registerBrowserLocalPreviewAdapter,
  type BrowserLocalPreviewAdapter,
  type BrowserLocalPreviewInput,
  type BrowserLocalPreviewResult,
} from "../browserLocalHtml";

export type { BrowserLocalPreviewAdapter, BrowserLocalPreviewInput, BrowserLocalPreviewResult };

let adapter: BrowserLocalPreviewAdapter = browserLocalPreviewAdapter;

// Register at module load so the stub always sees the VFS-backed adapter.
registerBrowserLocalPreviewAdapter();

export function setLocalPreviewAdapter(next: BrowserLocalPreviewAdapter): void {
  adapter = next;
}

export function getLocalPreviewAdapter(): BrowserLocalPreviewAdapter {
  return adapter;
}

export async function openBrowserLocalPreview(input: BrowserLocalPreviewInput): Promise<BrowserLocalPreviewResult> {
  return adapter.open(input);
}

export function releaseBrowserLocalPreview(tabId: string): void {
  adapter.release?.(tabId);
}
