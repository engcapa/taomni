import { beforeEach, describe, expect, it, vi } from "vitest";
import { explorerCanonicalPath } from "../../../../lib/explorer";
import { useFileOpenPreferences } from "../../../../lib/openFile/preferences";
import { workspaceDocumentSessions } from "../../../../lib/openFile/documentSessions";
import { clearWorkspaceOpenSequences, nextGroupOpenSequence } from "../../../../lib/openFile/editorRouting";
import { workspaceEditorInstanceId } from "../../../../lib/workspaceRuntimeIdentity";
import { useAppStore } from "../../../../stores/appStore";
import { selectCodeWorkspaceUi, useCodeWorkspaceStore } from "../../../../stores/codeWorkspaceStore";
import { useDocumentStore } from "../../../../stores/documentStore";
import { useWorkspacePlatformStore } from "../../../../stores/workspacePlatformStore";
import { createWorkspaceDocumentOpener } from "./workspaceOpenService";

const mocks = vi.hoisted(() => ({ openOfflineHtml: vi.fn() }));
vi.mock("../../../../lib/explorer", () => ({ explorerCanonicalPath: vi.fn(async (path: string) => path) }));
vi.mock("../../../../lib/openFile/projectXml", () => ({ isProjectXml: vi.fn(async () => false) }));
vi.mock("../../../../lib/openFile/offlineHtml", () => ({ openOfflineHtml: mocks.openOfflineHtml }));

describe("workspace direct-open HTML → offline document", () => {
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
    mocks.openOfflineHtml.mockResolvedValue({
      kind: "opened", ownerId: "tab-html", previewRef: "preview:tab-html", disposition: "opened",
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
      kind: "html-preview", docKey: "/atlas/page.html", recentPath: "/atlas/page.html", ownerId: "tab-html", previewRef: "preview:tab-html", disposition: "opened",
    });
    expect(mocks.openOfflineHtml).toHaveBeenCalledTimes(1);
    expect(mocks.openOfflineHtml).toHaveBeenCalledWith(expect.objectContaining({
      documentKey: "/atlas/page.html", path: "/atlas/page.html", source: "local",
      workspaceId, stillCurrent: expect.any(Function),
    }));
    // No workspace instance, entries, groups or document sessions were created.
    expect(useCodeWorkspaceStore.getState().byInstanceId[instanceId]).toBeUndefined();
    expect(workspaceDocumentSessions.list()).toEqual([]);
    expect(useAppStore.getState().activeSideTab).toBe("workspaces");
    expect(useWorkspacePlatformStore.getState().getWorkspace(workspaceId)?.openTabs ?? []).toEqual([]);
  });

  it("passes read-only temporary identity and source through to the offline transaction", async () => {
    mocks.openOfflineHtml.mockResolvedValueOnce({
      kind: "reused", ownerId: "tab-temp", previewRef: "preview:tab-temp", disposition: "opened",
      path: "/tmp/attachment.html", source: "remote-temp",
    });
    const opener = createWorkspaceDocumentOpener();
    const outcome = await opener({
      workspaceId, workspaceInstanceId: instanceId,
      target: { kind: "absolute", path: "/tmp/attachment.html" }, origin: "tree",
      source: "remote-temp", readOnlyReason: "Read-only copy",
    });
    expect(outcome).toMatchObject({ kind: "html-preview", ownerId: "tab-temp", previewRef: "preview:tab-temp" });
    expect(mocks.openOfflineHtml).toHaveBeenCalledWith(expect.objectContaining({ source: "remote-temp", readOnlyReason: "Read-only copy" }));
    expect(useCodeWorkspaceStore.getState().byInstanceId[instanceId]).toBeUndefined();
  });

  it("propagates preview failure, stale and cancellation outcomes without side effects", async () => {
    const opener = createWorkspaceDocumentOpener();
    mocks.openOfflineHtml.mockResolvedValueOnce({ kind: "failed", code: "POLICY_DENIED", detail: "Access denied", retryable: false });
    expect(await opener({ workspaceId, workspaceInstanceId: instanceId, target: { kind: "root", rootId, path: "secret.html" }, origin: "tree" }))
      .toEqual({ kind: "failed", code: "POLICY_DENIED", detail: "Access denied", retryable: false });
    mocks.openOfflineHtml.mockResolvedValueOnce({ kind: "stale" });
    expect(await opener({ workspaceId, workspaceInstanceId: instanceId, target: { kind: "root", rootId, path: "page.html" }, origin: "tree" }))
      .toEqual({ kind: "stale" });
    mocks.openOfflineHtml.mockResolvedValueOnce({ kind: "cancelled" });
    expect(await opener({ workspaceId, workspaceInstanceId: instanceId, target: { kind: "root", rootId, path: "page.html" }, origin: "tree" }))
      .toEqual({ kind: "cancelled" });
    expect(useCodeWorkspaceStore.getState().byInstanceId[instanceId]).toBeUndefined();
  });

  it.each(["another selection", "a rebuilt workspace"])("rejects a delayed HTML path after %s", async scenario => {
    const opener = createWorkspaceDocumentOpener();
    let finish!: (value: string) => void;
    vi.mocked(explorerCanonicalPath).mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
    const request = {
      workspaceId, workspaceInstanceId: instanceId, origin: "tree" as const,
      target: { kind: "root" as const, rootId, path: "late.html" },
    };
    const late = opener(request);
    if (scenario === "a rebuilt workspace") clearWorkspaceOpenSequences(instanceId);
    await opener({ ...request, target: { ...request.target, path: "page.html" } });
    finish("/atlas/late.html");
    expect(await late).toEqual({ kind: "stale" });
    expect(mocks.openOfflineHtml).toHaveBeenCalledTimes(1);
    expect(mocks.openOfflineHtml.mock.calls[0][0].path).toBe("/atlas/page.html");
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
    expect(mocks.openOfflineHtml).not.toHaveBeenCalled();
    expect(useCodeWorkspaceStore.getState().byInstanceId[instanceId]).toBeUndefined();
  });

  it("keeps explicit code/notepad intents and associations out of the preview route", async () => {
    const opener = createWorkspaceDocumentOpener();
    const code = await opener({
      workspaceId, workspaceInstanceId: instanceId,
      target: { kind: "root", rootId, path: "page.html" }, origin: "tree", editor: "code",
    });
    expect(code.kind).toBe("opened");
    expect(mocks.openOfflineHtml).not.toHaveBeenCalled();
    const notepad = await opener({
      workspaceId, workspaceInstanceId: instanceId,
      target: { kind: "root", rootId, path: "note.html" }, origin: "tree", editor: "notepad",
    });
    expect(notepad.kind).toBe("opened");
    const ui = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId);
    expect(ui.workspaceEntries[`root:${rootId}:page.html`]?.editor).toBe("code");
    expect(ui.workspaceEntries[`root:${rootId}:note.html`]?.editor).toBe("notepad");
    expect(mocks.openOfflineHtml).not.toHaveBeenCalled();

    // A saved notepad association keeps HTML out of preview; workspace
    // association routes it to the code editor.
    useFileOpenPreferences.setState({ associations: { html: "notepad" } });
    await opener({ workspaceId, workspaceInstanceId: instanceId, target: { kind: "root", rootId, path: "assoc-source.html" }, origin: "tree" });
    useFileOpenPreferences.setState({ associations: { html: "workspace" } });
    await opener({ workspaceId, workspaceInstanceId: instanceId, target: { kind: "root", rootId, path: "assoc-code.html" }, origin: "tree" });
    expect(mocks.openOfflineHtml).not.toHaveBeenCalled();
    const after = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId);
    expect(after.workspaceEntries[`root:${rootId}:assoc-source.html`]?.editor).toBe("notepad");
    expect(after.workspaceEntries[`root:${rootId}:assoc-code.html`]?.editor).toBe("code");
  });

  it("leaves no source association behind when the first HTML read is cancelled", async () => {
    const controller = new AbortController();
    const target = { kind: "root" as const, rootId, path: "page.html" };
    const ui = () => selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId);
    let entered!: () => void;
    let release!: () => void;
    const reading = new Promise<void>((resolve) => { entered = resolve; });
    const finish = new Promise<void>((resolve) => { release = resolve; });
    const open = createWorkspaceDocumentOpener({
      getRoots: () => [{ id: rootId, kind: "folder", path: "/atlas", name: "atlas" }],
      openCodeFile: async (_file, options) => {
        entered();
        await finish;
        expect(options.isCurrent?.()).toBe(false);
        return null;
      },
    });
    const request = { workspaceId, workspaceInstanceId: instanceId, target, origin: "tree" as const };
    const pending = open({ ...request, editor: "code", signal: controller.signal });
    await reading;
    expect(ui().workspaceEntries).toEqual({});
    expect(workspaceDocumentSessions.list()).toEqual([]);
    controller.abort();
    release();
    expect(await pending).toEqual({ kind: "cancelled" });
    expect(ui().openOrder).toEqual([]);
    expect(ui().workspaceEntries).toEqual({});
    expect(workspaceDocumentSessions.list()).toEqual([]);
    expect(await open(request)).toMatchObject({ kind: "html-preview", ownerId: "tab-html" });
    expect(mocks.openOfflineHtml).toHaveBeenCalledTimes(1);
  });

  it.each(["notepad", "code"] as const)("keeps a concurrent read-only %s owner", async (editor) => {
    const open = createWorkspaceDocumentOpener({
      getRoots: () => [{ id: rootId, kind: "folder", path: "/atlas", name: "atlas" }],
      openCodeFile: async (_file, options) => {
        expect(options.isCurrent?.()).toBe(true);
        workspaceDocumentSessions.claim({
          path: "/atlas/page.html", docKey: "/atlas/page.html", editor, readOnlyReason: "attachment",
        });
        expect(options.isCurrent?.()).toBe(false);
        return null;
      },
    });
    const result = await open({
      workspaceId, workspaceInstanceId: instanceId, origin: "tree", editor: "code",
      target: { kind: "root", rootId, path: "page.html" },
    });
    expect(result.kind).toBe("stale");
    expect(selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId).workspaceEntries).toEqual({});
    expect(workspaceDocumentSessions.list()).toMatchObject([{ editor, readOnlyReason: "attachment" }]);
  });

  it("publishes the first claim with the code tab and keeps its view on reuse", async () => {
    let published = 0;
    const key = `root:${rootId}:page.html`;
    const ui = () => selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId);
    const open = createWorkspaceDocumentOpener({
      getRoots: () => [{ id: rootId, kind: "folder", path: "/atlas", name: "atlas" }],
      openCodeFile: async (_file, options) => {
        if (!published) {
          expect(ui().workspaceEntries[key]).toBeUndefined();
          expect(options.isCurrent?.()).toBe(true);
          options.beforeGroupPublish?.();
          expect(ui().workspaceEntries[key]?.editor).toBe("code");
          expect(workspaceDocumentSessions.get("/atlas/page.html")?.getSnapshot().editor).toBe("code");
          useCodeWorkspaceStore.getState().updateEditorGroup(instanceId, "primary", (group) => ({
            ...group, activeKey: key, openOrder: [key],
          }));
        }
        published++;
        return { canonicalFileKey: key, groupId: "primary", error: null };
      },
    });
    const request = {
      workspaceId, workspaceInstanceId: instanceId, origin: "tree" as const,
      target: { kind: "root" as const, rootId, path: "page.html" },
    };
    const first = await open({ ...request, editor: "code" });
    expect(first.kind).toBe("opened");
    const viewId = ui().workspaceEntries[key]?.viewIdByGroup?.primary;
    expect(viewId).toBeTruthy();
    expect(await open(request)).toMatchObject({ kind: "reused", viewId });
    expect(ui().openOrder).toEqual([key]);
    expect(workspaceDocumentSessions.list()).toHaveLength(1);
    expect(mocks.openOfflineHtml).not.toHaveBeenCalled();
  });

  it("reports stale without opening when the request is no longer current", async () => {
    const opener = createWorkspaceDocumentOpener();
    const outcome = await opener({
      workspaceId, workspaceInstanceId: instanceId,
      target: { kind: "root", rootId, path: "page.html" }, origin: "tree", isCurrent: () => false,
    });
    expect(outcome).toEqual({ kind: "stale" });
    expect(mocks.openOfflineHtml).not.toHaveBeenCalled();
    expect(useCodeWorkspaceStore.getState().byInstanceId[instanceId]).toBeUndefined();
  });

  it.each(["select", "abort", "rebuild", "different view", "different owner"] as const)(
    "separates the visible loading tab from selection after %s", async (change) => {
      const key = `root:${rootId}:page.html`;
      const controller = new AbortController();
      const open = createWorkspaceDocumentOpener({
        getRoots: () => [{ id: rootId, kind: "folder", path: "/atlas", name: "atlas" }],
        openCodeFile: async (_file, options) => {
          options.beforeGroupPublish?.();
          const store = useCodeWorkspaceStore.getState();
          store.updateEditorGroup(instanceId, "primary", (group) => ({
            ...group, activeKey: key, openOrder: [key],
          }));
          expect(options.isCurrent?.()).toBe(true);
          expect(options.canFinishPublishedRead?.()).toBe(true);
          if (change === "abort") controller.abort();
          if (change === "rebuild") clearWorkspaceOpenSequences(instanceId);
          if (change === "different view") {
            const tab = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId).workspaceEntries[key]!;
            store.upsertWorkspaceEntry(instanceId, { ...tab, viewIdByGroup: { primary: "new-view" } });
          }
          if (change === "different owner") {
            workspaceDocumentSessions.clear();
            workspaceDocumentSessions.claim({
              docKey: "/atlas/page.html", path: "/atlas/page.html", editor: "code",
            });
          }
          nextGroupOpenSequence(instanceId, "primary");
          expect(options.isCurrent?.()).toBe(false);
          expect(options.canFinishPublishedRead?.()).toBe(change === "select");
          return null;
        },
      });
      const outcome = await open({
        workspaceId, workspaceInstanceId: instanceId, origin: "tree", editor: "code",
        target: { kind: "root", rootId, path: "page.html" }, signal: controller.signal,
      });
      expect(outcome.kind).toBe(change === "abort" ? "cancelled" : "stale");
    },
  );
});
