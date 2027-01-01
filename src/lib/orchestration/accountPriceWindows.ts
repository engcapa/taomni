import { pageDebits, type TurnFilter } from "./accountPageDebits";
import { fitsResponseUsage, type ReferenceWindow } from "./responsePriceWindows";

const categories = ["split", "unused", "issuer", "chain"] as const;
export type WindowFilter = "all" | typeof categories[number];
type Page = NonNullable<ReturnType<typeof pageDebits>>;
type Line = { index: number; positions: number[]; requests: number; reference: string; unlogged: boolean };

function positions(parts: ReferenceWindow[]) {
  const split: number[] = [];
  const unused: number[] = [];
  const issuer: number[] = [];
  let changes = 0;
  parts.forEach((part, index) => {
    split.push(index);
    if (part.afterUnusedRefresh) unused.push(index);
    const count = part.issuerChanges ?? Number(!!part.afterIssuerChange);
    if (count) issuer.push(index);
    changes += count;
  });
  return { split, unused, issuer, chain: changes >= 2 ? issuer : [] };
}

// Use the original indices from one verified account page. A window can have
// several markers, but only one price and one place in the chosen category.
export function accountPriceWindows(
  page: Page, status: TurnFilter, origin: Page["origins"][number] | undefined, filter: WindowFilter,
) {
  const current = page.matching(status, origin);
  const scoped = new Set(current.map(({ index }) => index));
  const available = new Set<WindowFilter>();
  const counts = { all: current.length, split: 0, unused: 0, issuer: 0, chain: 0 };
  const lines: Line[] = [];
  const estimate = { requests: 0, reference: 0n };
  const logged = { requests: 0, reference: 0n };
  let windows = 0;
  for (const { turn, index, unlogged } of page.matching("all")) {
    const usage = turn.gatewayUsage;
    const price = usage?.responsesEstimate ?? usage?.responsesComparison;
    const parts = price?.referenceWindows;
    if (!usage || !price || parts === undefined) continue;
    const { requests, inputTokens, outputTokens, responsesComparison } = usage;
    if (!turn.bound || usage.measured !== requests || inputTokens === null || outputTokens === null
      || (responsesComparison && (responsesComparison.agree !== requests || turn.records < requests))
      || !fitsResponseUsage(price, requests, inputTokens, outputTokens)) return;
    const matches = positions(parts);
    for (const key of categories) {
      if (!matches[key].length) continue;
      available.add(key);
      if (scoped.has(index)) counts[key]++;
    }
    if (!scoped.has(index) || filter === "all" || !matches[filter].length) continue;
    const selected = matches[filter];
    let amount = 0n;
    let covered = 0;
    for (const position of selected) {
      amount += BigInt(parts[position].referenceNanoUsd);
      covered += parts[position].requests;
    }
    const bucket = unlogged ? estimate : logged;
    bucket.requests += covered;
    bucket.reference += amount;
    windows += selected.length;
    lines.push({ index, positions: selected.map((i) => i + 1), requests: covered, reference: String(amount), unlogged });
  }
  // Keep a zero-match option selectable after the user changes credentials.
  const options: WindowFilter[] = ["all", ...categories.filter((key) => available.has(key))];
  const visible = filter === "all" ? current : current.filter(({ index }) => lines.some((line) => line.index === index));
  // Never compare a window subtotal to a statement for a whole turn.
  const complete = filter === "all" ? null : pageDebits(visible.map(({ turn }) => turn));
  if (complete === undefined) return;
  return { options, counts, visible, lines, windows, estimate, logged,
    comparison: complete?.comparison ?? null, compared: complete?.counts.compared ?? 0 };
}

export type WindowSelection = NonNullable<ReturnType<typeof accountPriceWindows>>;
