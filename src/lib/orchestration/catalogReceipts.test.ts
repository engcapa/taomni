import { expect, it, vi } from "vitest";
import { createCatalogReceipts } from "./catalogReceipts";
import type { DatabaseRecord } from "./databaseSession";
import { checkedRemoteStart } from "./remoteSession";

const binding = { generation: "catalog-fixture", taskId: "task-1", dispatchId: "active" };
const review = "1c5782d1-2777-453e-96a1-c0af2b576397";
const base = Date.now() - 30000;

function operation(index: number, state: DatabaseRecord["state"] = "revoked"): DatabaseRecord {
  return {
    operationId: "f79718ff-9711-4b42-a30c-" + String(index).padStart(12, "0"),
    dispatchId: binding.dispatchId, state, startedAtMs: base + index,
    updatedAtMs: base + index + 1, expiresAtMs: base + index + 90000,
  };
}

function example() {
  const read = vi.fn<() => Promise<DatabaseRecord[]>>();
  const request = vi.fn(async () => { throw new Error(); });
  const records = createCatalogReceipts(read, request);
  const history = (rows: DatabaseRecord[]) => {
    read.mockResolvedValueOnce(rows);
    return records.history(binding);
  };
  function start(row: DatabaseRecord, visible: DatabaseRecord[]) {
    return records.start(async (previous) => {
      expect(previous).toEqual(visible);
      return checkedRemoteStart(binding, review, previous, row.startedAtMs, {
        status: "started", review, operationId: row.operationId, expiresAtMs: row.expiresAtMs,
      });
    });
  }
  return { records, history, start, read, request };
}

it.each(["revoked", "consumed", "cancelled", "interrupted", "unconfirmed", "permissions", "expired", "failed", "route"] as const)(
  "remembers the exact %s receipt through missing task history and accepts only its original return", async (state) => {
    const { history, records, request } = example();
    const row = operation(10, state);
    const observed = { ...row };
    await history([observed]);
    observed.state = "ready";
    await history([]);
    await history([{ ...operation(3), dispatchId: "previous" }]);
    for (const patch of [{ state: "ready" }, { state: "reading" }, { state: "cancelling" },
      { state: state === "consumed" ? "revoked" : "consumed" }, { dispatchId: "other" },
      { updatedAtMs: row.updatedAtMs + 1 }, { startedAtMs: row.startedAtMs + 1 }, { expiresAtMs: row.expiresAtMs - 1 }] as const) {
      await expect(history([{ ...row, ...patch }])).rejects.toThrow();
    }
    await expect(records.cancel(binding, row.operationId)).rejects.toThrow();
    expect(request).not.toHaveBeenCalled();
    expect(await history([row])).toEqual([row]);
  },
);

it("preserves the recent twenty terminal records across normal rolling histories and shorter reads", async () => {
  const { history, start } = example();
  for (let newest = 20; newest <= 62; newest += 3) {
    const page = Array.from({ length: 20 }, (_, offset) => operation(newest - offset));
    expect(await history(page)).toEqual(page);
  }
  await history([]);
  for (let index = 43; index <= 62; ++index) {
    await expect(history([operation(index, "ready")])).rejects.toThrow();
  }
  const entries = [operation(62), operation(50), operation(43)];
  expect(await history(entries)).toEqual(entries);
  const fresh = operation(63, "reading");
  expect(await start(fresh, entries)).toBe(fresh.operationId);
  expect(await history([fresh, ...entries])).toEqual([fresh, ...entries]);
  await expect(history([])).rejects.toThrow();
  await history([operation(63, "ready")]);
  await history([operation(63, "consumed")]);
  await history([]);
  await expect(history([fresh])).rejects.toThrow();
});

it("uses the latest Core order for equal timestamps and does not evict a newer record on older snapshots", async () => {
  const { history } = example();
  const sameTime = (index: number) => ({ ...operation(index), updatedAtMs: base + 500 });
  const page = Array.from({ length: 20 }, (_, i) => sameTime(20 - i));
  await history(page);
  const newer = [sameTime(21), ...page.slice(0, 19)];
  await history(newer);
  await history(Array.from({ length: 20 }, (_, i) => operation(80 - i)));
  await history([]);
  for (const row of newer) await expect(history([{ ...row, state: "ready" }])).rejects.toThrow();
  expect(await history(newer)).toEqual(newer);
});

it("rejects a reused operation after an empty read and accepts a distinct authorized operation", async () => {
  const { history, start } = example();
  const old = operation(2);
  await history([old]);
  await history([]);
  await expect(start(old, [])).rejects.toThrow();
  const fresh = operation(3, "ready");
  expect(await start(fresh, [])).toBe(fresh.operationId);
  expect(await history([fresh, old])).toEqual([fresh, old]);
});

it("rejects a late poll without learning its unverified terminal state", async () => {
  const { history, read, records } = example();
  const current = operation(3, "ready");
  await history([current]);
  let finish!: (rows: DatabaseRecord[]) => void;
  read.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  const pending = records.history(binding);
  await history([current]);
  finish([operation(3, "revoked")]);
  await expect(pending).rejects.toThrow();
  expect(await history([operation(3, "consumed")])).toEqual([operation(3, "consumed")]);
});

it("keeps rejected rows out of the comparison and separates panels with identical operation numbers", async () => {
  const a = example();
  const b = example();
  const old = operation(3);
  await a.history([old]);
  await a.history([]);
  await expect(a.history([operation(5), { ...old, state: "consumed" }])).rejects.toThrow();
  const fresh = operation(5, "ready");
  expect(await a.history([fresh, old])).toEqual([fresh, old]);
  await expect(a.records.history({ ...binding, dispatchId: "other" })).rejects.toThrow();
  expect(await b.history([operation(3, "reading")])).toEqual([operation(3, "reading")]);
});
