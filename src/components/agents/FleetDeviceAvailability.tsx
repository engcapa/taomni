import { useEffect, useId, useLayoutEffect, useRef, useState, type ChangeEvent, type KeyboardEvent } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useLocale, useT } from "../../lib/i18n";
import { dismissDevice, parseOffset } from "../../lib/orchestration/deviceCalendar";
import {
  confirmAvailability, localDate, newAvailability, parseAvailability, rangeLabels, reviewAvailability,
  type AvailabilityInput, type AvailabilityReport, type CalendarSource,
} from "../../lib/orchestration/deviceAvailability";
import { checkPersonal } from "../../lib/orchestration/personalMail";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { Button } from "../ui/Button";

interface Props {
  source: CalendarSource;
  current: () => boolean;
  unavailable: () => void;
  back: () => void;
  again: () => void;
}
type Field = keyof AvailabilityInput;
type Stage = "idle" | "checking" | "review" | "reading";
const errors = {
  date: "availabilityDateError", days: "availabilityDaysError", offset: "availabilityOffsetError",
  from: "availabilityFromError", until: "availabilityUntilError",
} as const;
const labels = {
  date: "availabilityDate", offset: "availabilityOffset", from: "availabilityFrom", until: "availabilityUntil",
} as const;

export function FleetDeviceAvailability({ source, current, unavailable, back, again }: Props) {
  const t = useT();
  const { locale } = useLocale();
  const { binding } = source;
  const [input, setInput] = useState(() => newAvailability());
  const [problem, setProblem] = useState<Field>();
  const [stage, setStage] = useState<Stage>("idle");
  const [declined, setDeclined] = useState(false);
  const [report, setReport] = useState<AvailabilityReport>();
  const [verified, setVerified] = useState(0);
  const [revision, setRevision] = useState(0);
  const cursor = useRef(0);
  const alive = useRef(false);
  const working = useRef(false);
  const reviewing = useRef(false);
  const approval = useRef<AbortController | undefined>(undefined);
  const expiry = useRef<number | undefined>(undefined);
  const flight = useRef<Promise<void> | undefined>(undefined);
  const group = useRef<HTMLDivElement>(null);
  const result = useRef<HTMLHeadingElement>(null);
  const announced = useRef(false);
  const review = useRef<HTMLButtonElement>(null);
  const uid = useId();
  const own = () => alive.current && current();
  const busy = stage !== "idle";
  const visible = report && revision === verified ? report.summary : undefined;

  function focus(key: Field) {
    group.current?.querySelector<HTMLElement>('[data-field="' + key + '"]')?.focus();
  }

  function fail() {
    if (!own()) return;
    alive.current = false;
    approval.current?.abort();
    window.clearTimeout(expiry.current);
    unavailable();
  }

  // Account ownership belongs to the Core context. A full event refresh
  // can replace the renderer subscription after its own approval audit.
  // Withdraw an unsubmitted offer. Hide a completed read while the original
  // context and live host are checked, never submit the decision again.
  function check() {
    if (!own() || working.current || flight.current) return;
    const stamp = cursor.current;
    flight.current = checkPersonal(binding).then(() => {
      if (!own()) return;
      if (cursor.current !== stamp) return fail();
      setVerified(stamp);
    }).catch(fail).finally(() => { flight.current = undefined; });
  }

  useLayoutEffect(() => {
    alive.current = true;
    focus("date");
    const unsubscribe = fleet.subscribe((next, previous) => {
      if (!alive.current || next.subscriptionId === previous.subscriptionId) return;
      const stamp = ++cursor.current;
      setRevision(stamp);
      if (reviewing.current) return fail();
      if (own() && !working.current) queueMicrotask(check);
    });
    const timer = window.setInterval(check, 2000);
    return () => {
      alive.current = false;
      unsubscribe();
      window.clearInterval(timer);
      window.clearTimeout(expiry.current);
      approval.current?.abort();
    };
  }, [binding]);

  useEffect(() => {
    if (visible && !announced.current) {
      announced.current = true;
      const focused = document.activeElement;
      if (!focused || focused === document.body || group.current?.contains(focused)) result.current?.focus();
    } else if (declined) {
      review.current?.focus();
    }
  }, [visible, declined]);

  function change(key: Field, value: string) {
    if (working.current) return;
    setProblem(undefined);
    setDeclined(false);
    setInput((before) => ({ ...before, [key]: value }));
  }

  function today() {
    const offset = parseOffset(input.offset);
    if (offset === undefined) {
      setProblem("offset");
      return focus("offset");
    }
    change("date", localDate(Date.now(), offset));
    focus("date");
  }

  async function leave() {
    if (!own() || working.current) return;
    working.current = true;
    setStage("checking");
    await flight.current;
    if (own()) back();
  }

  async function submit() {
    if (!own() || working.current || report) return;
    const choice = parseAvailability(input);
    if ("problem" in choice) {
      setProblem(choice.problem);
      focus(choice.problem);
      return;
    }
    const selected = Object.freeze(choice.window);
    working.current = true;
    reviewing.current = true;
    setStage("review");
    setDeclined(false);
    setProblem(undefined);
    try {
      await flight.current;
      if (!own()) return;
      const plan = await reviewAvailability(source, selected);
      if (!own()) return;
      const controller = new AbortController();
      approval.current = controller;
      expiry.current = window.setTimeout(fail, Math.max(0, plan.expiresAtMs - Date.now()));
      const answer = await confirmAppDialog({
        title: t("orchestration.availabilityTitle"),
        message: [
          t("orchestration.deviceAccount", { name: plan.name, version: plan.version }),
          t("orchestration.availabilityRange", rangeLabels(selected)),
          t("orchestration.availabilityScope"),
          t("orchestration.availabilityQuestion"),
        ].join("\n"),
        confirmLabel: t("orchestration.availabilityConfirm"), danger: true, signal: controller.signal,
      });
      approval.current = undefined;
      if (!own()) return;
      if (controller.signal.aborted || Date.now() >= plan.expiresAtMs) return fail();
      if (!answer) {
        await dismissDevice(binding, plan);
        if (!own()) return;
        window.clearTimeout(expiry.current);
        reviewing.current = false;
        working.current = false;
        setDeclined(true);
        setStage("idle");
        return;
      }
      setStage("checking");
      await checkPersonal(binding);
      if (!own()) return;
      reviewing.current = false;
      setStage("reading");
      const read = await confirmAvailability(source, selected, plan);
      if (!own()) return;
      const stamp = cursor.current;
      setStage("checking");
      await checkPersonal(binding);
      if (!own()) return;
      if (cursor.current !== stamp || Date.now() >= read.expiresAtMs) return fail();
      setVerified(stamp);
      setReport(read);
      setStage("idle");
      working.current = false;
    } catch {
      fail();
    }
  }

  function keys(event: KeyboardEvent<HTMLInputElement>) {
    if (event.nativeEvent.isComposing || event.keyCode === 229 || event.key !== "Enter" || event.repeat
      || event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
    event.preventDefault();
    event.stopPropagation();
    void submit();
  }

  function controls(key: keyof typeof labels) {
    return {
      value: input[key], disabled: busy, required: true, onKeyDown: keys,
      onChange: (e: ChangeEvent<HTMLInputElement>) => change(key, e.target.value),
      "aria-invalid": problem === key, "aria-describedby": problem === key ? uid : undefined,
    };
  }

  return <div className="space-y-3" ref={group}>
    <h3 className="font-medium">{t("orchestration.availabilityTitle")}</h3>
    <p data-testid="fleet-availability-scope">{t("orchestration.availabilityScope")}</p>
    {!report && <>
      {problem && <p id={uid} role="alert" data-testid="fleet-availability-invalid">{t("orchestration." + errors[problem])}</p>}
      <p data-testid="fleet-availability-guide">{t("orchestration.availabilityLimits")}</p>
      <div className="flex flex-wrap items-end gap-2">
        <label className="block min-w-0 flex-1">{t("orchestration." + labels.date)}
          <input className="taomni-input w-full" data-testid="fleet-availability-date" data-field="date"
            autoComplete="off" spellCheck={false} {...controls("date")} />
        </label>
        <Button data-testid="fleet-availability-today" onClick={today} disabled={busy}>{t("orchestration.availabilityToday")}</Button>
      </div>
      <div className="flex flex-wrap gap-3">
        <label className="block min-w-0 flex-1">{t("orchestration." + labels.offset)}
          <input className="taomni-input w-full" data-testid="fleet-availability-offset" data-field="offset"
            autoComplete="off" spellCheck={false} {...controls("offset")} />
        </label>
        <label className="block min-w-0 flex-1">{t("orchestration.availabilityDays")}
          <select data-testid="fleet-availability-days" data-field="days" className="taomni-input w-full" disabled={busy}
            value={input.days} onChange={(e) => change("days", e.target.value)}
            aria-invalid={problem === "days"} aria-describedby={problem === "days" ? uid : undefined}>
            {[1, 2, 3, 4, 5, 6, 7].map((count) => <option key={count} value={count}>
              {count === 1 ? t("orchestration.availabilitySingleDay") : t("orchestration.availabilityDaysOption", { count })}
            </option>)}
          </select>
        </label>
      </div>
      <div className="flex flex-wrap gap-3">
        <label className="block min-w-0 flex-1">{t("orchestration." + labels.from)}
          <input className="taomni-input w-full" data-testid="fleet-availability-from" data-field="from"
            autoComplete="off" spellCheck={false} {...controls("from")} />
        </label>
        <label className="block min-w-0 flex-1">{t("orchestration." + labels.until)}
          <input className="taomni-input w-full" data-testid="fleet-availability-until" data-field="until"
            autoComplete="off" spellCheck={false} {...controls("until")} />
        </label>
      </div>
      <p className="text-[var(--taomni-text-muted)]">{t("orchestration.availabilityMidnight")}</p>
      <div className="flex flex-wrap justify-end gap-2">
        <Button data-testid="fleet-availability-back" disabled={busy} onClick={() => void leave()}>
          {t("orchestration.availabilityBack")}
        </Button>
        <Button data-testid="fleet-availability-review" ref={review} variant="primary" busy={busy} onClick={() => void submit()}>
          {t("orchestration.availabilityReview")}
        </Button>
      </div>
      {declined && <p data-testid="fleet-availability-declined" role="status">{t("orchestration.availabilityDeclined")}</p>}
    </>}
    {visible && <div data-testid="fleet-availability-result" className="space-y-2 select-text" aria-live="polite">
      <h3 className="font-medium" tabIndex={-1} ref={result}>{t("orchestration.availabilityResult")}</h3>
      <p>{t("orchestration.availabilityRange", rangeLabels(visible.window))}</p>
      <dl className="space-y-1">
        {visible.rows.map((row) => <div key={row.dayMs} className="flex flex-wrap justify-between gap-2">
          <dt><bdi>{localDate(row.dayMs, visible.window.offsetMinutes)}</bdi></dt>
          <dd>{t("orchestration.availabilityMinutes", {
            busy: row.busyMinutes.toLocaleString(locale), free: row.freeMinutes.toLocaleString(locale),
          })}</dd>
        </div>)}
      </dl>
      <p className="text-ui-warning">{t("orchestration.availabilityCaution")}</p>
    </div>}
    {(busy || (report && !visible)) && <p role="status" data-testid="fleet-availability-progress">
      {t(stage === "review" ? "orchestration.deviceReviewing" : stage === "reading"
        ? "orchestration.availabilityReading" : "orchestration.availabilityChecking")}
    </p>}
    {report && <Button data-testid="fleet-availability-again" onClick={again}>{t("orchestration.deviceAgain")}</Button>}
  </div>;
}
