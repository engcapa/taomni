import { CircleAlert } from "lucide-react";
import { useId, useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import {
  checkWorkbook, chooseWorkbook, clearWorkbook, parseArea, readWorkbook, reviewWorkbook,
  type Cell, type Owner, type Review, type Workbook,
} from "../../lib/orchestration/localWorkbook";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

interface Props { generation: string; disabled: boolean }
type Stage = "choosing" | "input" | "checking" | "review" | "reading" | "visible";
interface Job extends Owner {
  controller: AbortController;
  stage: Stage;
  expires?: number;
  monitor?: number;
  poll?: Promise<void>;
  file?: Workbook;
  receipt?: Review;
}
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
  const [stage, setStage] = useState<Stage>();
  const [file, setFile] = useState<Workbook>();
  const [sheet, setSheet] = useState("");
  const [range, setRange] = useState("");
  const [invalid, setInvalid] = useState(false);
  const [output, setOutput] = useState<{ cells: Cell[]; review: Review }>();
  const [notice, setNotice] = useState<keyof typeof notices>();
  const active = useRef<Job | undefined>(undefined);
  const open = useRef<HTMLButtonElement>(null);
  const selector = useRef<HTMLSelectElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const stop = useRef<HTMLButtonElement>(null);
  const clear = useRef<HTMLButtonElement>(null);
  const back = useRef(false);

  function live(job: Job) {
    const owner = fleet.getState();
    const v = vault.getState();
    return active.current === job && !job.controller.signal.aborted
      && v.state === "unlocked" && !v.requiresUnlock && !v.transitionPending && v.securityEpoch === epoch
      && owner.connected && !owner.loading && owner.generation === generation && owner.windowLabel === "main"
      && owner.subscriptionId === subscriptionId && owner.capabilities.includes("viewer.ownerWorkbook");
  }

  function cancel() {
    const job = active.current;
    active.current = undefined;
    if (!job) return;
    window.clearTimeout(job.expires);
    window.clearTimeout(job.monitor);
    job.controller.abort();
    void clearWorkbook(job, job.file?.review).catch(() => undefined);
  }

  function reset(reason?: keyof typeof notices) {
    cancel();
    back.current = true;
    setFile(undefined);
    setSheet("");
    setRange("");
    setInvalid(false);
    setStage(undefined);
    setOutput(undefined);
    setNotice(reason);
  }

  useLayoutEffect(() => cancel, []);
  useLayoutEffect(() => {
    if (stage === "input") selector.current?.focus();
    if (stage === "reading") stop.current?.focus();
    if (stage === "visible") clear.current?.focus();
    if (!stage && back.current && !disabled) {
      back.current = false;
      open.current?.focus();
    }
  }, [stage, notice, disabled]);

  function rejected(job: Job) {
    if (live(job)) reset(job.file && Date.now() >= job.file.expiresAtMs ? "expired" : "failed");
  }

  function observe(job: Job, item: Workbook) {
    const expected = job.stage;
    job.monitor = window.setTimeout(async () => {
      if (!live(job) || job.stage !== expected) return;
      try {
        job.poll = checkWorkbook(job, item, job.receipt, expected === "visible");
        await job.poll;
        if (live(job) && job.stage === expected) observe(job, item);
      } catch {
        rejected(job);
      } finally {
        job.poll = undefined;
      }
    }, 2000);
  }

  async function pause(job: Job, stage: "reading" | "checking") {
    window.clearTimeout(job.monitor);
    job.stage = stage;
    setStage(stage);
    if (job.poll) await job.poll;
    return live(job);
  }

  async function choose() {
    if (active.current || disabled) return;
    const job: Job = {
      generation, subscriptionId, context: crypto.randomUUID(), controller: new AbortController(), stage: "choosing",
    };
    active.current = job;
    setNotice(undefined);
    setStage(job.stage);
    job.expires = window.setTimeout(() => { if (live(job)) reset("expired"); }, 120000);
    try {
      const item = await chooseWorkbook(job);
      if (!live(job)) {
        void clearWorkbook(job, item?.review).catch(() => undefined);
        return;
      }
      if (!item) return reset("cancelled");
      window.clearTimeout(job.expires);
      job.expires = window.setTimeout(() => { if (live(job)) reset("expired"); }, Math.max(0, item.expiresAtMs - Date.now()));
      job.file = item;
      job.stage = "input";
      setFile(item);
      setStage(job.stage);
      observe(job, item);
    } catch {
      rejected(job);
    }
  }

  async function review() {
    const job = active.current;
    if (!job || job.stage !== "input" || !job.file || !live(job) || disabled) return;
    if (!sheet) return selector.current?.focus();
    if (!parseArea(range)) {
      setInvalid(true);
      field.current?.focus();
      return;
    }
    const item = job.file;
    try {
      if (!(await pause(job, "checking"))) return;
      const decision = await reviewWorkbook(job, item, Number(sheet), range);
      if (!live(job)) return;
      job.receipt = decision;
      job.stage = "review";
      setStage(job.stage);
      observe(job, item);
      const agreed = await confirmAppDialog({
        title: t("orchestration.workbookConfirm"),
        message: t("orchestration.workbookDetails", {
          name: item.name, digest: item.digest, bytes: item.bytes,
          sheet: decision.sheet.name, range: decision.range, count: decision.width * decision.height,
        }),
        confirmLabel: t("orchestration.workbookAllow"),
        danger: true,
        signal: job.controller.signal,
      });
      if (!live(job)) return;
      if (!agreed) return reset("cancelled");
      if (!(await pause(job, "reading"))) return;
      const cells = await readWorkbook(job, item, decision, job.controller.signal);
      if (!live(job)) return;
      if (Date.now() >= item.expiresAtMs) return reset("expired");
      job.stage = "visible";
      setOutput({ review: decision, cells });
      setStage(job.stage);
      observe(job, item);
    } catch {
      rejected(job);
    }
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
