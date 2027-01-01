import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { addedInput, queuedFollowUp, sameAdded, validOutput, type OfflineAnswer } from "./acpOutput";
import { canSelectObjects, canSelectRecords, pickTurnGroup, turnAction } from "./acpTurnFile";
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

const target = { generation: "g", runId: "r", taskId: "t", dispatchId: "d", peerRef: "d".repeat(64), revision: "4" };
const original = { kind: "snapshot" as const, files: 2, release: "c".repeat(64) };
const review = "b".repeat(64);
const batch = { turn: 2, release: "e".repeat(64), files: 2, bytes: 73 };
const objects = { ...batch, objects: true as const };
const arrays = { ...batch, records: true as const };
const first = "{\r\n  \"ratio\": -0.4000,\r\n  \"ok\": true\r\n}\r\n";
const second = "{\n\t\"count\": 12, \"valid\": false\n}";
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
  const added = { ...objects, files: entries.length, bytes: entries.reduce((n, entry) => n + entry.bytes, 0) };
  return { ...target, review, status: "turnObjectsReady", added, entries, expiresAtMs: Date.now() + 60_000 };
}

it("reads one standalone JSON measurement including formatting, negative zero and trailing zeroes", () => {
  const fields = Array.from({ length: 16 }, (_, i) => '"c' + (i + 1) + '":false').join(",");
  for (const text of [first, second, '{"x":-0,"valid":true}', ' {"y":999999999.000001,\n"x":-0.000001}\r\n ',
    "{" + fields + "}", first.padEnd(4096)]) {
    expect(validTurnObject(text)).toBe(true);
    expect(validTurnRecords(text)).toBe(false);
  }
  expect(validTurnJsonl(first)).toBe(false);
  expect(validTurnNdjson(first)).toBe(false);
  expect(validTurnObject("{" + fields + ',"ok":true}')).toBe(false);
  expect(validTurnObject(first.padEnd(4097))).toBe(false);
  expect(validTurnRecords("[" + first + "]")).toBe(true);
});

it("rejects arrays, two objects, duplicate or escaped keys, strings, exponents and nested data", () => {
  for (const text of [
    "", "{}", '{"x":1}', '{"x":1,"x":2,"y":0}', '{"x":1,"\\u0079":2}', '{"x":1,"c17":false}',
    '{"x":1,"user":3}', '{"x":1,"y":null}', '{"x":1,"y":{}}', '{"x":1,"y":[2]}', '{"x":1,"y":"2"}',
    first + second, first + "\r", "[" + first + "]", ' {"x":1,"y":true}, {"x":1,"y":false} ',
    ...["1e6", "NaN", "+1", "00", "-01", "1.", ".2", "2.0000001", "1000000000", "０", "true,"]
      .map((cell) => '{"x":1,"y":' + cell + "}"),
  ]) expect(validTurnObject(text), text).toBe(false);
});

it("requires the complete workspace chain without borrowing the JSON array capability", () => {
  const caps = ["acp.document", "acp.textOutput", "acp.textFollowup", "acp.contextFollowup",
    "acp.turnDocument", "acp.turnDocumentSeries", "acp.workspaceSnapshot", "acp.turnWorkspace", "acp.turnObjects"];
  expect(canSelectRecords(caps)).toBe(false);
  expect(canSelectObjects(caps)).toBe(true);
  for (const absent of caps) expect(canSelectObjects([...caps.filter((name) => absent !== name), "acp.turnRecords"])).toBe(false);
});

it("distinguishes standalone records from arrays in both history and the queue receipt", () => {
  const now = Date.now();
  const initial = answer();
  const selection = { added: objects, expiresAtMs: now + 45_000 };
  const receipt = { ...target, review, original, status: "followQueued", turn: 2, expiresAtMs: now + 20_000, added: objects };
  expect(addedInput(objects, 2)).toBe(true);
  expect(queuedFollowUp(receipt, initial, now, selection)).toBe(true);
  for (const wrong of [{ ...objects, records: true }, { ...objects, files: undefined }, { ...objects, jsonl: true },
    ...[false, null, 1, "true", undefined].map((objects) => ({ ...batch, objects }))]) {
    expect(addedInput(wrong, 2)).toBe(false);
  }
  for (const added of [arrays, batch, { ...objects, records: true }, { ...objects, bytes: 72 }]) {
    expect(sameAdded(added, objects)).toBe(false);
    expect(queuedFollowUp({ ...receipt, added }, initial, now, selection)).toBe(false);
  }
});

it("binds the group to the selected .json shape, status, bytes, exact markers and original answer", async () => {
  const initial = answer();
  const reply = await preview();
  expect(reply.added).toEqual(objects);
  for (const value of [
    await preview([first, "[" + second + "]"]), await preview([first, '{"x":1,"x":2,"y":0}']),
    { ...reply, status: "turnRecordsReady" }, { ...reply, added: arrays }, { ...reply, added: { ...objects, records: true } },
    { ...reply, entries: reply.entries.map((entry) => ({ ...entry, relative: entry.relative + "l" })) },
    { ...reply, entries: reply.entries.map((entry) => ({ ...entry, text: entry.text.replace("12", "13") })) },
    { ...reply, entries: reply.entries.slice().reverse() }, { ...reply, dispatchId: "other" },
  ]) {
    invoke.mockResolvedValueOnce(value);
    await expect(pickTurnGroup(initial, "object")).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(reply);
  const picked = await pickTurnGroup(initial, "object");
  expect(picked?.entries).toEqual(reply.entries);
  expect(invoke).toHaveBeenLastCalledWith("orchestration_acp_background", {
    request: { ...target, action: { type: "pickTurnObjects", review, known: [] } },
  });
  const decide = (owner: OfflineAnswer) => turnAction(owner, "Compare", picked!, true, true,
    false, false, false, false, false, false, false, true);
  expect(decide(initial)).toMatchObject({ type: "followTurnObjects", reviewedObjects: true, reviewedRecords: false });
  expect(() => decide({ ...initial })).toThrow();
  initial.messages.push("Changed");
  expect(() => decide(initial)).toThrow();
});

it("keeps every earlier decision independent when adding standalone objects on turn eight", async () => {
  const documents = (["sources", "tables", "records", "tsv", "jsonl", "quotedTables"] as const).map((key, i) => ({
    [key]: true as const, turn: 2 + i, release: String(i + 1).repeat(64), bytes: 100, files: 2,
  }));
  const initial = { ...answer(), conversation: { original, turn: 7, canFollow: true, documents } };
  expect(validOutput(initial, target)).toBe(true);
  const reply = await preview();
  reply.added.turn = 8;
  invoke.mockResolvedValueOnce(reply);
  const picked = await pickTurnGroup(initial, "object");
  const ask = (mask: number) => turnAction(initial, "Compare", picked!, true, true,
    !!(mask & 1), !!(mask & 2), !!(mask & 4), !!(mask & 8), !!(mask & 16), !!(mask & 32), !!(mask & 64), !!(mask & 128));
  for (let mask = 0; mask <= 255; mask++) if (mask !== 223) expect(() => ask(mask)).toThrow();
  const cmd = ask(223);
  expect(cmd).toEqual({ type: "followTurnObjects", reviewedObjects: true, reviewedQuotedTables: true,
    reviewedNdjson: false, reviewedJsonl: true, reviewedTsv: true, reviewedRecords: true, reviewedTables: true, reviewedSources: true,
    text: "Compare", review, confirmed: true, useOriginal: true, original, approval: { kind: "workspace",
      known: documents, added: reply.added, confirmed: true,
      entries: reply.entries.map(({ ordinal, digest, bytes }) => ({ ordinal, digest, bytes, confirmed: true })) } });
  expect(JSON.stringify(cmd)).not.toMatch(/\.json|0\.4000|测量/);
  documents[1].bytes++;
  expect(() => ask(223)).toThrow();
});

it("requires disclosure-specific consent on a later question even when no new file is picked", () => {
  const follow = (added: typeof objects | typeof arrays, records: boolean, single: boolean) =>
    turnAction({ ...answer(), conversation: { original, turn: 2, canFollow: true, added } }, "Compare", undefined, true, true,
      false, false, records, false, false, false, false, single);
  for (const added of [objects, arrays]) {
    expect(() => follow(added, false, false)).toThrow();
    expect(() => follow(added, true, true)).toThrow();
    expect(() => follow(added, added === objects, added === arrays)).toThrow();
  }
  expect(follow(arrays, true, false)).toMatchObject({ type: "followTurnRecords", reviewedRecords: true });
  expect(follow(arrays, true, false)).not.toHaveProperty("reviewedObjects");
  expect(follow(objects, false, true)).toMatchObject({ type: "followTurnObjects", reviewedObjects: true, reviewedRecords: false,
    approval: { kind: "reuse", added: objects, confirmed: true } });
});

it("accounts for escaped tabs in the twice-encoded 24 KiB numbered workspace", async () => {
  const size = (texts: string[]) => encoder.encode(JSON.stringify(JSON.stringify({
    untrustedPublicWorkspace: texts.map((text, i) => ({ ordinal: i + 1, text })),
  }))).byteLength;
  const row = '{"x":1,"ok":true}' + "\t".repeat(2650);
  const padding = 24576 - size([row, row, row]);
  for (const extra of [0, 1]) {
    const texts = [row + " ".repeat(padding + extra), row, row];
    const reply = await preview(texts);
    expect(texts.every(validTurnObject)).toBe(true);
    expect(size(texts)).toBe(24576 + extra);
    expect(reply.added.bytes).toBeLessThan(16384);
    invoke.mockResolvedValueOnce(reply);
    if (!extra) expect((await pickTurnGroup(answer(), "object"))?.entries).toEqual(reply.entries);
    else await expect(pickTurnGroup(answer(), "object")).rejects.toThrow();
  }
});
