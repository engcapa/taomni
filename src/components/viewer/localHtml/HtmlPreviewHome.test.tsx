import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { setLocale } from "../../../lib/i18n";
import { selectFilePath } from "../../../lib/ipc/files";
import { localHtmlTransport } from "../../../lib/ipc/localHtml";
import { offlineHtml } from "../../../lib/openFile/offlineHtml";
import { useAppStore } from "../../../stores/appStore";
import { useRecentFilesStore } from "../../../stores/app/recentFiles";
import { useVaultStore } from "../../../stores/vaultStore";
import { HtmlPreviewSurface } from "../../../layouts/main/HtmlPreviewSurface";

vi.mock("../../../lib/ipc/files", async original => ({
  ...await original<typeof import("../../../lib/ipc/files")>(), selectFilePath: vi.fn(),
}));
vi.mock("./OfflineHtmlWorkspace", () => ({ OfflineHtmlWorkspace: () => <div>Loaded document</div> }));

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
