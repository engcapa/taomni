import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import {
  applyRetirement, dismissArtifact, inspectArtifact, listArtifacts,
  type ArchiveTarget, type ArtifactPage, type ArtifactReview,
} from "../../lib/orchestration/artifactRetirement";
import { useArchivedOwner } from "./useArchivedOwner";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";
import { useDeadline } from "./FleetApproval";

const labels = {
  register: "orchestration.artifactRegister",
  remove: "orchestration.artifactRemove",
  recordAbsence: "orchestration.artifactRecord",
} as const;
const permissions = {
  register: "orchestration.artifactRegisterConsent",
  remove: "orchestration.artifactRemoveConsent",
  recordAbsence: "orchestration.artifactRecordConsent",
} as const;
const messages = {
  registered: "orchestration.artifactRegistered",
  removed: "orchestration.artifactRemoved",
  absenceRecorded: "orchestration.artifactRecorded",
  unavailable: "orchestration.artifactReviewUnavailable",
  failed: "orchestration.artifactError",
} as const;
type Step = "open" | "next" | "inspect" | "back" | "close" | "apply";

export function FleetArtifactRetirement({ epoch, ...target }: ArchiveTarget & { epoch: number }) {
  const owner = useArchivedOwner(target, { epoch, capability: "artifact.retirement" });
  return owner.key ? <Retirement key={owner.key} target={target} owned={owner.current} /> : null;
}

function Retirement({ target, owned }: { target: ArchiveTarget; owned: () => boolean }) {
  const t = useT();
  const [page, setPage] = useState<ArtifactPage>();
  const [ticket, setTicket] = useState<ArtifactReview>();
  const [chosen, setChosen] = useState("");
  const [confirmed, setConfirmed] = useState(false);
  const [refusal, setRefusal] = useState<"unverified" | "protected">();
  const [message, setMessage] = useState<keyof typeof messages>();
  const [busy, setBusy] = useState<Step>();
  const pending = useRef(false);
  const active = useRef(false);
  const opener = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const expired = useDeadline(ticket?.expiresAtMs);
  const selected = page?.items.find((item) => item.worktreeId === chosen);
  function current() {
    return active.current && owned();
  }

  useLayoutEffect(() => {
    active.current = true;
    return () => { active.current = false; };
  }, []);
  useEffect(() => {
    if (page && !busy) cancel.current?.focus({ preventScroll: true });
  }, [page, busy, expired]);

  function reset() {
    setPage(undefined);
    setTicket(undefined);
    setChosen("");
    setRefusal(undefined);
    setConfirmed(false);
  }

  async function act(step: Step) {
    if (pending.current || !current()) return;
    if (step === "apply" && (!ticket || !page || !selected || !confirmed || expired || ticket.worktreeId !== chosen)) return;
    pending.current = true;
    setBusy(step);
    setConfirmed(false);
    setMessage(undefined);
    setRefusal(undefined);
    try {
      if (step === "open" || (step === "next" && page?.more && !ticket)) {
        const list = await listArtifacts(target, step === "next" ? page : undefined);
        if (!current()) return;
        reset();
        setPage(list);
      } else if (step === "inspect" && page && selected && !ticket) {
        const view = await inspectArtifact(target, selected, page);
        if (!current()) return;
        if (typeof view === "string") setRefusal(view);
        else setTicket(view);
      } else if (step === "back" || step === "close") {
        if (ticket && page) await dismissArtifact(target, ticket, page);
        if (!current()) return;
        setTicket(undefined);
        if (step === "close") reset();
      } else if (step === "apply" && ticket && page && selected) {
        const status = await applyRetirement(target, ticket, page, selected);
        if (!current()) return;
        reset();
        setMessage(status);
      }
    } catch {
      if (current()) { reset(); setMessage(step === "apply" ? "failed" : "unavailable"); }
    } finally {
      pending.current = false;
      if (active.current) setBusy(undefined);
    }
  }

  return <>
    <Button ref={opener} data-testid="fleet-artifact-open" busy={busy === "open"} disabled={!!page || !!busy}
      onClick={() => void act("open")}>{t("orchestration.artifactTitle")}</Button>
    {message && <p role={message === "failed" || message === "unavailable" ? "alert" : "status"} data-testid="fleet-artifact-notice">
      {t(messages[message])}
    </p>}
    {page && <Modal testId="fleet-artifact-modal" title={t("orchestration.artifactTitle")}
      initialFocus='[data-testid="fleet-artifact-cancel"]' returnFocus={opener.current} closeLabel={t("orchestration.settingsClose")}
      onCancel={() => void act("close")}
      footer={<div className="flex flex-wrap gap-2">
        <Button ref={cancel} data-testid="fleet-artifact-cancel" disabled={!!busy} busy={busy === "close"}
          onClick={() => void act("close")}>{t("orchestration.newRunCancel")}</Button>
        {ticket ? <>
          <Button data-testid="fleet-artifact-back" disabled={!!busy} busy={busy === "back"}
            onClick={() => void act("back")}>{t("orchestration.artifactBack")}</Button>
          <Button data-testid="fleet-artifact-apply" variant={ticket.decision === "remove" ? "danger" : "primary"}
            busy={busy === "apply"} disabled={!!busy || !confirmed || expired} onClick={() => void act("apply")}>
            {t(labels[ticket.decision])}
          </Button>
        </> : <>
          {page.more && <Button data-testid="fleet-artifact-next" disabled={!!busy} busy={busy === "next"}
            onClick={() => void act("next")}>{t("orchestration.artifactNext")}</Button>}
          <Button data-testid="fleet-artifact-check" disabled={!!busy || !selected} busy={busy === "inspect"}
            onClick={() => void act("inspect")}>{t("orchestration.artifactCheck")}</Button>
        </>}
      </div>}>
      <div className="space-y-3 break-words text-xs">
        <p>{t("orchestration.artifactPolicy", { run: target.runId, days: page.contentDays })}</p>
        <p>{t("orchestration.artifactScope")}</p>
        {!page.items.length && <p>{t("orchestration.artifactEmpty")}</p>}
        {!ticket && !!page.items.length && <label className="block">
          {t("orchestration.artifactSelect")}
          <select className="taomni-input w-full" data-testid="fleet-artifact-choice" disabled={!!busy}
            value={chosen} onChange={(e) => { setChosen(e.target.value); setRefusal(undefined); }}>
            <option value="">{t("orchestration.artifactChoose")}</option>
            {page.items.map((item) => <option key={item.worktreeId} value={item.worktreeId}>
              {item.taskId} · {item.worktreeId}
            </option>)}
          </select>
        </label>}
        {selected && <div data-testid="fleet-artifact-selection" className="space-y-1 break-all">
          <p>{selected.taskId} · {selected.worktreeId} · {new Date(selected.preservedAtMs).toLocaleString()}</p>
          {selected.dirty && <p className="text-[var(--taomni-warning-text)]">{t("orchestration.artifactDirty")}</p>}
          {selected.pending && <p role="status">{t("orchestration.artifactPending")}</p>}
        </div>}
        {refusal && <p role="alert" data-testid="fleet-artifact-protected">
          {t(refusal === "protected" ? "orchestration.artifactProtected" : "orchestration.artifactUnverified")}
        </p>}
        {ticket && <>
          <div data-testid="fleet-artifact-target" className="select-text space-y-1 break-all font-mono" dir="ltr">
            <p>{ticket.repoRoot}</p>
            <p>{ticket.reference}</p>
            <p>{ticket.treeOid}</p>
          </div>
          <p role={expired ? "alert" : "status"}>{expired ? t("orchestration.artifactExpired")
            : t("orchestration.artifactDeadline", { time: new Date(ticket.expiresAtMs).toLocaleTimeString() })}</p>
          <label className="flex min-h-6 items-start gap-2">
            <input type="checkbox" className="taomni-checkbox" data-testid="fleet-artifact-confirm"
              disabled={!!busy || expired} checked={confirmed && !expired} onChange={(e) => setConfirmed(e.target.checked)} />
            {t(permissions[ticket.decision])}
          </label>
        </>}
      </div>
    </Modal>}
  </>;
}
