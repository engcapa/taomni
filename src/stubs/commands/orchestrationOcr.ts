import type { OcrBinding, OcrChoice, OcrCommand } from "../../lib/orchestration/localOcr";

interface Selection {
  item: OcrChoice;
  subscription?: string;
  phase: "chosen" | "delivered" | "visible" | "screens" | "captured";
  display?: string;
  wait: boolean;
}
const active = new Map<string, Selection>();
const current = new WeakMap<object, string>();
const held = new WeakSet<object>();
const mismatched = new WeakSet<object>();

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
  const { context, generation, subscription, command } = args.request as OcrBinding & { command: OcrCommand };
  if (generation !== owner.generation) throw new Error();
  if (command.type === "clear") {
    if (current.get(owner) === context && active.get(context)?.subscription === subscription) {
      active.delete(context);
      current.delete(owner);
    }
    return { context, cleared: true };
  }
  const query = params();
  if (command.type === "screens") {
    if (subscription !== undefined) throw new Error();
    const previous = current.get(owner);
    if (previous) active.delete(previous);
    const item = {
      name: "Selection.png", width: 64, height: 24, bytes: 113, version: "0.1.6",
      context, review: crypto.randomUUID(), digest: "2144325333ab5152b92da08013baf6cf7508856d6f4a6a31a3501864f1c8a0d6",
      expiresAtMs: Date.now() + 120000,
    };
    const display = crypto.randomUUID();
    current.set(owner, context);
    active.set(context, { item, display, phase: "screens", wait: false });
    return {
      context, review: item.review, expiresAtMs: item.expiresAtMs, subscription: command.subscription,
      version: item.version, displays: [{ display, left: 0, top: 0, width: 640, height: 240, primary: true, step: 1 }],
    };
  }
  if (command.type === "choose") {
    if (!subscription || subscription.trim() !== subscription || subscription.length > 64) throw new Error();
    const previous = current.get(owner);
    if (previous) active.delete(previous);
    if (query.has("dismissChooser")) return { context, subscription, cancelled: true };
    const item = {
      name: "Museum.png", width: 640, height: 240, bytes: 16234, version: "0.1.6",
      context, review: crypto.randomUUID(), digest: "b".repeat(64), expiresAtMs: Date.now() + 120000,
    };
    current.set(owner, context);
    active.set(context, { item, subscription, phase: "chosen", wait: false });
    if (query.has("ocrStaleOnce") && !mismatched.has(owner)) {
      mismatched.add(owner);
      return { ...item, subscription: "previous-session" };
    }
    return { ...item, subscription };
  }
  const entry = active.get(context);
  if (!entry || entry.subscription !== subscription || current.get(owner) !== context || !("review" in command)
    || command.review !== entry.item.review || entry.item.expiresAtMs <= Date.now()) throw new Error();
  const { review, digest, width, height, expiresAtMs } = entry.item;
  const base = { context, review, expiresAtMs, ...(subscription === undefined ? {} : { subscription }) };
  if (command.type === "capture") {
    const { display, region } = command;
    if (!command.confirmed || entry.phase !== "screens" || display !== entry.display
      || region.width !== width || region.height !== height || query.has("screenChange")) throw new Error();
    entry.phase = "captured";
    // Fixed two-colour sample. The browser never enumerates or reads a display.
    return { ...base, display, region, digest, bytes: 113,
      png: "iVBORw0KGgoAAAANSUhEUgAAAEAAAAAYCAIAAADF1mwTAAAAOElEQVR4nO3PMQ0AMAgAMCRMG/ImcscObjyQ8DWpgcbJu+r9WhUCAgICAgICAgICAgICAgICAhMNR/92pkD20NgAAAAASUVORK5CYII=",
    };
  }
  if (command.type === "recognizeRegion") {
    if (!command.confirmed || entry.phase !== "captured" || command.digest !== digest) throw new Error();
    entry.phase = "delivered";
    entry.wait = query.has("ocrWait") && !held.has(owner);
    if (entry.wait) held.add(owner);
    return { ...base, digest, approved: true };
  }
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
