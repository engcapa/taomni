import { StrictMode } from "react";
import { renderHook, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { useAppStore } from "../../stores/appStore";
import { useExplorerStore } from "../../stores/explorerStore";
import { useExplorerUiStore } from "../../stores/explorerUiStore";
import { useSftpStore } from "../../stores/sftpStore";
import { setFileOpenPreferences, resetFileOpenPreferences } from "../../lib/openFile/preferences";
import { openExplorer } from "../../lib/explorer/openExplorer";
import { openOsFiles, useOsOpenFiles } from "./useOsOpenFiles";

const api = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
  reveal: vi.fn(),
  stat: vi.fn(),
  external: vi.fn(),
  canonical: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", async (load) => ({
  ...await load<typeof import("@tauri-apps/api/core")>(), invoke: api.invoke,
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: api.listen }));
vi.mock("../../lib/explorer", () => ({ explorerCanonicalPath: api.canonical }));
vi.mock("../../lib/sftp", async (load) => ({
  ...await load<typeof import("../../lib/sftp")>(), sftpStat: api.stat, sftpOpenPath: api.external,
}));
vi.mock("../../components/filebrowser/useFileReveal", () => ({ revealLocalFiles: api.reveal }));

beforeEach(() => {
  vi.clearAllMocks();
  resetFileOpenPreferences();
  api.canonical.mockImplementation(async (path: string) => path.replace("/alias", "/real"));
  api.stat.mockResolvedValue({ fileType: "file" });
  useAppStore.setState({ activeSideTab: "home", tabs: [], statusMessage: "" });
  useExplorerStore.setState({ tabs: [], activeTabId: null });
  useSftpStore.setState({ sessions: {} });
});

it("subscribes before draining once in Strict Mode and processes later notifications in order", async () => {
  const stop = vi.fn();
  api.listen.mockResolvedValue(stop);
  api.invoke.mockResolvedValueOnce(["/work/first.txt"]).mockResolvedValueOnce(["/work/second.pdf"]);
  const { unmount } = renderHook(useOsOpenFiles, { wrapper: StrictMode });
  await waitFor(() => expect(api.reveal).toHaveBeenCalledTimes(1));
  expect(api.invoke).toHaveBeenCalledExactlyOnceWith("explorer_take_open_files");
  expect(api.listen.mock.invocationCallOrder.at(-1)).toBeLessThan(api.invoke.mock.invocationCallOrder[0]);
  const notify = api.listen.mock.calls.at(-1)![1];
  notify();
  await waitFor(() => expect(api.reveal).toHaveBeenCalledTimes(2));
  const tabs = useExplorerStore.getState().tabs.filter((tab) => tab.fileBrowser);
  expect(tabs).toHaveLength(1);
  expect(api.reveal.mock.calls.map(([id, paths]) => [id, paths])).toEqual([
    [tabs[0].id, ["/work/first.txt"]], [tabs[0].id, ["/work/second.pdf"]],
  ]);
  unmount();
  await waitFor(() => expect(stop).toHaveBeenCalledTimes(2));
  notify();
  await Promise.resolve();
  expect(api.invoke).toHaveBeenCalledTimes(2);
});

it("targets an existing alias tab, clears filters and leaves missing paths out of the selection", async () => {
  const id = await openExplorer("/alias");
  useExplorerUiStore.getState().setTabFilter({ category: "files", query: "unrelated" });
  api.stat.mockRejectedValueOnce(new Error("missing"));
  const signal = new AbortController().signal;
  await openOsFiles(["/gone.txt", "/real/a.md", "/real/a.md", "/real/b.csv"], signal);
  expect(useAppStore.getState().statusMessage).toContain("/gone.txt");
  expect(useExplorerUiStore.getState().tabFilter.query).toBe("");
  expect(api.reveal).toHaveBeenCalledExactlyOnceWith(id, ["/alias/a.md", "/alias/b.csv"], signal);
});

it("keeps a Windows root and a directory's trailing space and hosts the editor in Explorer", async () => {
  api.stat.mockResolvedValueOnce({ fileType: "dir" });
  await openOsFiles(["/my folder ", "D:\\报告 #1.txt"], new AbortController().signal);
  const tabs = useExplorerStore.getState().tabs;
  expect(tabs.filter((tab) => tab.fileBrowser).map((tab) => tab.fileBrowser?.initialPath)).toEqual(["/my folder ", "D:\\"]);
  expect(api.reveal).toHaveBeenCalledTimes(1);
  expect(useAppStore.getState().activeSideTab).toBe("explorer");
});

it("opens supported files in Explorer even with a system default and never hands unknown binaries back to the OS", async () => {
  setFileOpenPreferences({ defaultHandler: "system", associations: { md: "workspace" } });
  const paths = ["README.md", "sample.html", "sample.bin", "report.pdf", "test.ts"].map((name) => "/dir/" + name);
  await openOsFiles(paths, new AbortController().signal);
  const { tabs, activeTabId } = useExplorerStore.getState();
  const viewers = tabs.filter((tab) => tab.fileViewer);
  expect(viewers.map((tab) => tab.fileViewer?.path)).toEqual([paths[0], paths[1], paths[3], paths[4]]);
  expect(viewers[1].fileViewer?.mode).toBe("source");
  expect(viewers.every((tab) => !tab.fileWorkspace)).toBe(true);
  expect(activeTabId).toBe(viewers.at(-1)?.id);
  expect(api.external).not.toHaveBeenCalled();
  expect(useAppStore.getState().tabs).toEqual([]);
});

it("cancels an outstanding stat without stealing focus after unmount", async () => {
  const controller = new AbortController();
  const pending = openOsFiles(["/work/file"], controller.signal);
  controller.abort();
  await pending;
  expect(api.reveal).not.toHaveBeenCalled();
  expect(useAppStore.getState().activeSideTab).toBe("home");
});
