import { useEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { knownFiles, type OfflineAnswer } from "../../lib/orchestration/acpOutput";
import { dismissTurnFile, pickTurnFile, pickTurnWorkspace, type Selection } from "../../lib/orchestration/acpTurnFile";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";

const messages = {
  cancelled: "orchestration.turnFileCancelled",
  expired: "orchestration.turnFileExpired",
  refused: "orchestration.turnFileRefused",
  removed: "orchestration.turnFileRemoved",
  unknown: "orchestration.turnFileRemovalUnknown",
} as const;

const workspaceMessages = {
  ...messages,
  expired: "orchestration.turnBatchExpired",
  refused: "orchestration.turnBatchRefused",
  removed: "orchestration.turnBatchRemoved",
} as const;

export function useTurnSelection(answer: OfflineAnswer, enabled: boolean, series: boolean, workspace: boolean, sources: boolean, tables: boolean, revoke: () => void) {
  const [preview, setPreview] = useState<Selection>();
  const [busy, setBusy] = useState(false);
  const [approved, setApproved] = useState(false);
  const [status, setStatus] = useState<keyof typeof messages>();
  const button = useRef<HTMLButtonElement>(null);
  const workspacePicker = useRef<HTMLButtonElement>(null);
  const lastWorkspace = useRef(false);
  const sourcesPicker = useRef<HTMLButtonElement>(null);
  const lastSources = useRef(false);
  const tablesPicker = useRef<HTMLButtonElement>(null);
  const lastTables = useRef(false);
  const checks = useRef<(HTMLInputElement | null)[]>([]);
  const [approvedRows, setApprovedRows] = useState<boolean[]>([]);
  const consent = useRef<HTMLInputElement>(null);
  const contents = useRef<HTMLDivElement>(null);
  const slot = useRef<Selection | null>(null);
  const sequence = useRef(0);
  const picking = useRef(false);
  const expired = useDeadline(preview?.expiresAtMs);
  const prior = knownFiles(answer)[0];
  const [retained, setRetained] = useState(false);
  const retention = useRef<HTMLInputElement>(null);
  const needsRetention = !!prior && !!preview;
  const entries = preview && "entries" in preview ? preview.entries : null;
  const complete = !entries || entries.every((_, i) => approvedRows[i] === true);

  useEffect(() => () => {
    sequence.current++;
    if (slot.current) void dismissTurnFile(answer, slot.current.added.release);
    slot.current = null;
    picking.current = false;
  }, [answer]);

  useEffect(() => {
    if (preview && expired) clear("expired");
  }, [expired, preview]);

  useEffect(() => {
    if (!busy && !document.hidden && (!document.activeElement || document.activeElement === document.body
      || document.activeElement === button.current || document.activeElement === workspacePicker.current
      || document.activeElement === sourcesPicker.current || document.activeElement === tablesPicker.current)) {
      if (preview && !expired) contents.current?.focus({ preventScroll: true });
      else if (status) {
        const picker = lastTables.current ? tablesPicker
          : lastSources.current ? sourcesPicker : lastWorkspace.current ? workspacePicker : button;
        picker.current?.focus({ preventScroll: true });
      }
    }
  }, [busy, preview, status, expired]);

  function reset() {
    revoke();
    setApproved(false);
    setRetained(false);
    setApprovedRows([]);
  }

  function clear(reason: "expired" | "removed" = "removed") {
    const pending = slot.current;
    const id = ++sequence.current;
    slot.current = null;
    picking.current = false;
    setPreview(undefined);
    setBusy(false);
    reset();
    setStatus(reason);
    if (pending) {
      void dismissTurnFile(answer, pending.added.release).then((accepted) => {
        if (id === sequence.current && !accepted && reason === "removed") setStatus("unknown");
      });
    }
  }

  async function choose(multiple = false, code = false, measurements = false) {
    if (measurements && (!tables || !multiple || code)) return;
    if ((multiple && (!series || !workspace)) || (code && (!sources || !multiple))) return;
    if (!enabled || document.hidden || picking.current || slot.current || (prior && !series)) return;
    const id = ++sequence.current;
    lastWorkspace.current = multiple;
    lastSources.current = code;
    lastTables.current = measurements;
    picking.current = true;
    setBusy(true);
    reset();
    setStatus(undefined);
    try {
      const selected = multiple ? await pickTurnWorkspace(answer, code, measurements) : await pickTurnFile(answer, series);
      if (id !== sequence.current || document.hidden) {
        if (selected) void dismissTurnFile(answer, selected.added.release);
        return;
      }
      if (!selected) setStatus("cancelled");
      else {
        slot.current = selected;
        setPreview(selected);
      }
    } catch {
      if (id === sequence.current) setStatus("refused");
    } finally {
      if (id === sequence.current) {
        picking.current = false;
        setBusy(false);
      }
    }
  }

  function current() {
    if (picking.current) return false;
    if (!preview && !prior) return !slot.current;
    return enabled && approved && consent.current?.checked === true
      && complete && (!entries || (workspace && entries.every((_, i) => checks.current[i]?.checked)))
      && (!needsRetention || (retained && retention.current?.checked === true))
      && (!preview || (slot.current === preview && preview.expiresAtMs > Date.now()));
  }

  function submit() {
    if (!current()) return false;
    // The native queue consumes or expires this selection. Do not race
    // confirmation with an unmount-time cancellation or repeat it.
    slot.current = null;
    return true;
  }

  function agree(value: boolean) {
    revoke();
    setApproved(value);
  }

  function agreeRow(index: number, value: boolean) {
    revoke();
    setApproved(false);
    setRetained(false);
    setApprovedRows((rows) => {
      const next = rows.slice();
      next[index] = value;
      return next;
    });
  }

  return { workspace, workspacePicker, sources, sourcesPicker, tables, tablesPicker, agreeRow, approvedRows, checks, complete,
    feedback: status === "refused" && lastTables.current ? "orchestration.turnTablesRefused" as const
      : status === "refused" && lastSources.current ? "orchestration.turnSourcesRefused" as const
      : status ? (lastWorkspace.current ? workspaceMessages : messages)[status] : undefined,
    preview: expired ? undefined : preview, prior, busy, approved, status, expired,
    choose, button, contents, consent, agree, clear, submit, current, series, needsRetention, retained, retention,
    retain: (value: boolean) => { revoke(); setRetained(value); },
    reset: () => { setApproved(false); setRetained(false); setApprovedRows([]); } };
}

export function FleetAcpTurnFile({ selection, valid }: {
  selection: ReturnType<typeof useTurnSelection>;
  valid: boolean;
}) {
  const t = useT();
  const { preview, prior, busy, status } = selection;
  return <div className="min-w-0 space-y-2" data-testid="fleet-turn-file">
    {(!prior || selection.series) && !preview && <>
      <p>{t(selection.series ? "orchestration.turnSeriesHint" : "orchestration.turnFileHint")}</p>
      <Button ref={selection.button} variant="ghost" busy={busy} data-testid="fleet-turn-file-pick"
        onClick={() => void selection.choose()}>{t("orchestration.turnFilePick")}</Button>
      {selection.workspace && <>
        <p data-testid="fleet-turn-batch-hint">{t("orchestration.turnBatchHint")}</p>
        <Button ref={selection.workspacePicker} variant="ghost" disabled={busy} data-testid="fleet-turn-batch-pick"
          onClick={() => void selection.choose(true)}>{t("orchestration.turnBatchPick")}</Button>
        {selection.tables && <>
          <p data-testid="fleet-turn-table-hint">{t("orchestration.turnTablesHint")}</p>
          <Button ref={selection.tablesPicker} variant="ghost" disabled={busy} data-testid="fleet-turn-table-pick"
            onClick={() => void selection.choose(true, false, true)}>{t("orchestration.turnTablesPick")}</Button>
        </>}
        {selection.sources && <>
          <p data-testid="fleet-turn-source-hint">{t("orchestration.turnSourcesHint")}</p>
          <Button ref={selection.sourcesPicker} variant="ghost" disabled={busy} data-testid="fleet-turn-source-pick"
            onClick={() => void selection.choose(true, true)}>{t("orchestration.turnSourcesPick")}</Button>
        </>}
      </>}
    </>}
    {status && <p role={status === "refused" || status === "unknown" || status === "expired" ? "alert" : "status"}
      data-testid="fleet-turn-file-status">{t(selection.feedback!)}</p>}
    {preview && "entries" in preview && <>
      <p data-testid="fleet-turn-batch-summary">{t(preview.added.tables ? "orchestration.turnTablesSummary"
        : preview.added.sources ? "orchestration.turnSourcesSummary" : "orchestration.turnBatchSummary", {
        count: preview.entries.length, bytes: preview.added.bytes,
      })}</p>
      <div ref={selection.contents} tabIndex={0} aria-label={t("orchestration.turnBatchContents")} role="region"
        data-testid="fleet-turn-batch-contents" className="max-h-80 space-y-3 overflow-auto rounded bg-[var(--taomni-bg)] p-2">
        {preview.entries.map((entry, i) => <div key={entry.ordinal} className="space-y-1">
          <p className="break-all">{t("orchestration.turnFileName", {
            file: entry.relative, bytes: entry.bytes, turn: preview.added.turn,
            time: new Date(preview.expiresAtMs).toLocaleTimeString(),
          })}</p>
          <code className="block break-all">SHA-256 {entry.digest}</code>
          <pre dir="auto" className="whitespace-pre-wrap break-all">{entry.text}</pre>
          <label className="flex min-h-6 items-start gap-2">
            <input ref={(input) => { selection.checks.current[i] = input; }}
              type="checkbox" className="taomni-checkbox" data-testid={`fleet-turn-batch-approve-${entry.ordinal}`}
              checked={!!selection.approvedRows[i]} disabled={!valid || busy}
              onChange={(e) => selection.agreeRow(i, e.target.checked)} />
            {t("orchestration.turnBatchApprove", { ordinal: entry.ordinal, file: entry.relative })}
          </label>
        </div>)}
      </div>
      <Button variant="ghost" data-testid="fleet-turn-batch-remove"
        onClick={() => selection.clear()}>{t("orchestration.turnBatchRemove")}</Button>
    </>}
    {preview && !("entries" in preview) && <>
      <p className="break-all" data-testid="fleet-turn-file-name">{t("orchestration.turnFileName", {
        file: preview.relative, bytes: preview.added.bytes, turn: preview.added.turn,
        time: new Date(preview.expiresAtMs).toLocaleTimeString(),
      })}</p>
      <code className="block break-all" data-testid="fleet-turn-file-digest">SHA-256 {preview.digest}</code>
      <div ref={selection.contents} tabIndex={0} aria-label={t("orchestration.turnFileBody")} role="region"
        className="max-h-56 overflow-auto rounded bg-[var(--taomni-bg)] p-2" data-testid="fleet-turn-file-preview">
        <pre dir="auto" className="whitespace-pre-wrap break-all">{preview.text}</pre>
      </div>
      <Button variant="ghost" data-testid="fleet-turn-file-remove"
        onClick={() => selection.clear()}>{t("orchestration.turnFileRemove")}</Button>
    </>}
    {selection.needsRetention && <label className="flex min-h-6 items-start gap-2">
      <input ref={selection.retention} type="checkbox" className="taomni-checkbox" data-testid="fleet-turn-file-retain"
        checked={selection.retained} disabled={!valid || busy}
        onChange={(event) => selection.retain(event.target.checked)} />
      {t("orchestration.turnSeriesReuse")}
    </label>}
    {(preview || prior) && <label className="flex min-h-6 items-start gap-2">
      <input ref={selection.consent} type="checkbox" className="taomni-checkbox" data-testid="fleet-turn-file-agree"
        checked={selection.approved} disabled={!valid || busy || !selection.complete}
        onChange={(event) => selection.agree(event.target.checked)} />
      {t(preview?.added.files ? "orchestration.turnBatchConsent" : preview ? "orchestration.turnFileConsent" : selection.series ? "orchestration.turnSeriesReuse" : "orchestration.turnFileReuse")}
    </label>}
  </div>;
}
