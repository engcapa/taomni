import { useId, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { knownFiles, validFollowUp, type OfflineAnswer } from "../../lib/orchestration/acpOutput";
import type { Selection } from "../../lib/orchestration/acpTurnFile";
import { FleetAcpTurnFile, useTurnSelection } from "./FleetAcpTurnFile";
import { Button } from "../ui/Button";

export type FollowDraft = { text: string; current: () => boolean; submit: () => boolean; file?: Selection; reviewedSources?: boolean; reviewedTables?: boolean; reviewedQuotedTables?: boolean; reviewedRecords?: boolean; reviewedObjects?: boolean; reviewedColumns?: boolean; reviewedTsv?: boolean; reviewedJsonl?: boolean; reviewedNdjson?: boolean };

export function FleetAcpFollowUp({ decide, answer, allowFile, series, workspace, sources = false, tables = false, quotedTables = false, records = false, objects = false, columns = false, tsv = false, jsonl = false, ndjson = false, cancel }: {
  decide: (draft: FollowDraft) => Promise<void>;
  answer: OfflineAnswer;
  allowFile: boolean;
  series: boolean;
  workspace: boolean;
  sources?: boolean;
  tables?: boolean;
  quotedTables?: boolean;
  records?: boolean;
  columns?: boolean;
  objects?: boolean;
  jsonl?: boolean;
  ndjson?: boolean;
  tsv?: boolean;
  cancel: () => void;
}) {
  const t = useT();
  const original = answer.conversation?.original;
  const [text, setText] = useState("");
  const [agreed, setAgreed] = useState(false);
  const [reuse, setReuse] = useState(false);
  const reuseConsent = useRef<HTMLInputElement>(null);
  const [jsonlOk, setJsonlOk] = useState(false);
  const [ndjsonOk, setNdjsonOk] = useState(false);
  const [tsvOk, setTsvOk] = useState(false);
  const jsonlConsent = useRef<HTMLInputElement>(null);
  const ndjsonConsent = useRef<HTMLInputElement>(null);
  const tsvConsent = useRef<HTMLInputElement>(null);
  const [columnOk, setColumnOk] = useState(false);
  const [objectOk, setObjectOk] = useState(false);
  const columnConsent = useRef<HTMLInputElement>(null);
  const objectConsent = useRef<HTMLInputElement>(null);
  const [recordOk, setRecordOk] = useState(false);
  const recordConsent = useRef<HTMLInputElement>(null);
  const [tableOk, setTableOk] = useState(false);
  const tableConsent = useRef<HTMLInputElement>(null);
  const [quotedTableOk, setQuotedTableOk] = useState(false);
  const quotedTableConsent = useRef<HTMLInputElement>(null);
  const [sourceOk, setSourceOk] = useState(false);
  const sourceConsent = useRef<HTMLInputElement>(null);
  const errorId = useId();
  const input = useRef<HTMLInputElement>(null);
  const consent = useRef<HTMLInputElement>(null);
  const submit = useRef<HTMLButtonElement>(null);
  const serial = useRef(0);
  const valid = validFollowUp(text);

  const file = useTurnSelection(answer, {
    enabled: allowFile, series, workspace, sources, tables, quotedTables, records, objects, columns, tsv, jsonl, ndjson,
  }, () => {
    serial.current++;
    setJsonlOk(false);
    setNdjsonOk(false);
    setTsvOk(false);
    setColumnOk(false);
    setObjectOk(false);
    setRecordOk(false);
    setSourceOk(false);
    setTableOk(false);
    setQuotedTableOk(false);
    cancel();
    setAgreed(false);
    setReuse(false);
  });
  const code = !!file.preview?.added.sources || knownFiles(answer).some((item) => item.sources);
  const measurements = !!file.preview?.added.tables || knownFiles(answer).some((item) => item.tables);
  const quoted = !!file.preview?.added.quotedTables || knownFiles(answer).some((item) => item.quotedTables);
  const byColumn = !!file.preview?.added.columns || knownFiles(answer).some((item) => item.columns);
  const singleRecords = !!file.preview?.added.objects || knownFiles(answer).some((item) => item.objects);
  const data = !!file.preview?.added.records || knownFiles(answer).some((item) => item.records);
  const usesJsonl = !!file.preview?.added.jsonl || knownFiles(answer).some((item) => item.jsonl);
  const usesNdjson = !!file.preview?.added.ndjson || knownFiles(answer).some((item) => item.ndjson);
  const usesTsv = !!file.preview?.added.tsv || knownFiles(answer).some((item) => item.tsv);
  const blocked = (usesNdjson && (!ndjson || !ndjsonOk)) || (usesJsonl && (!jsonl || !jsonlOk)) || (usesTsv && (!tsv || !tsvOk))
    || (quoted && (!quotedTables || !quotedTableOk))
    || (byColumn && (!columns || !columnOk))
    || (singleRecords && (!objects || !objectOk))
    || (data && (!records || !recordOk)) || (measurements && (!tables || !tableOk))
    || (code && (!sources || !sourceOk)) || !file.complete || file.busy || file.expired || !valid
    || !agreed || (!!original && !reuse) || (!!(file.preview || file.prior) && !file.approved)
    || (file.needsRetention && !file.retained);

  function edit(value: string) {
    serial.current++;
    setText(value);
    setJsonlOk(false);
    setNdjsonOk(false);
    setTsvOk(false);
    setColumnOk(false);
    setObjectOk(false);
    setRecordOk(false);
    setTableOk(false);
    setQuotedTableOk(false);
    setSourceOk(false);
    setAgreed(false);
    setReuse(false);
    file.reset();
  }

  async function review() {
    if (blocked) return;
    const version = serial.current;
    const current = () => serial.current === version && input.current?.value === text && consent.current?.checked === true
      && (!usesJsonl || (jsonl && jsonlConsent.current?.checked === true))
      && (!usesNdjson || (ndjson && ndjsonConsent.current?.checked === true))
      && (!usesTsv || (tsv && tsvConsent.current?.checked === true))
      && (!byColumn || (columns && columnConsent.current?.checked === true))
      && (!singleRecords || (objects && objectConsent.current?.checked === true))
      && (!data || (records && recordConsent.current?.checked === true))
      && (!measurements || (tables && tableConsent.current?.checked === true))
      && (!quoted || (quotedTables && quotedTableConsent.current?.checked === true))
      && (!code || (sources && sourceConsent.current?.checked === true))
      && (!original || reuseConsent.current?.checked === true) && file.current();
    await decide({ text, current, submit: file.submit, file: file.preview,
      ...(usesJsonl ? { reviewedJsonl: true } : {}),
      ...(usesNdjson ? { reviewedNdjson: true } : {}),
      ...(usesTsv ? { reviewedTsv: true } : {}),
      ...(byColumn ? { reviewedColumns: true } : {}),
      ...(singleRecords ? { reviewedObjects: true } : {}),
      ...(data ? { reviewedRecords: true } : {}),
      ...(quoted ? { reviewedQuotedTables: true } : {}),
      ...(code ? { reviewedSources: true } : {}), ...(measurements ? { reviewedTables: true } : {}) });
    if (current() && !document.hidden && document.activeElement === document.body) submit.current?.focus({ preventScroll: true });
  }

  return <div className="space-y-2 border-t border-[var(--taomni-card-border)] pt-2">
    <label className="block space-y-1">
      {t("orchestration.followText")}
      <input className="taomni-input w-full" data-testid="fleet-follow-text" ref={input} autoComplete="off"
        aria-describedby={text && !valid ? errorId : undefined}
        spellCheck={false} disabled={file.busy} value={text} onChange={(e) => edit(e.target.value)} aria-invalid={!!text && !valid} />
    </label>
    <p className="text-[var(--taomni-text-muted)]" data-testid="fleet-follow-hint">{t("orchestration.followHint")}</p>
    {text && !valid && <p id={errorId} role="alert" data-testid="fleet-follow-invalid">{t("orchestration.followInvalid")}</p>}
    {allowFile && <FleetAcpTurnFile selection={file} valid={valid} />}
    {usesJsonl && <label className="flex min-h-6 items-center gap-2">
      <input ref={jsonlConsent} type="checkbox" className="taomni-checkbox" data-testid="fleet-turn-jsonl-consent"
        checked={jsonlOk} disabled={!jsonl || !valid || file.busy || !file.complete || !file.approved
          || (file.needsRetention && !file.retained)}
        onChange={(e) => { serial.current++; setJsonlOk(e.target.checked); }} />
      {t("orchestration.turnJsonlConsent")}
    </label>}
    {usesNdjson && <label className="flex min-h-6 items-center gap-2">
      <input ref={ndjsonConsent} type="checkbox" className="taomni-checkbox" data-testid="fleet-turn-ndjson-consent"
        checked={ndjsonOk} disabled={!ndjson || !valid || file.busy || !file.complete || !file.approved
          || (file.needsRetention && !file.retained)}
        onChange={(e) => { serial.current++; setNdjsonOk(e.target.checked); }} />
      {t("orchestration.turnNdjsonConsent")}
    </label>}
    {usesTsv && <label className="flex min-h-6 items-center gap-2">
      <input ref={tsvConsent} type="checkbox" className="taomni-checkbox" data-testid="fleet-turn-tsv-consent"
        checked={tsvOk} disabled={!tsv || !valid || file.busy || !file.complete || !file.approved
          || (file.needsRetention && !file.retained)}
        onChange={(e) => { serial.current++; setTsvOk(e.target.checked); }} />
      {t("orchestration.turnTsvConsent")}
    </label>}
    {byColumn && <label className="flex min-h-6 items-center gap-2">
      <input ref={columnConsent} type="checkbox" className="taomni-checkbox" data-testid="fleet-turn-column-consent"
        checked={columnOk} disabled={!columns || !valid || file.busy || !file.complete || !file.approved
          || (file.needsRetention && !file.retained)}
        onChange={(e) => { serial.current++; setColumnOk(e.target.checked); }} />
      {t("orchestration.turnColumnsConsent")}
    </label>}
    {singleRecords && <label className="flex min-h-6 items-center gap-2">
      <input ref={objectConsent} type="checkbox" className="taomni-checkbox" data-testid="fleet-turn-object-consent"
        checked={objectOk} disabled={!objects || !valid || file.busy || !file.complete || !file.approved
          || (file.needsRetention && !file.retained)}
        onChange={(e) => { serial.current++; setObjectOk(e.target.checked); }} />
      {t("orchestration.turnObjectsConsent")}
    </label>}
    {data && <label className="flex min-h-6 items-center gap-2">
      <input ref={recordConsent} type="checkbox" className="taomni-checkbox" data-testid="fleet-turn-record-consent"
        checked={recordOk} disabled={!records || !valid || file.busy || !file.complete || !file.approved
          || (file.needsRetention && !file.retained)}
        onChange={(e) => { serial.current++; setRecordOk(e.target.checked); }} />
      {t("orchestration.turnRecordsConsent")}
    </label>}
    {measurements && <label className="flex min-h-6 items-center gap-2">
      <input ref={tableConsent} type="checkbox" className="taomni-checkbox" data-testid="fleet-turn-table-consent"
        checked={tableOk} disabled={!tables || !valid || file.busy || !file.complete || !file.approved
          || (file.needsRetention && !file.retained)}
        onChange={(e) => { serial.current++; setTableOk(e.target.checked); }} />
      {t("orchestration.turnTablesConsent")}
    </label>}
    {quoted && <label className="flex min-h-6 items-center gap-2">
      <input ref={quotedTableConsent} type="checkbox" className="taomni-checkbox" data-testid="fleet-turn-quoted-table-consent"
        checked={quotedTableOk} disabled={!quotedTables || !valid || file.busy || !file.complete || !file.approved
          || (file.needsRetention && !file.retained)}
        onChange={(e) => { serial.current++; setQuotedTableOk(e.target.checked); }} />
      {t("orchestration.turnQuotedTablesConsent")}
    </label>}
    {code && <label className="flex min-h-6 items-center gap-2">
      <input ref={sourceConsent} type="checkbox" className="taomni-checkbox" data-testid="fleet-turn-source-consent"
        checked={sourceOk} disabled={!sources || !valid || file.busy || !file.complete || !file.approved
          || (file.needsRetention && !file.retained)}
        onChange={(e) => { serial.current++; setSourceOk(e.target.checked); }} />
      {t("orchestration.turnSourcesConsent")}
    </label>}
    {original && <label className="flex min-h-6 items-center gap-2">
      <input ref={reuseConsent} type="checkbox" className="taomni-checkbox" data-testid="fleet-follow-reuse"
        checked={reuse} disabled={!valid || file.busy} onChange={(e) => { serial.current++; setReuse(e.target.checked); }} />
      {t("orchestration.followReuse")}
    </label>}
    <label className="flex min-h-6 items-center gap-2">
      <input ref={consent} type="checkbox" className="taomni-checkbox" data-testid="fleet-follow-consent"
        checked={agreed} disabled={!valid || file.busy} onChange={(e) => { serial.current++; setAgreed(e.target.checked); }} />
      {t(file.preview ? "orchestration.turnFileQuestion" : "orchestration.followConsent")}
    </label>
    <div className="flex flex-wrap gap-2">
      <Button ref={submit} data-testid="fleet-follow-review" disabled={blocked} onClick={() => void review()}>
        {t("orchestration.followAction")}
      </Button>
      <Button variant="ghost" data-testid="fleet-follow-clear" disabled={!text && !file.preview && !file.busy}
        onClick={() => {
          if (file.preview || file.busy) file.clear();
          edit("");
          input.current?.focus();
        }}>{t("orchestration.followClear")}</Button>
    </div>
  </div>;
}
