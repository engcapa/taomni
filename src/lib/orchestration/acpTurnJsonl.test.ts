import { expect, it } from "vitest";
import { addedInput, sameAdded, validOutput, type OfflineAnswer } from "./acpOutput";
import { canSelectJsonl, turnAction } from "./acpTurnFile";
import { validTurnRecords, validTurnJsonl } from "./acpTurnRecords";

const row = '{"x":-0.000,"valid":true}';
const other = '{"valid":false,"x":2.0001}';

it("retains the original decimal spelling, reordered fields and one consistent line ending", () => {
  for (const newline of ["\r\n", "\n"]) {
    const body = row + newline + "\t" + other + " ";
    expect(validTurnJsonl(body)).toBe(true);
    expect(validTurnJsonl(body + newline)).toBe(true);
    expect(validTurnJsonl(body + newline + " ")).toBe(false);
    expect(validTurnJsonl(body + newline + newline)).toBe(false);
    expect(validTurnJsonl(newline + body)).toBe(false);
    expect(validTurnRecords(body)).toBe(false);
  }
  expect(validTurnJsonl(row.padEnd(4096))).toBe(true);
  expect(validTurnJsonl(row.padEnd(4097))).toBe(false);
  expect(validTurnJsonl((row + "\n").repeat(128))).toBe(true);
  expect(validTurnJsonl((row + "\n").repeat(129))).toBe(false);
});

it("rejects invalid objects without coercing duplicate keys, numeric tokens or blank rows", () => {
  for (const value of [
    "", " ", "[]", "[" + row + "]", row + "," + other, row + "\r" + other, "\ufeff" + row,
    row.replace(",", ",\n"), row.replace("x", "x\\u0031"), row.replace("x", "secret"),
    row.replace("-0.000", "1e2"), row.replace("-0.000", "01"), row.replace("true", '"public"'),
    row.replace("true", "null"), row.replace("true", "[]"), row.replace("{", '{"x":1,'),
    row.replace("true", "0"), row.replace("x", "y"), row + "\r\n" + other,
  ]) expect(validTurnJsonl(row + "\n" + value + "\n"), value).toBe(false);
});

it("cannot treat an array grant or a pasted marker as approval for streaming records", () => {
  const caps = ["acp.textOutput", "acp.textFollowup", "acp.document", "acp.contextFollowup",
    "acp.turnDocument", "acp.turnDocumentSeries", "acp.workspaceSnapshot", "acp.turnWorkspace", "acp.turnJsonl"];
  expect(canSelectJsonl(caps)).toBe(true);
  for (const missing of caps) expect(canSelectJsonl([...caps.filter((c) => c !== missing), "acp.turnRecords", "acp.turnTsv"])).toBe(false);
  const base = { files: 2, turn: 2, release: "e".repeat(64), bytes: 80 };
  const added = { ...base, jsonl: true as const };
  expect(addedInput(added, 2)).toBe(true);
  for (const wrong of [{ ...added, files: undefined }, { ...added, tsv: true }, { ...added, records: true },
    ...[false, 1, null, undefined].map((jsonl) => ({ ...base, jsonl }))]) expect(addedInput(wrong, 2)).toBe(false);
  expect(sameAdded({ ...base, records: true }, added)).toBe(false);
});

it("checks every prior disclosure on a later question without adding another file", () => {
  const target = { generation: "g", runId: "r", taskId: "t", dispatchId: "d", peerRef: "d".repeat(64), revision: "4" };
  const original = { kind: "snapshot" as const, files: 2, release: "c".repeat(64) };
  const documents = (["records", "sources", "jsonl", "tables", "tsv"] as const).map((key, i) => ({
    [key]: true as const, turn: 2 + i, release: String(i + 1).repeat(64), bytes: 125, files: 2,
  }));
  const issued: OfflineAnswer = { ...target, status: "textReady", review: "b".repeat(64),
    expiresAtMs: Date.now() + 250_000, messages: ["Public answer"],
    conversation: { original, turn: 6, canFollow: true, documents } };
  expect(validOutput(issued, target)).toBe(true);
  const ask = (mask: number) => turnAction(issued, "Compare samples", undefined, true, true,
    !!(mask & 1), !!(mask & 2), !!(mask & 4), !!(mask & 8), !!(mask & 16));
  for (let mask = 0; mask < 31; mask++) expect(() => ask(mask)).toThrow();
  expect(ask(31)).toMatchObject({ type: "followTurnJsonl", reviewedJsonl: true, reviewedTsv: true, reviewedRecords: true,
    reviewedTables: true, reviewedSources: true, approval: { kind: "reuseAll", known: documents, confirmed: true } });
});
