import { useDownloadDisplay } from "./useDownloadDisplay";
import { useMemo, useState } from "react";
import { AlertCircle, Download, FolderOpen, Pause, Play, RefreshCw, Trash2, X } from "lucide-react";
import { useT } from "../../lib/i18n";
import type { BrowserDownloadTask } from "../../lib/ipc/browser";
import { hostLabel } from "../../lib/browser/url";
import { runBrowserAction, useBrowserStore } from "../../stores/browserStore";
import { Modal } from "../ui/Modal";
import { Button } from "../ui/Button";
import { browserErrorText, formatBytes, formatEta } from "./browserUi";

const TERMINAL_STATES = new Set(["completed", "cancelled", "failed"]);

function taskStateLabel(task: BrowserDownloadTask, t: ReturnType<typeof useT>): string {
  return t(`browser.downloadsState.${task.state}`);
}

function taskProgress(task: BrowserDownloadTask): { known: boolean; percent: number } {
  const total = task.totalBytes;
  if (total !== null && total > 0) {
    const percent = typeof task.percent === "number" ? task.percent : Math.min(100, (task.receivedBytes / total) * 100);
    return { known: true, percent: Math.max(0, Math.min(100, percent)) };
  }
  return { known: false, percent: 0 };
}

export function BrowserDownloadsPanel() {
  const t = useT();
  const tasks = useBrowserStore((s) => s.snapshot?.downloads ?? []);
  const tabs = useBrowserStore((s) => s.snapshot?.group.tabs ?? []);
  const [confirm, setConfirm] = useState<{ kind: "cancel" | "cleanup"; task: BrowserDownloadTask } | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  const display=useDownloadDisplay();
  const toggle=<><label><input type="checkbox" data-testid="browser-download-show-completed" checked={display.show} disabled={!display.enabled} onChange={e=>void display.change(e.target.checked)}/>{t("browser.identityShowCompleted")}</label>{display.error&&<p role="status">{t("browser.identityDisplayUnavailable")}</p>}</>;
  const sorted = useMemo(() => tasks.filter(task=>display.show||task.state!=="completed").sort((a,b)=>b.updatedAt-a.updatedAt), [tasks,display.show]);

  const act = async (key: string, run: () => Promise<unknown>) => {
    if (busy) return;
    setBusy(key);
    try {
      await run();
    } catch {
      // Failure notices are emitted by the store.
    } finally {
      setBusy(null);
    }
  };

  const confirmCancel = async (deletePartial: boolean) => {
    if (!confirm) return;
    const task = confirm.task;
    setConfirm(null);
    await act(`cancel-${task.id}`, async () => {
      await runBrowserAction({ type: "download.cancel", taskId: task.id });
      if (deletePartial) await runBrowserAction({ type: "download.cleanup", taskId: task.id });
    });
  };

  const confirmCleanup = async () => {
    if (!confirm) return;
    const task = confirm.task;
    setConfirm(null);
    await act(`cleanup-${task.id}`, () => runBrowserAction({ type: "download.cleanup", taskId: task.id }));
  };

  const returnToSource = (task: BrowserDownloadTask) => {
    if (!task.tabId) return;
    const tab = tabs.find((item) => item.id === task.tabId);
    if (!tab) return;
    void import("./browserCommands").then(({ executeBrowserCommand }) => executeBrowserCommand("selectTab", { source: "downloads", tabId: tab.id }));
  };

  if (sorted.length === 0) {
    return (
      <div className="browser-panel-empty" data-testid="browser-downloads-empty">
        {toggle}
        <Download size={26} aria-hidden="true" />
        <strong>{t("browser.downloadsEmpty")}</strong>
        <span>{t("browser.downloadsEmptyHint")}</span>
      </div>
    );
  }

  return (
    <>
      {toggle}
      {sorted.map((task) => {
        const progress = taskProgress(task);
        const terminal = TERMINAL_STATES.has(task.state);
        const source = task.displayHost || hostLabel(task.targetPath ?? "");
        const canReveal = !!task.targetPath && (task.state === "completed" || task.state === "failed" || task.state === "cancelled");
        return (
          <article
            key={task.id}
            className="browser-download-row"
            data-testid="browser-download-task"
            data-task-id={task.id}
            data-file-name={task.fileName}
            data-transport={task.transport}
            data-state={task.state}
          >
            <div className="browser-download-head">
              <span className="browser-download-name" data-testid="browser-download-name">{task.fileName}</span>
              <span className="browser-download-state" data-testid="browser-download-state">{taskStateLabel(task, t)}</span>
            </div>
            {source && (
              <div className="browser-download-meta">
                <span>{t("browser.downloadFromLabel")}: <bdi dir="ltr">{source}</bdi></span>
              </div>
            )}
            <div className="browser-download-meta">
              {task.totalBytes !== null ? (
                <>
                  <span data-testid="browser-download-bytes">
                    {t("browser.downloadReceived", { received: formatBytes(task.receivedBytes), total: formatBytes(task.totalBytes) })}
                  </span>
                  <span data-testid="browser-download-percent">{t("browser.downloadPercent", { percent: Math.round(progress.percent) })}</span>
                </>
              ) : (
                <span data-testid="browser-download-bytes">
                  {t("browser.downloadReceivedUnknown", { received: formatBytes(task.receivedBytes) })}
                </span>
              )}
              {!terminal && typeof task.bytesPerSecond === "number" && task.bytesPerSecond > 0 && (
                <span data-testid="browser-download-rate">{t("browser.downloadRate", { rate: formatBytes(task.bytesPerSecond) })}</span>
              )}
              {!terminal && typeof task.etaSeconds === "number" && task.etaSeconds >= 0 && (
                <span data-testid="browser-download-eta">{t("browser.downloadEta", { time: formatEta(t, task.etaSeconds) })}</span>
              )}
            </div>
            {task.state === "downloading" || task.state === "connecting" || task.state === "verifying" || task.state === "pausing" || task.state === "cancelling" || task.state === "paused" ? (
              <div
                className="browser-progress"
                data-testid="browser-download-progress"
                data-indeterminate={task.totalBytes === null || undefined}
                role="progressbar"
                aria-label={t("browser.downloadProgressLabel")}
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuenow={task.totalBytes !== null ? Math.round(progress.percent) : undefined}
              >
                {task.totalBytes !== null && (
                  <div className="browser-progress-bar" style={{ width: `${progress.percent}%` }} />
                )}
              </div>
            ) : null}
            {task.totalBytes === null && !terminal && (
              <div className="browser-download-hint">{t("browser.downloadIndeterminate")}</div>
            )}
            {task.transport === "engine-managed" && !terminal && task.state !== "needsSource" && (
              <div className="browser-download-hint">{t("browser.downloadNativeResponseHint")}</div>
            )}
            {task.restarted && <div className="browser-download-hint" data-testid="browser-download-restarted">{t("browser.downloadRestarted")}</div>}
            {task.routeChanged && <div className="browser-download-hint" data-testid="browser-download-route-changed">{t("browser.downloadRouteChanged")}</div>}
            {task.state === "restartRequired" && (
              <div className="browser-download-hint" data-testid="browser-download-restart-required">{t("browser.downloadRestartRequired")}</div>
            )}
            {task.state === "needsSource" && (
              <div className="browser-download-hint" data-testid="browser-download-needs-source">{t("browser.downloadNeedsSource")}</div>
            )}
            {task.error && (
              <div className="browser-download-error" role="alert" data-testid="browser-download-error">
                <AlertCircle size={14} aria-hidden="true" />
                <span>{task.error.detailId === "download-origin-mark-failed"
                  ? t("browser.downloadOriginMarkFailed") : browserErrorText(task.error, t)}</span>
              </div>
            )}
            <div className="browser-download-actions">
              {(task.state === "downloading" || task.state === "connecting" || task.state === "verifying") && task.canPause && (
                <Button
                  data-testid="browser-download-pause"
                  disabled={busy !== null}
                  onClick={() => void act(`pause-${task.id}`, () => runBrowserAction({ type: "download.pause", taskId: task.id }))}
                >
                  <Pause className="mr-1 size-3.5" aria-hidden="true" />{t("browser.downloadPause")}
                </Button>
              )}
              {task.state === "paused" && task.canResume && (
                <Button
                  variant="primary"
                  data-testid="browser-download-resume"
                  disabled={busy !== null}
                  onClick={() => void act(`resume-${task.id}`, () => runBrowserAction({ type: "download.resume", taskId: task.id }))}
                >
                  <Play className="mr-1 size-3.5" aria-hidden="true" />{t("browser.downloadResume")}
                </Button>
              )}
              {task.canCancel && !terminal && (
                <Button data-testid="browser-download-cancel" disabled={busy !== null} onClick={() => setConfirm({ kind: "cancel", task })}>
                  <X className="mr-1 size-3.5" aria-hidden="true" />{t("browser.downloadCancel")}
                </Button>
              )}
              {task.canRetry && (
                <Button
                  variant="primary"
                  data-testid="browser-download-retry"
                  disabled={busy !== null}
                  onClick={() => void act(`retry-${task.id}`, () => runBrowserAction({ type: "download.retry", taskId: task.id }))}
                >
                  <RefreshCw className="mr-1 size-3.5" aria-hidden="true" />{t("browser.downloadRetry")}
                </Button>
              )}
              {task.canCleanup && (
                <Button data-testid="browser-download-cleanup" disabled={busy !== null} onClick={() => setConfirm({ kind: "cleanup", task })}>
                  <Trash2 className="mr-1 size-3.5" aria-hidden="true" />{t("browser.downloadCleanup")}
                </Button>
              )}
              {task.state === "needsSource" && task.tabId && (
                <Button variant="primary" data-testid="browser-download-needs-source-action" onClick={() => returnToSource(task)}>
                  {t("browser.downloadNeedsSourceAction")}
                </Button>
              )}
              {canReveal && (
                <Button
                  data-testid="browser-download-reveal"
                  disabled={busy !== null}
                  onClick={() => void act(`reveal-${task.id}`, () => runBrowserAction({ type: "download.reveal", taskId: task.id }))}
                >
                  <FolderOpen className="mr-1 size-3.5" aria-hidden="true" />{t("browser.downloadReveal")}
                </Button>
              )}
              {(terminal || task.state === "restartRequired" || task.state === "needsSource") && (
                <Button
                  data-testid="browser-download-remove"
                  disabled={busy !== null}
                  onClick={() => void act(`remove-${task.id}`, () => runBrowserAction({ type: "download.removeRecord", taskId: task.id }))}
                >
                  {t("browser.downloadRemoveRecord")}
                </Button>
              )}
            </div>
          </article>
        );
      })}

      {confirm?.kind === "cancel" && (
        <Modal
          title={t("browser.downloadCancelTitle")}
          testId="browser-download-cancel-dialog"
          initialFocus='[data-testid="browser-download-cancel-stay"]'
          onCancel={() => setConfirm(null)}
          footer={(
            <>
              <Button data-testid="browser-download-cancel-keep" onClick={() => void confirmCancel(false)}>
                {t("browser.downloadCancelKeep")}
              </Button>
              <Button variant="danger" data-testid="browser-download-cancel-delete" onClick={() => void confirmCancel(true)}>
                {t("browser.downloadCancelAndDelete")}
              </Button>
              <Button variant="primary" data-testid="browser-download-cancel-stay" onClick={() => setConfirm(null)}>
                {t("browser.downloadCancelStay")}
              </Button>
            </>
          )}
        >
          <p className="browser-dialog-note">{t("browser.downloadCancelBody")}</p>
          <p className="browser-dialog-note"><strong>{confirm.task.fileName}</strong></p>
        </Modal>
      )}

      {confirm?.kind === "cleanup" && (
        <Modal
          title={t("browser.downloadCleanupTitle")}
          testId="browser-download-cleanup-dialog"
          initialFocus='[data-testid="browser-download-cleanup-cancel"]'
          onCancel={() => setConfirm(null)}
          footer={(
            <>
              <Button data-testid="browser-download-cleanup-confirm" variant="danger" onClick={() => void confirmCleanup()}>
                {t("browser.downloadCleanupConfirm")}
              </Button>
              <Button variant="primary" data-testid="browser-download-cleanup-cancel" onClick={() => setConfirm(null)}>
                {t("browser.cancel")}
              </Button>
            </>
          )}
        >
          <p className="browser-dialog-note">{t("browser.downloadCleanupBody", { name: confirm.task.fileName })}</p>
        </Modal>
      )}
    </>
  );
}
