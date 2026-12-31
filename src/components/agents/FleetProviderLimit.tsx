import { useT } from "../../lib/i18n";
import type { ProviderLimit } from "../../lib/orchestration/providerLimit";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";

interface Props {
  limit: ProviderLimit;
  busy: boolean;
  onDecision?: (allow: boolean) => void;
}

export function FleetProviderLimit({ limit, busy, onDecision }: Props) {
  const t = useT();
  const elapsed = useDeadline(limit.phase === "armed" ? limit.expiresAtMs
    : limit.phase === "waiting" ? limit.retryAtMs ?? limit.observedAtMs : null);
  const waiting = limit.phase === "waiting";
  const armed = limit.phase === "armed";
  const reason = limit.phase === "reading" || (limit.outage && limit.cause === "unknown") ? "" : t(limit.cause === "resourceQuota" ? "orchestration.limitGoogleQuota"
    : limit.cause === "quota" ? "orchestration.limitQuota"
    : limit.cause === "rate" ? "orchestration.limitRate" : "orchestration.limitUnknown");
  const info = elapsed ? t("orchestration.limitRefresh")
    : limit.phase === "reading" ? t("orchestration.limitGoogleReading")
    : waiting ? t("orchestration.limitWait", { time: new Date(limit.retryAtMs ?? limit.observedAtMs).toLocaleString() })
    : armed && limit.expiresAtMs ? t("orchestration.limitArmed", { time: new Date(limit.expiresAtMs).toLocaleString() })
    : t(limit.phase === "checking" ? "orchestration.limitChecking" : "orchestration.limitReview");
  return <div className="space-y-1 rounded border border-[var(--taomni-warning-border)] bg-[var(--taomni-warning-bg)] p-2">
    <div role="status" data-testid={onDecision ? "fleet-limit-current" : "fleet-limit-choice"}>
      <p className="font-medium">{t("orchestration.limitTitle")}</p>
      <p>{reason} {t("orchestration.limitSource", {
        source: limit.source === "messages" ? "Claude Messages"
          : limit.source === "chatCompletions" ? "DeepSeek Chat Completions"
          : limit.source === "generateContent" ? t("orchestration.geminiLimitMethods") : "OpenAI Responses",
        time: new Date(limit.observedAtMs).toLocaleString(),
      })}</p>
      {limit.outage && <p>{t("orchestration.limitUnavailable", {
        status: String(limit.outage.status), time: new Date(limit.outage.seenAtMs).toLocaleString(),
      })}</p>}
      <p>{info}</p>
    </div>
    {onDecision && !elapsed && (armed || limit.phase === "review") && (
      <Button busy={busy} data-testid={armed ? "fleet-limit-withdraw" : "fleet-limit-arm"}
        onClick={() => onDecision(!armed)}>
        {t(armed ? "orchestration.limitCancel" : "orchestration.limitAllow")}
      </Button>
    )}
  </div>;
}
