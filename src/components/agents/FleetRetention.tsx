import { useEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { orchestrationRequest } from "../../lib/orchestration/ipc";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";

type Policy = { auditDays: number; usageDays: number; contentDays: number };
type Preview = {
  runId: string;
  policy: Policy;
  previewId: string;
  expiresAtMs: number;
  items: { id: string; kind: "audit" | "usage" | "message" | "snapshot" | "history" }[];
  protectedWorktrees: { id: string; artifactRef: string | null }[];
  protectedSnapshots: number;
  protectedUsage: number;
  unverifiedHistory: number;
  index: "transient";
  backupsChanged: false;
  more: boolean;
};
type Receipt = { runId: string; mode: "policy" | "apply"; expired: number; policy?: Policy };
type Props = { runId: string; generation: string };

const defaults = { auditDays: 90, usageDays: 92, contentDays: 30 };
const annual = { auditDays: 365, usageDays: 365, contentDays: 365 };
const kinds = { audit: "retentionAudit", usage: "retentionUsage", message: "retentionMessage", snapshot: "retentionSnapshot", history: "retentionHistory" } as const;

function validPreview(view: Preview | undefined, runId: string): view is Preview {
  const count = (n: number) => Number.isSafeInteger(n) && n >= 0;
  return view?.runId === runId && view.backupsChanged === false && view.index === "transient" && typeof view.more === "boolean"
    && typeof view.previewId === "string" && !!view.previewId && count(view.expiresAtMs) && view.expiresAtMs > Date.now()
    && count(view.protectedSnapshots) && count(view.protectedUsage) && count(view.unverifiedHistory)
    && Array.isArray(view.items) && view.items.length <= 100
    && view.items.every((item) => Object.hasOwn(kinds, item.kind) && /^[0-9a-f]{64}$/.test(item.id))
    && (!view.items.some((item) => item.kind === "history") || view.items.length === 1)
    && Array.isArray(view.protectedWorktrees) && view.protectedWorktrees.length <= 100
    && view.protectedWorktrees.every((item) => typeof item.id === "string" && (item.artifactRef === null || typeof item.artifactRef === "string"))
    && (Object.keys(defaults) as (keyof Policy)[]).every((key) => count(view.policy[key])
      && view.policy[key] >= defaults[key] && view.policy[key] <= 3650);
}

export function FleetRetention({ runId, generation }: Props) {
  const t = useT();
  const [view, setView] = useState<Preview>();
  const [mode, setMode] = useState("apply");
  const [confirmed, setConfirmed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState("");
  const pending = useRef(false);
  const live = useRef(false);
  useEffect(() => {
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
    if (pending.current || (!review && (!view || !confirmed))) return;
    pending.current = true;
    setBusy(true);
    setNote("");
    setConfirmed(false);
    try {
      if (review) {
        const { ok, result } = await orchestrationRequest<Preview>("run.retention", { runId, generation, mode: "preview" });
        if (!live.current) return;
        if (!ok || !validPreview(result, runId)) throw new Error();
        setMode("apply");
        setView(result);
        return;
      }
      if (!view || view.expiresAtMs <= Date.now()) throw new Error();
      const policy = mode === "annual" ? annual : defaults;
      const action = mode === "apply" ? "apply" : "policy";
      const { ok, result } = await orchestrationRequest<Receipt>("run.retention", {
        runId, generation, mode: action, previewId: view.previewId, confirm: true,
        ...(action === "policy" ? { policy } : {}),
      });
      if (!live.current) return;
      if (!ok || result?.mode !== action || result.runId !== runId
        || result.expired !== (action === "apply" ? view.items.length : 0)
        || (action === "policy" && (Object.keys(policy) as (keyof Policy)[]).some((key) => result.policy?.[key] !== policy[key]))) {
        throw new Error();
      }
      setView(undefined);
      setNote(action === "apply" ? t("orchestration.retentionDone", { count: result.expired }) : t("orchestration.retentionSaved"));
    } catch {
      if (live.current) {
        setView(undefined);
        setNote(t("orchestration.retentionFailed"));
      }
    } finally {
      pending.current = false;
      if (live.current) setBusy(false);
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
