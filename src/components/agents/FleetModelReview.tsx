import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import {
  accepted, canReviewModel, streamUpdate, validModelRoute, validReport,
  type ModelReport, type ModelRoute, type ModelTarget,
} from "../../lib/orchestration/modelReview";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { AcpProxyFields } from "../settings/AcpProxyFields";
import { Button } from "../ui/Button";
import { usd } from "./budgetPeriod";
import { useDeadline } from "./FleetApproval";

const command = "orchestration_model_review";
const exerciseText = "review-qa-sample";
const states = {
  idle: "orchestration.modelIdle",
  confirmed: "orchestration.modelComplete",
  dispatched: "orchestration.modelIssued",
  unknown: "orchestration.modelUnknown",
  failed: "orchestration.modelFailed",
  sending: "orchestration.modelSending",
  cancelled: "orchestration.modelCancelled",
  invalid: "orchestration.modelInvalid",
} as const;

export function FleetModelReview(target: ModelTarget) {
  const epoch = useVaultStore((s) => s.securityEpoch);
  const locked = useVaultStore((s) => s.state === "locked" || s.requiresUnlock || s.transitionPending);
  const enabled = useOrchestrationStore((s) => s.connected && s.windowLabel === "main"
    && s.generation === target.generation && canReviewModel(target.agentId, s.capabilities));
  if (locked || !enabled) return null;
  return <Review key={JSON.stringify([target.generation, target.taskId, target.dispatchId, target.agentId, epoch])}
    {...target} epoch={epoch} />;
}

function Review({ epoch, ...target }: ModelTarget & { epoch: number }) {
  const t = useT();
  const [report, setReport] = useState<ModelReport>();
  const [result, setResult] = useState<"invalid" | "cancelled">();
  const [route, setRoute] = useState<ModelRoute>({ mode: "settings" });
  const [hasKey, setHasKey] = useState(false);
  const [staleStream, setStaleStream] = useState(false);
  const [busy, setBusy] = useState(false);
  const secret = useRef<HTMLInputElement>(null);
  const read = useRef<HTMLButtonElement>(null);
  const pending = useRef(false);
  const mounted = useRef(false);
  const request = { generation: target.generation, dispatchId: target.dispatchId };
  const ticket = report?.status === "pending" || report?.status === "sending" ? report : undefined;
  const cap = ticket?.ceiling;
  const pricing = cap ? t("orchestration.chargeCap", { per: usd(cap.requestNanoUsd), count: cap.requests,
    total: usd(cap.totalNanoUsd) }) : t("orchestration.chargeUnbounded");
  const preview = ticket?.status === "pending" ? ticket : undefined;
  const exercise = preview?.previewOnly && preview.exercise;
  const expired = useDeadline(preview?.expiresAtMs);
  const status = result ?? (report && report.status !== "pending" ? report.status : undefined);
  const live = () => {
    const vault = useVaultStore.getState();
    const fleet = useOrchestrationStore.getState();
    return mounted.current && !vault.transitionPending && vault.state !== "locked" && !vault.requiresUnlock
      && vault.securityEpoch === epoch && fleet.connected && fleet.generation === target.generation
      && fleet.windowLabel === "main" && canReviewModel(target.agentId, fleet.capabilities)
      && fleet.tasks.some((task) => task.id === target.taskId && task.agentId === target.agentId
        && task.activeDispatchId === target.dispatchId
        && task.dispatchState === "active" && task.requestedScope?.includes("model.request"));
  };

  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  useEffect(() => {
    if ((status || expired) && document.activeElement === document.body) read.current?.focus({ preventScroll: true });
  }, [status, expired]);

  useEffect(() => {
    if (report?.status !== "sending" || !report.responseStream || result || busy || staleStream) return;
    let closed = false;
    const timer = window.setTimeout(async () => {
      if (closed || !live() || pending.current) return;
      try {
        const next = await invoke<ModelReport>(command, { request });
        if (closed || !live() || pending.current) return;
        if (streamUpdate(report, next, target)) setReport(next);
        else setStaleStream(true);
      } catch {
        if (!closed && live() && !pending.current) setStaleStream(true);
      }
    }, 1000);
    return () => { closed = true; window.clearTimeout(timer); };
  }, [report, busy, result, staleStream]);

  function clear() {
    setStaleStream(false);
    if (secret.current) secret.current.value = "";
    setHasKey(false);
    setReport(undefined);
    setResult(undefined);
  }

  async function refresh() {
    if (pending.current || !live()) return;
    pending.current = true;
    setBusy(true);
    clear();
    try {
      const reply = await invoke<ModelReport>(command, { request });
      if (!live()) return;
      if (!validReport(reply, target)) throw new Error();
      setReport(reply);
      if (reply.status === "pending") setRoute(reply.route);
    } catch {
      if (live()) setResult("invalid");
    } finally {
      pending.current = false;
      if (mounted.current) setBusy(false);
    }
  }

  async function decide(allow: boolean) {
    if (pending.current || !ticket || !live()) return;
    if (allow && (!preview || expired || (preview.previewOnly && !exercise) || !validModelRoute(route) || !hasKey)) return;
    pending.current = true;
    try {
      if (allow && preview) {
        const via = route.mode === "custom" ? route.url
          : t(route.mode === "settings" ? "orchestration.usageProxySettings" : "orchestration.usageProxyDirect");
        const confirmed = await confirmAppDialog({
          title: t("orchestration.modelSend"),
          message: (ticket.responseStream ? t("orchestration.streamReview") + "\n" : "")
            + (ticket.availabilityCheck ? t("orchestration.limitTrial") + "\n" : "") + t("orchestration.modelConsent", {
            model: ticket.model, endpoint: ticket.endpoint, account: ticket.accountAlias, via,
            pricing, bytes: new TextEncoder().encode(preview.body).length,
          }),
          confirmLabel: t("orchestration.modelSend"),
          danger: true,
        });
        if (!confirmed || !live()) return;
        if (!secret.current?.value || Date.now() >= ticket.expiresAtMs) return;
        if (exercise && secret.current.value !== exerciseText) return;
      }
      const answer = { operationId: ticket.operationId, review: ticket.review, allow };
      setBusy(true);
      const sending = invoke(command, { request: { ...request,
        // Exercise mode never reads a credential into IPC. The extra field also
        // makes this an invalid native command even outside the browser stub.
        answer: !allow ? answer : exercise ? { ...answer, route, exercise: true }
          : { ...answer, route, key: secret.current?.value },
      } });
      clear();
      const reply = await sending;
      if (!live()) return;
      if (!accepted(reply, ticket, allow)) throw new Error();
      if (allow) {
        setReport({ status: "sending", ...request, taskId: target.taskId, operationId: ticket.operationId,
          provider: ticket.provider, review: ticket.review, model: ticket.model, endpoint: ticket.endpoint, accountAlias: ticket.accountAlias,
          responseStream: ticket.responseStream, verifiedBytes: ticket.verifiedBytes,
          availabilityCheck: ticket.availabilityCheck, ceiling: ticket.ceiling, expiresAtMs: ticket.expiresAtMs });
      } else setResult("cancelled");
    } catch {
      if (live()) { clear(); setResult("invalid"); }
    } finally {
      pending.current = false;
      if (mounted.current) setBusy(false);
    }
  }

  return <fieldset data-testid="fleet-model-review" disabled={busy}
    className="min-w-0 space-y-2 rounded border border-[var(--taomni-card-border)] p-3 text-xs">
    <legend className="font-medium">{t("orchestration.modelTitle")}</legend>
    <p>{t("orchestration.modelHelp")}</p>
    {target.agentId === "Codex" && <p>{t("orchestration.modelResponses")}</p>}
    <Button ref={read} data-testid="fleet-model-read" busy={busy} onClick={() => void refresh()}>
      {t("orchestration.modelRefresh")}
    </Button>
    {status && <p role={status === "invalid" || status === "unknown" ? "alert" : "status"}
      data-testid="fleet-model-status">{t(states[status])}</p>}
    {expired && <p role="alert">{t("orchestration.modelExpired")}</p>}
    {ticket && !expired && <>
      <p className="break-all" data-testid="fleet-model-target">
        {ticket.model} · {ticket.accountAlias} · {ticket.endpoint} · {pricing}
      </p>
      {ticket.responseStream && <p role="status" data-testid="fleet-model-progress">{preview
        ? t("orchestration.streamReview") : t("orchestration.streamProgress", { bytes: ticket.verifiedBytes ?? 0 })}</p>}
      {staleStream && <p role="alert" data-testid="fleet-model-stale">{t("orchestration.streamStale")}</p>}
      {ticket.availabilityCheck && <p role="status" data-testid="fleet-model-availability">{t("orchestration.limitTrial")}</p>}
      {preview && <>
        <p>{t("orchestration.modelExpiry", { time: new Date(preview.expiresAtMs).toLocaleTimeString() })}</p>
        {preview.beta && <p className="break-all">anthropic-beta · {preview.beta}</p>}
        <pre data-testid="fleet-model-body" tabIndex={0} dir="ltr" aria-label={t("orchestration.modelBody")}
          className="max-h-60 overflow-auto whitespace-pre-wrap break-all rounded bg-[var(--taomni-bg)] p-2 font-mono">
          {preview.body}
        </pre>
        {preview.previewOnly && !exercise ? <p>{t("orchestration.modelPreview")}</p> : <>
          <p>{t("orchestration.modelProxy")}</p>
          <AcpProxyFields includeSession={false} testIdPrefix="fleet-model-route"
            mode={route.mode === "settings" ? "app" : route.mode === "custom" ? "manual" : "direct"}
            proxyUrl={route.mode === "custom" ? route.url : ""}
            onChange={(patch) => {
              if (patch.proxy_mode === "app") setRoute({ mode: "settings" });
              else if (patch.proxy_mode === "direct") setRoute({ mode: "direct" });
              else setRoute({ mode: "custom", url: patch.proxy_url ?? "" });
            }} />
          {!validModelRoute(route) && <p role="alert">{t("orchestration.modelProxyInvalid")}</p>}
          <label className="block">{t(exercise ? "orchestration.modelPractice" : "orchestration.modelKey")}
            <input ref={secret} data-testid="fleet-model-key" type="password" autoComplete="off"
              maxLength={512} spellCheck={false} className="taomni-input w-full"
              onChange={(event) => {
                const field = event.currentTarget;
                if (exercise && !exerciseText.startsWith(field.value)) field.value = "";
                setHasKey(exercise ? field.value === exerciseText : field.value.length >= 16);
              }} />
          </label>
        </>}
      </>}
      <div className="flex flex-wrap gap-2">
        <Button data-testid="fleet-model-cancel" onClick={() => void decide(false)}>
          {t(preview ? "orchestration.modelDeny" : "orchestration.modelCancel")}
        </Button>
        {preview && (!preview.previewOnly || exercise) && <Button data-testid="fleet-model-allow" variant="danger"
          disabled={!hasKey || !validModelRoute(route)} onClick={() => void decide(true)}>
          {t("orchestration.modelSend")}
        </Button>}
      </div>
    </>}
  </fieldset>;
}
