import { act, render } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Tab } from "../../types";
import type { ConfirmDialogOptions } from "../../components/sidebar/ConfirmDialog";
import { confirmViewerExit } from "../../lib/openFile/closeGuard";
import { useExplorerStore } from "../../stores/explorerStore";
import { useDocumentStore } from "../../stores/documentStore";
import { useApplicationExit } from "./useApplicationExit";
import { t } from "../../lib/i18n";

const exitApp = vi.hoisted(() => vi.fn((_operationId?: string) => Promise.resolve()));
const { prepareExit, releaseExit, finalizeExit, checkExit } = vi.hoisted(() => ({
  prepareExit: vi.fn<() => Promise<boolean>>().mockResolvedValue(true),
  releaseExit: vi.fn(async () => {}),
  finalizeExit: vi.fn(async () => {}),
  checkExit: vi.fn(() => true),
}));
type CloseListener = (event: { preventDefault(): void }) => void;
const windowMocks = {
  onCloseRequested: vi.fn<(_listener: CloseListener) => Promise<() => void>>()
    .mockImplementation(async () => () => undefined),
};

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => windowMocks,
}));

vi.mock("../../lib/ipc", () => ({
  exitApp,
}));

vi.mock("../../lib/queryRegistry", () => ({
  listQueryTabs: () => [],
}));

vi.mock("../../lib/openFile/closeGuard", () => ({
  confirmViewerExit: vi.fn(() => Promise.resolve(true)),
}));

vi.mock("../../lib/openFile/documentExit", () => ({
  prepareDocumentExitApproval: async () => {
    if (!await prepareExit()) return null;
    const operation = "prepared-operation-" + prepareExit.mock.calls.length;
    return { operationId: () => operation, isCurrent: checkExit, release: releaseExit, finalize: finalizeExit };
  },
}));

vi.mock("../../stores/backupSettingsStore", () => ({
  saveBackupSettingsBeforeExit: vi.fn(() => Promise.resolve(true)),
}));

function terminalTab(): Tab {
  return { id: "t1", type: "terminal", title: "shell", closable: true } as unknown as Tab;
}

function browserTab(id: string): Tab {
  return {
    id,
    type: "file-browser",
    title: "folder",
    closable: true,
    fileBrowser: { initialPath: "/preview", explorer: true },
  } as unknown as Tab;
}

function exitProbe(tabs: Tab[], confirmed: boolean) {
  const confirmAppExit = vi.fn((_options: ConfirmDialogOptions) => Promise.resolve(confirmed));
  let exit: (() => void) | undefined;
  function Probe() {
    const app = useApplicationExit({
      tabsRef: { current: tabs },
      confirmAppExit,
      exitRequestInFlightRef: { current: false },
    });
    exit = app.requestAppExit;
    return null;
  }
  const { unmount } = render(<Probe />);
  return { unmount, confirmAppExit, request: () => exit!() };
}

describe("useApplicationExit open-tab guard", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useExplorerStore.setState({ tabs: [], activeTabId: null });
    useDocumentStore.setState({ documents: {} });
  });

  it("exits without confirmation when neither surface has closable tabs", async () => {
    const { confirmAppExit, request } = exitProbe([], true);
    await act(async () => { await request(); });
    expect(confirmAppExit).not.toHaveBeenCalled();
    expect(exitApp).toHaveBeenCalledWith("prepared-operation-1");
  });

  it.each(["browser-exit-window-timeout", "browser-exit-stale"])(
    "reports %s as a document check and offers an exit retry",
    async (reason) => {
      exitApp.mockRejectedValueOnce(reason);
      const { confirmAppExit, request } = exitProbe([], true);
      await act(async () => { request(); });
      expect(confirmAppExit).toHaveBeenCalledWith(expect.objectContaining({
        title: t("html.exitCheckTitle"),
        message: t("html.exitCheckMessage"),
        confirmLabel: t("html.retryExit"),
      }));
      expect(exitApp.mock.calls).toEqual([["prepared-operation-1"], ["prepared-operation-2"]]);
      expect(releaseExit).toHaveBeenCalledOnce();
      expect(releaseExit.mock.invocationCallOrder[0]).toBeLessThan(confirmAppExit.mock.invocationCallOrder[0]);
      expect(prepareExit.mock.invocationCallOrder[1]).toBeGreaterThan(confirmAppExit.mock.invocationCallOrder[0]);
      expect(finalizeExit).toHaveBeenCalledOnce();
    },
  );

  it("checks work opened after a rejected cleanup and lets the user cancel the new exit", async () => {
    exitApp.mockRejectedValueOnce(new Error("cleanup failed"));
    const { confirmAppExit, request } = exitProbe([], false);
    confirmAppExit.mockImplementationOnce(async () => {
      useExplorerStore.getState().openTab(browserTab("after-cleanup"));
      request(); // Reentrant close requests cannot start a second retry.
      return true;
    });
    await act(async () => { request(); });
    expect(confirmAppExit.mock.calls[0][0].title).toBe(t("exit.cleanupFailedTitle"));
    expect(confirmAppExit.mock.calls[1][0].title).toBe(t("ribbon.exit"));
    expect(prepareExit).toHaveBeenCalledTimes(2);
    expect(confirmViewerExit).toHaveBeenCalledTimes(2);
    expect(exitApp).toHaveBeenCalledOnce();
    expect(releaseExit).toHaveBeenCalledTimes(2);
    expect(finalizeExit).not.toHaveBeenCalled();
  });

  it("never reuses a rejected receipt if renewal is cancelled", async () => {
    exitApp.mockRejectedValueOnce("browser-exit-stale");
    prepareExit.mockResolvedValueOnce(true).mockResolvedValueOnce(false);
    const { request } = exitProbe([], true);
    await act(async () => { request(); });
    expect(prepareExit).toHaveBeenCalledTimes(2);
    expect(releaseExit).toHaveBeenCalledOnce();
    expect(exitApp).toHaveBeenCalledOnce();
    expect(finalizeExit).not.toHaveBeenCalled();
  });

  it("drops a late window registration and releases an approval received after unmount", async () => {
    const unlisten = vi.fn();
    windowMocks.onCloseRequested.mockResolvedValueOnce(unlisten);
    const { request, unmount } = exitProbe([], true);
    const listener = windowMocks.onCloseRequested.mock.calls[0][0];
    await act(async () => {
      request();
      unmount();
      listener({ preventDefault: vi.fn() });
    });
    expect(unlisten).toHaveBeenCalledOnce();
    expect(prepareExit).toHaveBeenCalledOnce();
    expect(releaseExit).toHaveBeenCalledOnce();
    expect(confirmViewerExit).not.toHaveBeenCalled();
    expect(exitApp).not.toHaveBeenCalled();
  });

  it("confirms once when only a dedicated Explorer tab is open", async () => {
    useExplorerStore.getState().openTab(browserTab("e1"));
    const { confirmAppExit, request } = exitProbe([], false);
    await act(async () => { await request(); });
    expect(confirmAppExit).toHaveBeenCalledTimes(1);
    const options = confirmAppExit.mock.calls[0][0];
    expect(options.title).toBeTruthy();
    expect(exitApp).not.toHaveBeenCalled();
  });

  it("keeps terminal wording when sessions terminals are open beside Explorer tabs", async () => {
    useExplorerStore.getState().openTab(browserTab("e1"));
    const { confirmAppExit, request } = exitProbe([terminalTab()], false);
    await act(async () => { await request(); });
    expect(confirmAppExit).toHaveBeenCalledTimes(1);
    expect(exitApp).not.toHaveBeenCalled();
  });

  it("passes existing Notepad tabs to the draft guard before asking to exit", async () => {
    const fileViewer = { path: "C:\\notes\\new 2.txt", kind: "text" as const, mode: "taomni" as const };
    useExplorerStore.getState().openTab({ id: "notepad", type: "file-viewer", title: "new 2.txt", closable: true, fileViewer });
    const { confirmAppExit, request } = exitProbe([], true);
    await act(async () => { await request(); });
    expect(confirmViewerExit).toHaveBeenCalledWith([fileViewer]);
    expect(vi.mocked(confirmViewerExit).mock.invocationCallOrder[0]).toBeLessThan(confirmAppExit.mock.invocationCallOrder[0]);
    expect(exitApp).toHaveBeenCalledOnce();
  });

  it("aborts exit when the document close guard cancels or fails to save", async () => {
    vi.mocked(prepareExit).mockResolvedValueOnce(false);
    const { confirmAppExit, request } = exitProbe([], true);
    await act(async () => { await request(); });
    expect(prepareExit).toHaveBeenCalledOnce();
    expect(confirmViewerExit).not.toHaveBeenCalled();
    expect(confirmAppExit).not.toHaveBeenCalled();
    expect(exitApp).not.toHaveBeenCalled();
  });

  it("releases a held document approval if the later application confirmation is cancelled", async () => {
    const { request } = exitProbe([terminalTab()], false);
    await act(async () => { request(); });
    expect(prepareExit).toHaveBeenCalledOnce();
    expect(releaseExit).toHaveBeenCalledOnce();
    expect(finalizeExit).not.toHaveBeenCalled();
    expect(exitApp).not.toHaveBeenCalled();
  });

  it("rechecks a document approval before the native exit and releases it if stale", async () => {
    vi.mocked(checkExit).mockReturnValueOnce(false);
    const { request } = exitProbe([], true);
    await act(async () => { request(); });
    expect(checkExit).toHaveBeenCalledOnce();
    expect(releaseExit).toHaveBeenCalledOnce();
    expect(finalizeExit).not.toHaveBeenCalled();
    expect(exitApp).not.toHaveBeenCalled();
  });

  it("runs the document close guard before exit confirmation and exitApp", async () => {
    const { confirmAppExit, request } = exitProbe([terminalTab()], true);
    await act(async () => { await request(); });
    expect(prepareExit).toHaveBeenCalledOnce();
    expect(vi.mocked(prepareExit).mock.invocationCallOrder[0])
      .toBeLessThan(vi.mocked(confirmViewerExit).mock.invocationCallOrder[0]);
    expect(vi.mocked(prepareExit).mock.invocationCallOrder[0])
      .toBeLessThan(confirmAppExit.mock.invocationCallOrder[0]);
    expect(exitApp).toHaveBeenCalledOnce();
  });
});
