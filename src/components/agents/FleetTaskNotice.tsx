import { useId, useLayoutEffect, useRef, useState } from "react";
import { getLocale, useT } from "../../lib/i18n";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import {
  cancelNotice, checkNotice, noticeBody, noticeLanguage, noticeTarget, reviewNotice, submitNotice, taskStatusCapability,
  matchesNoticeRecord, type NoticeLanguage, type NoticeOwner, type NoticeRecord, type NoticeReview, type NoticeStatus,
} from "../../lib/orchestration/taskNotice";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { useObservedOwner } from "./useObservedOwner";

type Fleet = ReturnType<typeof fleet.getState>;
type Security = ReturnType<typeof vault.getState>;
type Step = "status" | "review" | "cancel" | "submit";
type Screen = NoticeStatus | NoticeReview | {
  status: "idle" | "unavailable" | "unverified" | "interrupted" | "expired" | "cancelled" | "lost" | "conflict";
};
const date = (ms: number) => new Date(ms).toLocaleString(getLocale());
const epoch = (s: Security) => s.state === "unlocked" && !s.requiresUnlock && !s.transitionPending
  ? s.securityEpoch : null;

function current(s: Fleet, shown: OrchestrationTask) {
  if (s.loading || s.error || s.newRunOpen || s.settingsOpen || !s.connected || !s.subscriptionId || !s.generation || s.windowLabel !== "main"
    || s.page !== "feed" || s.selectedTaskId !== shown.id || !s.capabilities.includes(taskStatusCapability)) return;
  const runs = s.runs.filter((r) => r.id === shown.runId);
  const tasks = s.tasks.filter((t) => t.id === shown.id);
  if (tasks.length !== 1 || runs.length !== 1 || (runs[0].state !== "active" && runs[0].state !== "settled")) return;
  const target = noticeTarget(tasks[0]);
  if (!target || JSON.stringify(target) !== JSON.stringify(noticeTarget(shown))) return;
  return JSON.stringify([s.generation, s.subscriptionId, runs[0].createdAtMs, runs[0].state,
    tasks[0].agentId, tasks[0].createdAtMs, target]);
}

function noticeSession(s: Fleet, taskId: string) {
  const security = epoch(vault.getState());
  const shown = s.tasks.find((task) => task.id === taskId);
  const pin = shown && current(s, shown);
  return pin && security !== null ? JSON.stringify([pin, security]) : null;
}

export function FleetTaskNotice({ task }: { task: OrchestrationTask }) {
  const session = useObservedOwner(task.id, noticeSession);
  const pin = fleet((s) => current(s, task));
  const generation = fleet((s) => s.generation);
  const subscriptionId = fleet((s) => s.subscriptionId);
  const securityEpoch = vault(epoch);
  const target = noticeTarget(task);
  if (!session.binding || !pin || !subscriptionId || securityEpoch === null || !target) return null;
  const live = () => session.current() && securityEpoch === epoch(vault.getState()) && current(fleet.getState(), task) === pin;
  return <Panel key={session.binding} subject={{ generation, subscriptionId, target }} live={live} />;
}

const keys = {
  accepted: "orchestration.taskNoticeAccepted",
  conflict: "orchestration.taskNoticeConflict",
  notAccepted: "orchestration.taskNoticeRejected",
  uncertain: "orchestration.taskNoticeUncertain",
  cancelled: "orchestration.taskNoticeCancelled",
  unavailable: "orchestration.taskNoticeUnavailable",
  unverified: "orchestration.taskNoticeUnverified",
  interrupted: "orchestration.taskNoticeInterrupted",
  expired: "orchestration.taskNoticeExpired",
  lost: "orchestration.taskNoticeLost",
} as const;

function release(owner: NoticeOwner, review?: string) {
  if (review) void cancelNotice(owner, review).catch(() => undefined);
}

function Panel({ subject, live }: { subject: Omit<NoticeOwner, "context">; live: () => boolean }) {
  const t = useT();
  const heading = useId();
  const caution = useId();
  const [owner] = useState<NoticeOwner>(() => ({ ...subject, context: crypto.randomUUID() }));
  const [view, setView] = useState<Screen>({ status: "idle" });
  const [language, setLanguage] = useState<NoticeLanguage | "">("");
  const [confirmed, setConfirmed] = useState(false);
  const [busy, setBusy] = useState<Step>();
  const serial = useRef(0);
  const observed = useRef<NoticeRecord | undefined>(undefined);
  const mounted = useRef(false);
  const pending = useRef<Step | undefined>(undefined);
  const held = useRef<string | undefined>(undefined);
  const panel = useRef<HTMLElement>(null);
  const check = useRef<HTMLButtonElement>(null);
  const choose = useRef<HTMLSelectElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const restore = useRef(false);

  useLayoutEffect(() => {
    mounted.current = true;
    const invalidate = () => {
      serial.current++;
      const issued = pending.current === "submit";
      pending.current = undefined;
      restore.current = false;
      release(owner, held.current);
      held.current = undefined;
      return issued;
    };
    const suspend = () => {
      if (!document.hidden) return;
      const issued = invalidate();
      setBusy(undefined);
      setLanguage("");
      setConfirmed(false);
      setView((previous) => issued || previous.status === "lost"
        ? { status: "lost" } : { status: previous.status === "idle" ? "idle" : "interrupted" });
    };
    document.addEventListener("visibilitychange", suspend);
    return () => {
      mounted.current = false;
      document.removeEventListener("visibilitychange", suspend);
      invalidate();
    };
  }, [owner]);

  useLayoutEffect(() => {
    if (busy || view.status !== "review" || !held.current) return;
    const timer = window.setTimeout(() => {
      if (pending.current || held.current !== view.review) return;
      restore.current = true;
      release(owner, held.current);
      held.current = undefined;
      setConfirmed(false);
      setView({ status: "expired" });
    }, Math.max(0, view.expiresAtMs - Date.now()));
    return () => window.clearTimeout(timer);
  }, [owner, busy, view]);

  useLayoutEffect(() => {
    if (busy || !restore.current) return;
    restore.current = false;
    const active = document.activeElement;
    if (document.hidden || (active && active !== document.body && !panel.current?.contains(active))) return;
    (cancel.current ?? choose.current ?? check.current)?.focus();
  }, [view, busy]);

  function ready() {
    return mounted.current && !document.hidden && live();
  }

  async function perform(step: Step) {
    if (!ready() || pending.current) return;
    const preview = view.status === "review" ? view : undefined;
    if (step === "review" && (view.status !== "available" || !language)) return;
    if (step === "status" && preview) return;
    if ((step === "submit" || step === "cancel") && (!preview || preview.review !== held.current)) return;
    if (step === "submit" && (!confirmed || preview?.language !== language)) return;

    const id = ++serial.current;
    const original = () => id === serial.current && ready();
    pending.current = step;
    setBusy(step);
    setConfirmed(false);
    try {
      let result: Screen;
      if (step === "status") {
        setLanguage("");
        const reading = await checkNotice(owner);
        result = observed.current && !matchesNoticeRecord(observed.current, reading)
          ? { status: "conflict" } : reading;
      } else if (step === "review" && language) {
        result = await reviewNotice(owner, language);
        if (result.status === "review") {
          if (!original()) {
            release(owner, result.review);
            return;
          }
          held.current = result.review;
        }
      } else if (step === "cancel" && preview) {
        held.current = undefined;
        await cancelNotice(owner, preview.review);
        result = { status: "cancelled" };
      } else if (step === "submit" && preview) {
        held.current = undefined;
        if (Date.now() >= preview.expiresAtMs) {
          release(owner, preview.review);
          result = { status: "expired" };
        } else {
          // No retry path here. A missing reply is resolved by reading the
          // durable local record under the new, independently checked owner.
          result = await submitNotice(owner, preview, confirmed);
        }
      } else {
        throw new Error();
      }
      if (original()) {
        if ("attemptedAtMs" in result) observed.current = { ...result };
        setView(result);
      }
    } catch {
      if (original()) setView({ status: step === "submit" ? "lost" : "unverified" });
    } finally {
      if (mounted.current && id === serial.current) {
        pending.current = undefined;
        restore.current = original();
        setBusy(undefined);
      }
    }
  }

  const review = view.status === "review";
  const recorded = "attemptedAtMs" in view;
  return (
    <section ref={panel} aria-labelledby={heading} aria-busy={!!busy} data-testid="fleet-notice"
      onKeyDown={(e) => {
        if (!review || busy || e.key !== "Escape" || e.defaultPrevented || e.repeat || e.nativeEvent.isComposing
          || e.nativeEvent.keyCode === 229 || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return;
        e.preventDefault();
        e.stopPropagation();
        void perform("cancel");
      }}
      className="min-w-0 space-y-2 rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-panel-bg)] p-3.5 text-xs">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h4 id={heading} className="font-medium">{t("orchestration.taskNoticeTitle")}</h4>
        {!review && <Button ref={check} busy={busy === "status"} disabled={!!busy}
          data-testid="fleet-notice-check" onClick={() => void perform("status")}>
          {t(view.status === "idle" ? "orchestration.taskNoticeCheck" : "orchestration.taskNoticeRefresh")}
        </Button>}
      </div>
      {view.status !== "idle" && <p data-testid="fleet-notice-target">
        {t(owner.target.state === "completed" ? "orchestration.taskNoticeComplete" : "orchestration.taskNoticeFailed",
          { attempt: owner.target.attempt.toLocaleString(getLocale()), time: date(owner.target.updatedAtMs) })}
      </p>}
      <div role="status" aria-live="polite" aria-atomic="true" data-testid="fleet-notice-result">
        {view.status === "available" ? t("orchestration.taskNoticeAvailable")
          : view.status === "rateLimited" ? t("orchestration.taskNoticeLimited", { time: date(view.retryAtMs) })
          : view.status !== "idle" && view.status !== "review" ? t(keys[view.status]) : null}
      </div>
      {recorded && <p className="text-[var(--taomni-text-muted)]" data-testid="fleet-notice-record">
        {t("orchestration.taskNoticeRecord", { time: date(view.attemptedAtMs),
          message: noticeBody(view.language, owner.target.state) })}
      </p>}
      {(view.status === "available" || review) && (
        <p id={caution} className="text-[var(--taomni-text-muted)]" data-testid="fleet-notice-caution">
          {t("orchestration.taskNoticeCaution")}
        </p>
      )}
      {view.status === "available" && (
        <div className="flex flex-wrap items-end gap-2">
          <label className="grid min-w-0 gap-1">{t("orchestration.taskNoticeLanguage")}
            <select ref={choose} className="taomni-input" data-testid="fleet-notice-language"
              aria-describedby={caution} value={language} disabled={!!busy}
              onChange={(e) => setLanguage(noticeLanguage(e.target.value) ? e.target.value : "")}>
              <option value="">{t("orchestration.taskNoticeChoose")}</option>
              <option value="en">{t("orchestration.taskNoticeEnglish")}</option>
              <option value="zh-CN">{t("orchestration.taskNoticeChinese")}</option>
            </select>
          </label>
          <Button busy={busy === "review"} disabled={!!busy || !language} data-testid="fleet-notice-review"
            onClick={() => void perform("review")}>{t("orchestration.taskNoticeReview")}</Button>
        </div>
      )}
      {view.status === "review" && (
        <>
          <div className="space-y-1 rounded border border-[var(--taomni-card-border)] p-2" lang={view.language}>
            <p data-testid="fleet-notice-title" className="font-medium">{view.title}</p>
            <p data-testid="fleet-notice-body">{view.body}</p>
          </div>
          <p data-testid="fleet-notice-deadline">{t("orchestration.taskNoticeDeadline", { time: date(view.expiresAtMs) })}</p>
          <label className="flex items-start gap-2">
            <input type="checkbox" className="taomni-checkbox" data-testid="fleet-notice-confirm"
              aria-describedby={caution} disabled={!!busy} checked={confirmed}
              onChange={(e) => setConfirmed(e.currentTarget.checked)} />
            <span>{t("orchestration.taskNoticeConsent")}</span>
          </label>
          <div className="flex flex-wrap gap-2">
            <Button ref={cancel} busy={busy === "cancel"} disabled={!!busy} data-testid="fleet-notice-cancel"
              onClick={() => void perform("cancel")}>{t("orchestration.taskNoticeCancel")}</Button>
            <Button busy={busy === "submit"} disabled={!!busy || !confirmed}
              data-testid="fleet-notice-submit" onClick={() => void perform("submit")}>
              {t("orchestration.taskNoticeSubmit")}
            </Button>
          </div>
        </>
      )}
    </section>
  );
}
