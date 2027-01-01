import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { addedInput, queuedFollowUp, sameAdded, validOutput, type OfflineAnswer } from "./acpOutput";
import { columnLayout, validTurnColumns } from "./acpTurnColumns";
import { canSelectColumns, canSelectObjects, canSelectRecords, pickTurnGroup, turnAction } from "./acpTurnFile";
import { validTurnJsonl, validTurnNdjson, validTurnObject, validTurnRecords } from "./acpTurnRecords";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
});
afterEach(() => {
  vi.unstubAllGlobals();
  invoke.mockReset();
});

const first = "{\r\n  \"sample\":[1,2],\r\n  \"ratio\":[-0.4000,-0],\r\n  \"ok\":[true,false]\r\n}\r\n";
const second = '{"x":[3.500],"valid":[true]}';
const target = { generation: "g", runId: "r", taskId: "t", dispatchId: "d", peerRef: "d".repeat(64), revision: "4" };
const original = { kind: "snapshot" as const, files: 2, release: "c".repeat(64) };
const review = "b".repeat(64);
const batch = { turn: 2, release: "e".repeat(64), files: 2, bytes: 99 };
const columns = { ...batch, columns: true as const };
const encoder = new TextEncoder();

function answer(): OfflineAnswer {
  return { ...target, review, status: "textReady", expiresAtMs: Date.now() + 250_000, messages: ["Public measurements"],
    conversation: { turn: 1, canFollow: true, original } };
}

async function preview(texts = [first, second]) {
  const entries = await Promise.all(texts.map(async (text, index) => {
    const data = encoder.encode(text);
    const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", data));
    return { ordinal: index + 1, relative: "data/测量" + index + ".json", text, bytes: data.byteLength,
      digest: Array.from(hash, (byte) => byte.toString(16).padStart(2, "0")).join("") };
  }));
  const added = { ...columns, files: entries.length, bytes: entries.reduce((n, entry) => n + entry.bytes, 0) };
  return { ...target, review, status: "turnColumnsReady", added, entries, expiresAtMs: Date.now() + 60_000 };
}

it("counts measurements independently of physical lines and preserves decimal spellings", () => {
  expect(columnLayout(first)).toEqual({ fields: 3, rows: 2 });
  expect(columnLayout(second)).toEqual({ fields: 2, rows: 1 });
  for (const text of [first, second, '  {\n"x" : [\t-999999999.999999, -0.000001], \r\n"c16" : [true,false]}\t', second.padEnd(4096)]) {
    expect(validTurnColumns(text)).toBe(true);
    expect([validTurnRecords, validTurnObject, validTurnJsonl, validTurnNdjson].some((test) => test(text))).toBe(false);
  }
  const columns = Array.from({ length: 16 }, (_, i) => '"c' + (i + 1) + '":[false]').join(",");
  const rows = (n: number) => '{"count":[' + Array(n).fill(1).join(",") + '],"ok":[' + Array(n).fill(true).join(",") + ']}';
  expect(columnLayout("{" + columns + "}")).toEqual({ fields: 16, rows: 1 });
  expect(columnLayout(rows(128))).toEqual({ fields: 2, rows: 128 });
  expect(validTurnColumns("{" + columns + ',"ok":[true]}')).toBe(false);
  expect(validTurnColumns(rows(129))).toBe(false);
  expect(validTurnColumns(first.padEnd(4097))).toBe(false);
});

it("rejects duplicate and escaped names, missing values, uneven arrays and cells outside the public grammar", () => {
  for (const text of ["", "{}", '{"x":[1]}', '{"x":[1],"x":[2],"y":[0]}', '{"x":[1],"\\u0079":[2]}',
    '{"x":[1],"y":[2],"note":[3]}', '{"x":[1],"c17":[false]}', '{"x":[1],"y":[2,3]}',
    '{"x":[1,2],"y":[true,3]}', '{"x":[-0,false],"y":[true,true]}', '{"x":[],"y":[]}',
    '{"x":[1],"y":[2],}', '{"x":[1],"y":[2,]}', '{"x":1,"y":2}', '[{"x":1,"y":2}]',
    first + second, first + "\r", "[" + first + "]",
    ...["", "null", '"1"', "[true]", "{}", "1e6", "NaN", "+1", "00", "-01", "1.", ".2", "2.0000001", "1000000000", "０"]
      .map((cell) => '{"x":[1],"y":[' + cell + "]}"),
  ]) expect(validTurnColumns(text), text).toBe(false);
});

it("requires the original workspace chain separately from the object and array capabilities", () => {
  const caps = ["acp.document", "acp.textOutput", "acp.textFollowup", "acp.contextFollowup",
    "acp.turnDocument", "acp.turnDocumentSeries", "acp.workspaceSnapshot", "acp.turnWorkspace", "acp.turnColumns"];
  expect(canSelectColumns(caps)).toBe(true);
  expect(canSelectObjects(caps)).toBe(false);
  expect(canSelectRecords(caps)).toBe(false);
  for (const absent of caps) {
    expect(canSelectColumns([...caps.filter((c) => c !== absent), "acp.turnRecords", "acp.turnObjects"])).toBe(false);
  }
});

it("checks the exact marker both in the projection and in an accepted queue receipt", () => {
  const now = Date.now();
  const initial = answer();
  const selection = { added: columns, expiresAtMs: now + 45_000 };
  const receipt = { ...target, review, original, status: "followQueued", turn: 2, expiresAtMs: now + 20_000, added: columns };
  expect(addedInput(columns, 2)).toBe(true);
  expect(queuedFollowUp(receipt, initial, now, selection)).toBe(true);
  for (const wrong of [{ ...columns, objects: true }, { ...columns, files: undefined }, { ...columns, columnNames: ["x"] },
    ...[false, null, 1, "true", undefined].map((columns) => ({ ...batch, columns }))]) {
    expect(addedInput(wrong, 2)).toBe(false);
  }
  for (const added of [batch, { ...batch, records: true }, { ...batch, objects: true }, { ...columns, bytes: 98 }]) {
    expect(sameAdded(added, columns)).toBe(false);
    expect(queuedFollowUp({ ...receipt, added }, initial, now, selection)).toBe(false);
  }
});

it("only accepts numbered column exports tied to this exact answer and selection", async () => {
  const initial = answer();
  const reply = await preview();
  expect(reply.added).toEqual(columns);
  for (const value of [
    await preview([first, '{"x":[1],"y":[2,3]}']), await preview([first, '{"x":[1],"x":[2],"y":[0]}']),
    { ...reply, status: "turnObjectsReady" }, { ...reply, added: { ...batch, objects: true } },
    { ...reply, added: { ...columns, records: true } }, { ...reply, entries: reply.entries.slice().reverse() },
    { ...reply, entries: reply.entries.map((entry) => ({ ...entry, relative: entry.relative + "l" })) },
    { ...reply, entries: reply.entries.map((entry) => ({ ...entry, text: entry.text.replace("500", "501") })) },
    { ...reply, dispatchId: "other" }, { ...reply, extra: "no" },
  ]) {
    invoke.mockResolvedValueOnce(value);
    await expect(pickTurnGroup(initial, "column")).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(reply);
  const picked = await pickTurnGroup(initial, "column");
  expect(picked?.entries).toEqual(reply.entries);
  expect(invoke).toHaveBeenLastCalledWith("orchestration_acp_background", {
    request: { ...target, action: { type: "pickTurnColumns", review, known: [] } },
  });
  const decide = (owner: OfflineAnswer) => turnAction(owner, "Compare", picked!, true, true,
    false, false, false, false, false, false, false, false, true);
  expect(decide(initial)).toMatchObject({ type: "followTurnColumns", reviewedColumns: true, reviewedObjects: false });
  expect(() => decide({ ...initial })).toThrow();
  initial.messages.push("Changed");
  expect(() => decide(initial)).toThrow();
});

it("allows only the one matching decision among 512 combinations with six prior disclosures on turn eight", async () => {
  const documents = (["sources", "records", "jsonl", "ndjson", "quotedTables", "objects"] as const).map((key, i) => ({
    [key]: true as const, turn: 2 + i, release: String(i + 1).repeat(64), bytes: 100, files: 2,
  }));
  const initial = { ...answer(), conversation: { original, turn: 7, canFollow: true, documents } };
  expect(validOutput(initial, target)).toBe(true);
  const reply = await preview();
  reply.added.turn = 8;
  invoke.mockResolvedValueOnce(reply);
  const picked = await pickTurnGroup(initial, "column");
  const ask = (mask: number) => turnAction(initial, "Compare", picked!, true, true,
    !!(mask & 1), !!(mask & 2), !!(mask & 4), !!(mask & 8), !!(mask & 16), !!(mask & 32),
    !!(mask & 64), !!(mask & 128), !!(mask & 256));
  for (let mask = 0; mask <= 511; mask++) if (mask !== 501) expect(() => ask(mask)).toThrow();
  const cmd = ask(501);
  expect(cmd).toEqual({ type: "followTurnColumns", reviewedColumns: true, reviewedObjects: true, reviewedQuotedTables: true,
    reviewedNdjson: true, reviewedJsonl: true, reviewedTsv: false, reviewedRecords: true, reviewedTables: false, reviewedSources: true,
    text: "Compare", review, confirmed: true, useOriginal: true, original, approval: { kind: "workspace",
      known: documents, added: reply.added, confirmed: true,
      entries: reply.entries.map(({ ordinal, digest, bytes }) => ({ ordinal, digest, bytes, confirmed: true })) } });
  expect(JSON.stringify(cmd)).not.toMatch(/\.json|0\.4000|测量/);
  documents[1].bytes++;
  expect(() => ask(501)).toThrow();
});

it("requires affirmative column approval on a new question reusing the previous group", () => {
  const previous = { ...answer(), conversation: { original, turn: 2, canFollow: true, added: columns } };
  const follow = (objects: boolean, approved: boolean) => turnAction(previous, "Compare", undefined, true, true,
    false, false, false, false, false, false, false, objects, approved);
  expect(() => follow(false, false)).toThrow();
  expect(() => follow(true, false)).toThrow();
  expect(() => follow(true, true)).toThrow();
  expect(follow(false, true)).toMatchObject({ type: "followTurnColumns", reviewedColumns: true, reviewedObjects: false,
    approval: { kind: "reuse", added: columns, confirmed: true } });
});
