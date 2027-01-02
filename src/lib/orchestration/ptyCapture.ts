import { displayText, samePtySession, type PtyFrame, type PtyTarget } from "./ptyReview";
import { fields, uuid } from "./workerOperation";

type Direction = "older" | "newer";

export type CapturePage = Pick<PtyFrame, "taskId" | "dispatchId" | "generation" | "agentId"
  | "version" | "peerRef" | "maxInputs" | "bytes" | "expiresAtMs" | "text" | "truncated"> & {
  status: "capture";
  source: string;
  cursor: string;
  retainedBytes: number;
  startByte: number;
  page: number;
  pages: number;
  pageMatches: number;
  matches: number;
};

export type CaptureStep = { direction: Direction; previous: CapturePage };

const encoder = new TextEncoder();
const size = (s: string) => encoder.encode(s).length;
const number = (n: number) => Number.isSafeInteger(n) && n >= 0;

export function validCaptureQuery(query: string) {
  return displayText(query) && query === query.trim() && !/[\n\t\uD800-\uDFFF]/u.test(query) && size(query) <= 128;
}

// Both buffers receive the same filtered UTF-8 stream. Core trims the tail
// at the first character boundary at or after the 16 KiB cut.
function matchesTail(page: CapturePage, bytes: Uint8Array, frame: PtyFrame, query: string) {
  if (/[\uD800-\uDFFF]/u.test(frame.text) || frame.truncated !== (page.retainedBytes > 16384)) return false;
  const tail = encoder.encode(frame.text);
  if (frame.truncated ? tail.length < 16381 || tail.length > 16384 : tail.length !== page.retainedBytes) return false;
  const start = page.retainedBytes - tail.length;
  const cut = Math.max(0, page.retainedBytes - 16384);
  for (let i = Math.max(0, cut - page.startByte); i < bytes.length; i++) {
    const offset = page.startByte + i - start;
    if (offset < 0 ? (bytes[i] & 0xc0) !== 0x80 : bytes[i] !== tail[offset]) return false;
  }
  if (!query) return true;
  if (!frame.truncated) return page.matches === frame.text.split(query).length - 1;
  return !!page.matches || !frame.text.includes(query);
}

// Keep only a bounded comparison value for each visited page, never a second
// history of terminal text. A rotated cursor isn't part of the page identity.
export async function capturePageDigest(page: CapturePage) {
  const wire = JSON.stringify([page.startByte, page.pageMatches, page.text]);
  const digest = await crypto.subtle.digest("SHA-256", encoder.encode(wire));
  return Array.from(new Uint8Array(digest), (byte) => byte.toString(16).padStart(2, "0")).join("");
}

// Core starts on the newest matching page. Count back from its known
// total, skipping unreturned pages (which have no matches). Both ends
// must reconcile exactly. No extra text or per-hit history is retained.
export function captureMatchOffset(page: CapturePage, query: string, offset: number, move?: CaptureStep) {
  if (!query || !page.pages) return 0;
  const before = !move ? page.matches - page.pageMatches
    : move.direction === "older" ? offset - page.pageMatches : offset + move.previous.pageMatches;
  const after = page.matches - before - page.pageMatches;
  const width = size(query);
  const possible = (hits: number, pages: number, bytes: number) => hits >= pages
    && hits <= pages * Math.floor(4096 / width) && hits * width <= bytes;
  if (possible(before, page.page - 1, page.startByte)
    && possible(after, page.pages - page.page, page.retainedBytes - page.startByte - size(page.text))) return before;
  return undefined;
}

export function validCapturePage(
  page: CapturePage, target: PtyTarget, frame: PtyFrame, query: string, move?: CaptureStep,
) {
  const previous = move?.previous;
  if (target.preset.captureBytes !== 65536 || !validCaptureQuery(query) || !fields(page, 20)
    || !samePtySession(page, target) || page.status !== "capture" || !uuid(page.cursor)
    || page.source !== (previous?.cursor ?? frame.review) || page.cursor === page.source
    || page.expiresAtMs !== frame.expiresAtMs || page.expiresAtMs <= Date.now() || page.bytes !== frame.bytes
    || ![page.retainedBytes, page.page, page.pages, page.startByte, page.matches, page.pageMatches].every(number)
    || typeof page.truncated !== "boolean" || !page.retainedBytes || page.retainedBytes > Math.min(65536, page.bytes)
    || (page.truncated && (page.retainedBytes < 65533 || page.bytes <= 65536))
    || page.pages > 17 || page.page > page.pages || page.pageMatches > page.matches
    || !displayText(page.text) || /[\uD800-\uDFFF]/u.test(page.text)) return false;

  const bytes = encoder.encode(page.text);
  const length = bytes.length;
  const end = page.startByte + length;
  if (length > 4096 || end > page.retainedBytes || !matchesTail(page, bytes, frame, query) || page.page !== (move
    ? move.previous.page + (move.direction === "newer" ? 1 : -1)
    : page.pages)) return false;
  if (previous && (page.pages !== previous.pages || page.matches !== previous.matches
    || page.retainedBytes !== previous.retainedBytes || page.truncated !== previous.truncated
    || (move!.direction === "older" ? end > previous.startByte : page.startByte < previous.startByte + size(previous.text)))) return false;
  if (!page.pages) return !previous && !!query && !length && !page.startByte && !page.matches;
  if (!length || !page.page) return false;
  if (query) {
    const hits = page.text.split(query).length - 1;
    return hits > 0 && hits === page.pageMatches && page.matches >= hits + page.pages - 1
      && (page.pages > 1 || hits === page.matches) && page.matches * size(query) <= page.retainedBytes;
  }
  return !page.matches && (page.page !== 1 || page.startByte === 0) && (page.page !== page.pages || end === page.retainedBytes)
    && (page.page === page.pages || length >= 4093)
    && page.startByte >= (page.page - 1) * 4093 && page.startByte <= (page.page - 1) * 4096
    && (!previous || (move!.direction === "older" ? end === previous.startByte : page.startByte === previous.startByte + size(previous.text)));
}
