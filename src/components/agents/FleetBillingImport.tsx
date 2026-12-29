import { billingCurrency, billingIdentifier } from "../../lib/orchestration/billingTerms";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { FleetBillingInbox } from "./FleetBillingInbox";
import { FleetBillingBatch } from "./FleetBillingBatch";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { orchestrationRequest } from "../../lib/orchestration/ipc";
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

// Shape and response correlation only. Only Core authenticates the issuer,
// validates the account and reconciles a charge with its reservation.
function expectedReceipt(input: string): Omit<Receipt, "held"> | "unsupported" | undefined {
  if (new TextEncoder().encode(input).length > 16384) return;
  try {
    const outer = JSON.parse(input);
    if (Object.keys(outer).length !== 2 || typeof outer.payload !== "string"
      || typeof outer.signatureHex !== "string" || !/^[a-fA-F0-9]{128}$/.test(outer.signatureHex)) return;
    const { receiptId, revision, dispatchId, totalNano, currency = "USD", usdSettlement } = JSON.parse(outer.payload);
    if (typeof currency === "string" && /^[A-Z]{3}$/.test(currency) && !billingCurrency(currency)) return "unsupported";
    if (!billingIdentifier(receiptId) || !billingIdentifier(dispatchId)
      || !Number.isSafeInteger(revision) || revision < 1 || !validNano(totalNano)
      || !billingCurrency(currency)) return;
    const budgetNano = currency === "USD" ? totalNano : usdSettlement?.totalNano;
    if (!validNano(budgetNano) || (currency === "USD" && usdSettlement != null)) return;
    return { receiptId, revision, dispatchId, totalNano, currency, budgetNano };
  } catch {
    return;
  }
}

export function FleetBillingImport({ generation }: { generation: string }) {
  const t = useT();
  const settlement = useOrchestrationStore((s) => s.capabilities.includes("billing.settlement"));
  const subscription = useOrchestrationStore((s) => s.subscriptionId);
  const inboxEnabled = useOrchestrationStore((s) => s.capabilities.includes("billing.inbox"));
  const [panel, setPanel] = useState<"batch" | "inbox">();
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
  const expected = parsed === "unsupported" ? undefined : parsed;
  const busy = state === "pending";
  const invalid = (!!statement && !expected) || state === "failed";
  useEffect(() => {
    active.current = true;
    return () => { active.current = false; };
  }, []);
  async function submit() {
    if (!expected || pending.current) return;
    pending.current = true;
    setState("pending");
    setBreach(false);
    try {
      const id = crypto.randomUUID();
      const reply = await orchestrationRequest<Receipt>("usage.billing_import", { statement }, id);
      const result = reply.result;
      if (!active.current) return;
      if (reply.ok !== true || reply.requestId !== id || reply.error !== undefined || reply.next !== undefined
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
      if (active.current) setState("failed");
    } finally {
      pending.current = false;
    }
  }
  if (panel === "batch") return <FleetBillingBatch generation={generation} onClose={close} />;
  if (panel === "inbox" && inboxEnabled) return <FleetBillingInbox key={JSON.stringify(subscription)} generation={generation} onClose={close} />;
  return <div className="space-y-1 text-xs">
    <div className="flex flex-wrap items-end gap-2">
      <label className="min-w-0 flex-1">{t("orchestration.billingStatement")}
        <input className="taomni-input w-full" data-testid="usage-billing-statement"
          aria-invalid={invalid} aria-describedby="usage-bill-note" spellCheck={false} autoComplete="off"
          disabled={busy} value={statement}
          onChange={(e) => { setBreach(false); setStatement(e.target.value); setState("idle"); }}
          onKeyDown={(e) => {
            if (e.nativeEvent.isComposing || e.keyCode === 229) return;
            if (e.key === "Enter" && !e.repeat) { e.preventDefault(); void submit(); }
            if (e.key === "Escape" && statement) { e.stopPropagation(); setStatement(""); setState("idle"); }
          }} />
      </label>
      <Button data-testid="usage-billing-import" busy={busy} disabled={!expected}
        onClick={() => void submit()}>{t("orchestration.billingImport")}</Button>
    </div>
    <p id="usage-bill-note" data-testid="usage-billing-status" role={invalid ? "alert" : "status"}>
      {t(state === "failed" ? "orchestration.billingFailed"
        : parsed === "unsupported" ? "orchestration.billingUnsupported" : invalid ? "orchestration.billingInvalid"
        : busy ? "orchestration.billingPending" : state === "held" ? "orchestration.billingHeld"
        : state === "settled" ? "orchestration.billingSettled" : "orchestration.billingHint")}
    </p>
    {breach && <p role="alert">{t("orchestration.billBreach")}</p>}
    <Button ref={startBatch} data-testid="usage-batch-open" disabled={busy || !!statement}
      onClick={() => { setState("idle"); setBreach(false); setPanel("batch"); }}>
      {t("orchestration.batchOpen")}
    </Button>
    {inboxEnabled && <Button ref={startInbox} data-testid="usage-inbox-open" disabled={busy || !!statement}
      onClick={() => { setState("idle"); setBreach(false); setPanel("inbox"); }}>
      {t("orchestration.inboxOpen")}
    </Button>}
    {!!statement && <p>{t("orchestration.batchClear")}</p>}
    {!busy && <FleetBillingHistory key={settlement ? "settlement" : "legacy"} generation={generation} settlement={settlement} />}
  </div>;
}
