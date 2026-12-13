import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../ipc", async (original) => {
  const actual = await original<typeof import("../ipc")>();
  return {
    ...actual,
    notepadBackupWrite: vi.fn(async (args) => ({
      id: `${args.docId}__1`,
      docId: args.docId,
      path: args.path,
      name: args.name,
      encoding: args.encoding,
      bom: args.bom,
      eol: args.eol,
      savedHash: args.savedHash,
      updatedAt: 1000,
      size: args.content.length,
    })),
    notepadBackupPrune: vi.fn(async () => undefined),
  };
});

import { notepadBackupPrune, notepadBackupWrite, type NotepadBackupEntry } from "../ipc";
import {
  setBackupDigestOverrideForTests,
  type BackupDocumentSnapshot,
} from "./backupManager";
import {
  acquireSharedPeriodicBackup,
  getSharedNotepadBackupManager,
  resetSharedNotepadBackupForTests,
} from "./sharedBackupCoordinator";

function deferred<T>() {
  let resolve!: (value: T | PromiseLike<T>) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function makeSnap(overrides: Partial<BackupDocumentSnapshot> = {}): BackupDocumentSnapshot {
  return {
    docId: "untitled:a",
    path: null,
    name: "a.txt",
    content: "draft content",
    encoding: "UTF-8",
    bom: false,
    eol: "LF",
    savedHash: "",
    dirty: true,
    ...overrides,
  };
}

describe("sharedBackupCoordinator", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    resetSharedNotepadBackupForTests();
    vi.mocked(notepadBackupWrite).mockClear();
    vi.mocked(notepadBackupPrune).mockClear();
  });

  afterEach(() => {
    resetSharedNotepadBackupForTests();
    vi.useRealTimers();
  });

  it("shares one periodic timer across multiple tabs and deduplicates unchanged dirty snapshots", async () => {
    const snap = makeSnap();
    const collect = vi.fn(() => [snap]);

    const release1 = acquireSharedPeriodicBackup(7, collect);
    const release2 = acquireSharedPeriodicBackup(7, collect);
    const release3 = acquireSharedPeriodicBackup(7, collect);

    await vi.advanceTimersByTimeAsync(7_000);
    expect(collect).toHaveBeenCalledTimes(1);
    expect(notepadBackupWrite).toHaveBeenCalledTimes(1);

    await vi.advanceTimersByTimeAsync(21_000);
    expect(collect).toHaveBeenCalledTimes(4);
    expect(notepadBackupWrite).toHaveBeenCalledTimes(1);

    snap.content = "draft content v2";
    await vi.advanceTimersByTimeAsync(7_000);
    expect(notepadBackupWrite).toHaveBeenCalledTimes(2);

    release1();
    release2();
    const callsBefore = collect.mock.calls.length;
    await vi.advanceTimersByTimeAsync(7_000);
    expect(collect.mock.calls.length).toBe(callsBefore + 1);

    release3();
    const callsAfterRelease = collect.mock.calls.length;
    await vi.advanceTimersByTimeAsync(21_000);
    expect(collect.mock.calls.length).toBe(callsAfterRelease);
  });

  it("shares deduplication state between debounced writes and the periodic timer", async () => {
    const mgr = getSharedNotepadBackupManager();
    const snap = makeSnap({ docId: "untitled:b", name: "b.txt", content: "hello" });
    const release = acquireSharedPeriodicBackup(7, () => [snap]);

    mgr.scheduleDebouncedBackup(snap, 300);
    await vi.advanceTimersByTimeAsync(300);
    expect(notepadBackupWrite).toHaveBeenCalledTimes(1);

    await vi.advanceTimersByTimeAsync(14_000);
    expect(notepadBackupWrite).toHaveBeenCalledTimes(1);

    release();
  });

  it("serializes prune after in-flight V1, queues subsequent writes after prune, and ignores stale V1 state", async () => {
    const mgr = getSharedNotepadBackupManager();
    const states: Array<{ docId: string; state: string }> = [];
    mgr.setStateListener((docId, state) => states.push({ docId, state }));

    const order: string[] = [];
    const writeV1 = deferred<NotepadBackupEntry>();
    const pruneDone = deferred<void>();

    vi.mocked(notepadBackupWrite)
      .mockImplementationOnce(async (args) => {
        order.push(`write:${args.content}:start`);
        const entry = await writeV1.promise;
        order.push(`write:${args.content}:end`);
        return entry;
      })
      .mockImplementationOnce(async (args) => {
        order.push(`write:${args.content}`);
        return {
          id: `${args.docId}__2`,
          docId: args.docId,
          path: args.path,
          name: args.name,
          encoding: args.encoding,
          bom: args.bom,
          eol: args.eol,
          savedHash: args.savedHash,
          updatedAt: 2000,
          size: args.content.length,
        };
      });
    vi.mocked(notepadBackupPrune).mockImplementationOnce(async () => {
      order.push("prune:start");
      await pruneDone.promise;
      order.push("prune:end");
    });

    const p1 = mgr.flushSnapshot(makeSnap({ docId: "doc-race", content: "A" }));
    await Promise.resolve();
    const pPrune = mgr.pruneDoc("doc-race");
    // Re-dirtying with the exact same content A while prune is pending must queue AFTER prune.
    const p2 = mgr.flushSnapshot(makeSnap({ docId: "doc-race", content: "A" }));

    // Prune must not run until V1 finishes.
    await Promise.resolve();
    expect(notepadBackupPrune).not.toHaveBeenCalled();

    writeV1.resolve({
      id: "doc-race__1",
      docId: "doc-race",
      path: null,
      name: "a.txt",
      encoding: "UTF-8",
      bom: false,
      eol: "LF",
      savedHash: "",
      updatedAt: 1000,
      size: 1,
    });
    await p1;
    await Promise.resolve();
    await Promise.resolve();
    // Stale V1 must NOT have published "saved" because prune invalidated its generation.
    expect(states.some((s) => s.state === "saved")).toBe(false);
    expect(notepadBackupPrune).toHaveBeenCalledTimes(1);
    pruneDone.resolve();
    await Promise.all([pPrune, p2]);

    expect(order).toEqual(["write:A:start", "write:A:end", "prune:start", "prune:end", "write:A"]);
    expect(states.at(-1)).toEqual({ docId: "doc-race", state: "saved" });
  });

  it("does not allow a late V1 rejection to clear a newer V2 fingerprint or publish error state", async () => {
    const mgr = getSharedNotepadBackupManager();
    const states: string[] = [];
    mgr.setStateListener((_docId, state) => states.push(state));

    const writeV1 = deferred<NotepadBackupEntry>();
    vi.mocked(notepadBackupWrite)
      .mockImplementationOnce(() => writeV1.promise)
      .mockImplementationOnce(async (args) => ({
        id: `${args.docId}__2`,
        docId: args.docId,
        path: args.path,
        name: args.name,
        encoding: args.encoding,
        bom: args.bom,
        eol: args.eol,
        savedHash: args.savedHash,
        updatedAt: 2000,
        size: args.content.length,
      }));

    const p1 = mgr.flushSnapshot(makeSnap({ docId: "doc-err", content: "V1" }));
    await Promise.resolve();
    const p2 = mgr.flushSnapshot(makeSnap({ docId: "doc-err", content: "V2" }));

    writeV1.reject(new Error("transient io failure"));
    await Promise.all([p1, p2]);

    expect(states).not.toContain("error");
    expect(states.at(-1)).toBe("saved");

    // V2 fingerprint is still intact -> duplicate V2 is deduplicated.
    await mgr.flushSnapshot(makeSnap({ docId: "doc-err", content: "V2" }));
    expect(notepadBackupWrite).toHaveBeenCalledTimes(2);
  });

  it("preserves A -> B -> A final intent and handles rekey/rename, ref-counted tabs, and prune retries", async () => {
    const mgr = getSharedNotepadBackupManager();
    const writes: string[] = [];
    const gateA = deferred<NotepadBackupEntry>();
    vi.mocked(notepadBackupWrite).mockImplementation(async (args) => {
      writes.push(`${args.docId}:${args.content}`);
      if (writes.length === 1) return gateA.promise;
      return {
        id: `${args.docId}__${writes.length}`,
        docId: args.docId,
        path: args.path,
        name: args.name,
        encoding: args.encoding,
        bom: args.bom,
        eol: args.eol,
        savedHash: args.savedHash,
        updatedAt: 1000 + writes.length,
        size: args.content.length,
      };
    });

    const pA1 = mgr.flushSnapshot(makeSnap({ docId: "doc-aba", content: "A" }));
    expect(writes).toEqual(["doc-aba:A"]);
    const pB = mgr.flushSnapshot(makeSnap({ docId: "doc-aba", content: "B" }));
    const pA2 = mgr.flushSnapshot(makeSnap({ docId: "doc-aba", content: "A" }));
    gateA.resolve({
      id: "doc-aba__1",
      docId: "doc-aba",
      path: null,
      name: "a.txt",
      encoding: "UTF-8",
      bom: false,
      eol: "LF",
      savedHash: "",
      updatedAt: 1000,
      size: 1,
    });
    await Promise.all([pA1, pB, pA2]);
    expect(writes).toEqual(["doc-aba:A", "doc-aba:B", "doc-aba:A"]);

    // Rename transfers dirty draft to new key and prunes old key.
    await mgr.rekeyDoc("doc-aba", "/work/renamed.txt", makeSnap({
      docId: "/work/renamed.txt",
      path: "/work/renamed.txt",
      name: "renamed.txt",
      content: "A",
    }));
    expect(notepadBackupPrune).toHaveBeenCalledWith("doc-aba");
    expect(writes.at(-1)).toBe("/work/renamed.txt:A");

    // Two tabs sharing one doc: closing first tab keeps debounced timer alive.
    const releaseTab1 = mgr.acquireDoc("/work/renamed.txt");
    const releaseTab2 = mgr.acquireDoc("/work/renamed.txt");
    mgr.scheduleDebouncedBackup(makeSnap({
      docId: "/work/renamed.txt",
      path: "/work/renamed.txt",
      name: "renamed.txt",
      content: "edited-shared",
    }), 300);
    releaseTab1();
    await vi.advanceTimersByTimeAsync(300);
    expect(writes.at(-1)).toBe("/work/renamed.txt:edited-shared");

    // Closing last tab cancels pending timer and releasing doc clears memory/timers.
    mgr.scheduleDebouncedBackup(makeSnap({
      docId: "/work/renamed.txt",
      path: "/work/renamed.txt",
      name: "renamed.txt",
      content: "never-flushed",
    }), 300);
    releaseTab2();
    await vi.advanceTimersByTimeAsync(500);
    expect(writes.at(-1)).toBe("/work/renamed.txt:edited-shared");

    // Prune failure marks pending and allows retry.
    vi.mocked(notepadBackupPrune).mockRejectedValueOnce(new Error("EPERM"));
    await mgr.pruneDoc("/work/renamed.txt");
    expect(mgr.hasPendingPrune("/work/renamed.txt")).toBe(true);
    await mgr.pruneDoc("/work/renamed.txt");
    expect(mgr.hasPendingPrune("/work/renamed.txt")).toBe(false);

    mgr.releaseDoc("/work/renamed.txt");
    expect(mgr.getDiagnosticsForTests()).toEqual({
      activeChannels: 0,
      activeTimers: 0,
      retainedFingerprints: 0,
      pendingPrunes: 0,
      hasPeriodicTimer: false,
    });
  });

  it("allows rewrite when strong digest is unavailable and drops all retained state after large-doc cycles", async () => {
    const mgr = getSharedNotepadBackupManager();
    setBackupDigestOverrideForTests(() => null);
    const snap = makeSnap({ docId: "untitled:nodigest", content: "same" });
    await mgr.flushSnapshot(snap);
    await mgr.flushSnapshot(snap);
    expect(notepadBackupWrite).toHaveBeenCalledTimes(2);
    mgr.releaseDoc("untitled:nodigest");
    setBackupDigestOverrideForTests(null);

    // Simulate repeated open/edit/close cycles of large (~18 MiB) buffers.
    const largeChunk = "A".repeat(1024 * 1024); // 1 MiB chunk; repeat 18x per doc
    setBackupDigestOverrideForTests((content) => `len:${content.length}:${content.slice(0, 8)}`);
    for (let i = 0; i < 3; i += 1) {
      const docId = `/tmp/large-${i}.log`;
      const releaseView = mgr.acquireDoc(docId);
      const largeContent = largeChunk.repeat(18);
      await mgr.flushSnapshot(makeSnap({ docId, path: docId, name: `large-${i}.log`, content: largeContent }));
      releaseView();
      mgr.releaseDoc(docId);
    }
    expect(mgr.getDiagnosticsForTests()).toEqual({
      activeChannels: 0,
      activeTimers: 0,
      retainedFingerprints: 0,
      pendingPrunes: 0,
      hasPeriodicTimer: false,
    });
  });
});
