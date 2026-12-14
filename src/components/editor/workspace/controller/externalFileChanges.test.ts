import { describe, expect, it, vi } from "vitest";
import { makeLoadingFile, type OpenFileState } from "../codeWorkspaceModel";
import { createRestoreEchoSuppressor } from "../refactorRecoveryController";
import { createHandleExternalFileChange, type HandleExternalFileChangeContext } from "./externalFileChanges";
import type { ExternalDiskSnapshot } from "./model";

function deferred<T>() {
  let resolve!: (value: T | PromiseLike<T>) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function scenario(dirty = false, options?: { deleteRetryDelayMs?: number }) {
  const file: OpenFileState = {
    ...makeLoadingFile({ kind: "root", rootId: "app", path: "Main.java" }, [], []),
    loading: false,
    text: dirty ? "local draft" : "saved",
    savedText: "saved",
    hash: "saved-hash",
    mtime: 1,
    dirty,
  };
  const disk: ExternalDiskSnapshot = {
    text: "saved",
    hash: "saved-hash",
    eol: "LF",
    encoding: "UTF-8",
    bom: false,
    mtime: 2,
    size: 5,
  };
  const openFilesRef = { current: { [file.key]: file } as Record<string, OpenFileState> };
  const context: HandleExternalFileChangeContext = {
    workspaceStyleControllerRef: { current: { invalidate: vi.fn() } } as unknown as HandleExternalFileChangeContext["workspaceStyleControllerRef"],
    semanticIndex: { invalidate: vi.fn() } as unknown as HandleExternalFileChangeContext["semanticIndex"],
    openFilesRef,
    absolutePathForOpenFile: (candidate) => `C:/repo/${candidate.path}`,
    refreshTree: vi.fn(),
    restoreEchoSuppressorRef: { current: createRestoreEchoSuppressor() },
    setStatusMessage: vi.fn(),
    enqueueExternalFileConflict: vi.fn(),
    applyDiskSnapshot: vi.fn(),
    setOpenFiles: (update) => {
      openFilesRef.current = typeof update === "function" ? update(openFilesRef.current) : update;
    },
    readDiskSnapshot: vi.fn(async () => disk),
    deleteRetryDelayMs: options?.deleteRetryDelayMs ?? 15,
  };
  const change = { workspaceId: "workspace", path: "C:/repo/Main.java", type: 3 as const };
  return { file, disk, context, change, handle: createHandleExternalFileChange(context) };
}

describe("external file notifications after atomic replacement", () => {
  it.each([false, true])("preserves an accepted disk snapshot and a dirty=%s buffer after a delayed delete echo", async (dirty) => {
    const { context, change, handle, file } = scenario(dirty);
    await handle(change);
    expect(context.openFilesRef.current[file.key]).toMatchObject({ text: file.text, dirty, error: null, mtime: 2 });
    expect(context.setStatusMessage).not.toHaveBeenCalled();
    expect(context.enqueueExternalFileConflict).not.toHaveBeenCalled();
    expect(context.semanticIndex.invalidate).not.toHaveBeenCalled();
  });

  it("rechecks a transient missing Java file during creation", async () => {
    const { context, change, handle, file } = scenario();
    vi.mocked(context.readDiskSnapshot).mockRejectedValueOnce(new Error("File not found"));
    await handle(change);
    expect(context.openFilesRef.current[file.key].error).toBeNull();
    expect(context.setStatusMessage).not.toHaveBeenCalled();
  });

  it("reloads a clean buffer when the replacement contains new bytes", async () => {
    const { context, change, handle, disk, file } = scenario();
    Object.assign(disk, { text: "external replacement", hash: "external-hash" });
    await handle(change);
    expect(context.applyDiskSnapshot).toHaveBeenCalledWith(file, disk);
    expect(context.setStatusMessage).toHaveBeenCalledWith(expect.stringContaining("Reloaded"));
  });

  it("offers conflict recovery when replacement bytes differ from a local draft", async () => {
    const { context, change, handle, disk, file } = scenario(true);
    Object.assign(disk, { text: "external replacement", hash: "external-hash" });
    await handle(change);
    expect(context.enqueueExternalFileConflict).toHaveBeenCalledWith(file, disk);
    expect(context.applyDiskSnapshot).not.toHaveBeenCalled();
  });

  it.each([false, true])("keeps a genuinely deleted dirty=%s buffer recoverable", async (dirty) => {
    const { context, change, handle, file } = scenario(dirty);
    vi.mocked(context.readDiskSnapshot).mockRejectedValue(new Error("File not found"));
    await handle(change);
    expect(context.openFilesRef.current[file.key].text).toBe(file.text);
    expect(context.setStatusMessage).toHaveBeenCalledWith(expect.stringContaining("deleted on disk"));
    if (dirty) expect(context.enqueueExternalFileConflict).toHaveBeenCalledWith(file, null);
    else expect(context.openFilesRef.current[file.key].error).toContain("deleted on disk");
  });

  it("does not resurrect a buffer closed while verifying a delete notification", async () => {
    const { context, change, handle, file, disk } = scenario();
    vi.mocked(context.readDiskSnapshot).mockImplementation(async () => {
      delete context.openFilesRef.current[file.key];
      return disk;
    });
    await handle(change);
    expect(context.openFilesRef.current[file.key]).toBeUndefined();
    expect(context.setStatusMessage).not.toHaveBeenCalled();
  });

  it("preserves deletion warning and newly typed characters when typing during the first read", async () => {
    const { context, change, handle, file } = scenario(false);
    const firstRead = deferred<ExternalDiskSnapshot>();
    vi.mocked(context.readDiskSnapshot)
      .mockImplementationOnce(() => firstRead.promise)
      .mockRejectedValueOnce(new Error("ENOENT: no such file"));

    const pending = handle(change);
    // User types while the first read is in flight, replacing the OpenFileState object.
    context.openFilesRef.current[file.key] = {
      ...file,
      text: "saved + typed during first read",
      dirty: true,
      documentRevision: 1,
    };
    firstRead.reject(new Error("ENOENT: no such file"));
    await pending;

    expect(context.enqueueExternalFileConflict).toHaveBeenCalledTimes(1);
    expect(context.enqueueExternalFileConflict).toHaveBeenCalledWith(
      expect.objectContaining({ text: "saved + typed during first read", dirty: true }),
      null,
    );
    expect(context.setStatusMessage).toHaveBeenCalledWith(expect.stringContaining("deleted on disk"));
  });

  it("preserves deletion warning and newly typed characters when typing during the retry delay", async () => {
    vi.useFakeTimers();
    try {
      const { context, change, handle, file } = scenario(false, { deleteRetryDelayMs: 150 });
      vi.mocked(context.readDiskSnapshot)
        .mockRejectedValueOnce(new Error("File not found"))
        .mockRejectedValueOnce(new Error("File not found"));

      const pending = handle(change);
      await vi.advanceTimersByTimeAsync(50);
      context.openFilesRef.current[file.key] = {
        ...file,
        text: "saved + typed during retry delay",
        dirty: true,
        documentRevision: 1,
      };
      await vi.advanceTimersByTimeAsync(150);
      await pending;

      expect(context.enqueueExternalFileConflict).toHaveBeenCalledTimes(1);
      expect(context.enqueueExternalFileConflict).toHaveBeenCalledWith(
        expect.objectContaining({ text: "saved + typed during retry delay", dirty: true }),
        null,
      );
    } finally {
      vi.useRealTimers();
    }
  });

  it("preserves deletion warning and newly typed characters when typing during the second read", async () => {
    const { context, change, handle, file } = scenario(true, { deleteRetryDelayMs: 1 });
    const secondRead = deferred<ExternalDiskSnapshot>();
    vi.mocked(context.readDiskSnapshot)
      .mockRejectedValueOnce(new Error("File not found"))
      .mockImplementationOnce(() => secondRead.promise);

    const pending = handle(change);
    await vi.waitFor(() => expect(context.readDiskSnapshot).toHaveBeenCalledTimes(2));
    context.openFilesRef.current[file.key] = {
      ...file,
      text: "local draft + typed during second read",
      dirty: true,
      documentRevision: 2,
    };
    secondRead.reject(new Error("File not found"));
    await pending;

    expect(context.enqueueExternalFileConflict).toHaveBeenCalledTimes(1);
    expect(context.enqueueExternalFileConflict).toHaveBeenCalledWith(
      expect.objectContaining({ text: "local draft + typed during second read", dirty: true }),
      null,
    );
  });

  it("reflects undo back to clean buffer during deletion verification", async () => {
    const { context, change, handle, file } = scenario(true, { deleteRetryDelayMs: 1 });
    const firstRead = deferred<ExternalDiskSnapshot>();
    vi.mocked(context.readDiskSnapshot)
      .mockImplementationOnce(() => firstRead.promise)
      .mockRejectedValueOnce(new Error("File not found"));

    const pending = handle(change);
    context.openFilesRef.current[file.key] = {
      ...file,
      text: "saved",
      dirty: false,
      documentRevision: 2,
    };
    firstRead.reject(new Error("File not found"));
    await pending;

    expect(context.enqueueExternalFileConflict).not.toHaveBeenCalled();
    expect(context.openFilesRef.current[file.key].error).toContain("deleted on disk");
  });

  it("discards stale deletion check after a save or close-and-reopen at the same path", async () => {
    const { context, change, handle, file } = scenario(true, { deleteRetryDelayMs: 1 });
    const read1 = deferred<ExternalDiskSnapshot>();
    vi.mocked(context.readDiskSnapshot).mockImplementationOnce(() => read1.promise);

    const pendingSaveRace = handle(change);
    // A save updated the accepted disk baseline while the check was in flight.
    context.openFilesRef.current[file.key] = {
      ...file,
      savedText: "local draft",
      hash: "new-saved-hash",
      mtime: 99,
      dirty: false,
    };
    read1.reject(new Error("File not found"));
    await pendingSaveRace;

    expect(context.enqueueExternalFileConflict).not.toHaveBeenCalled();
    expect(context.openFilesRef.current[file.key].error).toBeNull();

    // Now test close + reopen at the exact same path and identical hash/mtime/savedText.
    const reopened = {
      ...makeLoadingFile({ kind: "root", rootId: "app", path: "Main.java" }, [], []),
      loading: false,
      text: "saved",
      savedText: "saved",
      hash: "saved-hash",
      mtime: 1,
      dirty: false,
    };
    context.openFilesRef.current[file.key] = file;
    const read2 = deferred<ExternalDiskSnapshot>();
    vi.mocked(context.readDiskSnapshot).mockImplementationOnce(() => read2.promise);
    const pendingReopenRace = handle(change);
    context.openFilesRef.current[file.key] = reopened;
    read2.reject(new Error("File not found"));
    await pendingReopenRace;

    expect(context.openFilesRef.current[file.key].error).toBeNull();
    expect(context.setStatusMessage).not.toHaveBeenCalled();
  });

  it("defers external changes during save and rechecks once saving completes", async () => {
    const { context, change, handle, file } = scenario(true, { deleteRetryDelayMs: 1 });
    context.openFilesRef.current[file.key] = { ...file, saving: true };
    await handle(change);
    expect(context.readDiskSnapshot).not.toHaveBeenCalled();

    // Save completes, then file is missing on disk.
    context.openFilesRef.current[file.key] = { ...file, saving: false, dirty: false, text: "saved" };
    vi.mocked(context.readDiskSnapshot).mockRejectedValue(new Error("ENOENT"));
    await handle.flushPendingAfterSave(file.key);

    expect(context.openFilesRef.current[file.key].error).toContain("deleted on disk");
  });

  it("surfaces permission errors as retryable read errors instead of deleted warnings", async () => {
    const { context, change, handle, file } = scenario(false, { deleteRetryDelayMs: 1 });
    vi.mocked(context.readDiskSnapshot).mockRejectedValueOnce(new Error("permission: EACCES denied"));

    await handle(change);
    expect(context.readDiskSnapshot).toHaveBeenCalledTimes(1);
    expect(context.openFilesRef.current[file.key].error).toContain("Cannot read external change");
    expect(context.setStatusMessage).toHaveBeenCalledWith(expect.stringContaining("Cannot read external change"));
  });

  it("drops a late check when a newer check has superseded it and only clears deletion-owned warnings", async () => {
    const { context, change, handle, file, disk } = scenario(false, { deleteRetryDelayMs: 1 });
    const first = deferred<ExternalDiskSnapshot>();
    const second = deferred<ExternalDiskSnapshot>();
    vi.mocked(context.readDiskSnapshot)
      .mockImplementationOnce(() => first.promise)
      .mockImplementationOnce(() => second.promise);

    const p1 = handle(change);
    const p2 = handle({ ...change, type: 2 });
    second.resolve(disk);
    await p2;

    // Older check now fails late -> must be ignored.
    first.reject(new Error("File not found"));
    await p1;
    expect(context.openFilesRef.current[file.key].error).toBeNull();

    // Unrelated save error must NOT be cleared when file matches disk baseline.
    context.openFilesRef.current[file.key] = { ...file, error: "Save failed: disk full" };
    vi.mocked(context.readDiskSnapshot).mockResolvedValueOnce(disk);
    await handle({ ...change, type: 2 });
    expect(context.openFilesRef.current[file.key].error).toBe("Save failed: disk full");

    // Deletion warning IS cleared when file reappears with matching baseline.
    context.openFilesRef.current[file.key] = { ...file, error: "File deleted on disk; the open buffer is preserved" };
    vi.mocked(context.readDiskSnapshot).mockResolvedValueOnce(disk);
    await handle({ ...change, type: 1 });
    expect(context.openFilesRef.current[file.key].error).toBeNull();
  });
});
