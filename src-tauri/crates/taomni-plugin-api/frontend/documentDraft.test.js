import React from "react";
import { act, renderHook } from "@testing-library/react";
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";
import { createDocumentHistory } from "./documentHistory.js";

let useDocumentDraft;

beforeAll(async () => {
  vi.stubGlobal("__taomniHost", { React });
  ({ useDocumentDraft } = await import("./documentDraft.js"));
});
afterAll(() => vi.unstubAllGlobals());

describe("document history", () => {
  it("allocates fresh revisions across undo, redo and a new branch", () => {
    const history = createDocumentHistory(Object.is, "base");
    expect(history.change("base")).toBe(false);
    history.change("first");
    history.acknowledge(history.snapshot());
    history.change("later");
    expect(history.dirty).toBe(true);
    history.undo();
    expect(history.snapshot()).toEqual({ value: "first", revision: 3 });
    expect(history.dirty).toBe(false);
    history.redo();
    expect(history.snapshot()).toEqual({ value: "later", revision: 4 });
    history.undo();
    history.change("different");
    expect(history.canRedo).toBe(false);
    history.discard();
    expect(history.snapshot()).toEqual({ value: "first", revision: 7 });
    expect(history.dirty).toBe(false);
  });
});

describe("document save snapshots", () => {
  it("waits for the latest persisted revision before keeping a draft", async () => {
    const writes = [];
    const trackDraft = vi.fn(() => () => {});
    const source = {
      trackDraft,
      drafts: {
        id: "draft",
        persist: vi.fn((revision, operations, bytes) => new Promise((resolve) => {
          writes.push({ revision, operations, bytes, finish: () => resolve({
            draftId: "draft", revision, bytes: bytes.byteLength,
          }) });
        })),
      },
    };
    const { result } = renderHook(() => useDocumentDraft(source, (edits) => new TextEncoder().encode(edits.get("paragraph"))));
    act(() => result.current.edit("paragraph", "first", ""));
    let kept;
    await act(async () => { kept = trackDraft.mock.calls[0][0].keep(); });
    expect(writes.map(({ revision }) => revision)).toEqual([1]);
    act(() => result.current.edit("paragraph", "next", ""));
    await act(async () => { writes[0].finish(); });
    expect(writes.map(({ revision }) => revision)).toEqual([1, 2]);
    expect(new TextDecoder().decode(writes[1].bytes)).toBe("next");
    await act(async () => {
      writes[1].finish();
      await expect(kept).resolves.toBe(true);
    });
    expect(result.current.dirty).toBe(true);
  });

  it("keeps the original dirty after saving a copy and retries the same original request", async () => {
    const source = {
      saveCopy: vi.fn().mockResolvedValue("/tmp/copy.docx"),
      saveOriginal: vi.fn().mockRejectedValueOnce(new Error("busy: Retry"))
        .mockImplementation(async ({ requestId, revision }) => ({ requestId, revision })),
    };
    const { result } = renderHook(() => useDocumentDraft(source, () => new Uint8Array([1])));
    act(() => result.current.edit("paragraph", "draft", "original"));
    await act(async () => { await expect(result.current.save({ copy: true })).resolves.toBe(true); });
    expect(result.current.dirty).toBe(true);
    expect(source.saveOriginal).not.toHaveBeenCalled();

    await act(async () => { await expect(result.current.save()).rejects.toThrow("busy: Retry"); });
    expect(result.current.dirty).toBe(true);
    await act(async () => { await expect(result.current.save()).resolves.toBe(true); });
    expect(source.saveOriginal.mock.calls[0][0]).toEqual(source.saveOriginal.mock.calls[1][0]);
    expect(result.current.dirty).toBe(false);
  });

  it("coalesces save requests and acknowledges only the serialized revision", async () => {
    let finish;
    const source = { saveCopy: vi.fn(() => new Promise((resolve) => { finish = resolve; })) };
    const serialize = vi.fn((edits) => edits.get("paragraph"));
    const { result } = renderHook(() => useDocumentDraft(source, serialize, { concurrentEdits: true }));
    act(() => result.current.edit("paragraph", "first", "original"));
    let pending;
    await act(async () => {
      pending = result.current.save();
      expect(result.current.save()).toBe(pending);
    });
    act(() => result.current.edit("paragraph", "later", "original"));
    await act(async () => {
      finish("/tmp/copy.docx");
      expect(await pending).toBe(false);
    });
    expect(source.saveCopy).toHaveBeenCalledExactlyOnceWith("first");
    expect(result.current.dirty).toBe(true);
    expect(result.current.edits.get("paragraph")).toBe("later");
    act(() => result.current.undo());
    expect(result.current.dirty).toBe(false);
  });

  it("waits for an original write when closing during a copy", async () => {
    const picker = Promise.withResolvers();
    const trackDraft = vi.fn(() => () => {});
    const source = {
      trackDraft,
      saveCopy: vi.fn(() => picker.promise),
      saveOriginal: vi.fn(async ({ requestId, revision }) => ({ requestId, revision })),
    };
    const bytes = new Uint8Array([1]);
    const { result } = renderHook(() => useDocumentDraft(source, () => bytes));
    act(() => result.current.edit("task", "draft", "original"));

    let closing;
    await act(async () => {
      void result.current.save({ copy: true });
      closing = trackDraft.mock.calls[0][0].save({ handOffConflict: vi.fn() });
    });
    expect(source.saveCopy).toHaveBeenCalledExactlyOnceWith(bytes);
    expect(source.saveOriginal).not.toHaveBeenCalled();
    await act(async () => {
      picker.resolve("schedule-copy.mppx");
      await expect(closing).resolves.toBe(true);
    });
    expect(source.saveOriginal).toHaveBeenCalledTimes(1);
    expect(result.current.dirty).toBe(false);
  });

  it("keeps the unsaved revision when a chooser is cancelled", async () => {
    const source = { saveCopy: vi.fn().mockResolvedValue(null) };
    const { result } = renderHook(() => useDocumentDraft(source, () => new Uint8Array([1])));
    act(() => result.current.edit("paragraph", "draft", "original"));
    await act(async () => { await expect(result.current.save()).resolves.toBe(false); });
    expect(result.current.dirty).toBe(true);
    expect(result.current.output).toBe("");
  });

  it("retires a recovered copy-only draft before completing Save a copy", async () => {
    const recovered = { draftId: "draft", revision: 2, operations: 1 };
    const removal = Promise.withResolvers();
    const source = {
      recovered,
      drafts: { id: recovered.draftId, discard: vi.fn(() => removal.promise) },
      saveCopy: vi.fn().mockResolvedValueOnce(null).mockResolvedValueOnce("schedule-copy.mppx"),
    };
    const { result } = renderHook(() => useDocumentDraft(source, () => new Uint8Array([1])));
    await act(async () => { await expect(result.current.save()).resolves.toBe(false); });
    expect(result.current.dirty).toBe(true);
    expect(source.drafts.discard).not.toHaveBeenCalled();

    let saving;
    await act(async () => { saving = result.current.save(); });
    expect(source.drafts.discard).toHaveBeenCalledExactlyOnceWith("draft", 2);
    expect(result.current.dirty).toBe(true);
    await act(async () => {
      removal.resolve(true);
      await expect(saving).resolves.toBe(true);
    });
    expect(result.current.dirty).toBe(false);
    expect(result.current.output).toBe("schedule-copy.mppx");
  });

  it("ignores a completed serializer after its viewer closes", async () => {
    let finish;
    const source = { saveCopy: vi.fn() };
    const serialize = () => new Promise((resolve) => { finish = resolve; });
    const { result, unmount } = renderHook(() => useDocumentDraft(source, serialize));
    act(() => result.current.edit("paragraph", "draft", "original"));
    let pending;
    await act(async () => { pending = result.current.save(); });
    unmount();
    finish(new Uint8Array([1]));
    await expect(pending).resolves.toBe(false);
    expect(source.saveCopy).not.toHaveBeenCalled();
  });
});
