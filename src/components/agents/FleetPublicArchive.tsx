import { useId, useLayoutEffect, useRef, type RefObject } from "react";
import { CircleAlert } from "lucide-react";
import { useT } from "../../lib/i18n";
import { publicArchive } from "../../lib/orchestration/localPlan";
import {
  approveArchive, archiveHistory, archiveSubset, checkArchive, chooseArchive, dismissArchive,
  maxArchiveSelection, reviewArchive, revokeArchive, type ArchiveDisclosure, type ChosenArchive, type Member,
} from "../../lib/orchestration/publicArchive";
import { receiptStates, unclaimed } from "../../lib/orchestration/publicWorkbook";
import { Button } from "../ui/Button";
import { useDisclosureOwner, type DisclosureTask } from "./useDisclosureOwner";
import { useDisclosureSession } from "./useDisclosureSession";

const messages = {
  expired: "orchestration.publicCellsExpired",
  cancelled: "orchestration.archiveCancelled",
  failed: "orchestration.archiveFailure",
  unknown: "orchestration.publicCellsUnknown",
  lost: "orchestration.publicCellsCheckHistory",
} as const;
const states = {
  ...receiptStates,
  reading: "orchestration.archiveReading",
  ready: "orchestration.archiveReady",
  failed: "orchestration.archiveFailed",
  consumed: "orchestration.workerWordConsumed",
} as const;
const pageSize = 8;
type Selection = { page: number; numbers: number[] };

interface Browsing {
  page: number;
  busy: boolean;
  hint: string;
  invalid: boolean;
  focus: RefObject<HTMLInputElement | null>;
  toggle: (number: number) => void;
}

function Members({ entries, numbers, browse }: { entries: Member[]; numbers: number[]; browse?: Browsing }) {
  const t = useT();
  const title = t(browse ? "orchestration.archiveInventory" : "orchestration.archiveReview", {
    count: entries.length, bytes: entries.reduce((sum, row) => sum + row.bytes, 0),
  });
  const offset = (browse?.page ?? 0) * pageSize;
  const visible = browse ? entries.slice(offset, offset + pageSize) : entries;
  const full = numbers.length >= maxArchiveSelection;
  return (
    <div className="max-h-56 overflow-auto" role="region" tabIndex={0} aria-label={title} data-testid="fleet-archive-members">
      <table className="w-full text-left">
        <caption className="text-left font-semibold">{title}</caption>
        <thead><tr>
          <th scope="col">{t("orchestration.archiveName")}</th>
          <th scope="col">{t("orchestration.archiveSize")}</th>
        </tr></thead>
        <tbody>{visible.map((entry, index) => {
          const ordinal = browse ? offset + index + 1 : numbers[index];
          const checked = numbers.includes(ordinal);
          return (
            <tr key={entry.path} className="border-t border-[var(--taomni-card-border)]">
              <th scope="row" dir="ltr" className="break-all py-1 pe-2 align-top font-normal">
                {browse ? (
                  <label className="flex min-h-6 items-center gap-2">
                    <input type="checkbox" className="taomni-checkbox" data-testid={`fleet-archive-item-${index + 1}`}
                      ref={index === 0 ? browse.focus : undefined} checked={checked}
                      aria-describedby={browse.invalid ? browse.hint + " " + browse.hint + "-invalid" : browse.hint}
                      aria-invalid={browse.invalid} onChange={() => browse.toggle(ordinal)}
                      disabled={browse.busy || (full && !checked)} />
                    <span>{ordinal}. <bdi>{entry.path}</bdi></span>
                  </label>
                ) : <span>{ordinal}. <bdi>{entry.path}</bdi></span>}
              </th>
              <td className="py-1 pe-2 align-top tabular-nums">{entry.bytes}</td>
            </tr>
          );
        })}</tbody>
      </table>
    </div>
  );
}

export function FleetPublicArchive(props: DisclosureTask) {
  const { subscriptionId, live } = useDisclosureOwner(props, publicArchive);
  if (!subscriptionId) return null;
  const { task, generation, epoch, readOnly } = props;
  const key = JSON.stringify([subscriptionId, generation, epoch, readOnly, live, task.id, task.runId, task.agentId,
    task.revision, task.state, task.dispatchState, task.activeDispatchId, task.slotHeld, task.operationId]);
  return <Panel key={key} {...props} live={live} subscriptionId={subscriptionId} />;
}

function Panel(props: DisclosureTask & { subscriptionId: string; live: boolean }) {
  const t = useT();
  const hint = useId();
  const choose = useRef<HTMLButtonElement>(null);
  const member = useRef<HTMLInputElement>(null);
  const discard = useRef<HTMLButtonElement>(null);
  const refresh = useRef<HTMLButtonElement>(null);
  const session = useDisclosureSession<ChosenArchive, ArchiveDisclosure, Selection, "member">(props, {
    action: publicArchive,
    first: "member",
    empty: { page: 0, numbers: [] },
    valid: (file, { numbers }) => !!archiveSubset(file.file, numbers),
    choose: chooseArchive,
    review: (b, file, { numbers }) => reviewArchive(b, file, numbers),
    check: checkArchive,
    approve: approveArchive,
    dismiss: dismissArchive,
    history: archiveHistory,
    revoke: revokeArchive,
  });
  const { task, live } = props;
  const { file, view, consent, setConsent, open, history, busy, notice, focus, setFocus, invalid, perform } = session;
  const { page, numbers } = session.selectionValue;
  const pages = Math.ceil((file?.file.entries.length ?? 0) / pageSize);
  const full = numbers.length === maxArchiveSelection;

  useLayoutEffect(() => {
    if (busy) return;
    if (invalid) member.current?.focus();
    if (!focus) return;
    const ref = { choose, member, discard, refresh }[focus].current;
    setFocus(undefined);
    if (ref && !ref.disabled) ref.focus();
    else if (file) discard.current?.focus();
    else refresh.current?.focus();
  }, [busy, focus, setFocus, invalid, file]);

  function toggle(index: number) {
    const selected = numbers.includes(index);
    if (!file?.file.entries[index - 1] || (!selected && full)) return;
    const next = selected ? numbers.filter((n) => n !== index) : [...numbers, index].sort((a, b) => a - b);
    session.edit({ page, numbers: next });
  }

  function navigate(next: number) {
    if (next < 0 || next >= pages) return;
    session.edit({ page: next, numbers });
    setFocus("member");
  }

  return (
    <section className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3 text-xs" aria-busy={!!busy}
      onKeyDown={(e) => {
        if (e.key !== "Escape" || e.repeat || e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229
          || (!file && busy !== "choose")) return;
        e.preventDefault();
        e.stopPropagation();
        session.discard("cancelled");
      }}>
      <h4 className="font-semibold">{t("orchestration.archiveTitle")}</h4>
      <p className="text-[var(--taomni-text-muted)]" data-testid="fleet-archive-scope">
        {t(live ? "orchestration.archiveScope" : "orchestration.publicCellsInactive")}
      </p>
      {!file && busy !== "deliver" && <div className="flex flex-wrap gap-2">
        {live && <Button ref={choose} busy={busy === "choose"} disabled={!!busy || !!open || !history}
          data-testid="fleet-archive-choose" onClick={() => void perform("choose")}>{t("orchestration.archiveChoose")}</Button>}
        <Button ref={refresh} busy={busy === "refresh"} disabled={!!busy} data-testid="fleet-archive-refresh"
          onClick={() => void perform("refresh")}>{t("orchestration.publicCellsRefresh")}</Button>
        {open && !props.readOnly && open.state !== "cancelling" && <Button busy={busy === "withdraw"} disabled={!!busy}
          data-testid="fleet-archive-revoke" onClick={() => void perform("withdraw")}>{t("orchestration.archiveRevoke")}</Button>}
      </div>}
      {file && <p className="break-all" data-testid="fleet-archive-source">
        {t("orchestration.workbookFile", { name: file.file.name, bytes: file.file.bytes, digest: file.file.digest })}
      </p>}
      {file && !view && <>
        <p className="text-[var(--taomni-text-muted)]" id={hint}>{t("orchestration.archiveHint")}</p>
        <Members key={page} entries={file.file.entries} numbers={numbers}
          browse={{ page, hint, busy: !!busy, invalid, focus: member, toggle }} />
        <div className="flex flex-wrap items-center gap-2">
          {pages > 1 && <>
            <Button disabled={!!busy || page === 0} data-testid="fleet-archive-prev" onClick={() => navigate(page - 1)}>
              {t("orchestration.archivePrev")}
            </Button>
            <span role="status" data-testid="fleet-archive-page">{t("orchestration.archivePage", { page: page + 1, pages })}</span>
            <Button disabled={!!busy || page === pages - 1} data-testid="fleet-archive-next" onClick={() => navigate(page + 1)}>
              {t("orchestration.archiveNext")}
            </Button>
          </>}
          <span role="status" data-testid="fleet-archive-count">
            {t("orchestration.archiveCount", { count: numbers.length, max: maxArchiveSelection })}
          </span>
        </div>
        {invalid && <p className="text-ui-warning" role="alert" id={hint + "-invalid"} data-testid="fleet-archive-invalid">
          <CircleAlert aria-hidden="true" className="me-1 inline size-3.5" />{t("orchestration.archiveInvalid")}
        </p>}
      </>}
      {view && <>
        <p className="break-all" data-testid="fleet-archive-recipient">
          {t("orchestration.publicCellsRecipient", {
            agent: view.agentId, run: view.runId, task: task.id, dispatch: task.activeDispatchId ?? "",
          })}
        </p>
        <Members entries={view.entries} numbers={view.memberNumbers} />
        <p data-testid="fleet-archive-deadline">
          {t("orchestration.archiveDeadline", { time: new Date(view.expiresAtMs).toLocaleTimeString() })}
        </p>
        <label className="flex min-h-6 items-start gap-2 break-all">
          <input type="checkbox" className="taomni-checkbox" checked={consent.content} disabled={!!busy}
            data-testid="fleet-archive-content" onChange={(e) => setConsent({ ...consent, content: e.target.checked })} />
          {t("orchestration.archiveConfirm", { count: view.entries.length })}
        </label>
        <label className="flex min-h-6 items-start gap-2 break-all">
          <input type="checkbox" className="taomni-checkbox" checked={consent.recipient} disabled={!!busy}
            data-testid="fleet-archive-recipient-check" onChange={(e) => setConsent({ ...consent, recipient: e.target.checked })} />
          {t("orchestration.workerWordRecipientConsent", { agent: view.agentId })}
        </label>
      </>}
      {(view || open) && <p>{t("orchestration.workerWordKeep")}</p>}
      {(file || busy === "choose" || busy === "deliver") && <div className="flex flex-wrap gap-2">
        <Button ref={discard} data-testid="fleet-archive-discard" disabled={busy === "deliver"}
          onClick={() => session.discard("cancelled")}>{t("orchestration.publicCellsDiscard")}</Button>
        {file && !view && <Button data-testid="fleet-archive-preview" busy={busy === "preview"} disabled={!!busy || !numbers.length}
          onClick={() => void perform("preview")}>{t("orchestration.archivePreview")}</Button>}
        {(view || busy === "deliver") && <Button variant="primary" data-testid="fleet-archive-allow" busy={busy === "deliver"}
          disabled={!!busy || !session.complete || session.expired} onClick={() => void perform("deliver")}>
          {t("orchestration.publicCellsAllow")}
        </Button>}
      </div>}
      {!file && !history && !notice && !busy && <p role="status">{t("orchestration.publicCellsLoading")}</p>}
      {busy && <p role="status" data-testid="fleet-archive-progress">{t(
        busy === "deliver" ? "orchestration.publicCellsApproving"
          : busy === "withdraw" ? "orchestration.archiveStopping"
          : busy === "refresh" ? "orchestration.publicCellsLoading"
          : "orchestration.publicCellsWaiting",
      )}</p>}
      {notice && <p role={notice === "cancelled" ? "status" : "alert"} data-testid="fleet-archive-notice">{t(messages[notice])}</p>}
      {!file && history && <ol className="space-y-1 break-all" data-testid="fleet-archive-history" aria-live="polite">
        {!history.length && <li>{t("orchestration.publicCellsEmpty")}</li>}
        {history.map((row) => <li key={row.operationId}>
          {t(states[row.state])} · {t("orchestration.publicCellsRecord", {
            time: new Date(row.updatedAtMs).toLocaleString(), dispatch: row.dispatchId, operation: row.operationId,
          })}
          {unclaimed(row) && <> · {t("orchestration.workerWordExpiry", { time: new Date(row.expiresAtMs).toLocaleTimeString() })}</>}
        </li>)}
      </ol>}
    </section>
  );
}
