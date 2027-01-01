import { useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import {
  chooseDocument, chooseWorkspace, removeDocument,
  type DocumentDecision, type DocumentPreview, type DocumentTarget, type WorkspacePreview,
} from "../../lib/orchestration/acpDocument";
import { workspacePeer } from "../../lib/orchestration/acpPeer";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";
import { useAcpDocumentOwner, useDocumentConsent } from "./useAcpDocumentOwner";

type Selection = {
  task: string;
  binding: string;
  status: "picking" | "removing" | "failed" | "changed";
} | {
  task: string;
  binding: string;
  status: "review";
  receipt: DocumentPreview | WorkspacePreview;
  checked: number[];
  confirmed: boolean;
};

type HeldReview = { target: DocumentTarget; review: string };

function dismiss(item: HeldReview | null) {
  if (item) void removeDocument(item.target, item.review).catch(() => {});
}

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
  const held = useRef<HeldReview | null>(null);
  const owner = useAcpDocumentOwner(task?.planOnly && task.acpTextPeerRef ? task.id : undefined);
  const peer = fleet((s) => s.acpV2Peer);
  const workspace = workspacePeer(peer);
  const memory = peer?.isolation === "macos-wasi-workspace-v1";
  const inline = peer?.isolation === "linux-bwrap-workspace-v1";
  const loading = fleet((s) => s.loading);
  const epoch = vault((s) => s.securityEpoch);
  const target = task?.planOnly && project && absoluteProject(project) && generation && peerRef && owner.binding
    ? { generation, runId: task.runId, taskId: task.id, peerRef } : null;
  const taskKey = task?.planOnly ? JSON.stringify([task.id, task.runId, generation]) : "";
  const binding = target ? JSON.stringify([taskKey, project, task?.revision, epoch, peerRef, peer?.isolation, owner.binding]) : "";
  const item = selection && selection.task === taskKey ? selection : undefined;
  const picking = (item?.status === "picking" || item?.status === "removing") && item.binding === binding;
  const review = item?.status === "review" && item.binding === binding ? item : undefined;
  const expired = useDeadline(review?.receipt.expiresAtMs);
  const receipt = !expired ? review?.receipt : undefined;
  const changed = expired || item?.status === "changed" || (item && item.binding !== binding);
  const snapshot = receipt && "entries" in receipt ? receipt : undefined;
  const complete = !!snapshot && snapshot.entries.every((entry) => review?.checked.includes(entry.ordinal));
  const { current, revoke } = useDocumentConsent(review, owner.current);
  const decision: DocumentDecision | undefined = receipt && target && task && review?.confirmed
    && (workspace ? complete : !snapshot)
    ? { ...target, current, epoch, revision: task.revision, review: receipt.review, digest: receipt.digest,
      ...(snapshot ? { workspace: {
        reviewRef: snapshot.reviewRef,
        entries: snapshot.entries.map(({ ordinal, digest }) => ({ ordinal, digest, confirmed: true as const })),
      } } : {}),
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
    return () => {
      request.current++;
      dismiss(held.current);
      held.current = null;
    };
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
    if (!target || !owner.current() || disabled || picking || selection?.status === "review") return;
    const previous = document.activeElement;
    const ticket = ++request.current;
    setSelection({ task: taskKey, binding, status: "picking" });
    try {
      const result = workspace ? await chooseWorkspace(target) : await chooseDocument(target);
      const token = result ? { target, review: result.review } : null;
      if (request.current !== ticket || !owner.current()) {
        // A late response may only dismiss its own ticket. Never look up
        // the replacement session's grant by task or by the latest peer.
        if (held.current?.review !== token?.review) dismiss(token);
        return;
      }
      if (held.current?.review !== token?.review) dismiss(held.current);
      held.current = token;
      setSelection(result ? { task: taskKey, binding, status: "review", receipt: result, checked: [], confirmed: false } : undefined);
    } catch {
      if (request.current !== ticket) return;
      setSelection({ task: taskKey, binding, status: "failed" });
    }
    returnFocus(previous);
  }
  async function clear() {
    if (!target || !owner.current() || picking || disabled) return;
    const previous = document.activeElement;
    const ticket = ++request.current;
    // Consume the local dismissal before awaiting it. Invalidation while
    // the IPC is pending must not issue it a second time.
    revoke();
    const previousReview = held.current;
    held.current = null;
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
    if (!receipt) dismiss(previousReview);
    setSelection(undefined);
    returnFocus(previous);
  }
  function revise(next: Extract<Selection, { status: "review" }>) {
    revoke();
    setSelection(next);
  }
  function failed() {
    revoke();
    setSelection((last) => last?.binding === binding ? { task: taskKey, binding, status: "changed" } : last);
  }

  const control = target ? <section className="space-y-2"
    aria-label={t(workspace ? "orchestration.acpWorkspaceSection" : "orchestration.acpFileSection")}>
    <p data-testid="fleet-acp-file-location">{t("orchestration.acpLocalLocation")}</p>
    {inline ? <p data-testid="fleet-acp-workspace-inline">{t("orchestration.acpLinuxWorkspaceHint")}</p>
      : memory ? <p data-testid="fleet-acp-workspace-memory">{t("orchestration.acpMacWorkspaceHint")}</p>
      : <p>{t(workspace ? "orchestration.acpWorkspaceHint" : "orchestration.acpFileHint")}</p>}
    <div className="flex flex-wrap items-center gap-2">
      <Button ref={chooseButton} busy={picking} disabled={disabled || !!receipt || picking}
        onClick={() => void choose()} data-testid="fleet-acp-file-choose">
        {t(workspace ? "orchestration.acpWorkspaceChoose" : "orchestration.acpFileChoose")}
      </Button>
      {item && !picking && <Button disabled={disabled} onClick={() => void clear()} data-testid="fleet-acp-file-remove">
        {t(workspace ? "orchestration.acpWorkspaceRemove" : "orchestration.acpFileRemove")}
      </Button>}
    </div>
    {picking && <p role="status">{t(item.status === "removing" ? "orchestration.acpFileRemoving" : "orchestration.acpFileWaiting")}</p>}
    {(changed || item?.status === "failed") && <p role="alert" data-testid="fleet-acp-file-error">
      {t(workspace ? changed ? "orchestration.acpWorkspaceChanged" : "orchestration.acpWorkspaceDenied"
        : changed ? "orchestration.acpFileChanged" : "orchestration.acpFileDenied")}
    </p>}
    {snapshot && review && <div className="space-y-2" data-testid="fleet-acp-workspace">
      <p role="status" data-testid="fleet-acp-workspace-count">
        {t("orchestration.acpWorkspaceCount", { count: snapshot.entries.length, checked: review.checked.length,
          bytes: snapshot.bytes, time: new Date(snapshot.expiresAtMs).toLocaleTimeString() })}
      </p>
      {snapshot.entries.map((entry, i) => <div className="space-y-1" key={entry.ordinal}>
        <bdi className="taomni-mono select-text break-all">{entry.relative}</bdi>
        <pre ref={i === 0 ? preview : undefined} tabIndex={0}
          aria-label={t("orchestration.acpWorkspaceContents", { number: entry.ordinal })}
          className="taomni-mono max-h-52 select-text overflow-auto whitespace-pre-wrap break-all rounded border border-[var(--taomni-card-border)] p-2">{entry.text}</pre>
        <label className="flex min-h-6 items-center gap-2">
          <input type="checkbox" className="taomni-checkbox" checked={review.checked.includes(entry.ordinal)}
            data-testid={`fleet-acp-workspace-row-${entry.ordinal}`} disabled={disabled}
            onChange={(e) => revise({ ...review, confirmed: false, checked: e.target.checked
              ? [...review.checked, entry.ordinal] : review.checked.filter((n) => n !== entry.ordinal) })} />
          {t("orchestration.acpWorkspaceFile", { number: entry.ordinal, bytes: entry.bytes })}
        </label>
      </div>)}
      <label className="flex min-h-6 items-center gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="fleet-acp-workspace-confirm"
          checked={complete && review.confirmed} disabled={disabled || !complete}
          onChange={(e) => revise({ ...review, confirmed: e.target.checked })} />
        {t(inline ? "orchestration.acpLinuxWorkspaceConfirm"
          : memory ? "orchestration.acpMacWorkspaceConfirm" : "orchestration.acpWorkspaceConfirm")}
      </label>
    </div>}
    {receipt && "relative" in receipt && review && <>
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
          onChange={(event) => revise({ ...review, confirmed: event.target.checked })} />
        {t("orchestration.acpFileConfirm")}
      </label>
    </>}
  </section> : null;

  return { control, decision, failed, picking, missing: !!item && !decision };
}
