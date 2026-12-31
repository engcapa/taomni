import { useId, useLayoutEffect, useRef } from "react";
import { CircleAlert } from "lucide-react";
import { getLocale, useT } from "../../lib/i18n";
import { selectedDirectory } from "../../lib/orchestration/localPlan";
import { awaitingCollection, selectedListStates, validChoice } from "../../lib/orchestration/selectedDirectory";
import { Button } from "../ui/Button";
import { type DisclosureTask, useDisclosureOwner } from "./useDisclosureOwner";
import { type DirectoryPanel, useSelectedDirectory } from "./useSelectedDirectory";

const statuses = {
  expired: "orchestration.selectedListReviewExpired",
  discarded: "orchestration.selectedListDiscarded",
  lost: "orchestration.selectedListLost",
  unknown: "orchestration.selectedListUnknown",
  failed: "orchestration.selectedListInvalid",
} as const;

export function FleetSelectedDirectory(props: DisclosureTask) {
  const { subscriptionId, live } = useDisclosureOwner(props, selectedDirectory);
  if (!subscriptionId) return null;
  const { generation, epoch, task, readOnly } = props;
  const key = JSON.stringify([subscriptionId, generation, epoch, live, readOnly, task.runId, task.id, task.agentId,
    task.revision, task.activeDispatchId, task.state, task.dispatchState, task.operationId, task.slotHeld]);
  return <Panel key={key} {...props} subscriptionId={subscriptionId} live={live} />;
}

function Panel(props: DirectoryPanel) {
  const { task, live } = props;
  const t = useT();
  const id = useId();
  const relative = useRef<HTMLInputElement>(null);
  const discard = useRef<HTMLButtonElement>(null);
  const refresh = useRef<HTMLButtonElement>(null);
  const session = useSelectedDirectory(props);
  const { records, current, review, consent, setConsent, draft, change, activity, perform, notice, focus, setFocus } = session;
  const invalid = !!draft.relative && !validChoice({ relative: draft.relative, maximum: 1, kind: "directory" });
  const badLimit = !!draft.maximum && !/^(?:[1-9]|[12][0-9]|3[0-2])$/.test(draft.maximum);
  const blocked = !!activity || !records;
  const inspecting = activity === "inspect";
  const approving = activity === "allow";
  const editing = live && !current && !review && !approving;

  useLayoutEffect(() => {
    if (activity || !focus) return;
    const target = focus === "discard" ? discard : focus === "relative" ? relative : refresh;
    target.current?.focus();
    setFocus(undefined);
  }, [focus, activity, setFocus]);

  return (
    <section aria-labelledby={id} aria-busy={!!activity} className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3 text-xs"
      onKeyDown={(e) => {
        if (e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229 || e.repeat) return;
        if (e.key === "Enter" && e.target instanceof HTMLInputElement && e.target.type !== "checkbox" && !blocked && session.inspectable) {
          e.preventDefault();
          e.stopPropagation();
          void perform("inspect");
        }
        if (e.key === "Escape" && (review || inspecting || (editing && !blocked && (draft.relative || draft.kind || draft.maximum)))) {
          e.preventDefault();
          e.stopPropagation();
          session.discard();
        }
      }}>
      <h4 id={id} className="font-semibold">{t("orchestration.selectedListTitle")}</h4>
      <p className="text-[var(--taomni-text-muted)]" data-testid="fleet-selected-list-scope">
        {t(live ? "orchestration.selectedListScope" : "orchestration.publicCellsInactive")}
      </p>
      {editing && <>
        <p id={id + "-hint"}>{t("orchestration.selectedListHint")}</p>
        <label className="block">
          {t("orchestration.selectedListRelative")}
          <input type="text" spellCheck={false} autoComplete="off" className="taomni-input w-full" dir="ltr"
            ref={relative} value={draft.relative} disabled={blocked} data-testid="fleet-selected-list-folder"
            aria-invalid={invalid} aria-describedby={invalid ? id + "-hint " + id + "-invalid" : id + "-hint"}
            onChange={(e) => change({ ...draft, relative: e.target.value })} />
        </label>
        {invalid && <p className="text-ui-warning" id={id + "-invalid"} role="alert" data-testid="fleet-selected-list-invalid">
          <CircleAlert aria-hidden="true" className="me-1 inline size-3.5" />{t("orchestration.selectedListBadName")}
        </p>}
        <div className="flex flex-wrap gap-2">
          <label className="block min-w-0 grow">
            {t("orchestration.selectedListKind")}
            <select className="taomni-input w-full" data-testid="fleet-selected-list-kind" value={draft.kind}
              disabled={blocked} onChange={(e) => change({ ...draft, kind: e.target.value })}>
              <option value="">{t("orchestration.selectedListChoose")}</option>
              <option value="regular-file">{t("orchestration.selectedListFiles")}</option>
              <option value="directory">{t("orchestration.selectedListFolders")}</option>
            </select>
          </label>
          <label className="block min-w-0 grow">
            {t("orchestration.selectedListMaximum")}
            <input className="taomni-input w-full" data-testid="fleet-selected-list-max" value={draft.maximum}
              type="number" min={1} max={32} step={1} inputMode="numeric" autoComplete="off" disabled={blocked}
              aria-invalid={badLimit} aria-describedby={badLimit || draft.clamped ? id + "-bounds" : id + "-hint"}
              onChange={(e) => change({ ...draft, maximum: e.target.value, clamped: false })}
              onBlur={() => {
                if (badLimit) {
                  const cap = Math.max(1, Math.min(32, Math.floor(Number(draft.maximum))));
                  change({ ...draft, maximum: Number.isFinite(cap) ? String(cap) : "", clamped: true });
                }
              }} />
          </label>
        </div>
        {(badLimit || draft.clamped) && <p id={id + "-bounds"} role="status" data-testid="fleet-selected-list-clamped">
          {t(badLimit ? "orchestration.selectedListLimit" : "orchestration.selectedListClamped", { count: draft.maximum })}
        </p>}
      </>}
      {!review && !approving && <div className="flex flex-wrap gap-2">
        <Button ref={refresh} busy={activity === "refresh"} disabled={!!activity} data-testid="fleet-selected-list-refresh"
          onClick={() => void perform("refresh")}>{t("orchestration.publicCellsRefresh")}</Button>
        {live && current && current.state !== "cancelling" && (
          <Button busy={activity === "revoke"} disabled={blocked} data-testid="fleet-selected-list-revoke"
            onClick={() => void perform("revoke")}>{t("orchestration.selectedListRevoke")}</Button>
        )}
        {inspecting && <Button data-testid="fleet-selected-list-cancel" onClick={session.discard}>{t("orchestration.publicCellsDiscard")}</Button>}
        {editing && <Button busy={inspecting} disabled={blocked || !session.inspectable} data-testid="fleet-selected-list-inspect"
          onClick={() => void perform("inspect")}>{t("orchestration.selectedListInspect")}</Button>}
      </div>}
      {review && <>
        <p className="break-all" data-testid="fleet-selected-list-recipient">{t("orchestration.publicCellsRecipient", {
          agent: review.agentId, run: task.runId, task: task.id, dispatch: task.activeDispatchId ?? "",
        })}</p>
        <p data-testid="fleet-selected-list-summary" className="break-all">{t("orchestration.selectedListSummary", {
          choice: review.folder.relative,
          kind: t(review.folder.kind === "regular-file" ? "orchestration.selectedListFiles" : "orchestration.selectedListFolders"),
          limit: review.folder.maximum, count: review.names.length,
        })}</p>
        <p data-testid="fleet-selected-list-deadline">{t("orchestration.selectedListDeadline", {
          time: new Date(review.expiresAtMs).toLocaleTimeString(getLocale()),
        })}</p>
        <ol className="list-decimal space-y-1 break-all ps-5" data-testid="fleet-selected-list-names">
          {review.names.map((name) => <li key={name}><bdi dir="ltr">{name}</bdi></li>)}
          {!review.names.length && <li className="list-none">{t("orchestration.selectedListNoNames")}</li>}
        </ol>
        <label className="flex min-h-6 items-start gap-2">
          <input type="checkbox" className="taomni-checkbox" data-testid="fleet-selected-list-public" checked={consent.names}
            disabled={!!activity} onChange={(e) => setConsent({ ...consent, names: e.target.checked })} />
          {t("orchestration.selectedListPublic", { count: review.names.length })}
        </label>
        <label className="flex min-h-6 items-start gap-2">
          <input type="checkbox" className="taomni-checkbox" data-testid="fleet-selected-list-once" checked={consent.recipient}
            disabled={!!activity} onChange={(e) => setConsent({ ...consent, recipient: e.target.checked })} />
          {t("orchestration.selectedListOnce")}
        </label>
      </>}
      {(review || approving) && <div className="flex flex-wrap gap-2">
        <Button ref={discard} data-testid="fleet-selected-list-discard" disabled={!!activity}
          onClick={session.discard}>{t("orchestration.publicCellsDiscard")}</Button>
        <Button variant="primary" data-testid="fleet-selected-list-allow" busy={approving}
          disabled={!!activity || !session.approved} onClick={() => void perform("allow")}>{t("orchestration.selectedListAllow")}</Button>
      </div>}
      {activity && <p role="status" data-testid="fleet-selected-list-progress">{t(
        inspecting ? "orchestration.selectedListInspecting" : approving ? "orchestration.selectedListSubmitting"
          : activity === "revoke" ? "orchestration.selectedListCancelling" : "orchestration.publicCellsLoading",
      )}</p>}
      {!activity && !records && !notice && <p role="status">{t("orchestration.publicCellsLoading")}</p>}
      {notice && <p data-testid="fleet-selected-list-notice" role={notice === "discarded" ? "status" : "alert"}>{t(statuses[notice])}</p>}
      {!review && !approving && records && <ol aria-live="polite" className="space-y-1 break-all" data-testid="fleet-selected-list-history">
        {!records.length && <li>{t("orchestration.publicCellsEmpty")}</li>}
        {records.map((row) => <li key={row.operationId}>
          {t(selectedListStates[row.state])} · {t("orchestration.publicCellsRecord", {
            time: new Date(row.updatedAtMs).toLocaleString(getLocale()), dispatch: row.dispatchId, operation: row.operationId,
          })}
          {awaitingCollection(row) && <> · {t("orchestration.selectedListUntil", { time: new Date(row.expiresAtMs).toLocaleTimeString(getLocale()) })}</>}
        </li>)}
      </ol>}
    </section>
  );
}
