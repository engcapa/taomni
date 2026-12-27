import { useCallback, useEffect, useRef, useState } from "react";
import { KeyRound, Trash2, X } from "lucide-react";
import { useT } from "../../lib/i18n";
import {
  orchestrationRequest,
  type P3ExternalMcpGrant,
  type P3ExternalMcpStatus,
} from "../../lib/orchestration/ipc";
import { Button } from "../ui/Button";
import { useOrchestrationStore } from "../../stores/orchestrationStore";

interface FleetP3McpPanelProps {
  connected: boolean;
}

const INPUT_CLASS =
  "w-full rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] px-2 py-1 text-xs text-[var(--taomni-text)] focus:outline-none";

function splitCsv(raw: string): string[] {
  return raw.split(",").map((s) => s.trim()).filter(Boolean);
}

export function FleetP3McpPanel({ connected }: FleetP3McpPanelProps) {
  const t = useT();
  const generation = useOrchestrationStore((state) => state.generation);
  const current = useCallback(() => {
    const state = useOrchestrationStore.getState();
    return state.generation === generation && state.connected;
  }, [generation]);
  const [status, setStatus] = useState<P3ExternalMcpStatus | null>(null);
  const [grants, setGrants] = useState<P3ExternalMcpGrant[]>([]);
  const [subject, setSubject] = useState("");
  const [mode, setMode] = useState<"read_only" | "supervised">("read_only");
  const [runIds, setRunIds] = useState("");
  const [projectRoots, setProjectRoots] = useState("");
  const [ttlHours, setTtlHours] = useState("24");
  const [tokenOnce, setTokenOnce] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [revokingId, setRevokingId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const loadRevision = useRef(0);
  const load = useCallback(async () => {
    const revision = ++loadRevision.current;
    const isLatest = () => current() && revision === loadRevision.current;
    if (!connected) { setStatus(null); setGrants([]); return; }
    try {
      const [stRes, listRes] = await Promise.all([
        orchestrationRequest<P3ExternalMcpStatus>("mcp.server_status"),
        orchestrationRequest<{ grants?: P3ExternalMcpGrant[] }>("mcp.grant_list"),
      ]);
      if (!isLatest()) return;
      if (!stRes.ok || !stRes.result || !listRes.ok || !Array.isArray(listRes.result?.grants)) {
        setStatus(null);
        setGrants([]);
        setError(stRes.error?.messageKey ?? listRes.error?.messageKey ?? t("orchestration.readFailure"));
        return;
      }
      setStatus(stRes.result);
      setGrants(listRes.result.grants);
      setError(null);
    } catch {
      if (isLatest()) { setStatus(null); setGrants([]); setError(t("orchestration.readFailure")); }
    }
  }, [connected, current, t]);

  useEffect(() => {
    setStatus(null);
    setGrants([]);
    void load();
    return () => { loadRevision.current += 1; };
  }, [load]);
  useEffect(() => { setTokenOnce(null); }, [generation, connected]);

  const parsedHours = Number(ttlHours);
  const parsedRuns = splitCsv(runIds);
  const parsedRoots = splitCsv(projectRoots);
  const canIssue =
    connected &&
    !saving &&
    status !== null &&
    !!subject.trim() &&
    (parsedRuns.length > 0 || parsedRoots.length > 0) &&
    Number.isFinite(parsedHours) &&
    parsedHours >= 1 &&
    parsedHours <= 168;

  const handleIssue = async () => {
    if (!canIssue) return;
    setSaving(true);
    setError(null);
    setTokenOnce(null);
    try {
      const res = await orchestrationRequest<{ token?: string }>("mcp.grant_create", {
        subject: subject.trim(),
        mode,
        resourceScope: {
          allowedRunIds: parsedRuns,
          allowedProjectRoots: parsedRoots,
        },
        ttlMs: Math.round(parsedHours * 3_600_000),
      });
      if (!current()) return;
      if (!res.ok) {
        setError(res.error?.messageKey ?? "orch.error.invalidMcpScope");
        return;
      }
      if (res.result?.token) {
        setTokenOnce(res.result.token);
      }
      setSubject("");
      setRunIds("");
      setProjectRoots("");
      await load();
    } catch {
      if (current()) setError(t("orchestration.readFailure"));
    } finally {
      setSaving(false);
    }
  };

  const handleRevoke = async (grantId: string) => {
    if (!connected) return;
    setRevokingId(grantId);
    setError(null);
    try {
      const res = await orchestrationRequest("mcp.grant_revoke", { grantId });
      if (!current()) return;
      if (!res.ok) {
        setError(res.error?.messageKey ?? "orch.error.mcpGrantNotFound");
        return;
      }
      await load();
    } catch {
      if (current()) setError(t("orchestration.readFailure"));
    } finally {
      setRevokingId(null);
    }
  };

  return (
    <div
      data-testid="fleet-p3-mcp-panel"
      className="rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-panel-bg)] p-2.5 space-y-2 text-xs"
    >
      <div className="flex justify-end">
        <Button data-testid="fleet-p3-mcp-refresh" disabled={!connected || saving || Boolean(revokingId)}
          onClick={() => void load()}>{t("orchestration.refresh")}</Button>
      </div>
      <div
        data-testid="fleet-p3-mcp-status"
        className="flex items-center justify-between text-[var(--taomni-text-muted)]"
      >
        <span>
          {status?.running && status.address
            ? t("orchestration.p3McpRunning", { address: status.address })
            : t(status ? "orchestration.p3McpStopped" : "orchestration.p3McpUnknown")}
        </span>
      </div>

      {tokenOnce && (
        <div
          data-testid="fleet-p3-mcp-token-once"
          className="rounded border border-[var(--taomni-accent)] bg-[var(--taomni-bg)] p-2 space-y-1"
        >
          <div className="flex items-center justify-between gap-2">
            <span className="font-medium text-[var(--taomni-text)]">
              {t("orchestration.p3McpTokenOnceTitle")}
            </span>
            <Button
              data-testid="fleet-p3-mcp-token-dismiss"
              onClick={() => setTokenOnce(null)}
            >
              <X className="size-3" />
              {t("orchestration.p3McpDismissToken")}
            </Button>
          </div>
          <code className="block break-all font-mono text-[var(--taomni-text)]">{tokenOnce}</code>
        </div>
      )}

      <div className="grid grid-cols-2 gap-1.5">
        <input
          aria-label={t("orchestration.p3McpSubject")}
          data-testid="fleet-p3-mcp-subject"
          value={subject}
          onChange={(e) => setSubject(e.target.value)}
          placeholder={t("orchestration.p3McpSubject")}
          className={INPUT_CLASS}
        />
        <select
          aria-label={t("orchestration.p3McpMode")}
          data-testid="fleet-p3-mcp-mode"
          value={mode}
          onChange={(e) => setMode(e.target.value as "read_only" | "supervised")}
          className={INPUT_CLASS}
        >
          <option value="read_only">{t("orchestration.p3McpModeReadOnly")}</option>
          <option value="supervised">{t("orchestration.p3McpModeSupervised")}</option>
        </select>
        <input
          aria-label={t("orchestration.p3McpRunIds")}
          data-testid="fleet-p3-mcp-run-ids"
          value={runIds}
          onChange={(e) => setRunIds(e.target.value)}
          placeholder={t("orchestration.p3McpRunIds")}
          className={INPUT_CLASS}
        />
        <input
          aria-label={t("orchestration.p3McpProjectRoots")}
          data-testid="fleet-p3-mcp-project-roots"
          value={projectRoots}
          onChange={(e) => setProjectRoots(e.target.value)}
          placeholder={t("orchestration.p3McpProjectRoots")}
          className={INPUT_CLASS}
        />
      </div>

      <div className="flex items-center justify-between gap-2">
        <input
          aria-label={t("orchestration.p3McpTtlHours")}
          data-testid="fleet-p3-mcp-ttl-hours"
          value={ttlHours}
          onChange={(e) => setTtlHours(e.target.value)}
          placeholder={t("orchestration.p3McpTtlHours")}
          className="w-32 rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] px-2 py-1 text-xs text-[var(--taomni-text)] focus:outline-none"
        />
        {error && <span role="alert" className="text-[var(--taomni-danger)]">{error}</span>}
        <Button
          variant="primary"
          data-testid="fleet-p3-mcp-issue"
          busy={saving}
          disabled={!canIssue}
          onClick={() => void handleIssue()}
        >
          <KeyRound className="size-3.5" />
          {t("orchestration.p3McpIssue")}
        </Button>
      </div>

      {grants.length === 0 ? (
        <div className="text-[var(--taomni-text-muted)]">{t("orchestration.p3McpEmpty")}</div>
      ) : (
        <ul data-testid="fleet-p3-mcp-list" className="space-y-1">
          {grants.map((g) => (
            <li
              key={g.grantId}
              data-testid={`fleet-p3-mcp-item-${g.grantId}`}
              className="flex items-center justify-between gap-2 rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] px-2 py-1"
            >
              <span className="truncate font-mono text-[var(--taomni-text)]">
                {g.subject} · {g.mode} · {g.grantId}
              </span>
              {g.active ? (
                <Button
                  variant="danger"
                  data-testid={`fleet-p3-mcp-revoke-${g.grantId}`}
                  busy={revokingId === g.grantId}
                  onClick={() => void handleRevoke(g.grantId)}
                >
                  <Trash2 className="size-3" />
                  {t("orchestration.p3McpRevoke")}
                </Button>
              ) : (
                <span className="text-[var(--taomni-text-muted)]">{t("orchestration.p3McpRevoked")}</span>
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
