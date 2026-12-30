import { useEffect, useCallback, useRef } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { Tab } from "../../types";
import { exitApp } from "../../lib/ipc";
import { listQueryTabs } from "../../lib/queryRegistry";
import { t as tr } from "../../lib/i18n";
import { saveBackupSettingsBeforeExit } from "../../stores/backupSettingsStore";
import { confirmViewerExit } from "../../lib/openFile/closeGuard";
import { prepareDocumentExitApproval } from "../../lib/openFile/documentExit";
import { useExplorerStore } from "../../stores/explorerStore";
import { useWorkspacePlatformStore } from "../../stores/workspacePlatformStore";


export interface UseApplicationExitContext {
  tabsRef: import("react").RefObject<Tab[]>;
  confirmAppExit: (options: import("../../components/sidebar/ConfirmDialog").ConfirmDialogOptions) => Promise<boolean>;
  exitRequestInFlightRef: import("react").RefObject<boolean>;
}

export function useApplicationExit(context: UseApplicationExitContext) {
  const { tabsRef, confirmAppExit, exitRequestInFlightRef } = context;

  const confirmExitWithOpenTabs = useCallback(async () => {
    const currentTabs = tabsRef.current;
    const terminalCount = currentTabs.filter((tab) => tab.type === "terminal" && tab.closable).length;
    // Dedicated Explorer tabs are real open work; exiting must confirm with them
    // exactly as it did when file browsing lived in Sessions tabs.
    const explorerCount = useExplorerStore.getState().tabs.filter((tab) => tab.closable).length;
    const tabCount = currentTabs.filter((tab) => tab.closable).length + explorerCount;
    if (tabCount === 0) return true;

    const isOne = tabCount === 1;
    let message: string;
    if (terminalCount > 0) {
      message = tr(isOne ? "exit.promptOneTerminal" : "exit.promptManyTerminals", {
        count: tabCount,
        terminals: terminalCount,
      });
    } else {
      message = tr(isOne ? "exit.promptOne" : "exit.promptMany", { count: tabCount });
    }
    return confirmAppExit({
      title: tr("ribbon.exit"),
      message,
      confirmLabel: tr("ribbon.exit"),
      danger: true,
    });
  }, [confirmAppExit]);

  const mounted = useRef(false);

  // The native side can revoke the reservation on any rejected exit.
  // Return a reason only for IPC failure. A cancellation or a committed
  // exit must never be submitted again by the retry loop.
  const attemptExit = useCallback(async (): Promise<string | null> => {
    const approval = await prepareDocumentExitApproval();
    if (!approval) return null;
    let committed = false;
    try {
      if (!mounted.current) return null;
      const openTabs = [
        ...tabsRef.current,
        ...useExplorerStore.getState().tabs,
        ...useWorkspacePlatformStore.getState().workspaces.flatMap((workspace) => workspace.openTabs),
      ];
      if (!(await confirmViewerExit(openTabs.flatMap((tab) => tab.fileViewer ? [tab.fileViewer] : [])))) return null;
      if (!(await confirmExitWithOpenTabs())) return null;
      if (!await saveBackupSettingsBeforeExit(() => confirmAppExit({
        title: tr("backupUnified.unsavedTitle"),
        message: tr("backupUnified.unsavedExit"),
        confirmLabel: tr("backupUnified.retrySave"),
        cancelLabel: tr("exit.cancelExit"),
      }))) return null;
      await Promise.allSettled(
        listQueryTabs().map((entry) => entry.flushWorkspace?.()),
      );
      const operation = approval.operationId();
      if (!mounted.current || !operation || !approval.isCurrent()) return null;
      try {
        await exitApp(operation);
      } catch (error) {
        return error instanceof Error ? error.message : String(error);
      }
      committed = true;
      await approval.finalize();
      return null;
    } finally {
      if (!committed) await approval.release();
    }
  }, [confirmAppExit, confirmExitWithOpenTabs, tabsRef]);

  const requestAppExit = useCallback(() => {
    if (!mounted.current || exitRequestInFlightRef.current) return;
    exitRequestInFlightRef.current = true;
    void (async () => {
      try {
        while (mounted.current) {
          const reason = await attemptExit();
          if (!mounted.current || reason === null) return;
          const documentCheck = reason === "browser-exit-window-timeout" || reason === "browser-exit-stale";
          const retry = await confirmAppExit({
            title: documentCheck ? tr("html.exitCheckTitle") : tr("exit.cleanupFailedTitle"),
            message: documentCheck ? tr("html.exitCheckMessage") : tr("exit.cleanupFailedMessage", { error: reason }),
            confirmLabel: documentCheck ? tr("html.retryExit") : tr("exit.retryCleanup"),
            cancelLabel: tr("exit.cancelExit"),
            danger: true,
          });
          if (!retry) return;
        }
      } finally {
        exitRequestInFlightRef.current = false;
      }
    })();
  }, [attemptExit, confirmAppExit, exitRequestInFlightRef]);

  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  useEffect(() => {
    const appWindow = getCurrentWindow();
    let disposed = false;
    let unlisten: (() => void) | undefined;

    void appWindow.onCloseRequested((event) => {
      event.preventDefault();
      if (!disposed) requestAppExit();
    }).then((fn) => {
      if (disposed) fn();
      else unlisten = fn;
    });

    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [requestAppExit]);
  return { requestAppExit };
}
