// Browser fixture only. Vary two history responses after a confirmed
// withdrawal while leaving the underlying operation and its deadline intact.
const visits = new WeakMap<object, number>();

export function catalogHistoryExample<T extends { state: string }>(ledger: object, rows: T[], query: URLSearchParams) {
  if (!query.has("catalogReplay") || rows[0]?.state !== "revoked") return rows;
  const visit = (visits.get(ledger) ?? 0) + 1;
  visits.set(ledger, visit);
  if (visit === 2) return rows.slice(1);
  if (visit === 3) return [{ ...rows[0], state: "ready" }, ...rows.slice(1)];
  return rows;
}
