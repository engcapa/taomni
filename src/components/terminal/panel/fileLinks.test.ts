import type { ILink, ILinkProvider, Terminal } from "@xterm/xterm";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { openExplorer } from "../../../lib/explorer/openExplorer";
import { openFile } from "../../../lib/openFile";
import { sftpOpenPath, sftpStat } from "../../../lib/sftp";
import { fileOpenWorkspaceForTab } from "../../../lib/fileOpenContext";
import { useAppStore } from "../../../stores/appStore";
import { installTerminalFileLinks, terminalPathMenu } from "./fileLinks";
import type { TerminalSessionLifecycleContext } from "./sessionContracts";

vi.mock("../../../lib/explorer/openExplorer", () => ({ openExplorer: vi.fn() }));
vi.mock("../../../lib/openFile", () => ({ openFile: vi.fn(async () => "viewer") }));
vi.mock("../../../lib/sftp", () => ({ sftpOpenPath: vi.fn(), sftpStat: vi.fn(async () => ({ fileType: "file" })), effectiveFileType: (entry: { fileType: string }) => entry.fileType }));
vi.mock("../../../lib/runtime", () => ({ getAppPlatform: () => "linux" }));
vi.mock("../../../lib/fileOpenContext", () => ({ fileOpenWorkspaceForTab: vi.fn(() => "workspace") }));

function setup(local = true, mac = false) {
  const text = "  /tmp/report.html:9";
  let provider!: ILinkProvider;
  const dispose = vi.fn();
  const terminal = {
    cols: 80,
    buffer: { active: { getLine: () => ({ translateToString: () => text, getCell: (column: number) => ({ getChars: () => text[column] || " ", getWidth: () => 1 }) }) } },
    registerLinkProvider: (value: ILinkProvider) => { provider = value; return { dispose }; },
  } as unknown as Terminal;
  const status = vi.fn();
  const context = { isMac: mac, isLocalRef: { current: local }, latestCwdRef: { current: "/tmp" }, tabId: "terminal", setStatusMessage: status } as unknown as TerminalSessionLifecycleContext;
  const registration = installTerminalFileLinks(terminal, context);
  let links: ILink[] | undefined;
  provider.provideLinks(1, (value) => { links = value; });
  return { terminal, links, status, registration, dispose };
}

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(fileOpenWorkspaceForTab).mockReturnValue("workspace");
  vi.mocked(openFile).mockResolvedValue("viewer");
  useAppStore.setState({ tabs: [], activeTabId: null, activeSideTab: "sessions" });
});
afterEach(() => vi.useRealTimers());
describe("terminal local file links", () => {
  it("ignores click modifiers, suppresses pointer/underline decorations, preserves line/workspace and clears hover on dispose", async () => {
    const { terminal, links, registration, dispose } = setup();
    expect(links).toBeDefined();
    expect(links![0].range).toEqual({ start: { x: 3, y: 1 }, end: { x: 20, y: 1 } });
    expect(links![0].decorations).toEqual({ pointerCursor: false, underline: false });
    links![0].activate(new MouseEvent("click"), links![0].text);
    expect(openFile).not.toHaveBeenCalled();
    links![0].activate(new MouseEvent("click", { ctrlKey: true }), links![0].text);
    expect(openFile).not.toHaveBeenCalled();
    links![0].hover?.(new MouseEvent("mousemove"), links![0].text);
    terminalPathMenu(terminal, "", "/tmp", "terminal", vi.fn())[0].onClick();
    await vi.waitFor(() => expect(openFile).toHaveBeenCalledWith("/tmp/report.html", { mode: "taomni", context: "terminal-link", workspaceId: "workspace", line: 9 }));
    registration.dispose();
    expect(dispose).toHaveBeenCalledOnce();
    // Disposing clears hover state so stale hovered links no longer appear in menus.
    expect(terminalPathMenu(terminal, "", "/tmp", "terminal", vi.fn())).toEqual([]);
  });
  it("opens a selected dotted directory in Explorer instead of the viewer", async () => {
    vi.mocked(sftpStat).mockResolvedValueOnce({
      path: "/work/build.txt", name: "build.txt", size: 0, mode: 0, mtime: 0, isHidden: false, fileType: "dir",
    });
    const report = vi.fn();
    terminalPathMenu(null, "./build.txt", "/work", "terminal", report)[0].onClick();
    await vi.waitFor(() => expect(openExplorer).toHaveBeenCalledExactlyOnceWith("/work/build.txt"));
    expect(openFile).not.toHaveBeenCalled();
    expect(sftpOpenPath).not.toHaveBeenCalled();
    expect(report).not.toHaveBeenCalled();
  });
  it("uses the system association only for the chosen file without its line suffix", async () => {
    const actions = terminalPathMenu(null, "./notes.txt:13", "/work", undefined, vi.fn());
    actions.find((action) => action.testId === "terminal-context-open-system")!.onClick();
    await vi.waitFor(() => expect(sftpOpenPath).toHaveBeenCalledWith("/work/notes.txt"));
    expect(openFile).not.toHaveBeenCalled();
  });
  it("uses Command on macOS and never treats SSH output as a local file", async () => {
    const local = setup(true, true);
    local.links![0].activate(new MouseEvent("click", { ctrlKey: true }), local.links![0].text);
    expect(openFile).not.toHaveBeenCalled();
    const remote = setup(false, true);
    expect(remote.links).toBeUndefined();
    expect(remote.status).not.toHaveBeenCalled();
    expect(sftpStat).not.toHaveBeenCalled();
  });
  it.each([0, 350])("preserves manual tab selection %d ms after initial and repeated link opens", async (returnAfterMs) => {
    vi.useFakeTimers();
    vi.mocked(fileOpenWorkspaceForTab).mockReturnValue(undefined);
    useAppStore.setState({
      tabs: [
        { id: "terminal", type: "terminal", title: "Shell", closable: true },
        { id: "viewer", type: "file-viewer", title: "report.html", closable: true, fileViewer: { path: "/tmp/report.html", kind: "html", source: "local" } },
      ],
      activeTabId: "terminal",
      activeSideTab: "sessions",
    });
    vi.mocked(openFile).mockImplementation(async () => {
      useAppStore.getState().setActiveTab("viewer");
      return "viewer";
    });
    const { terminal, registration } = setup();
    for (const callCount of [1, 2]) {
      terminalPathMenu(terminal, "report.html", "/tmp", "terminal", vi.fn())[0].onClick();
      await vi.advanceTimersByTimeAsync(returnAfterMs);
      expect(openFile).toHaveBeenCalledTimes(callCount);
      expect(useAppStore.getState().activeTabId).toBe("viewer");
      useAppStore.getState().setActiveTab("terminal");
      await vi.advanceTimersByTimeAsync(3500);
      expect(useAppStore.getState().activeTabId).toBe("terminal");
    }
    registration.dispose();
  });
});
