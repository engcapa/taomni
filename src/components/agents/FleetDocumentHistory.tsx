import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

const states = {
  ready: "orchestration.undoReady",
  staged: "orchestration.undoStaged",
  published_unrecorded: "orchestration.undoUnrecorded",
  restored: "orchestration.undoRestored",
  unknown: "orchestration.undoUnknown",
} as const;

type Target = { generation: string; taskId: string };
type Row = { id: string; state: keyof typeof states; path: string; createdAtMs: number };
type Report = Target & { items: Row[]; more: boolean; readOnly: boolean };

function matches(reply: Report, target: Target) {
  const seen = new Set<string>();
  return reply?.generation === target.generation && reply.taskId === target.taskId
    && reply.readOnly === true && typeof reply.more === "boolean"
    && Array.isArray(reply.items) && reply.items.length <= 10 && (!reply.more || reply.items.length === 10)
    && reply.items.every((item) => {
      if (!item || typeof item.id !== "string" || !/^[a-f0-9-]{36}$/.test(item.id) || seen.has(item.id)) return false;
      seen.add(item.id);
      return typeof item.state === "string" && Object.hasOwn(states, item.state)
        && Number.isSafeInteger(item.createdAtMs) && item.createdAtMs >= 0 && item.createdAtMs <= 8_640_000_000_000_000
        && typeof item.path === "string" && item.path.length <= 4096 && !/[\\\x00-\x1f\x7f]/.test(item.path)
        && !/^[a-z]:/i.test(item.path) && item.path.split("/").every((part) => part && part !== "." && part !== "..");
    });
}

export function FleetDocumentHistory(target: Target) {
  const epoch = useVaultStore((s) => s.securityEpoch);
  const locked = useVaultStore((s) => s.state === "locked" || s.requiresUnlock || s.transitionPending);
  if (locked) return null;
  return <Review key={JSON.stringify([target.taskId, target.generation, epoch])} {...target} />;
}

function Review(target: Target) {
  const t = useT();
  const [report, setReport] = useState<Report>();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const pending = useRef(false);
  const active = useRef(false);
  useEffect(() => {
    active.current = true;
    return () => { active.current = false; };
  }, []);

  async function toggle() {
    if (pending.current) return;
    if (report) {
      setReport(undefined);
      return;
    }
    pending.current = true;
    setBusy(true);
    setFailed(false);
    try {
      const result = await invoke<Report>("orchestration_document_history", { ...target });
      if (!active.current) return;
      if (matches(result, target)) setReport(result);
      else setFailed(true);
    } catch {
      if (active.current) setFailed(true);
    } finally {
      pending.current = false;
      if (active.current) setBusy(false);
    }
  }

  return <section className="space-y-2 text-xs">
    <Button data-testid="fleet-document-history" busy={busy} aria-expanded={!!report} onClick={() => void toggle()}>
      {t(report ? "orchestration.undoHide" : "orchestration.undoShow")}
    </Button>
    {failed && <p role="alert">{t("orchestration.undoHistoryError")}</p>}
    {report && <div data-testid="fleet-document-report" className="space-y-2">
      <p role="status">{t(report.items.length ? "orchestration.undoHistoryHint" : "orchestration.undoEmpty")}</p>
      <ul className="space-y-2">
        {report.items.map((row) => <li className="break-all" key={row.id}>
          <div className="font-medium"><bdi>{row.path}</bdi> · {new Date(row.createdAtMs).toISOString()}</div>
          <p className="break-normal">{t(states[row.state])}</p>
        </li>)}
      </ul>
      {report.more && <p>{t("orchestration.undoMore")}</p>}
    </div>}
  </section>;
}
