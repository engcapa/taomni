import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ViewerDocument } from "../lib/viewer";
import { readViewerDrafts, VIEWER_DRAFTS_KEY, writeViewerDrafts } from "./viewerDrafts";

function makeDoc(overrides: Partial<ViewerDocument> = {}): ViewerDocument {
  return {
    key: "/tmp/note.txt",
    path: "/tmp/note.txt",
    kind: "text",
    content: "edited body",
    savedContent: "original body",
    savedHash: "hash-1",
    encoding: "UTF-8",
    bom: false,
    eol: "LF",
    savedEncoding: "UTF-8",
    savedBom: false,
    savedEol: "LF",
    originalLineEndings: ["\n"],
    dirty: true,
    readOnly: false,
    loading: false,
    saving: false,
    error: null,
    externalChange: null,
    truncated: false,
    size: 11,
    mtimeMs: 1,
    ...overrides,
  } as ViewerDocument;
}

describe("viewerDrafts persistence deduplication", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-12-13T00:00:00Z"));
    localStorage.clear();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    vi.useRealTimers();
    localStorage.clear();
  });

  it("skips localStorage.setItem and preserves updatedAt when dirty drafts are unchanged", () => {
    const setItemSpy = vi.spyOn(Storage.prototype, "setItem");
    const docs = { "/tmp/note.txt": makeDoc() };

    writeViewerDrafts(docs);
    expect(setItemSpy).toHaveBeenCalledTimes(1);
    const firstUpdatedAt = readViewerDrafts()["/tmp/note.txt"]?.updatedAt;
    expect(firstUpdatedAt).toBe(Date.now());

    // Advance time and flush identical documents: no write should occur.
    vi.advanceTimersByTime(60_000);
    writeViewerDrafts(docs);
    expect(setItemSpy).toHaveBeenCalledTimes(1);
    expect(readViewerDrafts()["/tmp/note.txt"]?.updatedAt).toBe(firstUpdatedAt);

    // Changing content writes once with updated timestamp.
    writeViewerDrafts({ "/tmp/note.txt": makeDoc({ content: "edited body v2" }) });
    expect(setItemSpy).toHaveBeenCalledTimes(2);
    expect(readViewerDrafts()["/tmp/note.txt"]?.updatedAt).toBe(Date.now());

    // Marking the document clean removes the draft and writes once.
    writeViewerDrafts({ "/tmp/note.txt": makeDoc({ dirty: false }) });
    expect(setItemSpy).toHaveBeenCalledTimes(3);
    expect(readViewerDrafts()["/tmp/note.txt"]).toBeUndefined();

    // Flushing clean documents again is a no-op.
    writeViewerDrafts({ "/tmp/note.txt": makeDoc({ dirty: false }) });
    expect(setItemSpy).toHaveBeenCalledTimes(3);
  });

  it("handles legacy stored drafts missing originalLineEndings without throwing", () => {
    localStorage.setItem(
      VIEWER_DRAFTS_KEY,
      JSON.stringify({
        "/tmp/note.txt": {
          path: "/tmp/note.txt",
          content: "edited body",
          savedContent: "original body",
          savedHash: "hash-1",
          encoding: "UTF-8",
          bom: false,
          eol: "LF",
          savedEncoding: "UTF-8",
          savedBom: false,
          savedEol: "LF",
        },
      }),
    );

    expect(() => writeViewerDrafts({ "/tmp/note.txt": makeDoc() })).not.toThrow();
    expect(readViewerDrafts()["/tmp/note.txt"]?.originalLineEndings).toEqual(["\n"]);
  });
});
