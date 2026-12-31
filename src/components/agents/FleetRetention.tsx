import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { orchestrationRequest } from "../../lib/orchestration/ipc";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";

import {
  annual, defaults, kinds, validPreview, validReceipt, type RetentionPreview as Preview, type RetentionReceipt as Receipt,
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
  const [confirmed, setConfirmed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState("");
  const pending = useRef(false);
  const live = useRef(false);
  const owned = () => live.current && current();
  useLayoutEffect(() => {
    live.current = true;
    return () => { live.current = false; };
  }, []);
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
    if (!owned() || pending.current || (review && view) || (!review && (!view || !confirmed))) return;
    let submitted = false;
    pending.current = true;
    setBusy(true);
    setNote("");
    setConfirmed(false);
    try {
      const requestId = "retention-" + crypto.randomUUID();
      if (review) {
        const reply = await orchestrationRequest<Preview>("run.retention", { runId, generation, mode: "preview" }, requestId);
        if (!owned()) return;
        if (reply?.ok !== true || reply.requestId !== requestId || !validPreview(reply.result, runId)) throw new Error();
        setMode("apply");
        setView(reply.result);
        return;
      }
      if (!validPreview(view, runId) || !["apply", "annual", "default"].includes(mode)
        || (mode === "apply" && !view.items.length)) throw new Error();
      const policy = mode === "annual" ? annual : mode === "default" ? defaults : undefined;
      submitted = true;
      const reply = await orchestrationRequest<Receipt>("run.retention", {
        runId, generation, mode: policy ? "policy" : "apply", previewId: view.previewId, confirm: true,
        ...(policy ? { policy } : {}),
      }, requestId);
      if (!owned()) return;
      if (reply?.ok !== true || reply.requestId !== requestId || !validReceipt(reply.result, view, policy)) throw new Error();
      setView(undefined);
      setNote(policy ? t("orchestration.retentionSaved") : t("orchestration.retentionDone", { count: view.items.length }));
    } catch {
      if (owned()) {
        setView(undefined);
        setNote(t(submitted ? "orchestration.retentionUnknown" : "orchestration.retentionFailed"));
      }
    } finally {
      pending.current = false;
      if (owned()) setBusy(false);
    }
  }

  const cancel = () => { if (!pending.current) { setView(undefined); setConfirmed(false); } };
  return <>
    <Button data-testid="fleet-retention-preview" busy={busy && !view}
      onClick={() => void dispatch(true)}>{t("orchestration.retentionReview")}</Button>
    {note && <p data-testid="fleet-retention-status" role="status">{note}</p>}
    {view && <Modal title={t("orchestration.retentionReview")} testId="fleet-retention-modal"
      initialFocus='[data-testid="fleet-retention-cancel"]' onCancel={cancel} closeLabel={t("orchestration.settingsClose")}
      footer={<div className="flex flex-wrap gap-2">
        <Button data-testid="fleet-retention-cancel" disabled={busy} onClick={cancel}>{t("orchestration.newRunCancel")}</Button>
        <Button data-testid="fleet-retention-apply" variant={mode === "apply" ? "danger" : "primary"} busy={busy}
          disabled={!confirmed || (mode === "apply" && !view.items.length)} onClick={() => void dispatch(false)}>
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
        {view.more && <p>{t("orchestration.retentionMore")}</p>}
        <label className="block">{t("orchestration.retentionAction")}
          <select className="taomni-input w-full" data-testid="fleet-retention-mode" disabled={busy}
            value={mode} onChange={(event) => { setMode(event.target.value); setConfirmed(false); }}>
            <option value="apply">{t("orchestration.retentionDelete")}</option>
            <option value="annual">{t("orchestration.retentionAnnual")}</option>
            <option value="default">{t("orchestration.retentionDefault")}</option>
          </select>
        </label>
        <label className="flex min-h-6 items-start gap-2">
          <input type="checkbox" className="taomni-checkbox" disabled={busy || (mode === "apply" && !view.items.length)}
            data-testid="fleet-retention-confirm" checked={confirmed} onChange={(event) => setConfirmed(event.target.checked)} />
          {t(mode === "apply" ? "orchestration.retentionConsent" : "orchestration.retentionPolicyConsent")}
        </label>
      </div>
    </Modal>}
  </>;
}
