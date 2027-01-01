import type { PortablePreview } from "./portableHandoff";

type Batch = PortablePreview["omittedRanges"][number];
const countBytes = (value: number) => new TextEncoder().encode("reviewSent:" + value).length;

function exact(value: unknown, keys: string[]): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value) &&
    Object.keys(value).length === keys.length && keys.every((key) => Object.hasOwn(value, key));
}

// Only the tail of a verified portable preview is eligible. The prefix and
// the earlier batches outside its window never have a drill-down request.
export function omittedBatches(preview: PortablePreview): Batch[] {
  const { selection, selectedItems, omittedRanges } = preview;
  if (preview.deliveryState !== "awaiting_confirmation" || selection.purpose !== "review" ||
    !selection.portable.includeRecent || selection.fields.length) return [];
  const included = selectedItems.length - (selection.portable.includeSummary ? 3 : 2);
  if (included < 0 || included + omittedRanges.length > 32) return [];
  for (const [i, row] of omittedRanges.entries()) {
    if (!exact(row, ["itemId", "reason", "originalBytes"]) || row.itemId !== "recent" + (included + i + 1) ||
      row.reason !== "budget_exceeded" || !Number.isInteger(row.originalBytes) ||
      selectedItems.some((item) => item.itemId === row.itemId)) return [];
  }
  // Legacy previews allow longer codes. Keep those previews usable without
  // offering a read that cannot match a current 1–256 annotation batch.
  return omittedRanges.filter((row) => row.originalBytes >= 12 && row.originalBytes <= 14);
}

export function omittedRequest(preview: PortablePreview, itemId: string, now: number) {
  const { handoffId, previewHash, sourceTaskId, targetThread, selection, expiresAtMs } = preview;
  const { runId, sourceRevision } = selection;
  if (!Number.isSafeInteger(expiresAtMs) || !Number.isSafeInteger(now) || now >= expiresAtMs ||
    expiresAtMs > now + 120_000 || !/^ho-[a-f0-9]{32}$/.test(handoffId) || !/^[a-f0-9]{64}$/.test(previewHash) ||
    ![runId, sourceTaskId, sourceRevision, targetThread].every((id) => typeof id === "string" && id.length) ||
    sourceTaskId !== selection.sourceTaskId || targetThread !== selection.targetThread ||
    preview.sourceRevision !== Number(sourceRevision) || !omittedBatches(preview).some((row) => row.itemId === itemId)) return null;
  return { handoffId, previewHash, runId, sourceTaskId, sourceRevision, targetThread, itemId };
}

export function readOmittedCount(reply: unknown, requestId: string, preview: PortablePreview,
  itemId: string, now: number): number | null {
  const request = omittedRequest(preview, itemId, now);
  if (!request || !exact(reply, ["ok", "requestId", "seq", "result"]) || reply.ok !== true ||
    reply.requestId !== requestId || typeof reply.seq !== "string" || !/^(0|[1-9]\d{0,19})$/.test(reply.seq) ||
    BigInt(reply.seq) > 18446744073709551615n) return null;
  const result = reply.result;
  if (!exact(result, [...Object.keys(request), "reviewSent", "originalBytes", "expiresAtMs"]) ||
    !Object.entries(request).every(([key, value]) => result[key] === value) ||
    result.expiresAtMs !== preview.expiresAtMs) return null;
  const count = result.reviewSent;
  const original = preview.omittedRanges.find((row) => row.itemId === itemId);
  return typeof count === "number" && Number.isInteger(count) && count >= 1 && count <= 256 &&
    countBytes(count) === result.originalBytes && original?.originalBytes === result.originalBytes ? count : null;
}
