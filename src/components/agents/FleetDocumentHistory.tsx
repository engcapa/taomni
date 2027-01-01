import { invoke } from "@tauri-apps/api/core";
import { useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import { useDocumentHistoryAccess, type DocumentTarget as Target } from "./useDocumentHistoryAccess";
import { Button } from "../ui/Button";

const states = {
  ready: "orchestration.undoReady",
  staged: "orchestration.undoStaged",
  published_unrecorded: "orchestration.undoUnrecorded",
  restored: "orchestration.undoRestored",
  unknown: "orchestration.undoUnknown",
} as const;

type Row = { id: string; review?: string | null; state: keyof typeof states; path: string; createdAtMs: number };
type Report = Target & { items: Row[]; more: boolean; readOnly: boolean };

function matches(reply: Report, target: Target) {
  const seen = new Set<string>();
  const tokens = new Set<string>();
  let previous: Row | undefined;
  return reply?.generation === target.generation && reply.taskId === target.taskId
    && reply.readOnly === true && typeof reply.more === "boolean"
    && Array.isArray(reply.items) && reply.items.length <= 10 && (!reply.more || reply.items.length === 10)
    && reply.items.every((item) => {
      if (!item || typeof item.id !== "string" || !/^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/.test(item.id) || seen.has(item.id)) return false;
      if (item.review != null && (typeof item.review !== "string" || !/^[a-f0-9]{64}$/.test(item.review)
        || !["staged", "published_unrecorded"].includes(item.state))) return false;
      if (previous && (item.createdAtMs > previous.createdAtMs
        || (item.createdAtMs === previous.createdAtMs && item.id < previous.id))) return false;
      if (item.review) {
        if (tokens.has(item.review)) return false;
        tokens.add(item.review);
      }
      previous = item;
      seen.add(item.id);
      return typeof item.state === "string" && Object.hasOwn(states, item.state)
        && Number.isSafeInteger(item.createdAtMs) && item.createdAtMs >= 0 && item.createdAtMs <= 8_640_000_000_000_000
        && typeof item.path === "string" && item.path.length <= 4096 && !/[\\\x00-\x1f\x7f-\x9f\u061c\u200b-\u200f\u2028-\u202e\u2066-\u2069\ufeff]/.test(item.path)
        && !/^[a-z]:/i.test(item.path) && item.path.split("/").every((part) => part && part !== "." && part !== "..");
    });
}

export function FleetDocumentHistory(target: Target) {
  const access = useDocumentHistoryAccess(target);
  if (!access) return null;
  return <Review key={JSON.stringify([access.owner, access.revision])}
    target={target} signal={access.controller.signal} editable={access.editable} />;
}

interface ReviewProps {
  target: Target;
  signal: AbortSignal;
  editable: boolean;
}

function Review({ target, signal, editable }: ReviewProps) {
  const t = useT();
  const [report, setReport] = useState<Report>();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const [repairing, setRepairing] = useState("");
  const [outcome, setOutcome] = useState<"ready" | "restored" | "unknown">();
  const opener = useRef<HTMLButtonElement>(null);
  const pending = useRef(false);
  const [decisionsOnly, setDecisionsOnly] = useState(false);
  const decisions = editable ? report?.items.filter((row) => row.review) ?? [] : [];
  const visible = decisionsOnly ? decisions : report?.items ?? [];

  // The triggering row disappears on submission. Restore focus in the same
  // commit as the receipt, unless the user already focused another control.
  useLayoutEffect(() => {
    const button = opener.current;
    if (outcome && !report && !repairing && !busy && button?.isConnected
      && button.ownerDocument.activeElement === button.ownerDocument.body) {
      button.focus({ preventScroll: true });
    }
  }, [outcome, report, repairing, busy]);

  async function toggle() {
    if (pending.current || signal.aborted) return;
    setDecisionsOnly(false);
    setOutcome(undefined);
    if (report) {
      setReport(undefined);
      return;
    }
    pending.current = true;
    setBusy(true);
    setFailed(false);
    try {
      const result = await invoke<Report>("orchestration_document_history", { ...target });
      if (signal.aborted) return;
      if (matches(result, target)) setReport(result);
      else setFailed(true);
    } catch {
      if (!signal.aborted) setFailed(true);
    } finally {
      pending.current = false;
      if (!signal.aborted) setBusy(false);
    }
  }

  async function recover(row: Row) {
    if (pending.current || signal.aborted || !row.review || !decisions.includes(row)) return;
    const staged = row.state === "staged";
    pending.current = true;
    let submitted = false;
    try {
      const confirmed = await confirmAppDialog({
        title: t(staged ? "orchestration.undoCancelStage" : "orchestration.undoRecord"),
        message: t(staged ? "orchestration.undoCancelStageHint" : "orchestration.undoRecordHint", {
          path: row.path, time: new Date(row.createdAtMs).toISOString(),
        }),
        confirmLabel: t(staged ? "orchestration.undoCancelStage" : "orchestration.undoRecord"),
        danger: staged,
        signal,
      });
      if (!confirmed || signal.aborted) return;
      setRepairing(row.id);
      submitted = true;
      const reply = await invoke<Target & { id: string; previous: string; state: string }>(
        "orchestration_document_recover",
        { decision: { ...target, id: row.id, review: row.review, state: row.state, confirmed } },
      );
      if (signal.aborted) return;
      const expected = staged ? "ready" : "restored";
      setOutcome(reply?.generation === target.generation && reply.taskId === target.taskId
        && reply.id === row.id && reply.previous === row.state && reply.state === expected ? expected : "unknown");
    } catch {
      if (!signal.aborted) setOutcome("unknown");
    } finally {
      pending.current = false;
      if (!signal.aborted) {
        setRepairing("");
        if (submitted) setReport(undefined);
      }
    }
  }

  return <section className="space-y-2 text-xs">
    <Button ref={opener} data-testid="fleet-document-history" busy={busy} disabled={!!repairing} aria-expanded={!!report} onClick={() => void toggle()}>
      {t(report ? "orchestration.undoHide" : "orchestration.undoShow")}
    </Button>
    {outcome && <p data-testid="fleet-document-outcome" role={outcome === "unknown" ? "alert" : "status"}>{t(outcome === "unknown"
      ? "orchestration.undoRecoveryUnknown" : outcome === "ready"
        ? "orchestration.undoCancelledStage" : "orchestration.undoRecorded")}</p>}
    {failed && <p role="alert">{t("orchestration.undoHistoryError")}</p>}
    {report && <div data-testid="fleet-document-report" className="space-y-2">
      <p role="status">{t(report.items.length ? "orchestration.undoHistoryHint" : "orchestration.undoEmpty")}</p>
      {decisions.length > 0 && decisions.length !== report.items.length &&
        <Button variant="link" data-testid="fleet-document-decisions" aria-pressed={decisionsOnly}
          disabled={!!repairing} onClick={() => setDecisionsOnly((value) => !value)}>
          {t(decisionsOnly ? "orchestration.undoAllRecords" : "orchestration.undoDecisions", {
            count: decisionsOnly ? report.items.length : decisions.length,
          })}
        </Button>}
      <ul className="space-y-2">
        {visible.map((row) => <li className="break-all" key={row.id}>
          <div className="font-medium"><bdi>{row.path}</bdi> · {new Date(row.createdAtMs).toISOString()}</div>
          <p className="break-normal">{t(states[row.state])}</p>
          {editable && row.review && <Button data-testid={row.state === "staged" ? "fleet-undo-cancel-stage" : "fleet-undo-record"}
            busy={repairing === row.id} disabled={!!repairing} onClick={() => void recover(row)}>
            {t(row.state === "staged" ? "orchestration.undoCancelStage" : "orchestration.undoRecord")}
          </Button>}
        </li>)}
      </ul>
      {report.more && <p>{t("orchestration.undoMore")}</p>}
    </div>}
  </section>;
}
