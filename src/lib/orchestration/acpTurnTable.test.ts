import { expect, it } from "vitest";
import { addedInput, queuedFollowUp, sameAdded, validOutput, type OfflineAnswer } from "./acpOutput";
import { canSelectTables, turnAction } from "./acpTurnFile";
import { validTurnTable } from "./acpTurnTable";

const target = { generation: "g", runId: "r", taskId: "t", dispatchId: "d", peerRef: "d".repeat(64), revision: "4" };
const added = { bytes: 42, turn: 2, release: "f".repeat(64), files: 2, tables: true as const };
const original = { kind: "snapshot" as const, files: 2, release: "c".repeat(64) };
const review = "b".repeat(64);
function answer(): OfflineAnswer {
  return { ...target, review, status: "textReady", expiresAtMs: Date.now() + 250_000, messages: ["Public answer"],
    conversation: { turn: 1, canFollow: true, original } };
}

it("allows only the complete inline workspace and table capability chain", () => {
  const capabilities = ["acp.textOutput", "acp.textFollowup", "acp.document", "acp.contextFollowup",
    "acp.turnDocument", "acp.turnDocumentSeries", "acp.workspaceSnapshot", "acp.turnWorkspace", "acp.turnTables"];
  expect(canSelectTables(capabilities)).toBe(true);
  for (const missing of capabilities) {
    expect(canSelectTables([...capabilities.filter((name) => name !== missing), "acp.turnSources"])).toBe(false);
  }
});

it("keeps CRLF, decimal precision, header and column limits in sync with the reader", () => {
  for (const delimiter of ["\n", "\r\n"]) {
    const rows = ["sample,c16,ok", "0,-0.000001,false", "999999999,0,true"].join(delimiter);
    expect(validTurnTable(rows)).toBe(true);
    expect(validTurnTable(rows + delimiter)).toBe(true);
  }
  const header = Array.from({ length: 16 }, (_, i) => "c" + (i + 1)).join(",");
  const row = "\n" + Array(16).fill("1").join(",");
  expect(validTurnTable(header + row.repeat(126))).toBe(true);
  expect(validTurnTable(header + row.repeat(128))).toBe(false);
  expect(validTurnTable(header + ",x" + row + ",2")).toBe(false);
  expect(validTurnTable("x,y" + "\n1,2".repeat(128))).toBe(true);
  expect(validTurnTable("x,y" + "\n1,2".repeat(129))).toBe(false);
});

it("rejects inconsistent columns, formulas, arbitrary headings, missing data and ambiguous separators", () => {
  for (const value of [
    "count,Name\n1,2", "x,x\n1,2", "c1,c17\n1,2", "c01,c2\n1,2", "x,y\n1,\"2\"",
    "x,y\n1,2\ntrue,2", "x,y\nfalse,false\ntrue,1", "x,y\n1,2\n\n", "x,y\n1,2,3", "x,y\n1",
    "x,y\r\n1,2\n", "x,y\n1,2\r\n", "x,y\n", "x,y", "x\n1", "x,y\n1,2\r", "x,y\n1,2\u2028",
    ...["", " 1", "+1", "-2+3", "1.e2", "0.", "0.0000001", "01", "1234567890", "=1", "@SUM", "true ", "FALSE", "null",
      "\t-1", "０", "1\u200b", "1;", "NaN", "1/2"].map((value) => "x,y\n2," + value),
  ]) expect(validTurnTable(value), JSON.stringify(value)).toBe(false);
});

it("rejects legacy, mixed, relabelled and malformed receipts even with the exact file lengths", () => {
  const initial = answer();
  const now = Date.now();
  const selection = { added, expiresAtMs: now + 40_000 };
  const receipt = { ...target, review, original, status: "followQueued", turn: 2, expiresAtMs: now + 12_000, added };
  expect(queuedFollowUp(receipt, initial, now, selection)).toBe(true);
  const { tables: _tables, ...plain } = added;
  for (const entry of [plain, { ...plain, sources: true }, { ...added, sources: true }, { ...added, files: 1 },
    ...[false, 1, "true", undefined, null].map((tables) => ({ ...added, tables }))]) {
    expect(sameAdded(entry, added)).toBe(false);
    expect(queuedFollowUp({ ...receipt, added: entry }, initial, now, selection)).toBe(false);
  }
  expect(addedInput({ ...added, sources: true }, 2)).toBe(false);
  expect(addedInput({ turn: 2, release: added.release, bytes: 42, tables: true }, 2)).toBe(false);
  expect(addedInput({ ...added, path: "q.csv" }, 2)).toBe(false);
});

it("requires both decisions on every question about a mixed history without sending the inputs again", () => {
  const code = { files: 2, sources: true as const, turn: 3, bytes: 124, release: "2".repeat(64) };
  const documents = [added, code];
  const issued = { ...answer(), conversation: { original, turn: 3, canFollow: true, documents } };
  expect(validOutput(issued, target)).toBe(true);
  const approve = (sources: boolean, tables: boolean) => turnAction(issued, "Compare the samples", undefined, true, true, sources, tables);
  expect(() => approve(true, false)).toThrow();
  expect(() => approve(false, true)).toThrow();
  expect(() => approve(false, false)).toThrow();
  expect(approve(true, true)).toEqual({ type: "followTurnTables", reviewedSources: true, reviewedTables: true,
    review, text: "Compare the samples", original, useOriginal: true, confirmed: true,
    approval: { kind: "reuseAll", confirmed: true, known: documents } });
  expect(() => turnAction(answer(), "First question", undefined, true, true, false, true)).toThrow();
});
