import { Channel, Resource, invoke } from "@tauri-apps/api/core";
import type { DownloadEvent, Update } from "@tauri-apps/plugin-updater";
import { withRestartApproval } from "./openFile/restartApproval";

export type UpdateHandle = Pick<Update, "version" | "currentVersion" | "body" | "download" | "install" | "close"> & {
  readonly installOnExit?: boolean;
};

/** Core decides whether the signed installer must own the exit transaction.
 * The public updater capability excludes platforms with that requirement. */
export function exitInstaller(update: Update): UpdateHandle {
  let download: Resource | undefined;
  return {
    version: update.version,
    currentVersion: update.currentVersion,
    body: update.body,
    installOnExit: true,
    async download(onEvent) {
      if (download) throw new Error("The update has already been downloaded.");
      const channel = new Channel<DownloadEvent>();
      channel.onmessage = (event) => onEvent?.(event);
      const rid = await invoke<number>("updater_download_for_exit", { rid: update.rid, onEvent: channel });
      download = new Resource(rid);
    },
    async install() {
      if (!download) throw new Error("The downloaded update is no longer available.");
      const downloadRid = download.rid;
      await withRestartApproval((operationId) => invoke("updater_install_on_exit", operationId
        ? { downloadRid, operationId }
        : { downloadRid }));
    },
    async close() {
      const held = download;
      download = undefined;
      try {
        await held?.close();
      } finally {
        await update.close();
      }
    },
  };
}
