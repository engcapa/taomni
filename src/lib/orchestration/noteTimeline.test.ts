import { expect, it } from "vitest";
import { projectedHistory, projectedTimeline, sameRetention, validRetention, type PreviousBody } from "./noteRetention";

const ids = Array.from({ length: 10 }, () => crypto.randomUUID());
function entry(index: number, bytes = 3): PreviousBody {
  return { versionId: ids[index], authorizedAtMs: 500 - index, bytes };
}

function decision(mode: "update" | "undo" | "redo" = "redo") {
  const before = "当前";
  const past = [entry(3), entry(4)];
  const future = [entry(1), entry(2)];
  return {
    mode, before, after: mode === "update" ? null : "中", hasPrevious: true, hasNext: true, versionId: ids[0],
    authorizedAtMs: 500, createdBy: ids[4], review: ids[5], operationId: ids[6],
    retention: projectedTimeline(mode, before, past, future),
  };
}

it("shares exactly four positions and checks the chronology independently on either side", () => {
  const review = decision();
  expect(validRetention(review, true)).toBe(true);
  expect(validRetention(review)).toBe(false);
  expect(review.retention).toMatchObject({
    bytes: 6, nextCount: 3, nextBytes: 12, evicted: 0,
    redo: { bytes: 6, nextCount: 1, nextBytes: 3, evicted: 0 },
  });
  const previous = decision("undo");
  expect(validRetention(previous, true)).toBe(true);
  expect(previous.retention).toMatchObject({
    nextCount: 1, nextBytes: 3, evicted: 0, redo: { nextCount: 3, nextBytes: 12, evicted: 0 },
  });
  const update = decision("update");
  expect(validRetention(update, true)).toBe(true);
  expect(update.retention).toMatchObject({
    nextCount: 3, nextBytes: 12, evicted: 0, redo: { nextCount: 0, nextBytes: 0, evicted: 2 },
  });
  const legacy = projectedHistory("update", review.before, review.retention.entries);
  expect(sameRetention(legacy, update.retention)).toBe(false);
  expect(sameRetention(update.retention, legacy)).toBe(false);
  expect(sameRetention(update.retention, structuredClone(update.retention))).toBe(true);
});

it("retains the entire immediate inverse and removes whole farthest bodies when bytes run out", () => {
  const full = "公".repeat(5461) + "a";
  const { entries, redo } = decision().retention;
  const next = projectedTimeline("redo", full, entries, redo.entries);
  expect(next).toMatchObject({ nextBytes: 16384, nextCount: 1, evicted: 2, redo: { nextCount: 0, evicted: 1 } });
  const prior = projectedTimeline("undo", full, entries, redo.entries);
  expect(prior).toMatchObject({ nextCount: 0, evicted: 1, redo: { nextCount: 1, nextBytes: 16384, evicted: 2 } });
  expect(projectedTimeline("undo", full.slice(1), entries, redo.entries))
    .toMatchObject({ nextCount: 1, evicted: 0, redo: { nextCount: 1, nextBytes: 16381, evicted: 2 } });
  expect(projectedTimeline("redo", full.slice(1), entries, redo.entries))
    .toMatchObject({ nextCount: 1, nextBytes: 16381, evicted: 2, redo: { nextCount: 1, nextBytes: 3, evicted: 0 } });
  expect(validRetention({ ...decision(), before: full, retention: next }, true)).toBe(true);
  expect(validRetention({ ...decision(), before: full + "a", retention: next }, true)).toBe(false);
});

it("rejects identical IDs on different sides, future creation IDs, forged counts and unrelated fields", () => {
  const view = decision();
  const { entries, redo } = view.retention;
  for (const change of [{ versionId: ids[0] }, { versionId: ids[2] }, { versionId: ids[3] }, { versionId: ids[4] },
    { versionId: ids[5] }, { versionId: ids[6] }, { authorizedAtMs: 490 }, { authorizedAtMs: 501 },
    { bytes: 0 }, { bytes: 1.25 }, { bytes: 16385 }, { body: "new" }]) {
    const later = [{ ...entry(1), ...change }, entry(2)];
    const retention = projectedTimeline("redo", view.before, entries, later);
    expect(validRetention({ ...view, retention }, true)).toBe(false);
  }
  for (const mismatch of [{ evicted: 2 }, { nextCount: 0 }, { nextBytes: 4 }, { bytes: 3 }, { extra: true },
    { entries: [] }, { entries: null }, { entries: [...redo.entries].reverse() }]) {
    const retention = { ...view.retention, redo: { ...redo, ...mismatch } } as typeof view.retention;
    expect(validRetention({ ...view, retention }, true)).toBe(false);
    expect(sameRetention(view.retention, retention)).toBe(false);
  }
  const repeated = [entry(1), entry(2), entry(7)];
  const tooMany = projectedTimeline("redo", view.before, entries, repeated);
  expect(validRetention({ ...view, retention: tooMany }, true)).toBe(false);
  const tooLarge = projectedTimeline("redo", view.before, entries, [entry(1), entry(2, 16376)]);
  expect(validRetention({ ...view, retention: tooLarge }, true)).toBe(false);
  for (const change of [{ after: "no" }, { after: null }, { hasNext: false }, { hasPrevious: false },
    { mode: "update" as const }, { createdBy: ids[0] }, { retention: undefined }]) {
    expect(validRetention({ ...view, ...change }, true)).toBe(false);
  }
});

it("allows a verified redo-only state and rejects advancing past an empty forward side", () => {
  const source = decision();
  const later = source.retention.redo.entries;
  const forward = { ...source, hasPrevious: false, retention: projectedTimeline("redo", source.before, [], later) };
  expect(validRetention(forward, true)).toBe(true);
  expect(validRetention({ ...forward, retention: projectedTimeline("redo", source.before, [], []), hasNext: false }, true)).toBe(false);
  expect(validRetention({ ...forward, createdBy: source.versionId }, true)).toBe(false);
  expect(validRetention({ ...forward, createdBy: ids[2] }, true)).toBe(false);
});
