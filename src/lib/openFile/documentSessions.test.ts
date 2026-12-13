import { describe, expect, it, vi } from "vitest";
import { DocumentSessionRegistry, type DocumentSaveResult } from "./documentSessions";

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (err: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

describe("DocumentSessionRegistry — TASK-03 contracts", () => {
  it("shares dirty state across views and serializes saves without losing concurrent edits", async () => {
    const registry = new DocumentSessionRegistry();
    const firstWrite = deferred<DocumentSaveResult>();
    const secondWrite = deferred<DocumentSaveResult>();
    const onSave = vi.fn()
      .mockImplementationOnce(() => firstWrite.promise)
      .mockImplementationOnce(() => secondWrite.promise);

    const session = registry.claim({
      path: "/atlas/package.json",
      editor: "notepad",
      hooks: { onSave },
    });
    session.attachView({ viewId: "v1", groupId: "g1", writable: true });
    session.attachView({ viewId: "v2", groupId: "g2", writable: true });

    const seenDirty: boolean[] = [];
    session.subscribe((snap) => seenDirty.push(snap.dirty));

    const rev1 = session.markEdited();
    expect(session.getSnapshot().dirty).toBe(true);
    expect(seenDirty.at(-1)).toBe(true);

    // Concurrent save of the exact same revision deduplicates to one single write.
    const p1 = session.save({ kind: "original" });
    const p2 = session.save({ kind: "original" });
    expect(p1).toBe(p2);
    await Promise.resolve();
    await Promise.resolve();
    expect(onSave).toHaveBeenCalledTimes(1);

    // Edit arrives while the first save is still in flight.
    const rev2 = session.markEdited();
    expect(rev2).toBeGreaterThan(rev1);

    firstWrite.resolve({ kind: "saved", revision: rev1 });
    await p1;

    // First write must NOT clear dirty because rev2 > rev1!
    expect(session.getSnapshot().dirty).toBe(true);
    expect(session.getSnapshot().saving).toBe(false);

    // Follow-up save writes rev2 and clears dirty.
    const p3 = session.save({ kind: "original" });
    await Promise.resolve();
    await Promise.resolve();
    expect(onSave).toHaveBeenCalledTimes(2);
    secondWrite.resolve({ kind: "saved", revision: rev2 });
    await p3;
    expect(session.getSnapshot().dirty).toBe(false);
  });

  it("never clears original dirty state on export or save-as copy and supports retry after save failure", async () => {
    const registry = new DocumentSessionRegistry();
    const onSave = vi.fn()
      .mockResolvedValueOnce({ kind: "saved", revision: 1, path: "/atlas/copy.pdf" })
      .mockResolvedValueOnce({ kind: "failed", detail: "disk full" })
      .mockResolvedValueOnce({ kind: "saved", revision: 1, path: "/atlas/guide.pdf" });

    const session = registry.claim({
      path: "/atlas/guide.pdf",
      editor: "module",
      hooks: { onSave },
    });
    session.attachView({ viewId: "v1", groupId: "g1", writable: true });
    session.markEdited();

    // Export copy must keep original dirty.
    const exported = await session.save({ kind: "export", targetPath: "/atlas/copy.pdf" });
    expect(exported.kind).toBe("saved");
    expect(session.getSnapshot().dirty).toBe(true);

    // Failed original save retains dirty + error and allows retry.
    const failed = await session.save({ kind: "original" });
    expect(failed).toEqual({ kind: "failed", detail: "disk full" });
    expect(session.getSnapshot().dirty).toBe(true);
    expect(session.getSnapshot().error).toBe("disk full");

    const retried = await session.save({ kind: "original" });
    expect(retried.kind).toBe("saved");
    expect(session.getSnapshot().dirty).toBe(false);
    expect(session.getSnapshot().error).toBeNull();
  });

  it("enforces last-writer close guard even when read-only copies remain, and releases on last view close", async () => {
    const registry = new DocumentSessionRegistry();
    const onLastWriterClose = vi.fn()
      .mockResolvedValueOnce("cancel")
      .mockResolvedValueOnce("keep-draft");
    const onKeepDraft = vi.fn();
    const onRelease = vi.fn();

    const session = registry.claim({
      path: "/atlas/settings.yaml",
      editor: "notepad",
      hooks: { onLastWriterClose, onKeepDraft, onRelease },
    });
    session.attachView({ viewId: "w1", groupId: "g1", writable: true });
    session.attachView({ viewId: "w2", groupId: "g2", writable: true });
    session.attachView({ viewId: "ro1", groupId: "g3", writable: false });
    session.markEdited();

    // Closing non-last writable view needs no guard.
    const closeW2 = await session.close("w2");
    expect(closeW2).toEqual({ closed: true, released: false });
    expect(onLastWriterClose).not.toHaveBeenCalled();

    // Closing last writable view w1 triggers guard EVEN THOUGH ro1 still exists!
    const cancelled = await session.close("w1");
    expect(cancelled).toEqual({ closed: false, released: false, reason: "cancelled" });
    expect(onLastWriterClose).toHaveBeenCalledTimes(1);
    expect(session.listViews().map((v) => v.viewId)).toEqual(["w1", "ro1"]);

    // Choosing keep-draft persists draft and detaches w1; session stays alive while ro1 remains.
    const kept = await session.close("w1");
    expect(kept).toEqual({ closed: true, released: false });
    expect(onKeepDraft).toHaveBeenCalledTimes(1);
    expect(onRelease).not.toHaveBeenCalled();

    // Closing final read-only view releases session completely.
    const finalClose = await session.close("ro1");
    expect(finalClose).toEqual({ closed: true, released: true });
    expect(onRelease).toHaveBeenCalledTimes(1);
    expect(registry.get(session.docKey)).toBeUndefined();
  });

  it("prevents rekeying over another dirty open session and rebinds cleanly when target is free", () => {
    const registry = new DocumentSessionRegistry();
    const s1 = registry.claim({ path: "/atlas/a.json", editor: "notepad" });
    const s2 = registry.claim({ path: "/atlas/b.json", editor: "notepad" });
    s2.markEdited();

    const blocked = s1.rekey("/atlas/b.json");
    expect(blocked.ok).toBe(false);
    expect(registry.getByPath("/atlas/a.json")).toBe(s1);

    const moved = s1.rekey("/atlas/c.json");
    expect(moved.ok).toBe(true);
    expect(registry.getByPath("/atlas/a.json")).toBeUndefined();
    expect(registry.getByPath("/atlas/c.json")).toBe(s1);
  });
});

describe("closing the original document revision", () => {
  it("requires a real save or recoverable draft before releasing a dirty writer", async () => {
    const registry = new DocumentSessionRegistry();
    const session = registry.claim({ path: "/a.md", editor: "markdown", dirty: true });
    session.attachView({ viewId: "v", groupId: "g", writable: true });
    expect(await session.save()).toMatchObject({ kind: "failed" });
    expect(await session.close("v")).toMatchObject({ closed: false, reason: "failed" });
    expect(session.getSnapshot()).toMatchObject({ dirty: true, viewCount: 1 });
  });

  it.each(["save", "discard", "keep-draft"] as const)("keeps edits received during %s", async (choice) => {
    const registry = new DocumentSessionRegistry();
    const pending = deferred<void>();
    const entered = deferred<void>();
    const wait = () => {
      entered.resolve();
      return pending.promise;
    };
    const session = registry.claim({
      path: "/a.md", editor: "markdown", dirty: true, revision: 1,
      hooks: {
        onLastWriterClose: () => choice,
        onSave: async () => {
          await wait();
          return { kind: "saved", revision: 1 };
        },
        onDiscard: wait,
        onKeepDraft: wait,
      },
    });
    session.attachView({ viewId: "v", groupId: "g", writable: true });
    const closing = session.close("v");
    await entered.promise;
    session.markEdited();
    pending.resolve();
    expect(await closing).toMatchObject({ closed: false });
    expect(session.getSnapshot()).toMatchObject({ revision: 2, dirty: true, viewCount: 1 });
    expect(registry.get("/a.md")).toBe(session);
  });
});
