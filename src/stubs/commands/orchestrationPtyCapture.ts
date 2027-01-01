// Isolated renderer demonstration. No terminal input, process or native approval.
import type { PtyPreset } from "../../lib/orchestration/ptyReview";

type Source = { deadline: number; generation: string; cursor: string; index: number; query: string; pages: number[] };
let sample: Source | undefined;
const first = "Public example <b>one</b>\nOld heading\n".padEnd(4096, " ");
const middle = "Only the middle page\n".padEnd(4096, " ");
const last = "Public example two\nFirst answer ready for review";
const samplePages = [first, middle, last];
// The two matching pages precede the 16 KiB terminal tail.
const olderPages = [first, middle, last.padEnd(4096, " "), ...Array<string>(4).fill("Later output\n".padEnd(4096, " "))];

export function ptyCaptureSample(request: Record<string, unknown>, generation: string, preset: PtyPreset,
  viewport: unknown, mode: string) {
  const common = { generation, taskId: request.taskId, dispatchId: request.dispatchId,
    agentId: "pty:" + preset.id, version: preset.version, peerRef: preset.peerRef, maxInputs: preset.maxInputs };
  const texts = mode === "revisit" ? olderPages : samplePages;
  const all = texts.join("");
  const action = request.capture as { kind: string; review?: string; query?: string; cursor?: string } | undefined;
  if (!action) {
    sample = { deadline: Date.now() + 60_000, generation, cursor: "c".repeat(64), index: -1, query: "", pages: [] };
    return { ...common, status: "written", review: sample.cursor, text: all.slice(-16384),
      expiresAtMs: sample.deadline, bytes: all.length + 32, hints: 0, truncated: all.length > 16384, written: true, writtenCount: 1,
      canPropose: true, canSend: false, prompt: null, exitCode: null, canAccept: false, turnNano: "250000", viewport };
  }
  const live = sample;
  const fail = () => new Error("A matching native terminal is required");
  if (!live || live.generation !== generation || live.deadline <= Date.now()) throw fail();
  const source = live.cursor;
  if (action.kind === "open") {
    if (action.review !== source || typeof action.query !== "string") throw fail();
    live.query = action.query;
    live.pages = texts.flatMap((text, id) => text.includes(live.query) ? [id] : []);
    live.index = live.pages.length - 1;
  } else {
    if (action.cursor !== source) throw fail();
    if (action.kind === "close") {
      sample = undefined;
      return { ...common, status: "closed", source };
    }
    if (!["older", "newer"].includes(action.kind)) throw fail();
    live.index += action.kind === "older" ? -1 : 1;
    if (live.index < 0 || live.index >= live.pages.length) throw fail();
  }
  const at = live.pages[live.index];
  const original = texts[at] ?? "";
  const text = mode === "revisit" && action.kind === "newer" ? original.replace("two", "old") : original;
  const count = (row: string) => live.query ? row.split(live.query).length - 1 : 0;
  live.cursor = crypto.randomUUID();
  return { ...common, status: "capture", source: mode === "bad" ? "other" : source, cursor: live.cursor,
    expiresAtMs: live.deadline, bytes: all.length + 32, retainedBytes: all.length, truncated: false,
    page: live.index + 1, pages: live.pages.length, startByte: text ? at * 4096 : 0, text,
    pageMatches: count(text), matches: texts.map(count).reduce((a, b) => a + b, 0) };
}
