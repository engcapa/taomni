import { expect, it } from "vitest";
import { projectedHistory, sameRetention, validRetention, type PreviousBody } from "./noteRetention";

const ids = Array.from({ length: 9 }, () => crypto.randomUUID());
function entry(n: number, bytes = 3): PreviousBody {
  return { versionId: ids[n], authorizedAtMs: 500 - n, bytes };
}

function proposal() {
  const mode = "update" as const;
  const before = "公开";
  return { mode, versionId: ids[0], authorizedAtMs: 500, createdBy: ids[4],
    before, hasPrevious: true, after: null, review: ids[5], operationId: ids[6],
    retention: projectedHistory(mode, before, [entry(1), entry(2), entry(3), entry(4)]) };
}

it("counts full UTF-8 bytes and discards only the oldest whole predecessors", () => {
  const current = proposal();
  expect(validRetention(current)).toBe(true);
  expect(current.retention).toMatchObject({ bytes: 12, nextCount: 4, nextBytes: 15, evicted: 1 });
  const exact = projectedHistory("update", "公".repeat(5460) + "a", current.retention.entries);
  expect(exact).toMatchObject({ bytes: 12, nextCount: 2, nextBytes: 16384, evicted: 3 });
  const full = projectedHistory("update", "公".repeat(5461) + "a", current.retention.entries);
  expect(full).toMatchObject({ nextCount: 1, nextBytes: 16384, evicted: 4 });
  expect(validRetention({ ...current, before: "公".repeat(5461) + "a", retention: full })).toBe(true);
  expect(current.retention.entries.map((e) => e.versionId)).toEqual(ids.slice(1, 5));
});

it("can consume exactly one immediate body and never interprets a removed body as a redo", () => {
  const source = proposal();
  const mode = "undo" as const;
  const prior = [entry(1, 6), entry(2, 1), entry(3, 5)];
  const restore = { ...source, mode, after: "公开", before: "Header", retention: projectedHistory(mode, "", prior) };
  expect(restore.retention).toMatchObject({ bytes: 12, nextCount: 2, nextBytes: 6, evicted: 0 });
  expect(validRetention(restore)).toBe(true);
  expect(validRetention({ ...restore, after: "a" })).toBe(false);
  expect(validRetention({ ...restore, after: null })).toBe(false);
  expect(validRetention({ ...restore, hasPrevious: false })).toBe(false);
  expect(validRetention({ ...restore, retention: projectedHistory(mode, "", []) })).toBe(false);
  expect(projectedHistory(mode, "irrelevant", prior.slice(0, 1))).toMatchObject({ nextCount: 0, nextBytes: 0 });
});

it("rejects unrelated fields, repeated or misplaced decisions, and inverted chronology", () => {
  const source = proposal();
  const previous = entry(1);
  for (const patch of [{ versionId: "" }, { versionId: ids[0] }, { versionId: ids[4] },
    { versionId: ids[5] }, { versionId: ids[6] }, { versionId: ids[2] }, { authorizedAtMs: 0 },
    { authorizedAtMs: 501 }, { authorizedAtMs: 490 }, { bytes: 0 }, { bytes: 16385 }, { bytes: 0.5 },
    { noteId: ids[7] }, { body: "older" }]) {
    const entries = [{ ...previous, ...patch }, entry(2)];
    const retention = projectedHistory("update", source.before, entries);
    expect(validRetention({ ...source, retention })).toBe(false);
  }
  const entries = [entry(1, 8192), entry(2, 8193)];
  expect(validRetention({ ...source, retention: projectedHistory("update", source.before, entries) })).toBe(false);
  expect(validRetention({ ...source, createdBy: source.versionId })).toBe(false);
  expect(validRetention({ ...source, hasPrevious: false })).toBe(false);
});

it("never accepts a projection with hidden removals, altered limits, unknown members or missing totals", () => {
  const source = proposal();
  const approved = source.retention;
  for (const patch of [{ bytes: 0 }, { nextBytes: 14 }, { nextCount: 3 }, { evicted: 0 },
    { maxCount: 5 }, { maxBytes: 32768 }, { skipped: true }, { entries: [] }, { entries: null }]) {
    const retention = { ...approved, ...patch } as typeof approved;
    expect(validRetention({ ...source, retention })).toBe(false);
    expect(sameRetention(approved, retention)).toBe(false);
  }
  const altered = { ...approved, entries: [entry(7), ...approved.entries.slice(1)] };
  expect(sameRetention(approved, altered)).toBe(false);
  expect(sameRetention(approved, structuredClone(approved))).toBe(true);
  expect(sameRetention(approved, undefined)).toBe(false);
  expect(sameRetention(undefined, undefined)).toBe(true);
});
