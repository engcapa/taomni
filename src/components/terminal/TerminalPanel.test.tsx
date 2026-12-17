import "./tests/terminalPanel/harness";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { TerminalPanel } from "./TerminalPanel";
import { useAppStore } from "../../stores/appStore";
import { registerTerminalPanelClipboard3Cases } from "./tests/terminalPanel/clipboard3.cases";
import { registerTerminalPanelClipboard4Cases } from "./tests/terminalPanel/clipboard4.cases";
import { registerTerminalPanelClipboard5Cases } from "./tests/terminalPanel/clipboard5.cases";
import { registerTerminalPanelClipboard6Cases } from "./tests/terminalPanel/clipboard6.cases";
import { registerTerminalPanelClipboard7Cases } from "./tests/terminalPanel/clipboard7.cases";
import { registerTerminalPanelClipboard8Cases } from "./tests/terminalPanel/clipboard8.cases";
import { clipboardMocks, ipcMocks, ResizeObserverMock, sockscapMocks, terminalMocks, webglMocks } from "./tests/terminalPanel/harness";
import { registerTerminalPanelLayout2Cases } from "./tests/terminalPanel/layout2.cases";
import { registerTerminalPanelNavigation1Cases } from "./tests/terminalPanel/navigation1.cases";
import { registerAuthListenerCases } from "./tests/terminalPanel/authListener.cases";

registerTerminalPanelNavigation1Cases();

describe("TerminalPanel focus behavior", () => {
  beforeEach(() => {
    window.localStorage.clear();
    terminalMocks.oscHandlers.clear();
    terminalMocks.state.onDataHandler = null;
    terminalMocks.state.onRenderHandler = null;
    terminalMocks.state.onResizeHandler = null;
    terminalMocks.state.customKeyEventHandler = null;
    ipcMocks.terminalExitHandlers.clear();
    useAppStore.setState({ terminalRuntimeByTab: {}, cwdByTab: {} });
    ipcMocks.createTerminalSessionId.mockImplementation(() => "terminal-session");
    ipcMocks.createLocalTerminal.mockImplementation(async (sessionId: string) => ({
      sessionId,
      shellId: "default",
    }));
    ipcMocks.recordLocalDirectoryUse.mockClear();
    ipcMocks.createSshTerminal.mockImplementation(async (sessionId: string) => sessionId);
    ipcMocks.listenTerminalExit.mockImplementation(async (sessionId: string, callback: () => void) => {
      ipcMocks.terminalExitHandlers.set(sessionId, callback);
      return vi.fn(() => ipcMocks.terminalExitHandlers.delete(sessionId));
    });
    sockscapMocks.sockscapLaunchTerminalApp.mockClear();
    sockscapMocks.sockscapStopLaunchedApp.mockClear();
    clipboardMocks.readFiles.mockReset();
    clipboardMocks.readFiles.mockResolvedValue([]);
    clipboardMocks.parseFilePaths.mockReset();
    clipboardMocks.parseFilePaths.mockResolvedValue([]);
    webglMocks.instances.length = 0;
    webglMocks.ctor.mockClear();
    vi.stubGlobal("ResizeObserver", ResizeObserverMock);
    vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
      return window.setTimeout(() => callback(performance.now()), 0);
    });
    vi.stubGlobal("cancelAnimationFrame", (id: number) => {
      window.clearTimeout(id);
    });
  });

  afterEach(() => {
    cleanup();
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.clearAllMocks();
  });
  registerTerminalPanelClipboard3Cases();
  registerTerminalPanelClipboard4Cases();
  registerTerminalPanelClipboard5Cases();
  registerTerminalPanelClipboard6Cases();
  registerTerminalPanelClipboard7Cases();
  it.each([false, true])("reveals a selected SSH file without toggling SFTP (open=%s)", async (open) => {
    const onReveal = vi.fn();
    const onToggle = vi.fn();
    render(<TerminalPanel visible sftpToggle={{ open, onToggle, onReveal }}
      ssh={{ sessionId: "ssh", host: "localhost", port: 22, username: "test", authMethod: "Password", authData: "test" }} />);
    await waitFor(() => expect(terminalMocks.terminalCtor).toHaveBeenCalled());
    const terminal = terminalMocks.terminalCtor.mock.results[0].value;
    terminal.getSelection.mockReturnValue("/tmp/target.txt");
    fireEvent.contextMenu(screen.getByTestId("terminal-pane"));
    expect(screen.queryByTestId("terminal-context-open-system")).toBeNull();
    fireEvent.click(await screen.findByTestId("terminal-context-reveal-sftp"));
    expect(onReveal).toHaveBeenCalledWith("/tmp/target.txt", null);
    expect(onToggle).not.toHaveBeenCalled();
  });

  registerTerminalPanelClipboard8Cases();
  registerAuthListenerCases();
});

registerTerminalPanelLayout2Cases();
