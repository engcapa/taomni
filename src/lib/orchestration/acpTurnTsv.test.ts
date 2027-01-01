import { expect, it } from "vitest";
import { addedInput, queuedFollowUp, sameAdded, validOutput, type OfflineAnswer } from "./acpOutput";
import { canSelectTsv, turnAction } from "./acpTurnFile";
import { validTurnTable, validTurnTsv } from "./acpTurnTable";

const target = { generation: "g", runId: "r", taskId: "t", dispatchId: "d", peerRef: "d".repeat(64), revision: "4" };
const added = { bytes: 60, turn: 2, release: "f".repeat(64), files: 2, tsv: true as const };
const original = { kind: "snapshot" as const, files: 2, release: "c".repeat(64) };
const review = "b".repeat(64);
function answer(): OfflineAnswer {
  return { ...target, review, status: "textReady", expiresAtMs: Date.now() + 250_000, messages: ["Public answer"],
    conversation: { turn: 1, canFollow: true, original } };
}

it("requires the dedicated TSV picker and original workspace capabilities", () => {
  const capabilities = ["acp.textOutput", "acp.textFollowup", "acp.document", "acp.contextFollowup",
    "acp.turnDocument", "acp.turnDocumentSeries", "acp.workspaceSnapshot", "acp.turnWorkspace", "acp.turnTsv"];
  expect(canSelectTsv(capabilities)).toBe(true);
  for (const missing of capabilities) {
    const remaining = capabilities.filter((name) => name !== missing);
    expect(canSelectTsv([...remaining, "acp.turnRecords", "acp.turnSources", "acp.turnTables"])).toBe(false);
  }
});

it("keeps tabs and original line endings isolated from ordinary CSV", () => {
  for (const ending of ["\n", "\r\n"]) {
    const sample = ["c1\tvalue\tok", "-0\t-9.001000\ttrue", "999999999\t0.4\tfalse"].join(ending);
    expect(validTurnTsv(sample)).toBe(true);
    expect(validTurnTsv(sample + ending)).toBe(true);
    expect(validTurnTable(sample)).toBe(false);
    expect(validTurnTsv(sample.replaceAll("\t", ","))).toBe(false);
    for (const bad of ["1\t1", "1\t1\t", "1\t\ttrue", "\t1\ttrue", "1,1,true", "1 1 true", "1\t1\t0",
      "1\t+1\tfalse", "02\t-3\ttrue", "1\t=4\tfalse", "1\t2.3e4\tfalse", "1\t2\tTRUE", "1\t 2\tfalse"]) {
      expect(validTurnTsv(sample + ending + bad)).toBe(false);
    }
  }
  for (const bad of ["x\tx\n1\t2", "secret\tok\n1\t2", "x\ty\n1\t2\r\n", "x\ty\r1\t2", "x\ty\n1\t2\n\n",
    "x\ty\n1\t\u200b2", "x\ty\n1\t2\r", "x\ty\n1\t2\t3", "x\ty", "\ufeffx\ty\n1\t2", "x\ty\n1\t2\n1\tfalse"]) {
    expect(validTurnTsv(bad)).toBe(false);
  }
  expect(validTurnTsv("x\ty" + "\n-0\t1".repeat(128))).toBe(true);
  expect(validTurnTsv("x\ty" + "\n-0\t1".repeat(129))).toBe(false);
  const names = Array.from({ length: 16 }, (_, i) => "c" + (i + 1)).join("\t");
  const row = "\n" + Array(16).fill("1").join("\t");
  expect(validTurnTsv(names + row)).toBe(true);
  expect(validTurnTsv(names + row.repeat(128))).toBe(false);
  expect(validTurnTsv(names + "\tx" + row + "\t1")).toBe(false);
});

it("binds the tsv marker to exact grouped receipts and rejects aliases and mixed types", () => {
  const initial = answer();
  const now = Date.now();
  const selection = { added, expiresAtMs: now + 40_000 };
  const receipt = { ...target, review, original, status: "followQueued", turn: 2, expiresAtMs: now + 12_000, added };
  expect(queuedFollowUp(receipt, initial, now, selection)).toBe(true);
  const { tsv: _tsv, ...plain } = added;
  for (const entry of [
    plain, { ...plain, records: true }, { ...added, records: true }, { ...plain, tables: true }, { ...plain, sources: true }, { ...added, sources: true },
    { ...added, tables: true }, { ...added, files: 1 }, { ...added, relative: "q.tsv" },
    ...[false, 1, "true", undefined, null].map((tsv) => ({ ...added, tsv })),
  ]) {
    expect(sameAdded(entry, added)).toBe(false);
    expect(queuedFollowUp({ ...receipt, added: entry }, initial, now, selection)).toBe(false);
  }
  expect(addedInput({ turn: 2, release: added.release, bytes: 60, tsv: true }, 2)).toBe(false);
});

it("requires every earlier category without inheriting a CSV or record decision", () => {
  const code = { files: 2, sources: true as const, turn: 3, bytes: 124, release: "2".repeat(64) };
  const table = { files: 2, tables: true as const, turn: 4, bytes: 36, release: "3".repeat(64) };
  const json = { files: 2, records: true as const, turn: 5, bytes: 62, release: "4".repeat(64) };
  const documents = [added, code, table, json];
  const issued = { ...answer(), conversation: { original, turn: 5, canFollow: true, documents } };
  expect(validOutput(issued, target)).toBe(true);
  const approve = (mask: number) => turnAction(issued, "Compare samples", undefined, true, true,
    !!(mask & 1), !!(mask & 2), !!(mask & 4), !!(mask & 8));
  for (let mask = 0; mask < 15; mask++) expect(() => approve(mask)).toThrow();
  expect(approve(15)).toEqual({ type: "followTurnTsv", reviewedTsv: true, reviewedSources: true,
    reviewedTables: true, reviewedRecords: true, review, text: "Compare samples", original, useOriginal: true,
    confirmed: true, approval: { kind: "reuseAll", confirmed: true, known: documents } });
  expect(() => turnAction(answer(), "Start", undefined, true, true, false, false, false, true)).toThrow();
});
