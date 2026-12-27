import { useEffect, useCallback } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { Tab } from "../../types";
import { exitApp } from "../../lib/ipc";
import { listQueryTabs } from "../../lib/queryRegistry";
import { t as tr } from "../../lib/i18n";
import { saveBackupSettingsBeforeExit } from "../../stores/backupSettingsStore";
import { confirmViewerExit } from "../../lib/openFile/closeGuard";
import { prepareDocumentExitApproval, type DocumentExitApproval } from "../../lib/openFile/documentExit";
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

  const requestAppExit = useCallback(() => {
    if (exitRequestInFlightRef.current) return;
    exitRequestInFlightRef.current = true;
    void (async () => {
      // Core owns the document-exit receipt across every remaining exit step.
      // Cancellation releases the original participant and preserves its drafts.
      let approval: DocumentExitApproval | null = null;
      try {
        approval = await prepareDocumentExitApproval();
        if (!approval) return;
        const openTabs = [
          ...tabsRef.current,
          ...useExplorerStore.getState().tabs,
          ...useWorkspacePlatformStore.getState().workspaces.flatMap((workspace) => workspace.openTabs),
        ];
        if (!(await confirmViewerExit(openTabs.flatMap((tab) => tab.fileViewer ? [tab.fileViewer] : [])))) return;
        if (!(await confirmExitWithOpenTabs())) return;
        if (!await saveBackupSettingsBeforeExit(() => confirmAppExit({
          title: tr("backupUnified.unsavedTitle"),
          message: tr("backupUnified.unsavedExit"),
          confirmLabel: tr("backupUnified.retrySave"),
          cancelLabel: tr("exit.cancelExit"),
        }))) return;
        await Promise.allSettled(
          listQueryTabs().map((entry) => entry.flushWorkspace?.()),
        );
        for (;;) {
          if (!approval?.isCurrent()) return;
          try {
            await exitApp(approval.operationId());
            // Exit committed: only now release deferred discards.
            const committed = approval;
            approval = null;
            await committed.finalize();
            return;
          } catch (error) {
            const reason = error instanceof Error ? error.message : String(error);
            const browserCheck = reason === "browser-exit-window-timeout" || reason === "browser-exit-stale";
            const retry = await confirmAppExit({
              title: browserCheck ? tr("browser.exitCheckTitle") : tr("exit.cleanupFailedTitle"),
              message: browserCheck ? tr("browser.exitCheckMessage") : tr("exit.cleanupFailedMessage", { error: reason }),
              confirmLabel: browserCheck ? tr("browser.retryExit") : tr("exit.retryCleanup"),
              cancelLabel: tr("exit.cancelExit"),
              danger: true,
            });
            if (!retry) return;
          }
        }
      } finally {
        try {
          await approval?.release();
        } finally {
          exitRequestInFlightRef.current = false;
        }
      }
    })();
  }, [confirmAppExit, confirmExitWithOpenTabs, exitRequestInFlightRef, tabsRef]);

  useEffect(() => {
    const appWindow = getCurrentWindow();
    let unlisten: (() => void) | undefined;

    void appWindow.onCloseRequested((event) => {
      event.preventDefault();
      requestAppExit();
    }).then((fn) => {
      unlisten = fn;
    });

    return () => {
      unlisten?.();
    };
  }, [requestAppExit]);
  return { requestAppExit };
}
