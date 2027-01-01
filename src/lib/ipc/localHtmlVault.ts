import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";

export interface ViewerVaultStatus {
  epoch: number;
  locked: boolean;
  pending: boolean;
  covered: boolean;
  reviewRequired: boolean;
}

/** An event only asks the registered WebView to fetch its real state. */
export const localHtmlVaultIpc = {
  listen(refresh: () => void) {
    return getCurrentWindow().listen("viewer-local-html-vault", () => refresh());
  },
  async status(): Promise<ViewerVaultStatus> {
    const result = await invoke<ViewerVaultStatus>("viewer_local_html", { request: { op: "vaultStatus" } });
    if (!result || !Number.isSafeInteger(result.epoch) || result.epoch < 0 ||
      typeof result.locked !== "boolean" || typeof result.pending !== "boolean" ||
      typeof result.covered !== "boolean" || typeof result.reviewRequired !== "boolean") {
      throw new Error("Invalid preview lock status");
    }
    return result;
  },
  confirmCover(epoch: number): Promise<void> {
    return invoke("viewer_local_html", { request: { op: "confirmCover", epoch } });
  },
};
