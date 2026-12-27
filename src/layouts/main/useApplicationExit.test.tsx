import { act, render } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Tab } from "../../types";
import type { ConfirmDialogOptions } from "../../components/sidebar/ConfirmDialog";
import { confirmViewerExit } from "../../lib/openFile/closeGuard";
import {
  finalizeBrowserExit,
  guardBrowserCloseBeforeExit,
  releaseBrowserExitGuard,
  verifyBrowserExitGuard,
} from "../../lib/browser/closeCoordinator";
import { useExplorerStore } from "../../stores/explorerStore";
import { useDocumentStore } from "../../stores/documentStore";
import { useApplicationExit } from "./useApplicationExit";
import { t } from "../../lib/i18n";

const exitApp = vi.hoisted(() => vi.fn((_operationId?: string) => Promise.resolve()));
vi.mock("../../lib/openFile/exitDecisions", async (importOriginal) => ({
  ...await importOriginal<typeof import("../../lib/openFile/exitDecisions")>(),
  browserExitOperationId: () => "prepared-operation",
}));
const windowMocks = { onCloseRequested: vi.fn(() => Promise.resolve(() => undefined)) };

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

vi.mock("../../lib/browser/closeCoordinator", () => ({
  guardBrowserCloseBeforeExit: vi.fn(() => Promise.resolve(true)),
  releaseBrowserExitGuard: vi.fn(() => Promise.resolve()),
  finalizeBrowserExit: vi.fn(() => Promise.resolve()),
  verifyBrowserExitGuard: vi.fn(() => true),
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
  render(<Probe />);
  return { confirmAppExit, request: () => exit!() };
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
    expect(exitApp).toHaveBeenCalledWith("prepared-operation");
  });

  it.each(["browser-exit-window-timeout", "browser-exit-stale"])(
    "reports %s as a browser check and offers an exit retry",
    async (reason) => {
      exitApp.mockRejectedValueOnce(reason);
      const { confirmAppExit, request } = exitProbe([], true);
      await act(async () => { request(); });
      expect(confirmAppExit).toHaveBeenCalledWith(expect.objectContaining({
        title: t("browser.exitCheckTitle"),
        message: t("browser.exitCheckMessage"),
        confirmLabel: t("browser.retryExit"),
      }));
      expect(exitApp).toHaveBeenCalledTimes(2);
    },
  );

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

  it("aborts exit when the browser close guard cancels or fails to save", async () => {
    vi.mocked(guardBrowserCloseBeforeExit).mockResolvedValueOnce(false);
    const { confirmAppExit, request } = exitProbe([], true);
    await act(async () => { await request(); });
    expect(guardBrowserCloseBeforeExit).toHaveBeenCalledOnce();
    expect(confirmViewerExit).not.toHaveBeenCalled();
    expect(confirmAppExit).not.toHaveBeenCalled();
    expect(exitApp).not.toHaveBeenCalled();
  });

  it("releases a held document approval if the later application confirmation is cancelled", async () => {
    const { request } = exitProbe([terminalTab()], false);
    await act(async () => { request(); });
    expect(guardBrowserCloseBeforeExit).toHaveBeenCalledOnce();
    expect(releaseBrowserExitGuard).toHaveBeenCalledOnce();
    expect(finalizeBrowserExit).not.toHaveBeenCalled();
    expect(exitApp).not.toHaveBeenCalled();
  });

  it("rechecks a document approval before the native exit and releases it if stale", async () => {
    vi.mocked(verifyBrowserExitGuard).mockReturnValueOnce(false);
    const { request } = exitProbe([], true);
    await act(async () => { request(); });
    expect(verifyBrowserExitGuard).toHaveBeenCalledOnce();
    expect(releaseBrowserExitGuard).toHaveBeenCalledOnce();
    expect(finalizeBrowserExit).not.toHaveBeenCalled();
    expect(exitApp).not.toHaveBeenCalled();
  });

  it("runs the browser close guard before exit confirmation and exitApp", async () => {
    const { confirmAppExit, request } = exitProbe([terminalTab()], true);
    await act(async () => { await request(); });
    expect(guardBrowserCloseBeforeExit).toHaveBeenCalledOnce();
    expect(vi.mocked(guardBrowserCloseBeforeExit).mock.invocationCallOrder[0])
      .toBeLessThan(vi.mocked(confirmViewerExit).mock.invocationCallOrder[0]);
    expect(vi.mocked(guardBrowserCloseBeforeExit).mock.invocationCallOrder[0])
      .toBeLessThan(confirmAppExit.mock.invocationCallOrder[0]);
    expect(exitApp).toHaveBeenCalledOnce();
  });
});
