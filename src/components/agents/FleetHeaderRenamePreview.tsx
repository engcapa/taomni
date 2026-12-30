import { useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import type { HeadersReceipt } from "../../lib/orchestration/languageHeaders";
import { readRenamePreview, type RenamePreview } from "../../lib/orchestration/languageHeaderRename";
import { rename } from "../../lib/orchestration/languageJob";
import { headerRename } from "../../lib/orchestration/localPlan";
import type { OperationBinding } from "../../lib/orchestration/workerOperation";
import { canApproveJob, type JobRecord } from "../../lib/orchestration/workspaceJob";
import { useOrchestrationStore, type OrchestrationUiState } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";

interface Props {
  binding: OperationBinding;
  receipt?: HeadersReceipt;
  subscription: string;
  row: JobRecord;
  current: () => boolean;
}

export function eligibleRename(s: OrchestrationUiState, b: OperationBinding, sub: string | null) {
  if (!b.dispatchId || !sub || s.subscriptionId !== sub || s.generation !== b.generation || !s.connected || s.loading
    || s.error || s.windowLabel !== "main" || s.page !== "feed" || s.selectedTaskId !== b.taskId
    || !s.capabilities.includes(headerRename)) return false;
  const matching = s.tasks.filter((t) => t.activeDispatchId === b.dispatchId || t.id === b.taskId);
  const selected = matching[0];
  return matching.length === 1 && selected.id === b.taskId && selected.activeDispatchId === b.dispatchId
    && selected.slotHeld === true && !selected.planOnly && !selected.operationId && selected.state === "running"
    && selected.dispatchState === "active" && canApproveJob(selected, s.capabilities, rename)
    && s.runs.filter((r) => r.id === selected.runId).length === 1
    && s.runs.some((r) => r.id === selected.runId && r.state === "active");
}

export function FleetHeaderRenamePreview({ binding, subscription, row, current, receipt }: Props) {
  const t = useT();
  const [snapshot, setSnapshot] = useState<RenamePreview>();
  const [error, setError] = useState(false);
  const [busy, setBusy] = useState(false);
  const serial = useRef(0);
  const reading = useRef(false);
  const toggle = useRef<HTMLButtonElement>(null);
  const expired = useDeadline(row.expiresAtMs);
  const live = () => current() && !document.hidden && row.expiresAtMs > Date.now()
    && useVaultStore.getState().state === "unlocked" && eligibleRename(useOrchestrationStore.getState(), binding, subscription);

  function clear() {
    serial.current++;
    reading.current = false;
    setBusy(false);
    setSnapshot(undefined);
    setError(false);
  }

  useLayoutEffect(() => {
    const revoke = () => { if (!live()) clear(); };
    const off = useOrchestrationStore.subscribe(revoke);
    const offVault = useVaultStore.subscribe(revoke);
    document.addEventListener("visibilitychange", revoke);
    return () => {
      serial.current++;
      off();
      offVault();
      document.removeEventListener("visibilitychange", revoke);
    };
  }, []);

  async function review() {
    if (reading.current || !live()) return;
    const attempt = ++serial.current;
    reading.current = true;
    setBusy(true);
    setError(false);
    try {
      const view = await readRenamePreview(binding, subscription, row, receipt);
      if (attempt === serial.current && live()) setSnapshot(view);
    } catch {
      if (attempt === serial.current && live()) setError(true);
    } finally {
      if (attempt === serial.current) {
        reading.current = false;
        setBusy(false);
        if (document.activeElement === document.body) toggle.current?.focus({ preventScroll: true });
      }
    }
  }

  if (expired) return null;
  return <div className="min-w-0 space-y-2" onKeyDown={(e) => {
    if ((snapshot || busy || error) && e.key === "Escape" && !e.nativeEvent.isComposing && e.keyCode !== 229) {
      e.preventDefault();
      e.stopPropagation();
      clear();
      toggle.current?.focus({ preventScroll: true });
    }
  }}>
    <Button data-testid="fleet-rename-preview" ref={toggle} disabled={busy} busy={busy} aria-expanded={!!snapshot}
      onClick={() => snapshot ? clear() : void review()}>
      {t(snapshot ? "orchestration.headerRenameHide" : "orchestration.headerRenameRead")}
    </Button>
    {error && <p role="alert" data-testid="fleet-rename-unavailable">{t("orchestration.headerRenameUnavailable")}</p>}
    {snapshot && <Changes snapshot={snapshot} />}
  </div>;
}

function Changes({ snapshot }: { snapshot: RenamePreview }) {
  const t = useT();
  const [file, setFile] = useState(0);
  const [index, setIndex] = useState(0);
  const { query, headerDefinition, changes, candidateDigests } = snapshot;
  const before = [snapshot.sha256, ...snapshot.headerDigests];
  const all = [changes.source, ...changes.headers];
  const edits = all[file];
  const edit = edits[index];
  const at = (point: typeof query.position) =>
    edit.start.line === point.line && edit.start.character === point.character;

  return <section className="min-w-0 space-y-2 break-words" data-testid="fleet-rename-summary">
    <h5 className="font-medium">{t("orchestration.headerRenameProposal", {
      original: query.identifier, replacement: query.replacement,
    })}</h5>
    <p>{t("orchestration.headerRenameSummary", {
      edits: all.reduce((sum, list) => sum + list.length, 0), files: all.length,
      changed: all.filter((list) => list.length > 0).length, ordinal: headerDefinition.ordinal,
    })}</p>
    <label className="block">{t("orchestration.headerRenameFile")}
      <select className="taomni-input w-full" data-testid="fleet-rename-file" value={file}
        onChange={(event) => {
          const value = Number(event.target.value);
          if (!Number.isInteger(value) || value < 0 || value >= all.length) return;
          setFile(value);
          setIndex(0);
        }}>
        {all.map((list, ordinal) => <option key={ordinal} value={ordinal}>
          {t(ordinal ? "orchestration.headerRenameMember" : "orchestration.headerRenameSource", {
            ordinal, count: list.length,
          })}
        </option>)}
      </select>
    </label>
    <div aria-live="polite" aria-atomic="true" data-testid="fleet-rename-edit" className="space-y-1">
      <p className="break-all font-mono">{t("orchestration.headerRenameBefore", { sha: before[file] })}</p>
      <p className="break-all font-mono">{t("orchestration.headerRenameAfter", { sha: candidateDigests[file] })}</p>
      {edit ? <>
        <p>{t("orchestration.headerRenameEdit", { index: index + 1, count: edits.length,
          line: edit.start.line + 1, from: edit.start.character + 1, to: edit.end.character })}</p>
        {file === 0 && at(query.position) && <p>{t("orchestration.headerRenameOrigin")}</p>}
        {file === headerDefinition.ordinal && at(headerDefinition.range.start)
          && <p>{t("orchestration.headerRenameDefinition")}</p>}
      </> : <p>{t("orchestration.headerRenameUnchanged")}</p>}
    </div>
    <div className="flex flex-wrap gap-2">
      <Button data-testid="fleet-rename-prev" disabled={!index}
        onClick={() => setIndex((i) => Math.max(0, i - 1))}>{t("orchestration.headerRenamePrev")}</Button>
      <Button data-testid="fleet-rename-next" disabled={index + 1 >= edits.length}
        onClick={() => setIndex((i) => Math.min(edits.length - 1, i + 1))}>{t("orchestration.headerRenameNext")}</Button>
    </div>
  </section>;
}
