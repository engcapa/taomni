import { expect, it } from "vitest";
import { addedInput, queuedFollowUp, sameAdded, validOutput, type OfflineAnswer } from "./acpOutput";
import { canSelectRecords, turnAction } from "./acpTurnFile";
import { validTurnRecords } from "./acpTurnRecords";

const target = { generation: "g", runId: "r", taskId: "t", dispatchId: "d", peerRef: "d".repeat(64), revision: "4" };
const added = { bytes: 60, turn: 2, release: "f".repeat(64), files: 2, records: true as const };
const original = { kind: "snapshot" as const, files: 2, release: "c".repeat(64) };
const review = "b".repeat(64);
function answer(): OfflineAnswer {
  return { ...target, review, status: "textReady", expiresAtMs: Date.now() + 250_000, messages: ["Public answer"],
    conversation: { turn: 1, canFollow: true, original } };
}

it("never grants JSON review from source, CSV or workspace access alone", () => {
  const capabilities = ["acp.textOutput", "acp.textFollowup", "acp.document", "acp.contextFollowup",
    "acp.turnDocument", "acp.turnDocumentSeries", "acp.workspaceSnapshot", "acp.turnWorkspace", "acp.turnRecords"];
  expect(canSelectRecords(capabilities)).toBe(true);
  for (const missing of capabilities) {
    const remaining = capabilities.filter((name) => name !== missing);
    expect(canSelectRecords([...remaining, "acp.turnSources", "acp.turnTables"])).toBe(false);
  }
});

it("accepts independent field order, decimal spelling, booleans and JSON spacing at exact bounds", () => {
  const record = '{"x":-0.000001,"y":999999999,"ok":true}';
  const reordered = '{"ok":false,\t"y":0, "x":-0}';
  expect(validTurnRecords(` [ \r\n ${record},\n ${reordered} ] `)).toBe(true);
  const row = '{"x":1,"y":2}';
  const list = (n: number) => "[" + Array(n).fill(row).join(",") + "]";
  expect(validTurnRecords(list(128))).toBe(true);
  expect(validTurnRecords(list(129))).toBe(false);
  expect(validTurnRecords(list(1).padEnd(4096))).toBe(true);
  expect(validTurnRecords(list(1).padEnd(4097))).toBe(false);
  const columns = Object.fromEntries(Array.from({ length: 16 }, (_, i) => ["c" + (i + 1), i]));
  expect(validTurnRecords(JSON.stringify([columns]))).toBe(true);
  expect(validTurnRecords(JSON.stringify([{ ...columns, x: 1 }]))).toBe(false);
});

it("rejects duplicate keys, nested data, arbitrary strings and numbers that would lose their spelling", () => {
  for (const value of [
    "", "[]", "[{}]", "{}", "null", '[{"x":1}]', '[{"x":1,"x":1,"y":2}]', '[{"x":1,"\\u0079":2}]',
    '[{"x":1,"c17":2}]', '[{"x":1,"name":2}]', '[{"x":1,"y":2},{"x":1,"z":2}]',
    '[{"x":1,"y":2},{"x":1,"y":true}]', '[{"x":1,"y":2,"z":3},{"x":1,"y":2}]',
    '[{"x":1,"y":2,}]', '[{"x":1,"y":2},]', '[{"x":1,"y":2}]0', '[{"x":1,"y":2}]\r',
    '\uFEFF[{"x":1,"y":2}]', '[{"x":1,"y":2}]\u00a0',
    ...["", "+1", "00", "1e1", "-.1", "-0.", "1.0000000", "1234567890", "1 1", "0x0", '"1"', "FALSE", "null", "[]",
      "{}", '"=1"', "truefalse", "NaN", "Infinity", "０", "1\u200b", "1;"].map((cell) => `[{"x":2,"y":${cell}}]`),
  ]) expect(validTurnRecords(value), JSON.stringify(value)).toBe(false);
});

it("binds the records marker to exact grouped receipts and rejects aliases and mixed types", () => {
  const initial = answer();
  const now = Date.now();
  const selection = { added, expiresAtMs: now + 40_000 };
  const receipt = { ...target, review, original, status: "followQueued", turn: 2, expiresAtMs: now + 12_000, added };
  expect(queuedFollowUp(receipt, initial, now, selection)).toBe(true);
  const { records: _records, ...plain } = added;
  for (const entry of [
    plain, { ...plain, tables: true }, { ...plain, sources: true }, { ...added, sources: true },
    { ...added, tables: true }, { ...added, files: 1 }, { ...added, relative: "q.json" },
    ...[false, 1, "true", undefined, null].map((records) => ({ ...added, records })),
  ]) {
    expect(sameAdded(entry, added)).toBe(false);
    expect(queuedFollowUp({ ...receipt, added: entry }, initial, now, selection)).toBe(false);
  }
  expect(addedInput({ turn: 2, release: added.release, bytes: 60, records: true }, 2)).toBe(false);
});

it("requires every distinct prior decision and sends no record data with the continuation", () => {
  const code = { files: 2, sources: true as const, turn: 3, bytes: 124, release: "2".repeat(64) };
  const table = { files: 2, tables: true as const, turn: 4, bytes: 36, release: "3".repeat(64) };
  const documents = [added, code, table];
  const issued = { ...answer(), conversation: { original, turn: 4, canFollow: true, documents } };
  expect(validOutput(issued, target)).toBe(true);
  const approve = (mask: number) => turnAction(issued, "Compare samples", undefined, true, true,
    !!(mask & 1), !!(mask & 2), !!(mask & 4));
  for (let mask = 0; mask < 7; mask++) expect(() => approve(mask)).toThrow();
  expect(approve(7)).toEqual({ type: "followTurnRecords", reviewedSources: true, reviewedTables: true, reviewedRecords: true,
    review, text: "Compare samples", original, useOriginal: true, confirmed: true,
    approval: { kind: "reuseAll", confirmed: true, known: documents } });
  expect(() => turnAction(answer(), "Start", undefined, true, true, false, false, true)).toThrow();
});
