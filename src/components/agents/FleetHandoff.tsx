import { useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { useT } from "../../lib/i18n";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { portableCandidate } from "../../lib/orchestration/portableHandoff";
import { PortableChoices, PortableDetails } from "./FleetPortableHandoff";
import { FleetOmittedHandoff } from "./FleetOmittedHandoff";
import { selectableHandoffFields } from "../../lib/orchestration/taskHandoff";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { visibleSettlement } from "../../stores/handoffSettlementOwner";
import { useVaultStore } from "../../stores/vaultStore";
import { ThemedSelect } from "../ThemedSelect";
import { Button } from "../ui/Button";
import { handoffOwner, handoffRecipients, taskBinding } from "./handoffOwner";
import { useTaskHandoff } from "./useTaskHandoff";

type Props = {
  source: OrchestrationTask;
  targets: OrchestrationTask[];
  generation: string;
  epoch: number;
};

function RecipientList({ source, targets, selected, change, disabled }: {
  source: OrchestrationTask;
  targets: OrchestrationTask[];
  selected: string;
  change: (id: string) => void;
  disabled: boolean;
}) {
  const t = useT();
  const label = t("orchestration.handoffTarget");
  const options = [
    { value: "", label: t("orchestration.transferPick") },
    ...targets.map((row) => ({ value: row.id, label: `${row.agentId} · ${portableCandidate(source, row) ? row.title : row.id}` })),
  ];
  if (options.length > 12) {
    return <div className="space-y-1">
      <span>{label}</span>
      <ThemedSelect label={label} value={selected} options={options} onChange={change}
        testId="fleet-handoff-target" className="w-full" disabled={disabled} />
    </div>;
  }
  return <label className="block space-y-1">
    <span>{label}</span>
    <select className="taomni-input w-full" value={selected} disabled={disabled}
      onChange={(e) => change(e.target.value)} data-testid="fleet-handoff-target">
      {options.map(({ value, label: item }) => <option value={value} key={value}>{item}</option>)}
    </select>
  </label>;
}

function ReceivingAttempt({ source }: { source: OrchestrationTask }) {
  const t = useT();
  const record = useOrchestrationStore((s) => visibleSettlement(s, source));
  if (!record) return null;
  const text = record.outcome === "succeeded" ? "orchestration.receivingSucceeded"
    : record.outcome === "failed" ? "orchestration.receivingFailed" : "orchestration.receivingCancelled";
  return <p data-testid="fleet-handoff-outcome" role="status" className="space-y-1 break-words">
    <span className="block font-medium">{t(text, { attempt: record.attempt })}</span>
    <span className="block">{t("orchestration.receivingTimes", {
      received: new Date(record.receivedAtMs).toLocaleString(),
      settled: new Date(record.settledAtMs).toLocaleString(),
    })}</span>
    <span className="block text-[var(--taomni-text-muted)]">{t("orchestration.receivingLimit")}</span>
  </p>;
}

function Transfer({ source, targets, generation, epoch }: Props) {
  const t = useT();
  const text = (key: string) => t("orchestration.handoffFacts." + key);
  const [opened, setOpen] = useState(source.uiKind === "handoff" || !!source.handoff);
  const view = useTaskHandoff(source, targets, generation, epoch);
  const { preview, busy, notice, receipt } = view;
  const checking = busy === "verify";
  const showDetails = !checking && notice !== "readUnknown";
  const available = selectableHandoffFields(source, view.purpose);
  const summary = view.summary;
  const portableReceipt = typeof receipt?.mask === "string" || summary?.fields[0] === "task";
  const recipientTitle = useOrchestrationStore((s) => summary && portableReceipt
    ? s.tasks.find((row) => row.id === summary.recipient)?.title : undefined);
  const title = recipientTitle ?? view.target?.title ?? "Codex";
  const pending = summary?.deliveryState === "pending" || receipt?.deliveryState === "pending" &&
    !(summary?.handoffId === receipt.handoffId && summary.deliveryState === "injected");
  const allow = !busy && !preview && notice !== "receiptUnknown" && !pending;
  const root = useRef<HTMLElement>(null);
  const opener = useRef<HTMLButtonElement>(null);
  const previous = useRef(false);

  useLayoutEffect(() => {
    if (busy) return;
    if (preview) root.current?.querySelector<HTMLElement>(notice === "readUnknown"
      ? '[data-testid="fleet-handoff-notice"]' : '[data-testid="fleet-handoff-preview"]')?.focus();
    if (!preview && previous.current) {
      root.current?.querySelector<HTMLElement>('[role="alert"], [role="status"], select:not(:disabled)')?.focus();
    }
    previous.current = !!preview;
  }, [busy, preview, notice]);

  function escape(event: KeyboardEvent<HTMLElement>) {
    if (event.key !== "Escape" || event.repeat || event.nativeEvent.isComposing ||
      event.nativeEvent.keyCode === 229 || event.defaultPrevented || (busy && !checking) ||
      (event.target as HTMLElement).closest(preview ? 'select,[role=combobox][aria-expanded="true"]' : "select,[role=combobox]")) return;
    event.preventDefault();
    event.stopPropagation();
    if (preview) void view.decide("revoke");
    else if (allow) {
      view.select("");
      view.choose("");
      setOpen(false);
      opener.current?.focus();
    }
  }

  if (!view.visible || (!targets.length && !summary && !opened && !pending)) return null;
  return <div className="space-y-2">
    {!pending && <Button ref={opener} aria-expanded={opened}
      data-testid="fleet-handoff-open" disabled={!!busy || !!preview || notice === "receiptUnknown"}
      onClick={() => {
        if (!allow) return;
        if (opened) { view.select(""); view.choose(""); }
        setOpen(!opened);
      }}>
      {t(opened ? "orchestration.transferClose" : "orchestration.transferOpen")}
    </Button>}
    {(opened || pending) && <section ref={root} className="space-y-2.5 break-words rounded border border-[var(--taomni-protocol-violet)] bg-[var(--taomni-panel-bg)] p-3 text-xs"
      data-testid="fleet-handoff-card" aria-busy={!!busy} onKeyDown={escape}>
      <h3 className="font-semibold text-[var(--taomni-protocol-violet)]">{t("orchestration.handoffTitle")}</h3>
      {!view.draft && !portableReceipt &&
        <p className="text-[var(--taomni-text-muted)]">{t("orchestration.handoffPrivacyNote")}</p>}
      {pending ? <div role="status" tabIndex={-1} data-testid="fleet-handoff-confirmed" className="space-y-1">
        <p className="font-medium text-[var(--taomni-info-text)]">
          {t(portableReceipt ? "orchestration.portablePending" : "orchestration.handoffPendingAck")}
        </p>
        <p>{t("orchestration.handoffTarget")} · {portableReceipt ? title : summary?.recipient ?? receipt?.recipient}</p>
        {!portableReceipt && <p className="break-all font-mono">{summary?.deliveryId ?? receipt?.deliveryId}</p>}
        <Button disabled={!!busy} data-testid="fleet-handoff-status" onClick={() => void view.refresh()}>
          {t("orchestration.transferRefresh")}
        </Button>
      </div> : <>
        {!view.draft && summary?.deliveryState === "injected" && <p data-testid="fleet-handoff-injected" role="status"
          className="text-[var(--taomni-success-text)]">
          {t("orchestration.handoffInjected")} · {portableReceipt ? title : summary.recipient}
          {!portableReceipt && <span className="block break-all font-mono">{summary.deliveryId}</span>}
          <span className="block text-[var(--taomni-text-muted)]">{t("orchestration.transferReceiptLimit")}</span>
        </p>}
        {!view.draft && !portableReceipt && summary?.deliveryState === "injected" && <ReceivingAttempt source={source} />}
        {notice && <p role={notice === "rejected" ? "status" : "alert"} tabIndex={-1}
          className="text-[var(--taomni-text-muted)]" data-testid="fleet-handoff-notice">{text(notice)}</p>}
        {notice === "receiptUnknown" ? <Button disabled={!!busy} data-testid="fleet-handoff-recheck"
          onClick={() => void view.refresh()}>{t("orchestration.transferRefresh")}</Button>
          : preview ? <>
            {showDetails && <div data-testid="fleet-handoff-preview" tabIndex={-1}
              className={`space-y-1.5 ${"earlier" in preview ? "break-words" : "break-all"}`}>
              {"earlier" in preview ? <PortableDetails preview={preview} title={view.target?.title ?? "Codex"} /> : <>
                <p className="font-medium">{t("orchestration.transferRoute", {
                  source: preview.sourceTaskId, revision: preview.selection.sourceRevision,
                  target: preview.targetThread, agent: preview.targetAgent, version: preview.selection.targetRevision,
                })}</p>
                <p>{text(preview.selection.purpose)} · {preview.selection.targetDispatch === "new"
                  ? t("orchestration.transferNew") : preview.selection.targetDispatch}</p>
                {preview.sourceRead && <p className="text-[var(--taomni-text-muted)]" data-testid="fleet-handoff-read-origin">
                  {t("orchestration.transferReadOrigin", {
                    operation: preview.sourceRead.operationId, dispatch: preview.sourceRead.dispatchId,
                    time: new Date(preview.sourceRead.finishedAtMs).toLocaleString(),
                  })}
                </p>}
                <dl className="space-y-1">
                  {preview.selectedItems.map((item) => <div className="flex flex-wrap gap-x-2" key={item.itemId}>
                    <dt>{text(item.itemId)}</dt>
                    <dd className="font-medium">{text(item.content)} <code>({item.content})</code></dd>
                  </div>)}
                </dl>
                <p>{t("orchestration.transferLimit", { bytes: preview.totalBytes, budget: preview.budgetBytes })}</p>
              </>}
              {view.inspectable && !busy && "earlier" in preview &&
                <FleetOmittedHandoff preview={preview} current={view.inspectionCurrent} />}
              <p>{t("orchestration.transferExpiry", { time: new Date(preview.expiresAtMs).toLocaleTimeString() })}</p>
            </div>}
            <div className="flex flex-wrap gap-2">
              <Button data-testid="fleet-handoff-revoke" disabled={!!busy && !checking}
                onClick={() => void view.decide("revoke")}>{t("orchestration.transferRevoke")}</Button>
              {showDetails && <Button variant="primary" data-testid="fleet-handoff-approve" disabled={!!busy}
                onClick={() => void view.decide("native")}>
                {t("earlier" in preview ? "orchestration.portableApprove" : "orchestration.handoffApprove")}
              </Button>}
            </div>
          </> : !targets.length ? <p role="status">{t("orchestration.transferNoTarget")}</p> : <>
            <RecipientList source={source} targets={targets} selected={view.targetId} change={view.select} disabled={!view.editable} />
            <label className="block space-y-1">
              <span>{t("orchestration.transferPurpose")}</span>
              <select className="taomni-input w-full" data-testid="fleet-handoff-purpose"
                disabled={!view.editable} value={view.purpose} onChange={(e) => view.choose(e.target.value)}>
                <option value="">{t("orchestration.transferPick")}</option>
                <option value="diagnose">{text("diagnose")}</option>
                <option value="review">{text("review")}</option>
              </select>
            </label>
            {view.candidate && <PortableChoices draft={view.draft} change={view.editPortable}
              review={view.prepare} disabled={!view.editable} />}
            {!view.draft && <fieldset className="space-y-1" disabled={!view.editable || !view.target || !view.purpose}>
              <legend>{t("orchestration.handoffData")}</legend>
              <p className="text-[var(--taomni-text-muted)]">{t("orchestration.transferInstructions")}</p>
              {available.includes("readIssue") && <p className="text-[var(--taomni-text-muted)]">
                {t("orchestration.transferReadHelp")}
              </p>}
              {available.includes("mysqlReadIssue") && <p className="text-[var(--taomni-text-muted)]">
                {t("orchestration.transferMysqlReadHelp")}
              </p>}
              {available.includes("mariadbReadIssue") && <p className="text-[var(--taomni-text-muted)]">
                {t("orchestration.transferMariadbReadHelp")}
              </p>}
              {available.map((field) => <label className="flex min-h-6 items-center gap-2" key={field}>
                <input type="checkbox" className="taomni-checkbox" data-testid={`fleet-handoff-field-${field}`}
                  checked={view.fields.includes(field)} onChange={() => view.toggle(field)} />
                {text(field)}
              </label>)}
            </fieldset>}
            <Button data-testid="fleet-handoff-review" disabled={!view.editable || !view.selection}
              onClick={() => void view.prepare()}>
              {t(view.draft ? "orchestration.portablePreview" : "orchestration.transferReview")}
            </Button>
          </>}
      </>}
      {busy && <p role="status">{t("orchestration.transferWorking")}</p>}
    </section>}
  </div>;
}

export function FleetHandoff({ source }: { source: OrchestrationTask }) {
  const generation = useOrchestrationStore((s) => s.generation);
  const enabled = useOrchestrationStore((s) => handoffOwner(s, source, generation));
  const tasks = useOrchestrationStore((s) => s.tasks);
  const epoch = useVaultStore((s) => s.securityEpoch);
  const locked = useVaultStore((s) => s.state !== "unlocked" || s.requiresUnlock || s.transitionPending);
  if (!enabled || locked) return null;
  const targets = handoffRecipients(tasks, source);
  return <Transfer key={JSON.stringify([generation, epoch, taskBinding(source)])}
    source={source} targets={targets} generation={generation} epoch={epoch} />;
}
