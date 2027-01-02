import { useEffect, useId, useLayoutEffect, useRef, useState, type ChangeEvent } from "react";
import { useT } from "../../lib/i18n";
import { orchestrationRequest } from "../../lib/orchestration/ipc";
import { singleResult } from "../../lib/orchestration/singleResult";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";

import {
  annual, customPolicy, defaults, kinds, maxRetentionDays, policyChange, retentionDraft, validPreview,
  validReceipt, validRetentionDays, type RetentionPreview as Preview, type RetentionReceipt as Receipt,
} from "../../lib/orchestration/runRetention";
import { useArchivedOwner, type ArchiveOwner } from "./useArchivedOwner";

export function FleetRetention(target: ArchiveOwner) {
  const owner = useArchivedOwner(target);
  if (!owner.key) return null;
  return <Review {...target} key={owner.key} current={owner.current} />;
}

function Review({ runId, generation, current }: ArchiveOwner & { current: () => boolean }) {
  const t = useT();
  const [view, setView] = useState<Preview>();
  const [mode, setMode] = useState("apply");
  const [draft, setDraft] = useState(() => retentionDraft(defaults));
  const [adjusted, setAdjusted] = useState<number>();
  const proposed = useId();
  const policy = mode === "annual" ? annual : mode === "default" ? defaults
    : mode === "custom" ? customPolicy(draft) : undefined;
  const change = view && policy && policyChange(view.policy, policy);
  const canConfirm = mode === "apply" ? !!view?.items.length : !!policy && !(mode === "custom" && change === "same");
  const [confirmed, setConfirmed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState("");
  const pending = useRef<"preview" | "write" | null>(null);
  const serial = useRef(0);
  const cancelButton = useRef<HTMLButtonElement>(null);
  const nextBatch = view?.more && !view.items.length && view.unverifiedHistory > 0 && mode === "apply";
  const loadingNext = busy && pending.current === "preview" && !!view;
  const live = useRef(false);
  const owned = () => live.current && current();
  useLayoutEffect(() => {
    live.current = true;
    return () => { live.current = false; };
  }, []);
  useLayoutEffect(() => {
    if (view && !busy) cancelButton.current?.focus();
  }, [view, busy]);
  useEffect(() => {
    if (!view || busy) return;
    const timer = window.setTimeout(() => {
      setView(undefined);
      setConfirmed(false);
      setNote(t("orchestration.retentionFailed"));
    }, Math.max(0, view.expiresAtMs - Date.now()));
    return () => window.clearTimeout(timer);
  }, [view, busy, t]);

  async function dispatch(review: boolean) {
    if (!owned() || pending.current || (review && view && !nextBatch) || (!review && (!view || !confirmed || !canConfirm))) return;
    const token = ++serial.current;
    const active = () => token === serial.current && owned();
    let submitted = false;
    pending.current = review ? "preview" : "write";
    setBusy(true);
    setNote("");
    setConfirmed(false);
    try {
      const requestId = "retention-" + crypto.randomUUID();
      if (review) {
        if (view && !validPreview(view, runId)) throw new Error();
        // The writer alone owns the skip cursor. Never send a local offset,
        // a previous preview ID or any selection when asking for another page.
        const reply = await orchestrationRequest<Preview>("run.retention", { runId, generation, mode: "preview" }, requestId);
        if (!active()) return;
        if (!singleResult(reply, requestId) || !validPreview(reply.result, runId)
          || reply.result.previewId === view?.previewId) throw new Error();
        setMode("apply");
        setView(structuredClone(reply.result));
        return;
      }
      if (!validPreview(view, runId) || (mode !== "apply" && !policy)) throw new Error();
      submitted = true;
      const reply = await orchestrationRequest<Receipt>("run.retention", {
        runId, generation, mode: mode === "apply" ? "apply" : "policy", previewId: view.previewId, confirm: true,
        ...(policy ? { policy: { ...policy } } : {}),
      }, requestId);
      if (!active()) return;
      if (!singleResult(reply, requestId) || !validReceipt(reply.result, view, policy)) throw new Error();
      setView(undefined);
      setNote(policy ? t("orchestration.retentionSaved") : t("orchestration.retentionDone", { count: view.items.length }));
    } catch {
      if (active()) {
        setView(undefined);
        setNote(t(submitted ? "orchestration.retentionUnknown" : "orchestration.retentionFailed"));
      }
    } finally {
      if (active()) {
        pending.current = null;
        setBusy(false);
      }
    }
  }

  function dayField(key: keyof typeof defaults) {
    return {
      type: "number", min: defaults[key], max: maxRetentionDays, step: 1,
      inputMode: "numeric" as const, autoComplete: "off", disabled: busy,
      className: "taomni-input w-full min-w-0", value: draft[key],
      "aria-invalid": !validRetentionDays(key, draft[key]), "aria-describedby": proposed,
      onChange(event: ChangeEvent<HTMLInputElement>) {
        const text = event.currentTarget.value;
        setAdjusted(undefined);
        setDraft((previous) => ({ ...previous, [key]: text }));
        setConfirmed(false);
      },
      onBlur() {
        if (busy || !/^(?:0|-?[1-9][0-9]*)$/.test(draft[key]) || validRetentionDays(key, draft[key])) return;
        const days = Math.min(maxRetentionDays, Math.max(defaults[key], Number(draft[key])));
        setDraft((previous) => ({ ...previous, [key]: String(days) }));
        setAdjusted(days);
        setConfirmed(false);
      },
    };
  }
  const range = (min: number) => ({ min, max: maxRetentionDays });

  const cancel = () => {
    if (pending.current === "write") return;
    serial.current++;
    pending.current = null;
    setBusy(false);
    setView(undefined);
    setConfirmed(false);
  };
  return <>
    <Button data-testid="fleet-retention-preview" busy={busy && !view}
      onClick={() => void dispatch(true)}>{t("orchestration.retentionReview")}</Button>
    {note && <p data-testid="fleet-retention-status" role="status">{note}</p>}
    {view && <Modal title={t("orchestration.retentionReview")} testId="fleet-retention-modal"
      initialFocus='[data-testid="fleet-retention-cancel"]' onCancel={cancel} closeLabel={t("orchestration.settingsClose")}
      footer={<div className="flex flex-wrap gap-2">
        <Button ref={cancelButton} data-testid="fleet-retention-cancel" disabled={busy && !loadingNext}
          onClick={cancel}>{t("orchestration.newRunCancel")}</Button>
        {nextBatch && <Button data-testid="fleet-retention-next" busy={loadingNext} disabled={busy}
          onClick={() => void dispatch(true)}>{t("orchestration.retentionNext")}</Button>}
        <Button data-testid="fleet-retention-apply" variant={mode === "apply" ? "danger" : "primary"} busy={busy && !loadingNext}
          disabled={busy || !confirmed || !canConfirm} onClick={() => void dispatch(false)}>
          {t(mode === "apply" ? "orchestration.retentionDelete" : "orchestration.retentionChange")}
        </Button>
      </div>}>
      <div className="space-y-3 break-words text-xs">
        <p>{runId} · {t("orchestration.retentionPolicy", { ...view.policy })}</p>
        <p data-testid="fleet-retention-impact">{t("orchestration.retentionImpact", { count: view.items.length,
          snapshots: view.protectedSnapshots, usage: view.protectedUsage })}</p>
        {view.unverifiedHistory > 0 && <p role="status">
          {t("orchestration.retentionUnverified", { count: view.unverifiedHistory })}
        </p>}
        <p>{t("orchestration.retentionPreserved")}</p>
        {view.protectedWorktrees.map((row) => <p key={row.id}>{row.id} · {row.artifactRef ?? "—"}</p>)}
        <ul className="max-h-40 overflow-y-auto break-all">
          {view.items.map(({ id, kind }) => <li key={kind + id}>{t(`orchestration.${kinds[kind]}`)} · {id}</li>)}
        </ul>
        {view.more && <p role="status">{t(nextBatch ? "orchestration.retentionSkippedPage" : "orchestration.retentionMore")}</p>}
        <label className="block">{t("orchestration.retentionAction")}
          <select className="taomni-input w-full" data-testid="fleet-retention-mode" disabled={busy}
            value={mode} onChange={(event) => {
              setMode(event.target.value);
              setDraft(retentionDraft(view.policy));
              setAdjusted(undefined);
              setConfirmed(false);
            }}>
            <option value="apply">{t("orchestration.retentionDelete")}</option>
            <option value="annual">{t("orchestration.retentionAnnual")}</option>
            <option value="default">{t("orchestration.retentionDefault")}</option>
            <option value="custom">{t("orchestration.retentionCustom")}</option>
          </select>
        </label>
        {mode === "custom" && <div className="grid min-w-0 gap-2 sm:grid-cols-3">
          <label className="grid min-w-0 gap-1">
            {t("orchestration.retentionAuditDays", range(defaults.auditDays))}
            <input data-testid="fleet-retention-audit-days" {...dayField("auditDays")} />
          </label>
          <label className="grid min-w-0 gap-1">
            {t("orchestration.retentionUsageDays", range(defaults.usageDays))}
            <input data-testid="fleet-retention-usage-days" {...dayField("usageDays")} />
          </label>
          <label className="grid min-w-0 gap-1">
            {t("orchestration.retentionContentDays", range(defaults.contentDays))}
            <input data-testid="fleet-retention-content-days" {...dayField("contentDays")} />
          </label>
        </div>}
        {mode !== "apply" && <div id={proposed} data-testid="fleet-retention-proposed"
          role="status" aria-atomic="true" className="space-y-1">
          {adjusted && <p>{t("orchestration.retentionAdjusted", { days: adjusted })}</p>}
          {!policy ? <p className="text-[var(--taomni-danger-text)]">{t("orchestration.retentionInvalidDays")}</p>
            : !canConfirm ? <p>{t("orchestration.retentionUnchanged")}</p>
            : <>
              <p>{t("orchestration.retentionProposed")} {t("orchestration.retentionPolicy", { ...policy })}</p>
              {change === "shorter" && <p className="text-[var(--taomni-warning-text)]">{t("orchestration.retentionShorter")}</p>}
            </>}
        </div>}
        <label className="flex min-h-6 items-start gap-2">
          <input type="checkbox" className="taomni-checkbox" disabled={busy || !canConfirm}
            aria-describedby={mode === "apply" ? undefined : proposed}
            data-testid="fleet-retention-confirm" checked={confirmed} onChange={(event) => setConfirmed(event.target.checked)} />
          {t(mode === "apply" ? "orchestration.retentionConsent" : "orchestration.retentionPolicyConsent")}
        </label>
      </div>
    </Modal>}
  </>;
}
