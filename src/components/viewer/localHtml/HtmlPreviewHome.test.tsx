import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { setLocale } from "../../../lib/i18n";
import { selectFilePath } from "../../../lib/ipc/files";
import { localHtmlTransport } from "../../../lib/ipc/localHtml";
import { offlineHtml } from "../../../lib/openFile/offlineHtml";
import { enqueuePendingLocalHtml, readPendingLocalHtml } from "../../../lib/openFile/localHtmlRecovery";
import { useAppStore } from "../../../stores/appStore";
import { useRecentFilesStore } from "../../../stores/app/recentFiles";
import { useVaultStore } from "../../../stores/vaultStore";
import { HtmlPreviewSurface } from "./HtmlPreviewSurface";

vi.mock("../../../lib/ipc/files", async original => ({
  ...await original<typeof import("../../../lib/ipc/files")>(), selectFilePath: vi.fn(),
}));
vi.mock("./OfflineHtmlWorkspace", async original => ({
  ...await original<typeof import("./OfflineHtmlWorkspace")>(),
  OfflineHtmlWorkspace: () => <div>Loaded document</div>,
}));

const button = () => screen.getByTestId("html-open-file");
const path = "/docs/A.HTM";
const lease = { label: "main", instance: "a" };
const file = { name: "A.HTM", path, source: "local" as const };
const grant = { ...file, grantId: "b", ownerWindow: "main", expiresAt: 100, identityKey: "opaque" };
const preview = { ...file, id: "c", generation: 1, allowScripts: false, readOnlyReason: null,
  token: "local-123", url: "http://taomni-preview.localhost/local-123/A.HTM" };

beforeEach(() => {
  localStorage.clear();
  setLocale("en");
  useVaultStore.setState({ state: "empty", requiresUnlock: false, transitionPending: false });
  useRecentFilesStore.setState({ recentFiles: [] });
  useAppStore.setState({ activeSideTab: "html-preview", activeTabId: "session" });
  vi.spyOn(localHtmlTransport, "attach").mockResolvedValue(lease);
  vi.spyOn(localHtmlTransport, "grant").mockResolvedValue(grant);
  vi.spyOn(localHtmlTransport, "open").mockResolvedValue({ kind: "opened", preview });
  vi.spyOn(localHtmlTransport, "revoke").mockResolvedValue();
});
afterEach(() => {
  cleanup();
  offlineHtml.invalidate();
  vi.restoreAllMocks();
});

it("refuses other formats, retries an unavailable document and records only a successful explicit selection", async () => {
  vi.mocked(selectFilePath).mockResolvedValueOnce(null).mockResolvedValueOnce("/docs/a.txt").mockResolvedValue(path);
  vi.mocked(localHtmlTransport.open).mockRejectedValueOnce({ code: "NOT_FOUND" });
  render(<HtmlPreviewSurface tabStripHost={null} />);
  fireEvent.click(button());
  await waitFor(() => expect(button()).toBeEnabled());
  expect(screen.queryByRole("alert")).toBeNull();
  fireEvent.click(button());
  expect(await screen.findByRole("alert")).toHaveTextContent("Only .html and .htm");
  expect(localHtmlTransport.attach).not.toHaveBeenCalled();
  fireEvent.click(button());
  expect(await screen.findByRole("alert")).toHaveTextContent("Could not open the file");
  expect(localHtmlTransport.revoke).toHaveBeenCalledExactlyOnceWith("b");
  expect(useRecentFilesStore.getState().recentFiles).toEqual([]);
  fireEvent.click(button());
  await screen.findByText("Loaded document");
  expect(useRecentFilesStore.getState().recentFiles.map(item => item.path)).toEqual([path]);
  expect(useAppStore.getState()).toMatchObject({ activeSideTab: "html-preview", activeTabId: "session" });
  expect(localHtmlTransport.grant).toHaveBeenLastCalledWith(lease, { path, source: "local", requestId: expect.any(String) });
});

it("lets the recovery card supersede an outstanding picker without adding a stale recent", async () => {
  let finish!: (value: string) => void;
  vi.mocked(selectFilePath).mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
  enqueuePendingLocalHtml([{ ...file, docKey: path, origin: "viewer-tabs", addedAt: 1 }]);
  render(<HtmlPreviewSurface tabStripHost={null} />);
  fireEvent.click(button());
  fireEvent.click(screen.getByTestId("html-pending-open"));
  await screen.findByText("Loaded document");
  await waitFor(() => expect(readPendingLocalHtml()).toEqual([]));
  await act(async () => { finish("/docs/late.html"); });
  expect(localHtmlTransport.grant).toHaveBeenCalledExactlyOnceWith(lease,
    expect.objectContaining({ path, requestId: expect.stringMatching(/^pending-/) }));
  expect(localHtmlTransport.open).toHaveBeenCalledTimes(1);
  expect(offlineHtml.getSnapshot().activeId).toBe(preview.id);
  expect(useRecentFilesStore.getState().recentFiles).toEqual([]);
});

it("revokes a late recovery grant when the picker takes over and leaves the reference pending", async () => {
  let finish!: (value: typeof grant) => void;
  vi.mocked(localHtmlTransport.grant).mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
  vi.mocked(selectFilePath).mockResolvedValueOnce(path);
  const old = "/docs/other.html";
  enqueuePendingLocalHtml([{ ...file, path: old, docKey: old, origin: "viewer-tabs", addedAt: 1 }]);
  render(<HtmlPreviewSurface tabStripHost={null} />);
  fireEvent.click(screen.getByTestId("html-pending-open"));
  await waitFor(() => expect(localHtmlTransport.grant).toHaveBeenCalledTimes(1));
  fireEvent.click(button());
  await act(async () => { finish({ ...grant, path: old, grantId: "superseded" }); });
  await screen.findByText("Loaded document");
  expect(localHtmlTransport.revoke).toHaveBeenCalledExactlyOnceWith("superseded");
  expect(localHtmlTransport.open).toHaveBeenCalledExactlyOnceWith(lease, grant.grantId, expect.any(String));
  expect(readPendingLocalHtml().map(item => item.path)).toEqual([old]);
  expect(useRecentFilesStore.getState().recentFiles.map(item => item.path)).toEqual([path]);
});

it("drops a chooser result after the source disappears and hides recovery references during a Vault lock", async () => {
  let choose!: (value: string) => void;
  vi.mocked(selectFilePath).mockImplementationOnce(() => new Promise(resolve => { choose = resolve; }));
  localStorage.setItem("taomni.browser.localHtmlPending.v1", JSON.stringify([{
    docKey: path, path, origin: "viewer-tabs", source: "local", addedAt: 1,
  }]));
  render(<HtmlPreviewSurface tabStripHost={null} />);
  expect(screen.getByTestId("html-pending-card")).toHaveTextContent(path);
  fireEvent.click(button());
  expect(button()).toBeDisabled();
  act(() => { useVaultStore.setState({ state: "locked" }); });
  expect(screen.getByTestId("html-document-locked")).toBeVisible();
  expect(screen.queryByTestId("html-pending-card")).toBeNull();
  await act(async () => { choose(path); });
  expect(localHtmlTransport.attach).not.toHaveBeenCalled();
  expect(useRecentFilesStore.getState().recentFiles).toEqual([]);
});
