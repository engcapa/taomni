import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "../runtime";
import { fields, time, uuid } from "./workerOperation";

// File and region reviews must agree with the same signed Screenshot host.
export const reviewedOcrVersion = "0.1.6";

export interface OcrBinding { generation: string; context: string; subscription?: string }
export interface PngBinding extends OcrBinding { subscription: string }
export interface OcrChoice {
  context: string;
  review: string;
  expiresAtMs: number;
  version: string;
  name: string;
  width: number;
  height: number;
  bytes: number;
  digest: string;
}
export interface OcrText { lines: string[]; omitted: boolean }

export interface RegionRect { x: number; y: number; width: number; height: number }
export type OcrCommand =
  | { type: "screens"; subscription: string }
  | { type: "capture"; review: string; display: string; region: RegionRect; confirmed: true }
  | { type: "recognizeRegion"; review: string; digest: string; confirmed: true }
  | { type: "choose" | "clear" }
  | { type: "pixels"; review: string; confirmed: true }
  | { type: "check" | "reveal"; review: string };

const unavailable = () => new Error("orch.error.localOcrUnavailable");
const maxBytes = 4194304;

function valid(name: string) {
  return typeof name === "string" && name.trim() === name && !name.startsWith(".")
    && name.length <= 160 && new TextEncoder().encode(name).byteLength <= 160
    && name.toLowerCase().endsWith(".png") && !/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}/\\:*?"<>|]/u.test(name);
}

export function liveOcr(value: number) {
  return time(value) && value > Date.now() && value <= Date.now() + 120000;
}

export async function requestOcr<T>(owner: OcrBinding, command: OcrCommand): Promise<T> {
  const { generation, context, subscription } = owner;
  if (!generation || !uuid(context)) throw unavailable();
  if (subscription === undefined) {
    if (command.type === "choose" || command.type === "pixels") throw unavailable();
    return invoke<T>("orchestration_local_ocr", { request: { generation, context, command } });
  }
  if (typeof subscription !== "string" || !subscription || subscription.trim() !== subscription
    || subscription.length > 64 || command.type === "screens" || command.type === "capture"
    || command.type === "recognizeRegion") throw unavailable();
  const request = { generation, context, subscription, command };
  if (command.type === "clear") return invoke<T>("orchestration_local_ocr", { request });
  const data = await invoke<Record<string, unknown>>("orchestration_local_ocr", { request });
  if (!data || data.subscription !== subscription) throw unavailable();
  const { subscription: _, ...reply } = data;
  return reply as T;
}

export async function choosePng(owner: PngBinding) {
  const data = await requestOcr<OcrChoice & { cancelled?: true }>(owner, { type: "choose" });
  if (!data || data.context !== owner.context) throw unavailable();
  if (fields(data, 2) && data.cancelled === true) return null;
  if (!fields(data, 9) || !uuid(data.review) || data.version !== reviewedOcrVersion || !valid(data.name)
    || typeof data.digest !== "string" || !/^[0-9a-f]{64}$/.test(data.digest) || !liveOcr(data.expiresAtMs)
    || !Number.isSafeInteger(data.bytes) || data.bytes < 45 || data.bytes > maxBytes
    || ![data.width, data.height].every((value) => Number.isInteger(value) && value > 0 && value <= 3072)
    || data.width * data.height > maxBytes) throw unavailable();
  return data as OcrChoice;
}

export async function clearOcr(owner: OcrBinding) {
  const result = await requestOcr<{ context: string; cleared: boolean }>(owner, { type: "clear" });
  if (!fields(result, 2) || result.context !== owner.context || result.cleared !== true) throw unavailable();
}

export async function verifyOcr(owner: OcrBinding, item: Pick<OcrChoice, "context" | "review" | "expiresAtMs">, visible: boolean, reveal = false) {
  if (item.context !== owner.context || !liveOcr(item.expiresAtMs)) throw unavailable();
  const reply = await requestOcr<{ context: string; review: string; current: boolean; visible: boolean; expiresAtMs: number }>(
    owner, { type: reveal ? "reveal" : "check", review: item.review },
  );
  if (!fields(reply, 5) || reply.context !== owner.context || reply.review !== item.review
    || reply.current !== true || reply.visible !== visible || reply.expiresAtMs !== item.expiresAtMs
    || !liveOcr(reply.expiresAtMs)) throw unavailable();
}

function unsafe(line: string) {
  const normal = line.normalize("NFKC");
  return /[\p{Cc}\p{Cf}\p{Zl}\p{Zp}@]/u.test(normal)
    || /(?:https?:|www\.|:\/\/|-----BEGIN|api[ _-]?key|access[ _-]?key|secret|private[ _-]?key|pass(?:word|code|phrase)|credential|bearer|token|sk-[\w-]+|密码|口令|验证码|密钥|令牌)/i.test(normal)
    || /[a-z0-9_+=/-]{24}/i.test(normal)
    || normal.replace(/[^\p{N}]/gu, "").length >= 6;
}

/** This local projection only suppresses common risk patterns. It cannot
 * establish that a line is safe for sharing or grant permission to export. */
export function projectOcr(raw: unknown): OcrText {
  if (typeof raw !== "string" || raw.length > 262144) throw unavailable();
  const lines: string[] = [];
  const encoder = new TextEncoder();
  let bytes = 0;
  let omitted = false;
  for (const input of raw.split(/\r\n?|\n/)) {
    if (input.length > 512) { omitted = true; continue; }
    const line = input.replaceAll("\t", " ").trim();
    if (!line) continue;
    if (unsafe(line)) { omitted = true; continue; }
    bytes += encoder.encode(line).length + 1;
    if (lines.length === 128 || bytes > 16384) { omitted = true; break; }
    lines.push(line);
  }
  return { lines, omitted };
}

export type Pixels = Pick<OcrChoice, "context" | "review" | "digest" | "expiresAtMs" | "width" | "height"> & { png: string };

export function checkPixels(data: Pixels, item: Omit<Pixels, "png">) {
  if (!fields(data, 7) || data.context !== item.context || data.review !== item.review || data.digest !== item.digest
    || data.width !== item.width || data.height !== item.height || data.expiresAtMs !== item.expiresAtMs
    || !liveOcr(item.expiresAtMs) || typeof data.png !== "string" || data.png.length < 60 || data.png.length % 4
    || data.png.length > Math.ceil(maxBytes / 3) * 4 || !data.png.startsWith("iVBORw0KGgo")
    || !/^[A-Za-z0-9+/]+={0,2}$/.test(data.png)) throw unavailable();
  const head = Uint8Array.from(atob(data.png.slice(0, 44)), (c) => c.charCodeAt(0));
  const parsed = new DataView(head.buffer);
  if (parsed.getUint32(16) !== item.width || parsed.getUint32(20) !== item.height
    || parsed.getUint32(12) !== 0x49484452 || parsed.getUint16(24) !== 0x0802) throw unavailable();
}

async function recognize(pixels: Pixels, version: string, signal: AbortSignal) {
  if (!isTauriRuntime()) {
    const fixture = await import("../../stubs/commands/orchestrationOcr");
    return fixture.recognizeFixture(pixels.context, signal);
  }
  const { loadSignedScreenshotRenderer } = await import("../screenshotRenderer");
  const active = await loadSignedScreenshotRenderer();
  const path = `/__taomni_plugins__/screenshot/${version}/frontend/index.js`;
  if (!active || active.entry !== new URL(path, location.href).href || signal.aborted) throw unavailable();
  return active.renderer.recognizePrivate("data:image/png;base64," + pixels.png,
    new URL("screenshot-ocr/", active.entry).href, signal);
}

export async function readOcr(owner: PngBinding, item: OcrChoice, signal: AbortSignal) {
  if (signal.aborted || item.context !== owner.context || !liveOcr(item.expiresAtMs)) throw unavailable();
  const pixels = await requestOcr<Pixels>(owner, { type: "pixels", review: item.review, confirmed: true });
  if (signal.aborted) throw unavailable();
  return recognizeLocal(owner, item, pixels, signal);
}

export async function recognizeLocal(owner: OcrBinding, item: Omit<Pixels, "png"> & { version: string },
  pixels: Pixels, signal: AbortSignal) {
  if (signal.aborted) throw unavailable();
  checkPixels(pixels, item);
  await verifyOcr(owner, item, false);
  if (signal.aborted) throw unavailable();
  const result = projectOcr(await recognize(pixels, item.version, signal));
  if (signal.aborted) throw unavailable();
  await verifyOcr(owner, item, true, true);
  if (signal.aborted) throw unavailable();
  return result;
}
