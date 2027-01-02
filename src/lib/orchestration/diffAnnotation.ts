import type { OrchestrationTask } from "./ipc";

export type DiffSide = "base" | "modified";
type Review = NonNullable<OrchestrationTask["review"]>;
type Line = Review["lines"][number];

// Base coordinates only come from captured old-side rows. A deleted row's
// modified cursor is not a modified line; never substitute it for baseLine.
export function diffLine(review: Review, row: Line, side: DiffSide): number | null {
  const line = side === "base"
    ? review.path !== "plan.json" && row.kind !== "add" ? row.baseLine : null
    : row.kind !== "del" ? row.line : null;
  return typeof line === "number" && Number.isSafeInteger(line) && line > 0 ? line : null;
}

export function initialDiffSelection(review?: Review) {
  if (review) {
    for (const side of ["modified", "base"] as const) {
      for (const row of review.lines) {
        const line = diffLine(review, row, side);
        if (line !== null) return { side, line };
      }
    }
  }
  return undefined;
}

// A selection can only describe a complete, uniquely captured range on one
// side. Count the actual captured coordinates rather than filling gaps.
export function capturedDiffRange(review: Review, side: DiffSide, start: number, end: number) {
  const min = Math.min(start, end);
  const max = Math.max(start, end);
  if (!Number.isSafeInteger(min) || min <= 0 || !Number.isSafeInteger(max)) return false;
  const found = new Set<number>();
  for (const row of review.lines) {
    const line = diffLine(review, row, side);
    if (line === null || line < min || line > max) continue;
    if (found.has(line)) return false;
    found.add(line);
  }
  return found.size === max - min + 1;
}

export function annotationSideKey(side?: string) {
  if (side === "base") return "orchestration.diffBaseSide";
  if (side === undefined || side === "modified") return "orchestration.diffModifiedSide";
  return "orchestration.diffUnknownSide";
}
