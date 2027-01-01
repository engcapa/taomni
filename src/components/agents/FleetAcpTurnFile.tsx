import { useEffect, useRef, useState } from "react";
import { type TranslateFn, useT } from "../../lib/i18n";
import { columnLayout } from "../../lib/orchestration/acpTurnColumns";
import { knownFiles, type AddedInput, type OfflineAnswer } from "../../lib/orchestration/acpOutput";
import { dismissTurnFile, pickTurnFile, pickTurnGroup, type Selection, type TurnWorkspace } from "../../lib/orchestration/acpTurnFile";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";

export function batchSummary(t: TranslateFn, file: TurnWorkspace) {
  return t(file.added.quotedTables ? "orchestration.turnQuotedTablesSummary"
    : file.added.ndjson ? "orchestration.turnNdjsonSummary"
    : file.added.jsonl ? "orchestration.turnJsonlSummary"
    : file.added.tsv ? "orchestration.turnTsvSummary"
    : file.added.columns ? "orchestration.turnColumnsSummary"
    : file.added.objects ? "orchestration.turnObjectsSummary"
    : file.added.records ? "orchestration.turnRecordsSummary"
    : file.added.tables ? "orchestration.turnTablesSummary"
    : file.added.sources ? "orchestration.turnSourcesSummary" : "orchestration.turnBatchSummary", {
    count: file.entries.length, bytes: file.added.bytes,
  });
}

// HTML normalizes CRLF and a final newline may be visually indistinguishable
// from padding. Use the same verified text here and in the approval dialog.
export function recordLayout(t: TranslateFn, added: AddedInput, text: string): string | undefined {
  if (!added.ndjson && !added.jsonl && !added.quotedTables && !added.objects && !added.columns) return;
  const breaks = text.split("\n").length - 1;
  const final = text.endsWith("\n");
  const count = final ? breaks : breaks + 1;
  if (added.columns) {
    const shape = columnLayout(text);
    if (!shape) return;
    if (!breaks) return t("orchestration.turnColumnsSingle", shape);
    const crlf = text.split("\r\n").length - 1;
    const ending = crlf === 0 ? "LF" : crlf === breaks ? "CRLF" : "LF + CRLF";
    return t(final ? "orchestration.turnColumnsClosed" : "orchestration.turnColumnsOpen", { count, ending, ...shape });
  }
  if (added.objects) {
    // The verified flat object contains exactly one colon per field.
    const fields = text.split(":").length - 1;
    if (!breaks) return t("orchestration.turnObjectsSingle", { fields });
    const crlf = text.split("\r\n").length - 1;
    const ending = crlf === 0 ? "LF" : crlf === breaks ? "CRLF" : "LF + CRLF";
    return t(final ? "orchestration.turnObjectsClosed" : "orchestration.turnObjectsOpen", { count, ending, fields });
  }
  if (breaks === 0) return t("orchestration.turnSingleRecord");
  const ending = text.includes("\r") ? "CRLF" : "LF";
  if (added.quotedTables) {
    return t(final ? "orchestration.turnQuotedTablesClosed" : "orchestration.turnQuotedTablesOpen", { count, ending });
  }
  const key = !final ? "orchestration.turnOpenRecord"
    : count === 1 ? "orchestration.turnClosedRecord" : "orchestration.turnClosedRecords";
  return t(key, { count, ending });
}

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

type PickerAccess = {
  enabled: boolean;
  series: boolean;
  workspace: boolean;
  sources: boolean;
  tables: boolean;
  quotedTables: boolean;
  records: boolean;
  columns: boolean;
  objects: boolean;
  tsv: boolean;
  jsonl: boolean;
  ndjson: boolean;
};

export function useTurnSelection(answer: OfflineAnswer, access: PickerAccess, revoke: () => void) {
  const { enabled, series, workspace, sources, tables, quotedTables, records, objects, columns, tsv, jsonl, ndjson } = access;
  const [preview, setPreview] = useState<Selection>();
  const [busy, setBusy] = useState(false);
  const [approved, setApproved] = useState(false);
  const [status, setStatus] = useState<keyof typeof messages>();
  const button = useRef<HTMLButtonElement>(null);
  const workspacePicker = useRef<HTMLButtonElement>(null);
  const sourcesPicker = useRef<HTMLButtonElement>(null);
  const tablesPicker = useRef<HTMLButtonElement>(null);
  const quotedTablesPicker = useRef<HTMLButtonElement>(null);
  const jsonlPicker = useRef<HTMLButtonElement>(null);
  const ndjsonPicker = useRef<HTMLButtonElement>(null);
  const tsvPicker = useRef<HTMLButtonElement>(null);
  const columnsPicker = useRef<HTMLButtonElement>(null);
  const objectsPicker = useRef<HTMLButtonElement>(null);
  const recordsPicker = useRef<HTMLButtonElement>(null);
  type Kind = "single" | "workspace" | "source" | "table" | "quotedTable" | "object" | "column" | "record" | "tsv" | "jsonl" | "ndjson";
  const lastPicker = useRef<Kind>("single");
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
      || document.activeElement === quotedTablesPicker.current || document.activeElement === objectsPicker.current
      || document.activeElement === columnsPicker.current
      || document.activeElement === sourcesPicker.current || document.activeElement === tablesPicker.current
      || document.activeElement === recordsPicker.current || document.activeElement === tsvPicker.current
      || document.activeElement === jsonlPicker.current || document.activeElement === ndjsonPicker.current)) {
      if (preview && !expired) contents.current?.focus({ preventScroll: true });
      else if (status) {
        const picker = { single: button, workspace: workspacePicker, source: sourcesPicker,
          table: tablesPicker, quotedTable: quotedTablesPicker, object: objectsPicker, column: columnsPicker, record: recordsPicker, tsv: tsvPicker, jsonl: jsonlPicker, ndjson: ndjsonPicker }[lastPicker.current];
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

  async function choose(kind: Kind = "single") {
    const multiple = kind !== "single";
    if (multiple && (!series || !workspace)) return;
    if ((kind === "source" && !sources) || (kind === "table" && !tables) || (kind === "record" && !records)
      || (kind === "quotedTable" && !quotedTables) || (kind === "object" && !objects) || (kind === "column" && !columns)
      || (kind === "tsv" && !tsv) || (kind === "jsonl" && !jsonl) || (kind === "ndjson" && !ndjson)) return;
    if (!enabled || document.hidden || picking.current || slot.current || (prior && !series)) return;
    const id = ++sequence.current;
    lastPicker.current = kind;
    picking.current = true;
    setBusy(true);
    reset();
    setStatus(undefined);
    try {
      const selected = multiple
        ? await pickTurnGroup(answer, kind)
        : await pickTurnFile(answer, series);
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

  return { workspace, workspacePicker, sources, sourcesPicker, tables, tablesPicker, records, recordsPicker, tsv, tsvPicker, jsonl, jsonlPicker,
    objects, objectsPicker, columns, columnsPicker, quotedTables, quotedTablesPicker, ndjson, ndjsonPicker, agreeRow, approvedRows, checks, complete,
    feedback: status === "refused" && lastPicker.current === "ndjson" ? "orchestration.turnNdjsonRefused" as const
      : status === "refused" && lastPicker.current === "jsonl" ? "orchestration.turnJsonlRefused" as const
      : status === "refused" && lastPicker.current === "tsv" ? "orchestration.turnTsvRefused" as const
      : status === "refused" && lastPicker.current === "column" ? "orchestration.turnColumnsRefused" as const
      : status === "refused" && lastPicker.current === "object" ? "orchestration.turnObjectsRefused" as const
      : status === "refused" && lastPicker.current === "record" ? "orchestration.turnRecordsRefused" as const
      : status === "refused" && lastPicker.current === "quotedTable" ? "orchestration.turnQuotedTablesRefused" as const
      : status === "refused" && lastPicker.current === "table" ? "orchestration.turnTablesRefused" as const
      : status === "refused" && lastPicker.current === "source" ? "orchestration.turnSourcesRefused" as const
      : status ? (lastPicker.current !== "single" ? workspaceMessages : messages)[status] : undefined,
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
      <p data-testid="fleet-turn-file-location">{t("orchestration.acpLocalLocation")}</p>
      <p>{t(selection.series ? "orchestration.turnSeriesHint" : "orchestration.turnFileHint")}</p>
      <Button ref={selection.button} variant="ghost" busy={busy} data-testid="fleet-turn-file-pick"
        onClick={() => void selection.choose()}>{t("orchestration.turnFilePick")}</Button>
      {selection.workspace && <>
        <p data-testid="fleet-turn-batch-hint">{t("orchestration.turnBatchHint")}</p>
        <Button ref={selection.workspacePicker} variant="ghost" disabled={busy} data-testid="fleet-turn-batch-pick"
          onClick={() => void selection.choose("workspace")}>{t("orchestration.turnBatchPick")}</Button>
        {selection.jsonl && <>
          <p data-testid="fleet-turn-jsonl-hint">{t("orchestration.turnJsonlHint")}</p>
          <Button ref={selection.jsonlPicker} variant="ghost" disabled={busy} data-testid="fleet-turn-jsonl-pick"
            onClick={() => void selection.choose("jsonl")}>{t("orchestration.turnJsonlPick")}</Button>
        </>}
        {selection.ndjson && <>
          <p data-testid="fleet-turn-ndjson-hint">{t("orchestration.turnNdjsonHint")}</p>
          <Button ref={selection.ndjsonPicker} variant="ghost" disabled={busy} data-testid="fleet-turn-ndjson-pick"
            onClick={() => void selection.choose("ndjson")}>{t("orchestration.turnNdjsonPick")}</Button>
        </>}
        {selection.tsv && <>
          <p data-testid="fleet-turn-tsv-hint">{t("orchestration.turnTsvHint")}</p>
          <Button ref={selection.tsvPicker} variant="ghost" disabled={busy} data-testid="fleet-turn-tsv-pick"
            onClick={() => void selection.choose("tsv")}>{t("orchestration.turnTsvPick")}</Button>
        </>}
        {selection.columns && <>
          <p data-testid="fleet-turn-column-hint">{t("orchestration.turnColumnsHint")}</p>
          <Button ref={selection.columnsPicker} variant="ghost" disabled={busy} data-testid="fleet-turn-column-pick"
            onClick={() => void selection.choose("column")}>{t("orchestration.turnColumnsPick")}</Button>
        </>}
        {selection.objects && <>
          <p data-testid="fleet-turn-object-hint">{t("orchestration.turnObjectsHint")}</p>
          <Button ref={selection.objectsPicker} variant="ghost" disabled={busy} data-testid="fleet-turn-object-pick"
            onClick={() => void selection.choose("object")}>{t("orchestration.turnObjectsPick")}</Button>
        </>}
        {selection.records && <>
          <p data-testid="fleet-turn-record-hint">{t("orchestration.turnRecordsHint")}</p>
          <Button ref={selection.recordsPicker} variant="ghost" disabled={busy} data-testid="fleet-turn-record-pick"
            onClick={() => void selection.choose("record")}>{t("orchestration.turnRecordsPick")}</Button>
        </>}
        {selection.tables && <>
          <p data-testid="fleet-turn-table-hint">{t("orchestration.turnTablesHint")}</p>
          <Button ref={selection.tablesPicker} variant="ghost" disabled={busy} data-testid="fleet-turn-table-pick"
            onClick={() => void selection.choose("table")}>{t("orchestration.turnTablesPick")}</Button>
        </>}
        {selection.quotedTables && <>
          <p data-testid="fleet-turn-quoted-table-hint">{t("orchestration.turnQuotedTablesHint")}</p>
          <Button ref={selection.quotedTablesPicker} variant="ghost" disabled={busy} data-testid="fleet-turn-quoted-table-pick"
            onClick={() => void selection.choose("quotedTable")}>{t("orchestration.turnQuotedTablesPick")}</Button>
        </>}
        {selection.sources && <>
          <p data-testid="fleet-turn-source-hint">{t("orchestration.turnSourcesHint")}</p>
          <Button ref={selection.sourcesPicker} variant="ghost" disabled={busy} data-testid="fleet-turn-source-pick"
            onClick={() => void selection.choose("source")}>{t("orchestration.turnSourcesPick")}</Button>
        </>}
      </>}
    </>}
    {status && <p role={status === "refused" || status === "unknown" || status === "expired" ? "alert" : "status"}
      data-testid="fleet-turn-file-status">{t(selection.feedback!)}</p>}
    {preview && "entries" in preview && <>
      <p data-testid="fleet-turn-batch-summary">{batchSummary(t, preview)}</p>
      <div ref={selection.contents} tabIndex={0} aria-label={t("orchestration.turnBatchContents")} role="region"
        data-testid="fleet-turn-batch-contents" className="max-h-80 space-y-3 overflow-auto rounded bg-[var(--taomni-bg)] p-2">
        {preview.entries.map((entry, i) => <div key={entry.ordinal} className="space-y-1">
          <p className="break-all">{t("orchestration.turnFileName", {
            file: entry.relative, bytes: entry.bytes, turn: preview.added.turn,
            time: new Date(preview.expiresAtMs).toLocaleTimeString(),
          })}</p>
          <code className="block break-all">SHA-256 {entry.digest}</code>
          {(preview.added.ndjson || preview.added.jsonl || preview.added.quotedTables || preview.added.objects || preview.added.columns) && <p>{recordLayout(t, preview.added, entry.text)}</p>}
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
