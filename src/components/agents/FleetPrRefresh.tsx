import { useId, useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { getLocale, useT } from "../../lib/i18n";
import { type ModelRoute, validModelRoute } from "../../lib/orchestration/modelReview";
import type { PrPage, PrTarget } from "../../lib/orchestration/prChecks";
import { refreshFailure, refreshPr, reviewPr, stopPr, type PrReview } from "../../lib/orchestration/prRefresh";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { AcpProxyFields } from "../settings/AcpProxyFields";
import { Button } from "../ui/Button";
import { FleetPrJobLog } from "./FleetPrJobLog";
import { FleetPrFeedback } from "./FleetPrFeedback";
import { FleetPrPage } from "./FleetPrPage";

interface Props {
  target: PrTarget;
  enabled: boolean;
  live: () => boolean;
  onActive: (active: boolean) => void;
}

type Stage = "idle" | "reviewing" | "review" | "confirming" | "fetching" | "page" | "paging" | "stopping";

export function FleetPrRefresh({ target, enabled, live, onActive }: Props) {
  const t = useT();
  const canReadJob = useOrchestrationStore((s) => s.capabilities.includes("pr.actionsTail"));
  const [jobBusy, setJobBusy] = useState(false);
  const canReadFeedback = useOrchestrationStore((s) => s.capabilities.includes("pr.feedback"));
  const invalidId = useId();
  const [route, setRoute] = useState<ModelRoute>({ mode: "settings" });
  const [review, setReview] = useState<PrReview>();
  const [page, setPage] = useState<PrPage>();
  const [stage, setStage] = useState<Stage>("idle");
  const [message, setMessage] = useState("");
  const ticket = useRef<PrReview | undefined>(undefined);
  const controller = useRef<AbortController | undefined>(undefined);
  const opening = useRef<HTMLButtonElement>(null);
  const send = useRef<HTMLButtonElement>(null);
  const next = useRef<HTMLButtonElement>(null);
  const close = useRef<HTMLButtonElement>(null);
  const focus = useRef(false);
  const serial = useRef(0);
  const pending = useRef(false);
  const expiry = stage === "review" || stage === "confirming" ? review?.expiresAtMs
    : stage === "page" ? page?.report?.expiresAtMs : undefined;

  const active = stage !== "idle";
  const valid = validModelRoute(route);
  function current(n: number) {
    return serial.current === n && live() && useOrchestrationStore.getState().capabilities.includes("pr.refresh");
  }
  function release() {
    ++serial.current;
    controller.current?.abort();
    controller.current = undefined;
    const original = ticket.current;
    ticket.current = undefined;
    return original;
  }

  useLayoutEffect(() => () => {
    const item = release();
    if (item) void stopPr(item).catch(() => undefined);
  }, []);

  useLayoutEffect(() => {
    if (!focus.current) return;
    focus.current = false;
    if (document.activeElement !== document.body && document.activeElement) return;
    const button = stage === "review" ? send.current : stage === "page" ? next.current ?? close.current
      : active ? close.current : opening.current;
    button?.focus();
  }, [stage, active]);

  useLayoutEffect(() => {
    if (!expiry) return;
    const timer = window.setTimeout(() => { void withdraw("checksRemoteExpired"); }, Math.max(0, expiry - Date.now()));
    return () => window.clearTimeout(timer);
  }, [expiry]);

  function reset(messageKey: string) {
    pending.current = false;
    focus.current = true;
    setPage(undefined);
    setReview(undefined);
    setMessage(messageKey);
    setStage("idle");
    onActive(false);
  }

  async function withdraw(reason = "checksRemoteStopped") {
    if (stage === "stopping") return;
    const item = release();
    const n = serial.current;
    setReview(undefined);
    setPage(undefined);
    setMessage("");
    if (item) {
      setStage("stopping");
      try {
        await stopPr(item);
      } catch {
        if (current(n)) reset(reason === "checksRemoteStopped" ? "checksRemoteStopUnknown" : reason);
        return;
      }
    }
    if (current(n)) reset(reason);
  }

  async function prepare(feedback = false) {
    if (!enabled || pending.current || active || !current(serial.current) || (feedback && !canReadFeedback)) return;
    const n = ++serial.current;
    pending.current = true;
    onActive(true);
    setStage("reviewing");
    setMessage("");
    try {
      const result = await reviewPr(target, feedback);
      if (!current(n)) {
        void stopPr(result).catch(() => undefined);
        return;
      }
      focus.current = true;
      ticket.current = result;
      setReview(result);
      setRoute(result.route);
      setStage("review");
      pending.current = false;
    } catch (error) {
      if (current(n)) reset(refreshFailure(error));
    }
  }

  async function fetchPage(previous?: PrPage) {
    const item = ticket.current;
    const n = serial.current;
    if (jobBusy || !item || pending.current || !current(n) || !valid
      || stage !== (previous ? "page" : "review")) return;
    pending.current = true;
    try {
      if (!previous) {
        if (Date.now() >= item.expiresAtMs) return void withdraw("checksRemoteExpired");
        setStage("confirming");
        const dialog = new AbortController();
        controller.current = dialog;
        const via = route.mode === "custom" ? route.url
          : t(route.mode === "settings" ? "orchestration.usageProxySettings" : "orchestration.usageProxyDirect");
        const confirmed = await confirmAppDialog({
          title: t("orchestration.checksRemoteRead"),
          message: (item.status === "reviewFeedback" ? t("orchestration.feedbackConsent") + "\n" : "")
            + t("orchestration.checksRemoteConsent", {
            repo: target.repoId, number: target.prNumber, head: item.head, via,
            auth: t(item.authenticated ? "orchestration.checksRemoteAuth" : "orchestration.checksRemotePublic"),
          }),
          confirmLabel: t("orchestration.checksRemoteRead"),
          danger: true,
          signal: dialog.signal,
        });
        if (!current(n) || dialog.signal.aborted) return;
        controller.current = undefined;
        if (!confirmed) {
          pending.current = false;
          focus.current = true;
          setStage("review");
          return;
        }
        if (Date.now() >= item.expiresAtMs) return void withdraw("checksRemoteExpired");
      }
      setReview(undefined);
      setPage(undefined);
      setStage(previous ? "paging" : "fetching");
      const result = await refreshPr(item, route, previous);
      if (!current(n)) return;
      pending.current = false;
      focus.current = true;
      setPage(result);
      setStage("page");
    } catch (error) {
      if (!current(n)) return;
      const old = release();
      if (old) void stopPr(old).catch(() => undefined);
      reset(refreshFailure(error));
    }
  }

  return <section aria-label={t("orchestration.checksRemoteReview")} className="space-y-2" data-testid="fleet-pr-manual">
    <p>{t("orchestration.checksRemoteHelp")}</p>
    {!active && <Button ref={opening} disabled={!enabled} data-testid="fleet-pr-manual-review"
      onClick={() => void prepare()}>{t("orchestration.checksRemoteReview")}</Button>}
    {!active && canReadFeedback && <div className="space-y-1">
      <p>{t("orchestration.feedbackHelp")}</p>
      <Button disabled={!enabled} data-testid="fleet-pr-feedback-review" onClick={() => void prepare(true)}>
        {t("orchestration.feedbackReview")}
      </Button>
    </div>}
    {message && <p role={message === "checksRemoteStopped" ? "status" : "alert"} data-testid="fleet-pr-manual-notice">
      {t("orchestration." + message)}
    </p>}
    {review && <div data-testid="fleet-pr-manual-target" className="space-y-2">
      <p className="break-all">{target.repoId} · #{target.prNumber} · {review.head}</p>
      {review.status === "reviewFeedback" && <p data-testid="fleet-pr-feedback-consent">
        {t("orchestration.feedbackConsent")}
      </p>}
      <p>{t(review.authenticated ? "orchestration.checksRemoteAuth" : "orchestration.checksRemotePublic")}</p>
      <p>{t("orchestration.checksRemoteExpiry", { time: new Date(review.expiresAtMs).toLocaleTimeString(getLocale()) })}</p>
      <fieldset disabled={stage !== "review"} className="space-y-1" onKeyDown={(event) => {
        if (!(event.target instanceof HTMLInputElement) || event.target.type !== "text"
          || event.key !== "Enter" || event.repeat || event.nativeEvent.isComposing || event.keyCode === 229
          || event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
        event.preventDefault();
        event.stopPropagation();
        if (valid) void fetchPage();
      }}>
        <legend>{t("orchestration.checksRemoteRoute")}</legend>
        <AcpProxyFields includeSession={false} testIdPrefix="fleet-pr-route"
          fieldContext={{ label: t("orchestration.checksRemoteRoute"), errorId: invalidId, invalid: !valid }}
          mode={route.mode === "settings" ? "app" : route.mode === "custom" ? "manual" : "direct"}
          proxyUrl={route.mode === "custom" ? route.url : ""}
          onChange={(patch) => {
            if (stage !== "review" || pending.current) return;
            if (patch.proxy_mode === "app") setRoute({ mode: "settings" });
            else if (patch.proxy_mode === "direct") setRoute({ mode: "direct" });
            else setRoute({ mode: "custom", url: patch.proxy_url ?? "" });
          }} />
        {!valid && <p role="alert" className="text-[var(--taomni-danger-text)]" data-testid="fleet-pr-route-error" id={invalidId}>
          {t("orchestration.modelProxyInvalid")}
        </p>}
        <Button ref={send} disabled={!valid} data-testid="fleet-pr-manual-fetch"
          onClick={() => void fetchPage()}>{t("orchestration.checksRemoteRead")}</Button>
      </fieldset>
    </div>}
    {(stage === "reviewing" || stage === "fetching" || stage === "paging") &&
      <p role="status" data-testid="fleet-pr-manual-progress">
        {t(stage === "fetching" ? "orchestration.checksRemoteFetching" : "orchestration.checksRemoteChecking")}
      </p>}
    {page && <FleetPrPage manual locked={jobBusy} page={page} nextButton={next} onNext={() => void fetchPage(page)} />}
    {canReadJob && page && ticket.current && <FleetPrJobLog
      view={ticket.current} page={page} route={route} onBusy={setJobBusy}
      current={() => current(serial.current) && useOrchestrationStore.getState().capabilities.includes("pr.actionsTail")}
      onInvalid={() => { void withdraw("jobTailFailed"); }} />}
    {canReadFeedback && !jobBusy && page && ticket.current?.status === "reviewFeedback" && <FleetPrFeedback
      view={ticket.current} page={page} current={() => current(serial.current)
        && useOrchestrationStore.getState().capabilities.includes("pr.feedback")}
      onInvalid={() => { void withdraw("checksRemoteInvalid"); }} />}
    {active && <Button ref={close} busy={stage === "stopping"} disabled={stage === "confirming"}
      data-testid="fleet-pr-manual-stop" onClick={() => void withdraw()}>
      {t(jobBusy ? "orchestration.jobTailStop" : stage === "page" ? "orchestration.checksClear" : "orchestration.checksRemoteStop")}
    </Button>}
  </section>;
}
