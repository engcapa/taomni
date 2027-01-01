import { expect, it } from "vitest";
import {
  allowedQuery, compatibleIndexes, historyBinding, validHistoryReply, type HistoryIndex, type HistorySource,
} from "./historySearch";
import { sourceWords } from "./historySourceGroup";

const context = { generation: "a", runId: "original" };

function reference(source: HistorySource, id: string) {
  const index: HistoryIndex = {
    source, indexRef: "146ad5d3-8f8e-4fe5-90a1-e19809a62ac9",
    revision: 2, state: "ready", indexed: 1, excluded: 0,
  };
  const binding = historyBinding(index);
  return validHistoryReply({
    ...context, indexes: [index], results: [{ ...binding, entities: [id], more: false }],
  }, context, { type: "query", indexes: [binding], query: "local" });
}

it.each(["1", "9007199254740993", "9223372036854775807"])(
  "R2226 preserves exact positive SQLite sequence text %s", (value) => {
    expect(reference("events", value)).toBe(true);
  },
);

it.each(["0", "01", "-1", "+7", "1.1", "1e8", "９", "9223372036854775808", "9999999999999999999"])(
  "R2226 rejects an impossible event sequence %s", (value) => {
    expect(reference("events", value)).toBe(false);
  },
);

it("R2226 keeps legacy public session labels in the original run", () => {
  expect(reference("sessions", "old.Session-21:fixture")).toBe(true);
  expect(reference("sessions", "sess-disp-10000000000040008000000000000001")).toBe(true);
  expect(reference("sessions", "private/path")).toBe(false);
});

it.each(["token:fixture", "vault:fixture", "ghp_synthetic000", "sk-proj-synthetic000"])(
  "R2226 suppresses a restricted reference even as a legacy label %s", (value) => {
    expect(reference("sessions", value)).toBe(false);
    expect(reference("tasks", value)).toBe(false);
  },
);

it.each([
  "汉".repeat(32), "𠀀".repeat(32), "漢".repeat(29) + " test.資料", "a-".repeat(32),
  "  payment   received  ", "A".repeat(256), "é".repeat(128), "one two three four five six seven eight",
  "धर्मक्षेत्र", "gói dữ liệu", "한글".repeat(40), "שלום עולם", "данные", "١٢٣٤", "㐀".repeat(31) + "abc123",
])("R2226 preserves valid literal queries %s", (query) => {
  expect(allowedQuery(query)).toBe(true);
});

it.each([
  "汉".repeat(33), "𠀀".repeat(33), "㐀".repeat(33), "漢".repeat(30) + " test.資料",
  "a-".repeat(33), "é".repeat(129), "one two three four five six seven eight nine",
  "one ! two", "one\u0085two", "x\u202eeta", "x\u2067y", "Bearer synthetic-value", "token=fixture",
])("R2226 rejects an invalid query before approval or reading %s", (query) => {
  expect(allowedQuery(query)).toBe(false);
  expect(sourceWords(query)).toBe(false);
});

it("R2226 preserves the stricter mixed-source grammar", () => {
  for (const query of ["  abc ", "old/session", "word+word", "東京？大阪"]) {
    expect(allowedQuery(query)).toBe(true);
    expect(sourceWords(query)).toBe(false);
  }
});

it("R2226 permits external progress or invalidation but no regression or reuse of a stale index", () => {
  const old: HistoryIndex = {
    source: "tasks", indexRef: "208e6a6e-9f54-445c-aba7-f4f846aac329",
    state: "partial", revision: 2, indexed: 28, excluded: 4,
  };
  const next: HistoryIndex = { ...old, state: "ready", revision: 3, indexed: 37, excluded: 5 };
  const stale: HistoryIndex = { ...next, state: "stale", revision: 4 };
  expect(compatibleIndexes([old], [next])).toBe(true);
  expect(compatibleIndexes([old], [stale])).toBe(true);
  expect(compatibleIndexes([old], [{ ...next, indexed: 27, excluded: 15 }])).toBe(false);
  expect(compatibleIndexes([old], [{ ...next, indexed: 39, excluded: 3 }])).toBe(false);
  expect(compatibleIndexes([next], [stale])).toBe(true);
  expect(compatibleIndexes([stale], [stale])).toBe(true);
  expect(compatibleIndexes([stale], [{ ...next, revision: 5, indexed: 100 }])).toBe(false);
  expect(compatibleIndexes([stale], [])).toBe(true);
  expect(compatibleIndexes([stale], [{ ...old, indexRef: crypto.randomUUID() }])).toBe(true);
});

it("R2226 reserves revision 258 for invalidation after at most 256 pages", () => {
  const check = (state: HistoryIndex["state"], revision: number) => validHistoryReply({
    ...context,
    indexes: [{
      source: "events", indexRef: "047ff447-b189-4692-b88f-fde82cb1ffe3",
      state, revision, indexed: 8191, excluded: 1,
    }],
    results: null,
  }, context, { type: "status" });
  expect(check("ready", 257)).toBe(true);
  expect(check("limited", 257)).toBe(true);
  expect(check("stale", 258)).toBe(true);
  expect(check("ready", 258)).toBe(false);
  expect(check("limited", 258)).toBe(false);
});

it("R2226 allows a term cap before the record cap, even when the next page cannot include its first row", () => {
  // 341 rows of 192 tokens or 352 of 186 leave 64 tokens. Core ignores
  // the first over-budget row when reporting indexed and excluded counts.
  const previous: HistoryIndex = {
    source: "tasks", indexRef: "72dbb79a-2b03-426c-9adf-0b3d33b2226c",
    revision: 12, state: "partial", indexed: 352, excluded: 0,
  };
  const first: HistoryIndex = { ...previous, indexed: 341, state: "limited" };
  expect(validHistoryReply({ ...context, indexes: [first], results: null }, context, { type: "status" })).toBe(true);
  const limited: HistoryIndex = { ...previous, revision: 13, state: "limited" };
  expect(validHistoryReply({ ...context, indexes: [limited], results: null }, context, {
    type: "continue", current: historyBinding(previous),
  }, previous)).toBe(true);
  expect(compatibleIndexes([previous], [limited])).toBe(true);
  expect(compatibleIndexes([limited], [{ ...limited, revision: 14, state: "stale" }])).toBe(true);
});
