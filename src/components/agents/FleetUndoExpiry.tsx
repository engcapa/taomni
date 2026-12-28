import { useEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { dismissCopies, expiryStates, readUndoCopies, retireCopy, selectable, type UndoPage } from "../../lib/orchestration/documentExpiry";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";

interface Props {
  runId: string;
  generation: string;
  epoch: number;
}

export function FleetUndoExpiry({ runId, generation, epoch }: Props) {
  const t = useT();
  const [page, setPage] = useState<UndoPage>();
  const [selection, setSelection] = useState("");
  const [confirmed, setConfirmed] = useState(false);
  const [note, setNote] = useState<"removed" | "absenceRecorded" | "error">();
  const [busy, setBusy] = useState<"open" | "next" | "dismiss" | "apply">();
  const active = useRef(false);
  const pending = useRef(false);
  const cancel = useRef<HTMLButtonElement>(null);
  const selected = page?.items.find((item) => item.id === selection && selectable(item));
  const missing = selected?.state === "missing";
  const binding = { runId, generation };

  function current() {
    const fleet = useOrchestrationStore.getState();
    const vault = useVaultStore.getState();
    return active.current && fleet.windowLabel === "main" && fleet.generation === generation && fleet.connected
      && fleet.capabilities.includes("document.expiry") && !vault.requiresUnlock && vault.state !== "locked"
      && !vault.transitionPending && vault.securityEpoch === epoch
      && fleet.runs.some((run) => run.id === runId && run.state === "archived");
  }

  useEffect(() => {
    active.current = true;
    return () => { active.current = false; };
  }, []);

  function reset() {
    setPage(undefined);
    setConfirmed(false);
    setSelection("");
  }

  useEffect(() => {
    if (!page || busy) return;
    cancel.current?.focus({ preventScroll: true });
    const timeout = setTimeout(() => {
      if (!pending.current && current()) {
        reset();
        setNote("error");
      }
    }, Math.max(0, page.expiresAtMs - Date.now()));
    return () => clearTimeout(timeout);
  }, [page, busy]);

  async function act(verb: NonNullable<typeof busy>) {
    if (pending.current || !current() || (verb === "apply" && (!selected || !confirmed))) return;
    pending.current = true;
    setBusy(verb);
    setConfirmed(false);
    setNote(undefined);
    try {
      if (verb === "open" || (verb === "next" && page?.more)) {
        const view = await readUndoCopies(binding, verb === "next" ? page : undefined);
        if (current()) {
          setSelection("");
          setPage(view);
        }
      } else if (page && verb === "dismiss") {
        await dismissCopies(binding, page.previewId);
        if (current()) reset();
      } else if (page && verb === "apply" && selected) {
        const status = await retireCopy(binding, page, selected.id);
        if (current()) {
          reset();
          setNote(status === "removed" ? "removed" : "absenceRecorded");
        }
      }
    } catch {
      if (current()) {
        reset();
        setNote("error");
      }
    } finally {
      pending.current = false;
      if (active.current) setBusy(undefined);
    }
  }

  return <>
    <Button data-testid="fleet-undo-expiry" busy={busy === "open"} disabled={!!busy || !!page}
      onClick={() => void act("open")}>{t("orchestration.copyReview")}</Button>
    {note && <p data-testid="fleet-copy-notice" role={note === "error" ? "alert" : "status"}>
      {t(note === "error" ? "orchestration.copyError" : note === "removed" ? "orchestration.copyRemoved" : "orchestration.copyObserved")}
    </p>}
    {page && <Modal testId="fleet-copy-modal" title={t("orchestration.copyReview")} closeLabel={t("orchestration.settingsClose")}
      initialFocus='[data-testid="fleet-copy-cancel"]' onCancel={() => void act("dismiss")}
      footer={<div className="flex flex-wrap gap-2">
        <Button ref={cancel} data-testid="fleet-copy-cancel" busy={busy === "dismiss"} disabled={!!busy}
          onClick={() => void act("dismiss")}>{t("orchestration.newRunCancel")}</Button>
        {page.more && <Button data-testid="fleet-copy-next" busy={busy === "next"} disabled={!!busy}
          onClick={() => void act("next")}>{t("orchestration.copyNext")}</Button>}
        <Button data-testid="fleet-copy-apply" variant={missing ? "primary" : "danger"} busy={busy === "apply"}
          disabled={!!busy || !selected || !confirmed} onClick={() => void act("apply")}>
          {t(missing ? "orchestration.copyRecord" : "orchestration.copyRemove")}
        </Button>
      </div>}>
      <div className="space-y-3 break-words text-xs">
        <p>{t("orchestration.copyPolicy", { run: runId, days: page.contentDays })}</p>
        <p>{t("orchestration.copyLimit")}</p>
        {!page.items.length && <p>{t("orchestration.copyEmpty")}</p>}
        <ul data-testid="fleet-copy-entries" className="max-h-48 space-y-2 overflow-y-auto">
          {page.items.map((row) => <li key={row.id}>
            <p>{row.taskId} · {t(row.copy === "beforeEdit" ? "orchestration.copyOriginal" : "orchestration.copyRecovery")}</p>
            <p>{t(expiryStates[row.state])}{row.bytes !== null && " · " + t("orchestration.copyBytes", { count: row.bytes })}</p>
            <p>{t("orchestration.copyDue", { date: new Date(row.eligibleAtMs).toLocaleString() })}</p>
            <p className="break-all font-mono">{row.id}</p>
          </li>)}
        </ul>
        <label className="block">
          {t("orchestration.copySelect")}
          <select data-testid="fleet-copy-choice" className="taomni-input w-full" value={selection}
            disabled={!!busy || !page.items.some(selectable)} onChange={(e) => {
              setConfirmed(false);
              setSelection(e.target.value);
            }}>
            <option value="">{t("orchestration.copyNone")}</option>
            {page.items.filter(selectable).map((row) => <option key={row.id} value={row.id}>
              {row.taskId} · {row.id}
            </option>)}
          </select>
        </label>
        {selected && <p data-testid="fleet-copy-selection" className="break-all">
          {selected.id} · {t(expiryStates[selected.state])}
        </p>}
        <label className="flex min-h-6 items-start gap-2">
          <input type="checkbox" data-testid="fleet-copy-confirm" className="taomni-checkbox" checked={confirmed}
            disabled={!selected || !!busy} onChange={(e) => setConfirmed(e.target.checked)} />
          {t(missing ? "orchestration.copyConsentMissing" : "orchestration.copyConsent")}
        </label>
      </div>
    </Modal>}
  </>;
}
