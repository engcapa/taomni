import { describe, expect, it, vi } from "vitest";
import { createDocumentCheckpoint, createDraftTimer } from "./documentCheckpoint.js";

const sample = (revision) => Uint8Array.of(revision);

function writer(lease) {
  return vi.fn(async (revision, operations, data) => ({ draftId: lease.id, revision, operations, bytes: data.byteLength }));
}

describe("engine document checkpoints", () => {
  it("queues writes and reuses the revision already serialized for a save", async () => {
    const lease = { id: "sheet" };
    const write = writer(lease);
    let finish;
    const started = Promise.withResolvers();
    lease.persist = write.mockImplementationOnce((revision, operations, data) => new Promise((resolve) => {
      finish = () => resolve({ draftId: lease.id, revision, operations, bytes: data.byteLength });
      started.resolve();
    }));
    const serialize = vi.fn(sample);
    const owner = createDocumentCheckpoint({ lease, serialize });
    const first = owner.persist(2, 1);
    expect(owner.persist(2, 1)).toBe(first);
    const second = owner.persist(3, 2);
    expect(await owner.bytes(3)).toEqual(sample(3));
    expect(serialize.mock.calls).toEqual([[2], [3]]);
    await started.promise;
    expect(write).toHaveBeenCalledExactlyOnceWith(2, 1, sample(2));
    finish();
    await expect(second).resolves.toBe(true);
    expect(write.mock.calls[1]).toEqual([3, 2, sample(3)]);
  });

  it("ignores a write that was still waiting for candidate bytes when the editor closed", async () => {
    const lease = { id: "sheet" };
    lease.persist = writer(lease);
    let finish;
    const owner = createDocumentCheckpoint({
      lease, serialize: () => new Promise((resolve) => { finish = resolve; }),
    });
    const pending = owner.persist(2, 1);
    await Promise.resolve();
    owner.close();
    finish(sample(2));
    await expect(pending).resolves.toBe(false);
    expect(lease.persist).not.toHaveBeenCalled();
  });

  it("checks the acknowledgement and retries after a failed write", async () => {
    const lease = { id: "sheet" };
    lease.persist = writer(lease).mockResolvedValueOnce({ draftId: "other", revision: 3, bytes: 1 });
    const owner = createDocumentCheckpoint({ lease, serialize: sample });
    await expect(owner.persist(3, 1)).rejects.toThrow("acknowledgement did not match");
    await expect(owner.persist(3, 1)).resolves.toBe(true);
    expect(lease.persist).toHaveBeenCalledTimes(2);
  });

  it("retains a recovered draft at the same revision and drops only this lease's revision", async () => {
    const recovered = { draftId: "sheet", revision: 4, operations: 2, bytes: 1 };
    const lease = { id: "sheet", discard: vi.fn().mockResolvedValue(true) };
    lease.persist = writer(lease);
    lease.list = vi.fn().mockResolvedValue([{ draftId: "other", version: { draftId: "other", revision: 7 } },
      { draftId: "sheet", version: recovered }]);
    const owner = createDocumentCheckpoint({ lease, recovered, serialize: sample });
    await expect(owner.persist(4, 2)).resolves.toBe(true);
    expect(lease.persist).not.toHaveBeenCalled();
    await owner.discard({ current: () => false });
    expect(lease.discard).not.toHaveBeenCalled();
    await owner.discard({ discover: true });
    expect(lease.discard).toHaveBeenCalledExactlyOnceWith("sheet", 4);
  });
});

describe("automatic draft scheduling", () => {
  it("takes the latest revision after five seconds of uninterrupted edits", () => {
    vi.useFakeTimers();
    try {
      const timer = createDraftTimer();
      const write = vi.fn();
      timer.schedule(() => write(1));
      for (let revision = 2; revision <= 5; revision++) {
        vi.advanceTimersByTime(1000);
        timer.schedule(() => write(revision));
      }
      expect(write).not.toHaveBeenCalled();
      vi.advanceTimersByTime(1000);
      expect(write).toHaveBeenCalledExactlyOnceWith(5);
      vi.advanceTimersByTime(1500);
      expect(write).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it("writes after an idle period and cancels both timers for a retired draft", () => {
    vi.useFakeTimers();
    try {
      const timer = createDraftTimer();
      const write = vi.fn();
      timer.schedule(() => write(1));
      vi.advanceTimersByTime(500);
      timer.schedule(() => write(2));
      vi.advanceTimersByTime(1499);
      expect(write).not.toHaveBeenCalled();
      vi.advanceTimersByTime(1);
      expect(write).toHaveBeenCalledExactlyOnceWith(2);
      timer.schedule(() => write(3));
      timer.cancel();
      vi.advanceTimersByTime(5000);
      expect(write).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });
});
