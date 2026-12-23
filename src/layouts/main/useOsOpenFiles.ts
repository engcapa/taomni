import { useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { revealLocalFiles } from "../../components/filebrowser/useFileReveal";
import { explorerPathKey, openExplorer } from "../../lib/explorer/openExplorer";
import { openFile } from "../../lib/openFile";
import { classifyFile } from "../../lib/openFile/classifyFile";
import { getLocale } from "../../lib/i18n";
import { basename, effectiveFileType, joinPath, parentPath, sftpStat } from "../../lib/sftp";
import { useAppStore } from "../../stores/appStore";
import { useExplorerStore } from "../../stores/explorerStore";
import { useExplorerUiStore } from "../../stores/explorerUiStore";
import { useSftpStore } from "../../stores/sftpStore";

function reportFailure(path: string) {
  useAppStore.getState().setStatusMessage(getLocale() === "zh-CN"
    ? `无法在文件浏览器中打开，请检查路径和访问权限。 ${path}`
    : `Could not open in Explorer. Check the path and permissions. ${path}`);
}

/** Keep OS choices inside Explorer even when an extension is set to "system".
 * Never send an unknown binary back to the OS (which could relaunch us). */
export async function openOsFiles(paths: string[], signal: AbortSignal) {
  const groups = new Map<string, { directory: string; files: string[] }>();
  const failed: string[] = [];
  for (const path of new Set(paths)) {
    if (signal.aborted) return;
    try {
      const kind = effectiveFileType(await sftpStat("", path, "local"));
      if (kind !== "dir" && kind !== "file") {
        failed.push(path);
        continue;
      }
      const directory = kind === "dir" ? path : parentPath(path);
      const key = explorerPathKey(directory);
      const group = groups.get(key) ?? { directory, files: [] };
      if (kind === "file") group.files.push(path);
      groups.set(key, group);
    } catch {
      failed.push(path);
    }
  }

  for (const { directory, files } of groups.values()) {
    if (signal.aborted) return;
    try {
      const id = await openExplorer(directory);
      useExplorerUiStore.getState().clearTabFilter();
      if (signal.aborted) return;
      if (!files.length) continue;
      // A reused tab may show the same canonical directory via an alias.
      const session = useSftpStore.getState().sessions[id];
      const tab = useExplorerStore.getState().tabs.find((item) => item.id === id);
      const listing = session?.local.path || tab?.fileBrowser?.initialPath;
      if (!listing) continue;
      const targets = files.map((path) => joinPath(listing, basename(path)));
      if (session?.attached && !session.local.loading) {
        await useSftpStore.getState().refreshPane(id, "local");
      }
      if (signal.aborted) return;
      await revealLocalFiles(id, targets, signal);
    } catch {
      failed.push(directory);
    }
    // The directory remains available for navigation. Open supported documents
    // in Explorer even when preview is collapsed or the parent cannot be listed.
    for (const path of files) {
      if (signal.aborted) return;
      const kind = classifyFile(path);
      if (kind === "binary") continue;
      try {
        await openFile(path, {
          context: "explorer-os",
          // A rendered HTML preview belongs to Browser. Keep OS opens local.
          mode: kind === "html" ? "source" : "taomni",
          stillCurrent: () => !signal.aborted,
        });
      } catch {
        failed.push(path);
      }
    }
  }
  if (!signal.aborted && failed.length) reportFailure(failed.join(", "));
}

export function useOsOpenFiles() {
  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    let pending = Promise.resolve();
    const drain = () => {
      pending = pending.then(async () => {
        if (signal.aborted) return;
        const paths = await invoke<string[]>("explorer_take_open_files");
        if (paths?.length) await openOsFiles(paths, signal);
      }).catch(() => { if (!signal.aborted) reportFailure(""); });
    };
    // Subscribe before draining so a Finder event during startup cannot be lost.
    const subscription = listen("explorer-open-files", drain);
    void subscription.then(drain, drain);
    return () => {
      controller.abort();
      void subscription.then((stop) => stop(), () => undefined);
    };
  }, []);
}
