import { StrictMode } from "react";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ViewerShell } from "./ViewerShell";
import { ViewerCloseDialog } from "./ViewerDialogs";
import { useDocumentStore } from "../../stores/documentStore";
import { useAppStore } from "../../stores/appStore";
import { AppDialogProvider } from "../../lib/appDialogs";
import type { FileViewerTabInfo } from "../../types";
import { guardViewerClose, trackModuleDocumentDraft } from "../../lib/openFile/closeGuard";
import { viewerReadText, viewerStat, viewerWriteText } from "../../lib/viewer";
import * as viewerApi from "../../lib/viewer";
import * as runtime from "../../lib/runtime";
import { offlineHtml } from "../../lib/openFile/offlineHtml";
vi.mock("../../lib/viewer", async (original) => ({ ...await original<typeof import("../../lib/viewer")>(), viewerStat: vi.fn(), viewerReadText: vi.fn(), viewerWriteText: vi.fn() }));
const backups = vi.hoisted(() => new Map<string, { entry: { id: string; docId: string; path: string | null; name: string; encoding: string; bom: boolean; eol: string; savedHash: string; updatedAt: number; size: number }; content: string }[]>());
vi.mock("../../lib/notepad/ipc", () => {
  let sequence = 0;
  return {
    notepadBackupWrite: vi.fn(async (args: { docId: string; path: string | null; name: string; content: string; encoding: string; bom: boolean; eol: string; savedHash: string }) => {
      const entry = {
        id: `${args.docId}__${++sequence}`, docId: args.docId, path: args.path, name: args.name,
        encoding: args.encoding, bom: args.bom, eol: args.eol, savedHash: args.savedHash,
        updatedAt: Math.floor(Date.now() / 1000), size: args.content.length,
      };
      backups.set(args.docId, [...(backups.get(args.docId) ?? []), { entry, content: args.content }].slice(-9));
      return entry;
    }),
    notepadBackupList: vi.fn(async () => [...backups.values()].flat().map((item) => item.entry)),
    notepadBackupRead: vi.fn(async (id: string) => {
      for (const list of backups.values()) {
        const found = list.find((item) => item.entry.id === id);
        if (found) return found;
      }
      throw new Error(`not_found: ${id}`);
    }),
    notepadBackupPrune: vi.fn(async (docId: string) => { backups.delete(docId); }),
  };
});
import { notepadBackupWrite } from "../../lib/notepad/ipc";
const path = "/viewer.txt";
it("does not release the last source view while an offline preview still owns its temporary file", async () => {
  const source = { path: "/temp/copy.htm", source: "remote-temp" as const, readOnlyReason: "copy", kind: "text" as const };
  const snapshot = vi.spyOn(offlineHtml, "getSnapshot").mockReturnValue({
    documents: [], activeId: "ref", order: ["ref"], pending: [{
      ...source, id: "ref", generation: 3, name: "copy.htm",
    }],
  });
  const release = vi.spyOn(useDocumentStore.getState(), "release");
  try {
    const mounted = render(<ViewerShell viewer={source} />);
    await screen.findByTestId("viewer-readonly");
    mounted.unmount();
    await Promise.resolve();
    expect(release).not.toHaveBeenCalledWith(source.path);
    expect(useDocumentStore.getState().documents[source.path]).toBeDefined();
  } finally {
    snapshot.mockRestore();
    release.mockRestore();
  }
});
const viewer = { path, kind: "text" as const };
const addViewerTab = (fileViewer: FileViewerTabInfo = viewer) => useAppStore.setState({
  tabs: [{ id: "viewer", type: "file-viewer", fileViewer, title: fileViewer.path, closable: true }], activeTabId: "viewer",
});
const withDraftStorageUnavailable = () => {
  const originalSetItem = Storage.prototype.setItem;
  return vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key: string, value: string) {
    if (key === "taomni.viewer.drafts.v1") throw new DOMException("Quota exceeded", "QuotaExceededError");
    Reflect.apply(originalSetItem, this, [key, value]);
  });
};
beforeEach(() => {
  vi.clearAllMocks(); localStorage.clear(); useDocumentStore.setState({ documents: {}, moduleDrafts: {}, closeRequest: undefined });
  backups.clear();
  vi.mocked(viewerStat).mockResolvedValue({ path, size: 4, mtime: 1, mime: "text/plain", isFile: true });
  vi.mocked(viewerReadText).mockResolvedValue({ path, content: "disk", hash: "hash", encoding: "UTF-8", bom: false, eol: "LF", mtime: 1, size: 4, truncated: false });
  vi.mocked(viewerWriteText).mockResolvedValue({ hash: "saved", size: 5, mtime: 2 });
  addViewerTab();
});
afterEach(async () => { cleanup(); await Promise.resolve(); vi.restoreAllMocks(); });
describe("shared viewer lifecycle and close guard", () => {
  it("holds each native temporary HTML source until its own unmount and closes a late hold", async () => {
    vi.spyOn(runtime, "isTauriRuntime").mockReturnValue(true);
    const stale = vi.fn().mockResolvedValue(undefined);
    const current = vi.fn().mockResolvedValue(undefined);
    let finish!: (resource: { close: typeof stale }) => void;
    const retain = vi.spyOn(viewerApi, "viewerRetainTempHtml")
      .mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }))
      .mockResolvedValueOnce({ close: current });
    const temp = { ...viewer, path: "/temp/one.htm", source: "remote-temp" as const, readOnlyReason: "copy" };
    const next = { ...temp, path: "/temp/two.HTML" };
    const view = render(<ViewerShell viewer={temp} />);
    expect(retain).toHaveBeenCalledExactlyOnceWith(temp.path);
    expect(viewerReadText).not.toHaveBeenCalled();
    expect(screen.queryByTestId("viewer-editor")).toBeNull();
    view.rerender(<ViewerShell viewer={next} />);
    await screen.findByTestId("viewer-readonly");
    expect(retain).toHaveBeenLastCalledWith(next.path);
    await act(async () => { finish({ close: stale }); });
    expect(stale).toHaveBeenCalledTimes(1);
    expect(current).not.toHaveBeenCalled();
    expect(vi.mocked(viewerReadText).mock.calls.map(([file]) => file)).toEqual([next.path]);
    view.unmount();
    await waitFor(() => expect(current).toHaveBeenCalledTimes(1));
  });

  it("keeps a refused temporary registration out of the reader and leaves local HTML source independent", async () => {
    vi.spyOn(runtime, "isTauriRuntime").mockReturnValue(true);
    const retain = vi.spyOn(viewerApi, "viewerRetainTempHtml").mockRejectedValue(new Error("unregistered"));
    const temp = { ...viewer, path: "/temp/missing.htm", source: "remote-temp" as const, readOnlyReason: "copy" };
    const view = render(<ViewerShell viewer={temp} />);
    expect(await screen.findByRole("alert")).not.toHaveTextContent("unregistered");
    expect(viewerReadText).not.toHaveBeenCalled();
    const local = { ...viewer, path: "/docs/local.html", source: "local" as const };
    view.rerender(<ViewerShell viewer={local} />);
    await screen.findByTestId("viewer-editor");
    expect(retain).toHaveBeenCalledTimes(1);
    expect(vi.mocked(viewerReadText).mock.calls.map(([file]) => file)).toEqual([local.path]);
  });

  it("survives StrictMode replay and preserves document while another host remains", async () => {
    const mounted = render(<StrictMode><ViewerShell viewer={viewer} /><ViewerShell viewer={viewer} active={false} /></StrictMode>);
    await waitFor(() => expect(screen.getAllByTestId("viewer-editor")).toHaveLength(2));
    act(() => useDocumentStore.getState().edit(path, "draft"));
    mounted.rerender(<StrictMode><ViewerShell viewer={viewer} /></StrictMode>);
    await act(async () => { await Promise.resolve(); });
    expect(useDocumentStore.getState().documents[path].content).toBe("draft");
    mounted.unmount(); await Promise.resolve();
    expect(useDocumentStore.getState().documents[path]).toBeUndefined();
    expect(localStorage.getItem("taomni.viewer.drafts.v1")).toContain("draft");
  });
  it("keeps the viewer open when text is edited during a close save", async () => {
    const markdown = { path: "/viewer.md", kind: "markdown" as const };
    addViewerTab(markdown);
    render(<><ViewerShell viewer={markdown} /><ViewerCloseDialog /></>);
    await screen.findByTestId("viewer-status");
    act(() => {
      useDocumentStore.getState().edit(markdown.path, "first");
      useAppStore.getState().removeTab("viewer");
    });
    let finish!: () => void;
    vi.mocked(viewerWriteText).mockImplementationOnce(() => new Promise((resolve) => {
      finish = () => resolve({ hash: "first", size: 5, mtime: 2 });
    }));
    fireEvent.click(screen.getByTestId("viewer-close-save"));
    act(() => {
      useDocumentStore.getState().edit(markdown.path, "newer");
      finish();
    });
    expect(await screen.findByTestId("viewer-close-error")).toBeVisible();
    expect(useAppStore.getState().tabs).toHaveLength(1);
    expect(useDocumentStore.getState().documents[markdown.path]).toMatchObject({
      dirty: true, content: "newer", savedContent: "first",
    });
    fireEvent.click(screen.getByTestId("viewer-close-save"));
    await waitFor(() => expect(useAppStore.getState().tabs).toHaveLength(0));
  });
  it("lets the Markdown viewer cancel or discard a close request", async () => {
    // Workspace canvas hides the Sessions host; the shared close dialog must
    // portal out of that ancestor so a workspace dirty close remains visible.
    const markdown = { path: "/viewer.md", kind: "markdown" as const };
    addViewerTab(markdown);
    render(<><ViewerShell viewer={markdown} /><div style={{ display: "none" }}><ViewerCloseDialog /></div></>);
    await screen.findByTestId("viewer-status");
    act(() => { useDocumentStore.getState().edit(markdown.path, "draft"); useAppStore.getState().removeTab("viewer"); });
    expect(screen.getByTestId("viewer-close-dialog")).toBeVisible(); expect(useAppStore.getState().tabs).toHaveLength(1);
    const cancel = screen.getByTestId("viewer-close-cancel");
    expect(cancel).toHaveFocus();
    fireEvent.keyDown(cancel, { key: "Escape", isComposing: true });
    expect(screen.getByTestId("viewer-close-dialog")).toBeVisible();
    fireEvent.keyDown(cancel, { key: "Escape" });
    expect(useAppStore.getState().tabs).toHaveLength(1); expect(useDocumentStore.getState().documents[markdown.path].dirty).toBe(true);
    act(() => useAppStore.getState().removeTab("viewer"));
    fireEvent.click(screen.getByTestId("viewer-close-discard"));
    expect(useAppStore.getState().tabs).toHaveLength(0); expect(useDocumentStore.getState().documents[markdown.path].dirty).toBe(false);
  });
  it("keeps the module close prompt open when saving a copy is cancelled and allows a retry", async () => {
    const modulePath = "/document.pdf";
    const save = vi.fn().mockResolvedValueOnce(false).mockResolvedValueOnce(true);
    const proceed = vi.fn();
    trackModuleDocumentDraft({ path: modulePath, save, discard: vi.fn() });
    guardViewerClose([modulePath], proceed);

    render(<ViewerCloseDialog />);
    expect(screen.queryByTestId("viewer-close-keep-draft")).toBeNull();
    const saveButton = screen.getByTestId("viewer-close-save");
    fireEvent.click(saveButton);
    await waitFor(() => expect(saveButton).toBeEnabled());
    expect(screen.getByTestId("viewer-close-dialog")).toBeVisible();
    expect(proceed).not.toHaveBeenCalled();

    fireEvent.click(saveButton);
    await waitFor(() => expect(screen.queryByTestId("viewer-close-dialog")).toBeNull());
    expect(save).toHaveBeenCalledTimes(2);
    expect(proceed).toHaveBeenCalledOnce();
  });

  it("hands off a save conflict by dismissing the matching close request without closing the document", async () => {
    const modulePath = "/document.docx";
    const proceed = vi.fn();
    const cancel = vi.fn();
    const save = vi.fn<Parameters<typeof trackModuleDocumentDraft>[0]["save"]>(async (closing) => {
      expect(closing?.handOffConflict()).toBe(true);
      return false;
    });
    trackModuleDocumentDraft({ path: modulePath, save, discard: vi.fn() });
    guardViewerClose([modulePath], proceed, cancel);
    render(<ViewerCloseDialog />);

    fireEvent.click(screen.getByTestId("viewer-close-save"));
    await waitFor(() => expect(screen.queryByTestId("viewer-close-dialog")).toBeNull());
    expect(cancel).toHaveBeenCalledOnce();
    expect(proceed).not.toHaveBeenCalled();
    expect(useDocumentStore.getState().moduleDrafts[modulePath]).toBeDefined();
  });
  it("keeps a recovery draft while closing without writing the host file", async () => {
    render(<><ViewerShell viewer={viewer} /><ViewerCloseDialog /></>);
    await screen.findByTestId("viewer-editor");
    act(() => { useDocumentStore.getState().edit(path, "draft"); useAppStore.getState().removeTab("viewer"); });
    expect(screen.queryByTestId("viewer-close-dialog")).toBeNull();
    await waitFor(() => expect(useAppStore.getState().tabs).toHaveLength(0));
    expect(localStorage.getItem("taomni.viewer.drafts.v1")).toContain("draft");
    expect(viewerWriteText).not.toHaveBeenCalled();
  });
  it("restores a kept small draft when the tab is reopened", async () => {
    const first = render(<><ViewerShell viewer={viewer} /><ViewerCloseDialog /></>);
    await screen.findByTestId("viewer-editor");
    act(() => { useDocumentStore.getState().edit(path, "reopen draft"); useAppStore.getState().removeTab("viewer"); });
    await waitFor(() => expect(useAppStore.getState().tabs).toHaveLength(0));
    first.unmount();
    await act(async () => { await Promise.resolve(); });
    expect(useDocumentStore.getState().documents[path]).toBeUndefined();
    addViewerTab();
    render(<><ViewerShell viewer={viewer} /><ViewerCloseDialog /></>);
    await screen.findByTestId("viewer-editor");
    await waitFor(() => expect(useDocumentStore.getState().documents[path].content).toBe("reopen draft"));
    expect(useDocumentStore.getState().documents[path].restored).toBe(true);
    expect(screen.getByTestId("viewer-draft-restored")).toBeVisible();
  });
  it("falls back to a native Notepad snapshot when localStorage rejects the keep-draft write", async () => {
    render(<><ViewerShell viewer={viewer} /><ViewerCloseDialog /></>);
    await screen.findByTestId("viewer-editor");
    const setItem = withDraftStorageUnavailable();
    try {
      act(() => { useDocumentStore.getState().edit(path, "native fallback draft"); useAppStore.getState().removeTab("viewer"); });
      await waitFor(() => expect(useAppStore.getState().tabs).toHaveLength(0));
    } finally {
      setItem.mockRestore();
    }
    expect(notepadBackupWrite).toHaveBeenCalledWith(expect.objectContaining({ docId: path, content: "native fallback draft" }));
    expect(useAppStore.getState().tabs).toHaveLength(0);
    expect(viewerWriteText).not.toHaveBeenCalled();
  });
  it("restores an untitled draft directly into the dirty editor", async () => {
    const id = "untitled:quiet-recovery";
    useDocumentStore.getState().createUntitled(id, { content: "Unfiled notes", dirty: true });
    useDocumentStore.getState().release(id);
    render(<ViewerShell viewer={{ path: id, kind: "text", untitled: true }} host="explorer" />);
    await waitFor(() => expect(screen.getByTestId("viewer-editor")).toHaveTextContent("Unfiled notes"));
    expect(screen.getByTestId("file-viewer")).toHaveAttribute("data-dirty", "true");
    expect(screen.queryByTestId("viewer-draft-restored")).toBeNull();
    expect(viewerWriteText).not.toHaveBeenCalled();
  });
  it("expires the recovery notice once across document hosts and preserves an unresolved disk conflict", async () => {
    await useDocumentStore.getState().open(path);
    useDocumentStore.getState().edit(path, "local draft");
    useDocumentStore.getState().release(path);
    vi.mocked(viewerReadText).mockResolvedValue({
      path, content: "external", hash: "external-hash", encoding: "UTF-8", bom: false,
      eol: "LF", mtime: 2, size: 8, truncated: false,
    });
    await useDocumentStore.getState().open(path);
    vi.useFakeTimers();
    try {
      const mounted = render(<ViewerShell viewer={viewer} active={false} />);
      expect(screen.queryByTestId("viewer-draft-restored")).toBeNull();
      mounted.rerender(<ViewerShell viewer={viewer} />);
      expect(screen.getByTestId("viewer-draft-restored")).toBeVisible();
      act(() => vi.advanceTimersByTime(3999));
      expect(screen.getByTestId("viewer-draft-restored")).toBeVisible();
      act(() => vi.advanceTimersByTime(1));
      expect(screen.queryByTestId("viewer-draft-restored")).toBeNull();
      mounted.rerender(<><ViewerShell viewer={viewer} active={false} /><ViewerShell viewer={viewer} /></>);
      expect(screen.queryByTestId("viewer-draft-restored")).toBeNull();
      expect(screen.getAllByTestId("viewer-conflict").at(-1)).toBeVisible();
      expect(useDocumentStore.getState().documents[path]).toMatchObject({ dirty: true, content: "local draft", external: { content: "external" } });
      expect(viewerWriteText).not.toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });
  it("reports a failed draft write and keeps the Notepad file open", async () => {
    render(<AppDialogProvider><ViewerShell viewer={viewer} /><ViewerCloseDialog /></AppDialogProvider>);
    await screen.findByTestId("viewer-editor");
    const setItem = withDraftStorageUnavailable();
    const write = vi.mocked(notepadBackupWrite);
    const originalWrite = write.getMockImplementation()!;
    write.mockRejectedValue(new Error("io: disk full"));
    try {
      act(() => { useDocumentStore.getState().edit(path, "unsavable draft"); useAppStore.getState().removeTab("viewer"); });
      const alert = await screen.findByRole("alertdialog");
      expect(alert).toHaveTextContent(/disk full/);
    } finally {
      write.mockImplementation(originalWrite);
      setItem.mockRestore();
    }
    expect(screen.queryByTestId("viewer-close-dialog")).toBeNull();
    expect(useAppStore.getState().tabs).toHaveLength(1);
    expect(useDocumentStore.getState().documents[path].dirty).toBe(true);
  });
});
