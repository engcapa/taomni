import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { useT } from "../../lib/i18n";
import {
  applyReport, dismissBalance, reportSources, reviewReport, type ReportReview, type ReportSource, type Summary,
} from "../../lib/orchestration/subscriptionBalance";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { ThemedSelect } from "../ThemedSelect";
import { Button } from "../ui/Button";

type Job = "sources" | "review" | "dismiss" | "apply";
type Notice = "reportInboxWaiting" | "reportInboxExpired" | "reportInboxFailed" | "reportInboxUnconfirmed"
  | "balanceDismissed" | "balanceDiscarded" | "balanceSaved";
type Props = { generation: string; epoch: number; owned: () => boolean; onClose: () => void; renderSummary: (value: Summary) => ReactNode };

function Sources({ items, value, choose, disabled }: {
  items: ReportSource[];
  value: string;
  choose: (id: string) => void;
  disabled: boolean;
}) {
  const t = useT();
  const label = t("orchestration.inboxSource");
  const options = [{ value: "", label: t("orchestration.inboxChoose") },
    ...items.map((s) => ({ value: s.sourceRef, label: s.provider + " · " + s.accountAlias }))];
  return options.length > 12 ? <div className="min-w-0">
    <p>{label}</p>
    <ThemedSelect testId="usage-report-source" label={label} options={options} value={value}
      className="w-full" onChange={choose} disabled={disabled} />
  </div> : <label className="block">{label}
    <select data-testid="usage-report-source" className="taomni-input w-full" value={value}
      disabled={disabled} onChange={(e) => choose(e.target.value)}>
      {options.map((row) => <option key={row.value} value={row.value}>{row.label}</option>)}
    </select>
  </label>;
}

export function FleetSubscriptionInbox({ generation, epoch, owned, onClose, renderSummary }: Props) {
  const t = useT();
  const [sources, setSources] = useState<ReportSource[]>();
  const [selected, setSelected] = useState("");
  const [review, setReview] = useState<ReportReview>();
  const [saved, setSaved] = useState<Summary>();
  const [confirmed, setConfirmed] = useState(false);
  const [notice, setNotice] = useState<Notice>();
  const [busy, setBusy] = useState<Job>();
  const pending = useRef<Job | null>(null);
  const outstanding = useRef<ReportReview | null>(null);
  const serial = useRef(0);
  const mounted = useRef(false);
  const close = useRef<HTMLButtonElement>(null);
  const check = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const source = sources?.find((row) => row.sourceRef === selected);

  function live(ticket: number) {
    const user = vault.getState();
    const owner = fleet.getState();
    return owned() && ticket === serial.current && mounted.current && epoch === user.securityEpoch && user.state !== "locked"
      && !user.requiresUnlock && !user.transitionPending && owner.generation === generation && owner.connected
      && owner.windowLabel === "main" && owner.capabilities.includes("usage-ledger")
      && owner.capabilities.includes("billing.subscription") && owner.capabilities.includes("billing.subscriptionInbox");
  }

  function release(view: ReportReview) {
    void dismissBalance(generation, view.review).catch(() => {});
  }

  useLayoutEffect(() => {
    mounted.current = true;
    close.current?.focus();
    const ticket = ++serial.current;
    queueMicrotask(() => { if (live(ticket)) void run("sources"); });
    return () => {
      mounted.current = false;
      serial.current++;
      if (!pending.current && outstanding.current) release(outstanding.current);
      outstanding.current = null;
    };
  }, [generation, epoch]);

  useLayoutEffect(() => {
    if (busy) return;
    const node = review ? cancel.current : check.current ?? close.current;
    if (node?.isConnected && node.ownerDocument.activeElement === node.ownerDocument.body) node.focus({ preventScroll: true });
  }, [busy, review, notice]);

  useEffect(() => {
    if (!review) return;
    const ticket = serial.current;
    const timer = setTimeout(() => {
      if (!live(ticket) || pending.current) return;
      release(review);
      outstanding.current = null;
      setReview(undefined);
      setConfirmed(false);
      setNotice("reportInboxExpired");
    }, Math.max(0, review.expiresAtMs - Date.now()));
    return () => clearTimeout(timer);
  }, [review, generation, epoch]);

  function choose(id: string) {
    if (pending.current || review) return;
    setSelected(id);
    setSaved(undefined);
    setConfirmed(false);
    setNotice(undefined);
  }

  async function run(job: Job) {
    if (pending.current || !live(serial.current) || (job !== "sources" && !source)) return;
    if (!!review !== (job === "apply" || job === "dismiss") || (job === "apply" && !confirmed)) return;
    const ticket = ++serial.current;
    pending.current = job;
    setBusy(job);
    setNotice(undefined);
    setConfirmed(false);
    setSaved(undefined);
    try {
      if (job === "sources") {
        setSelected("");
        setSources(undefined);
        const available = await reportSources(generation);
        if (live(ticket)) setSources(available);
      } else if (source && job === "review") {
        const result = await reviewReport(generation, source);
        if (!live(ticket)) {
          if (result) release(result);
          return;
        }
        if (result) {
          outstanding.current = result;
          setReview(result);
        } else setNotice("reportInboxWaiting");
      } else if (review && job === "dismiss") {
        await dismissBalance(generation, review.review);
        if (live(ticket)) setNotice("balanceDismissed");
      } else if (source && review && job === "apply") {
        const result = await applyReport(generation, source, review);
        if (!live(ticket)) return;
        setSaved(result);
        setNotice("balanceSaved");
      }
    } catch {
      if (!live(ticket)) return;
      if (job === "apply") {
        setSources(undefined);
        setSelected("");
      }
      setNotice(job === "dismiss" ? "balanceDiscarded" : job === "apply" ? "reportInboxUnconfirmed" : "reportInboxFailed");
    } finally {
      if (live(ticket)) {
        if (job === "apply" || job === "dismiss") {
          outstanding.current = null;
          setReview(undefined);
        }
        pending.current = null;
        setBusy(undefined);
      }
    }
  }

  return <section data-testid="usage-report-inbox" className="space-y-2 break-words text-xs"
    onKeyDown={(event) => {
      if (!review || busy || event.key !== "Escape" || event.repeat || event.nativeEvent.isComposing || event.keyCode === 229) return;
      event.preventDefault();
      event.stopPropagation();
      void run("dismiss");
    }}>
    <p>{t("orchestration.reportInboxHint")}</p>
    {sources && !sources.length && <p role="status">{t("orchestration.inboxEmpty")}</p>}
    {!!sources?.length && <Sources items={sources} value={selected} choose={choose} disabled={!!busy || !!review} />}
    {source && <p className="break-all" data-testid="usage-report-file">
      {t("orchestration.reportInboxFile")} · <span className="font-mono">{source.provider}-{source.accountAlias}.subscription.json</span>
    </p>}
    {notice && <p data-testid="usage-report-status" role={notice === "balanceSaved" || notice === "balanceDismissed"
      || notice === "reportInboxWaiting" ? "status" : "alert"}>{t("orchestration." + notice)}</p>}
    {saved && renderSummary(saved)}
    {review && <>
      {renderSummary(review.summary)}
      <p>{t("orchestration.batchExpires", { time: new Date(review.expiresAtMs).toISOString() })}</p>
      <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="usage-report-confirm"
          disabled={!!busy} checked={confirmed} onChange={(event) => setConfirmed(event.target.checked)} />
        {t("orchestration.reportInboxConsent")}
      </label>
    </>}
    <div className="flex flex-wrap gap-2">
      {review ? <>
        <Button key="dismiss" ref={cancel} data-testid="usage-report-dismiss" disabled={!!busy}
          busy={busy === "dismiss"} onClick={() => void run("dismiss")}>{t("orchestration.batchCancel")}</Button>
        <Button key="apply" variant="primary" data-testid="usage-report-apply" disabled={!confirmed || !!busy}
          busy={busy === "apply"} onClick={() => void run("apply")}>{t("orchestration.balanceApply")}</Button>
      </> : <>
        <Button key="close" ref={close} data-testid="usage-report-close" onClick={onClose}>{t("orchestration.reportInboxClose")}</Button>
        <Button key="refresh" data-testid="usage-report-refresh" disabled={!!busy} busy={busy === "sources"}
          onClick={() => void run("sources")}>{t("orchestration.reportInboxRefresh")}</Button>
        {source && <Button key="review" ref={check} variant="primary" data-testid="usage-report-review" disabled={!!busy}
          busy={busy === "review"} onClick={() => void run("review")}>{t("orchestration.reportInboxReview")}</Button>}
      </>}
    </div>
  </section>;
}
