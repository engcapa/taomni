import { useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import type { ModelRoute } from "../../lib/orchestration/modelReview";
import type { PrPage } from "../../lib/orchestration/prChecks";
import { dismissJob, jobProgress, readJob, reviewJob, tailBytes,
  type Excerpt, type LogProgress, type LogReview } from "../../lib/orchestration/prJobLog";
import type { PrReview } from "../../lib/orchestration/prRefresh";
import { Button } from "../ui/Button";

interface Props {
  view: PrReview;
  page: PrPage;
  route: ModelRoute;
  current: () => boolean;
  onBusy: (busy: boolean) => void;
  onInvalid: () => void;
}

export function FleetPrJobLog({ view, page, route, current, onBusy, onInvalid }: Props) {
  const t = useT();
  const [check, setCheck] = useState("");
  const [busy, setBusy] = useState(false);
  const [output, setOutput] = useState<Excerpt>();
  const [progress, setProgress] = useState<LogProgress>();
  const [notice, setNotice] = useState(false);
  const active = useRef(0);
  const pending = useRef(false);
  const button = useRef<HTMLButtonElement>(null);
  const dialog = useRef<AbortController | undefined>(undefined);
  const scheduled = useRef<number | undefined>(undefined);
  const report = page.report;
  const rows = report?.checks.slice(report.offset).filter((row) => row.job);
  const selected = rows?.find((row) => row.id === check);
  const live = (n: number) => active.current === n && current() && !!report && report.expiresAtMs > Date.now();

  useLayoutEffect(() => () => {
    ++active.current;
    window.clearTimeout(scheduled.current);
    dialog.current?.abort();
    if (pending.current) onBusy(false);
  }, [onBusy]);

  function poll(n: number, proof: LogReview, previous?: LogProgress) {
    scheduled.current = window.setTimeout(async () => {
      if (!live(n) || !pending.current) return;
      try {
        const state = await jobProgress(view, proof, previous);
        if (!live(n) || !pending.current) return;
        setProgress(state);
        poll(n, proof, state);
      } catch {
        // Completion can retire progress before the final IPC reply.
        // Only a verified final response can publish diagnostic rows.
      }
    }, 350);
  }

  async function inspect() {
    if (!selected?.job || pending.current || !live(active.current)) return;
    const n = ++active.current;
    pending.current = true;
    setBusy(true);
    onBusy(true);
    setNotice(false);
    setOutput(undefined);
    setProgress(undefined);
    try {
      const proof = await reviewJob(view, page, selected, route);
      if (!live(n)) return;
      const decision = new AbortController();
      dialog.current = decision;
      scheduled.current = window.setTimeout(() => decision.abort(), Math.max(0, proof.expiresAtMs - Date.now()));
      const via = route.mode === "custom" ? route.url
        : t(route.mode === "settings" ? "orchestration.usageProxySettings" : "orchestration.usageProxyDirect");
      const approved = await confirmAppDialog({
        title: t("orchestration.jobTailRead"),
        message: t("orchestration.jobTailConfirm", {
          repo: view.target.repoId, number: view.target.prNumber, head: view.head,
          check: proof.check, run: proof.job.runId, job: proof.job.jobId, via, bytes: tailBytes,
          auth: t(proof.authenticated ? "orchestration.checksRemoteAuth" : "orchestration.checksRemotePublic"),
        }),
        confirmLabel: t("orchestration.jobTailRead"), danger: true, signal: decision.signal,
      });
      window.clearTimeout(scheduled.current);
      dialog.current = undefined;
      if (!live(n)) return;
      if (!approved || decision.signal.aborted || Date.now() >= proof.expiresAtMs) {
        await dismissJob(view, proof);
        if (live(n)) setNotice(true);
        return;
      }
      setProgress({ status: "progress", phase: "connecting", received: 0, total: null, review: proof.review,
        target: view.target, ticket: view.ticket });
      const response = readJob(view, page, proof);
      poll(n, proof);
      const result = await response;
      if (live(n)) setOutput(result);
    } catch {
      if (live(n)) onInvalid();
    } finally {
      if (active.current === n) {
        pending.current = false;
        onBusy(false);
        window.clearTimeout(scheduled.current);
        setProgress(undefined);
        setBusy(false);
        window.requestAnimationFrame(() => {
          if (live(n) && document.activeElement === document.body) button.current?.focus();
        });
      }
    }
  }

  if (!rows?.length) return null;
  return <section data-testid="fleet-job-log" aria-label={t("orchestration.jobTailTitle")} className="space-y-2">
    <p>{t("orchestration.jobTailHelp", { bytes: tailBytes })}</p>
    <label className="block">{t("orchestration.jobTailTitle")}
      <select disabled={busy} data-testid="fleet-job-log-select" className="taomni-input w-full" value={check}
        onChange={(event) => {
          if (pending.current) return;
          ++active.current;
          setCheck(event.target.value);
          setNotice(false);
          setOutput(undefined);
        }}>
        <option value="">{t("orchestration.jobTailChoose")}</option>
        {rows.map((row) => <option value={row.id} key={row.id}>
          {row.name ?? t("orchestration.checksUnnamed")} · {t("orchestration.jobTailIdentity", { check: row.id, job: row.job!.jobId })}
        </option>)}
      </select>
    </label>
    <Button disabled={!selected} busy={busy} ref={button} data-testid="fleet-job-log-review"
      onClick={() => void inspect()}>{t("orchestration.jobTailReview")}</Button>
    {notice && <p role="status" data-testid="fleet-job-log-dismissed">{t("orchestration.jobTailDismissed")}</p>}
    {progress && <div role="status" data-testid="fleet-job-log-progress" className="space-y-1">
      <p>{t(progress.phase === "receiving" ? "orchestration.jobTailReceiving"
        : progress.phase === "connecting" ? "orchestration.jobTailConnecting" : "orchestration.jobTailVerifying")}
        {" · "}{t("orchestration.jobTailBytes", { bytes: progress.received })}
      </p>
      {progress.total === null ? <progress className="w-full" aria-label={t("orchestration.jobTailConnecting")} /> : <>
        <progress className="w-full" aria-label={t("orchestration.jobTailReceiving")} value={progress.received} max={progress.total} />
        <p>{t("orchestration.jobTailTotal", { total: progress.total, percent: Math.floor(100 * progress.received / progress.total) })}</p>
      </>}
    </div>}
    {output && <div className="space-y-1" data-testid="fleet-job-log-result">
      <p role="status">{t(output.partial ? "orchestration.jobTailPartial" : "orchestration.jobTailWhole",
        { received: output.received, total: output.sourceBytes })}</p>
      <p>{t("orchestration.jobTailFilters", { withheld: output.withheld, omitted: output.omitted })}</p>
      {output.rows.length === 0 ? <p>{t("orchestration.jobTailEmpty")}</p> : <ol data-testid="fleet-job-log-lines">
        {output.rows.map((row) => <li className="break-all" key={row.fromEnd}>
          <strong>{t(row.level === "error" ? "orchestration.jobTailError" : "orchestration.jobTailWarning",
            { position: row.fromEnd })}</strong> · <bdi dir="auto">{row.text}</bdi>
        </li>)}
      </ol>}
      <Button data-testid="fleet-job-log-clear" onClick={() => { setOutput(undefined); button.current?.focus(); }}>
        {t("orchestration.jobTailClear")}
      </Button>
    </div>}
  </section>;
}
