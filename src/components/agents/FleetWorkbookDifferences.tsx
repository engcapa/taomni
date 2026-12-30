import { CircleAlert } from "lucide-react";
import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { canApproveLocal, workbookDifferences } from "../../lib/orchestration/localPlan";
import type { Cell } from "../../lib/orchestration/localWorkbook";
import {
  publicArea, receiptStates, unclaimed, type Audience, type Chosen, type WorkbookRecord,
} from "../../lib/orchestration/publicWorkbook";
import {
  approveComparison, checkComparison, chooseComparison, compareSheets, comparisonHistory, dismissComparison,
  revokeComparison, type Acknowledgements, type Comparison,
} from "../../lib/orchestration/workbookDifferences";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";

interface Props {
  generation: string;
  epoch: number;
  task: OrchestrationTask;
  readOnly: boolean;
}
type Pending = "choose" | "review" | "approve" | "refresh" | "revoke";
type Target = "choose" | "sheet" | "discard" | "history";
const unapproved: Acknowledgements = { baseline: false, candidate: false, differences: false };
const notices = {
  expired: "orchestration.publicCellsExpired",
  cancelled: "orchestration.diffBookCancelled",
  unavailable: "orchestration.diffBookUnavailable",
  unknown: "orchestration.publicCellsUnknown",
  lost: "orchestration.publicCellsCheckHistory",
} as const;
const statuses = {
  ...receiptStates,
  reading: "orchestration.diffBookReading",
  ready: "orchestration.diffBookReady",
  consumed: "orchestration.diffBookConsumed",
  failed: "orchestration.diffBookFailed",
} as const;
const changes = {
  same: "orchestration.diffBookSame",
  added: "orchestration.diffBookAdded",
  removed: "orchestration.diffBookRemoved",
  typeChanged: "orchestration.diffBookTypeChanged",
  valueChanged: "orchestration.diffBookValueChanged",
} as const;
const labels = {
  text: "orchestration.workbookText",
  number: "orchestration.workbookNumber",
  boolean: "orchestration.workbookBoolean",
  blank: "orchestration.workbookBlank",
} as const;

function SourceValue({ cell }: { cell: Cell }) {
  const t = useT();
  return (
    <td className="break-all py-1 pe-2 align-top">
      <span className="block text-[var(--taomni-text-muted)]">{t(labels[cell.kind])}</span>
      {cell.kind !== "blank" && <bdi className="whitespace-pre-wrap" dir="auto">{cell.value}</bdi>}
    </td>
  );
}

function PairedValues({ offer }: { offer: Comparison }) {
  const t = useT();
  const title = t("orchestration.diffBookCaption", {
    baseline: offer.baseline.name, candidate: offer.candidate.name, range: offer.range,
  });
  return (
    <div data-testid="fleet-compare-book-values" role="region" tabIndex={0} aria-label={title}
      className="max-h-64 overflow-auto text-xs">
      <table className="w-full text-left">
        <caption className="break-all text-left font-semibold">{title}</caption>
        <thead>
          <tr>
            <th scope="col">{t("orchestration.workbookAddress")}</th>
            <th scope="col" className="break-all pe-2">
              {t("orchestration.diffBookBaseline")} · <bdi>{offer.baseline.name}</bdi>
            </th>
            <th scope="col" className="break-all pe-2">
              {t("orchestration.diffBookCandidate")} · <bdi>{offer.candidate.name}</bdi>
            </th>
            <th scope="col">{t("orchestration.diffBookResult")}</th>
          </tr>
        </thead>
        <tbody>{offer.differences.map((cell, index) => (
          <tr key={cell.address} className="border-t border-[var(--taomni-card-border)]">
            <th scope="row" className="py-1 pe-2 align-top font-normal tabular-nums" dir="ltr">{cell.address}</th>
            <SourceValue cell={offer.before[index]} />
            <SourceValue cell={offer.after[index]} />
            <td className="py-1 align-top">{t(changes[cell.change])}</td>
          </tr>
        ))}</tbody>
      </table>
    </div>
  );
}

export function FleetWorkbookDifferences(props: Props) {
  const subscriptionId = fleet((s) => s.subscriptionId);
  const original = fleet((s) => s.windowLabel === "main" && s.connected && !s.loading && s.generation === props.generation
    && canApproveLocal(props.task, s.capabilities, workbookDifferences));
  const unlocked = vault((s) => s.state === "unlocked" && !s.requiresUnlock && !s.transitionPending && s.securityEpoch === props.epoch);
  if (!subscriptionId || !original || !unlocked || props.task.planOnly) return null;
  const { task, generation, epoch, readOnly } = props;
  const key = JSON.stringify([subscriptionId, generation, epoch, task.id, task.revision, task.runId,
    task.activeDispatchId, task.agentId, task.state, task.dispatchState, readOnly]);
  return <Session key={key} {...props} subscriptionId={subscriptionId} />;
}

function Session({ generation, epoch, task, readOnly, subscriptionId }: Props & { subscriptionId: string }) {
  const t = useT();
  const hint = useId();
  const binding = (): Audience => ({
    generation, subscriptionId, taskId: task.id, dispatchId: task.activeDispatchId ?? null,
    agentId: task.agentId, runId: task.runId, context: crypto.randomUUID(),
  });
  const [base, setBase] = useState("");
  const [next, setNext] = useState("");
  const [area, setArea] = useState("");
  const [invalid, setInvalid] = useState(false);
  const [file, setFile] = useState<Chosen>();
  const [offer, setOffer] = useState<Comparison>();
  const [approved, setApproved] = useState<Acknowledgements>(unapproved);
  const complete = approved.baseline && approved.candidate && approved.differences;
  const [busy, setBusy] = useState<Pending>();
  const [notice, setNotice] = useState<keyof typeof notices>();
  const [history, setHistory] = useState<WorkbookRecord[]>();
  const mounted = useRef(false);
  const sequence = useRef(0);
  const pending = useRef<Pending | undefined>(undefined);
  const owner = useRef<Audience | undefined>(undefined);
  const check = useRef<Promise<void> | undefined>(undefined);
  const choose = useRef<HTMLButtonElement>(null);
  const tabs = useRef<HTMLSelectElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const discard = useRef<HTMLButtonElement>(null);
  const refresh = useRef<HTMLButtonElement>(null);
  const focus = useRef<Target | undefined>(undefined);
  const allowed = !readOnly && task.state === "running" && task.dispatchState === "active" && !!task.activeDispatchId;
  const active = history?.find((item) => item.dispatchId === task.activeDispatchId && unclaimed(item));
  const expired = useDeadline((offer ?? file)?.expiresAtMs);

  function current(id: number, approve = false) {
    const s = fleet.getState();
    const v = vault.getState();
    const item = s.tasks.find((r) => r.id === task.id);
    return mounted.current && sequence.current === id && v.state === "unlocked" && v.securityEpoch === epoch
      && !v.transitionPending && !v.requiresUnlock && s.windowLabel === "main" && s.connected && !s.loading
      && s.generation === generation && s.subscriptionId === subscriptionId && !!item && item.runId === task.runId
      && item.agentId === task.agentId && !item.planOnly && item.revision === task.revision
      && canApproveLocal(item, s.capabilities, workbookDifferences)
      && item.activeDispatchId === task.activeDispatchId && (!approve || (allowed && item.state === "running"
        && item.dispatchState === "active"
        && s.runs.some((run) => run.id === task.runId && run.state === "active")));
  }

  function abandon() {
    const original = owner.current;
    owner.current = undefined;
    if (original) void dismissComparison(original).catch(() => undefined);
  }

  function clear() {
    setFile(undefined);
    setOffer(undefined);
    setApproved(unapproved);
    setBase("");
    setNext("");
    setArea("");
    setInvalid(false);
  }

  function stop(reason: keyof typeof notices) {
    if (pending.current === "approve") return;
    sequence.current++;
    abandon();
    clear();
    focus.current = "choose";
    pending.current = undefined;
    setBusy(undefined);
    setNotice(reason);
  }

  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      sequence.current++;
      abandon();
    };
  }, []);

  useLayoutEffect(() => {
    if (!busy && focus.current) {
      const ref = { sheet: tabs, discard, choose, history: refresh }[focus.current].current;
      focus.current = undefined;
      if (ref && !ref.disabled) ref.focus();
      else refresh.current?.focus();
    }
  }, [busy, file, offer, history, notice]);

  useLayoutEffect(() => {
    if (expired && file) stop("expired");
  }, [expired, file]);

  useEffect(() => {
    if (busy || file || (history && !active) || (!history && notice)) return;
    let stopped = false;
    const id = sequence.current;
    const load = async () => {
      try {
        const rows = await comparisonHistory(binding());
        if (!stopped && current(id)) setHistory(rows);
      } catch {
        if (stopped || !current(id)) return;
        setHistory(undefined);
        setNotice("lost");
      }
    };
    const timer = history ? window.setTimeout(() => void load(), 1500) : undefined;
    if (!history) void load();
    return () => { stopped = true; window.clearTimeout(timer); };
  }, [history, busy, file, notice]);

  useEffect(() => {
    const original = owner.current;
    if (!original || !file || busy || expired) return;
    let stopped = false;
    const id = sequence.current;
    let timer: number | undefined;
    const inspect = async () => {
      if (stopped || !current(id, true)) return;
      try {
        check.current = checkComparison(original, file, offer);
        await check.current;
        if (!stopped && current(id, true)) timer = window.setTimeout(() => void inspect(), 1800);
      } catch {
        if (!stopped && current(id)) stop("unavailable");
      } finally {
        check.current = undefined;
      }
    };
    timer = window.setTimeout(() => void inspect(), 1800);
    return () => { stopped = true; window.clearTimeout(timer); };
  }, [busy, file, offer, expired]);

  async function perform(intent: Pending) {
    const approve = intent === "choose" || intent === "review" || intent === "approve";
    if (pending.current || !current(sequence.current, approve)) return;
    if (approve && (!history || active)) return;
    if (intent === "choose" && owner.current) return;
    if (intent === "review" && (!file || offer || !base || !next || base === next || !publicArea(area))) {
      setInvalid(true);
      field.current?.focus();
      return;
    }
    if (intent === "approve" && (!complete || !offer || !file || expired)) return;
    if (intent === "revoke" && (!active || active.state === "cancelling")) return;
    const id = ++sequence.current;
    pending.current = intent;
    setBusy(intent);
    setNotice(undefined);
    try {
      if (intent === "choose") {
        const original = binding();
        owner.current = original;
        const reply = await chooseComparison(original);
        if (!current(id, true)) {
          void dismissComparison(original, reply?.review).catch(() => undefined);
          return;
        }
        if (!reply) return stop("cancelled");
        setFile(reply);
        focus.current = "sheet";
        return;
      }
      if (check.current) await check.current;
      if (!current(id, approve)) return;
      const original = owner.current;
      if (intent === "review" && file && original) {
        const proposal = await compareSheets(original, file, Number(base), Number(next), area);
        if (!current(id, true)) return;
        await checkComparison(original, file, proposal);
        if (!current(id, true)) return;
        setOffer(proposal);
        setApproved(unapproved);
        focus.current = "discard";
        return;
      }
      let operation: string | undefined;
      if (intent === "approve" && file && original && offer) {
        clear();
        operation = await approveComparison(original, file, offer, approved, () => current(id, true));
        owner.current = undefined;
      }
      const withdrawing = intent === "revoke" ? active?.operationId : undefined;
      if (withdrawing) await revokeComparison(binding(), withdrawing);
      if (!current(id)) return;
      const rows = await comparisonHistory(binding());
      if (!current(id)) return;
      if (operation && !rows.some((row) => row.operationId === operation && row.dispatchId === task.activeDispatchId)) throw new Error();
      if (withdrawing && !rows.some((row) => row.operationId === withdrawing && row.dispatchId === task.activeDispatchId
        && (row.state === "cancelling" || row.state === "cancelled" || row.state === "revoked"))) throw new Error();
      setHistory(rows);
      focus.current = intent === "revoke" ? "choose" : "history";
    } catch {
      if (!current(id)) return;
      abandon();
      clear();
      if (intent === "approve" || intent === "revoke" || intent === "refresh") {
        setHistory(undefined);
        focus.current = "history";
        setNotice(intent === "refresh" ? "lost" : "unknown");
      } else {
        focus.current = "choose";
        setNotice("unavailable");
      }
    } finally {
      if (mounted.current && sequence.current === id) {
        pending.current = undefined;
        setBusy(undefined);
      }
    }
  }

  return (
    <section className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3 text-xs" aria-busy={!!busy}>
      <h4 className="font-semibold">{t("orchestration.diffBookTitle")}</h4>
      <p data-testid="fleet-compare-book-scope" className="text-[var(--taomni-text-muted)]">
        {t(allowed ? "orchestration.diffBookScope" : "orchestration.publicCellsInactive")}
      </p>
      {!file && <div className="flex flex-wrap gap-2">
        {allowed && <Button disabled={!!busy || !!active || !history} ref={choose}
          data-testid="fleet-compare-book-choose" onClick={() => void perform("choose")}>
          {t("orchestration.diffBookSelect")}
        </Button>}
        <Button ref={refresh} disabled={!!busy} data-testid="fleet-compare-book-refresh"
          onClick={() => void perform("refresh")}>{t("orchestration.publicCellsRefresh")}</Button>
        {active && active.state !== "cancelling" && <Button disabled={!!busy}
          data-testid="fleet-compare-book-revoke" onClick={() => void perform("revoke")}>
          {t("orchestration.diffBookRevoke")}
        </Button>}
      </div>}
      {file && <p data-testid="fleet-compare-book-source" className="break-all">
        {t("orchestration.workbookFile", { name: file.file.name, bytes: file.file.bytes, digest: file.file.digest })}
      </p>}
      {file && !offer && <>
        <label className="block">{t("orchestration.diffBookBaseline")} *
          <select ref={tabs} className="taomni-input w-full" data-testid="fleet-compare-book-baseline" value={base}
            aria-required="true" aria-describedby={hint} disabled={!!busy}
            onChange={(e) => { setBase(e.target.value); setNext(""); setArea(""); setInvalid(false); }}>
            <option value="">{t("orchestration.workbookPick")}</option>
            {file.file.sheets.map((s) => <option key={s.index} value={s.index}>{s.name}</option>)}
          </select>
        </label>
        <label className="block">{t("orchestration.diffBookCandidate")} *
          <select className="taomni-input w-full" data-testid="fleet-compare-book-candidate" value={next}
            aria-required="true" aria-describedby={hint} disabled={!!busy || !base}
            onChange={(e) => { setNext(e.target.value); setArea(""); setInvalid(false); }}>
            <option value="">{t("orchestration.workbookPick")}</option>
            {file.file.sheets.filter((s) => String(s.index) !== base)
              .map((s) => <option key={s.index} value={s.index}>{s.name}</option>)}
          </select>
        </label>
        <label className="block">{t("orchestration.workbookRange")} *
          <input ref={field} className="taomni-input w-full" data-testid="fleet-compare-book-range" value={area}
            autoComplete="off" spellCheck={false} dir="ltr" disabled={!base || !next || !!busy} aria-required="true"
            aria-invalid={invalid} aria-describedby={invalid ? hint + "-invalid" : hint}
            onChange={(e) => { setArea(e.target.value); setInvalid(false); }}
            onBlur={() => setInvalid(!!area && !publicArea(area))}
            onKeyDown={(e) => {
              if (e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229 || e.repeat) return;
              if (e.key === "Enter" || e.key === "Escape") {
                e.preventDefault();
                e.stopPropagation();
                if (e.key === "Escape") stop("cancelled");
                else if (area) void perform("review");
              }
            }} />
        </label>
        <p id={hint} className="text-[var(--taomni-text-muted)]">{t("orchestration.diffBookHint")}</p>
        {invalid && <p id={hint + "-invalid"} className="text-ui-warning" data-testid="fleet-compare-book-invalid" role="alert">
          <CircleAlert className="me-1 inline size-3.5" aria-hidden="true" />{t("orchestration.publicCellsInvalid")}
        </p>}
      </>}
      {offer && <>
        <p data-testid="fleet-compare-book-recipient" className="break-all">{t("orchestration.publicCellsRecipient", {
          run: offer.runId, agent: offer.agentId, task: task.id, dispatch: task.activeDispatchId ?? "",
        })}</p>
        <p>{t("orchestration.diffBookDirection")}</p>
        <PairedValues offer={offer} />
        <p data-testid="fleet-compare-book-deadline">
          {t("orchestration.diffBookDeadline", { time: new Date(offer.expiresAtMs).toLocaleTimeString() })}
        </p>
        <label className="flex min-h-6 items-start gap-2 break-all">
          <input type="checkbox" className="taomni-checkbox" checked={approved.baseline} disabled={!!busy}
            data-testid="fleet-compare-book-base-consent" onChange={(e) => setApproved({ ...approved, baseline: e.target.checked })} />
          {t("orchestration.diffBookBaseConsent", { sheet: offer.baseline.name })}
        </label>
        <label className="flex min-h-6 items-start gap-2 break-all">
          <input type="checkbox" className="taomni-checkbox" checked={approved.candidate} disabled={!!busy}
            data-testid="fleet-compare-book-next-consent" onChange={(e) => setApproved({ ...approved, candidate: e.target.checked })} />
          {t("orchestration.diffBookNextConsent", { sheet: offer.candidate.name })}
        </label>
        <label className="flex min-h-6 items-start gap-2">
          <input type="checkbox" className="taomni-checkbox" checked={approved.differences} disabled={!!busy}
            data-testid="fleet-compare-book-result-consent" onChange={(e) => setApproved({ ...approved, differences: e.target.checked })} />
          {t("orchestration.diffBookResultConsent")}
        </label>
      </>}
      {(file || busy === "choose") && <div className="flex flex-wrap gap-2">
        <Button data-testid="fleet-compare-book-discard" ref={discard}
          disabled={busy === "approve"} onClick={() => stop("cancelled")}>{t("orchestration.publicCellsDiscard")}</Button>
        {!offer ? file && <Button data-testid="fleet-compare-book-preview" disabled={!!busy || !area || !base || !next || base === next}
          onClick={() => void perform("review")}>{t("orchestration.diffBookPreview")}</Button>
          : <Button data-testid="fleet-compare-book-allow" variant="primary" disabled={!complete || expired || !!busy}
            onClick={() => void perform("approve")}>{t("orchestration.diffBookAllow")}</Button>}
      </div>}
      {busy && <p role="status" data-testid="fleet-compare-book-progress">{t(
        busy === "approve" ? "orchestration.publicCellsApproving"
          : busy === "choose" || busy === "review" ? "orchestration.publicCellsWaiting" : "orchestration.publicCellsLoading",
      )}</p>}
      {notice && <p role={notice === "cancelled" ? "status" : "alert"} data-testid="fleet-compare-book-notice">
        {t(notices[notice])}
      </p>}
      {!file && history && <ol className="space-y-1 break-all" data-testid="fleet-compare-book-history">
        {!history.length && <li>{t("orchestration.publicCellsEmpty")}</li>}
        {history.map((row) => <li key={row.operationId}>
          {t(statuses[row.state])} · {t("orchestration.publicCellsRecord", {
            time: new Date(row.updatedAtMs).toLocaleString(), dispatch: row.dispatchId, operation: row.operationId,
          })}
        </li>)}
      </ol>}
    </section>
  );
}
