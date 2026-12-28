import { useEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { orchestrationRequest } from "../../lib/orchestration/ipc";
import { Button } from "../ui/Button";

type Receipt = { receiptId: string; revision: number; dispatchId: string; totalNano: string; held: boolean };

// Shape and response correlation only. Only Core authenticates the issuer,
// validates the account and reconciles a charge with its reservation.
function expectedReceipt(input: string): Omit<Receipt, "held"> | undefined {
  if (new TextEncoder().encode(input).length > 16384) return;
  try {
    const outer = JSON.parse(input);
    if (Object.keys(outer).length !== 2 || typeof outer.payload !== "string"
      || typeof outer.signatureHex !== "string" || !/^[a-fA-F0-9]{128}$/.test(outer.signatureHex)) return;
    const { receiptId, revision, dispatchId, totalNano } = JSON.parse(outer.payload);
    if (![receiptId, dispatchId].every((s) => typeof s === "string" && /^[a-zA-Z0-9._:-]{1,128}$/.test(s))
      || !Number.isSafeInteger(revision) || revision < 1 || typeof totalNano !== "string"
      || !/^(0|[1-9]\d{0,38})$/.test(totalNano)) return;
    return { receiptId, revision, dispatchId, totalNano };
  } catch {
    return;
  }
}

export function FleetBillingImport() {
  const t = useT();
  const [statement, setStatement] = useState("");
  const [state, setState] = useState<"idle" | "pending" | "failed" | "held" | "settled">("idle");
  const active = useRef(false);
  const pending = useRef(false);
  const expected = expectedReceipt(statement);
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
    try {
      const { ok, result } = await orchestrationRequest<Receipt>("usage.billing_import", { statement });
      if (!active.current) return;
      if (!ok || typeof result?.held !== "boolean" || result.receiptId !== expected.receiptId
        || result.revision !== expected.revision || result.dispatchId !== expected.dispatchId
        || result.totalNano !== expected.totalNano) {
        setState("failed");
        return;
      }
      setStatement("");
      setState(result.held ? "held" : "settled");
    } catch {
      if (active.current) setState("failed");
    } finally {
      pending.current = false;
    }
  }
  return <div className="space-y-1 text-xs">
    <div className="flex flex-wrap items-end gap-2">
      <label className="min-w-0 flex-1">{t("orchestration.billingStatement")}
        <input className="taomni-input w-full" data-testid="usage-billing-statement"
          aria-invalid={invalid} aria-describedby="usage-bill-note" spellCheck={false} autoComplete="off"
          disabled={busy} value={statement}
          onChange={(e) => { setStatement(e.target.value); setState("idle"); }}
          onKeyDown={(e) => {
            if (e.nativeEvent.isComposing || e.keyCode === 229) return;
            if (e.key === "Enter" && !e.repeat) { e.preventDefault(); void submit(); }
            if (e.key === "Escape" && statement) { e.stopPropagation(); setStatement(""); setState("idle"); }
          }} />
      </label>
      <Button data-testid="usage-billing-import" disabled={busy || !expected}
        onClick={() => void submit()}>{t("orchestration.billingImport")}</Button>
    </div>
    <p id="usage-bill-note" data-testid="usage-billing-status" role={invalid ? "alert" : "status"}>
      {t(state === "failed" ? "orchestration.billingFailed" : invalid ? "orchestration.billingInvalid"
        : busy ? "orchestration.billingPending" : state === "held" ? "orchestration.billingHeld"
        : state === "settled" ? "orchestration.billingSettled" : "orchestration.billingHint")}
    </p>
  </div>;
}
