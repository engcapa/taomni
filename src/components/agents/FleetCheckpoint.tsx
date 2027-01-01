import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { watchCheckpoint } from "../../stores/checkpointOwner";
import { quotaReview, type Checkpoint, type QuotaReview } from "../../lib/orchestration/checkpoint";
import { fields } from "../../lib/orchestration/workerOperation";
import { Button } from "../ui/Button";

interface Props {
  current: () => boolean;
  taskId: string;
  repoRoot: string;
  busy: boolean;
  submit: <T>(command: string, params: Record<string, unknown>, format: (data: T) => string, current: () => boolean) => Promise<void>;
}

type Dismissal = { status: "dismissed"; review: string; threadId: string; turnId: string };

export function FleetCheckpoint({ current: owned, taskId, repoRoot, busy, submit }: Props) {
  const t = useT();
  const [checkpoint, setCheckpoint] = useState<Checkpoint>();
  const [review, setReview] = useState<QuotaReview>();
  const [confirmed, setConfirmed] = useState(false);
  const [expired, setExpired] = useState(false);
  const [pending, setPending] = useState<"capture" | "dismiss" | "replace" | "restore">();
  const mounted = useRef(false);
  const cancel = useRef<HTMLButtonElement>(null);
  const opener = useRef<HTMLButtonElement>(null);
  const ticket = useRef(0);
  const stopWatching = useRef<(() => void) | undefined>(undefined);
  const restoreCapture = useRef(false);
  const focusedReview = useRef<string | null>(null);

  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      ticket.current++;
      stopWatching.current?.();
    };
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
  }, [review, busy, checkpoint]);

  useEffect(() => {
    if (!review || pending) return;
    const timer = setTimeout(expire, Math.max(0, review.expiresAtMs - Date.now()));
    return () => clearTimeout(timer);
  }, [review, pending]);

  async function capture(allow?: boolean) {
    if (!mounted.current || !owned() || busy || pending) return;
    if (allow === undefined ? !!review : !review || (allow && !confirmed)) return;
    if (review && !quotaReview(review, { threadId: taskId, turnId: review.turnId })) {
      expire();
      return;
    }
    const target = { threadId: taskId, turnId: review?.turnId ?? crypto.randomUUID() };
    const request = { repoRoot, ...target, ...(review ? { quotaReview: review.review, confirmed: allow } : {}) };
    setExpired(false);
    setConfirmed(false);
    setPending(allow === undefined ? "capture" : allow ? "replace" : "dismiss");
    setCheckpoint(undefined);
    const n = ++ticket.current;
    const current = () => n === ticket.current && mounted.current && owned();
    stopWatching.current?.();
    const publication = allow === false ? undefined : watchCheckpoint(target, review, owned);
    stopWatching.current = publication?.close;
    let published = false;
    await submit<QuotaReview | Checkpoint | Dismissal>("checkpoint.capture", request, (result) => {
      if ("status" in result) {
        if (result.status === "quotaReview" && !review && !publication?.notified() && quotaReview(result, target)) {
          setReview(result);
          return "";
        }
        if (result.status === "dismissed" && allow === false && review && result.review === review.review
          && result.threadId === taskId && result.turnId === target.turnId && Object.keys(result).length === 4) {
          return t("orchestration.checkpointDismissed");
        }
        throw new Error();
      }
      if (!publication?.confirm(result)) throw new Error();
      published = true;
      setCheckpoint(result);
      return t("orchestration.skippedFiles", { count: result.skippedFiles.length })
        + (result.prunedRefs.length ? " · " + t("orchestration.checkpointRetired", { count: result.prunedRefs.length }) : "");
    }, current);
    if (!published) publication?.close();
    if (current()) {
      if (review) setReview(undefined);
      setPending(undefined);
    }
  }

  async function restore() {
    if (!mounted.current || !owned() || !checkpoint || busy || pending) return;
    const n = ++ticket.current;
    const current = () => n === ticket.current && mounted.current && owned();
    setPending("restore");
    let verified = false;
    await submit<{ restoredPath: string }>("checkpoint.restore",
      { repoRoot, treeOid: checkpoint.treeOid, mode: "new_worktree" }, (result) => {
        if (!fields(result, 1) || typeof result.restoredPath !== "string" || !result.restoredPath.trim()
          || /\p{Cc}/u.test(result.restoredPath)) throw new Error();
        verified = true;
        return t("orchestration.receipt", { id: result.restoredPath });
      }, current);
    if (!current()) return;
    setPending(undefined);
    if (!verified) {
      stopWatching.current?.();
      restoreCapture.current = true;
      setCheckpoint(undefined);
    }
  }

  return <div className="min-w-0 space-y-2">
    <Button ref={opener} data-testid="fleet-capture" busy={pending === "capture"} disabled={!!review} onClick={() => void capture()}>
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
        <Button ref={cancel} data-testid="fleet-checkpoint-dismiss" busy={pending === "dismiss"} onClick={() => void capture(false)}>
          {t("orchestration.newRunCancel")}
        </Button>
        <Button data-testid="fleet-checkpoint-replace" variant="danger"
          busy={pending === "replace"} disabled={!confirmed} onClick={() => void capture(true)}>
          {t("orchestration.checkpointReplace")}
        </Button>
      </div>
    </section>}
    {checkpoint && <div>
      <p className="break-all font-mono">{checkpoint.treeOid}</p>
      <Button data-testid="fleet-restore" busy={pending === "restore"} onClick={() => void restore()}>
        {t("orchestration.restore")}
      </Button>
    </div>}
  </div>;
}
