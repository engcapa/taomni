import { CircleAlert } from "lucide-react";
import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { canApproveLocal, publicCells } from "../../lib/orchestration/localPlan";
import {
  publicArea, publicCheck, publicChoose, publicDismiss, publicPreview, publicReceipts, publicRevoke,
  publicStart, receiptStates, unclaimed, type Audience, type Chosen, type Proposal, type WorkbookRecord,
} from "../../lib/orchestration/publicWorkbook";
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
const notices = {
  expired: "orchestration.publicCellsExpired",
  cancelled: "orchestration.publicCellsCancelled",
  unavailable: "orchestration.publicCellsUnavailable",
  unknown: "orchestration.publicCellsUnknown",
  lost: "orchestration.publicCellsCheckHistory",
} as const;
const labels = {
  text: "orchestration.workbookText",
  number: "orchestration.workbookNumber",
  boolean: "orchestration.workbookBoolean",
  blank: "orchestration.workbookBlank",
} as const;

function PublicValues({ offer }: { offer: Proposal }) {
  const t = useT();
  const title = t("orchestration.workbookSelection", { sheet: offer.sheet.name, range: offer.range });
  return (
    <div data-testid="fleet-worker-book-values" role="region" tabIndex={0} aria-label={title}
      className="max-h-64 overflow-auto text-xs">
      <table className="w-full text-left">
        <caption className="break-all text-left font-semibold">{title}</caption>
        <thead>
          <tr>
            <th scope="col">{t("orchestration.workbookAddress")}</th>
            <th scope="col">{t("orchestration.workbookKind")}</th>
            <th scope="col">{t("orchestration.workbookValue")}</th>
          </tr>
        </thead>
        <tbody>{offer.cells.map((cell) => (
          <tr key={cell.address} className="border-t border-[var(--taomni-card-border)]">
            <th scope="row" className="py-1 pe-2 font-normal tabular-nums">{cell.address}</th>
            <td className="py-1 pe-2">{t(labels[cell.kind])}</td>
            <td className="whitespace-pre-wrap break-all py-1" dir="auto">
              {cell.kind === "blank" ? t(labels.blank) : cell.value}
            </td>
          </tr>
        ))}</tbody>
      </table>
    </div>
  );
}

export function FleetPublicWorkbook(props: Props) {
  const subscriptionId = fleet((s) => s.subscriptionId);
  const original = fleet((s) => s.windowLabel === "main" && s.connected && !s.loading && s.generation === props.generation);
  const unlocked = vault((s) => s.state === "unlocked" && !s.requiresUnlock && !s.transitionPending && s.securityEpoch === props.epoch);
  if (!subscriptionId || !original || !unlocked) return null;
  return <Session key={subscriptionId} {...props} subscriptionId={subscriptionId} />;
}

function Session({ generation, epoch, task, readOnly, subscriptionId }: Props & { subscriptionId: string }) {
  const t = useT();
  const hint = useId();
  const binding = (): Audience => ({
    generation, subscriptionId, taskId: task.id, dispatchId: task.activeDispatchId ?? null,
    agentId: task.agentId, runId: task.runId, context: crypto.randomUUID(),
  });
  const [sheet, setSheet] = useState("");
  const [area, setArea] = useState("");
  const [invalid, setInvalid] = useState(false);
  const [file, setFile] = useState<Chosen>();
  const [offer, setOffer] = useState<Proposal>();
  const [approved, setApproved] = useState(false);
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
      && item.activeDispatchId === task.activeDispatchId && (!approve || (allowed && item.state === "running"
        && item.dispatchState === "active" && canApproveLocal(item, s.capabilities, publicCells)
        && s.runs.some((run) => run.id === task.runId && run.state === "active")));
  }

  function abandon() {
    const original = owner.current;
    owner.current = undefined;
    if (original) void publicDismiss(original).catch(() => undefined);
  }

  function clear() {
    setFile(undefined);
    setOffer(undefined);
    setApproved(false);
    setSheet("");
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
        const rows = await publicReceipts(binding());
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
        check.current = publicCheck(original, file, offer);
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
    if (intent === "review" && (!file || offer || !sheet || !publicArea(area))) {
      setInvalid(true);
      field.current?.focus();
      return;
    }
    if (intent === "approve" && (!approved || !offer || !file || expired)) return;
    if (intent === "revoke" && !active) return;
    const id = ++sequence.current;
    pending.current = intent;
    setBusy(intent);
    setNotice(undefined);
    try {
      if (intent === "choose") {
        const original = binding();
        owner.current = original;
        const reply = await publicChoose(original);
        if (!current(id, true)) {
          void publicDismiss(original, reply?.review).catch(() => undefined);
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
        const proposal = await publicPreview(original, file, Number(sheet), area);
        if (!current(id, true)) return;
        await publicCheck(original, file, proposal);
        if (!current(id, true)) return;
        setOffer(proposal);
        setApproved(false);
        focus.current = "discard";
        return;
      }
      let operation: string | undefined;
      if (intent === "approve" && file && original && offer) {
        clear();
        operation = await publicStart(original, file, offer, approved, () => current(id, true));
        owner.current = undefined;
      }
      if (intent === "revoke" && active) await publicRevoke(binding(), active.operationId);
      if (!current(id)) return;
      const rows = await publicReceipts(binding());
      if (!current(id)) return;
      if (operation && !rows.some((row) => row.operationId === operation && row.dispatchId === task.activeDispatchId)) throw new Error();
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
    <section className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3 text-xs">
      <h4 className="font-semibold">{t("orchestration.publicCellsTitle")}</h4>
      <p data-testid="fleet-worker-book-scope" className="text-[var(--taomni-text-muted)]">
        {t(allowed ? "orchestration.publicCellsScope" : "orchestration.publicCellsInactive")}
      </p>
      {!file && <div className="flex flex-wrap gap-2">
        {allowed && <Button disabled={!!busy || !!active || !history} ref={choose}
          data-testid="fleet-worker-book-choose" onClick={() => void perform("choose")}>
          {t("orchestration.publicCellsSelect")}
        </Button>}
        <Button ref={refresh} disabled={!!busy} data-testid="fleet-worker-book-refresh"
          onClick={() => void perform("refresh")}>{t("orchestration.publicCellsRefresh")}</Button>
        {active && active.state !== "cancelling" && <Button disabled={!!busy}
          data-testid="fleet-worker-book-revoke" onClick={() => void perform("revoke")}>
          {t("orchestration.publicCellsRevoke")}
        </Button>}
      </div>}
      {file && <p data-testid="fleet-worker-book-source" className="break-all">
        {t("orchestration.workbookFile", { name: file.file.name, bytes: file.file.bytes, digest: file.file.digest })}
      </p>}
      {file && !offer && <>
        <label className="block">{t("orchestration.workbookSheet")} *
          <select ref={tabs} className="taomni-input w-full" data-testid="fleet-worker-book-sheet" value={sheet}
            aria-required="true" aria-describedby={hint} disabled={!!busy}
            onChange={(e) => { setSheet(e.target.value); setArea(""); setInvalid(false); }}>
            <option value="">{t("orchestration.workbookPick")}</option>
            {file.file.sheets.map((s) => <option key={s.index} value={s.index}>{s.name}</option>)}
          </select>
        </label>
        <label className="block">{t("orchestration.workbookRange")} *
          <input ref={field} className="taomni-input w-full" data-testid="fleet-worker-book-range" value={area}
            autoComplete="off" spellCheck={false} dir="ltr" disabled={!sheet || !!busy} aria-required="true"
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
        <p id={hint} className="text-[var(--taomni-text-muted)]">{t("orchestration.publicCellsHint")}</p>
        {invalid && <p id={hint + "-invalid"} className="text-ui-warning" data-testid="fleet-worker-book-invalid" role="alert">
          <CircleAlert className="me-1 inline size-3.5" aria-hidden="true" />{t("orchestration.publicCellsInvalid")}
        </p>}
      </>}
      {offer && <>
        <p data-testid="fleet-worker-book-recipient" className="break-all">{t("orchestration.publicCellsRecipient", {
          run: offer.runId, agent: offer.agentId, task: task.id, dispatch: task.activeDispatchId ?? "",
        })}</p>
        <PublicValues offer={offer} />
        <p>{t("orchestration.publicCellsDeadline", { time: new Date(offer.expiresAtMs).toLocaleTimeString() })}</p>
        <label className="flex min-h-6 items-start gap-2">
          <input type="checkbox" className="taomni-checkbox" checked={approved} disabled={!!busy}
            data-testid="fleet-worker-book-public" onChange={(e) => setApproved(e.target.checked)} />
          {t("orchestration.publicCellsConfirm")}
        </label>
      </>}
      {(file || busy === "choose") && <div className="flex flex-wrap gap-2">
        <Button data-testid="fleet-worker-book-discard" ref={discard}
          disabled={busy === "approve"} onClick={() => stop("cancelled")}>{t("orchestration.publicCellsDiscard")}</Button>
        {!offer ? file && <Button data-testid="fleet-worker-book-preview" disabled={!!busy || !area || !sheet}
          onClick={() => void perform("review")}>{t("orchestration.publicCellsPreview")}</Button>
          : <Button data-testid="fleet-worker-book-allow" variant="primary" disabled={!approved || expired || !!busy}
            onClick={() => void perform("approve")}>{t("orchestration.publicCellsAllow")}</Button>}
      </div>}
      {busy && <p role="status" data-testid="fleet-worker-book-progress">{t(
        busy === "approve" ? "orchestration.publicCellsApproving"
          : busy === "choose" || busy === "review" ? "orchestration.publicCellsWaiting" : "orchestration.publicCellsLoading",
      )}</p>}
      {notice && <p role={notice === "cancelled" ? "status" : "alert"} data-testid="fleet-worker-book-notice">
        {t(notices[notice])}
      </p>}
      {!file && history && <ol className="space-y-1 break-all" data-testid="fleet-worker-book-history">
        {!history.length && <li>{t("orchestration.publicCellsEmpty")}</li>}
        {history.map((row) => <li key={row.operationId}>
          {t(receiptStates[row.state])} · {t("orchestration.publicCellsRecord", {
            time: new Date(row.updatedAtMs).toLocaleString(), dispatch: row.dispatchId, operation: row.operationId,
          })}
        </li>)}
      </ol>}
    </section>
  );
}
