import { useT } from "../../../lib/i18n";

// Show an exact replacement range, including deletions and trailing newlines.
// Bound the number of DOM nodes even for large or adversarial input.
export function BodyDiff({ original, value }: { original: string; value: string }) {
  const t = useT();
  if (original === value) return null;
  let start = 0;
  let end = 0;
  const limit = Math.min(original.length, value.length);
  while (start < limit && original[start] === value[start]) start++;
  while (end < limit - start && original[original.length - end - 1] === value[value.length - end - 1]) end++;
  // Don't split a unicode surrogate pair at either edge.
  if (start && /[\uD800-\uDBFF]/.test(original[start - 1])) start--;
  if (end && /[\uDC00-\uDFFF]/.test(original[original.length - end])) end--;
  const removed = original.slice(start, original.length - end);
  const inserted = value.slice(start, value.length - end);
  return <span data-testid="storage-body-diff" className="mt-1 block select-text border-l-2 border-[var(--taomni-card-border)] pl-2">
    {removed && <span className="block"><strong>{t("centralStorage.before")}</strong> <del>{removed}</del></span>}
    {inserted && <span className="block"><strong>{t("centralStorage.after")}</strong> <ins>{inserted}</ins></span>}
  </span>;
}
