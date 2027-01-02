import { useId, useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import type { RaceArtifactRecord } from "../../lib/orchestration/raceArtifact";
import type { RaceCandidate } from "../../lib/orchestration/raceCandidate";
import {
  checkWinnerCommit, confirmWinnerRecovery, reviewWinnerCommit, reviewWinnerRecovery, saveWinnerCommit,
  type BranchUse, type CommitResult, type CommitScope,
} from "../../lib/orchestration/raceCommit";
import { Button } from "../ui/Button";
import { FleetRaceBranchResult } from "./FleetRaceBranchResult";

export type CommitAccess = {
  registration: RaceArtifactRecord;
  scope: () => CommitScope;
  branchScope?: () => CommitScope;
};

type Props = {
  current: () => boolean;
  preview?: () => Promise<RaceCandidate>;
  commit?: CommitAccess;
};

type Action = "preview" | "check" | "save" | "recover";
type Flight = { controller: AbortController; timer?: number };
type Failure = "preview" | "review" | "check" | "uncertain" | "recoveryReview" | "recoveryUncertain";

// Reopening this winner must not turn an unanswered write into another save.
// No approval, token, receipt or file text is shared across file views.
const checkOnly = new WeakMap<RaceArtifactRecord, "uncertain" | "recovering" | "saved">();

export function FleetRaceCandidate({ current, preview, commit }: Props) {
  const t = useT();
  const help = useId();
  const checkHelp = useId();
  const saveHelp = useId();
  const recoveryHelp = useId();
  const [draft, setDraft] = useState<RaceCandidate>();
  const [receipt, setReceipt] = useState<CommitResult>();
  const [recoveryNotice, setRecoveryNotice] = useState<"uncertain" | "currentlyAbsent">();
  const [verifiedRead, setVerifiedRead] = useState<number>();
  const readSequence = useRef(0);
  const [failure, setFailure] = useState<Failure>();
  const [busy, setBusy] = useState<Action>();
  const active = useRef<Flight | null>(null);
  const restore = useRef<HTMLButtonElement | null>(null);
  const check = useRef<HTMLButtonElement | null>(null);
  const expected = useRef<RaceCandidate | undefined>(undefined);
  const blocked = commit && checkOnly.has(commit.registration);
  const recoverable = preview && commit && receipt?.status === "recoveryAvailable"
    && checkOnly.get(commit.registration) === "uncertain" ? receipt.candidate : undefined;
  const branchUse = (use: BranchUse) => t(use === "free" ? "orchestration.raceBranchFree"
    : use === "inUse" ? "orchestration.raceBranchBusy" : "orchestration.raceBranchUnknown");
  const object = (value: RaceCandidate) => t("orchestration.raceCommitId", { object: value.object });
  const reference = (value: RaceCandidate) => t("orchestration.raceCommitRef", { reference: value.reference });

  useLayoutEffect(() => {
    function forget() {
      const pending = active.current;
      active.current = null;
      window.clearTimeout(pending?.timer);
      pending?.controller.abort();
      restore.current = null;
      expected.current = undefined;
    }
    function hide() {
      forget();
      setDraft(undefined);
      setReceipt(undefined);
      setRecoveryNotice(undefined);
      setVerifiedRead(undefined);
      setFailure(undefined);
      setBusy(undefined);
    }
    function visibility() {
      if (document.hidden) hide();
    }
    document.addEventListener("visibilitychange", visibility);
    window.addEventListener("pagehide", hide);
    return () => {
      document.removeEventListener("visibilitychange", visibility);
      window.removeEventListener("pagehide", hide);
      forget();
    };
  }, []);
  useLayoutEffect(() => {
    if (busy) return;
    const button = restore.current;
    restore.current = null;
    if (button?.isConnected && document.activeElement === document.body) button.focus({ preventScroll: true });
  }, [busy]);

  async function run(action: Action, button: HTMLButtonElement) {
    if (active.current || !current() || document.hidden || (action !== "preview" && !commit)
      || ((action === "preview" || action === "save") && (!preview || (commit && checkOnly.has(commit.registration))))
      || (action === "save" && !draft) || (action === "recover" && !recoverable)) return;
    const flight: Flight = { controller: new AbortController() };
    const live = () => active.current === flight && current() && !document.hidden;
    let reason: Failure = action === "recover" ? "recoveryReview" : action === "save" ? "review" : action;
    let recoverySubmitted = false;
    const finish = (problem?: Failure) => {
      if (!live()) return;
      window.clearTimeout(flight.timer);
      active.current = null;
      flight.controller.abort();
      if (problem && problem !== "preview" && commit) {
        if (!checkOnly.has(commit.registration)) checkOnly.set(commit.registration, "uncertain");
        setDraft(undefined);
        setReceipt(undefined);
      }
      if (restore.current && commit && (recoverySubmitted || (checkOnly.has(commit.registration)
        && (action !== "recover" || problem)))) restore.current = check.current;
      setFailure(problem);
      setBusy(undefined);
    };
    const arm = (ms = 15_000) => {
      window.clearTimeout(flight.timer);
      flight.timer = window.setTimeout(() => finish(reason), ms);
    };
    active.current = flight;
    restore.current = document.activeElement === button ? button : null;
    setBusy(action);
    setFailure(undefined);
    setRecoveryNotice(undefined);
    setVerifiedRead(undefined);
    if (action !== "recover") setReceipt(undefined);
    if (action !== "save") setDraft(undefined);
    arm();
    try {
      if (action === "preview" && preview) {
        const next = await preview();
        if (!live()) return;
        expected.current = next;
        setDraft(next);
      } else if (commit) {
        const { registration, scope } = commit;
        let reply: CommitResult;
        if (action === "save" && draft) {
          const proof = await reviewWinnerCommit(scope(), draft);
          if (!live()) return;
          const remaining = proof.expiresAtMs - Date.now();
          if (remaining <= 0 || checkOnly.has(registration)) return finish(reason);
          arm(remaining);
          const confirmed = await confirmAppDialog({
            signal: flight.controller.signal, danger: true,
            title: t("orchestration.raceCommitTitle"), confirmLabel: t("orchestration.raceCommitSave"),
            message: [t("orchestration.raceCommitScope"),
              t("orchestration.raceCommitBase", { branch: proof.scope.againstRunBase }),
              branchUse(proof.branchUse), t("orchestration.raceBranchObservation"),
              object(proof.candidate), reference(proof.candidate)].join("\n"),
          });
          if (!live()) return;
          if (!confirmed) return finish();
          if (Date.now() >= proof.expiresAtMs || checkOnly.has(registration)) return finish(reason);
          const fresh = scope();
          reason = "uncertain";
          checkOnly.set(registration, "uncertain");
          setDraft(undefined);
          arm();
          reply = await saveWinnerCommit(fresh, proof);
        } else if (action === "recover" && recoverable) {
          const proof = await reviewWinnerRecovery(scope(), recoverable);
          if (!live()) return;
          const remaining = proof.expiresAtMs - Date.now();
          if (remaining <= 0 || checkOnly.get(registration) !== "uncertain") return finish(reason);
          arm(remaining);
          const confirmed = await confirmAppDialog({
            signal: flight.controller.signal, danger: true,
            title: t("orchestration.raceCommitRecoveryTitle"), confirmLabel: t("orchestration.raceCommitRecoveryConfirm"),
            message: [t("orchestration.raceCommitRecoveryScope"),
              t("orchestration.raceCommitBase", { branch: proof.scope.againstRunBase }),
              object(proof.candidate), reference(proof.candidate)].join("\n"),
          });
          if (!live()) return;
          if (!confirmed) return finish();
          if (Date.now() >= proof.expiresAtMs || checkOnly.get(registration) !== "uncertain") return finish(reason);
          const fresh = scope();
          reason = "recoveryUncertain";
          // Retain only the readback fence across views, not the approval.
          // A lost recovery acknowledgement cannot imply the old save never ran.
          checkOnly.set(registration, "recovering");
          recoverySubmitted = true;
          setReceipt(undefined);
          arm();
          reply = await confirmWinnerRecovery(fresh, proof);
        } else {
          reply = await checkWinnerCommit(scope(), expected.current);
        }
        if (!live()) return;
        const prior = checkOnly.get(registration);
        const notSaved = reply.status === "absent" || reply.status === "recoveryClosed";
        if (prior === "saved" && (notSaved || reply.status === "recoveryAvailable")) return finish("check");
        if (reply.status === "absent" || reply.status === "recoveryClosed") {
          checkOnly.delete(registration);
        } else if (prior !== "saved" && (prior !== "recovering" || reply.status !== "uncertain")) {
          checkOnly.set(registration, reply.status === "recoveryAvailable" ? "uncertain" : reply.status);
        }
        if (prior === "recovering" && reply.status === "absent") setRecoveryNotice("currentlyAbsent");
        if ((prior === "recovering" || recoverySubmitted) && reply.status === "uncertain") setRecoveryNotice("uncertain");
        expected.current = reply.candidate;
        setReceipt(reply);
        if (action === "check" && reply.status === "saved") setVerifiedRead(++readSequence.current);
      }
      finish();
    } catch {
      finish(reason);
    }
  }

  const resultKey = receipt?.status === "recoveryClosed" ? "orchestration.raceCommitRecovered"
    : recoveryNotice === "currentlyAbsent" ? "orchestration.raceCommitRecoveryCurrentlyAbsent"
    : recoveryNotice === "uncertain" ? "orchestration.raceCommitRecoveryUncertain"
    : receipt?.status === "saved" ? "orchestration.raceCommitSaved"
    : receipt?.status === "absent" ? "orchestration.raceCommitAbsent"
    : receipt?.status === "recoveryAvailable" ? "orchestration.raceCommitRecoveryAvailable"
    : "orchestration.raceCommitUncertain";

  return <div className="min-w-0 space-y-1">
    {commit && <>
      <p id={checkHelp} className="text-[var(--taomni-text-muted)]">
        {t("orchestration.raceCommitCheckHelp")}{!preview && <> {t("orchestration.raceCommitCheckMoved")}</>}
      </p>
      <Button ref={check} data-testid="fleet-race-commit-check" aria-describedby={checkHelp}
        disabled={!!busy} busy={busy === "check"} onClick={(event) => void run("check", event.currentTarget)}>
        {t("orchestration.raceCommitCheck")}
      </Button>
      {receipt && <div role="status" data-testid="fleet-race-commit-receipt" className="space-y-1">
        <p data-testid="fleet-race-commit-result">{t(resultKey)}</p>
        {receipt.status === "absent" && !recoveryNotice && <p>{t("orchestration.raceCommitAbsenceObservation")}</p>}
        <p data-testid="fleet-race-branch-use">{branchUse(receipt.branchUse)}</p>
        <p>{t("orchestration.raceBranchObservation")}</p>
        {(receipt.status === "saved" || receipt.status === "recoveryAvailable") && <div className="taomni-mono select-text break-all" dir="ltr">
          <p>{object(receipt.candidate)}</p>
          <p>{reference(receipt.candidate)}</p>
        </div>}
      </div>}
    </>}
    {verifiedRead !== undefined && commit?.branchScope && receipt?.status === "saved"
      && <FleetRaceBranchResult key={verifiedRead} scope={commit.branchScope} candidate={receipt.candidate} current={current} />}
    {recoverable && <>
      <p id={recoveryHelp} className="text-[var(--taomni-text-muted)]">{t("orchestration.raceCommitRecoveryScope")}</p>
      <Button data-testid="fleet-race-commit-recover" aria-describedby={recoveryHelp} busy={busy === "recover"} disabled={!!busy}
        onClick={(event) => void run("recover", event.currentTarget)}>{t("orchestration.raceCommitRecoveryReview")}</Button>
    </>}
    {failure && <p role="alert" data-testid={failure === "preview" ? undefined : "fleet-race-commit-result"}>
      {t(failure === "preview" ? "orchestration.raceDraftFailed" : failure === "check" ? "orchestration.raceCommitCheckFailed"
        : failure === "review" ? "orchestration.raceCommitReviewFailed"
        : failure === "recoveryReview" ? "orchestration.raceCommitRecoveryFailed"
        : failure === "recoveryUncertain" ? "orchestration.raceCommitRecoveryUncertain" : "orchestration.raceCommitUncertain")}
    </p>}
    {preview && !blocked && <>
      <p id={help} className="text-[var(--taomni-text-muted)]">{t("orchestration.raceDraftHelp")}</p>
      <Button data-testid="fleet-race-draft-check" aria-describedby={help} busy={busy === "preview"} disabled={!!busy}
        onClick={(event) => void run("preview", event.currentTarget)}>{t("orchestration.raceDraftCheck")}</Button>
    </>}
    {draft && <div data-testid="fleet-race-draft" className="space-y-1">
      <p role="status">{t("orchestration.raceDraftStatus")}</p>
      <dl className="grid min-w-0 grid-cols-1 gap-1">
        {[
          [t("orchestration.raceDraftParent"), draft.parent],
          [t("orchestration.raceDraftTree"), draft.tree],
          [t("orchestration.raceDraftObject"), draft.object],
          [t("orchestration.raceDraftRef"), draft.reference],
          [t("orchestration.raceDraftIdentity"), draft.author],
          [t("orchestration.raceDraftDate"), new Date(draft.timestamp * 1000).toISOString()],
          [t("orchestration.raceDraftMessage"), draft.subject],
        ].map(([title, value]) => <div key={title}>
          <dt className="text-[var(--taomni-text-muted)]">{title}</dt>
          <dd className="taomni-mono select-text break-all" dir="ltr">{value}</dd>
        </div>)}
      </dl>
    </div>}
    {preview && draft && commit && !blocked && <>
      <p id={saveHelp} className="text-[var(--taomni-text-muted)]">{t("orchestration.raceCommitScope")}</p>
      <Button variant="primary" data-testid="fleet-race-commit-save" aria-describedby={saveHelp}
        disabled={!!busy} busy={busy === "save"} onClick={(event) => void run("save", event.currentTarget)}>
        {t("orchestration.raceCommitSave")}
      </Button>
    </>}
  </div>;
}
