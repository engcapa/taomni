import { useId, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { CheckCircle2, Info } from "lucide-react";
import { Button } from "../../ui/Button";
import { Modal } from "../../ui/Modal";
import { restoreKind } from "../../../lib/backupRestore";
import { basename } from "../../../lib/filePaths";
import { getLocale, useT } from "../../../lib/i18n";
import type { RestoreDialogState } from "./useBackupRestore";

export function BackupRestoreDialog({
  review, vaultState, restoring, dismiss, setArchivePassword, setVaultPassword, unlock, confirm, retryRestart,
}: RestoreDialogState) {
  const t = useT();
  const { path, manifest, phase, error, archivePassword, vaultPassword } = review;
  const archiveName = basename(path);
  const [confirmation, setConfirmation] = useState("");
  const [accepted, setAccepted] = useState<string>();
  const resume = manifest?.agentStagingRecovery;
  const acceptedId = resume && accepted === resume.id ? accepted : undefined;
  const password = useRef<HTMLInputElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const restart = useRef<HTMLButtonElement>(null);
  const errorId = useId();
  const hintId = useId();
  const noticeId = useId();
  const kind = manifest && restoreKind(manifest);
  const verifyOnly = kind === "verify";
  const stale = phase === "stale";
  const verified = phase === "verified";
  const retry = phase === "restart-failed";
  const agentRetry = retry && !!review.agentOwner;
  const submitted = agentRetry || phase === "invalid" && (error === "orchestration.agentRestoreUnconfirmed"
    || error === "orchestration.agentRestoreStagedInterrupted" || error === "orchestration.agentRestoreRestartIssued");
  const submitting = phase === "submitting";
  const waiting = phase === "staged" || phase === "restarting";
  const locked = submitting || waiting;
  const externalBusy = restoring && phase === "ready";
  const vaultPasswordError = error === "backupSettings.vaultBadPassword" || error === "backupSettings.vaultPasswordRequired";
  const archivePasswordError = error === "backupSettings.badArchivePassword";
  const canConfirm = phase === "ready" && !externalBusy && !!archiveName && confirmation === archiveName && (!resume || !!acceptedId);
  const notice = !stale && !locked && !retry && !externalBusy && (
    verified ? "backupReview.verified" :
    verifyOnly ? "backupReview.notice" : kind === "mixed" ? "coreDocuments.mixedRestore" : null
  );

  // Inspection removes the password field. Restore focus when the returned
  // challenge or terminal action is mounted, before the alert is visible.
  useLayoutEffect(() => {
    if (phase === "invalid" || agentRetry) {
      setConfirmation("");
      setAccepted(undefined);
    }
    if (verified || stale || phase === "invalid") cancel.current?.focus();
    else if (retry) restart.current?.focus();
    else if (phase === "password" || (phase === "ready" && error)) password.current?.focus();
  }, [phase, verified, stale, retry, agentRetry, error]);

  function verifyOnEnter(event: KeyboardEvent<HTMLInputElement>) {
    // Destructive restoration still requires an explicit button activation.
    if (event.key !== "Enter" || !verifyOnly || !canConfirm) return;
    event.preventDefault();
    if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
    void confirm(confirmation, acceptedId);
  }

  const title = verified ? "backupReview.verifiedTitle" :
    verifyOnly ? "backupReview.title" : "backupSettings.restoreModalTitle";
  return <Modal title={t(title)} testId="backup-restore-dialog" tone={verified ? "success" : "default"}
    initialFocus='[data-testid="backup-restore-cancel"]' onCancel={dismiss}
    footer={<>
      <Button ref={cancel} data-testid="backup-restore-cancel" disabled={locked}
        aria-describedby={stale || submitted ? errorId : verified ? noticeId : undefined} onClick={dismiss}>
        {t(verified || submitted ? "backupReview.close" : "common.cancel")}
      </Button>
      {retry && <Button ref={restart} aria-describedby={agentRetry ? errorId : undefined}
        onClick={() => void retryRestart()}>{t("update.restartNow")}</Button>}
      {manifest && !verified && <Button variant={verifyOnly ? "primary" : "danger"}
        data-testid="backup-restore-confirm" busy={submitting} disabled={!canConfirm}
        aria-describedby={stale ? errorId : notice ? `${hintId} ${noticeId}` : hintId}
        onClick={() => void confirm(confirmation, acceptedId)}>
        {t(verifyOnly ? "backupReview.confirm" : "backupSettings.confirmRestoreAndRestart")}
      </Button>}
    </>}>
    <div className="space-y-3">
      {manifest && !verifyOnly && !stale && <p className="rounded border border-ui-warning-border bg-ui-warning-surface p-3 text-ui-warning">
        {t("backupSettings.restoreModalWarning")}
      </p>}
      {error && (!retry || agentRetry) &&
        <p id={errorId} role="alert" data-testid="backup-restore-error" className="rounded border border-ui-danger-border bg-ui-danger-surface p-2 text-ui-danger">
          {/^(backupSettings|coreDocuments|backupReview|orchestration)\./.test(error) ? t(error) : error}
        </p>}
      {error === "orchestration.windowsStagingReview" &&
        <div className="space-y-2 text-ui-small" data-testid="backup-agent-staging-help">
          <code className="select-text break-all">{'taomni-cli orchestration profile-privacy --agent-staging --profile-dir "<data-directory>" --json'}</code>
          <p>{t("orchestration.windowsStagingScope")}</p>
          <p>{t("orchestration.windowsStagingConsent")}</p>
          <p>{t("orchestration.windowsStagingNext")}</p>
        </div>}
      {error === "orchestration.windowsSafetyCopyReview" &&
        <div className="space-y-2 text-ui-small" data-testid="backup-agent-safety-help">
          <code className="select-text break-all">{'taomni-cli orchestration profile-privacy --agent-safety-copy --profile-dir "<data-directory>" --json'}</code>
          <p>{t("orchestration.windowsSafetyCopyScope")}</p>
          <p>{t("orchestration.windowsSafetyCopyConfirm")}</p>
        </div>}
      {submitting && <p role="status">{t(verifyOnly ? "backupReview.verifying" : "backupReview.staging")}</p>}
      {externalBusy && <p role="status">{t("backupReview.busy")}</p>}
      {notice && <p id={noticeId} role="status" data-result={verified ? "verified" : undefined}
        className={verified ? "flex items-start gap-2 rounded border border-ui-success-border bg-ui-success-surface p-2 text-ui-success" :
          "flex items-start gap-2 rounded border border-ui-warning-border bg-ui-warning-surface p-2 text-ui-warning"}>
        {verified ? <CheckCircle2 className="mt-0.5 size-4 shrink-0" aria-hidden /> :
          <Info className="mt-0.5 size-4 shrink-0" aria-hidden />}
        <span>{t(notice)}</span>
      </p>}
      {phase === "inspecting" && <p role="status">{t("backupSettings.inspecting")}</p>}
      {manifest && <>
        {manifest.agentRestoreReview && <p data-testid="backup-agent-review-scope"
          className="text-ui-small text-theme-muted">{t("orchestration.agentRestoreReview")}</p>}
        <p className="break-words text-theme-muted">{t("backupSettings.provenance", {
          source: manifest.provenance ? `${manifest.provenance.deviceName} · ${manifest.provenance.deviceId}` : t("backupSettings.unknownSource"),
        })}{!verifyOnly && t("backupSettings.restoreIdentityHint")}</p>
        <dl className="grid grid-cols-2 gap-2 rounded border border-theme-border bg-theme-surface p-3">
          <div><dt className="text-theme-muted">{t("backupSettings.archiveVersion")}</dt><dd>{manifest.appVersion}</dd></div>
          <div><dt className="text-theme-muted">{t("backupSettings.scopeLabel")}</dt><dd>{manifest.backupScope}</dd></div>
          <div><dt className="text-theme-muted">{t("backupSettings.archiveDate")}</dt><dd>{new Date(manifest.createdAt).toLocaleString(getLocale())}</dd></div>
          <div>
            <dt className="text-theme-muted">{t("backupSettings.archiveFilesCount")}</dt>
            <dd>{manifest.files.length === 1
              ? t("backupReview.oneFile")
              : t("backupSettings.filesCount", { count: manifest.files.length })}</dd>
          </div>
        </dl>
        <ul data-testid="backup-restore-files" className="max-h-36 overflow-y-auto rounded border border-theme-border p-2 font-mono text-ui-small">
          {manifest.files.map((file) => <li key={file.path} className="flex justify-between gap-2">
            <span className="break-all">{file.path}</span><span className="shrink-0">{(file.sizeBytes / 1024).toFixed(1)} KB</span>
          </li>)}
        </ul>
        {resume && <section className="space-y-2 rounded border border-ui-warning-border bg-ui-warning-surface p-2"
          data-testid="backup-agent-resume">
          <p>{t("orchestration.agentStagingFound", { files: resume.files, bytes: resume.bytes })}</p>
          <label className="flex min-h-6 items-start gap-2">
            <input type="checkbox" data-testid="backup-agent-resume-consent" className="taomni-checkbox"
              checked={!!acceptedId} disabled={locked || stale || retry} onChange={(e) => setAccepted(e.target.checked ? resume.id : undefined)} />
            {t("orchestration.agentStagingApprove")}
          </label>
        </section>}
        {!verified && <>
          <label className="block"><span id={hintId} className="break-words">
            {t(verifyOnly ? "backupReview.name" : "backupSettings.typeArchiveName", { name: archiveName })}
          </span>
            <input className="taomni-input mt-1 w-full" value={confirmation} disabled={locked || stale || retry}
              data-testid="backup-restore-name" autoComplete="off" spellCheck={false}
              onKeyDown={verifyOnEnter} onChange={event => setConfirmation(event.target.value)} />
          </label>
          {vaultState !== "empty" ? <>
            <label className="block">{t("backupSettings.restoreVaultPasswordLabel")}
              <input ref={password} type="password" className="taomni-input mt-1 w-full" disabled={locked || stale || retry}
                autoComplete="current-password" required aria-invalid={vaultPasswordError || undefined}
                aria-describedby={vaultPasswordError ? errorId : undefined}
                data-testid="backup-restore-vault-password" value={vaultPassword}
                onChange={event => setVaultPassword(event.target.value)} onKeyDown={verifyOnEnter}
                placeholder={t(verifyOnly ? "backupReview.passwordPlaceholder" : "backupSettings.restoreVaultPasswordPh")} />
            </label>
            <p className="text-ui-small text-theme-muted">{t(verifyOnly ? "backupReview.passwordHint" : "backupSettings.restoreVaultPasswordHint")}</p>
          </> : !verifyOnly && <p className="text-ui-small text-theme-muted">{t("backupSettings.vaultEmptyNotice")}</p>}
        </>}
      </>}
      {phase === "password" && <form className="space-y-2" onSubmit={event => {
        event.preventDefault();
        void unlock();
      }}>
        <label className="block">{t("backupSettings.inputPasswordForDecrypt")}
          <input ref={password} type="password" data-testid="backup-restore-password" value={archivePassword}
            required aria-invalid={archivePasswordError || undefined} aria-describedby={archivePasswordError ? errorId : undefined}
            onKeyDown={event => {
              if (event.key === "Enter" && (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229)) {
                event.preventDefault();
              }
            }}
            className="taomni-input mt-1 w-full" onChange={event => setArchivePassword(event.target.value)}
            placeholder={t("backupSettings.archivePasswordPh")} />
        </label>
        <Button type="submit" data-testid="backup-restore-unlock" disabled={!archivePassword}>{t("backupSettings.unlockAndVerify")}</Button>
      </form>}
      {retry && !agentRetry && <p role="alert" className="text-ui-danger">{t("backupSettings.restartError", { reason: error ?? "" })}</p>}
      {waiting && <p role="status" data-testid="backup-restore-staged" className="rounded border border-ui-success-border bg-ui-success-surface p-2 text-ui-success">
        {t("backupSettings.restoreStagedSuccess")}
      </p>}
    </div>
  </Modal>;
}
