import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { quotaReview, validCapture, type Checkpoint, type QuotaReview } from "../../lib/orchestration/checkpoint";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

interface Props {
  generation: string;
  runId: string;
  taskId: string;
  repoRoot: string;
  epoch: number;
  busy: boolean;
  submit: <T>(command: string, params: Record<string, unknown>, format: (data: T) => string, current: () => boolean) => Promise<void>;
}

type Dismissal = { status: "dismissed"; review: string; threadId: string; turnId: string };

export function FleetCheckpoint({ generation, runId, taskId, repoRoot, epoch, busy, submit }: Props) {
  const t = useT();
  const [checkpoint, setCheckpoint] = useState<Checkpoint>();
  const [review, setReview] = useState<QuotaReview>();
  const [confirmed, setConfirmed] = useState(false);
  const [expired, setExpired] = useState(false);
  const mounted = useRef(false);
  const cancel = useRef<HTMLButtonElement>(null);
  const opener = useRef<HTMLButtonElement>(null);
  const ticket = useRef(0);
  const restoreCapture = useRef(false);
  const focusedReview = useRef<string | null>(null);

  function live() {
    const vault = useVaultStore.getState();
    const fleet = useOrchestrationStore.getState();
    return mounted.current && fleet.generation === generation && fleet.windowLabel === "main" && fleet.connected
      && fleet.capabilities.includes("run.tools") && fleet.tasks.some((item) => item.id === taskId && item.runId === runId)
      && fleet.runs.some((row) => row.id === runId && row.projectId === repoRoot && row.state !== "frozen" && row.state !== "archived")
      && vault.state !== "locked" && !vault.requiresUnlock && !vault.transitionPending && vault.securityEpoch === epoch;
  }

  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; ticket.current++; };
  }, []);

  function expire() {
    setExpired(true);
    setReview(undefined);
    setConfirmed(false);
  }

  // The containing fieldset is disabled until the IPC request completes.
  // Move focus only after React has committed both the controls and that state.
  useLayoutEffect(() => {
    if (busy) return;
    if (review) {
      if (focusedReview.current !== review.review) {
        cancel.current?.focus({ preventScroll: true });
        focusedReview.current = review.review;
      }
      restoreCapture.current = true;
      return;
    }
    focusedReview.current = null;
    if (restoreCapture.current) {
      restoreCapture.current = false;
      const button = opener.current;
      if (button?.isConnected && button.ownerDocument.activeElement === button.ownerDocument.body) {
        button.focus({ preventScroll: true });
      }
    }
  }, [review, busy]);

  useEffect(() => {
    if (!review) return;
    const timer = setTimeout(expire, Math.max(0, review.expiresAtMs - Date.now()));
    return () => clearTimeout(timer);
  }, [review]);

  async function capture(allow?: boolean) {
    if (!live() || (allow !== undefined && (!review || (allow && !confirmed)))) return;
    if (review && !quotaReview(review, { threadId: taskId, turnId: review.turnId })) {
      expire();
      return;
    }
    const target = { threadId: taskId, turnId: review?.turnId ?? crypto.randomUUID() };
    const request = { repoRoot, ...target, ...(review ? { quotaReview: review.review, confirmed: allow } : {}) };
    setExpired(false);
    setConfirmed(false);
    setReview(undefined);
    setCheckpoint(undefined);
    const n = ++ticket.current;
    const current = () => n === ticket.current && live();
    await submit<QuotaReview | Checkpoint | Dismissal>("checkpoint.capture", request, (result) => {
      if ("status" in result) {
        if (result.status === "quotaReview" && !review && quotaReview(result, target)) {
          setReview(result);
          return "";
        }
        if (result.status === "dismissed" && allow === false && review && result.review === review.review
          && result.threadId === taskId && result.turnId === target.turnId && Object.keys(result).length === 4) {
          return t("orchestration.checkpointDismissed");
        }
        throw new Error();
      }
      if (allow === false || !validCapture(result, target, review)) throw new Error();
      setCheckpoint(result);
      return t("orchestration.skippedFiles", { count: result.skippedFiles.length })
        + (result.prunedRefs.length ? " · " + t("orchestration.checkpointRetired", { count: result.prunedRefs.length }) : "");
    }, current);
  }

  return <div className="min-w-0 space-y-2">
    <Button ref={opener} data-testid="fleet-capture" disabled={!!review} onClick={() => void capture()}>
      {t("orchestration.capture")}
    </Button>
    {expired && <p role="alert">{t("orchestration.checkpointChanged")}</p>}
    {review && <section data-testid="fleet-checkpoint-quota" className="min-w-0 space-y-2 break-all">
      <p>{t("orchestration.checkpointLimits", { quota: review.quota, repo: review.repoQuota })}</p>
      <p>{t("orchestration.checkpointReplacing", { count: review.candidates.length })}</p>
      <ul>{review.candidates.map((old) => <li key={old.refName}>
        {new Date(old.createdAtMs).toLocaleString()} · {old.refName} · {old.treeOid}
      </li>)}</ul>
      <p>{t("orchestration.checkpointNew")} · {review.refName} · {review.treeOid}</p>
      <label className="flex min-h-6 items-center gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="fleet-checkpoint-consent"
          checked={confirmed} onChange={(e) => setConfirmed(e.target.checked)} />
        {t("orchestration.checkpointConsent")}
      </label>
      <div className="flex flex-wrap gap-2">
        <Button ref={cancel} data-testid="fleet-checkpoint-dismiss" onClick={() => void capture(false)}>
          {t("orchestration.newRunCancel")}
        </Button>
        <Button data-testid="fleet-checkpoint-replace" variant="danger" disabled={!confirmed} onClick={() => void capture(true)}>
          {t("orchestration.checkpointReplace")}
        </Button>
      </div>
    </section>}
    {checkpoint && <div>
      <p className="break-all font-mono">{checkpoint.treeOid}</p>
      <Button data-testid="fleet-restore" onClick={() => {
        if (live()) void submit<{ restoredPath: string }>("checkpoint.restore",
          { repoRoot, treeOid: checkpoint.treeOid, mode: "new_worktree" }, (r) => {
            if (typeof r.restoredPath !== "string" || !r.restoredPath.trim()) throw new Error();
            return t("orchestration.receipt", { id: r.restoredPath });
          }, live);
      }}>{t("orchestration.restore")}</Button>
    </div>}
  </div>;
}
