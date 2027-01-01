import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { OfflineAnswer } from "./acpOutput";
import { pickTurnGroup } from "./acpTurnFile";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
});
afterEach(() => {
  invoke.mockReset();
  vi.unstubAllGlobals();
});

const target = { generation: "g", runId: "r", taskId: "t", dispatchId: "d", peerRef: "d".repeat(64), revision: "4" };
const review = "b".repeat(64);
const original = { kind: "snapshot" as const, files: 2, release: "c".repeat(64) };
const encoder = new TextEncoder();

function encoded(texts: string[]) {
  const numbered = texts.map((text, i) => ({ ordinal: i + 1, text }));
  return encoder.encode(JSON.stringify(JSON.stringify({ untrustedPublicWorkspace: numbered }))).byteLength;
}

// Each source fits on its own. Escaping and UTF-8 expansion only cross the
// aggregate limit after embedding the numbered JSON as a string in the prompt.
function indented(text: string) {
  const row = "\t".repeat(2640) + text;
  const gap = 24576 - encoded([row, row, row]);
  return (extra: number) => [" ".repeat(gap + extra) + row, row, row];
}

function tsv(extra: number) {
  const header = Array.from({ length: 16 }, (_, i) => "c" + (i + 1)).join("\t");
  const row = "\n" + Array(16).fill("1").join("\t");
  const table = header + row.repeat(94);
  const first = ["123456789", "123456789", extra ? "12345678" : "1234567", ...Array(13).fill("1")];
  return [header + "\n" + first.join("\t") + row.repeat(93), table, table, table];
}

it.each([
  ["workspace", "Workspace", undefined, "md", indented("公开测量\n")],
  ["source", "Sources", "sources", "rs", indented("// résumé\n")],
  ["record", "Records", "records", "json", indented('[{"x":-0,"y":1}]')],
  ["jsonl", "Jsonl", "jsonl", "jsonl", indented('{"x":-0,"y":1}')],
  ["ndjson", "Ndjson", "ndjson", "ndjson", indented('{"x":-0,"y":1}\r\n')],
  ["tsv", "Tsv", "tsv", "tsv", tsv],
  ["column", "Columns", "columns", "json", indented('{"x":[-0],"y":[1]}')],
] as const)("applies the exact encoded workspace ceiling to %s groups", async (kind, status, marker, suffix, makeTexts) => {
  const owner: OfflineAnswer = {
    ...target, review, status: "textReady", expiresAtMs: Date.now() + 250_000, messages: ["Ready"],
    conversation: { turn: 1, canFollow: true, original },
  };
  for (const extra of [0, 1]) {
    const texts = makeTexts(extra);
    const entries = await Promise.all(texts.map(async (text, i) => {
      const bytes = encoder.encode(text);
      const sum = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
      return { ordinal: i + 1, text, relative: "group" + i + "." + suffix, bytes: bytes.byteLength,
        digest: Array.from(sum, (b) => b.toString(16).padStart(2, "0")).join("") };
    }));
    const added = { turn: 2, files: entries.length, bytes: entries.reduce((n, entry) => n + entry.bytes, 0),
      release: (extra ? "2" : "1").repeat(64), ...(marker ? { [marker]: true } : {}) };
    expect(encoded(texts)).toBe(24576 + extra);
    expect(entries.every((entry) => entry.bytes <= 4096)).toBe(true);
    expect(added.bytes).toBeLessThan(16384);
    invoke.mockResolvedValueOnce({ ...target, review, status: "turn" + status + "Ready", added, entries, expiresAtMs: Date.now() + 60_000 });
    if (!extra) {
      expect((await pickTurnGroup(owner, kind))?.entries).toEqual(entries);
    } else {
      await expect(pickTurnGroup(owner, kind)).rejects.toThrow();
      expect(invoke).toHaveBeenLastCalledWith("orchestration_acp_background", {
        request: { ...target, action: { type: "dismissTurnFile", review, release: added.release } },
      });
    }
  }
});
