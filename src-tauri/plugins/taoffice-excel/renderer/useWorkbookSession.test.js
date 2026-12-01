import React from "react";
import { act, renderHook } from "@testing-library/react";
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";

let useWorkbookSession;

beforeAll(async () => {
  vi.stubGlobal("__taomniHost", { React });
  ({ useWorkbookSession } = await import("./useWorkbookSession.js"));
});
afterAll(() => vi.unstubAllGlobals());

describe("workbook checkpoint recovery", () => {
  it("keeps restored XLSX bytes dirty and uses the recovered revision for original-path Save", async () => {
    const data = Uint8Array.of(11, 23, 42);
    const session = { identity: 0, revision: 0, call: vi.fn().mockResolvedValue(data.buffer) };
    const recovered = { draftId: "workbook", revision: 17, operations: 3, bytes: data.byteLength };
    const source = {
      saveCopy: vi.fn(), trackDraft: vi.fn(() => vi.fn()), recovered,
      saveOriginal: vi.fn(async ({ requestId, revision }) => ({ requestId, revision })),
      drafts: { id: recovered.draftId, persist: vi.fn(), discard: vi.fn() },
    };
    const { result } = renderHook(() => useWorkbookSession(session, source));
    expect(result.current.dirty).toBe(true);
    await act(async () => { await expect(source.trackDraft.mock.calls[0][0].keep()).resolves.toBe(true); });
    expect(source.drafts.persist).not.toHaveBeenCalled();
    await act(async () => { await expect(result.current.save()).resolves.toBe(true); });
    expect(session.call).toHaveBeenCalledExactlyOnceWith("save", { revision: 0 });
    expect(source.saveOriginal).toHaveBeenCalledExactlyOnceWith({
      requestId: expect.any(String), revision: 17, bytes: data,
    });
    expect(result.current.dirty).toBe(false);
  });

  it("waits for an edit in flight and persists a single XLSX snapshot", async () => {
    const data = Uint8Array.of(8);
    let finish;
    const session = { identity: 0, revision: 0, call: vi.fn((operation) => operation === "save"
      ? Promise.resolve(data.buffer) : new Promise((resolve) => { finish = resolve; })) };
    const source = {
      saveCopy: vi.fn(), trackDraft: vi.fn(() => vi.fn()),
      drafts: { id: "workbook", persist: vi.fn(async (revision) => ({ draftId: "workbook", revision, bytes: data.byteLength })) },
    };
    const { result } = renderHook(() => useWorkbookSession(session, source));
    const cell = { column: 0, row: 0 };
    await act(async () => {
      const updated = result.current.apply("sheet", cell, [["first"]]);
      finish({ identity: 1, revision: 1 });
      await updated;
    });
    let kept;
    await act(async () => {
      const updated = result.current.apply("sheet", cell, [["latest"]]);
      kept = source.trackDraft.mock.calls[0][0].keep();
      finish({ identity: 2, revision: 2 });
      await updated;
      await expect(kept).resolves.toBe(true);
    });
    expect(source.drafts.persist).toHaveBeenCalledExactlyOnceWith(2, 2, data);
    expect(session.call.mock.calls[2]).toEqual(["save", { revision: 2 }]);
  });
});
