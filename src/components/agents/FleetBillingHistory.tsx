import { billingProvider, type BillingProvider } from "../../lib/orchestration/billingProvider";
import { verifiesSettlement, type Settlement } from "../../lib/orchestration/billingSettlement";
import { billingCurrency, billingIdentifier } from "../../lib/orchestration/billingTerms";
import { fields } from "../../lib/orchestration/workerOperation";
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { validBilledCeiling, type BilledCeiling } from "../../lib/orchestration/chargeCeiling";
import { Button } from "../ui/Button";
import { usd, validNano } from "./budgetPeriod";

const PAGE_SIZE = 12;
const MAX_REVIEW_ROWS = 4 * PAGE_SIZE;
const EXTENDED_ROWS = 8 * PAGE_SIZE;
const reviewVersion = (count: number) => count > MAX_REVIEW_ROWS ? "settlementExtendedV1" : "settlementWindowV1";
type Cursor = { watermark: string; offset: number };
type Charge = {
  provider: BillingProvider;
  accountAlias: string;
  receiptId: string;
  revision: string;
  cycleStartMs: number;
  cycleEndMs: number;
  meteredAtMs: number;
  currency: string;
  grossNano: string;
  discountNano: string;
  planId: string | null;
  coveredNano: string | null;
  totalNano: string;
  budgetNano: string;
  held: boolean;
  ceiling?: BilledCeiling | null;
  settlement?: Settlement | null;
};
type Page = { review?: "settlementV1"; generation: string; items: Charge[]; unavailable: number; next: Cursor | null };

const chargeKeys = new Set([
  "provider", "accountAlias", "receiptId", "revision", "cycleStartMs", "cycleEndMs", "meteredAtMs", "currency",
  "grossNano", "discountNano", "planId", "coveredNano", "totalNano", "budgetNano", "held", "ceiling", "settlement",
]);

function readable(item: Charge, settlement: boolean) {
  return item && Object.keys(item).every((key) => chargeKeys.has(key)) && billingProvider(item.provider)
    && typeof item.accountAlias === "string" && /^[a-f0-9]{16}$/.test(item.accountAlias)
    && billingIdentifier(item.receiptId) && validNano(item.revision) && item.revision !== "0"
    && BigInt(item.revision) <= 9223372036854775807n
    && [item.cycleStartMs, item.cycleEndMs, item.meteredAtMs].every(Number.isSafeInteger)
    && item.cycleStartMs >= 0 && item.cycleStartMs <= item.meteredAtMs
    && item.meteredAtMs < item.cycleEndMs && item.cycleEndMs <= 8_640_000_000_000_000
    && billingCurrency(item.currency)
    && [item.grossNano, item.discountNano, item.totalNano, item.budgetNano].every(validNano)
    && (item.planId === null ? item.coveredNano === null : billingIdentifier(item.planId) && validNano(item.coveredNano))
    && BigInt(item.grossNano) - BigInt(item.discountNano) - BigInt(item.coveredNano ?? "0") === BigInt(item.totalNano)
    && verifiesSettlement(item, settlement)
    && validBilledCeiling(item.ceiling, item.budgetNano)
    && (item.currency !== "USD" || item.budgetNano === item.totalNano) && typeof item.held === "boolean";
}

function matches(page: Page, generation: string, cursor: Cursor | null, settlement: boolean) {
  if (page?.generation !== generation || Object.keys(page).length !== (settlement ? 5 : 4)
    || (settlement ? page.review !== "settlementV1" : Object.hasOwn(page, "review"))
    || !Array.isArray(page.items)
    || !Number.isInteger(page.unavailable) || page.unavailable < 0) return false;
  const count = page.items.length + page.unavailable;
  // Core reads one extra row before offering a continuation. The maximum
  // append-only statement rowid bounds all rows, including unavailable ones.
  if (count > PAGE_SIZE || (cursor && (count === 0 || BigInt(cursor.offset + count) > BigInt(cursor.watermark)))
    || !page.items.every((item) => readable(item, settlement))) return false;
  const next = page.next;
  if (next === null) return true;
  return count === PAGE_SIZE && fields(next, 2) && validNano(next.watermark)
    && next.offset === (cursor?.offset ?? 0) + count && next.offset <= 4294967295
    && BigInt(next.watermark) > BigInt(next.offset) && BigInt(next.watermark) <= 9223372036854775807n
    && (!cursor || cursor.watermark === next.watermark);
}

// Keep only ordered fingerprints of fields fixed by the signed revision.
// A reservation can settle between views without a new statement, so the
// held flag must come from the new transaction. Nothing goes into a store.
type PageChecks = ReadonlyMap<number, { slots: number; rows: readonly string[] }>;

async function fingerprints(items: Charge[]) {
  const encoder = new TextEncoder();
  return Promise.all(items.map(async (row) => {
    const { ceiling, settlement } = row;
    const text = JSON.stringify([
      row.provider, row.accountAlias, row.receiptId, row.revision,
      row.cycleStartMs, row.cycleEndMs, row.meteredAtMs, row.currency,
      row.grossNano, row.discountNano, row.planId, row.coveredNano, row.totalNano, row.budgetNano,
      Object.hasOwn(row, "ceiling"), ceiling && [ceiling.totalNanoUsd, ceiling.breached],
      settlement && [settlement.effectiveAtMs, settlement.usdNumerator, settlement.sourceDenominator,
        settlement.grossNanoUsd, settlement.grossRoundedUp, settlement.netRoundedUp],
    ]);
    const bytes = await crypto.subtle.digest("SHA-256", encoder.encode(text));
    return Array.from(new Uint8Array(bytes), (v) => v.toString(16).padStart(2, "0")).join("");
  }));
}

// The page projection omits unavailable rows, without exposing their
// positions. A later complete projection may fill in the gaps only.
function containsInOrder(all: readonly string[], visible: readonly string[]) {
  let matched = 0;
  for (const row of all) if (matched < visible.length && row === visible[matched]) matched++;
  return matched === visible.length;
}

async function rememberPage(known: PageChecks | undefined, offset: number, page: Page, limit: number): Promise<PageChecks | undefined> {
  const slots = page.items.length + page.unavailable;
  if (!known || !slots || offset + slots > limit || (!offset && !page.next)) return;
  const rows = await fingerprints(page.items).catch(() => undefined);
  if (!rows) return;
  const previous = known.get(offset);
  if (previous) {
    if (previous.slots !== slots) throw new Error("Changed statement page size");
    if (containsInOrder(previous.rows, rows)) return known;
    if (!containsInOrder(rows, previous.rows)) {
      // Two incomplete pages may omit different statements. Keep individual
      // pages readable, but require a fresh pass before offering a sum.
      if (previous.rows.length < slots && rows.length < slots) return;
      throw new Error("Changed statement page");
    }
  }
  return new Map(known).set(offset, { slots, rows });
}

function emptyAmounts() {
  return { count: 0, gross: 0n, discount: 0n, credit: 0n, budget: 0n, limited: 0, breached: 0 };
}
type Amounts = ReturnType<typeof emptyAmounts>;
type Group = Pick<Charge, "provider" | "accountAlias" | "cycleStartMs" | "cycleEndMs" | "currency" | "planId">;
type Summary = { first: Group; settled: Amounts; held: Amounts };

function subtotals(items: Charge[]) {
  const groups = new Map<string, Summary>();
  const receipts = new Set<string>();
  for (const row of items) {
    const { provider, accountAlias, receiptId, cycleStartMs, cycleEndMs, currency, planId } = row;
    // Receipt numbers are unique per provider instance. That instance is
    // deliberately private, so keep both rows but decline an ambiguous sum.
    const receipt = JSON.stringify([provider, accountAlias, receiptId]);
    if (receipts.has(receipt)) return;
    receipts.add(receipt);
    const key = JSON.stringify([provider, accountAlias, currency, cycleStartMs, cycleEndMs, planId]);
    let group = groups.get(key);
    if (!group) {
      const first = { provider, accountAlias, currency, cycleStartMs, cycleEndMs, planId };
      group = { first, settled: emptyAmounts(), held: emptyAmounts() };
      groups.set(key, group);
    }
    // Conversion rounding is per statement. Never convert the combined net.
    const bucket = row.held ? group.held : group.settled;
    bucket.count++;
    bucket.gross += BigInt(row.grossNano);
    bucket.discount += BigInt(row.discountNano);
    bucket.credit += BigInt(row.coveredNano ?? "0");
    // An earlier breach survives a later credit. Do not infer it from the current net.
    if (row.ceiling) {
      bucket.limited++;
      if (row.ceiling.breached) bucket.breached++;
    }
    bucket.budget += BigInt(row.budgetNano);
  }
  return groups;
}

type Totals = { summary: ReturnType<typeof subtotals>; count?: number };

function BillingSubtotals({ summary, count }: Totals) {
  const t = useT();
  if (!summary) return <p className="text-ui-warning" data-testid="usage-billing-subtotals">
    {t("orchestration.billRepeatedReceipt")}
  </p>;
  function breakdown(first: Group, bucket: Amounts, held: boolean) {
    if (!bucket.count) return null;
    const original = (value: bigint) => first.currency + " " + usd(value.toString());
    const net = original(bucket.gross - bucket.discount - bucket.credit);
    const amount = first.currency === "USD" ? net : net + " · USD " + usd(bucket.budget.toString());
    return <div>
      <p className="font-medium">
        {t(held ? "orchestration.billPageHeld" : "orchestration.billPageSettled", { count: bucket.count, amount })}
      </p>
      <p>{t("orchestration.billGross")} {original(bucket.gross)} · {t("orchestration.billDiscount")} {original(bucket.discount)}
        {first.planId && <> · {t("orchestration.billCovered")} {original(bucket.credit)}</>}
      </p>
      {bucket.limited > 0 && <p className={bucket.breached ? "text-ui-warning" : undefined}>
        {t("orchestration.billPageLimits", { count: bucket.limited, breaches: bucket.breached })}
      </p>}
    </div>;
  }
  return <div className="space-y-1 break-words" data-testid="usage-billing-subtotals">
    <p className="font-medium">
      {count ? t("orchestration.billAllVerified", { count }) : t("orchestration.billPageVerified")}
    </p>
    <ul className="space-y-1 tabular-nums">
      {Array.from(summary, ([key, { first, settled, held }]) => <li key={key}>
        <p>{first.provider} · {first.accountAlias}{first.planId && " · " + first.planId}</p>
        <p className="text-[var(--taomni-text-muted)]">{t("orchestration.billCycle")} {new Date(first.cycleStartMs).toISOString()} – {new Date(first.cycleEndMs).toISOString()}</p>
        {breakdown(first, settled, false)}
        {breakdown(first, held, true)}
      </li>)}
    </ul>
  </div>;
}

function BillingRow({ item }: { item: Charge }) {
  const t = useT();
  const original = (amount: string) => item.currency + " " + usd(amount);
  return <li className="space-y-1 break-all border-t border-[var(--border)] py-2">
    <div className="flex flex-wrap gap-2 font-medium">
      <span>{item.provider} · {item.accountAlias}</span>
      <span>{item.receiptId} · v{item.revision}</span>
      <span>{t(item.held ? "orchestration.billHeld" : "orchestration.billSettled")}</span>
    </div>
    <div>{t("orchestration.billCycle")} {new Date(item.cycleStartMs).toISOString()} – {new Date(item.cycleEndMs).toISOString()}
      {" · "}{t("orchestration.billMeter")} {new Date(item.meteredAtMs).toISOString()}</div>
    <div className="flex flex-wrap gap-2 tabular-nums">
      <span>{t("orchestration.billGross")} {original(item.grossNano)}</span>
      <span>{t("orchestration.billDiscount")} {original(item.discountNano)}</span>
      {item.coveredNano !== null && <span>{t("orchestration.billCovered")} ({item.planId}) {original(item.coveredNano)}</span>}
      <span>{t("orchestration.billNet")} {original(item.totalNano)}</span>
      <strong>{t("orchestration.billBudget")} USD {usd(item.budgetNano)}</strong>
      {item.ceiling && <span>{t("orchestration.billCeiling", { amount: usd(item.ceiling.totalNanoUsd) })}</span>}
    </div>
    {item.settlement && <div data-testid="usage-billing-conversion" className="space-y-1 tabular-nums">
      <div>{t("orchestration.billOriginalRate")} · {item.settlement.sourceDenominator} {item.currency}
        {" = "}{item.settlement.usdNumerator} USD · {new Date(item.settlement.effectiveAtMs).toISOString()}</div>
      <div>{t("orchestration.billGross")} USD {usd(item.settlement.grossNanoUsd)}
        {" · "}{t(item.settlement.grossRoundedUp ? "orchestration.billGrossRounded" : "orchestration.billGrossExact")}
        {" · "}{t(item.settlement.netRoundedUp ? "orchestration.billNetRounded" : "orchestration.billNetExact")}</div>
    </div>}
    {item.ceiling?.breached && <p role="alert">{t("orchestration.billBreach")}</p>}
  </li>;
}

// Mounted only for the current main window, profile and Vault epoch. Import
// unmounts the reader so a pending page cannot restore a superseded revision.
interface HistoryProps {
  generation: string;
  settlement: boolean;
  complete: boolean;
  extended: boolean;
  owned: () => boolean;
}

type Read =
  | { kind: "first"; cursor: null }
  | { kind: "next"; cursor: Cursor }
  | { kind: "previous"; cursor: Cursor | null; returnTo: Cursor }
  | { kind: "all"; cursor: Cursor; count: number };

type WindowResult = {
  generation: string;
  review: ReturnType<typeof reviewVersion>;
  end: Cursor;
  items: Charge[];
};

async function verifyWindow(value: WindowResult, generation: string, cursor: Cursor, count: number, limit: number, checks?: PageChecks) {
  if (!fields(value, 4) || value.generation !== generation || value.review !== reviewVersion(count)
    || !fields(value.end, 2) || value.end.offset !== cursor.offset || value.end.watermark !== cursor.watermark
    || !Array.isArray(value.items) || value.items.length !== count || count > limit
    || count <= cursor.offset || count > cursor.offset + PAGE_SIZE || !value.items.every((item) => readable(item, true))) {
    throw new Error("Invalid billing window");
  }
  const summary = subtotals(value.items);
  // Repeated receipt labels cannot identify a unique line. Retain the
  // existing warning, without publishing any amount.
  if (!summary) return { summary, count };
  const all = await fingerprints(value.items);
  for (let offset = 0; offset < count; offset += PAGE_SIZE) {
    const page = checks?.get(offset);
    const rows = all.slice(offset, offset + PAGE_SIZE);
    if (!page || page.slots !== rows.length || !containsInOrder(rows, page.rows)) throw new Error("Changed statement window");
  }
  return { summary, count };
}

export function FleetBillingHistory({ generation, settlement, complete, extended, owned }: HistoryProps) {
  const limit = extended && complete ? EXTENDED_ROWS : MAX_REVIEW_ROWS;
  const t = useT();
  const [loaded, setLoaded] = useState<{ page: Page; cursor: Cursor | null; checks?: PageChecks }>();
  const [totals, setTotals] = useState<Totals>();
  const page = loaded?.page;
  const position = loaded?.cursor;
  const count = complete && settlement && position && page && !page.next
    ? position.offset + page.items.length + page.unavailable : 0;
  const [state, setState] = useState<"idle" | "busy" | "loaded" | "failed">("idle");
  const pending = useRef<Read | null>(null);
  const restoreFocus = useRef(false);
  const first = useRef<HTMLButtonElement>(null);
  const next = useRef<HTMLButtonElement>(null);
  const previous = useRef<HTMLButtonElement>(null);
  const [paging, setPaging] = useState<Read["kind"]>();
  const [opened, setOpened] = useState(false);
  const busy = state === "busy";
  const active = useRef(false);
  useEffect(() => {
    active.current = true;
    return () => {
      active.current = false;
      pending.current = null;
    };
  }, []);

  useEffect(() => {
    if (!paging || paging === "first" || busy || document.activeElement !== document.body) return;
    const trigger = paging === "previous" ? previous : paging === "next" ? next : first;
    (trigger.current ?? first.current)?.focus();
  }, [paging, busy]);

  // The IPC is read-only and may still complete. Retire its right to
  // publish immediately, even when another read starts before it finishes.
  function dismiss() {
    pending.current = null;
    restoreFocus.current = true;
    setLoaded(undefined);
    setTotals(undefined);
    setState("idle");
    setOpened(false);
    setPaging(undefined);
  }

  useLayoutEffect(() => {
    if (state !== "idle" || !restoreFocus.current) return;
    restoreFocus.current = false;
    if (owned()) first.current?.focus();
  }, [state, owned]);

  function back(current: Cursor) {
    // Core rejects offset zero. Reread page one with a null cursor, then
    // require its continuation to lead to the page we just left.
    const offset = current.offset - PAGE_SIZE;
    const cursor = offset ? { watermark: current.watermark, offset } : null;
    void load({ kind: "previous", cursor, returnTo: current });
  }

  async function load(request: Read) {
    if (pending.current || !active.current || !owned()) return;
    pending.current = request;
    const current = () => active.current && pending.current === request && owned();
    setPaging(request.kind);
    setLoaded(undefined);
    setTotals(undefined);
    setState("busy");
    const { cursor } = request;
    try {
      if (request.kind === "all") {
        if (!complete || !settlement || request.count > limit) throw new Error("Invalid statement range");
        const result = await invoke<WindowResult>("orchestration_billing_history", {
          generation, cursor: request.cursor, review: reviewVersion(request.count),
        });
        if (!current()) return;
        // Keep only per-account summaries. Neither the full set of rows nor
        // any figures from previously visited pages survive this read.
        const totals = await verifyWindow(result, generation, request.cursor, request.count, limit, loaded?.checks);
        if (!current()) return;
        setTotals(totals);
      } else {
        const result = await invoke<Page>("orchestration_billing_history", {
          generation, cursor, ...(settlement ? { review: "settlementV1" } : {}),
        });
        if (!current()) return;
        if (!matches(result, generation, cursor, settlement)
          || (request.kind === "previous" && (result.next?.offset !== request.returnTo.offset
            || result.next.watermark !== request.returnTo.watermark))) {
          setState("failed");
          return;
        }
        const known: PageChecks | undefined = request.kind === "first" ? new Map() : loaded?.checks;
        const checks = complete && settlement ? await rememberPage(known, cursor?.offset ?? 0, result, limit) : undefined;
        if (!current()) return;
        setLoaded({ page: result, cursor, checks });
      }
      setOpened(true);
      setState("loaded");
    } catch {
      if (current()) setState("failed");
    } finally {
      if (pending.current === request) pending.current = null;
    }
  }

  return <div className="space-y-2" onKeyDown={(event) => {
    if ((!busy && !opened) || event.key !== "Escape" || event.defaultPrevented || event.repeat
      || event.nativeEvent.isComposing || event.keyCode === 229 || event.metaKey || event.altKey
      || event.ctrlKey || event.shiftKey) return;
    event.preventDefault();
    event.stopPropagation();
    dismiss();
  }}>
    <div className="flex flex-wrap items-center gap-2">
      <Button data-testid="usage-billing-history" ref={first} busy={busy && paging === "first"}
        disabled={busy} onClick={() => void load({ kind: "first", cursor: null })}>
        {t(opened || state === "failed" ? "orchestration.billRefresh" : "orchestration.billHistory")}
      </Button>
      {(position || (busy && paging === "previous")) && <Button ref={previous} busy={busy}
        data-testid="usage-billing-previous" onClick={() => position && back(position)}>
        {t("orchestration.billPrevious")}
      </Button>}
      {(page?.next || (busy && paging === "next")) && <Button ref={next} busy={busy} data-testid="usage-billing-next"
        onClick={() => page?.next && void load({ kind: "next", cursor: page.next })}>
        {t("orchestration.billNext")}
      </Button>}
      {((count > 0 && count <= limit && loaded?.checks) || (busy && paging === "all")) &&
        <Button busy={busy} data-testid="usage-billing-window"
          onClick={() => position && void load({ kind: "all", cursor: position, count })}>
          {busy ? t("orchestration.billLoading") : t("orchestration.billVerifyAll", { count })}
        </Button>}
      {(opened || busy) && <Button data-testid="usage-billing-hide" onClick={dismiss}>
        {t("orchestration.billHide")}
      </Button>}
      <span data-testid="usage-billing-history-status" role={state === "failed" ? "alert" : "status"}>
        {page && (position || page.next) && <>{t("orchestration.billPageNumber", {
          page: 1 + (position?.offset ?? 0) / PAGE_SIZE,
        })} · </>}
        {count > limit ? t("orchestration.billWindowLimit", { count: limit })
          : count > 0 && !loaded?.checks ? t("orchestration.billWindowRefresh")
          : t(state === "failed" ? "orchestration.billError" : state === "busy" ? "orchestration.billLoading"
          : page && !page.items.length && !page.unavailable ? "orchestration.billEmpty" : "orchestration.billHistoryHint")}
      </span>
    </div>
    {totals && <BillingSubtotals {...totals} />}
    {page && <div data-testid="usage-billing-page">
      {page.unavailable > 0 && <p>{t("orchestration.billUnavailable")} · {page.unavailable}</p>}
      {settlement && page.items.length > 0 && <BillingSubtotals summary={subtotals(page.items)} />}
      <ul>{page.items.map((item, index) => <BillingRow key={index} item={item} />)}</ul>
    </div>}
  </div>;
}
