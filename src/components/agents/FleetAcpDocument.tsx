import { useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { chooseDocument, removeDocument, type DocumentDecision, type DocumentPreview } from "../../lib/orchestration/acpDocument";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";

type Selection = {
  task: string;
  binding: string;
  status: "picking" | "removing" | "failed" | "changed";
} | {
  task: string;
  binding: string;
  status: "review";
  receipt: DocumentPreview;
  confirmed: boolean;
};

function absoluteProject(value: string) {
  return value.startsWith("/") || /^(?:\\\\\?\\)?[a-z]:[\\/]/i.test(value);
}

export function useAcpDocument(
  task: OrchestrationTask | undefined,
  project: string | undefined,
  peerRef: string | undefined,
  busy: boolean,
) {
  const t = useT();
  const [selection, setSelection] = useState<Selection>();
  const chooseButton = useRef<HTMLButtonElement>(null);
  const preview = useRef<HTMLPreElement>(null);
  const request = useRef(0);
  const generation = fleet((s) => s.generation);
  const capability = fleet((s) => s.connected && s.windowLabel === "main" && s.capabilities.includes("acp.document"));
  const loading = fleet((s) => s.loading);
  const epoch = vault((s) => s.securityEpoch);
  const locked = vault((s) => s.state === "locked" || s.transitionPending || s.requiresUnlock);
  const target = task?.planOnly && project && absoluteProject(project) && generation && peerRef && capability && !locked
    ? { generation, runId: task.runId, taskId: task.id, peerRef } : null;
  const taskKey = task?.planOnly ? JSON.stringify([task.id, task.runId, generation]) : "";
  const binding = target ? JSON.stringify([taskKey, project, task?.revision, epoch, peerRef]) : "";
  const item = selection && selection.task === taskKey ? selection : undefined;
  const picking = (item?.status === "picking" || item?.status === "removing") && item.binding === binding;
  const review = item?.status === "review" && item.binding === binding ? item : undefined;
  const expired = useDeadline(review?.receipt.expiresAtMs);
  const receipt = !expired ? review?.receipt : undefined;
  const changed = expired || item?.status === "changed" || (item && item.binding !== binding);
  const decision: DocumentDecision | undefined = receipt && target && task && review?.confirmed
    ? { ...target, epoch, revision: task.revision, review: receipt.review, digest: receipt.digest,
      confirmed: true, expiresAtMs: receipt.expiresAtMs } : undefined;

  // Clear the body synchronously on any change of owner, task or authority.
  // Keep a visible warning until the user deliberately removes a stale choice.
  useLayoutEffect(() => {
    request.current++;
    setSelection((last) => {
      if (!last || last.task !== taskKey || !taskKey) return undefined;
      if (expired || last.binding !== binding) return { task: taskKey, binding, status: "changed" };
      return last;
    });
    return () => { request.current++; };
  }, [taskKey, binding, expired]);

  const disabled = busy || loading;
  function returnFocus(previous: Element | null) {
    const ticket = request.current;
    requestAnimationFrame(() => {
      if (ticket === request.current && (!document.activeElement || document.activeElement === document.body
        || document.activeElement === previous)) (preview.current ?? chooseButton.current)?.focus();
    });
  }
  async function choose() {
    if (!target || disabled || picking || selection?.status === "review") return;
    const previous = document.activeElement;
    const ticket = ++request.current;
    setSelection({ task: taskKey, binding, status: "picking" });
    try {
      const result = await chooseDocument(target);
      if (request.current !== ticket) return;
      setSelection(result ? { task: taskKey, binding, status: "review", receipt: result, confirmed: false } : undefined);
    } catch {
      if (request.current !== ticket) return;
      setSelection({ task: taskKey, binding, status: "failed" });
    }
    returnFocus(previous);
  }
  async function clear() {
    if (!target || picking || disabled) return;
    const previous = document.activeElement;
    const ticket = ++request.current;
    if (receipt) {
      setSelection({ task: taskKey, binding, status: "removing" });
      try {
        await removeDocument(target, receipt.review);
      } catch {
        if (ticket === request.current) setSelection({ task: taskKey, binding, status: "changed" });
        return;
      }
      if (ticket !== request.current) return;
    }
    setSelection(undefined);
    returnFocus(previous);
  }
  function failed() {
    setSelection((last) => last?.binding === binding ? { task: taskKey, binding, status: "changed" } : last);
  }

  const control = target ? <section className="space-y-2" aria-label={t("orchestration.acpFileSection")}>
    <p>{t("orchestration.acpFileHint")}</p>
    <div className="flex flex-wrap items-center gap-2">
      <Button ref={chooseButton} busy={picking} disabled={disabled || !!receipt || picking}
        onClick={() => void choose()} data-testid="fleet-acp-file-choose">
        {t("orchestration.acpFileChoose")}
      </Button>
      {item && !picking && <Button disabled={disabled} onClick={() => void clear()} data-testid="fleet-acp-file-remove">
        {t("orchestration.acpFileRemove")}
      </Button>}
    </div>
    {picking && <p role="status">{t(item.status === "removing" ? "orchestration.acpFileRemoving" : "orchestration.acpFileWaiting")}</p>}
    {(changed || item?.status === "failed") && <p role="alert" data-testid="fleet-acp-file-error">
      {t(changed ? "orchestration.acpFileChanged" : "orchestration.acpFileDenied")}
    </p>}
    {receipt && review && <>
      <p role="status" data-testid="fleet-acp-file-summary" className="break-all">
        <bdi className="taomni-mono select-text">{receipt.relative}</bdi>
        {" · "}{t("orchestration.acpFileSize", { bytes: receipt.bytes,
          time: new Date(receipt.expiresAtMs).toLocaleTimeString() })}
      </p>
      <pre ref={preview} data-testid="fleet-acp-file-preview" tabIndex={0} aria-label={t("orchestration.acpFileSection")}
        className="taomni-mono max-h-52 select-text overflow-auto whitespace-pre-wrap break-all rounded border border-[var(--taomni-card-border)] p-2">{receipt.text}</pre>
      <label className="flex min-h-6 items-center gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="fleet-acp-file-confirm"
          checked={review.confirmed} disabled={disabled}
          onChange={(event) => setSelection({ ...review, confirmed: event.target.checked })} />
        {t("orchestration.acpFileConfirm")}
      </label>
    </>}
  </section> : null;

  return { control, decision, failed, picking, missing: !!item && !decision };
}
