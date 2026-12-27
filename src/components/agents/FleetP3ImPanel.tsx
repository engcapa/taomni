import { useCallback, useEffect, useRef, useState } from "react";
import { Save } from "lucide-react";
import { useT } from "../../lib/i18n";
import { orchestrationRequest, type P3ImPolicy } from "../../lib/orchestration/ipc";
import { Button } from "../ui/Button";
import { useOrchestrationStore } from "../../stores/orchestrationStore";

interface FleetP3ImPanelProps {
  connected: boolean;
}

const INPUT_CLASS =
  "w-full rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] px-2 py-1 text-xs text-[var(--taomni-text)] focus:outline-none";

function splitCsv(raw: string): string[] {
  return raw.split(",").map((s) => s.trim()).filter(Boolean);
}

function parseTemplateRepos(raw: string): Record<string, string> {
  const out: Record<string, string> = {};
  for (const part of raw.split(",")) {
    const idx = part.indexOf("=");
    if (idx <= 0) continue;
    const k = part.slice(0, idx).trim();
    const v = part.slice(idx + 1).trim();
    if (k && v) out[k] = v;
  }
  return out;
}

export function FleetP3ImPanel({ connected }: FleetP3ImPanelProps) {
  const t = useT();
  const generation = useOrchestrationStore((state) => state.generation);
  const current = useCallback(() => {
    const state = useOrchestrationStore.getState();
    return state.generation === generation && state.connected;
  }, [generation]);
  const [policies, setPolicies] = useState<P3ImPolicy[]>([]);
  const [policyId, setPolicyId] = useState("pol-feishu");
  const [platform, setPlatform] = useState("feishu");
  const [channels, setChannels] = useState("");
  const [senders, setSenders] = useState("");
  const [approvers, setApprovers] = useState("");
  const [templates, setTemplates] = useState("");
  const [templateRepos, setTemplateRepos] = useState("");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadRevision = useRef(0);
  const load = useCallback(async () => {
    const revision = ++loadRevision.current;
    const isLatest = () => current() && revision === loadRevision.current;
    if (!connected) { setPolicies([]); return; }
    try {
      const res = await orchestrationRequest<{ policies?: P3ImPolicy[] }>("im.policy_list");
      if (!isLatest()) return;
      if (!res.ok || !Array.isArray(res.result?.policies)) {
        setPolicies([]);
        setError(res.error?.messageKey ?? t("orchestration.readFailure"));
        return;
      }
      setPolicies(res.result.policies);
      setError(null);
    } catch {
      if (isLatest()) { setPolicies([]); setError(t("orchestration.readFailure")); }
    }
  }, [connected, current, t]);

  useEffect(() => {
    setPolicies([]);
    void load();
    return () => { loadRevision.current += 1; };
  }, [load]);

  const canSave = connected && !saving && !!policyId.trim() && !!platform.trim();

  const handleSave = async () => {
    if (!canSave) return;
    setSaving(true);
    setError(null);
    try {
      const res = await orchestrationRequest("im.policy_set", {
        id: policyId.trim(),
        platform: platform.trim(),
        allowedChannels: splitCsv(channels),
        allowedSenders: splitCsv(senders),
        approvalSenders: splitCsv(approvers),
        allowedTemplates: splitCsv(templates),
        templateRepos: parseTemplateRepos(templateRepos),
        forwardBodyAndAttachments: false,
        enabled: true,
      });
      if (!current()) return;
      if (!res.ok) {
        setError(res.error?.messageKey ?? "orch.error.invalidImPolicy");
        return;
      }
      await load();
    } catch {
      if (current()) setError(t("orchestration.readFailure"));
    } finally {
      setSaving(false);
    }
  };

  return (
    <div
      data-testid="fleet-p3-im-panel"
      className="rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-panel-bg)] p-2.5 space-y-2 text-xs"
    >
      <div className="flex justify-end">
        <Button data-testid="fleet-p3-im-refresh" disabled={!connected || saving}
          onClick={() => void load()}>{t("orchestration.refresh")}</Button>
      </div>
      <div className="grid grid-cols-2 gap-1.5">
        <input
          aria-label={t("orchestration.p3ImPolicyId")}
          data-testid="fleet-p3-im-policy-id"
          value={policyId}
          onChange={(e) => setPolicyId(e.target.value)}
          placeholder={t("orchestration.p3ImPolicyId")}
          className={INPUT_CLASS}
        />
        <input
          aria-label={t("orchestration.p3ImPlatform")}
          data-testid="fleet-p3-im-platform"
          value={platform}
          onChange={(e) => setPlatform(e.target.value)}
          placeholder={t("orchestration.p3ImPlatform")}
          className={INPUT_CLASS}
        />
        <input
          aria-label={t("orchestration.p3ImChannels")}
          data-testid="fleet-p3-im-channels"
          value={channels}
          onChange={(e) => setChannels(e.target.value)}
          placeholder={t("orchestration.p3ImChannels")}
          className={INPUT_CLASS}
        />
        <input
          aria-label={t("orchestration.p3ImSenders")}
          data-testid="fleet-p3-im-senders"
          value={senders}
          onChange={(e) => setSenders(e.target.value)}
          placeholder={t("orchestration.p3ImSenders")}
          className={INPUT_CLASS}
        />
        <input
          aria-label={t("orchestration.p3ImApprovers")}
          data-testid="fleet-p3-im-approvers"
          value={approvers}
          onChange={(e) => setApprovers(e.target.value)}
          placeholder={t("orchestration.p3ImApprovers")}
          className={INPUT_CLASS}
        />
        <input
          aria-label={t("orchestration.p3ImTemplates")}
          data-testid="fleet-p3-im-templates"
          value={templates}
          onChange={(e) => setTemplates(e.target.value)}
          placeholder={t("orchestration.p3ImTemplates")}
          className={INPUT_CLASS}
        />
      </div>
      <input
        aria-label={t("orchestration.p3ImTemplateRepos")}
        data-testid="fleet-p3-im-template-repos"
        value={templateRepos}
        onChange={(e) => setTemplateRepos(e.target.value)}
        placeholder={t("orchestration.p3ImTemplateRepos")}
        className={INPUT_CLASS}
      />
      <div className="flex items-center justify-between gap-2">
        {error ? (
          <span role="alert" className="text-[var(--taomni-danger)]">{error}</span>
        ) : (
          <span className="text-[var(--taomni-text-muted)]">
            {policies.length === 0 ? t("orchestration.p3ImEmpty") : `${policies.length}`}
          </span>
        )}
        <Button
          variant="primary"
          data-testid="fleet-p3-im-save"
          busy={saving}
          disabled={!canSave}
          onClick={() => void handleSave()}
        >
          <Save className="size-3.5" />
          {t("orchestration.p3ImSave")}
        </Button>
      </div>
      {policies.length > 0 && (
        <ul data-testid="fleet-p3-im-list" className="space-y-1">
          {policies.map((pol) => (
            <li
              key={pol.id}
              data-testid={`fleet-p3-im-item-${pol.id}`}
              className="rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] px-2 py-1 font-mono text-[var(--taomni-text)]"
            >
              {pol.id} ({pol.platform}) · {pol.allowedTemplates.join(", ") || "-"} ·{" "}
              {Object.entries(pol.templateRepos)
                .map(([k, v]) => `${k}=${v}`)
                .join(", ") || "-"}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
