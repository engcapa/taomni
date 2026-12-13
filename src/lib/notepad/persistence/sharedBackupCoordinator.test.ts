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

import { notepadBackupWrite } from "../ipc";
import type { BackupDocumentSnapshot } from "./backupManager";
import {
  acquireSharedPeriodicBackup,
  getSharedNotepadBackupManager,
  resetSharedNotepadBackupForTests,
} from "./sharedBackupCoordinator";

describe("sharedBackupCoordinator", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    resetSharedNotepadBackupForTests();
    vi.mocked(notepadBackupWrite).mockClear();
  });

  afterEach(() => {
    resetSharedNotepadBackupForTests();
    vi.useRealTimers();
  });

  it("shares one periodic timer across multiple tabs and deduplicates unchanged dirty snapshots", async () => {
    const snap: BackupDocumentSnapshot = {
      docId: "untitled:a",
      path: null,
      name: "a.txt",
      content: "draft content",
      encoding: "UTF-8",
      bom: false,
      eol: "LF",
      savedHash: "",
      dirty: true,
    };
    const collect = vi.fn(() => [snap]);

    const release1 = acquireSharedPeriodicBackup(7, collect);
    const release2 = acquireSharedPeriodicBackup(7, collect);
    const release3 = acquireSharedPeriodicBackup(7, collect);

    // Three tabs mounted -> still only one periodic collector tick per 7s interval.
    await vi.advanceTimersByTimeAsync(7_000);
    expect(collect).toHaveBeenCalledTimes(1);
    expect(notepadBackupWrite).toHaveBeenCalledTimes(1);

    // Subsequent ticks with unchanged content do not invoke IPC again.
    await vi.advanceTimersByTimeAsync(21_000);
    expect(collect).toHaveBeenCalledTimes(4);
    expect(notepadBackupWrite).toHaveBeenCalledTimes(1);

    // Updating the content triggers exactly one new IPC write on the next tick.
    snap.content = "draft content v2";
    await vi.advanceTimersByTimeAsync(7_000);
    expect(notepadBackupWrite).toHaveBeenCalledTimes(2);

    // Releasing two of three callers keeps the shared timer running.
    release1();
    release2();
    const callsBefore = collect.mock.calls.length;
    await vi.advanceTimersByTimeAsync(7_000);
    expect(collect.mock.calls.length).toBe(callsBefore + 1);

    // Releasing the last caller stops the shared interval completely.
    release3();
    const callsAfterRelease = collect.mock.calls.length;
    await vi.advanceTimersByTimeAsync(21_000);
    expect(collect.mock.calls.length).toBe(callsAfterRelease);
  });

  it("shares deduplication state between debounced writes and the periodic timer", async () => {
    const mgr = getSharedNotepadBackupManager();
    const snap: BackupDocumentSnapshot = {
      docId: "untitled:b",
      path: null,
      name: "b.txt",
      content: "hello",
      encoding: "UTF-8",
      bom: false,
      eol: "LF",
      savedHash: "",
      dirty: true,
    };
    const release = acquireSharedPeriodicBackup(7, () => [snap]);

    mgr.scheduleDebouncedBackup(snap, 300);
    await vi.advanceTimersByTimeAsync(300);
    expect(notepadBackupWrite).toHaveBeenCalledTimes(1);

    // The periodic safety net sees the exact same snapshot and skips IPC.
    await vi.advanceTimersByTimeAsync(14_000);
    expect(notepadBackupWrite).toHaveBeenCalledTimes(1);

    release();
  });
});
