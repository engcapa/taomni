import { beforeEach, describe, expect, it, vi } from "vitest";
import { guardViewerClose, confirmViewerExit, saveViewerChanges, trackModuleDocumentDraft, viewerHasChanges } from "./closeGuard";
import { useDocumentStore } from "../../stores/documentStore";
import { viewerReadText, viewerStat } from "../viewer";
import { notepadBackupWrite } from "../notepad/ipc";
import { alertAppDialog } from "../appDialogs";
vi.mock("../viewer", async (original) => ({ ...await original<typeof import("../viewer")>(), viewerStat: vi.fn(), viewerReadText: vi.fn() }));
vi.mock("../notepad/ipc", () => ({
  notepadBackupList: vi.fn(async () => []),
  notepadBackupWrite: vi.fn(),
  notepadBackupPrune: vi.fn(async () => {}),
}));
vi.mock("../appDialogs", async (original) => ({
  ...await original<typeof import("../appDialogs")>(),
  alertAppDialog: vi.fn(async () => {}),
}));
const path = "/test.txt";
const draftPath = "untitled:close-test";
const backup = { id: "backup", docId: draftPath, path: null, name: "Draft.txt", encoding: "UTF-8", bom: false,
  eol: "LF", savedHash: "", updatedAt: 1, size: 10 };
beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(notepadBackupWrite).mockResolvedValue(backup);
  localStorage.clear(); useDocumentStore.setState({ documents: {}, moduleDrafts: {}, closeRequest: undefined });
  vi.mocked(viewerStat).mockResolvedValue({ path, size: 3, mtime: 1, mime: "text/plain", isFile: true });
  vi.mocked(viewerReadText).mockResolvedValue({ path, content: "old", hash: "hash", encoding: "UTF-8", bom: false, eol: "LF", mtime: 1, size: 3, truncated: false });
});
describe("viewer closing and application exit", () => {
  it("closes an untitled draft after saving the latest text without prompting", async () => {
    const store = useDocumentStore.getState();
    store.createUntitled(draftPath, { content: "first edit" });
    let finishWrite!: () => void;
    vi.mocked(notepadBackupWrite).mockImplementationOnce(() => new Promise((resolve) => {
      finishWrite = () => resolve(backup);
    }));
    const proceed = vi.fn();
    guardViewerClose([draftPath], proceed);
    expect(useDocumentStore.getState().closeRequest).toBeUndefined();
    expect(proceed).not.toHaveBeenCalled();
    expect(notepadBackupWrite).toHaveBeenCalledOnce();

    guardViewerClose([draftPath], vi.fn());
    expect(notepadBackupWrite).toHaveBeenCalledOnce();
    store.edit(draftPath, "edit during backup");
    finishWrite();
    await vi.waitFor(() => expect(proceed).toHaveBeenCalledOnce());
    expect(notepadBackupWrite).toHaveBeenLastCalledWith(expect.objectContaining({
      docId: draftPath, path: null, content: "edit during backup",
    }));
  });

  it("keeps the draft open on a write failure and permits a retry", async () => {
    useDocumentStore.getState().createUntitled(draftPath, { content: "keep this" });
    vi.mocked(notepadBackupWrite).mockRejectedValueOnce(new Error("disk full"));
    const proceed = vi.fn();
    const cancel = vi.fn();
    guardViewerClose([draftPath], proceed, cancel);
    await vi.waitFor(() => expect(cancel).toHaveBeenCalledOnce());
    expect(proceed).not.toHaveBeenCalled();
    expect(useDocumentStore.getState().documents[draftPath]).toMatchObject({ content: "keep this", dirty: true });
    expect(alertAppDialog).toHaveBeenCalledWith(expect.objectContaining({ message: expect.stringContaining("disk full") }));

    guardViewerClose([draftPath], proceed);
    await vi.waitFor(() => expect(proceed).toHaveBeenCalledOnce());
    expect(useDocumentStore.getState().closeRequest).toBeUndefined();
  });

  it("only asks about the named file in a mixed close and keeps the draft after confirmation", async () => {
    const store = useDocumentStore.getState();
    await store.open(path);
    store.edit(path, "mine");
    store.createUntitled(draftPath, { content: "draft text" });
    const proceed = vi.fn();
    const cancel = vi.fn();
    guardViewerClose([path, draftPath], proceed, cancel);
    expect(useDocumentStore.getState().closeRequest?.paths).toEqual([path]);
    expect(notepadBackupWrite).not.toHaveBeenCalled();
    expect(proceed).not.toHaveBeenCalled();

    const request = useDocumentStore.getState().closeRequest!;
    useDocumentStore.setState({ closeRequest: undefined });
    request.cancel?.();
    expect(cancel).toHaveBeenCalledOnce();
    expect(notepadBackupWrite).not.toHaveBeenCalled();
    expect(proceed).not.toHaveBeenCalled();

    guardViewerClose([path, draftPath], proceed, cancel);
    const confirmed = useDocumentStore.getState().closeRequest!;
    store.discard(path);
    useDocumentStore.setState({ closeRequest: undefined });
    confirmed.proceed();
    await vi.waitFor(() => expect(proceed).toHaveBeenCalledOnce());
    expect(notepadBackupWrite).toHaveBeenCalledWith(expect.objectContaining({ docId: draftPath, content: "draft text" }));
  });

  it("retains the untitled draft at application exit without a draft prompt", async () => {
    useDocumentStore.getState().createUntitled(draftPath, { content: "exit draft" });
    const exit = confirmViewerExit();
    expect(useDocumentStore.getState().closeRequest).toBeUndefined();
    await expect(exit).resolves.toBe(true);
    expect(notepadBackupWrite).toHaveBeenCalledWith(expect.objectContaining({ docId: draftPath, content: "exit draft" }));
  });

  it("keeps unsaved edits to an existing Notepad file at application exit", async () => {
    const store = useDocumentStore.getState();
    await store.open(path);
    store.edit(path, "unsaved named draft");

    const exit = confirmViewerExit([{ path, kind: "text", mode: "taomni", source: "local" }]);
    expect(useDocumentStore.getState().closeRequest).toBeUndefined();
    await expect(exit).resolves.toBe(true);
    expect(localStorage.getItem("taomni.viewer.drafts.v1")).toContain("unsaved named draft");
    expect(useDocumentStore.getState().documents[path]).toMatchObject({ savedContent: "old", dirty: true });
  });

  it("defers mutation until save/discard and preserves cancel", async () => {
    await useDocumentStore.getState().open(path); useDocumentStore.getState().edit(path, "mine");
    const proceed = vi.fn(), cancel = vi.fn();
    guardViewerClose([path], proceed, cancel);
    expect(proceed).not.toHaveBeenCalled();
    const request = useDocumentStore.getState().closeRequest!;
    expect(request.paths).toEqual([path]); request.cancel?.();
    expect(cancel).toHaveBeenCalledOnce(); expect(useDocumentStore.getState().documents[path].dirty).toBe(true);
    useDocumentStore.setState({ closeRequest: undefined });
    useDocumentStore.getState().discard(path); guardViewerClose([path], proceed);
    expect(proceed).toHaveBeenCalledOnce();
  });
  it("cancels an exit when another close prompt already owns the document", async () => {
    await useDocumentStore.getState().open(path); useDocumentStore.getState().edit(path, "mine");
    guardViewerClose([path], vi.fn());
    await expect(confirmViewerExit()).resolves.toBe(false);
  });

  it("guards a module draft and preserves it when Save a copy is cancelled", async () => {
    const path = "/document.pdf";
    const save = vi.fn().mockResolvedValue(false);
    const release = trackModuleDocumentDraft({ path, save, discard: vi.fn() });
    const proceed = vi.fn();
    guardViewerClose([path], proceed);
    expect(proceed).not.toHaveBeenCalled();
    expect(useDocumentStore.getState().closeRequest?.paths).toEqual([path]);
    await expect(saveViewerChanges(path)).resolves.toBe(false);
    expect(save).toHaveBeenCalledOnce();
    expect(viewerHasChanges(path)).toBe(true);
    release();
    expect(viewerHasChanges(path)).toBe(false);
  });

  it("closes a second Office view without resolving the owner's draft", () => {
    const owner = { path: "/shared.xlsx", kind: "document" as const };
    const preview = { ...owner };
    const discard = vi.fn();
    const release = trackModuleDocumentDraft({ path: owner.path, owner, save: vi.fn(), discard });
    const proceed = vi.fn();

    guardViewerClose([preview], proceed);
    expect(proceed).toHaveBeenCalledOnce();
    expect(useDocumentStore.getState().closeRequest).toBeUndefined();
    expect(discard).not.toHaveBeenCalled();
    expect(viewerHasChanges(owner)).toBe(true);

    guardViewerClose([preview, owner], proceed);
    expect(proceed).toHaveBeenCalledOnce();
    expect(useDocumentStore.getState().closeRequest?.paths).toEqual([owner.path]);
    release();
  });

  it("prompts for untitled and local Notepad drafts when promptDraft is set", () => {
    const store = useDocumentStore.getState();
    store.createUntitled(draftPath, { content: "explorer untitled" });
    const viewer = { path: draftPath, kind: "text" as const, mode: "notepad" as const, source: "local" as const, untitled: true };
    const proceed = vi.fn();
    const cancel = vi.fn();
    guardViewerClose([{ viewer, promptDraft: true }], proceed, cancel);
    expect(proceed).not.toHaveBeenCalled();
    expect(notepadBackupWrite).not.toHaveBeenCalled();
    expect(useDocumentStore.getState().closeRequest?.paths).toEqual([draftPath]);
    useDocumentStore.getState().closeRequest?.cancel?.();
    expect(cancel).toHaveBeenCalledOnce();
  });
});
