import { billingCurrency, billingIdentifier } from "../../lib/orchestration/billingTerms";
import { checkedExchange } from "../../lib/orchestration/billingSettlement";
import { fields } from "../../lib/orchestration/workerOperation";
import { useVaultStore } from "../../stores/vaultStore";
import { useUsageOwner } from "./useUsageOwner";
import { FleetBillingInbox } from "./FleetBillingInbox";
import { FleetBillingBatch } from "./FleetBillingBatch";
import { useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { orchestrationRequest } from "../../lib/orchestration/ipc";
import { singleResult } from "../../lib/orchestration/singleResult";
import { validBilledCeiling, type BilledCeiling } from "../../lib/orchestration/chargeCeiling";
import { Button } from "../ui/Button";
import { FleetBillingHistory } from "./FleetBillingHistory";
import { validNano } from "./budgetPeriod";

type Receipt = { receiptId: string; revision: number; dispatchId: string; totalNano: string; currency?: string; budgetNano?: string; held: boolean; ceiling?: BilledCeiling | null };

// The previous USD-only contract omitted currency and budgetNano together.
// Reject an unexpected statement, private provider reference or continuation
// even when the display amount and receipt ID would otherwise match.
const receiptKeys = new Set(["receiptId", "dispatchId", "revision", "currency", "budgetNano", "totalNano", "held", "ceiling"]);
function receiptFields(value: Receipt) {
  return Object.keys(value).every((key) => receiptKeys.has(key))
    && Object.hasOwn(value, "currency") === Object.hasOwn(value, "budgetNano")
    && (!Object.hasOwn(value, "currency") || billingCurrency(value.currency));
}

type ForeignCharge = Parameters<typeof checkedExchange>[0] & {
  discountNano: string;
  subscription?: { planId: string; coveredNano: string } | null;
  cycleEndMs: number;
  issuedAtMs: number;
};

// Reconcile in the original currency. Converting the discount or credit
// separately would introduce additional rounding. Keep the quote private.
function foreignBudget(charge: ForeignCharge) {
  const { cycleStartMs, cycleEndMs, meteredAtMs, issuedAtMs, subscription, discountNano } = charge;
  if (![cycleStartMs, cycleEndMs, meteredAtMs, issuedAtMs].every(Number.isSafeInteger)
    || cycleStartMs < 0 || cycleStartMs > meteredAtMs || meteredAtMs >= cycleEndMs
    || issuedAtMs < meteredAtMs || issuedAtMs > Date.now() || !validNano(discountNano)
    || (subscription != null && (!fields(subscription, 2) || !billingIdentifier(subscription.planId)
      || !validNano(subscription.coveredNano))) || !checkedExchange(charge)) return;
  const net = BigInt(charge.grossNano) - BigInt(discountNano) - BigInt(subscription?.coveredNano ?? "0");
  if (net === BigInt(charge.totalNano)) return charge.usdSettlement?.totalNano;
}

// Only Core authenticates the issuer, validates the account and reconciles
// a charge with its reservation. Send the original statement unchanged.
function expectedReceipt(input: string): Omit<Receipt, "held"> | "unsupported" | "conversion" | undefined {
  if (new TextEncoder().encode(input).length > 16384) return;
  try {
    const outer = JSON.parse(input);
    if (Object.keys(outer).length !== 2 || typeof outer.payload !== "string"
      || typeof outer.signatureHex !== "string" || !/^[a-fA-F0-9]{128}$/.test(outer.signatureHex)) return;
    const charge = JSON.parse(outer.payload);
    const { receiptId, revision, dispatchId, totalNano, currency = "USD", usdSettlement } = charge;
    if (typeof currency === "string" && /^[A-Z]{3}$/.test(currency) && !billingCurrency(currency)) return "unsupported";
    if (!billingIdentifier(receiptId) || !billingIdentifier(dispatchId)
      || !Number.isSafeInteger(revision) || revision < 1 || !validNano(totalNano)
      || !billingCurrency(currency)) return;
    if (currency === "USD" && usdSettlement != null) return;
    const budgetNano = currency === "USD" ? totalNano : foreignBudget(charge);
    if (budgetNano === undefined) return "conversion";
    return { receiptId, revision, dispatchId, totalNano, currency, budgetNano };
  } catch {
    return;
  }
}

type Panel = "batch" | "inbox" | undefined;

export function FleetBillingImport({ generation }: { generation: string }) {
  const epoch = useVaultStore((s) => s.securityEpoch);
  const owner = useUsageOwner(generation, epoch);
  const [panel, setPanel] = useState<Panel>();
  useLayoutEffect(() => {
    if (!owner.key) setPanel(undefined);
  }, [owner.key]);
  // A subscription replacement can retain the selected tool, but never its
  // pasted text, selected source, approval, delivery or historical page.
  return owner.key ? <BillingPanel key={owner.key} generation={generation} epoch={epoch}
    owned={owner.current} panel={panel} setPanel={setPanel} /> : null;
}

interface PanelProps {
  generation: string;
  epoch: number;
  owned: () => boolean;
  panel: Panel;
  setPanel: (value: Panel) => void;
}

function BillingPanel({ generation, epoch, owned, panel, setPanel }: PanelProps) {
  const t = useT();
  const history = useUsageOwner(generation, epoch, "billing.settlement");
  const all = useUsageOwner(generation, epoch, "billing.settlementWindow");
  const extended = useUsageOwner(generation, epoch, "billing.settlementExtended");
  const inbox = useUsageOwner(generation, epoch, "billing.inbox");
  const inboxEnabled = !!inbox.key;
  const startBatch = useRef<HTMLButtonElement>(null);
  const startInbox = useRef<HTMLButtonElement>(null);
  const returning = useRef<typeof panel>(undefined);
  useLayoutEffect(() => {
    if (panel === "inbox" && !inboxEnabled) setPanel(undefined);
    if (!panel && returning.current) {
      (returning.current === "inbox" ? startInbox : startBatch).current?.focus();
      returning.current = undefined;
    }
  }, [panel, inboxEnabled]);
  function close() {
    returning.current = panel;
    setPanel(undefined);
  }
  const [statement, setStatement] = useState("");
  const [state, setState] = useState<"idle" | "pending" | "failed" | "held" | "settled">("idle");
  const [breach, setBreach] = useState(false);
  const active = useRef(false);
  const pending = useRef(false);
  const parsed = expectedReceipt(statement);
  const expected = typeof parsed === "object" ? parsed : undefined;
  const busy = state === "pending";
  const invalid = (!!statement && !expected) || state === "failed";
  useLayoutEffect(() => {
    active.current = true;
    return () => { active.current = false; };
  }, []);
  async function submit() {
    if (!expected || pending.current || !active.current || !owned() || panel) return;
    pending.current = true;
    setState("pending");
    setBreach(false);
    try {
      const id = crypto.randomUUID();
      const reply = await orchestrationRequest<Receipt>("usage.billing_import", { statement }, id);
      const result = reply.result;
      if (!active.current || !owned()) return;
      if (!singleResult(reply, id)
        || typeof result?.held !== "boolean" || !receiptFields(result) || result.receiptId !== expected.receiptId
        || result.revision !== expected.revision || result.dispatchId !== expected.dispatchId
        || result.totalNano !== expected.totalNano || !validBilledCeiling(result.ceiling, result.budgetNano)
        || !((result.currency === expected.currency && result.budgetNano === expected.budgetNano)
          || (expected.currency === "USD" && result.currency === undefined && result.budgetNano === undefined))) {
        setState("failed");
        return;
      }
      setBreach(result.ceiling?.breached === true);
      setStatement("");
      setState(result.held ? "held" : "settled");
    } catch {
      if (active.current && owned()) setState("failed");
    } finally {
      pending.current = false;
    }
  }
  if (panel === "batch") return <FleetBillingBatch generation={generation} owned={owned} onClose={close} />;
  if (panel === "inbox" && inboxEnabled) return <FleetBillingInbox key={inbox.key} generation={generation}
    owned={inbox.current} onClose={close} />;
  return <div className="space-y-1 text-xs">
    <div className="flex flex-wrap items-end gap-2">
      <label className="min-w-0 flex-1">{t("orchestration.billingStatement")}
        <input className="taomni-input w-full" data-testid="usage-billing-statement"
          aria-invalid={invalid} aria-describedby="usage-bill-note" spellCheck={false} autoComplete="off"
          disabled={busy} value={statement}
          onChange={(e) => { setBreach(false); setStatement(e.target.value); setState("idle"); }}
          onKeyDown={(e) => {
            if (e.defaultPrevented || e.nativeEvent.isComposing || e.keyCode === 229 || e.repeat
              || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return;
            if (e.key === "Enter") { e.preventDefault(); void submit(); }
            if (e.key === "Escape" && statement) { e.stopPropagation(); setStatement(""); setState("idle"); }
          }} />
      </label>
      <Button data-testid="usage-billing-import" busy={busy} disabled={!expected}
        onClick={() => void submit()}>{t("orchestration.billingImport")}</Button>
    </div>
    <p id="usage-bill-note" data-testid="usage-billing-status" role={invalid ? "alert" : "status"}>
      {t(state === "failed" ? "orchestration.billingFailed"
        : parsed === "unsupported" ? "orchestration.billingUnsupported"
        : parsed === "conversion" ? "orchestration.billingConversionInvalid" : invalid ? "orchestration.billingInvalid"
        : busy ? "orchestration.billingPending" : state === "held" ? "orchestration.billingHeld"
        : state === "settled" ? "orchestration.billingSettled" : "orchestration.billingHint")}
    </p>
    {breach && <p role="alert">{t("orchestration.billBreach")}</p>}
    <Button ref={startBatch} data-testid="usage-batch-open" disabled={busy || !!statement}
      onClick={() => { if (owned()) { setState("idle"); setBreach(false); setPanel("batch"); } }}>
      {t("orchestration.batchOpen")}
    </Button>
    {inboxEnabled && <Button ref={startInbox} data-testid="usage-inbox-open" disabled={busy || !!statement}
      onClick={() => { if (inbox.current()) { setState("idle"); setBreach(false); setPanel("inbox"); } }}>
      {t("orchestration.inboxOpen")}
    </Button>}
    {!!statement && <p>{t("orchestration.batchClear")}</p>}
    {!busy && <FleetBillingHistory key={JSON.stringify([history.key, all.key, extended.key])} generation={generation}
      settlement={!!history.key} complete={!!all.key} extended={!!extended.key}
      owned={extended.key ? extended.current : all.key ? all.current : history.key ? history.current : owned} />}
  </div>;
}
