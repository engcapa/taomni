import { useId, useLayoutEffect, useRef } from "react";
import { CircleAlert } from "lucide-react";
import { getLocale, useT } from "../../lib/i18n";
import { includeGraph } from "../../lib/orchestration/localPlan";
import { awaitingCollection } from "../../lib/orchestration/worktreeDisclosure";
import {
  beginGraph, dismissGraph, graphHistory, graphStates, inspectHeader, revokeGraph, shareGraph, validEntries,
  validGraphChoice, type GraphChoice, type GraphReview,
} from "../../lib/orchestration/includeGraph";
import { Button } from "../ui/Button";
import { useDisclosureOwner, type DisclosureTask } from "./useDisclosureOwner";
import { useWorktreeReview, type WorktreePanel } from "./useWorktreeReview";

const empty = { entries: "", maximum: "" };
const initial = { graph: false, recipient: false };
const notices = {
  expired: "orchestration.includeGraphReviewExpired",
  discarded: "orchestration.includeGraphDiscarded",
  failed: "orchestration.includeGraphInvalid",
  unknown: "orchestration.includeGraphUnknown",
  lost: "orchestration.includeGraphLost",
} as const;

export function FleetIncludeGraph(props: DisclosureTask) {
  const { subscriptionId, live } = useDisclosureOwner(props, includeGraph);
  if (!subscriptionId) return null;
  const { generation, epoch, task, readOnly } = props;
  const key = JSON.stringify([subscriptionId, generation, epoch, live, readOnly, task.runId, task.id, task.agentId,
    task.revision, task.activeDispatchId, task.state, task.dispatchState, task.operationId, task.slotHeld]);
  return <Panel key={key} {...props} subscriptionId={subscriptionId} live={live} />;
}

function paths(text: string) {
  // A trailing line break from a pasted list is harmless. Interior blanks,
  // spaces and path components must never be silently rewritten.
  return text.replace(/\r?\n$/, "").split(/\r?\n/);
}

function choice(draft: typeof empty): GraphChoice | undefined {
  const plan = { entries: paths(draft.entries), maximum: Number(draft.maximum) };
  return String(plan.maximum) === draft.maximum && validGraphChoice(plan) ? plan : undefined;
}

function Panel(props: WorktreePanel) {
  const { live, task } = props;
  const t = useT();
  const id = useId();
  const mac = /Mac/.test(navigator.platform);
  const shortcut = mac ? "⌘↩" : "Ctrl+Enter";
  const entries = useRef<HTMLTextAreaElement>(null);
  const discard = useRef<HTMLButtonElement>(null);
  const refresh = useRef<HTMLButtonElement>(null);
  const session = useWorktreeReview<typeof empty, GraphChoice, GraphReview, typeof initial>(props, {
    action: includeGraph, empty, initial, choice,
    inspect: beginGraph, read: inspectHeader, complete: (v) => v.graph.pending.length === 0, dismiss: dismissGraph,
    approved: (consent) => consent.graph && consent.recipient,
    allow: (owner, view, consent) => shareGraph(owner, view, consent.graph, consent.recipient),
    withdraw: revokeGraph, history: graphHistory,
  });
  const { activity, change, consent, current, draft, focus, notice, perform, records, review, setConsent, setFocus } = session;
  const invalid = !!draft.entries && !validEntries(paths(draft.entries));
  const reading = activity === "read" || activity === "inspect";
  const blocked = !!activity || !records;
  const submitting = activity === "allow";
  const editing = live && !current && !review && !submitting;
  const complete = !!review && review.graph.pending.length === 0;

  useLayoutEffect(() => {
    if (activity || !focus) return;
    const target = focus === "discard" ? discard : focus === "relative" ? entries : refresh;
    target.current?.focus();
    setFocus(undefined);
  }, [focus, activity, setFocus]);

  return (
    <section className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3 text-xs"
      aria-labelledby={id} aria-busy={!!activity}
      onKeyDown={(e) => {
        if (e.defaultPrevented || e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229 || e.repeat) return;
        if (e.target === entries.current && e.key === "Enter" && !e.altKey && !e.shiftKey
          && (mac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey)) {
          e.preventDefault();
          e.stopPropagation();
          if (!blocked && session.inspectable) void perform("inspect");
          return;
        }
        if (e.key === "Escape" && !(e.target instanceof HTMLSelectElement)
          && (review || reading || (editing && !blocked && (draft.entries || draft.maximum)))) {
          e.preventDefault();
          e.stopPropagation();
          session.discard();
        }
      }}>
      <h4 id={id} className="font-semibold">{t("orchestration.includeGraphTitle")}</h4>
      <p className="text-[var(--taomni-text-muted)]" data-testid="fleet-graph-scope">
        {t(live ? "orchestration.includeGraphScope" : "orchestration.publicCellsInactive")}
      </p>
      {editing && <>
        <p id={id + "-hint"}>{t("orchestration.includeGraphHint")}</p>
        <label className="block">
          {t("orchestration.includeGraphEntries")}
          <textarea className="taomni-input taomni-mono w-full" rows={4} dir="ltr" data-testid="fleet-graph-entries"
            onDragOver={(e) => e.preventDefault()} onDrop={(e) => { e.preventDefault(); e.stopPropagation(); }}
            onPaste={(e) => { if (e.clipboardData?.files?.length) e.preventDefault(); }}
            aria-keyshortcuts={mac ? "Meta+Enter" : "Control+Enter"}
            autoComplete="off" autoCapitalize="off" spellCheck={false} ref={entries} value={draft.entries} disabled={blocked}
            aria-invalid={invalid} aria-describedby={invalid ? id + "-hint " + id + "-invalid" : id + "-hint"}
            onChange={(e) => change({ ...draft, entries: e.target.value })} />
        </label>
        {invalid && <p role="alert" className="text-ui-warning" id={id + "-invalid"} data-testid="fleet-graph-invalid">
          <CircleAlert className="me-1 inline size-3.5" aria-hidden="true" />{t("orchestration.includeGraphBadEntry")}
        </p>}
        <label className="block">
          {t("orchestration.includeGraphMaximum")}
          <select className="taomni-input w-full" value={draft.maximum} data-testid="fleet-graph-limit" disabled={blocked}
            onChange={(e) => change({ ...draft, maximum: e.target.value })}>
            <option value="">{t("orchestration.includeGraphChoose")}</option>
            {[1, 2, 3, 4, 5, 6, 7, 8].map((n) => <option key={n} value={String(n)}>{n}</option>)}
          </select>
        </label>
      </>}
      {!review && !submitting && <div className="flex flex-wrap gap-2">
        <Button ref={refresh} busy={activity === "refresh"} data-testid="fleet-graph-refresh" disabled={!!activity}
          onClick={() => void perform("refresh")}>{t("orchestration.publicCellsRefresh")}</Button>
        {live && current && current.state !== "cancelling" && (
          <Button busy={activity === "revoke"} data-testid="fleet-graph-revoke" disabled={blocked}
            onClick={() => void perform("revoke")}>{t("orchestration.includeGraphRevoke")}</Button>
        )}
        {editing && <Button data-testid="fleet-graph-inspect" busy={activity === "inspect"}
          data-taomni-tooltip={t("orchestration.includeGraphShortcut", { shortcut })}
          disabled={blocked || !session.inspectable} onClick={() => void perform("inspect")}>
          {t("orchestration.includeGraphInspect")}
        </Button>}
      </div>}
      {review && <>
        <p className="break-all" data-testid="fleet-graph-recipient">{t("orchestration.publicCellsRecipient", {
          agent: review.agentId, run: task.runId, task: task.id, dispatch: task.activeDispatchId ?? "",
        })}</p>
        <p data-testid="fleet-graph-deadline">{t("orchestration.includeGraphDeadline", {
          time: new Date(review.expiresAtMs).toLocaleTimeString(getLocale()),
          files: review.graph.files.length, maximum: review.graph.maximum, units: review.graph.entries,
        })}</p>
        <NumberedFiles review={review} />
        {!complete && <p className="break-all" data-testid="fleet-graph-next">
          {t("orchestration.includeGraphNext", { number: review.graph.files.length + 1, file: review.graph.pending[0] })}
        </p>}
        {complete && <>
          <label className="flex min-h-6 items-start gap-2">
            <input type="checkbox" className="taomni-checkbox" data-testid="fleet-graph-public"
              checked={consent.graph} disabled={!!activity}
              onChange={(e) => setConsent({ ...consent, graph: e.target.checked })} />
            {t("orchestration.includeGraphPublic")}
          </label>
          <label className="flex min-h-6 items-start gap-2">
            <input type="checkbox" className="taomni-checkbox" data-testid="fleet-graph-once"
              checked={consent.recipient} disabled={!!activity}
              onChange={(e) => setConsent({ ...consent, recipient: e.target.checked })} />
            {t("orchestration.includeGraphOnce", { agent: task.agentId })}
          </label>
        </>}
      </>}
      {reading && <Button data-testid="fleet-graph-cancel" onClick={session.discard}>{t("orchestration.publicCellsDiscard")}</Button>}
      {(review || submitting) && <div className="flex flex-wrap gap-2">
        <Button ref={discard} disabled={!!activity} data-testid="fleet-graph-discard"
          onClick={session.discard}>{t("orchestration.publicCellsDiscard")}</Button>
        {review && !complete && <Button data-testid="fleet-graph-read" busy={activity === "read"} disabled={!!activity}
          onClick={() => void perform("read")}>{t("orchestration.includeGraphRead", {
            number: review.graph.files.length + 1,
          })}</Button>}
        {(complete || submitting) && <Button variant="primary" data-testid="fleet-graph-allow" busy={submitting}
          disabled={!!activity || !session.approved} onClick={() => void perform("allow")}>
          {t("orchestration.includeGraphAllow")}
        </Button>}
      </div>}
      {activity && <p data-testid="fleet-graph-progress" role="status">{t(reading ? "orchestration.includeGraphInspecting"
        : submitting ? "orchestration.includeGraphSubmitting" : activity === "revoke" ? "orchestration.includeGraphCancelling"
          : "orchestration.publicCellsLoading")}</p>}
      {!activity && !records && !notice && <p role="status">{t("orchestration.publicCellsLoading")}</p>}
      {notice && <p role={notice === "discarded" ? "status" : "alert"} data-testid="fleet-graph-notice">{t(notices[notice])}</p>}
      {!review && !submitting && records && <ol aria-live="polite" className="space-y-1 break-all" data-testid="fleet-graph-history">
        {!records.length && <li>{t("orchestration.publicCellsEmpty")}</li>}
        {records.map((row) => <li key={row.operationId}>
          {t(graphStates[row.state])} · {t("orchestration.publicCellsRecord", {
            time: new Date(row.updatedAtMs).toLocaleString(getLocale()), dispatch: row.dispatchId, operation: row.operationId,
          })}
          {awaitingCollection(row) && <> · {t("orchestration.includeGraphUntil", { time: new Date(row.expiresAtMs).toLocaleTimeString(getLocale()) })}</>}
        </li>)}
      </ol>}
    </section>
  );
}

function NumberedFiles({ review }: { review: GraphReview }) {
  const t = useT();
  const { entries, files, pending, links, impacts } = review.graph;
  return (
    <>
      <p data-testid="fleet-graph-status">{t(pending.length ? "orchestration.includeGraphPartial" : "orchestration.includeGraphComplete")}</p>
      <ol className="space-y-2 break-all" data-testid="fleet-graph-files">
        {[...files.map((file) => file.relative), ...pending].map((name, i) => {
          const file = files[i];
          const direct = links[i];
          return (
            <li key={name} className="space-y-1">
              <bdi dir="ltr" className="taomni-mono">#{i + 1} {name}</bdi>
              <p className="text-[var(--taomni-text-muted)]">
                {file ? t("orchestration.includeGraphStamp", { bytes: file.bytes.toLocaleString(getLocale()), digest: file.sha256 }) : t("orchestration.includeGraphUnopened")}
              </p>
              {file && <p>{t("orchestration.includeGraphLinks", {
                targets: direct.length ? direct.join(", ") : t("orchestration.includeGraphNone"),
              })}</p>}
              {i >= entries && <p className="font-semibold">{t("orchestration.includeGraphImpacts", {
                targets: impacts[i - entries].join(", "),
              })}</p>}
            </li>
          );
        })}
      </ol>
    </>
  );
}
