import { useLayoutEffect, useRef, useState } from "react";
import { getLocale, useT } from "../../lib/i18n";
import type { ArchiveTarget } from "../../lib/orchestration/artifactRetirement";
import {
  dismissCheckout, inspectCheckout, listCheckouts, reconcileCheckout, type Inventory, type Review,
} from "../../lib/orchestration/worktreeRecovery";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useArchivedOwner } from "./useArchivedOwner";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";
import { FleetUnregistered } from "./FleetUnregistered";
import { FleetRegistration } from "./FleetRegistration";
import { FleetExtendedIndex } from "./FleetExtendedIndex";
import { FleetConflictStages, FleetOfsConflictStages, FleetRefConflictStages } from "./FleetConflictStages";
import { FleetStageRecovery } from "./FleetStageRecovery";
import { FleetStagingReview } from "./FleetStagingReview";
import { FleetRetainedCheckout } from "./FleetRetainedCheckout";
import { useDeadline } from "./FleetApproval";

type Step = "open" | "next" | "inspect" | "apply" | "back" | "cancel";
type Notice = "recoveryClosed" | "recoveryNoted" | "recoveryChanged" | "recoveryUncertain";

export function FleetWorktreeRecovery({ epoch, ...target }: ArchiveTarget & { epoch: number }) {
  const owner = useArchivedOwner(target, { epoch, capability: "worktree.recovery" });
  return owner.key ? <Recovery key={owner.key} target={target} owned={owner.current} epoch={epoch} /> : null;
}

function Recovery({ epoch, target, owned }: { epoch: number; target: ArchiveTarget; owned: () => boolean }) {
  const t = useT();
  // Unlock refreshes the private subscription. Do not let the previous
  // snapshot offer a new inspection while its ownership is being replaced.
  const subscription = fleet((s) => !s.loading && s.capabilities.includes("worktree.retained") && s.subscriptionId);
  const allowStageCopy = fleet((s) => s.connected && s.windowLabel === "main" && s.generation === target.generation
    && s.runs.some((run) => run.id === target.runId && run.state === "archived")
    && s.capabilities.includes("worktree.recovery") && s.capabilities.includes("worktree.stageRecovery"));
  const allowConflicts = fleet((s) => s.connected && s.windowLabel === "main" && s.generation === target.generation
    && s.runs.some((run) => run.id === target.runId && run.state === "archived")
    && s.capabilities.includes("worktree.recovery") && s.capabilities.includes("worktree.retainedConflicts"));
  const allowPackedConflicts = fleet((s) => s.connected && s.windowLabel === "main" && s.generation === target.generation
    && s.runs.some((run) => run.id === target.runId && run.state === "archived")
    && s.capabilities.includes("worktree.recovery") && s.capabilities.includes("worktree.retainedPackedConflicts"));
  // A distinct, opt-in native capability is required; a direct-packed
  // or loose observation can never advertise this reader.
  const allowOfsConflicts = fleet((s) => s.connected && s.windowLabel === "main" && s.generation === target.generation
    && s.runs.some((run) => run.id === target.runId && run.state === "archived")
    && s.capabilities.includes("worktree.recovery") && s.capabilities.includes("worktree.retainedPackedOfsConflicts"));
  const allowRefConflicts = fleet((s) => s.connected && s.windowLabel === "main" && s.generation === target.generation
    && s.runs.some((run) => run.id === target.runId && run.state === "archived")
    && s.capabilities.includes("worktree.recovery") && s.capabilities.includes("worktree.retainedPackedRefConflicts"));
  const conflictCopy = fleet((s) => s.capabilities.includes("worktree.conflictRecovery")) && allowConflicts;
  const copyUnlocked = vault((s) => s.securityEpoch === epoch && s.state === "unlocked" && !s.requiresUnlock && !s.transitionPending);
  const allowCompressed = fleet((s) => s.capabilities.includes("worktree.retainedIndexV4"));
  const allowExtended = fleet((s) => s.capabilities.includes("worktree.retainedIndexV3"));
  const allowIndex = fleet((s) => s.capabilities.includes("worktree.retainedIndex"));
  const allowTree = fleet((s) => s.capabilities.includes("worktree.retainedTree"));
  const registration = fleet((s) => !s.loading && s.capabilities.includes("worktree.registration") && s.subscriptionId);
  const unregistered = fleet((s) => !s.loading && s.capabilities.includes("worktree.unregistered")
    && s.capabilities.includes("worktree.retained") && s.subscriptionId);
  const [reviewing, setReviewing] = useState<"copy" | "conflicts" | "packedConflicts" | "ofsConflicts" | "refConflicts" | "retained" | "index" | "extended" | "compressed" | "registration" | "unregistered">();
  const other = useRef<symbol | undefined>(undefined);
  const [page, setPage] = useState<Inventory>();
  const [selected, setSelected] = useState("");
  const [busy, setBusy] = useState<Step>();
  const [notice, setNotice] = useState<Notice>();
  const [review, setReview] = useState<Review>();
  const [blocked, setBlocked] = useState(false);
  const [checked, setChecked] = useState(false);
  const cancel = useRef<HTMLButtonElement>(null);
  const opener = useRef<HTMLButtonElement>(null);
  const active = useRef(false);
  const pending = useRef<Step | undefined>(undefined);
  const outstanding = useRef<Review | undefined>(undefined);
  const restore = useRef(false);
  const expired = useDeadline(review?.expiresAtMs);
  const choice = page?.items.find((item) => item.worktreeId === selected);
  const date = (ms: number) => new Date(ms).toLocaleString(getLocale());

  // All owner reviews share one approval slot. Claim the slot before
  // awaiting the inventory, including for two clicks in the same frame.
  function begin(kind: NonNullable<typeof reviewing>) {
    if (other.current || pending.current || page || !current()) return;
    const id = Symbol();
    other.current = id;
    setReviewing(kind);
    return () => {
      if (other.current !== id) return;
      other.current = undefined;
      setReviewing(undefined);
    };
  }

  function current() {
    return active.current && owned();
  }

  useLayoutEffect(() => {
    active.current = true;
    return () => {
      active.current = false;
      const item = outstanding.current;
      outstanding.current = undefined;
      if (item && !pending.current) void dismissCheckout(target, item).catch(() => {});
    };
  }, [target.generation, target.runId, epoch]);

  useLayoutEffect(() => {
    if (busy) return;
    if (page) cancel.current?.focus({ preventScroll: true });
    else if (restore.current) {
      restore.current = false;
      opener.current?.focus();
    }
  }, [busy, page, review, expired]);

  function close(message?: Notice) {
    outstanding.current = undefined;
    restore.current = true;
    setNotice(message);
    setPage(undefined);
    setSelected("");
    setChecked(false);
    setReview(undefined);
    setBlocked(false);
  }

  async function act(step: Step) {
    if (!current() || pending.current || other.current) return;
    if (step === "apply" && (!review || !checked || expired || review.worktreeId !== selected)) return;
    setBusy(step);
    pending.current = step;
    setChecked(false);
    setNotice(undefined);
    setBlocked(false);
    try {
      if (step === "open" || step === "next") {
        const list = await listCheckouts(target, step === "next" ? page : undefined);
        if (!current()) return;
        setSelected("");
        setPage(list);
      } else if (step === "inspect" && page && choice && !review) {
        const view = await inspectCheckout(target, choice, page);
        if (!current()) {
          if (view) void dismissCheckout(target, view).catch(() => {});
          return;
        }
        if (!view) setBlocked(true);
        else { outstanding.current = view; setReview(view); }
      } else if (step === "back" || step === "cancel") {
        if (review) await dismissCheckout(target, review);
        if (!current()) return;
        outstanding.current = undefined;
        setReview(undefined);
        if (step === "cancel") close();
      } else if (step === "apply" && review) {
        const status = await reconcileCheckout(target, review);
        if (current()) close(status === "receiptClosed" ? "recoveryClosed" : "recoveryNoted");
      }
    } catch {
      if (current()) close(step === "apply" ? "recoveryUncertain" : "recoveryChanged");
    } finally {
      pending.current = undefined;
      if (active.current) setBusy(undefined);
    }
  }

  return <>
    <Button data-testid="fleet-checkout-open" ref={opener} busy={busy === "open"} disabled={!!busy || !!page || !!reviewing}
      onClick={() => void act("open")}>{t("orchestration.recoveryOpen")}</Button>
    {subscription && allowTree && allowIndex &&
      <FleetStagingReview key={"index-" + subscription} {...target} epoch={epoch}
        owned={owned} begin={() => begin("index")} subscription={subscription}
        disabled={!!busy || !!page || (!!reviewing && reviewing !== "index")} />}
    {subscription && allowTree && allowIndex && allowConflicts && copyUnlocked &&
      <FleetConflictStages key={JSON.stringify(["conflicts", target.runId, target.generation, subscription, epoch])}
        {...target} epoch={epoch} owned={owned} begin={() => begin("conflicts")} subscription={subscription}
        disabled={!!busy || !!page || (!!reviewing && reviewing !== "conflicts")} />}
    {subscription && allowTree && allowIndex && allowPackedConflicts && copyUnlocked &&
      <FleetConflictStages packed key={JSON.stringify(["packedConflicts", target.runId, target.generation, subscription, epoch])}
        {...target} epoch={epoch} owned={owned} begin={() => begin("packedConflicts")} subscription={subscription}
        disabled={!!busy || !!page || (!!reviewing && reviewing !== "packedConflicts")} />}
    {subscription && allowTree && allowIndex && allowOfsConflicts && copyUnlocked &&
      <FleetOfsConflictStages key={JSON.stringify(["ofsConflicts", target.runId, target.generation, subscription, epoch])}
        {...target} epoch={epoch} owned={owned} begin={() => begin("ofsConflicts")} subscription={subscription}
        disabled={!!busy || !!page || (!!reviewing && reviewing !== "ofsConflicts")} />}
    {subscription && allowTree && allowIndex && allowRefConflicts && copyUnlocked &&
      <FleetRefConflictStages key={JSON.stringify(["refConflicts", target.runId, target.generation, subscription, epoch])}
        {...target} epoch={epoch} owned={owned} begin={() => begin("refConflicts")} subscription={subscription}
        disabled={!!busy || !!page || (!!reviewing && reviewing !== "refConflicts")} />}
    {subscription && allowTree && allowIndex && allowStageCopy && copyUnlocked &&
      <FleetStageRecovery key={JSON.stringify([target.runId, target.generation, subscription, epoch, conflictCopy])}
        {...target} epoch={epoch} conflictCopy={conflictCopy}
        owned={owned} begin={() => begin("copy")} subscription={subscription}
        disabled={!!busy || !!page || (!!reviewing && reviewing !== "copy")} />}
    {subscription && allowTree && allowIndex && allowExtended &&
      <FleetExtendedIndex key={"extended-" + subscription} {...target} epoch={epoch}
        owned={owned} begin={() => begin("extended")} subscription={subscription}
        disabled={!!busy || !!page || (!!reviewing && reviewing !== "extended")} />}
    {subscription && allowTree && allowIndex && allowCompressed &&
      <FleetExtendedIndex key={"compressed-" + subscription} {...target} epoch={epoch} format={4}
        owned={owned} begin={() => begin("compressed")} subscription={subscription}
        disabled={!!busy || !!page || (!!reviewing && reviewing !== "compressed")} />}
    {subscription && <FleetRetainedCheckout key={"retained-" + subscription + "-" + allowTree} allowTree={allowTree} {...target} epoch={epoch}
      recordLinks={!!unregistered} owned={owned} begin={() => begin("retained")} subscription={subscription}
      disabled={!!busy || !!page || (!!reviewing && reviewing !== "retained")} />}
    {registration && <FleetRegistration key={"registration-" + registration} {...target} epoch={epoch}
      owned={owned} begin={() => begin("registration")} subscription={registration}
      disabled={!!busy || !!page || (!!reviewing && reviewing !== "registration")} />}
    {unregistered && <FleetUnregistered key={"unregistered-" + unregistered} {...target} epoch={epoch}
      owned={owned} begin={() => begin("unregistered")} subscription={unregistered}
      disabled={!!busy || !!page || (!!reviewing && reviewing !== "unregistered")} />}
    {notice && <p role={notice === "recoveryChanged" || notice === "recoveryUncertain" ? "alert" : "status"}
      data-testid="fleet-checkout-notice">{t(`orchestration.${notice}`)}</p>}
    {page && <Modal testId="fleet-checkout-modal" title={t("orchestration.recoveryTitle")}
      initialFocus='[data-testid="fleet-checkout-cancel"]' closeLabel={t("orchestration.settingsClose")}
      onCancel={() => void act("cancel")}
      footer={<div className="flex flex-wrap gap-2">
        <Button ref={cancel} data-testid="fleet-checkout-cancel" busy={busy === "cancel"} disabled={!!busy}
          onClick={() => void act("cancel")}>{t("orchestration.recoveryCancel")}</Button>
        {review ? <>
          <Button data-testid="fleet-checkout-back" busy={busy === "back"} disabled={!!busy}
            onClick={() => void act("back")}>{t("orchestration.recoveryBack")}</Button>
          <Button variant="primary" data-testid="fleet-checkout-apply" busy={busy === "apply"}
            disabled={!checked || expired || !!busy} onClick={() => void act("apply")}>
            {t(review.decision === "closeReceipt" ? "orchestration.recoveryFinish" : "orchestration.recoveryNote")}
          </Button>
        </> : <>
          {page.more && <Button data-testid="fleet-checkout-next" busy={busy === "next"} disabled={!!busy}
            onClick={() => void act("next")}>{t("orchestration.recoveryNext")}</Button>}
          <Button data-testid="fleet-checkout-inspect" disabled={!!busy || choice?.state !== "check" || blocked}
            busy={busy === "inspect"} onClick={() => void act("inspect")}>{t("orchestration.recoveryCheck")}</Button>
        </>}
      </div>}>
      <div className="space-y-3 break-words text-xs">
        <p>{t("orchestration.recoveryScope", { run: target.runId })}</p>
        {!page.items.length && <p role="status">{t("orchestration.recoveryEmpty")}</p>}
        {!review && !!page.items.length && <label className="block">
          {t("orchestration.recoveryChoice")}
          <select className="taomni-input w-full" data-testid="fleet-checkout-choice" disabled={!!busy}
            value={selected} onChange={(e) => { setSelected(e.target.value); setBlocked(false); }}>
            <option value="">{t("orchestration.recoveryChoose")}</option>
            {page.items.map((row) => <option key={row.worktreeId} value={row.worktreeId}>
              {row.taskId} · {row.worktreeId}
            </option>)}
          </select>
        </label>}
        {choice?.quarantined && <p data-testid="fleet-checkout-quarantine" className="text-[var(--taomni-warning-text)]">
          {t("orchestration.recoveryQuarantine")}
        </p>}
        {(blocked || choice?.state === "protected" || choice?.state === "observed") && <p role="status" data-testid="fleet-checkout-hold">
          {t(choice?.state === "observed" ? "orchestration.recoveryObserved" : "orchestration.recoveryProtected")}
        </p>}
        {review && <>
          <div data-testid="fleet-checkout-evidence" className="select-text space-y-1 break-all">
            <p>{review.taskId} · {review.worktreeId} · {review.dispatchId}</p>
            <p>{t("orchestration.recoveryRepo")} · <bdi>{review.repoRoot}</bdi></p>
            <p>{t("orchestration.recoveryCheckout")} · <bdi>{review.checkout}</bdi></p>
            <p>{t("orchestration.recoveryBranch")} · <bdi>{review.branch}</bdi> · <span className="font-mono">{review.head}</span></p>
            <p>{t("orchestration.recoveryIntent", { date: date(review.startedAtMs) })}</p>
            <p>{review.verifiedAtMs === null ? t("orchestration.recoveryMissing")
              : t("orchestration.recoveryVerified", { date: date(review.verifiedAtMs) })}</p>
          </div>
          {expired && <p role="alert">{t("orchestration.recoveryExpired")}</p>}
          <label className="flex items-start gap-2">
            <input type="checkbox" className="taomni-checkbox" data-testid="fleet-checkout-confirm"
              disabled={expired || !!busy} checked={checked && !expired} onChange={(e) => setChecked(e.target.checked)} />
            {t("orchestration.recoveryAccept")}
          </label>
        </>}
      </div>
    </Modal>}
  </>;
}
