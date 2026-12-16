import { beforeEach, describe, expect, it, vi } from "vitest";
import { explorerCanonicalPath } from "../../../../lib/explorer";
import { useFileOpenPreferences } from "../../../../lib/openFile/preferences";
import { workspaceDocumentSessions } from "../../../../lib/openFile/documentSessions";
import { clearWorkspaceOpenSequences } from "../../../../lib/openFile/editorRouting";
import { workspaceEditorInstanceId } from "../../../../lib/workspaceRuntimeIdentity";
import { useAppStore } from "../../../../stores/appStore";
import { selectCodeWorkspaceUi, useCodeWorkspaceStore } from "../../../../stores/codeWorkspaceStore";
import { useDocumentStore } from "../../../../stores/documentStore";
import { useWorkspacePlatformStore } from "../../../../stores/workspacePlatformStore";
import { createWorkspaceDocumentOpener } from "./workspaceOpenService";

const mocks = vi.hoisted(() => ({ openLocalHtml: vi.fn() }));
vi.mock("../../../../lib/explorer", () => ({ explorerCanonicalPath: vi.fn(async (path: string) => path) }));
vi.mock("../../../../lib/openFile/projectXml", () => ({ isProjectXml: vi.fn(async () => false) }));
vi.mock("../../../../lib/browser/openLocalHtml", () => ({ openLocalHtml: mocks.openLocalHtml }));

describe("workspace direct-open HTML → browser local tab", () => {
  let workspaceId: string;
  let instanceId: string;
  let rootId: string;

  beforeEach(() => {
    localStorage.clear();
    vi.clearAllMocks();
    workspaceDocumentSessions.clear();
    useAppStore.setState({ tabs: [], activeTabId: null, activeSideTab: "workspaces", codeWorkspaceByTab: {} });
    useDocumentStore.setState({ documents: {}, closeRequest: undefined });
    useFileOpenPreferences.setState({ associations: {} });
    useWorkspacePlatformStore.getState().reloadFromStorage();
    const ws = useWorkspacePlatformStore.getState().createWorkspace({ name: "atlas", rootPath: "/atlas" });
    workspaceId = ws.id;
    instanceId = workspaceEditorInstanceId(ws);
    rootId = ws.rootFolders[0]!.id;
    useCodeWorkspaceStore.getState().disposeInstance(instanceId);
    clearWorkspaceOpenSequences(instanceId);
    vi.mocked(explorerCanonicalPath).mockImplementation(async (path) => path);
    mocks.openLocalHtml.mockResolvedValue({
      kind: "opened", tabId: "tab-html", reference: "browser:tab-html", disposition: "opened",
      path: "/atlas/page.html", source: "local",
    });
  });

  it("delegates before creating a workspace instance, entry, session claim or layout change", async () => {
    const opener = createWorkspaceDocumentOpener();
    const outcome = await opener({
      workspaceId, workspaceInstanceId: instanceId,
      target: { kind: "root", rootId, path: "page.html" }, origin: "tree",
    });
    expect(outcome).toEqual({
      kind: "browser", docKey: "/atlas/page.html", tabId: "tab-html", reference: "browser:tab-html", disposition: "opened",
    });
    expect(mocks.openLocalHtml).toHaveBeenCalledTimes(1);
    expect(mocks.openLocalHtml).toHaveBeenCalledWith(expect.objectContaining({
      documentKey: "/atlas/page.html", path: "/atlas/page.html", source: "local",
      workspaceId, stillCurrent: expect.any(Function),
    }));
    // No workspace instance, entries, groups or document sessions were created.
    expect(useCodeWorkspaceStore.getState().byInstanceId[instanceId]).toBeUndefined();
    expect(workspaceDocumentSessions.list()).toEqual([]);
    expect(useAppStore.getState().activeSideTab).toBe("workspaces");
    expect(useWorkspacePlatformStore.getState().getWorkspace(workspaceId)?.openTabs ?? []).toEqual([]);
  });

  it("passes read-only temporary identity and source through to the browser transaction", async () => {
    mocks.openLocalHtml.mockResolvedValueOnce({
      kind: "reused", tabId: "tab-temp", reference: "browser:tab-temp", disposition: "opened",
      path: "/tmp/attachment.html", source: "remote-temp",
    });
    const opener = createWorkspaceDocumentOpener();
    const outcome = await opener({
      workspaceId, workspaceInstanceId: instanceId,
      target: { kind: "absolute", path: "/tmp/attachment.html" }, origin: "tree",
      source: "remote-temp", readOnlyReason: "Read-only copy",
    });
    expect(outcome).toMatchObject({ kind: "browser", tabId: "tab-temp", reference: "browser:tab-temp" });
    expect(mocks.openLocalHtml).toHaveBeenCalledWith(expect.objectContaining({ source: "remote-temp", readOnlyReason: "Read-only copy" }));
    expect(useCodeWorkspaceStore.getState().byInstanceId[instanceId]).toBeUndefined();
  });

  it("propagates browser failure, stale and cancellation outcomes without side effects", async () => {
    const opener = createWorkspaceDocumentOpener();
    mocks.openLocalHtml.mockResolvedValueOnce({ kind: "failed", code: "POLICY_DENIED", detail: "Access denied", retryable: false });
    expect(await opener({ workspaceId, workspaceInstanceId: instanceId, target: { kind: "root", rootId, path: "secret.html" }, origin: "tree" }))
      .toEqual({ kind: "failed", code: "POLICY_DENIED", detail: "Access denied", retryable: false });
    mocks.openLocalHtml.mockResolvedValueOnce({ kind: "stale" });
    expect(await opener({ workspaceId, workspaceInstanceId: instanceId, target: { kind: "root", rootId, path: "page.html" }, origin: "tree" }))
      .toEqual({ kind: "stale" });
    mocks.openLocalHtml.mockResolvedValueOnce({ kind: "cancelled" });
    expect(await opener({ workspaceId, workspaceInstanceId: instanceId, target: { kind: "root", rootId, path: "page.html" }, origin: "tree" }))
      .toEqual({ kind: "cancelled" });
    expect(useCodeWorkspaceStore.getState().byInstanceId[instanceId]).toBeUndefined();
  });

  it("never auto-opens legacy HTML entries on restore", async () => {
    const opener = createWorkspaceDocumentOpener();
    const outcome = await opener({
      workspaceId, workspaceInstanceId: instanceId,
      target: { kind: "root", rootId, path: "page.html" }, origin: "restore",
      editor: "html",
    });
    expect(outcome).toEqual({ kind: "stale" });
    expect(mocks.openLocalHtml).not.toHaveBeenCalled();
    expect(useCodeWorkspaceStore.getState().byInstanceId[instanceId]).toBeUndefined();
  });

  it("keeps explicit code/notepad intents and associations out of the browser route", async () => {
    const opener = createWorkspaceDocumentOpener();
    const code = await opener({
      workspaceId, workspaceInstanceId: instanceId,
      target: { kind: "root", rootId, path: "page.html" }, origin: "tree", editor: "code",
    });
    expect(code.kind).toBe("opened");
    expect(mocks.openLocalHtml).not.toHaveBeenCalled();
    const notepad = await opener({
      workspaceId, workspaceInstanceId: instanceId,
      target: { kind: "root", rootId, path: "note.html" }, origin: "tree", editor: "notepad",
    });
    expect(notepad.kind).toBe("opened");
    const ui = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId);
    expect(ui.workspaceEntries[`root:${rootId}:page.html`]?.editor).toBe("code");
    expect(ui.workspaceEntries[`root:${rootId}:note.html`]?.editor).toBe("notepad");
    expect(mocks.openLocalHtml).not.toHaveBeenCalled();

    // A saved notepad association keeps HTML out of the browser; workspace
    // association routes it to the code editor.
    useFileOpenPreferences.setState({ associations: { html: "notepad" } });
    await opener({ workspaceId, workspaceInstanceId: instanceId, target: { kind: "root", rootId, path: "assoc-source.html" }, origin: "tree" });
    useFileOpenPreferences.setState({ associations: { html: "workspace" } });
    await opener({ workspaceId, workspaceInstanceId: instanceId, target: { kind: "root", rootId, path: "assoc-code.html" }, origin: "tree" });
    expect(mocks.openLocalHtml).not.toHaveBeenCalled();
    const after = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId);
    expect(after.workspaceEntries[`root:${rootId}:assoc-source.html`]?.editor).toBe("notepad");
    expect(after.workspaceEntries[`root:${rootId}:assoc-code.html`]?.editor).toBe("code");
  });

  it("reports stale without opening when the request is no longer current", async () => {
    const opener = createWorkspaceDocumentOpener();
    const outcome = await opener({
      workspaceId, workspaceInstanceId: instanceId,
      target: { kind: "root", rootId, path: "page.html" }, origin: "tree", isCurrent: () => false,
    });
    expect(outcome).toEqual({ kind: "stale" });
    expect(mocks.openLocalHtml).not.toHaveBeenCalled();
    expect(useCodeWorkspaceStore.getState().byInstanceId[instanceId]).toBeUndefined();
  });
});
