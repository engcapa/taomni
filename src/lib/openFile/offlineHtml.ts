import { localHtmlTransport, type UnownedLocalHtml } from "../ipc/localHtml";
import { LocalHtmlOwner } from "./localHtmlOwner";
import type { OpenLocalHtmlRequest, PreviewOpenOutcome } from "./localHtml";

/** Owned by this WebView for its lifetime, including inactive workspace tabs. */
export const offlineHtml = new LocalHtmlOwner(localHtmlTransport);

export async function openOfflineHtml(request: OpenLocalHtmlRequest): Promise<PreviewOpenOutcome> {
  return activate(request, await offlineHtml.open(request));
}

/** A missing owner is an explicit native result, never an IPC error. */
export async function reuseOfflineHtml(request: OpenLocalHtmlRequest): Promise<PreviewOpenOutcome | UnownedLocalHtml> {
  const receipt = await offlineHtml.open(request, "existing");
  return receipt.kind === "unowned" ? receipt : activate(request, receipt);
}

async function activate(request: OpenLocalHtmlRequest, receipt: PreviewOpenOutcome): Promise<PreviewOpenOutcome> {
  if (receipt.kind !== "opened" && receipt.kind !== "reused") return receipt;
  const { useAppStore } = await import("../../stores/appStore");
  if (request.signal?.aborted) return { kind: "cancelled" };
  if (request.stillCurrent?.() === false) return { kind: "stale" };
  if (!receipt.elsewhere) {
    const app = useAppStore.getState();
    if (app.activeSideTab !== "html-preview") app.setActiveSideTab("html-preview");
  }
  return receipt;
}

let receiving: Promise<void> | undefined;

export function retireOfflineReceiver(): void {
  receiving = undefined;
}

/** A StrictMode remount must join the original native handoff rather than
 * claiming the same batch twice. A receiver never selects another label. */
export function receiveOfflineHtml(label: string): Promise<void> {
  if (!receiving) {
    const operation = offlineHtml.receiveDetach(label).catch(async (error: unknown) => {
      if (receiving !== operation) throw error;
      receiving = undefined;
      // The same native window can reload its renderer after the original
      // transfer has completed. Recover only what this lease still owns.
      if ((error as { detailId?: string })?.detailId !== "transfer-unknown") throw error;
      await offlineHtml.synchronize();
    });
    receiving = operation;
  }
  return receiving;
}
