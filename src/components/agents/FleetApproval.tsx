import { useEffect, useState } from "react";
import { CheckCircle2, ShieldAlert } from "lucide-react";
import { useT } from "../../lib/i18n";
import type { OrchestrationApproval } from "../../lib/orchestration/ipc";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

export function useDeadline(deadline?: number | null) {
  const [, tick] = useState(0);
  const expired = deadline != null && deadline <= Date.now();
  useEffect(() => {
    if (deadline == null || expired) return;
    const timer = window.setTimeout(() => tick((n) => n + 1),
      Math.min(2_147_483_647, Math.max(1, deadline - Date.now() + 1)));
    return () => window.clearTimeout(timer);
  });
  return expired;
}

function privatePreview(approval: OrchestrationApproval) {
  const scope = approval.preview?.scope;
  return scope === "sqlite.table.metadata.once" || scope === "document.undo.once" || scope === "document.edit.once";
}

function usePrivateAccess() {
  const connected = useOrchestrationStore((s) => s.connected);
  const main = useOrchestrationStore((s) => s.windowLabel === "main");
  const blocked = useVaultStore((s) => s.state === "locked" || s.transitionPending || s.requiresUnlock);
  return connected && main && !blocked;
}

// The task detail is keyed by generation, task and dispatch. Pin the actual
// ticket across refreshes so an arriving request never inherits a decision.
export function useFleetTickets(approvals: OrchestrationApproval[]) {
  const access = usePrivateAccess();
  const visible = approvals.filter((item) => access || !privatePreview(item));
  const [selected, setSelected] = useState<string>();
  const open = visible.filter((item) => item.state === "open");
  const choices = open.length ? open : visible.slice(0, 1);
  const index = Math.max(0, choices.findIndex((item) => item.id === selected));
  const approval = choices[index];
  useEffect(() => { setSelected(approval?.id); }, [approval?.id]);
  return { approval, index, total: choices.length, select: (next: number) => setSelected(choices[next]?.id) };
}

export function FleetApproval({ approval, branch, busy, decide, readOnly = false }: {
  approval: OrchestrationApproval;
  branch: string;
  busy: string | null;
  readOnly?: boolean;
  decide: (decision: "allow" | "deny") => Promise<void>;
}) {
  const t = useT();
  const windowLabel = useOrchestrationStore((s) => s.windowLabel);
  const connected = useOrchestrationStore((s) => s.connected);
  const transferOwner = useOrchestrationStore((s) => s.transferApprovalOwner);
  const access = usePrivateAccess();
  const owner = windowLabel === approval.ownerLabel;
  const elapsed = useDeadline(approval.expiresAtMs);
  const open = approval.state === "open";
  const expired = approval.state === "expired" || (open && elapsed);
  const preview = approval.preview;
  const sqlite = preview?.scope === "sqlite.table.metadata.once";
  const receipts = useOrchestrationStore((s) => s.capabilities.includes("sqlite.ownerReceipt"));
  const localReceipt = sqlite && preview?.receiptVersion === 1 && receipts && !readOnly;
  const mainOnly = privatePreview(approval);
  const valid = !!approval.previewHash && !!preview && typeof preview.summary === "string" &&
    !!preview.summary.trim() && preview.target === approval.targetId && preview.branch === branch;
  if (mainOnly && !access) return null;
  return (
    <section data-testid="fleet-approval-card"
      className="space-y-3 overflow-hidden rounded border border-[var(--taomni-warning-border)] bg-[var(--taomni-panel-bg)] text-xs">
      <div className="flex flex-wrap items-center justify-between gap-2 bg-[var(--taomni-warning-bg)] px-4 py-2.5 text-[var(--taomni-warning-text)]">
        <span className="inline-flex items-center gap-1.5 font-semibold">
          <ShieldAlert className="size-4" />
          {t(open && !expired ? "orchestration.approvalTitle" : "orchestration.badgeApprove")}
        </span>
        {approval.personOnly && <span>{t("orchestration.approvalPersonOnly")}</span>}
      </div>
      <dl className="grid gap-2 px-4 min-[900px]:grid-cols-3">
        {[
          [t("orchestration.approvalTarget"), approval.targetId],
          [t("orchestration.approvalBranch"), branch],
          [t("orchestration.approvalOwner"), approval.ownerLabel],
        ].map(([key, value]) => (
          <div key={key}>
            <dt className="text-ui-small text-[var(--taomni-text-muted)]">{key}</dt>
            <dd className="break-all font-mono">{value}</dd>
          </div>
        ))}
      </dl>
      <div className="space-y-2 px-4 pb-3" data-testid="fleet-approval-impact">
        {valid ? <>
          <p className="font-medium break-all">{String(preview.summary)}</p>
          {mainOnly && !sqlite && <p>{t("orchestration.documentReview")}</p>}
          {sqlite && <p>{t("orchestration.approvalSqliteMetadataOnce")}</p>}
          {preview.scope === "file.edit.once" && <p>{t("orchestration.approvalScope")}</p>}
        </> : <p>{t("orchestration.noPreview")}</p>}
        <div className="flex flex-wrap items-center justify-between gap-2 text-[var(--taomni-text-muted)]">
          <span className="break-all">{t("orchestration.previewId")} {approval.id} · v{approval.revision}</span>
          {approval.expiresAtMs != null && <time>{t("orchestration.expires")} {new Date(approval.expiresAtMs).toLocaleString()}</time>}
        </div>
        {expired ? <p role="status">{t("orchestration.expired")}</p> : open ? <>
          {!owner && (
            <div className="flex flex-wrap items-center justify-between gap-2">
              <p role="status">{t("orchestration.ownerOnly", { label: approval.ownerLabel })}</p>
              {!mainOnly && <Button
                data-testid="fleet-approval-transfer"
                disabled={readOnly || !connected || busy !== null}
                onClick={() => {
                  const current = useOrchestrationStore.getState();
                  if (!readOnly && current.connected && current.runs.some((run) => run.id === approval.runId && run.state !== "frozen")) void transferOwner(approval.id);
                }}
                className="px-2 py-0.5 text-ui-small"
              >
                {t("orchestration.approvalTransferHere")}
              </Button>}
            </div>
          )}
          <div className="flex flex-wrap justify-end gap-2">
            <Button variant="danger" data-testid="fleet-approval-deny" busy={busy === "deny"}
              disabled={readOnly || busy !== null || !owner} onClick={() => { if (!readOnly) void decide("deny"); }}>
              {t("orchestration.approvalDeny")}
            </Button>
            <Button variant="primary" data-testid="fleet-approval-allow" busy={busy === "allow"}
              disabled={readOnly || busy !== null || !owner || !valid} onClick={() => { if (!readOnly) void decide("allow"); }}>
              {t("orchestration.approvalAllowOnce")}
            </Button>
          </div>
        </> : <div role="status">
          <span data-testid="fleet-approval-status" className="inline-flex items-center gap-1.5 font-medium">
            <CheckCircle2 className="size-3.5" />
            {t(localReceipt && approval.decision === "withdrawn" ? "orchestration.sqliteWithdrawDecision"
              : localReceipt && approval.state === "allowed" ? "orchestration.sqliteOriginalDecision"
              : approval.state === "allowed" ? "orchestration.approvalAllowed" : "orchestration.approvalDenied")}
          </span>
          {approval.state === "allowed" && <p>{t(localReceipt ? "orchestration.sqliteDecision" : "orchestration.noReceipt")}</p>}
        </div>}
      </div>
    </section>
  );
}
