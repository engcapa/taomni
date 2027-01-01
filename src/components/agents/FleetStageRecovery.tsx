import { useLayoutEffect, useRef, useState } from "react";
import { getLocale, useT } from "../../lib/i18n";
import {
  conflictSides, dismissStage, inspectStage, isConflictSide, reviewStage, saveStage, type ConflictSide, type RecoveryOwner,
  stageReadback, stageResultUnknown, type StagePreview, type StageReadback, type StageReceipt, type StageScope, type UnconfirmedStage,
} from "../../lib/orchestration/stageRecovery";
import { listCheckouts, type Inventory } from "../../lib/orchestration/worktreeRecovery";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";
import { stageTimeValid } from "../../lib/orchestration/stageWindow";
import { useStageDeadline } from "./useStageDeadline";
import { FleetCopyReceipt } from "./FleetCopyReceipt";
import type { CheckoutReviewProps } from "./useCheckoutReview";

const needed = ["worktree.recovery", "worktree.retained", "worktree.retainedTree", "worktree.retainedIndex", "worktree.stageRecovery"];
const stageLabels = {
  base: "orchestration.conflictCopyBase",
  ours: "orchestration.conflictCopyOurs",
  theirs: "orchestration.conflictCopyTheirs",
} as const;
const date = (ms: number) => new Date(ms).toLocaleString(getLocale());
type Step = "open" | "next" | "inspect" | "recheck" | "review" | "save";
type Failure = "changed" | "expired" | "blocked" | "unknown" | "unmatched";
const messages = {
  changed: "orchestration.stageCopyChanged", expired: "orchestration.stageCopyExpired",
  blocked: "orchestration.stageCopyBlocked", unknown: "orchestration.stageCopyUnknown",
  unmatched: "orchestration.stageCopyUnmatched",
} as const;

function live({ generation, runId, subscription, epoch, owned }: CheckoutReviewProps, side?: ConflictSide) {
  const state = fleet.getState();
  const auth = vault.getState();
  return owned() && state.connected && state.windowLabel === "main" && !state.loading
    && state.generation === generation && state.subscriptionId === subscription
    && needed.every((s) => state.capabilities.includes(s))
    && (!side || (state.capabilities.includes("worktree.retainedConflicts")
      && state.capabilities.includes("worktree.conflictRecovery")))
    && state.runs.some((r) => r.id === runId && r.state === "archived")
    && auth.securityEpoch === epoch && auth.state === "unlocked" && !auth.requiresUnlock && !auth.transitionPending;
}

export function FleetStageRecovery(props: CheckoutReviewProps & { conflictCopy?: boolean }) {
  const { generation, runId, subscription, disabled, begin } = props;
  const t = useT();
  const title = t(props.conflictCopy ? "orchestration.conflictCopyOpen" : "orchestration.stageCopyOpen");
  const owner: RecoveryOwner = { generation, runId, subscriptionId: subscription };
  const [page, setPage] = useState<Inventory>();
  const [choice, setChoice] = useState("");
  const [side, setSide] = useState<ConflictSide>();
  const heldSide = useRef<ConflictSide | undefined>(undefined);
  const [scope, setScope] = useState<StageScope>();
  const [view, setView] = useState<StagePreview>();
  const [saved, setSaved] = useState<StageReceipt>();
  const [uncertain, setUncertain] = useState<string>();
  const [check, setCheck] = useState<{ original: StageReadback; receiptEpoch?: number }>();
  const [interrupted, setInterrupted] = useState<UnconfirmedStage>();
  const canReconcile = fleet((s) => s.capabilities.includes("worktree.copyReconciliation"));
  const receiptSerial = useRef(0);
  const receiptVersion = receiptSerial.current;
  const [failure, setFailure] = useState<Failure>();
  const [read, setRead] = useState(false);
  const [approved, setApproved] = useState(false);
  const [privateCopy, setPrivateCopy] = useState(false);
  const [busy, setBusy] = useState<Step>();
  const opener = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const active = useRef<Step | undefined>(undefined);
  const token = useRef<StageScope | StagePreview | undefined>(undefined);
  const serial = useRef(0);
  const finish = useRef<(() => void) | undefined>(undefined);
  const restore = useRef(false);
  const expired = useStageDeadline(scope);
  const selected = page?.items.find((row) => row.worktreeId === choice && row.quarantined && row.state === "protected");
  const canLeave = busy !== "save";
  const display = !expired && !!scope && !!view && live(props, side);
  const completed = !!saved || !!failure;
  const receiptOnly = canReconcile && interrupted && live(props, side) ? interrupted : undefined;
  const location = saved?.operationId ?? uncertain ?? (view?.status === "opened" ? view.operationId : undefined);
  const canCheck = !!check && !scope && !receiptOnly && !!failure && live(props, side);

  function discard(ticket?: StageScope | StagePreview, target?: ConflictSide) {
    if (ticket?.review) void dismissStage(owner, ticket, target).catch(() => {});
  }

  function release() {
    const done = finish.current;
    finish.current = undefined;
    done?.();
  }

  function clear() {
    token.current = undefined;
    heldSide.current = undefined;
    setChoice("");
    setScope(undefined);
    setView(undefined);
    setSaved(undefined);
    setUncertain(undefined);
    setCheck(undefined);
    setInterrupted(undefined);
    setRead(false);
    setApproved(false);
    setPrivateCopy(false);
    setFailure(undefined);
  }

  // Back or a failed read returns only to the original unknown result.
  // A new Save requires a separate recovery flow.
  function resetCheck(reason: Failure) {
    clear();
    if (check) {
      setCheck(check);
      setUncertain(check.original.operationId);
    }
    setFailure(reason);
  }

  function lockReceipt() {
    if (active.current || !receiptOnly || !receiptLive()) return;
    const id = ++serial.current;
    active.current = "save";
    setBusy("save");
    return () => {
      if (id !== serial.current) return;
      active.current = undefined;
      setBusy(undefined);
    };
  }

  function leave(back: boolean) {
    if (active.current === "save") return;
    ++serial.current;
    discard(token.current, heldSide.current);
    active.current = undefined;
    setBusy(undefined);
    if (back && check) {
      resetCheck("unknown");
      return;
    }
    clear();
    setSide(undefined);
    if (!back) {
      setPage(undefined);
      restore.current = true;
      release();
    }
  }

  // Receipt-only approval has a separate lifetime. Keep the original
  // uncertain location visible but never renew the grant on a late reply.
  useLayoutEffect(() => fleet.subscribe((state, previous) => {
    const grant = "worktree.copyReconciliation";
    if (previous.capabilities.includes(grant) && !state.capabilities.includes(grant)) {
      receiptSerial.current++;
      setInterrupted(undefined);
    }
  }), []);

  function receiptLive() {
    return receiptVersion === receiptSerial.current && canReconcile && !disabled && live(props, side)
      && fleet.getState().capabilities.includes("worktree.copyReconciliation");
  }

  useLayoutEffect(() => () => {
    ++serial.current;
    if (active.current !== "save") discard(token.current, heldSide.current);
    release();
  }, [generation, runId, subscription, props.epoch]);

  useLayoutEffect(() => {
    if (!expired || active.current === "save") return;
    ++serial.current;
    discard(token.current, heldSide.current);
    active.current = undefined;
    setBusy(undefined);
    resetCheck("expired");
  }, [expired]);

  useLayoutEffect(() => {
    if (busy) return;
    if (page) cancel.current?.focus({ preventScroll: true });
    else if (restore.current) {
      restore.current = false;
      opener.current?.focus();
    }
  }, [busy, page, scope, view, failure, saved]);

  async function act(step: Step) {
    if (active.current || disabled || !live(props, side)) return;
    if (step === "recheck" && !canCheck) return;
    if (scope && (step === "review" || step === "save") && !stageTimeValid(scope)) {
      leave(true);
      setFailure("expired");
      return;
    }
    if (step === "open") {
      const done = begin();
      if (!done) return;
      finish.current = done;
    }
    const request = ++serial.current;
    const current = () => request === serial.current && live(props, side);
    active.current = step;
    setBusy(step);
    try {
      if (step === "open" || step === "next") {
        const result = await listCheckouts(owner, step === "next" ? page : undefined);
        if (current()) {
          clear();
          setPage(result);
        }
      } else if ((step === "inspect" || step === "recheck") && page && !scope) {
        const original = check?.original;
        const entry = original ? page.items.find((item) => item.worktreeId === original.worktreeId) : selected;
        if (!entry || (step === "recheck") !== !!original) throw new Error();
        const result = await inspectStage(owner, entry, page.archivedAtMs, side, original);
        if (!current()) {
          if (result.status === "scope") discard(result, side);
          return;
        }
        clear();
        if (result.status === "scope") {
          if (check) setCheck(check);
          token.current = result;
          heldSide.current = side;
          setScope(result);
        } else if (result.status === "uncertain") {
          if (check && (check.receiptEpoch !== receiptVersion || !receiptLive())) throw new Error();
          setUncertain(result.operationId);
          if (receiptLive()) setInterrupted(result);
          setFailure("unknown");
        } else setFailure("blocked");
      } else if (step === "review" && scope && !view && read && !expired && token.current === scope) {
        const result = await reviewStage(owner, scope, side);
        if (!current()) {
          discard(result, side);
          return;
        }
        token.current = result.review ? result : undefined;
        setRead(false);
        setApproved(false);
        setPrivateCopy(false);
        setView(result);
      } else if (step === "save" && !check && view?.status === "preview" && view.review && scope && !expired
        && approved && privateCopy && token.current === view) {
        const result = await saveStage(owner, scope, view, side);
        if (current()) {
          clear();
          setSaved(result);
        }
      }
    } catch {
      if (!current()) return;
      const unknown = step === "save" && view && stageResultUnknown(view);
      if (!unknown) discard(token.current, heldSide.current);
      if (unknown && view) {
        const original = scope && stageReadback(scope, view, side);
        clear();
        if (original) setCheck({ original, receiptEpoch: receiptLive() ? receiptVersion : undefined });
        setUncertain(view.operationId);
        setFailure("unknown");
      } else if (scope && !stageTimeValid(scope)) {
        resetCheck("expired");
      } else if (check) {
        resetCheck("unmatched");
      } else {
        clear();
        setFailure("changed");
        if (step === "open") release();
      }
    } finally {
      if (current()) {
        active.current = undefined;
        setBusy(undefined);
      }
    }
  }

  return <>
    <Button data-testid="fleet-stage-copy-open" ref={opener} busy={busy === "open"}
      disabled={disabled || !!busy || !!page} onClick={() => void act("open")}>{title}</Button>
    {!page && failure && <p role="alert" data-testid="fleet-stage-copy-error">{t(messages[failure])}</p>}
    {page && <Modal testId="fleet-stage-copy-modal" title={title}
      initialFocus='[data-testid="fleet-stage-copy-cancel"]' closeLabel={t("orchestration.settingsClose")}
      onCancel={() => leave(false)} footer={<div className="flex flex-wrap gap-2">
        <Button data-testid="fleet-stage-copy-cancel" ref={cancel} disabled={!canLeave}
          onClick={() => leave(false)}>{t("orchestration.recoveryCancel")}</Button>
        {canCheck && <Button data-testid="fleet-stage-copy-recheck" disabled={!!busy}
          busy={busy === "recheck"} onClick={() => void act("recheck")}>{t("orchestration.stageCopyRecheck")}</Button>}
        {scope && !completed && <Button data-testid="fleet-stage-copy-back" disabled={!canLeave}
          onClick={() => leave(true)}>{t("orchestration.recoveryBack")}</Button>}
        {!scope && !completed && page.more && <Button data-testid="fleet-stage-copy-next" disabled={!!busy}
          busy={busy === "next"} onClick={() => void act("next")}>{t("orchestration.recoveryNext")}</Button>}
        {!scope && !completed && <Button data-testid="fleet-stage-copy-inspect" disabled={!!busy || !selected}
          busy={busy === "inspect"} onClick={() => void act("inspect")}>{t("orchestration.stageCopyInspect")}</Button>}
        {scope && !view && <Button data-testid="fleet-stage-copy-review" disabled={!!busy || !read || expired}
          busy={busy === "review"} onClick={() => void act("review")}>{t("orchestration.stageCopyReview")}</Button>}
        {display && !check && view && view.status === "preview" && <Button data-testid="fleet-stage-copy-save" variant="primary"
          disabled={!!busy || !approved || !privateCopy} busy={busy === "save"}
          onClick={() => void act("save")}>{t("orchestration.stageCopySave")}</Button>}
      </div>}>
      <div className="space-y-3 break-words text-xs leading-relaxed">
        <p data-testid="fleet-stage-copy-boundary">{t(
          receiptOnly ? "orchestration.stageReceiptBoundary" : check ? "orchestration.stageCopyCheckBoundary"
            : "orchestration.stageCopyBoundary", { run: runId },
        )}</p>
        <p data-testid="fleet-stage-copy-limits">{t(side ? "orchestration.conflictCopyLimits" : "orchestration.stageCopyLimits")}</p>
        {props.conflictCopy && !scope && !completed && <label className="block">
          {t("orchestration.conflictCopyChoose")}
          <select className="taomni-input w-full" data-testid="fleet-stage-copy-version" disabled={!!busy}
            value={side ?? "ordinary"} onChange={(event) => {
              const version = event.target.value;
              if (active.current) return;
              if (version === "ordinary") setSide(undefined);
              else if (isConflictSide(version)) setSide(version);
              else return;
              setChoice("");
            }}>
            <option value="ordinary">{t("orchestration.conflictCopyOrdinary")}</option>
            {conflictSides.map((entry) => <option key={entry} value={entry}>{t(stageLabels[entry])}</option>)}
          </select>
        </label>}
        {side && <p data-testid="fleet-stage-copy-selected" className="font-medium">
          {t("orchestration.conflictCopySelected", { stage: t(stageLabels[side]) })}
        </p>}
        {side && !completed && <p data-testid="fleet-stage-copy-disclosure">{t("orchestration.conflictCopyDisclosure")}</p>}
        {!scope && !completed && <>
          <label className="block">{t("orchestration.recoveryChoice")}
            <select data-testid="fleet-stage-copy-choice" className="taomni-input w-full" value={choice}
              onChange={(e) => setChoice(e.target.value)} disabled={!!busy}>
              <option value="">{t("orchestration.recoveryChoose")}</option>
              {page.items.filter((i) => i.state === "protected" && i.quarantined).map((i) =>
                <option value={i.worktreeId} key={i.worktreeId}>{i.taskId} · {i.worktreeId}</option>)}
            </select>
          </label>
          {!page.items.some((i) => i.state === "protected" && i.quarantined) &&
            <p data-testid="fleet-stage-copy-empty" role="status">{t("orchestration.stageCopyEmpty")}</p>}
        </>}
        {scope && !expired && <p data-testid="fleet-stage-copy-source" className="select-text break-all">
          {t("orchestration.stageCopySource", { task: scope.taskId, checkout: scope.worktreeId,
            format: scope.format, position: scope.position, time: date(scope.preservedAtMs), expiry: date(scope.expiresAtMs) })}
        </p>}
        {scope && !expired && !view && <>
          {scope.stored && <p data-testid="fleet-stage-copy-existing" className="select-text break-all">
            {t("orchestration.stageCopyExisting", { id: scope.stored })}</p>}
          <label className="flex min-h-6 items-start gap-2">
            <input data-testid="fleet-stage-copy-read" className="taomni-checkbox" type="checkbox" checked={read}
              disabled={!!busy} onChange={(e) => setRead(e.target.checked)} />
            {side ? t("orchestration.conflictCopyRead", { stage: t(stageLabels[side]) }) : t("orchestration.stageCopyRead")}
          </label>
        </>}
        {display && view && <>
          <p data-testid="fleet-stage-copy-outcome" role="status">
            {t(view.onlyStaged ? "orchestration.stageCopyOnly" : "orchestration.stageCopySeparate", { bytes: view.bytes })}
          </p>
          <pre data-testid="fleet-stage-copy-text" className="max-h-56 select-text overflow-auto whitespace-pre-wrap break-all">{view.text}</pre>
          {view.status === "preview" ? <>
            <p data-testid="fleet-stage-copy-proposal" className="select-text break-all">
              {t("orchestration.stageCopyWhere", { id: view.operationId })}
            </p>
            <label className="flex min-h-6 items-start gap-2">
              <input data-testid="fleet-stage-copy-public" className="taomni-checkbox" type="checkbox" checked={approved}
                disabled={!!busy} onChange={(e) => setApproved(e.target.checked)} />
              {side ? t("orchestration.conflictCopyPublic", { stage: t(stageLabels[side]) }) : t("orchestration.stageCopyPublic")}
            </label>
            <label className="flex min-h-6 items-start gap-2">
              <input data-testid="fleet-stage-copy-private" className="taomni-checkbox" type="checkbox" checked={privateCopy}
                disabled={!!busy} onChange={(e) => setPrivateCopy(e.target.checked)} />
              {t("orchestration.stageCopyPrivate")}
            </label>
          </> : <p data-testid="fleet-stage-copy-opened" role="status">{t("orchestration.stageCopyOpened")}</p>}
        </>}
        {saved && <p data-testid="fleet-stage-copy-receipt" role="status">{t("orchestration.stageCopySaved", {
          time: date(saved.storedAtMs), bytes: saved.bytes, position: saved.position,
        })}</p>}
        {receiptOnly && <FleetCopyReceipt key={receiptOnly.operationId} owner={owner} page={page} prior={receiptOnly} side={side}
          live={receiptLive}
          focusCancel={() => cancel.current?.focus({ preventScroll: true })} lock={lockReceipt} />}
        {check && !scope && <p>{t("orchestration.stageReceiptDetails", {
          task: check.original.taskId, dispatch: check.original.dispatchId, checkout: check.original.worktreeId,
          format: check.original.format, position: check.original.position,
        })}</p>}
        {!receiptOnly && failure && <p data-testid="fleet-stage-copy-alert" role="alert">
          {t(check && failure === "unknown" ? "orchestration.stageCopyCheckHint"
            : check && failure === "expired" ? "orchestration.stageCopyCheckExpired"
            : canReconcile && failure === "unknown" ? "orchestration.stageReceiptAfterSave"
            : side && failure === "blocked" ? "orchestration.conflictCopyBlocked" : messages[failure])}
        </p>}
        {location && <p data-testid="fleet-stage-copy-location" className="select-text break-all">
          {t("orchestration.stageCopyWhere", { id: location })}</p>}
      </div>
    </Modal>}
  </>;
}
