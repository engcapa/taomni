import { CircleAlert } from "lucide-react";
import { useId, useLayoutEffect, useRef } from "react";
import { useT } from "../../lib/i18n";
import { receiptStates, unclaimed } from "../../lib/orchestration/publicWorkbook";
import type { WordDisclosure } from "../../lib/orchestration/publicWordTable";
import { Button } from "../ui/Button";
import { usePublicWordTable, useWordOwner, type WordTask } from "./usePublicWordTable";

const messages = {
  expired: "orchestration.publicCellsExpired",
  cancelled: "orchestration.publicCellsCancelled",
  failed: "orchestration.workerWordFailure",
  unknown: "orchestration.publicCellsUnknown",
  lost: "orchestration.publicCellsCheckHistory",
} as const;

const statuses = {
  ...receiptStates,
  ready: "orchestration.workerWordReady",
  consumed: "orchestration.workerWordConsumed",
} as const;

function Values({ view }: { view: WordDisclosure }) {
  const t = useT();
  const title = t("orchestration.wordTableCaption", { index: view.table.index, range: view.range });
  return (
    <div className="max-h-56 overflow-auto" role="region" tabIndex={0} aria-label={title} data-testid="fleet-word-public-values">
      <table className="w-full text-left">
        <caption className="break-all text-left font-semibold">{title}</caption>
        <thead><tr>
          <th scope="col">{t("orchestration.workbookAddress")}</th>
          <th scope="col">{t("orchestration.workbookValue")}</th>
        </tr></thead>
        <tbody>{view.cells.map((cell) => (
          <tr key={cell.address} className="border-t border-[var(--taomni-card-border)]">
            <th scope="row" dir="ltr" className="py-1 pe-2 align-top font-normal tabular-nums">{cell.address}</th>
            <td className="whitespace-pre-wrap break-all py-1 align-top">
              {cell.kind === "blank" ? <em>{t("orchestration.workbookBlank")}</em> : <bdi>{cell.value}</bdi>}
            </td>
          </tr>
        ))}</tbody>
      </table>
    </div>
  );
}

export function FleetPublicWordTable(props: WordTask) {
  const { subscriptionId, live } = useWordOwner(props);
  if (!subscriptionId) return null;
  const { task, generation, epoch, readOnly } = props;
  const key = JSON.stringify([subscriptionId, generation, epoch, readOnly, live, task.id, task.runId, task.agentId,
    task.revision, task.state, task.dispatchState, task.activeDispatchId, task.slotHeld, task.operationId]);
  return <Panel key={key} {...props} live={live} subscriptionId={subscriptionId} />;
}

function Panel(props: WordTask & { subscriptionId: string; live: boolean }) {
  const t = useT();
  const hint = useId();
  const choose = useRef<HTMLButtonElement>(null);
  const table = useRef<HTMLSelectElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const discard = useRef<HTMLButtonElement>(null);
  const refresh = useRef<HTMLButtonElement>(null);
  const session = usePublicWordTable(props);
  const { task, live } = props;
  const { file, view, consent, setConsent, open, history, busy, notice, focus, setFocus, invalid, perform } = session;

  useLayoutEffect(() => {
    if (busy) return;
    if (invalid) field.current?.focus();
    if (!focus) return;
    const ref = { choose, table, discard, refresh }[focus].current;
    setFocus(undefined);
    if (ref && !ref.disabled) ref.focus();
    else refresh.current?.focus();
  }, [busy, invalid, focus, setFocus]);

  return (
    <section className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3 text-xs" aria-busy={!!busy}
      onKeyDown={(e) => {
        if (e.key !== "Escape" || e.repeat || e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229
          || (!file && busy !== "choose")) return;
        e.preventDefault();
        e.stopPropagation();
        session.discard("cancelled");
      }}>
      <h4 className="font-semibold">{t("orchestration.workerWordTitle")}</h4>
      <p data-testid="fleet-word-public-scope" className="text-[var(--taomni-text-muted)]">
        {t(live ? "orchestration.workerWordScope" : "orchestration.publicCellsInactive")}
      </p>
      {!file && busy !== "deliver" && <div className="flex flex-wrap gap-2">
        {live && <Button ref={choose} busy={busy === "choose"} disabled={!!busy || !!open || !history} data-testid="fleet-word-public-choose"
          onClick={() => void perform("choose")}>{t("orchestration.workerWordSelect")}</Button>}
        <Button ref={refresh} busy={busy === "refresh"} disabled={!!busy} data-testid="fleet-word-public-refresh"
          onClick={() => void perform("refresh")}>{t("orchestration.publicCellsRefresh")}</Button>
        {open && !props.readOnly && open.state !== "cancelling" && <Button busy={busy === "withdraw"} disabled={!!busy}
          data-testid="fleet-word-public-revoke" onClick={() => void perform("withdraw")}>
          {t("orchestration.publicCellsRevoke")}
        </Button>}
      </div>}
      {file && <p data-testid="fleet-word-public-source" className="break-all">
        {t("orchestration.workbookFile", { name: file.file.name, bytes: file.file.bytes, digest: file.file.digest })}
      </p>}
      {file && !view && <>
        <label className="block">{t("orchestration.wordTableLabel")} *
          <select ref={table} value={session.table} className="taomni-input w-full" aria-required="true"
            data-testid="fleet-word-public-table" disabled={!!busy} aria-describedby={hint}
            onChange={(e) => session.chooseTable(e.target.value)}>
            <option value="">{t("orchestration.wordTablePick")}</option>
            {file.file.tables.map((item) => <option key={item.index} value={item.index}>
              {t("orchestration.wordTableOption", { index: item.index, rows: item.rows, columns: item.columns })}
            </option>)}
          </select>
        </label>
        <label className="block">{t("orchestration.workbookRange")} *
          <input ref={field} value={session.range} className="taomni-input w-full" data-testid="fleet-word-public-range"
            autoComplete="off" spellCheck={false} autoCapitalize="off" maxLength={21} dir="ltr"
            disabled={!!busy || !session.table} aria-required="true" aria-invalid={invalid}
            aria-describedby={invalid ? hint + " " + hint + "-invalid" : hint}
            onChange={(e) => session.editRange(e.target.value)}
            onKeyDown={(e) => {
              if (e.key !== "Enter" || e.repeat || e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229) return;
              e.preventDefault();
              e.stopPropagation();
              if (session.range) void perform("preview");
            }} />
        </label>
        <p className="text-[var(--taomni-text-muted)]" id={hint}>{t("orchestration.workerWordHint")}</p>
        {invalid && <p role="alert" className="text-ui-warning" id={hint + "-invalid"} data-testid="fleet-word-public-invalid">
          <CircleAlert aria-hidden="true" className="me-1 inline size-3.5" />{t("orchestration.workerWordInvalid")}
        </p>}
      </>}
      {view && <>
        <p data-testid="fleet-word-public-recipient" className="break-all">
          {t("orchestration.publicCellsRecipient", {
            agent: view.agentId, run: view.runId, task: task.id, dispatch: task.activeDispatchId ?? "",
          })}
        </p>
        <p>{t("orchestration.workerWordContents")}</p>
        <Values view={view} />
        <p data-testid="fleet-word-public-deadline">
          {t("orchestration.publicCellsDeadline", { time: new Date(view.expiresAtMs).toLocaleTimeString() })}
        </p>
        <label className="flex min-h-6 items-start gap-2 break-all">
          <input className="taomni-checkbox" type="checkbox" data-testid="fleet-word-public-content" checked={consent.content}
            disabled={!!busy} onChange={(e) => setConsent({ ...consent, content: e.target.checked })} />
          {t("orchestration.workerWordContentConsent", { index: view.table.index, range: view.range })}
        </label>
        <label className="flex min-h-6 items-start gap-2 break-all">
          <input className="taomni-checkbox" type="checkbox" data-testid="fleet-word-public-recipient-check"
            checked={consent.recipient} disabled={!!busy}
            onChange={(e) => setConsent({ ...consent, recipient: e.target.checked })} />
          {t("orchestration.workerWordRecipientConsent", { agent: view.agentId })}
        </label>
      </>}
      {(view || open) && <p>{t("orchestration.workerWordKeep")}</p>}
      {(file || busy === "choose" || busy === "deliver") && <div className="flex flex-wrap gap-2">
        <Button ref={discard} data-testid="fleet-word-public-discard" disabled={busy === "deliver"}
          onClick={() => session.discard("cancelled")}>{t("orchestration.publicCellsDiscard")}</Button>
        {file && !view && <Button data-testid="fleet-word-public-preview" busy={busy === "preview"} disabled={!!busy || !session.range || !session.table}
          onClick={() => void perform("preview")}>{t("orchestration.publicCellsPreview")}</Button>}
        {(view || busy === "deliver") && <Button variant="primary" busy={busy === "deliver"} data-testid="fleet-word-public-allow" disabled={!!busy || !session.complete || session.expired}
          onClick={() => void perform("deliver")}>{t("orchestration.publicCellsAllow")}</Button>}
      </div>}
      {!file && !history && !notice && !busy && <p role="status">{t("orchestration.publicCellsLoading")}</p>}
      {busy && <p role="status" data-testid="fleet-word-public-progress">{t(
        busy === "deliver" ? "orchestration.publicCellsApproving"
          : busy === "withdraw" ? "orchestration.workerWordStop"
          : busy === "refresh" ? "orchestration.publicCellsLoading"
          : "orchestration.publicCellsWaiting",
      )}</p>}
      {notice && <p role={notice === "cancelled" ? "status" : "alert"} data-testid="fleet-word-public-notice">
        {t(messages[notice])}
      </p>}
      {!file && history && <ol className="space-y-1 break-all" data-testid="fleet-word-public-history" aria-live="polite">
        {!history.length && <li>{t("orchestration.publicCellsEmpty")}</li>}
        {history.map((row) => <li key={row.operationId}>
          {t(statuses[row.state])} · {t("orchestration.publicCellsRecord", {
            time: new Date(row.updatedAtMs).toLocaleString(), dispatch: row.dispatchId, operation: row.operationId,
          })}
          {unclaimed(row) && <> · {t("orchestration.workerWordExpiry", { time: new Date(row.expiresAtMs).toLocaleTimeString() })}</>}
        </li>)}
      </ol>}
    </section>
  );
}
