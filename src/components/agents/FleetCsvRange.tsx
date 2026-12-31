import { CircleAlert } from "lucide-react";
import { useId, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import {
  checkCsv, chooseCsv, clearCsv, csvArea, csvCapability, readCsv, reviewCsv,
  type CsvFile, type CsvLayout, type CsvReview,
} from "../../lib/orchestration/localCsvRange";
import type { Cell } from "../../lib/orchestration/localWorkbook";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { useOwnerFileReview } from "./useOwnerFileReview";

interface Props { generation: string; disabled: boolean }
const notices = {
  cancelled: "orchestration.csvCancelled",
  failed: "orchestration.csvFailed",
  expired: "orchestration.csvExpired",
} as const;

const flow = {
  capability: csvCapability,
  choose: chooseCsv,
  clear: clearCsv,
  review: reviewCsv,
  read: readCsv,
  check: checkCsv,
} as const;

export function FleetCsvRange(props: Props) {
  const epoch = vault((s) => s.securityEpoch);
  const unlocked = vault((s) => s.state === "unlocked" && !s.requiresUnlock && !s.transitionPending);
  const subscriptionId = fleet((s) => s.subscriptionId);
  const allowed = fleet((s) => s.windowLabel === "main" && s.generation === props.generation
    && s.connected && !s.loading && s.capabilities.includes(csvCapability));
  if (!allowed || !unlocked || !subscriptionId) return null;
  return <Panel key={epoch + "/" + subscriptionId} {...props} epoch={epoch} subscriptionId={subscriptionId} />;
}

function Projection({ cells, review }: { cells: Cell[]; review: CsvReview }) {
  const t = useT();
  const label = t("orchestration.csvCaption", { range: review.range });
  const columns = cells.slice(0, review.width).map((cell) => cell.address.replace(/[0-9]/g, ""));
  const rows = Array.from({ length: review.height }, (_, pos) =>
    cells.slice(pos * review.width, (pos + 1) * review.width));
  return (
    <div className="space-y-2" data-testid="fleet-csv-result">
      <p role="status">{t("orchestration.csvTemporary")}</p>
      <div role="region" tabIndex={0} aria-label={label} data-testid="fleet-csv-cells"
        className="max-h-56 select-text overflow-auto">
        <table className="w-full text-left text-xs">
          <caption className="break-all py-1 text-left font-medium">{label}</caption>
          <thead>
            <tr>
              <th scope="col" className="pe-2">{t("orchestration.csvRow")}</th>
              {columns.map((column) => <th scope="col" className="pe-2" key={column}>{column}</th>)}
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => (
              <tr key={row[0].address} className="border-t border-[var(--taomni-card-border)]">
                <th scope="row" className="pe-2 align-top font-normal tabular-nums">{row[0].address.replace(/[A-Z]/g, "")}</th>
                {row.map((cell) => (
                  <td key={cell.address} data-address={cell.address}
                    className="whitespace-pre-wrap break-all py-1 pe-2 align-top">
                    {cell.kind === "blank" ? <em>{t("orchestration.workbookBlank")}</em> : <bdi>{cell.value}</bdi>}
                  </td>
                ))}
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
  const [range, setRange] = useState("");
  const [invalid, setInvalid] = useState(false);

  function describe(layout: CsvLayout) {
    const details = t("orchestration.csvLayout", {
      rows: layout.rows, columns: layout.columns,
      encoding: t(layout.bom ? "orchestration.csvBom" : "orchestration.csvNoBom"),
      breaks: layout.endings === "none" ? t("orchestration.csvSingleLine") : layout.endings.toUpperCase(),
    });
    return layout.maxLines ? t("orchestration.csvMultiline", { details, count: layout.maxLines }) : details;
  }

  const { stage, file, output, notice, open, field, stop, clear, choose, reset, review } =
    useOwnerFileReview<CsvFile, CsvReview>(props, flow, () => {
      setRange("");
      setInvalid(false);
    }, (item, decision, signal) => confirmAppDialog({
      title: t("orchestration.csvConfirm"),
      message: t("orchestration.csvDetails", {
        name: item.name, bytes: item.bytes, digest: item.digest, layout: describe(decision.layout),
        range: decision.range, count: decision.width * decision.height,
      }),
      confirmLabel: t("orchestration.csvAllow"),
      danger: true,
      signal,
    }));

  const editing = stage === "input";
  const progress = stage === "choosing" || stage === "checking" || stage === "reading";
  function submit() {
    if (!file || !editing || props.disabled) return;
    if (!csvArea(range, file.layout)) {
      setInvalid(true);
      field.current?.focus();
      return;
    }
    void review(1, range);
  }

  return (
    <section className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3">
      <h3 className="font-medium text-[var(--taomni-text)]">{t("orchestration.csvTitle")}</h3>
      <p className="text-[var(--taomni-text-muted)]" data-testid="fleet-csv-scope">{t("orchestration.csvScope")}</p>
      <Button ref={open} data-testid="fleet-csv-choose" disabled={props.disabled || !!stage} onClick={() => void choose()}>
        {t("orchestration.csvChoose")}
      </Button>
      {file ? (
        <div className="space-y-1 break-all" data-testid="fleet-csv-source">
          <p>{t("orchestration.workbookFile", { name: file.name, bytes: file.bytes, digest: file.digest })}</p>
          <p className="font-medium" data-testid="fleet-csv-layout">{describe(file.layout)}</p>
        </div>
      ) : <p className="text-[var(--taomni-text-muted)]">{t("orchestration.csvLimits")}</p>}
      {file && (editing || stage === "checking" || stage === "review") && (
        <>
          <label className="block">{t("orchestration.workbookRange")} *
            <input ref={field} data-testid="fleet-csv-range" className="taomni-input w-full" dir="ltr"
              value={range} disabled={!editing} autoComplete="off" spellCheck={false}
              aria-required="true" aria-invalid={invalid} aria-describedby={invalid ? hint + "-error" : hint}
              onChange={(event) => { setRange(event.target.value); setInvalid(false); }}
              onBlur={() => setInvalid(!!range && !csvArea(range, file.layout))}
              onKeyDown={(event) => {
                if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229 || event.repeat) return;
                if (event.key === "Escape" || event.key === "Enter") {
                  event.preventDefault();
                  event.stopPropagation();
                  if (event.key === "Escape") reset("cancelled");
                  else if (range) submit();
                }
              }} />
          </label>
          <p id={hint} className="text-[var(--taomni-text-muted)]">{t("orchestration.csvHint")}</p>
          {invalid && <p id={hint + "-error"} className="text-ui-warning" role="alert" data-testid="fleet-csv-invalid">
            <CircleAlert className="me-1 inline size-3.5" aria-hidden="true" />{t("orchestration.csvInvalid")}
          </p>}
        </>
      )}
      <div className="flex flex-wrap items-center gap-2">
        {editing && <Button data-testid="fleet-csv-review" disabled={props.disabled || !range} onClick={submit}>
          {t("orchestration.workbookReview")}
        </Button>}
        {stage && stage !== "visible" && <Button ref={stop} data-testid="fleet-csv-stop" onClick={() => reset("cancelled")}>
          {t("orchestration.workbookStop")}
        </Button>}
        {stage === "visible" && <Button ref={clear} data-testid="fleet-csv-clear" onClick={() => reset()}>
          {t("orchestration.workbookClear")}
        </Button>}
      </div>
      {progress && <p role="status" data-testid="fleet-csv-progress">
        {t(stage === "choosing" ? "orchestration.csvChoosing" : "orchestration.workbookReading")}
      </p>}
      {notice && <p role={notice === "failed" ? "alert" : "status"} data-testid="fleet-csv-notice">{t(notices[notice])}</p>}
      {stage === "visible" && output && <Projection {...output} />}
    </section>
  );
}
