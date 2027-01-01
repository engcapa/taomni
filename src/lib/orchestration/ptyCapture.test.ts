import { expect, it } from "vitest";
import { type CapturePage, validCapturePage } from "./ptyCapture";
import type { PtyFrame, PtyTarget } from "./ptyReview";

const preset = { id: "aider", name: "Aider", version: "1.0", peerRef: "a".repeat(64),
  viewport: true, captureBytes: 65536 } as const;
const session = { taskId: "task-1", dispatchId: "dispatch-1", generation: "gen-1" };
const target: PtyTarget = { ...session, preset };
const bytes = (s: string) => new TextEncoder().encode(s).length;

function capture(text: string, tail = text, query = "", truncated = false) {
  const common = { ...session, agentId: "pty:aider", version: preset.version, peerRef: preset.peerRef, maxInputs: 1,
    bytes: bytes(text) + 32, expiresAtMs: Date.now() + 60_000 };
  const frame: PtyFrame = { ...common, status: "written", text: tail, review: "c".repeat(64), truncated: tail !== text,
    writtenCount: 1, written: true, hints: 0, canSend: false, canPropose: false, canAccept: false,
    exitCode: null, prompt: null, turnNano: null };
  const first = new TextDecoder().decode(new TextEncoder().encode(text).slice(0, 4096), { stream: true });
  const page: CapturePage = { ...common, status: "capture", cursor: crypto.randomUUID(), source: frame.review, truncated,
    retainedBytes: bytes(text), text: query ? first : text, page: 1, pages: 1, startByte: 0,
    pageMatches: query ? 1 : 0, matches: query ? 1 : 0 };
  return (changes: Partial<CapturePage> = {}, review: Partial<PtyFrame> = {}) =>
    validCapturePage({ ...page, ...changes }, target, { ...frame, ...review }, query);
}

it("compares UTF-8 bytes and distinguishes a literal replacement character from a lone surrogate", () => {
  const original = "字🌍\uFFFD";
  const valid = capture(original);
  expect(valid()).toBe(true);
  expect(valid({ text: "字🌍界" })).toBe(false);
  expect(valid({}, { text: "字🌍\ud800" })).toBe(false);
  expect(valid({ text: "字🌍\ud800" })).toBe(false);
  expect(valid({}, { truncated: true })).toBe(false);
});

it.each([1, 2, 3])("checks the visible suffix when the 16 KiB tail drops %i extra UTF-8 bytes", (extra) => {
  const tail = "known".padEnd(16384 - extra, " ");
  const text = "hit🌍" + tail;
  const valid = capture(text, tail, "hit");
  expect(valid()).toBe(true);
  expect(valid({ text: "hit🌍other".padEnd(4094, " ") })).toBe(false);
  expect(valid({}, { truncated: false })).toBe(false);
});

it("compares only overlapping bytes in a truncated 64 KiB capture", () => {
  const tail = "known".padEnd(16384, " ");
  const older = "hit".padEnd(65533 - bytes(tail), " ");
  const valid = capture(older + tail, tail, "hit", true);
  expect(valid()).toBe(true);
  expect(valid({}, { text: tail.slice(4) })).toBe(false);
  expect(valid({ retainedBytes: 65532 })).toBe(false);
});

it("checks literal totals against an intact tail including hits spanning page boundaries", () => {
  const text = "a".repeat(4095) + "字🌍b字🌍";
  const valid = capture(text, text, "字🌍");
  const hit = { startByte: 4095, text: "字🌍b字🌍", matches: 2, pageMatches: 2 };
  expect(valid(hit)).toBe(true);
  expect(valid({ ...hit, text: "字🌍", matches: 1, pageMatches: 1 })).toBe(false);
  expect(valid({ text: "", page: 0, pages: 0, matches: 0, pageMatches: 0 })).toBe(false);
});

it("does not drop a complete ASCII character at the tail boundary", () => {
  const tail = "known".padEnd(16383, " ");
  expect(capture("hitA" + tail, tail, "hit")()).toBe(false);
});
