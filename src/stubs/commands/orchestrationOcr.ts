import type { OcrBinding, OcrChoice, OcrCommand } from "../../lib/orchestration/localOcr";

interface Selection {
  item: OcrChoice;
  phase: "chosen" | "delivered" | "visible";
  wait: boolean;
}
const active = new Map<string, Selection>();
const current = new WeakMap<object, string>();
const held = new WeakSet<object>();

function params() {
  const query = new URLSearchParams(location.search);
  if (query.get("fleetFixture") !== "personal-ocr") throw new Error("No OCR fixture");
  return query;
}

function header(width: number, height: number) {
  const bytes = new Uint8Array(48);
  bytes.set([137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82]);
  new DataView(bytes.buffer).setUint32(16, width);
  new DataView(bytes.buffer).setUint32(20, height);
  bytes.set([8, 2], 24);
  return btoa(String.fromCharCode(...bytes));
}

export function ocrFixture(args: Record<string, unknown>, owner: { generation: string }) {
  const { context, generation, command } = args.request as OcrBinding & { command: OcrCommand };
  if (generation !== owner.generation) throw new Error();
  if (command.type === "clear") {
    active.delete(context);
    if (current.get(owner) === context) current.delete(owner);
    return { context, cleared: true };
  }
  const query = params();
  if (command.type === "choose") {
    const previous = current.get(owner);
    if (previous) active.delete(previous);
    if (query.has("dismissChooser")) return { context, cancelled: true };
    const item = {
      name: "Museum.png", width: 640, height: 240, bytes: 16234, version: "0.1.6",
      context, review: crypto.randomUUID(), digest: "b".repeat(64), expiresAtMs: Date.now() + 120000,
    };
    current.set(owner, context);
    active.set(context, { item, phase: "chosen", wait: false });
    return { ...item };
  }
  const entry = active.get(context);
  if (!entry || current.get(owner) !== context || !("review" in command)
    || command.review !== entry.item.review || entry.item.expiresAtMs <= Date.now()) throw new Error();
  const { review, digest, width, height, expiresAtMs } = entry.item;
  const base = { context, review, expiresAtMs };
  if (command.type === "pixels") {
    if (!command.confirmed || entry.phase !== "chosen") throw new Error();
    entry.phase = "delivered";
    entry.wait = query.has("ocrWait") && !held.has(owner);
    if (entry.wait) held.add(owner);
    return { ...base, digest, width, height, png: header(width, height) };
  }
  if (command.type === "reveal") {
    if (entry.phase !== "delivered") throw new Error();
    entry.phase = "visible";
  }
  return { ...base, current: true, visible: entry.phase === "visible" };
}

export async function recognizeFixture(context: string, signal: AbortSignal) {
  params();
  const entry = active.get(context);
  if (signal.aborted || entry?.phase !== "delivered") throw new Error();
  if (entry.wait) {
    await new Promise<void>((resolve) => signal.addEventListener("abort", () => resolve(), { once: true }));
    return "Obsolete text";
  }
  return "Museum hours\n周二至周日开放\nuser@example.com\n1234567890";
}
