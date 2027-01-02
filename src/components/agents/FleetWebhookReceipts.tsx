import { useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { orchestrationRequest } from "../../lib/orchestration/ipc";
import { webhookSummary, type WebhookSummary, type WebhookTarget } from "../../lib/orchestration/webhookReceipts";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

function owner(generation: string) {
  const state = useOrchestrationStore.getState();
  const vault = useVaultStore.getState();
  if (!state.connected || !state.subscriptionId || state.generation !== generation || state.loading || state.error
    || state.windowLabel !== "main" || vault.transitionPending || vault.requiresUnlock
    || (vault.state !== "empty" && vault.state !== "unlocked") || document.hidden) return;
  return JSON.stringify([generation, state.subscriptionId, vault.securityEpoch, vault.state]);
}

function ReceiptCounts({ snapshot }: { snapshot: WebhookSummary }) {
  const t = useT();
  const { total, counts } = snapshot;
  return <section data-testid="fleet-webhook-receipts-result" className="space-y-1">
    <p className="font-medium">{t("orchestration.webhookSnapshot", {
      total, time: new Date(snapshot.checkedAtMs).toISOString(),
    })}</p>
    {!total ? <p>{t("orchestration.webhookNoRecords")}</p> : <>
      <ul className="grid gap-1 sm:grid-cols-2">
        <li>{t("orchestration.webhookCredentials", { count: counts.blockedCredentials })}</li>
        <li>{t("orchestration.webhookBudget", { count: counts.blockedBudget })}</li>
        <li>{t("orchestration.webhookOverlap", { count: counts.skippedOverlap })}</li>
        <li>{t("orchestration.webhookExpired", { count: counts.expired })}</li>
        <li>{t("orchestration.webhookFired", { count: counts.fired })}</li>
        <li>{t("orchestration.webhookUnverified", { count: counts.unverified })}</li>
      </ul>
      {(counts.blockedCredentials > 0 || counts.blockedBudget > 0) && <p>{t("orchestration.webhookNext")}</p>}
      {counts.unverified > 0 && <p>{t("orchestration.webhookUnknown")}</p>}
      <p>{t("orchestration.webhookHistory")}</p>
    </>}
  </section>;
}

type Review = { state: "idle" | "pending" | "unavailable" } | { state: "done"; value: WebhookSummary };

export function FleetWebhookReceipts({ target }: { target: WebhookTarget }) {
  const t = useT();
  const [review, setReview] = useState<Review>({ state: "idle" });
  const request = useRef<string | undefined>(undefined);
  const { generation } = target;

  useLayoutEffect(() => {
    // React can batch a lock followed by an unlock, or a transient loss of
    // the subscription. Retire the in-flight request on the first change.
    let previous = owner(generation);
    const change = () => {
      const next = owner(generation);
      if (next === previous) return;
      previous = next;
      request.current = undefined;
      setReview({ state: "idle" });
    };
    const releaseFleet = useOrchestrationStore.subscribe(change);
    const releaseVault = useVaultStore.subscribe(change);
    document.addEventListener("visibilitychange", change);
    return () => {
      request.current = undefined;
      releaseFleet();
      releaseVault();
      document.removeEventListener("visibilitychange", change);
    };
  }, [generation]);

  const read = async () => {
    const before = owner(generation);
    if (!before || request.current) return;
    const id = "webhook-receipts-" + crypto.randomUUID();
    request.current = id;
    setReview({ state: "pending" });
    const reply = await orchestrationRequest<unknown>("trigger.list", { webhookReceipts: target }, id).catch(() => undefined);
    if (request.current !== id) return;
    request.current = undefined;
    if (owner(generation) !== before) return setReview({ state: "idle" });
    const value = reply && webhookSummary(reply, id, target);
    setReview(value ? { state: "done", value } : { state: "unavailable" });
  };
  const available = !!owner(generation);
  return <div className="space-y-2">
    <p>{t("orchestration.webhookScope")}</p>
    <Button data-testid="fleet-webhook-receipts-read" disabled={!available}
      aria-disabled={review.state === "pending" || !available} onClick={() => void read()}>
      {t("orchestration.webhookReview")}
    </Button>
    <div role="status" aria-live="polite" aria-atomic="true">
      {available && review.state === "pending" && t("orchestration.webhookChecking")}
      {available && review.state === "done" && <ReceiptCounts snapshot={review.value} />}
    </div>
    {available && review.state === "unavailable" && <p role="alert">{t("orchestration.webhookUnavailable")}</p>}
  </div>;
}
