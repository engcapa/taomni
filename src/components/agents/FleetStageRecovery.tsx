import { useLayoutEffect, useRef, useState } from "react";
import { getLocale, useT } from "../../lib/i18n";
import {
  dismissStage, inspectStage, reviewStage, saveStage, type RecoveryOwner,
  type StagePreview, type StageReceipt, type StageScope,
} from "../../lib/orchestration/stageRecovery";
import { listCheckouts, type Inventory } from "../../lib/orchestration/worktreeRecovery";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";
import { useDeadline } from "./FleetApproval";
import type { CheckoutReviewProps } from "./useCheckoutReview";

const needed = ["worktree.recovery", "worktree.retained", "worktree.retainedTree", "worktree.retainedIndex", "worktree.stageRecovery"];
const date = (ms: number) => new Date(ms).toLocaleString(getLocale());
type Step = "open" | "next" | "inspect" | "review" | "save";
type Failure = "changed" | "expired" | "blocked" | "unknown";
const messages = {
  changed: "orchestration.stageCopyChanged", expired: "orchestration.stageCopyExpired",
  blocked: "orchestration.stageCopyBlocked", unknown: "orchestration.stageCopyUnknown",
} as const;

function live({ generation, runId, subscription, epoch }: CheckoutReviewProps) {
  const state = fleet.getState();
  const auth = vault.getState();
  return state.connected && state.windowLabel === "main" && !state.loading
    && state.generation === generation && state.subscriptionId === subscription
    && needed.every((s) => state.capabilities.includes(s))
    && state.runs.some((r) => r.id === runId && r.state === "archived")
    && auth.securityEpoch === epoch && auth.state === "unlocked" && !auth.requiresUnlock && !auth.transitionPending;
}

export function FleetStageRecovery(props: CheckoutReviewProps) {
  const { generation, runId, subscription, disabled, begin } = props;
  const t = useT();
  const owner: RecoveryOwner = { generation, runId, subscriptionId: subscription };
  const [page, setPage] = useState<Inventory>();
  const [choice, setChoice] = useState("");
  const [scope, setScope] = useState<StageScope>();
  const [view, setView] = useState<StagePreview>();
  const [saved, setSaved] = useState<StageReceipt>();
  const [uncertain, setUncertain] = useState<string>();
  const [failure, setFailure] = useState<Failure>();
  const [read, setRead] = useState(false);
  const [approved, setApproved] = useState(false);
  const [privateCopy, setPrivateCopy] = useState(false);
  const [busy, setBusy] = useState<Step>();
  const opener = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const active = useRef<Step | undefined>(undefined);
  const token = useRef<string | undefined>(undefined);
  const serial = useRef(0);
  const finish = useRef<(() => void) | undefined>(undefined);
  const restore = useRef(false);
  const expired = useDeadline(scope?.expiresAtMs);
  const selected = page?.items.find((row) => row.worktreeId === choice && row.quarantined && row.state === "protected");
  const canLeave = busy !== "save";
  const display = !expired && !!scope && !!view && live(props);
  const completed = !!saved || !!failure;
  const location = saved?.operationId ?? uncertain ?? (view?.status === "opened" ? view.operationId : undefined);

  function discard(id?: string | null) {
    if (id) void dismissStage(owner, id).catch(() => {});
  }

  function release() {
    const done = finish.current;
    finish.current = undefined;
    done?.();
  }

  function clear() {
    token.current = undefined;
    setChoice("");
    setScope(undefined);
    setView(undefined);
    setSaved(undefined);
    setUncertain(undefined);
    setRead(false);
    setApproved(false);
    setPrivateCopy(false);
    setFailure(undefined);
  }

  function leave(back: boolean) {
    if (active.current === "save") return;
    ++serial.current;
    discard(token.current);
    active.current = undefined;
    setBusy(undefined);
    clear();
    if (!back) {
      setPage(undefined);
      restore.current = true;
      release();
    }
  }

  useLayoutEffect(() => () => {
    ++serial.current;
    if (active.current !== "save") discard(token.current);
    release();
  }, [generation, runId, subscription, props.epoch]);

  useLayoutEffect(() => {
    if (!expired || active.current === "save") return;
    ++serial.current;
    discard(token.current);
    active.current = undefined;
    setBusy(undefined);
    clear();
    setFailure("expired");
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
    if (active.current || disabled || !live(props)) return;
    if (scope && (step === "review" || step === "save") && scope.expiresAtMs <= Date.now()) {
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
    const current = () => request === serial.current && live(props);
    active.current = step;
    setBusy(step);
    try {
      if (step === "open" || step === "next") {
        const result = await listCheckouts(owner, step === "next" ? page : undefined);
        if (current()) {
          clear();
          setPage(result);
        }
      } else if (step === "inspect" && selected && page && !scope) {
        const result = await inspectStage(owner, selected, page.archivedAtMs);
        if (!current()) {
          if (result.status === "scope") discard(result.review);
          return;
        }
        clear();
        if (result.status === "scope") {
          token.current = result.review;
          setScope(result);
        } else if (result.status === "uncertain") {
          setUncertain(result.operationId);
          setFailure("unknown");
        } else setFailure("blocked");
      } else if (step === "review" && scope && !view && read && !expired && token.current === scope.review) {
        const result = await reviewStage(owner, scope);
        if (!current()) {
          discard(result.review);
          return;
        }
        token.current = result.review ?? undefined;
        setRead(false);
        setApproved(false);
        setPrivateCopy(false);
        setView(result);
      } else if (step === "save" && view?.status === "preview" && view.review && scope && !expired
        && approved && privateCopy && token.current === view.review) {
        const result = await saveStage(owner, scope, view);
        if (current()) {
          clear();
          setSaved(result);
        }
      }
    } catch {
      if (!current()) return;
      if (step !== "save") discard(token.current);
      clear();
      if (step === "save") {
        setUncertain(view?.operationId);
        setFailure("unknown");
      } else {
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
      disabled={disabled || !!busy || !!page} onClick={() => void act("open")}>{t("orchestration.stageCopyOpen")}</Button>
    {!page && failure && <p role="alert" data-testid="fleet-stage-copy-error">{t(messages[failure])}</p>}
    {page && <Modal testId="fleet-stage-copy-modal" title={t("orchestration.stageCopyOpen")}
      initialFocus='[data-testid="fleet-stage-copy-cancel"]' closeLabel={t("orchestration.settingsClose")}
      onCancel={() => leave(false)} footer={<div className="flex flex-wrap gap-2">
        <Button data-testid="fleet-stage-copy-cancel" ref={cancel} disabled={!canLeave}
          onClick={() => leave(false)}>{t("orchestration.recoveryCancel")}</Button>
        {scope && !completed && <Button data-testid="fleet-stage-copy-back" disabled={!canLeave}
          onClick={() => leave(true)}>{t("orchestration.recoveryBack")}</Button>}
        {!scope && !completed && page.more && <Button data-testid="fleet-stage-copy-next" disabled={!!busy}
          busy={busy === "next"} onClick={() => void act("next")}>{t("orchestration.recoveryNext")}</Button>}
        {!scope && !completed && <Button data-testid="fleet-stage-copy-inspect" disabled={!!busy || !selected}
          busy={busy === "inspect"} onClick={() => void act("inspect")}>{t("orchestration.stageCopyInspect")}</Button>}
        {scope && !view && <Button data-testid="fleet-stage-copy-review" disabled={!!busy || !read || expired}
          busy={busy === "review"} onClick={() => void act("review")}>{t("orchestration.stageCopyReview")}</Button>}
        {display && view && view.status === "preview" && <Button data-testid="fleet-stage-copy-save" variant="primary"
          disabled={!!busy || !approved || !privateCopy} busy={busy === "save"}
          onClick={() => void act("save")}>{t("orchestration.stageCopySave")}</Button>}
      </div>}>
      <div className="space-y-3 break-words text-xs leading-relaxed">
        <p data-testid="fleet-stage-copy-boundary">{t("orchestration.stageCopyBoundary", { run: runId })}</p>
        <p data-testid="fleet-stage-copy-limits">{t("orchestration.stageCopyLimits")}</p>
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
            {t("orchestration.stageCopyRead")}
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
              {t("orchestration.stageCopyPublic")}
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
        {failure && <p data-testid="fleet-stage-copy-alert" role="alert">{t(messages[failure])}</p>}
        {location && <p data-testid="fleet-stage-copy-location" className="select-text break-all">
          {t("orchestration.stageCopyWhere", { id: location })}</p>}
      </div>
    </Modal>}
  </>;
}
