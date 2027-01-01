import { fields, uuid } from "./workerOperation";
import {
  checkPixels, liveOcr, recognizeLocal, requestOcr, reviewedOcrVersion, verifyOcr,
  type OcrBinding, type Pixels, type RegionRect,
} from "./localOcr";

export interface Display {
  display: string;
  left: number;
  top: number;
  width: number;
  height: number;
  primary: boolean;
  step: 1 | 2;
}

export interface ScreenReview {
  context: string;
  review: string;
  subscription: string;
  version: string;
  expiresAtMs: number;
  displays: Display[];
}

export interface RegionImage {
  context: string;
  review: string;
  display: string;
  region: RegionRect;
  expiresAtMs: number;
  digest: string;
  bytes: number;
  png: string;
}

function denied() { return new Error("orch.error.localOcrUnavailable"); }

export function validRegion(monitor: Display, area: RegionRect): boolean {
  return fields(area, 4) && [1, 2].includes(monitor.step)
    && [area.x, area.y, area.width, area.height].every((v) => v % monitor.step === 0)
    && [area.x, area.y].every((v) => Number.isInteger(v) && v >= 0)
    && [area.width, area.height].every((v) => Number.isInteger(v) && v > 0 && v <= 2048)
    && area.width * area.height <= 1048576
    && area.x + area.width <= monitor.width && area.y + area.height <= monitor.height
    && monitor.left + area.x <= 32767 && monitor.top + area.y <= 32767
    && (area.width !== monitor.width || area.height !== monitor.height);
}

function displayIsValid(d: Display, index: number, group: Display[]) {
  return fields(d, 7) && [1, 2].includes(d.step) && d.step === group[0].step && uuid(d.display) && typeof d.primary === "boolean"
    && [d.left, d.top].every((v) => Number.isInteger(v) && v >= -32768 && v <= 32767)
    && [d.width, d.height].every((v) => Number.isInteger(v) && v > 0 && v <= 32768)
    && !group.slice(0, index).some((prev) => prev.display === d.display || (prev.primary && d.primary)
      || (prev.left + prev.width > d.left && d.left + d.width > prev.left
        && prev.top + prev.height > d.top && d.top + d.height > prev.top));
}

function active(owner: OcrBinding, info: ScreenReview, signal: AbortSignal) {
  if (signal.aborted || !fields(info, 6) || info.context !== owner.context || !uuid(info.review)
    || !liveOcr(info.expiresAtMs) || info.version !== reviewedOcrVersion
    || !Array.isArray(info.displays) || !info.displays.length || info.displays.length > 8
    || !info.displays.every(displayIsValid)) throw denied();
}

export async function listScreens(owner: OcrBinding, subscription: string, signal: AbortSignal) {
  if (signal.aborted || !subscription || subscription.length > 64) throw denied();
  const info = await requestOcr<ScreenReview>(owner, { type: "screens", subscription });
  active(owner, info, signal);
  if (info.subscription !== subscription) throw denied();
  return info;
}

async function checked(owner: OcrBinding, info: ScreenReview, source: RegionImage, signal: AbortSignal) {
  active(owner, info, signal);
  if (!fields(source, 8) || source.context !== info.context || source.review !== info.review
    || source.expiresAtMs !== info.expiresAtMs || !Number.isInteger(source.bytes)
    || source.bytes < 45 || source.bytes > 4194304 || typeof source.digest !== "string"
    || !/^[a-f0-9]{64}$/.test(source.digest)) throw denied();
  const monitor = info.displays.find((d) => d.display === source.display);
  if (!monitor || !validRegion(monitor, source.region)) throw denied();
  const { context, review, digest, expiresAtMs, png } = source;
  const { width, height } = source.region;
  const item = { context, review, digest, expiresAtMs, width, height, version: info.version };
  const pixels: Pixels = { context, review, digest, expiresAtMs, width, height, png };
  checkPixels(pixels, item);
  const data = Uint8Array.from(atob(png), (c) => c.charCodeAt(0));
  try {
    if (data.length !== source.bytes) throw denied();
    const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", data));
    if (Array.from(hash, (byte) => byte.toString(16).padStart(2, "0")).join("") !== digest) throw denied();
  } finally {
    data.fill(0);
  }
  active(owner, info, signal);
  return { item, pixels };
}

export async function captureRegion(owner: OcrBinding, info: ScreenReview, display: string,
  region: RegionRect, signal: AbortSignal) {
  active(owner, info, signal);
  const screen = info.displays.find((entry) => entry.display === display);
  if (!screen || !validRegion(screen, region)) throw denied();
  const area = { ...region };
  const image = await requestOcr<RegionImage>(owner, {
    type: "capture", review: info.review, display, region: area, confirmed: true,
  });
  const { item } = await checked(owner, info, image, signal);
  if (image.display !== display || area.x !== image.region.x || area.y !== image.region.y
    || area.width !== image.region.width || area.height !== image.region.height) throw denied();
  await verifyOcr(owner, item, false);
  active(owner, info, signal);
  return image;
}

export async function readRegion(owner: OcrBinding, info: ScreenReview, image: RegionImage, signal: AbortSignal) {
  const { item, pixels } = await checked(owner, info, image, signal);
  const { review, context, digest, expiresAtMs } = item;
  const approval = await requestOcr<Pick<Pixels, "review" | "digest" | "context" | "expiresAtMs"> & { approved: true }>(
    owner, { type: "recognizeRegion", review, digest, confirmed: true },
  );
  active(owner, info, signal);
  if (!fields(approval, 5) || approval.approved !== true || approval.context !== context
    || approval.review !== review || approval.digest !== digest || approval.expiresAtMs !== expiresAtMs) throw denied();
  return recognizeLocal(owner, item, pixels, signal);
}
