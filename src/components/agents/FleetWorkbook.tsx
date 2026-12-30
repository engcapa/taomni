import { CircleAlert } from "lucide-react";
import { useId, useState } from "react";
import { useOwnerFileReview } from "./useOwnerFileReview";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import {
  checkWorkbook, chooseWorkbook, clearWorkbook, parseArea, readWorkbook, reviewWorkbook,
  type Cell, type Review, type Workbook,
} from "../../lib/orchestration/localWorkbook";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

interface Props { generation: string; disabled: boolean }
const notices = {
  failed: "orchestration.workbookFailed",
  expired: "orchestration.workbookExpired",
  cancelled: "orchestration.workbookCancelled",
} as const;
const kinds = {
  text: "orchestration.workbookText",
  boolean: "orchestration.workbookBoolean",
  number: "orchestration.workbookNumber",
  blank: "orchestration.workbookBlank",
} as const;

export function FleetWorkbook(props: Props) {
  const epoch = vault((s) => s.securityEpoch);
  const unlocked = vault((s) => s.state === "unlocked" && !s.requiresUnlock && !s.transitionPending);
  const subscriptionId = fleet((s) => s.subscriptionId);
  const allowed = fleet((s) => s.windowLabel === "main" && s.generation === props.generation
    && s.connected && !s.loading && s.capabilities.includes("viewer.ownerWorkbook"));
  if (!allowed || !subscriptionId || !unlocked) return null;
  return <ReviewPanel key={epoch + "/" + subscriptionId} {...props} epoch={epoch} subscriptionId={subscriptionId} />;
}

function Projection({ data }: { data: { review: Review; cells: Cell[] } }) {
  const t = useT();
  const name = t("orchestration.workbookSelection", { sheet: data.review.sheet.name, range: data.review.range });
  return (
    <div className="space-y-2" data-testid="fleet-workbook-result">
      <p role="status">{t("orchestration.workbookTemporary")}</p>
      <div tabIndex={0} role="region" aria-label={name} className="max-h-56 select-text overflow-auto"
        data-testid="fleet-workbook-cells">
        <table className="w-full text-left text-xs">
          <caption className="break-all text-left font-medium">{name}</caption>
          <thead>
            <tr>
              <th scope="col">{t("orchestration.workbookAddress")}</th>
              <th scope="col">{t("orchestration.workbookKind")}</th>
              <th scope="col">{t("orchestration.workbookValue")}</th>
            </tr>
          </thead>
          <tbody>
            {data.cells.map((cell) => (
              <tr key={cell.address} className="border-t border-[var(--taomni-card-border)]">
                <th scope="row" className="py-1 pe-2 font-normal tabular-nums">{cell.address}</th>
                <td className="py-1 pe-2">{t(kinds[cell.kind])}</td>
                <td className="whitespace-pre-wrap break-all py-1" dir="auto">
                  {cell.kind === "blank" ? t("orchestration.workbookBlank") : cell.value}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}

function ReviewPanel({ generation, subscriptionId, epoch, disabled }: Props & { subscriptionId: string; epoch: number }) {
  const t = useT();
  const hint = useId();
  const [sheet, setSheet] = useState("");
  const [range, setRange] = useState("");
  const [invalid, setInvalid] = useState(false);
  const { stage, file, output, notice, open, selector, field, stop, clear, choose, reset, review: decide } =
    useOwnerFileReview<Workbook, Review>({ generation, subscriptionId, epoch, disabled }, {
      capability: "viewer.ownerWorkbook",
      choose: chooseWorkbook,
      clear: clearWorkbook,
      check: checkWorkbook,
      review: reviewWorkbook,
      read: readWorkbook,
    }, () => {
      setSheet("");
      setRange("");
      setInvalid(false);
    }, (item, decision, signal) => confirmAppDialog({
      title: t("orchestration.workbookConfirm"),
      message: t("orchestration.workbookDetails", {
        name: item.name, digest: item.digest, bytes: item.bytes,
        sheet: decision.sheet.name, range: decision.range, count: decision.width * decision.height,
      }),
      confirmLabel: t("orchestration.workbookAllow"),
      danger: true,
      signal,
    }));

  function review() {
    if (stage !== "input" || disabled) return;
    if (!sheet) return selector.current?.focus();
    if (!parseArea(range)) {
      setInvalid(true);
      field.current?.focus();
      return;
    }
    return decide(Number(sheet), range);
  }

  const configuring = stage === "input";
  const progress = stage === "choosing" || stage === "checking" || stage === "reading";
  return (
    <section className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3">
      <h3 className="font-medium text-[var(--taomni-text)]">{t("orchestration.workbookTitle")}</h3>
      <p className="text-[var(--taomni-text-muted)]" data-testid="fleet-workbook-scope">{t("orchestration.workbookScope")}</p>
      <Button ref={open} disabled={disabled || !!stage} data-testid="fleet-workbook-choose" onClick={() => void choose()}>
        {t("orchestration.workbookChoose")}
      </Button>
      {file && <p className="break-all" data-testid="fleet-workbook-source">
        {t("orchestration.workbookFile", { name: file.name, bytes: file.bytes, digest: file.digest })}
      </p>}
      {file && (configuring || stage === "checking" || stage === "review") && (
        <>
          <label className="block">{t("orchestration.workbookSheet")} *
            <select ref={selector} data-testid="fleet-workbook-sheet" className="taomni-input w-full"
              value={sheet} disabled={!configuring} aria-required="true" aria-describedby={hint}
              onChange={(event) => { setSheet(event.target.value); setRange(""); setInvalid(false); }}>
              <option value="">{t("orchestration.workbookPick")}</option>
              {file.sheets.map((tab) => <option key={tab.index} value={tab.index}>{tab.name}</option>)}
            </select>
          </label>
          <label className="block">{t("orchestration.workbookRange")} *
            <input ref={field} data-testid="fleet-workbook-range" className="taomni-input w-full" dir="ltr"
              value={range} disabled={!configuring || !sheet} autoComplete="off" spellCheck={false}
              aria-required="true" aria-invalid={invalid} aria-describedby={invalid ? hint + "-error" : hint}
              onChange={(event) => { setRange(event.target.value); setInvalid(false); }}
              onBlur={() => setInvalid(!!range && !parseArea(range))}
              onKeyDown={(event) => {
                if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229 || event.repeat) return;
                if (event.key === "Enter" || event.key === "Escape") {
                  event.preventDefault();
                  event.stopPropagation();
                  if (event.key === "Escape") reset("cancelled");
                  else if (range) void review();
                }
              }} />
          </label>
          <p id={hint} className="text-[var(--taomni-text-muted)]">{t("orchestration.workbookHint")}</p>
          {invalid && <p id={hint + "-error"} className="text-ui-warning" role="alert" data-testid="fleet-workbook-invalid">
            <CircleAlert className="me-1 inline size-3.5" aria-hidden="true" />{t("orchestration.workbookInvalid")}
          </p>}
        </>
      )}
      <div className="flex flex-wrap items-center gap-2">
        {configuring && <Button disabled={disabled || !sheet || !range} data-testid="fleet-workbook-review" onClick={() => void review()}>
          {t("orchestration.workbookReview")}
        </Button>}
        {stage && stage !== "visible" && <Button ref={stop} data-testid="fleet-workbook-stop" onClick={() => reset("cancelled")}>
          {t("orchestration.workbookStop")}
        </Button>}
        {stage === "visible" && <Button ref={clear} data-testid="fleet-workbook-clear" onClick={() => reset()}>
          {t("orchestration.workbookClear")}
        </Button>}
      </div>
      {progress && <p role="status" data-testid="fleet-workbook-progress">
        {t(stage === "choosing" ? "orchestration.workbookChoosing" : "orchestration.workbookReading")}
      </p>}
      {notice && <p role={notice === "failed" ? "alert" : "status"} data-testid="fleet-workbook-notice">{t(notices[notice])}</p>}
      {stage === "visible" && output && <Projection data={output} />}
    </section>
  );
}
