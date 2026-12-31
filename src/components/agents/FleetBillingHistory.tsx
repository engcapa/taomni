import { billingProvider, type BillingProvider } from "../../lib/orchestration/billingProvider";
import { verifiesSettlement, type Settlement } from "../../lib/orchestration/billingSettlement";
import { billingCurrency, billingIdentifier } from "../../lib/orchestration/billingTerms";
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { validBilledCeiling, type BilledCeiling } from "../../lib/orchestration/chargeCeiling";
import { Button } from "../ui/Button";
import { usd, validNano } from "./budgetPeriod";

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
  const next = page.next;
  return count <= 12 && page.items.every((item) => readable(item, settlement)) && (next === null
    || (count === 12 && next && Object.keys(next).length === 2 && validNano(next.watermark) && next.watermark !== "0"
      && BigInt(next.watermark) <= 9223372036854775807n && next.offset <= 4294967295
      && (!cursor || cursor.watermark === next.watermark) && next.offset === (cursor?.offset ?? 0) + 12));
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
  owned: () => boolean;
}

export function FleetBillingHistory({ generation, settlement, owned }: HistoryProps) {
  const t = useT();
  const [page, setPage] = useState<Page>();
  const [state, setState] = useState<"idle" | "busy" | "loaded" | "failed">("idle");
  const pending = useRef(false);
  const first = useRef<HTMLButtonElement>(null);
  const next = useRef<HTMLButtonElement>(null);
  const [paging, setPaging] = useState(false);
  const [opened, setOpened] = useState(false);
  const busy = state === "busy";
  const active = useRef(false);
  useEffect(() => {
    active.current = true;
    return () => { active.current = false; };
  }, []);

  useEffect(() => {
    if (!paging || busy || document.activeElement !== document.body) return;
    (next.current ?? first.current)?.focus();
  }, [paging, busy]);

  async function load(cursor: Cursor | null) {
    if (pending.current || !active.current || !owned()) return;
    pending.current = true;
    setPaging(cursor !== null);
    setPage(undefined);
    setState("busy");
    try {
      const result = await invoke<Page>("orchestration_billing_history", {
        generation, cursor, ...(settlement ? { review: "settlementV1" } : {}),
      });
      if (!active.current || !owned()) return;
      if (!matches(result, generation, cursor, settlement)) {
        setState("failed");
        return;
      }
      setOpened(true);
      setPage(result);
      setState("loaded");
    } catch {
      if (active.current && owned()) setState("failed");
    } finally {
      pending.current = false;
    }
  }

  return <div className="space-y-2">
    <div className="flex flex-wrap items-center gap-2">
      <Button data-testid="usage-billing-history" ref={first} busy={busy && !paging} disabled={busy} onClick={() => void load(null)}>
        {t(opened || state === "failed" ? "orchestration.billRefresh" : "orchestration.billHistory")}
      </Button>
      {(page?.next || (busy && paging)) && <Button ref={next} busy={busy} data-testid="usage-billing-next"
        onClick={() => page?.next && void load(page.next)}>
        {t("orchestration.billNext")}
      </Button>}
      {opened && <Button data-testid="usage-billing-hide" onClick={() => {
        setPage(undefined);
        setState("idle");
        setOpened(false);
        setPaging(false);
        first.current?.focus();
      }} disabled={busy}>{t("orchestration.billHide")}</Button>}
      <span data-testid="usage-billing-history-status" role={state === "failed" ? "alert" : "status"}>
        {t(state === "failed" ? "orchestration.billError" : state === "busy" ? "orchestration.billLoading"
          : page && !page.items.length && !page.unavailable ? "orchestration.billEmpty" : "orchestration.billHistoryHint")}
      </span>
    </div>
    {page && <div data-testid="usage-billing-page">
      {page.unavailable > 0 && <p>{t("orchestration.billUnavailable")} · {page.unavailable}</p>}
      <ul>{page.items.map((item, index) => <BillingRow key={index} item={item} />)}</ul>
    </div>}
  </div>;
}
