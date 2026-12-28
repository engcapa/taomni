import { localHtmlTransport } from "../ipc/localHtml";
import { useVaultStore } from "../../stores/vaultStore";
import { resetLocalHtmlTabUiState } from "./localHtmlTransferState";
import { LocalHtmlOwner } from "./localHtmlOwner";
import type { OpenLocalHtmlRequest, PreviewOpenOutcome } from "./localHtml";

/** Owned by this WebView for its lifetime, including inactive workspace tabs. */
export const offlineHtml = new LocalHtmlOwner(localHtmlTransport);

export function trackOfflineHtmlLock(): () => void {
  return useVaultStore.subscribe((current, previous) => {
    if (current.state !== "locked" || (previous.state === "locked" && previous.securityEpoch === current.securityEpoch)) return;
    for (const doc of offlineHtml.getSnapshot().documents) resetLocalHtmlTabUiState(doc.id);
    offlineHtml.invalidate();
    receiving = undefined;
  });
}

export async function openOfflineHtml(request: OpenLocalHtmlRequest): Promise<PreviewOpenOutcome> {
  const { useAppStore } = await import("../../stores/appStore");
  const receipt = await offlineHtml.open(request);
  if (receipt.kind !== "opened" && receipt.kind !== "reused") return receipt;
  if (request.signal?.aborted) return { kind: "cancelled" };
  if (request.stillCurrent?.() === false) return { kind: "stale" };
  if (!receipt.elsewhere) {
    const app = useAppStore.getState();
    if (app.activeSideTab !== "browser") app.setActiveSideTab("browser");
  }
  return receipt;
}

let receiving: Promise<void> | undefined;

/** A StrictMode remount must join the original native handoff rather than
 * claiming the same batch twice. A receiver never selects another label. */
export function receiveOfflineHtml(label: string): Promise<void> {
  if (!receiving) {
    receiving = offlineHtml.receiveDetach(label).catch(async (error: unknown) => {
      receiving = undefined;
      // The same native window can reload its renderer after the original
      // transfer has completed. Recover only what this lease still owns.
      if ((error as { detailId?: string })?.detailId !== "transfer-unknown") throw error;
      await offlineHtml.synchronize();
    });
  }
  return receiving;
}
