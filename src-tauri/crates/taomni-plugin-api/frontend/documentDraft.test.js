import React from "react";
import { act, renderHook } from "@testing-library/react";
import { beforeAll, describe, expect, it, vi } from "vitest";
import { createDocumentHistory } from "./documentHistory.js";

let useDocumentDraft;

beforeAll(async () => {
  vi.stubGlobal("__taomniHost", { React });
  ({ useDocumentDraft } = await import("./documentDraft.js"));
});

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

  it("keeps the unsaved revision when a chooser is cancelled", async () => {
    const source = { saveCopy: vi.fn().mockResolvedValue(null) };
    const { result } = renderHook(() => useDocumentDraft(source, () => new Uint8Array([1])));
    act(() => result.current.edit("paragraph", "draft", "original"));
    await act(async () => { await expect(result.current.save()).resolves.toBe(false); });
    expect(result.current.dirty).toBe(true);
    expect(result.current.output).toBe("");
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
