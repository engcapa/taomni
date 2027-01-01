import { afterEach, expect, it, vi } from "vitest";
import { addedInput, queuedFollowUp, sameAdded, validOutput, type OfflineAnswer } from "./acpOutput";
import { canSelectQuotedTables, canSelectTables, pickTurnGroup, turnAction } from "./acpTurnFile";
import { validTurnQuotedTable, validTurnTable, validTurnTsv } from "./acpTurnTable";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
afterEach(() => {
  vi.unstubAllGlobals();
  invoke.mockReset();
});

const target = { generation: "g", runId: "r", taskId: "t", dispatchId: "d", peerRef: "d".repeat(64), revision: "4" };
const original = { kind: "snapshot" as const, files: 2, release: "c".repeat(64) };
const review = "b".repeat(64);
const group = { turn: 2, release: "e".repeat(64), files: 2, bytes: 66 };
const quoted = { ...group, quotedTables: true as const };
const plain = { ...group, tables: true as const };

function answer(): OfflineAnswer {
  return { ...target, review, status: "textReady", expiresAtMs: Date.now() + 250_000, messages: ["Public answer"],
    conversation: { turn: 1, canFollow: true, original } };
}

it("accepts only fully quoted measurement exports in their own picker", () => {
  for (const newline of ["\n", "\r\n"]) {
    const body = ['"sample","value","ok"', '"1","-0.000001","true"', '"2","999999999.650000","false"'].join(newline);
    for (const text of [body, body + newline]) {
      expect(validTurnTable(text)).toBe(false);
      expect(validTurnTsv(text)).toBe(false);
      expect(validTurnQuotedTable(text)).toBe(true);
      expect(validTurnQuotedTable(text.replaceAll('"', ""))).toBe(false);
      expect(validTurnQuotedTable(text.replaceAll(",", "\t"))).toBe(false);
    }
  }
});

it("counts original bytes including quotes, physical rows and headings before approval", () => {
  const names = Array.from({ length: 16 }, (_, i) => '"c' + (i + 1) + '"').join(",");
  const row = "\n" + Array(16).fill('"0"').join(",");
  expect(validTurnQuotedTable(names + row)).toBe(true);
  expect(validTurnQuotedTable(names + ',"x"' + row + ',"1"')).toBe(false);
  expect(validTurnQuotedTable('"x","y"' + '\n"1","2"'.repeat(128))).toBe(true);
  expect(validTurnQuotedTable('"x","y"' + '\n"1","2"'.repeat(129))).toBe(false);
  const exact = '"x","y"' + '\n"123456789.123456","123456789.123456"'.repeat(107) + '\n"123456789","12345678"';
  expect(exact).toHaveLength(4096);
  expect(validTurnQuotedTable(exact)).toBe(true);
  expect(validTurnQuotedTable(exact + "\n")).toBe(false);
});

it("rejects mixed dialects, escaped text, formulas and type drift", () => {
  const good = '"x","ok"\n"1","true"';
  for (const value of [
    '"x","x"\n"1","2"', 'x,"ok"\n"1","true"', '"x","ok"\n"1",true', '"x","ok"\n1,"true"',
    '"x","ok"\n"1","false', '"x","ok"\n"1",\n"true"', '"x"\n"1"', '\ufeff' + good, good + "\r", good + "\n\n",
    good.replace("ok", "secret"), good.replace("ok", "c17"), good.replace("\n", "\r\n") + "\n",
    ...["", "x", "+1", "1+1", "01", "1e10", "NaN", "1.1234567", "1234567890", "=1", "@SUM", "0,1",
      '1""2', '1\\"2', "1\n2", "1 ", "１", "true"].map((cell) => good + '\n"' + cell + '","false"'),
  ]) expect(validTurnQuotedTable(value), JSON.stringify(value)).toBe(false);
});

it("requires a distinct capability with the entire workspace chain in either direction", () => {
  const shared = ["acp.textOutput", "acp.textFollowup", "acp.document", "acp.contextFollowup",
    "acp.turnDocument", "acp.turnDocumentSeries", "acp.workspaceSnapshot", "acp.turnWorkspace"];
  const caps = [...shared, "acp.turnQuotedTables"];
  expect(canSelectQuotedTables(caps)).toBe(true);
  expect(canSelectTables(caps)).toBe(false);
  expect(canSelectTables([...shared, "acp.turnTables"])).toBe(true);
  for (const missing of caps) expect(canSelectQuotedTables([...caps.filter((c) => c !== missing), "acp.turnTables"])).toBe(false);
});

it("rejects relabelled disclosures and queue receipts even with exact byte counts", () => {
  const now = Date.now();
  const initial = answer();
  const selection = { added: quoted, expiresAtMs: now + 45_000 };
  const receipt = { ...target, review, original, status: "followQueued", turn: 2, expiresAtMs: now + 10_000, added: quoted };
  expect(addedInput(quoted, 2)).toBe(true);
  expect(queuedFollowUp(receipt, initial, now, selection)).toBe(true);
  for (const wrong of [{ ...quoted, tables: true }, { ...quoted, ndjson: true }, { ...quoted, files: undefined },
    ...[false, 1, "true", undefined, null].map((quotedTables) => ({ ...group, quotedTables }))]) {
    expect(addedInput(wrong, 2)).toBe(false);
  }
  for (const added of [group, plain, { ...quoted, tables: true }, { ...quoted, bytes: 65 }]) {
    expect(sameAdded(added, quoted)).toBe(false);
    expect(queuedFollowUp({ ...receipt, added }, initial, now, selection)).toBe(false);
  }
});

it("requires fresh matching decisions even without another selection and preserves old wire shapes", () => {
  const issued = (added: typeof plain | typeof quoted) =>
    ({ ...answer(), conversation: { original, turn: 2, canFollow: true, added } });
  const ask = (added: typeof plain | typeof quoted, raw: boolean, wrapped: boolean) =>
    turnAction(issued(added), "Compare", undefined, true, true, false, raw, false, false, false, false, wrapped);
  for (const added of [plain, quoted]) {
    expect(() => ask(added, false, false)).toThrow();
    expect(() => ask(added, true, true)).toThrow();
    expect(() => ask(added, added === quoted, added === plain)).toThrow();
  }
  expect(ask(plain, true, false)).toEqual({ type: "followTurnTables", reviewedSources: false, reviewedTables: true,
    review, text: "Compare", confirmed: true, useOriginal: true, original, approval: { kind: "reuse", added: plain, confirmed: true } });
  expect(ask(quoted, false, true)).toEqual({ type: "followTurnQuotedTables", reviewedQuotedTables: true, reviewedTables: false,
    reviewedSources: false, reviewedRecords: false, reviewedTsv: false, reviewedJsonl: false, reviewedNdjson: false,
    review, text: "Compare", confirmed: true, useOriginal: true, original, approval: { kind: "reuse", added: quoted, confirmed: true } });
});

it("checks seven independent decisions when adding fully quoted exports on the last turn", async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  const documents = (["records", "sources", "jsonl", "tables", "tsv", "ndjson"] as const).map((key, i) => ({
    [key]: true as const, turn: 2 + i, release: String(i + 1).repeat(64), bytes: 125, files: 2,
  }));
  const issued = { ...answer(), conversation: { original, turn: 7, canFollow: true, documents } };
  expect(validOutput(issued, target)).toBe(true);
  const added = { ...quoted, turn: 8 };
  const entries = [
    { ordinal: 1, text: '"x","value","ok"\r\n"1","-0.4000","true"\r\n', relative: "data/one.csv", bytes: 40,
      digest: "47f8473eee6f13476adf6e457cc74db45536a089b698d653b72796d213a38bca" },
    { ordinal: 2, text: '"count","ratio"\n"2","0.50"', relative: "two.csv", bytes: 26,
      digest: "fc27eaceaf2879a3f1951609ef148576925742e015ee4fcc8f8697f21c95e2ed" },
  ];
  invoke.mockResolvedValueOnce({ ...target, review, status: "turnQuotedTablesReady", added, entries, expiresAtMs: Date.now() + 60_000 });
  const preview = await pickTurnGroup(issued, "quotedTable");
  expect(preview?.entries).toEqual(entries);
  const ask = (mask: number) => turnAction(issued, "Compare", preview!, true, true,
    !!(mask & 1), !!(mask & 2), !!(mask & 4), !!(mask & 8), !!(mask & 16), !!(mask & 32), !!(mask & 64));
  for (let mask = 0; mask < 127; mask++) expect(() => ask(mask)).toThrow();
  expect(ask(127)).toEqual({ type: "followTurnQuotedTables", reviewedQuotedTables: true, reviewedNdjson: true,
    reviewedJsonl: true, reviewedTsv: true, reviewedRecords: true, reviewedTables: true, reviewedSources: true,
    text: "Compare", review, confirmed: true, useOriginal: true, original,
    approval: { kind: "workspace", known: documents, added, confirmed: true,
      entries: entries.map(({ ordinal, digest, bytes }) => ({ ordinal, digest, bytes, confirmed: true })) } });
  documents[0].bytes++;
  expect(() => ask(127)).toThrow();
});

it("rejects a fully quoted group one encoded byte over the original workspace transport ceiling", async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  const encoder = new TextEncoder();
  const names = Array.from({ length: 16 }, (_, i) => '"c' + (i + 1) + '"').join(",");
  const row = "\n" + Array(16).fill('"1"').join(",");
  const other = names + row.repeat(49);
  const issued = answer();
  for (const extra of [0, 1]) {
    const first = names + "\n" + [
      ...Array(11).fill('"123456789"'), extra ? '"123456"' : '"12345"', ...Array(4).fill('"1"'),
    ].join(",") + row.repeat(48);
    const entries = await Promise.all([first, other, other].map(async (text, i) => {
      const bytes = encoder.encode(text);
      const sum = new Uint8Array(await webcrypto.subtle.digest("SHA-256", bytes));
      return { ordinal: i + 1, text, relative: "table" + i + ".csv", bytes: bytes.byteLength,
        digest: Array.from(sum, (b) => b.toString(16).padStart(2, "0")).join("") };
    }));
    const added = { ...quoted, release: (extra ? "1" : "2").repeat(64), files: 3, bytes: entries.reduce((n, entry) => n + entry.bytes, 0) };
    expect(added.bytes).toEqual(9758 + extra);
    expect(entries.every((entry) => validTurnQuotedTable(entry.text))).toBe(true);
    const body = JSON.stringify({ untrustedPublicWorkspace: entries.map(({ ordinal, text }) => ({ ordinal, text })) });
    expect(encoder.encode(JSON.stringify(body)).byteLength).toBe(24576 + extra);
    invoke.mockResolvedValueOnce({ ...target, review, status: "turnQuotedTablesReady", added, entries, expiresAtMs: Date.now() + 60_000 });
    if (!extra) {
      expect((await pickTurnGroup(issued, "quotedTable"))?.entries).toEqual(entries);
    } else {
      await expect(pickTurnGroup(issued, "quotedTable")).rejects.toThrow();
      expect(invoke).toHaveBeenLastCalledWith("orchestration_acp_background", {
        request: { ...target, action: { type: "dismissTurnFile", review, release: added.release } },
      });
    }
  }
});
