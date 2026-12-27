import { describe, expect, it } from "vitest";
import {
  LEGACY_FILE_OPEN_KEY as FILE,
  LEGACY_MARKER_KEY as MARKER,
  readLegacyDocumentEvidence,
  type LegacyEvidence,
} from "./legacyDocumentEvidence";

type Fixture = string | Error | null;

function observe(marker: Fixture, file: Fixture) {
  const calls: string[] = [];
  const result = readLegacyDocumentEvidence((key) => {
    calls.push(key);
    const value = key === MARKER ? marker : key === FILE ? file : new Error("unexpected key");
    if (value instanceof Error) throw value;
    return value;
  });
  return { calls, ...result };
}

function stored(status: string, fields: Record<string, unknown> = {}): string {
  return JSON.stringify({ version: 1, status, reasons: [], ...fields });
}

describe("Core legacy document evidence", () => {
  it("reads only explicit raw script booleans; absent is not true", () => {
    const cases: [Fixture, LegacyEvidence<boolean>][] = [
      [null, { kind: "missing" }],
      ['{"fontSize":13,"nested":{"htmlScripts":true}}', { kind: "missing" }],
      ['{"htmlScripts":false,"htmlCustomProxy":{"password_ref":"fixture-secret"}}', { kind: "value", value: false }],
      ['{"htmlScripts":true}', { kind: "value", value: true }],
      ['{"htmlScripts":"true"}', { kind: "invalid" }],
      ['{"htmlScripts":null}', { kind: "invalid" }],
      ['', { kind: "invalid" }],
      ['[]', { kind: "invalid" }],
      ['{', { kind: "invalid" }],
      ['{"htmlScripts":false,"htmlScripts":true}', { kind: "invalid" }],
      ['{"htmlScripts":false,"htmlScri\\u0070ts":true}', { kind: "invalid" }],
      [new Error("storage denied: fixture-secret"), { kind: "unreadable" }],
      [' '.repeat(1024 * 1024 + 1), { kind: "invalid" }],
    ];
    for (const [raw, expected] of cases) {
      const result = observe(null, raw);
      expect(result.marker).toEqual({ kind: "missing" });
      expect(result.fileOpenScripts).toEqual(expected);
      expect(result.calls).toEqual([MARKER, FILE]);
      expect(JSON.stringify(result)).not.toContain("fixture-secret");
    }
  });

  it("does not read old file key for committed markers, preserving only owner/revision and script-invalid evidence", () => {
    const fixtures = [
      [[], false],
      [["proxy-password-ref-dropped"], false],
      [["legacy-corrupt"], true],
      [["scripts-invalid"], true],
    ] as const;
    for (const [reasons, scriptsInvalid] of fixtures) {
      const result = observe(
        stored(reasons.length ? "partial" : "migrated", {
          owner: "idn-Ab_012", revision: 7, reasons, detail: "fixture-secret", networkBlocked: true,
        }),
        new Error("must never read"),
      );
      expect(result.calls).toEqual([MARKER]);
      expect(result.marker).toEqual({
        kind: "value", value: { kind: "committed", owner: "idn-Ab_012", revision: 7, scriptsInvalid },
      });
      expect(result.fileOpenScripts).toEqual({ kind: "missing" });
      expect(JSON.stringify(result)).not.toContain("fixture-secret");
    }
    expect(observe(stored("migrated", { revision: 8 }), null).marker).toEqual({
      kind: "value", value: { kind: "committed", revision: 8, scriptsInvalid: false },
    });
  });

  it("none and failed markers inspect fallback evidence for the Core resolver", () => {
    const none = observe(stored("none"), '{"htmlScripts":true}');
    const failed = observe(stored("failed", { reasons: ["write-failed"] }), '{"htmlScripts":false}');
    expect(none.marker).toEqual({ kind: "value", value: { kind: "none" } });
    expect(failed.marker).toEqual({ kind: "value", value: { kind: "failed" } });
    expect(none.calls).toEqual([MARKER, FILE]);
    expect(failed.calls).toEqual([MARKER, FILE]);
    expect(none.fileOpenScripts).toEqual({ kind: "value", value: true });
    expect(failed.fileOpenScripts).toEqual({ kind: "value", value: false });
  });

  it("invalid or unreadable marker never consults stale file storage", () => {
    for (const raw of [
      '', '{}', '[1]', 'x', stored("unknown"), stored("migrated"),
      stored("migrated", { revision: 0 }), stored("migrated", { revision: 1.5 }),
      stored("migrated", { revision: Number.MAX_SAFE_INTEGER + 1 }),
      stored("migrated", { revision: 2, owner: "../other" }),
      stored("migrated", { revision: 2, owner: "idn-a\n" }),
      stored("partial", { revision: 2, reasons: ["future-reason"] }),
      stored("none", { reasons: ["scripts-invalid"] }),
      stored("migrated", { revision: 2, reasons: ["proxy-invalid"] }),
      stored("partial", { revision: 2, reasons: [] }),
      stored("partial", { revision: 2, reasons: ["write-failed"] }),
      '{"version":1,"status":"none","status":"failed","reasons":[]}',
      ' '.repeat(65537),
    ]) {
      const result = observe(raw, '{"htmlScripts":true}');
      expect(result.marker).toEqual({ kind: "invalid" });
      expect(result.calls).toEqual([MARKER]);
      expect(result.fileOpenScripts).toEqual({ kind: "missing" });
    }
    const result = observe(new Error("locked"), '{"htmlScripts":true}');
    expect(result.marker).toEqual({ kind: "unreadable" });
    expect(result.calls).toEqual([MARKER]);
  });

  it("ignores nested object names and escaped separators without materializing legacy state", () => {
    const raw = '{"htmlScripts":false,"nested":{"htmlScripts":true,"text":"a,b:{\\\"x\\\":2}"},"more":[{"htmlScripts":true}]}';
    expect(observe(null, raw).fileOpenScripts).toEqual({ kind: "value", value: false });
  });
});
