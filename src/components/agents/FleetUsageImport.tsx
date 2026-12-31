import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { activeImport, importStatus, resumable, type ImportProgress } from "../../lib/orchestration/usageImport";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { importAllowed, type ImportOwner } from "../../stores/usageImportOwner";
import { useVaultStore } from "../../stores/vaultStore";
import { FleetImportDirectory } from "./FleetImportDirectory";
import { Button } from "../ui/Button";

export function FleetUsageImport() {
  const owner = fleet((s) => s.importOwner);
  if (!importAllowed(fleet.getState(), owner)) return null;
  return <ImportPanel key={owner.revision} owner={owner} />;
}

function ImportPanel({ owner }: { owner: ImportOwner }) {
  const { generation, windowLabel } = fleet.getState();
  const epoch = useVaultStore.getState().securityEpoch;
  const enabled = owner.progress;
  const mounted = useRef(false);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  const currentOwner = useCallback(() => mounted.current && importAllowed(fleet.getState(), owner), [owner]);
  const t = useT();
  const stored = fleet((s) => s.usageScan);
  const scan = stored?.epoch === epoch && stored.windowLabel === windowLabel ? stored : null;
  const verifySource = owner.source;
  const [source, setSource] = useState<{ directory: string; review: string }>();
  const scanUsageDirectory = fleet((s) => s.scanUsageDirectory);
  const cancelUsageScan = fleet((s) => s.cancelUsageScan);
  const [directory, setDirectory] = useState(scan?.directory ?? "");
  const [progress, setProgress] = useState<ImportProgress | null>();
  const [issue, setIssue] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const scanning = activeImport(scan?.phase);
  const pending = enabled && progress === undefined;
  const canStart = !!directory.trim() && !scanning && !pending
    && (!verifySource || source?.directory === directory);
  const continuing = scanning && scan?.continuation === true;
  const resume = enabled && progress && resumable(progress.phase) && !scanning && !issue;
  const current = progress && (!scan || progress.requestId === scan.requestId
    || (scan.phase === "failed" && resumable(progress.phase)));
  const report = scan?.report;

  useEffect(() => {
    if (!enabled) return;
    let done = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    function live() {
      return !done && currentOwner();
    }
    async function read() {
      const request = fleet.getState().usageScan?.requestId;
      let poll = false;
      try {
        const job = await importStatus(generation, windowLabel);
        const local = fleet.getState().usageScan;
        if (!live() || request !== local?.requestId) return;
        setIssue(false);
        const inFlight = local?.waiting === true || local?.cancelPending === true;
        if (!inFlight && activeImport(local?.phase) && !job) throw new Error();
        if (inFlight && job?.requestId !== local.requestId) {
          setProgress(null);
          poll = true;
          return;
        }
        setProgress(job);
        poll = inFlight || activeImport(job?.phase);
        // The original request owns its completion when the app is still
        // awaiting it. A reopened window can adopt the persisted result.
        const same = !!job && local?.requestId === job.requestId;
        const adopt = !local || (same ? local.phase !== job?.phase : local.phase !== "failed" || activeImport(job?.phase));
        if (job && !inFlight && adopt) {
          fleet.setState({ usageScan: { epoch, windowLabel, requestId: job.requestId, phase: job.phase,
            directory: same && local ? local.directory : "",
            report: job.phase === "completed" || job.phase === "cancelled" ? job.report : undefined,
          } });
        }
      } catch {
        if (live() && request === fleet.getState().usageScan?.requestId) {
          setProgress(undefined);
          setIssue(true);
        }
      } finally {
        if (live() && poll) timer = setTimeout(() => void read(), 1000);
      }
    }
    void Promise.resolve().then(() => { if (live()) return read(); });
    return () => { done = true; clearTimeout(timer); };
  }, [enabled, currentOwner, scan?.requestId, scan?.phase, scan?.waiting, scan?.cancelPending, attempt, generation, windowLabel, epoch]);

  function editDirectory(next: string) {
    const local = fleet.getState().usageScan;
    if (!currentOwner() || activeImport(local?.phase)) return;
    if (next !== directory) setSource(undefined);
    setDirectory(next);
    // Keep the receipt when the user removes or edits the last path.
    // Reopening Settings must never undo their explicit decision to clear it.
    if (local?.directory && local.directory !== next) {
      fleet.setState({ usageScan: { ...local, directory: "" } });
    }
  }

  function start(resumeJob?: ImportProgress) {
    if (!canStart || !currentOwner()) return;
    setProgress(undefined);
    void scanUsageDirectory(directory, resumeJob?.provider ?? "auto", resumeJob, source?.review);
  }

  return <div className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3">
    <div className="font-medium text-[var(--taomni-text)]">{t("orchestration.usageScanTitle")}</div>
    <p className="text-[var(--taomni-text-muted)]">{t("orchestration.usageScanHint")}</p>
    <FleetImportDirectory directory={scanning ? scan?.directory ?? "" : directory} update={editDirectory}
      checked={setSource} generation={generation} windowLabel={windowLabel} currentOwner={currentOwner}
      blocked={scanning} enabled={verifySource} attempt={attempt} submit={() => start(resume ? progress : undefined)} />
    <div className="flex flex-wrap items-center gap-2">
      <Button data-testid="fleet-settings-scan-run" busy={scanning && !continuing}
        disabled={!canStart} onClick={() => start()}>
        {t("orchestration.usageScanRun")}
      </Button>
      {scanning && <Button data-testid="fleet-settings-scan-cancel" busy={scan?.phase === "cancelling"}
        disabled={scan?.phase === "cancelling"} onClick={() => { if (currentOwner()) void cancelUsageScan(); }}>
        {t("orchestration.usageScanCancel")}
      </Button>}
      {(resume || continuing) && <Button data-testid="fleet-settings-scan-resume" disabled={!canStart} busy={continuing}
        onClick={() => { if (resume) start(progress); }}>{t("orchestration.importResume")}</Button>}
      {enabled && <Button data-testid="fleet-settings-scan-refresh" disabled={pending && !issue}
        busy={pending && !issue} onClick={() => {
          setProgress(undefined);
          setIssue(false);
          setSource(undefined);
          setAttempt((v) => v + 1);
        }}>{t("orchestration.importRefresh")}</Button>}
    </div>
    {scanning && <p role="status" className="text-[var(--taomni-text-muted)]">
      {t(scan?.phase === "cancelling" ? "orchestration.usageScanCancelling" : "orchestration.usageScanRunning")}
    </p>}
    {issue && <p role="alert" data-testid="fleet-settings-scan-unverified">{t("orchestration.importUnverified")}</p>}
    {current && <div data-testid="fleet-settings-scan-progress" className="space-y-1 text-[var(--taomni-text-muted)]">
      <p>{t("orchestration.importProgress", { bytes: progress.committedBytes, batches: progress.batches,
        count: progress.report.recordsUpserted })}</p>
      <p>{t("orchestration.importSkipped", { bad: progress.report.malformedLinesSkipped ?? 0,
        partial: progress.report.partialLinesDeferred ?? 0, links: progress.report.symlinksSkipped ?? 0 })}</p>
      {progress.phase === "interrupted" && <p role="status">{t("orchestration.importInterrupted")}</p>}
      {resume && <p>{t("orchestration.importResumeHint")}</p>}
    </div>}
    {scan?.cancelFailed && <p role="alert" className="text-[var(--taomni-danger-text)]">
      {t("orchestration.usageScanCancelFailed")}
    </p>}
    {scan?.phase === "failed" && <p role="alert" data-testid="fleet-settings-scan-status"
      className="text-[var(--taomni-danger-text)]">{t(scan.sourceChanged ? "orchestration.importChanged" : "orchestration.usageScanFailed")}</p>}
    {report && <p role="status" data-testid="fleet-settings-scan-status"
      className={report.cancelled ? "text-[var(--taomni-text-muted)]" : "text-[var(--taomni-success-text)]"}>
      {t(report.cancelled ? "orchestration.usageScanCancelled" : "orchestration.usageScanDone", {
        files: report.filesScanned, records: report.recordsUpserted,
      })}
    </p>}
  </div>;
}
