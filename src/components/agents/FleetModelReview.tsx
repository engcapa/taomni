import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import {
  accepted, canReviewModel, streamUpdate, validModelRoute, validReport,
  type ModelReport, type ModelRoute, type ModelTarget,
} from "../../lib/orchestration/modelReview";
import {
  geminiAgent, ownerDecision, ownerReceipt, nextPlan, nextReceipt, sameOwnerAnswer,
} from "../../lib/orchestration/geminiReview";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { AcpProxyFields } from "../settings/AcpProxyFields";
import { Button } from "../ui/Button";
import { usd } from "./budgetPeriod";
import { deepSeekAgent } from "../../lib/orchestration/deepSeekReview";
import { FleetGeminiFollowup, type Followup } from "./FleetGeminiFollowup";
import { useDeadline } from "./FleetApproval";

const command = "orchestration_model_review";
const exerciseText = "review-qa-sample";
const states = {
  awaitingDeepSeekIdle: "orchestration.geminiWaiting",
  deepSeekResult: "orchestration.geminiReady",
  awaitingGeminiIdle: "orchestration.geminiWaiting",
  geminiResult: "orchestration.geminiReady",
  accepted: "orchestration.geminiAccepted",
  rejected: "orchestration.geminiRejected",
  expired: "orchestration.geminiExpired",
  uncertain: "orchestration.geminiUncertain",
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
  const deepSeek = target.agentId === deepSeekAgent;
  const personal = deepSeek || target.agentId === geminiAgent;
  const owner = useOrchestrationStore((s) => deepSeek ? s.subscriptionId : undefined);
  const epoch = useVaultStore((s) => s.securityEpoch);
  const locked = useVaultStore((s) => s.state === "locked" || s.requiresUnlock || s.transitionPending
    || (deepSeek && (s.state !== "unlocked" || !owner)));
  const enabled = useOrchestrationStore((s) => s.connected && s.windowLabel === "main"
    && s.generation === target.generation && canReviewModel(target.agentId, s.capabilities));
  const jsonEnabled = useOrchestrationStore((s) => target.agentId === "Codex"
    && s.capabilities.includes("model.responsesJson"));
  const revision = useOrchestrationStore((s) => !personal && !jsonEnabled ? undefined
    : s.tasks.find((task) => task.id === target.taskId && task.agentId === target.agentId
      && task.activeDispatchId === target.dispatchId && task.dispatchState === "active"
      && task.requestedScope?.includes("model.request"))?.revision);
  if ((personal || jsonEnabled) && !revision) return null;
  if (locked || !enabled) return null;
  return <Review key={JSON.stringify([target.generation, target.taskId, target.dispatchId, target.agentId, epoch, revision, jsonEnabled, owner])}
    {...target} owner={owner} epoch={epoch} revision={revision} jsonEnabled={jsonEnabled} />;
}

function Review({ epoch, revision, jsonEnabled, owner, ...target }: ModelTarget & {
  owner?: string | null;
  epoch: number;
  revision?: string;
  jsonEnabled: boolean;
}) {
  const t = useT();
  const [report, setReport] = useState<ModelReport>();
  const [result, setResult] = useState<"invalid" | "cancelled" | "accepted" | "rejected" | "expired" | "uncertain">();
  const [route, setRoute] = useState<ModelRoute>({ mode: "settings" });
  const [hasKey, setHasKey] = useState(false);
  const [staleStream, setStaleStream] = useState(false);
  const [busy, setBusy] = useState(false);
  const [planned, setPlanned] = useState<{ runId: string; taskId: string }>();
  const dialogEnabled = useOrchestrationStore((s) => s.capabilities.includes("model.geminiDialog"));
  const secret = useRef<HTMLInputElement>(null);
  const bindSecret = useCallback((node: HTMLInputElement | null) => {
    if (secret.current && secret.current !== node) secret.current.value = "";
    secret.current = node;
  }, []);
  const read = useRef<HTMLButtonElement>(null);
  const pending = useRef(false);
  const mounted = useRef(false);
  const dialog = useRef<AbortController | null>(null);
  const request = { generation: target.generation, dispatchId: target.dispatchId };
  const ticket = report?.status === "pending" || report?.status === "sending" ? report : undefined;
  const buffered = ticket?.codexTransport === "bufferedJson";
  const deepSeek = target.agentId === deepSeekAgent;
  const streamingGemini = target.agentId === geminiAgent && ticket?.responseStream === true;
  const streamReview = t(deepSeek ? "orchestration.deepSeekStreamReview"
    : streamingGemini ? "orchestration.geminiStreamReview" : "orchestration.streamReview");
  const progressKey = deepSeek ? "orchestration.deepSeekStreamProgress"
    : streamingGemini ? "orchestration.geminiStreamProgress" : "orchestration.streamProgress";
  const cap = ticket?.ceiling;
  const pricing = buffered && cap ? t("orchestration.responsesJsonPrice", { total: usd(cap.totalNanoUsd) })
    : cap ? t("orchestration.chargeCap", { per: usd(cap.requestNanoUsd), count: cap.requests,
    total: usd(cap.totalNanoUsd) }) : t("orchestration.chargeUnbounded");
  const preview = ticket?.status === "pending" ? ticket : undefined;
  const exercise = preview?.previewOnly && preview.exercise;
  const answer = report?.status === "geminiResult" || report?.status === "deepSeekResult" ? report : undefined;
  const expired = useDeadline(preview?.expiresAtMs ?? answer?.expiresAtMs);
  const status = result ?? (report && report.status !== "pending" ? report.status : undefined);
  const live = () => {
    const vault = useVaultStore.getState();
    const fleet = useOrchestrationStore.getState();
    return mounted.current && !vault.transitionPending && vault.state !== "locked" && !vault.requiresUnlock
      && (!deepSeek || (!!owner && fleet.subscriptionId === owner && vault.state === "unlocked"))
      && vault.securityEpoch === epoch && fleet.connected && fleet.generation === target.generation
      && fleet.windowLabel === "main" && canReviewModel(target.agentId, fleet.capabilities)
      && (target.agentId !== "Codex" || fleet.capabilities.includes("model.responsesJson") === jsonEnabled)
      && fleet.tasks.some((task) => task.id === target.taskId && task.agentId === target.agentId
        && task.activeDispatchId === target.dispatchId
        && (revision === undefined || task.revision === revision)
        && task.dispatchState === "active" && task.requestedScope?.includes("model.request"));
  };

  useLayoutEffect(() => {
    if (dialogEnabled) return;
    if (answer?.dialog || ticket?.contextReview) {
      dialog.current?.abort();
      setReport(undefined);
      setResult("invalid");
      if (secret.current) secret.current.value = "";
      setHasKey(false);
    }
  }, [dialogEnabled, answer, ticket]);

  useLayoutEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; dialog.current?.abort(); };
  }, []);
  useEffect(() => {
    if ((status || expired) && document.activeElement === document.body) read.current?.focus({ preventScroll: true });
  }, [status, expired]);

  useEffect(() => {
    if (!answer || result) return;
    if (expired) {
      dialog.current?.abort();
      setReport(undefined);
      setResult("expired");
      return;
    }
    let closed = false;
    const check = async () => {
      try {
        const next = await invoke<ModelReport>(command, { request });
        if (validReport(next, target) && (next.status === "geminiResult" || next.status === "deepSeekResult")
          && sameOwnerAnswer(answer, next)) {
          if (!closed) timer = window.setTimeout(check, 2000);
          return;
        }
      } catch {
        // A lost owner or a changed login must also close an open decision.
      }
      if (!closed && live() && !busy) {
        dialog.current?.abort();
        setReport(undefined);
        setResult("invalid");
      }
    };
    if (busy) return;
    let timer = window.setTimeout(check, 2000);
    return () => { closed = true; window.clearTimeout(timer); };
  }, [answer, busy, expired, result]);

  useEffect(() => {
    if (report?.status !== "sending" || !report.responseStream || result || busy || staleStream) return;
    let closed = false;
    const timer = window.setTimeout(async () => {
      if (closed || !live() || pending.current) return;
      try {
        const next = await invoke<ModelReport>(command, { request });
        if (closed || !live() || pending.current) return;
        if (streamUpdate(report, next, target)
          && ((next.status !== "geminiResult" && next.status !== "deepSeekResult") || next.revision === revision)) setReport(next);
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
    setPlanned(undefined);
  }

  async function refresh() {
    if (pending.current || !live()) return;
    pending.current = true;
    setBusy(true);
    clear();
    try {
      const reply = await invoke<ModelReport>(command, { request });
      if (!live()) return;
      if (!validReport(reply, target) || ("codexTransport" in reply && !jsonEnabled)
        || ((reply.status === "geminiResult" || reply.status === "deepSeekResult") && reply.revision !== revision)
        || (("contextReview" in reply || (reply.status === "geminiResult" && reply.dialog))
          && !useOrchestrationStore.getState().capabilities.includes("model.geminiDialog"))) throw new Error();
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
        const controller = new AbortController();
        dialog.current = controller;
        const confirmed = await confirmAppDialog({
          title: t("orchestration.modelSend"),
          signal: deepSeek || target.agentId === geminiAgent || buffered ? controller.signal : undefined,
          message: (ticket.contextReview ? t("orchestration.geminiContext") + "\n" : "")
            + (deepSeek ? t("orchestration.deepSeekConsent") + "\n" : "")
            + (buffered ? t("orchestration.responsesJsonReview") + "\n" : "")
            + (ticket.responseStream ? streamReview + "\n" : "")
            + (ticket.availabilityCheck ? t("orchestration.limitTrial") + "\n" : "") + t("orchestration.modelConsent", {
            model: ticket.model, endpoint: ticket.endpoint, account: ticket.accountAlias, via,
            pricing, bytes: new TextEncoder().encode(preview.body).length,
          }),
          confirmLabel: t("orchestration.modelSend"),
          danger: true,
        });
        if (!confirmed || controller.signal.aborted || !live()
          || (ticket.contextReview && !useOrchestrationStore.getState().capabilities.includes("model.geminiDialog"))) return;
        if (!secret.current?.value || Date.now() >= ticket.expiresAtMs) return;
        if (exercise && secret.current.value !== exerciseText) return;
      }
      const answer = { operationId: ticket.operationId, review: ticket.review, allow,
        ...(buffered && allow ? { approveBufferedResponse: true } : {}) };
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
          ...(buffered ? { codexTransport: ticket.codexTransport } : {}),
          availabilityCheck: ticket.availabilityCheck, ceiling: ticket.ceiling, expiresAtMs: ticket.expiresAtMs });
      } else setResult("cancelled");
    } catch {
      if (live()) { clear(); setResult("invalid"); }
    } finally {
      pending.current = false;
      if (mounted.current) setBusy(false);
    }
  }

  async function planNext(next: Followup) {
    const current = () => next.current() && live() && useOrchestrationStore.getState().capabilities.includes("model.geminiDialog");
    if (answer?.status !== "geminiResult" || !answer.dialog || expired || pending.current || !current()) return;
    pending.current = true;
    const controller = new AbortController();
    dialog.current = controller;
    let submitted = false;
    const label = t("orchestration.geminiPrepare");
    try {
      const confirmed = await confirmAppDialog({
        title: label, confirmLabel: label, danger: true, signal: controller.signal,
        message: t("orchestration.geminiPrepareConfirm", {
          task: answer.taskId, question: next.question, model: answer.model, account: answer.accountAlias,
          amount: usd(answer.dialog.limitNano),
        }),
      });
      if (!confirmed || controller.signal.aborted || !current() || Date.now() >= answer.expiresAtMs) return;
      const report = nextPlan(answer, next.question);
      submitted = true;
      setBusy(true);
      setReport(undefined);
      const reply = await invoke(command, { request: { ...request, report } });
      if (!live()) return;
      const saved = nextReceipt(reply, answer, next.question);
      if (!saved || !useOrchestrationStore.getState().capabilities.includes("model.geminiDialog")) {
        setResult("uncertain");
        return;
      }
      setPlanned(saved);
      setResult("accepted");
      void useOrchestrationStore.getState().refresh();
    } catch {
      if (submitted && live()) setResult("uncertain");
    } finally {
      if (dialog.current === controller) dialog.current = null;
      pending.current = false;
      if (mounted.current) setBusy(false);
    }
  }

  async function finish(accept: boolean) {
    if (!answer || expired || pending.current || !live()) return;
    pending.current = true;
    const controller = new AbortController();
    dialog.current = controller;
    const title = t(accept ? "orchestration.geminiAccept" : "orchestration.geminiReject");
    try {
      const confirmed = await confirmAppDialog({
        title, confirmLabel: title, danger: true, signal: controller.signal,
        message: t("orchestration.geminiConfirm", { model: answer.model, task: answer.taskId, account: answer.accountAlias }),
      });
      if (!confirmed || controller.signal.aborted || !live() || Date.now() >= answer.expiresAtMs) return;
      setBusy(true);
      setReport(undefined);
      const reply = await invoke(command, { request: { ...request, report: ownerDecision(answer, accept) } });
      if (live()) setResult(ownerReceipt(reply, answer, accept) ? (accept ? "accepted" : "rejected") : "uncertain");
    } catch {
      if (!controller.signal.aborted && live()) { setReport(undefined); setResult("uncertain"); }
    } finally {
      pending.current = false;
      if (mounted.current) setBusy(false);
    }
  }

  return <fieldset data-testid="fleet-model-review" disabled={busy}
    className="min-w-0 space-y-2 rounded border border-[var(--taomni-card-border)] p-3 text-xs">
    <legend className="font-medium">{t("orchestration.modelTitle")}</legend>
    <p>{t("orchestration.modelHelp")}</p>
    {deepSeek && <p data-testid="fleet-deepseek-help">{t("orchestration.deepSeekPlan")}</p>}
    {target.agentId === geminiAgent && <p data-testid="fleet-gemini-help">{t("orchestration.geminiPlan")}</p>}
    {target.agentId === "Codex" && <p>{t("orchestration.modelResponses")}</p>}
    <Button ref={read} data-testid="fleet-model-read" busy={busy} onClick={() => void refresh()}>
      {t("orchestration.modelRefresh")}
    </Button>
    {status && <p role={["invalid", "unknown", "uncertain", "expired"].includes(status) ? "alert" : "status"}
      data-testid="fleet-model-status">{t(status === "confirmed" && (target.agentId === geminiAgent || deepSeek)
        ? "orchestration.geminiUnavailable" : states[status])}</p>}
    {planned && <p role="status" className="break-all" data-testid="fleet-gemini-planned">
      {t("orchestration.geminiPrepared", { run: planned.runId, task: planned.taskId })}
    </p>}
    {expired && !answer && <p role="alert">{t("orchestration.modelExpired")}</p>}
    {answer && !expired && <>
      <p className="break-all">{answer.model} · {answer.accountAlias}</p>
      <p>{t("orchestration.geminiResultHint", { time: new Date(answer.expiresAtMs).toLocaleTimeString() })}</p>
      <pre data-testid={deepSeek ? "fleet-deepseek-answer" : "fleet-gemini-answer"} tabIndex={0} dir="auto"
        aria-label={t(deepSeek ? "orchestration.deepSeekAnswer" : "orchestration.geminiAnswer")}
        className="max-h-60 overflow-auto whitespace-pre-wrap break-all rounded bg-[var(--taomni-bg)] p-2">
        {answer.text}
      </pre>
      <div className="flex flex-wrap gap-2">
        <Button data-testid={deepSeek ? "fleet-deepseek-fail" : "fleet-gemini-fail"} variant="danger" onClick={() => void finish(false)}>
          {t("orchestration.geminiReject")}
        </Button>
        <Button data-testid={deepSeek ? "fleet-deepseek-accept" : "fleet-gemini-accept"} onClick={() => void finish(true)}>
          {t("orchestration.geminiAccept")}
        </Button>
      </div>
      {answer.status === "geminiResult" && answer.dialog && dialogEnabled && <FleetGeminiFollowup key={answer.review} answer={answer} decide={planNext} />}
    </>}
    {ticket && !expired && <>
      {ticket.contextReview && <p data-testid="fleet-gemini-context" role="status">
        {t("orchestration.geminiContext")}
      </p>}
      <p className="break-all" data-testid="fleet-model-target">
        {ticket.model} · {ticket.accountAlias} · {ticket.endpoint} · {pricing}
      </p>
      {buffered && <p data-testid="fleet-model-json" role="status">
        {t(preview ? "orchestration.responsesJsonReview" : "orchestration.responsesJsonPending")}
      </p>}
      {ticket.responseStream && <p role="status" data-testid="fleet-model-progress">{preview
        ? streamReview : t(progressKey, { bytes: ticket.verifiedBytes ?? 0 })}</p>}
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
            <input ref={bindSecret} data-testid="fleet-model-key" type="password" autoComplete="off"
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
          disabled={!hasKey || !validModelRoute(route)} onClick={(event) => {
            // Some WebViews leave focus on the document for pointer clicks.
            // Let the window's modal remember the actual initiating control.
            if (buffered) event.currentTarget.focus({ preventScroll: true });
            void decide(true);
          }}>
          {t("orchestration.modelSend")}
        </Button>}
      </div>
    </>}
  </fieldset>;
}
