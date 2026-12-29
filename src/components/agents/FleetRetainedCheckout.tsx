import { useLayoutEffect, useRef, useState } from "react";
import { getLocale, useT } from "../../lib/i18n";
import type { ArchiveTarget } from "../../lib/orchestration/artifactRetirement";
import {
  compareRetained, dismissRetained, inspectRetained, keepRetained,
  type Inspection, type Measurement, type Protected, type Receipt,
} from "../../lib/orchestration/retainedCheckout";
import { listCheckouts, type Inventory } from "../../lib/orchestration/worktreeRecovery";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";
import { useDeadline } from "./FleetApproval";

type Step = "open" | "next" | "inspect" | "compare" | "keep" | "back" | "cancel";
type Notice = Receipt | "retainedChanged" | "retainedUncertain";

const reasonKeys = {
  noOrigin: "orchestration.retainedReasonNoOrigin",
  detached: "orchestration.retainedReasonDetached",
  otherReceipt: "orchestration.retainedReasonOtherReceipt",
  notQuarantined: "orchestration.retainedReasonNotQuarantined",
  dependency: "orchestration.retainedReasonDependency",
  unverified: "orchestration.retainedReasonUnverified",
  offline: "orchestration.retainedReasonOffline",
  missing: "orchestration.retainedReasonMissing",
  baselineMissing: "orchestration.retainedReasonBaselineMissing",
  partial: "orchestration.retainedReasonPartial",
  identity: "orchestration.retainedReasonIdentity",
  busy: "orchestration.retainedReasonBusy",
  linkage: "orchestration.retainedReasonLinkage",
  unsupported: "orchestration.retainedReasonUnsupported",
  conflict: "orchestration.retainedReasonConflict",
  unsafeEntry: "orchestration.retainedReasonUnsafeEntry",
  limit: "orchestration.retainedReasonLimit",
} as const satisfies Record<Protected["reason"], string>;

const resultKeys = {
  matched: "orchestration.retainedResultMatched",
  same: "orchestration.retainedResultSame",
  different: "orchestration.retainedResultDifferent",
  attributesChanged: "orchestration.retainedResultAttributesChanged",
  lockChanged: "orchestration.retainedResultLockChanged",
} as const satisfies Record<Measurement["status"], string>;

interface Props extends ArchiveTarget {
  epoch: number;
  subscription: string;
  disabled: boolean;
}

function date(ms: number) {
  return new Date(ms).toLocaleString(getLocale());
}

export function FleetRetainedCheckout({ epoch, subscription, disabled, ...target }: Props) {
  const t = useT();
  const [page, setPage] = useState<Inventory>();
  const [selected, setSelected] = useState("");
  const [busy, setBusy] = useState<Step>();
  const [notice, setNotice] = useState<Notice>();
  const [inspection, setInspection] = useState<Inspection>();
  const [measured, setMeasured] = useState<Measurement>();
  const [reason, setReason] = useState<Protected["reason"]>();
  const [accepted, setAccepted] = useState(false);
  const opener = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const version = useRef(0);
  const ticket = useRef<string | undefined>(undefined);
  const pending = useRef<Step | undefined>(undefined);
  const restore = useRef(false);
  const expired = useDeadline(!measured || measured.review ? inspection?.expiresAtMs : undefined);
  const choice = page?.items.find((row) => row.worktreeId === selected);
  const prompt = !!inspection && (!measured || measured.status === "matched");
  const confirming = measured?.status === "matched";

  function current(request: number) {
    const state = fleet.getState();
    const auth = vault.getState();
    return request === version.current && state.connected && !state.loading && state.windowLabel === "main"
      && state.subscriptionId === subscription && state.generation === target.generation
      && state.capabilities.includes("worktree.recovery") && state.capabilities.includes("worktree.retained")
      && state.runs.some((r) => r.id === target.runId && r.state === "archived")
      && !auth.transitionPending && !auth.requiresUnlock && auth.state === "unlocked" && auth.securityEpoch === epoch;
  }

  function revoke(review?: string | null) {
    if (review) void dismissRetained(target, review).catch(() => {});
  }

  useLayoutEffect(() => () => {
    ++version.current;
    revoke(ticket.current);
    ticket.current = undefined;
  }, [target.generation, target.runId, epoch, subscription]);

  useLayoutEffect(() => {
    if (busy) return;
    if (page) cancel.current?.focus({ preventScroll: true });
    else if (restore.current) {
      restore.current = false;
      opener.current?.focus();
    }
  }, [busy, page, inspection, measured, expired]);

  function reset() {
    ticket.current = undefined;
    setAccepted(false);
    setInspection(undefined);
    setMeasured(undefined);
    setReason(undefined);
  }

  function close(message?: Notice) {
    reset();
    restore.current = true;
    setNotice(message);
    setPage(undefined);
    setSelected("");
  }

  function protect(result: Protected) {
    reset();
    setReason(result.reason);
  }

  async function act(step: Step) {
    const active = pending.current;
    if (!current(version.current) || (disabled && !page)) return;
    if (active && (step !== "cancel" || active === "cancel" || active === "back")) return;
    if (step === "inspect" && (!choice || inspection)) return;
    if ((step === "compare" || step === "keep") && (!accepted || expired || !inspection
      || inspection.worktreeId !== selected || (step === "keep" ? !confirming : !!measured))) return;
    const request = ++version.current;
    pending.current = step;
    setBusy(step);
    setAccepted(false);
    setNotice(undefined);
    setReason(undefined);
    try {
      if (step === "open" || step === "next") {
        const result = await listCheckouts(target, step === "next" ? page : undefined);
        if (!current(request)) return;
        reset();
        setSelected("");
        setPage(result);
      } else if (step === "inspect" && choice) {
        const view = await inspectRetained(target, choice);
        if (!current(request)) {
          if (view.status === "inspection") revoke(view.review);
        } else if (view.status === "protected") protect(view);
        else {
          ticket.current = view.review;
          setInspection(view);
        }
      } else if (step === "compare" && inspection) {
        const result = await compareRetained(target, inspection);
        if (!current(request)) {
          if (result.status !== "protected") revoke(result.review);
        } else if (result.status === "protected") protect(result);
        else {
          ticket.current = result.review ?? undefined;
          setMeasured(result);
        }
      } else if (step === "keep" && inspection && measured) {
        const receipt = await keepRetained(target, inspection, measured);
        if (!current(request)) return;
        if (receipt.status === "protected") protect(receipt);
        else close(receipt);
      } else if (step === "cancel" || step === "back") {
        const id = ticket.current;
        if (id) await dismissRetained(target, id);
        if (!current(request)) return;
        if (step === "cancel") close();
        else reset();
      }
    } catch {
      if (current(request)) {
        if (step === "compare" || step === "keep") revoke(ticket.current);
        close(step === "keep" || active === "keep" ? "retainedUncertain" : "retainedChanged");
      }
    } finally {
      if (request === version.current) {
        pending.current = undefined;
        setBusy(undefined);
      }
    }
  }

  return <>
    <Button ref={opener} data-testid="fleet-retained-open" busy={busy === "open"} disabled={disabled || !!page || !!busy}
      onClick={() => void act("open")}>{t("orchestration.retainedOpen")}</Button>
    {notice && (typeof notice === "string"
      ? <p role="alert" data-testid="fleet-retained-error">{t(`orchestration.${notice}`)}</p>
      : <p role="status" data-testid="fleet-retained-receipt">
        {t("orchestration.retainedKept", { task: notice.taskId, id: notice.worktreeId, date: date(notice.recordedAtMs) })}
      </p>)}
    {page && <Modal testId="fleet-retained-modal" title={t("orchestration.retainedTitle")}
      initialFocus='[data-testid="fleet-retained-cancel"]' closeLabel={t("orchestration.settingsClose")}
      onCancel={() => void act("cancel")}
      footer={<div className="flex flex-wrap gap-2">
        <Button ref={cancel} data-testid="fleet-retained-cancel" busy={busy === "cancel"}
          disabled={busy === "cancel" || busy === "back"} onClick={() => void act("cancel")}>
          {t("orchestration.recoveryCancel")}
        </Button>
        {inspection ? <>
          <Button data-testid="fleet-retained-back" busy={busy === "back"} disabled={!!busy}
            onClick={() => void act("back")}>{t("orchestration.retainedBack")}</Button>
          {prompt && (confirming ?
            <Button variant="primary" data-testid="fleet-retained-keep" busy={busy === "keep"}
              disabled={!!busy || expired || !accepted} onClick={() => void act("keep")}>
              {t("orchestration.retainedKeep")}
            </Button> :
            <Button variant="primary" data-testid="fleet-retained-compare" busy={busy === "compare"}
              disabled={!!busy || expired || !accepted} onClick={() => void act("compare")}>
              {t("orchestration.retainedCompare")}
            </Button>)}
        </> : <>
          {page.more && <Button data-testid="fleet-retained-next" busy={busy === "next"} disabled={!!busy}
            onClick={() => void act("next")}>{t("orchestration.recoveryNext")}</Button>}
          <Button data-testid="fleet-retained-inspect" busy={busy === "inspect"} disabled={!choice || !!busy}
            onClick={() => void act("inspect")}>{t("orchestration.retainedInspect")}</Button>
        </>}
      </div>}>
      <div className="space-y-3 break-words text-xs">
        <p>{t("orchestration.retainedScope", { run: target.runId })}</p>
        {!page.items.length && <p role="status">{t("orchestration.recoveryEmpty")}</p>}
        {!inspection && !!page.items.length && <label className="block">
          {t("orchestration.recoveryChoice")}
          <select data-testid="fleet-retained-choice" className="taomni-input w-full" value={selected} disabled={!!busy}
            onChange={(e) => { setSelected(e.target.value); setReason(undefined); }}>
            <option value="">{t("orchestration.recoveryChoose")}</option>
            {page.items.map((item) => <option key={item.worktreeId} value={item.worktreeId}>
              {item.taskId} · {item.worktreeId}
            </option>)}
          </select>
        </label>}
        {reason && <p role="status" data-testid="fleet-retained-block" className="text-[var(--taomni-warning-text)]">
          {t(reasonKeys[reason])}
        </p>}
        {inspection && <>
          <div data-testid="fleet-retained-evidence" className="select-text space-y-1 break-all">
            <p>{inspection.taskId} · {inspection.worktreeId} · {inspection.dispatchId}</p>
            <p>{t("orchestration.recoveryRepo")} · <bdi>{inspection.repoRoot}</bdi></p>
            <p>{t("orchestration.recoveryCheckout")} · <bdi>{inspection.checkout}</bdi></p>
            <p>{t("orchestration.recoveryBranch")} · <bdi>{inspection.branch}</bdi> · <span className="font-mono">{inspection.head}</span></p>
            <p>{t("orchestration.recoveryIntent", { date: date(inspection.startedAtMs) })}</p>
            <p>{t(inspection.gitLocked ? "orchestration.retainedLocked" : "orchestration.retainedUnlocked")}</p>
            <p>{inspection.previousAtMs === null ? t("orchestration.retainedNew")
              : t("orchestration.retainedPrevious", { date: date(inspection.previousAtMs) })}</p>
          </div>
          {measured ? <div role="status" data-testid="fleet-retained-outcome" className="space-y-1">
            <p>{t("orchestration.retainedCounts", { files: String(measured.files), bytes: String(measured.bytes) })}</p>
            <p>{t(resultKeys[measured.status])}</p>
          </div> : <p>{t("orchestration.retainedReadScope")}</p>}
          {expired && <p role="alert" data-testid="fleet-retained-expired">{t("orchestration.recoveryExpired")}</p>}
          {prompt && <label key={confirming ? "keep" : "read"} className="flex items-start gap-2">
            <input type="checkbox" className="taomni-checkbox" data-testid="fleet-retained-confirm"
              disabled={expired || !!busy} checked={accepted && !expired} onChange={(e) => setAccepted(e.target.checked)} />
            {t(confirming ? "orchestration.retainedKeepConsent" : "orchestration.retainedReadConsent")}
          </label>}
        </>}
      </div>
    </Modal>}
  </>;
}
