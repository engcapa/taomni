import { expect, it } from "vitest";
import { addedInput, sameAdded, validOutput, type OfflineAnswer } from "./acpOutput";
import { canSelectNdjson, turnAction } from "./acpTurnFile";
import { validTurnJsonl, validTurnNdjson } from "./acpTurnRecords";

const sample = '{"x":-0.000,"valid":true}';
const other = '{"valid":false,"x":2.0001}';

it("requires every NDJSON record to end and keeps the existing JSON Lines rule", () => {
  for (const newline of ["\r\n", "\n"]) {
    const body = sample + newline + "\t" + other + " ";
    expect(validTurnJsonl(body)).toBe(true);
    expect(validTurnNdjson(body)).toBe(false);
    expect(validTurnNdjson(body + newline)).toBe(true);
    expect(validTurnNdjson(body + newline + newline)).toBe(false);
    expect(validTurnNdjson(newline + body + newline)).toBe(false);
  }
  expect(validTurnNdjson(sample.padEnd(4095) + "\n")).toBe(true);
  expect(validTurnNdjson(sample.padEnd(4096) + "\n")).toBe(false);
  expect(validTurnNdjson((sample + "\n").repeat(128))).toBe(true);
  expect(validTurnNdjson((sample + "\n").repeat(129))).toBe(false);
});

it("keeps original decimal, field and newline restrictions on terminated rows", () => {
  for (const value of [
    "", " ", "[]", "[" + sample + "]", sample + "," + other, sample + "\r" + other, "\ufeff" + sample,
    sample.replace(",", ",\n"), sample.replace("x", "x\\u0031"), sample.replace("x", "secret"),
    sample.replace("-0.000", "1e2"), sample.replace("-0.000", "01"), sample.replace("true", '"public"'),
    sample.replace("true", "null"), sample.replace("true", "[]"), sample.replace("{", '{"x":1,'),
    sample.replace("true", "0"), sample.replace("x", "y"), sample + "\r\n" + other,
  ]) expect(validTurnNdjson(sample + "\n" + value + "\n"), value).toBe(false);
});

it("requires the NDJSON picker and one explicit marker even with a JSON Lines grant", () => {
  const caps = ["acp.textOutput", "acp.textFollowup", "acp.document", "acp.contextFollowup",
    "acp.turnDocument", "acp.turnDocumentSeries", "acp.workspaceSnapshot", "acp.turnWorkspace", "acp.turnNdjson"];
  expect(canSelectNdjson(caps)).toBe(true);
  for (const missing of caps) expect(canSelectNdjson([...caps.filter((c) => c !== missing), "acp.turnJsonl"])).toBe(false);
  const base = { files: 2, turn: 2, release: "e".repeat(64), bytes: 80 };
  const added = { ...base, ndjson: true as const };
  expect(addedInput(added, 2)).toBe(true);
  for (const wrong of [{ ...added, files: undefined }, { ...added, jsonl: true }, { ...added, records: true },
    ...[false, 1, null, undefined].map((ndjson) => ({ ...base, ndjson }))]) expect(addedInput(wrong, 2)).toBe(false);
  expect(sameAdded({ ...base, jsonl: true }, added)).toBe(false);
});

it("requires exactly six separate decisions when all workspace formats have been disclosed", () => {
  const target = { generation: "g", runId: "r", taskId: "t", dispatchId: "d", peerRef: "d".repeat(64), revision: "4" };
  const original = { kind: "snapshot" as const, files: 2, release: "c".repeat(64) };
  const documents = (["records", "sources", "jsonl", "tables", "tsv", "ndjson"] as const).map((key, i) => ({
    [key]: true as const, turn: 2 + i, release: String(i + 1).repeat(64), bytes: 125, files: 2,
  }));
  const issued: OfflineAnswer = { ...target, status: "textReady", review: "b".repeat(64),
    expiresAtMs: Date.now() + 250_000, messages: ["Public answer"],
    conversation: { original, turn: 7, canFollow: true, documents } };
  expect(validOutput(issued, target)).toBe(true);
  const ask = (mask: number) => turnAction(issued, "Compare samples", undefined, true, true,
    !!(mask & 1), !!(mask & 2), !!(mask & 4), !!(mask & 8), !!(mask & 16), !!(mask & 32));
  for (let mask = 0; mask < 63; mask++) expect(() => ask(mask)).toThrow();
  expect(ask(63)).toMatchObject({ type: "followTurnNdjson", reviewedNdjson: true, reviewedJsonl: true,
    reviewedTsv: true, reviewedRecords: true, reviewedTables: true, reviewedSources: true,
    approval: { kind: "reuseAll", known: documents, confirmed: true } });
});
