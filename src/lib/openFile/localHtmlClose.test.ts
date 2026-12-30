import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useDocumentStore } from "../../stores/documentStore";
import { localHtmlTransport, type LocalHtmlPreview, type LocalHtmlTransport } from "../ipc/localHtml";
import { viewerReleaseTemp } from "../viewer";
import * as runtime from "../runtime";
import { closeHtmlSelection } from "./localHtmlClose";
import {
  abortHtmlPrompt, resetOperationStateForTests, submitHtmlCloseDecision as decide,
  useHtmlClosePromptStore as prompt,
} from "./localHtmlClosePrompt";
import { LocalHtmlOwner } from "./localHtmlOwner";
import {
  defaultLocalHtmlUiState, loadLocalHtmlUiState, resetLocalHtmlTransferStateForTests,
  saveLocalHtmlUiState, takeLocalHtmlTransferUiState,
} from "./localHtmlTransferState";
import { documentPathKey } from "./pathIdentity";
import { attachViewerHost } from "./viewerHosts";

vi.mock("../viewer", async importOriginal => ({
  ...await importOriginal<typeof import("../viewer")>(),
  viewerReleaseTemp: vi.fn().mockResolvedValue(undefined),
}));
vi.mock("../notepad/persistence/backupQueue", () => ({
  getCoreNotepadBackupManager: () => ({
    releaseDoc: vi.fn(),
    pruneDoc: vi.fn().mockResolvedValue(undefined),
  }),
}));

const original = useDocumentStore.getState();
const store = useDocumentStore.getState;
const file = (id: string, extra?: Partial<LocalHtmlPreview>): LocalHtmlPreview => ({
  id, generation: 4, name: id + ".html", path: "/docs/" + id + ".html", source: "local",
  readOnlyReason: null, token: "secret-" + id, allowScripts: false,
  url: "http://taomni-preview.localhost/secret-" + id + "/" + id + ".html", ...extra,
});
const a = file("a");
const b = file("b");
const draft = (doc = a) => store().createUntitled(doc.path, { content: "draft " + doc.id, dirty: true });
const editor = (doc = a) => store().documents[documentPathKey(doc.path)];

async function setup(...docs: LocalHtmlPreview[]) {
  const detach = vi.fn<LocalHtmlTransport["detach"]>().mockResolvedValue(undefined);
  const close = vi.fn<LocalHtmlTransport["close"]>().mockResolvedValue(undefined);
  const closeMany = vi.fn<LocalHtmlTransport["closeMany"]>().mockResolvedValue(undefined);
  const owner = new LocalHtmlOwner({
    ...localHtmlTransport, detach, close, closeMany,
    attach: async () => ({ label: "main", instance: "current" }),
    snapshot: async () => docs, pending: async () => [],
  });
  await owner.synchronize();
  const snapshot = owner.getSnapshot();
  const busy = vi.fn();
  const run = (intent: "close" | "transfer" = "close", ids = docs.map(doc => doc.id)) =>
    closeHtmlSelection(owner, snapshot, ids, intent, busy);
  const release = vi.fn(original.release);
  const discard = vi.fn(original.discardIfVersion);
  useDocumentStore.setState({ release, discardIfVersion: discard });
  return { owner, snapshot, run, busy, release, discard, close, closeMany, detach };
}

beforeEach(() => {
  useDocumentStore.setState({ ...original, documents: {} }, true);
  vi.clearAllMocks();
});

afterEach(() => {
  abortHtmlPrompt();
  resetOperationStateForTests();
  resetLocalHtmlTransferStateForTests();
  useDocumentStore.setState(original, true);
  localStorage.clear();
  vi.restoreAllMocks();
});

describe("offline HTML close decisions", () => {
  it("keeps every draft if the second review is cancelled and rejects a competing move", async () => {
    const { run, closeMany, detach, discard, release } = await setup(a, b);
    draft();
    draft(b);
    const batch = run();
    expect(prompt.getState()).toMatchObject({ active: true, index: 0, intent: "close" });
    await expect(run("transfer")).resolves.toBe(false);
    decide("discard");
    await vi.waitFor(() => expect(prompt.getState().index).toBe(1));
    expect(prompt.getState().entries[1].path).toBe(b.path);
    expect(discard).not.toHaveBeenCalled();
    decide("cancel");
    await expect(batch).resolves.toBe(false);
    expect([editor().dirty, editor(b).dirty]).toEqual([true, true]);
    for (const fn of [closeMany, detach, release, discard]) expect(fn).not.toHaveBeenCalled();
    expect(prompt.getState().active).toBe(false);
  });

  it("delays discard and editor release until the exact group has closed", async () => {
    const { run, closeMany, busy, discard, release } = await setup(a, b);
    const version = draft().revision;
    let finish!: () => void;
    closeMany.mockImplementationOnce(() => new Promise<void>(resolve => { finish = resolve; }));
    const batch = run();
    decide("discard");
    await vi.waitFor(() => expect(closeMany).toHaveBeenCalled());
    expect(closeMany.mock.calls[0][1]).toEqual([a, b]);
    expect(busy.mock.calls).toEqual([[true]]);
    expect(editor().dirty).toBe(true);
    expect(discard).not.toHaveBeenCalled();
    expect(release).not.toHaveBeenCalled();
    finish();
    await expect(batch).resolves.toBe(true);
    expect(discard).toHaveBeenCalledWith(a.path, version);
    expect(release).toHaveBeenCalledWith(a.path);
    expect(editor()).toBeUndefined();
    expect(busy.mock.calls).toEqual([[true], [false]]);
  });

  it("keeps any newer source edit made during the close receipt", async () => {
    const { run, close, discard, release } = await setup(a);
    const version = draft().revision;
    close.mockImplementationOnce(async () => store().edit(a.path, "late edit"));
    const closing = run();
    decide("discard");
    await expect(closing).resolves.toBe(true);
    expect(discard).toHaveBeenCalledWith(a.path, version);
    expect(release).not.toHaveBeenCalled();
    expect(editor()).toMatchObject({ dirty: true, content: "late edit" });
  });

  it("keeps a failed save in the original prompt and retries before closing", async () => {
    const { run, close, release, discard } = await setup(a);
    const doc = draft();
    const save = vi.fn().mockRejectedValueOnce(new Error("hash_mismatch"))
      .mockImplementationOnce(async () => {
        useDocumentStore.setState({ documents: { [doc.key]: { ...doc, dirty: false } } });
      });
    useDocumentStore.setState({ save });
    const closing = run();
    const id = prompt.getState().operationId;
    decide("save");
    await vi.waitFor(() => expect(prompt.getState()).toMatchObject({
      operationId: id, active: true, error: { kind: "conflict" }, pending: null,
    }));
    expect(close).not.toHaveBeenCalled();
    expect(editor().dirty).toBe(true);
    decide("save");
    await expect(closing).resolves.toBe(true);
    expect(save.mock.calls).toEqual([[a.path], [a.path]]);
    expect(close).toHaveBeenCalledTimes(1);
    expect(discard).not.toHaveBeenCalled();
    expect(release).toHaveBeenCalledWith(a.path);
  });

  it.each(["edit", "activate", "reorder", "lock"] as const)(
    "cannot apply a decision to changed state after %s", async change => {
      const { run, owner, closeMany, discard } = await setup(a, b);
      draft();
      const closing = run();
      if (change === "edit") store().edit(a.path, "new");
      if (change === "activate") owner.activate(b.id);
      if (change === "reorder") owner.reorder(b.id, a.id, false);
      if (change === "lock") owner.invalidate();
      decide("discard");
      await expect(closing).rejects.toMatchObject({ code: "STALE_OWNER" });
      expect(closeMany).not.toHaveBeenCalled();
      expect(discard).not.toHaveBeenCalled();
      expect(editor().dirty).toBe(true);
      expect(prompt.getState().active).toBe(false);
    },
  );

  it("defers review and release when a remaining preview shares the editor", async () => {
    const other = file("other", { path: a.path, name: a.name, source: "workspace" });
    const { run, release, close, owner } = await setup(a, other);
    draft();
    await expect(run("close", [a.id])).resolves.toBe(true);
    expect(close).toHaveBeenCalledWith(expect.anything(), a);
    expect(owner.getSnapshot().documents).toEqual([other]);
    expect(editor().dirty).toBe(true);
    expect(release).not.toHaveBeenCalled();
  });

  it("rejects duplicate, missing and stale document selections before prompting", async () => {
    const { owner, run, close, closeMany } = await setup(a, b);
    draft();
    for (const ids of [[], ["a", "a"], ["missing"], ["b", "missing"]]) {
      await expect(run("close", ids)).resolves.toBe(false);
    }
    owner.activate("b");
    await expect(run()).resolves.toBe(false);
    expect(prompt.getState().active).toBe(false);
    expect(close).not.toHaveBeenCalled();
    expect(closeMany).not.toHaveBeenCalled();
  });
});

describe("offline HTML transfer rollback", () => {
  it("rolls back the handoff on native refusal and keeps the source state for retry", async () => {
    const { run, detach, discard, release } = await setup(a);
    draft();
    saveLocalHtmlUiState(a.id, {
      ...defaultLocalHtmlUiState(), device: "mobile", split: true, lastGeneration: a.generation,
      consoleEntries: [{ id: 1, level: "error", message: "private" }],
    });
    detach.mockRejectedValueOnce({ code: "UNAVAILABLE" });
    const move = run("transfer");
    expect(prompt.getState().intent).toBe("transfer");
    decide("discard");
    await expect(move).rejects.toMatchObject({ code: "UNAVAILABLE" });
    expect(takeLocalHtmlTransferUiState(a.id)).toBeNull();
    expect(loadLocalHtmlUiState(a.id)).toMatchObject({ split: true, device: "mobile" });
    expect(editor().dirty).toBe(true);
    expect(discard).not.toHaveBeenCalled();
    expect(release).not.toHaveBeenCalled();
    const retry = run("transfer");
    decide("discard");
    await expect(retry).resolves.toBe(true);
    expect(takeLocalHtmlTransferUiState(a.id)).toEqual({ device: "mobile", zoom: 100, split: true, showConsole: false });
    expect(editor()).toBeUndefined();
  });

  it.each(["remote-temp", "mail-attachment"] as const)(
    "cannot overwrite or release a %s source while handing off the read-only copy", async source => {
      const doc = file("restricted", { source, readOnlyReason: source === "mail-attachment" ? source : "copy" });
      const { run, release, detach } = await setup(doc);
      draft(doc);
      const move = run("transfer");
      expect(prompt.getState().entries[0]).toMatchObject({ readOnly: true, canSave: false });
      decide("save");
      expect(prompt.getState().error?.kind).toBe("readOnly");
      expect(detach).not.toHaveBeenCalled();
      decide("discard");
      await expect(move).resolves.toBe(true);
      expect(release).not.toHaveBeenCalled();
      expect(viewerReleaseTemp).not.toHaveBeenCalled();
    },
  );

  it.each(["close", "transfer"] as const)("clears temporary source memory after a native %s without a second path release", async intent => {
    vi.spyOn(runtime, "isTauriRuntime").mockReturnValue(true);
    const doc = file("registered", { source: "remote-temp", readOnlyReason: "copy" });
    const { run } = await setup(doc);
    const key = documentPathKey(doc.path);
    store().createUntitled(doc.path, { content: "retained source", dirty: false });
    useDocumentStore.setState({ documents: { [key]: { ...editor(doc), readOnly: true, readOnlyReason: "copy" } } });
    expect(editor(doc).content).toBe("retained source");
    await expect(run(intent)).resolves.toBe(true);
    expect(editor(doc)).toBeUndefined();
    expect(viewerReleaseTemp).not.toHaveBeenCalled();
  });

  it("releases an unopened temporary copy only after final close", async () => {
    const doc = file("temp", { source: "remote-temp", readOnlyReason: "copy" });
    const { run, close } = await setup(doc);
    close.mockRejectedValueOnce({ code: "UNAVAILABLE" });
    await expect(run()).rejects.toMatchObject({ code: "UNAVAILABLE" });
    expect(viewerReleaseTemp).not.toHaveBeenCalled();
    await expect(run()).resolves.toBe(true);
    expect(viewerReleaseTemp).toHaveBeenCalledExactlyOnceWith(doc.path);
  });

  it("keeps a copy that is still attached to a source viewer", async () => {
    const doc = file("temp", { source: "remote-temp", readOnlyReason: "copy" });
    const { run, release } = await setup(doc);
    const done = vi.fn();
    const other = attachViewerHost(documentPathKey(doc.path), done);
    try {
      await expect(run()).resolves.toBe(true);
      expect(viewerReleaseTemp).not.toHaveBeenCalled();
      expect(release).not.toHaveBeenCalled();
    } finally {
      other();
      await Promise.resolve();
    }
    expect(done).toHaveBeenCalledOnce();
  });
});
