import { CircleAlert } from "lucide-react";
import { useId, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import { type Cell } from "../../lib/orchestration/localWorkbook";
import {
  checkDocument, chooseDocument, clearDocument, readTable, reviewTable, wordArea, wordTableCapability,
  type DocumentTables, type TableReview,
} from "../../lib/orchestration/localWordTable";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { useOwnerFileReview } from "./useOwnerFileReview";

interface Props { generation: string; disabled: boolean }
const notices = {
  failed: "orchestration.wordTableFailed",
  expired: "orchestration.wordTableExpired",
  cancelled: "orchestration.wordTableCancelled",
} as const;

const flow = {
  capability: wordTableCapability,
  choose: chooseDocument,
  clear: clearDocument,
  check: checkDocument,
  review: reviewTable,
  read: readTable,
} as const;

export function FleetWordTable(props: Props) {
  const epoch = vault((s) => s.securityEpoch);
  const unlocked = vault((s) => s.state === "unlocked" && !s.requiresUnlock && !s.transitionPending);
  const subscriptionId = fleet((s) => s.subscriptionId);
  const allowed = fleet((s) => s.windowLabel === "main" && s.generation === props.generation
    && s.connected && !s.loading && s.capabilities.includes(wordTableCapability));
  if (!allowed || !subscriptionId || !unlocked) return null;
  return <Panel key={epoch + "/" + subscriptionId} {...props} epoch={epoch} subscriptionId={subscriptionId} />;
}

function Cells({ data }: { data: { review: TableReview; cells: Cell[] } }) {
  const t = useT();
  const label = t("orchestration.wordTableCaption", { index: data.review.table.index, range: data.review.range });
  return (
    <div className="space-y-2" data-testid="fleet-word-result">
      <p role="status">{t("orchestration.wordTableTemporary")}</p>
      <div tabIndex={0} role="region" aria-label={label} data-testid="fleet-word-cells"
        className="max-h-56 select-text overflow-auto">
        <table className="w-full text-left text-xs">
          <caption className="break-all text-left font-medium">{label}</caption>
          <thead>
            <tr>
              <th scope="col">{t("orchestration.workbookAddress")}</th>
              <th scope="col">{t("orchestration.workbookValue")}</th>
            </tr>
          </thead>
          <tbody>
            {data.cells.map((cell) => (
              <tr key={cell.address} className="border-t border-[var(--taomni-card-border)]">
                <th scope="row" className="py-1 pe-2 font-normal tabular-nums">{cell.address}</th>
                <td className="whitespace-pre-wrap break-all py-1">
                  {cell.kind === "blank" ? <em>{t("orchestration.workbookBlank")}</em> : <bdi>{cell.value}</bdi>}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}

function Panel(props: Props & { epoch: number; subscriptionId: string }) {
  const t = useT();
  const hint = useId();
  const [index, setIndex] = useState("");
  const [range, setRange] = useState("");
  const [invalid, setInvalid] = useState(false);
  const { stage, file, output, notice, open, selector, field, stop, clear, choose, reset, review } =
    useOwnerFileReview<DocumentTables, TableReview>(props, flow, () => {
      setIndex("");
      setRange("");
      setInvalid(false);
    }, (item, decision, signal) => confirmAppDialog({
      title: t("orchestration.wordTableConfirm"),
      message: t("orchestration.wordTableDetails", {
        name: item.name, bytes: item.bytes, digest: item.digest, range: decision.range,
        ...decision.table, count: decision.width * decision.height,
      }),
      confirmLabel: t("orchestration.wordTableAllow"),
      danger: true,
      signal,
    }));

  const selected = file?.tables[Number(index) - 1];
  const editing = stage === "input";
  const progress = stage === "choosing" || stage === "checking" || stage === "reading";

  function submit() {
    if (!editing || props.disabled) return;
    if (!selected) return selector.current?.focus();
    if (!wordArea(range, selected)) {
      setInvalid(true);
      field.current?.focus();
      return;
    }
    void review(selected.index, range);
  }

  return (
    <section className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3">
      <h3 className="font-medium text-[var(--taomni-text)]">{t("orchestration.wordTableTitle")}</h3>
      <p className="text-[var(--taomni-text-muted)]" data-testid="fleet-word-scope">{t("orchestration.wordTableScope")}</p>
      <Button ref={open} disabled={props.disabled || !!stage} data-testid="fleet-word-choose" onClick={() => void choose()}>
        {t("orchestration.wordTableChoose")}
      </Button>
      {file && <p className="break-all" data-testid="fleet-word-source">
        {t("orchestration.workbookFile", { name: file.name, bytes: file.bytes, digest: file.digest })}
      </p>}
      {file && (editing || stage === "checking" || stage === "review") && (
        <>
          <label className="block">{t("orchestration.wordTableLabel")} *
            <select ref={selector} data-testid="fleet-word-table" className="taomni-input w-full"
              value={index} disabled={!editing} aria-required="true" aria-describedby={hint}
              onChange={(event) => { setIndex(event.target.value); setRange(""); setInvalid(false); }}>
              <option value="">{t("orchestration.wordTablePick")}</option>
              {file.tables.map((table) => <option key={table.index} value={table.index}>
                {t("orchestration.wordTableOption", { ...table })}
              </option>)}
            </select>
          </label>
          <label className="block">{t("orchestration.workbookRange")} *
            <input ref={field} data-testid="fleet-word-range" className="taomni-input w-full" dir="ltr"
              value={range} disabled={!editing || !selected} autoComplete="off" spellCheck={false}
              aria-required="true" aria-invalid={invalid} aria-describedby={invalid ? hint + "-error" : hint}
              onChange={(event) => { setRange(event.target.value); setInvalid(false); }}
              onBlur={() => setInvalid(!!range && !wordArea(range, selected))}
              onKeyDown={(event) => {
                if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229 || event.repeat) return;
                if (event.key === "Enter" || event.key === "Escape") {
                  event.preventDefault();
                  event.stopPropagation();
                  if (event.key === "Escape") reset("cancelled");
                  else if (range) submit();
                }
              }} />
          </label>
          <p id={hint} className="text-[var(--taomni-text-muted)]">{t("orchestration.wordTableHint")}</p>
          {invalid && <p id={hint + "-error"} className="text-ui-warning" role="alert" data-testid="fleet-word-invalid">
            <CircleAlert className="me-1 inline size-3.5" aria-hidden="true" />{t("orchestration.wordTableInvalid")}
          </p>}
        </>
      )}
      <div className="flex flex-wrap items-center gap-2">
        {editing && <Button disabled={props.disabled || !selected || !range} data-testid="fleet-word-review" onClick={submit}>
          {t("orchestration.workbookReview")}
        </Button>}
        {stage && stage !== "visible" && <Button ref={stop} data-testid="fleet-word-stop" onClick={() => reset("cancelled")}>
          {t("orchestration.workbookStop")}
        </Button>}
        {stage === "visible" && <Button ref={clear} data-testid="fleet-word-clear" onClick={() => reset()}>
          {t("orchestration.workbookClear")}
        </Button>}
      </div>
      {progress && <p role="status" data-testid="fleet-word-progress">
        {t(stage === "choosing" ? "orchestration.wordTableChoosing" : "orchestration.workbookReading")}
      </p>}
      {notice && <p role={notice === "failed" ? "alert" : "status"} data-testid="fleet-word-notice">{t(notices[notice])}</p>}
      {stage === "visible" && output && <Cells data={output} />}
    </section>
  );
}
