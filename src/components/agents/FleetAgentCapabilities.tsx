import { useEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { orchestrationRequest } from "../../lib/orchestration/ipc";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { Button } from "../ui/Button";

type Level = "supported" | "unsupported" | "unverified";
interface Agent {
  id: string;
  name: string;
  tier: string;
  transport: string;
  support: Level;
  executionBoundary?: "managed_prerequisites" | "local_inspection" | "not_dispatchable";
}
interface Probe {
  platform: string;
  processTreeControl: Level;
  filesystemSandbox: Level;
  networkIsolation: Level;
  evidenceVersion: string;
}

export function FleetAgentCapabilities({ selected }: { selected: string }) {
  const t = useT();
  const { generation, connected } = useOrchestrationStore();
  const [busy, setBusy] = useState(false);
  const [open, setOpen] = useState(false);
  const [agents, setAgents] = useState<Agent[]>([]);
  const [probe, setProbe] = useState<Probe>();
  const [error, setError] = useState("");
  const version = useRef(0);
  useEffect(() => {
    // Results and busy state belong to one live profile generation.
    version.current++;
    setBusy(false);
    setOpen(false);
    setAgents([]);
    setProbe(undefined);
    setError("");
    return () => { version.current++; };
  }, [generation, connected]);
  const level = (value: Level) => value === "supported" ? t("orchestration.supported")
    : value === "unsupported" ? t("orchestration.unsupported") : t("orchestration.unverified");
  // Never turn a protocol-support flag, including an old Core's response,
  // into a claim that this host can start an external provider.
  const execution = (agent: Agent) => {
    if (agent.executionBoundary === "local_inspection" || (!agent.executionBoundary && agent.transport === "builtin")) {
      return t("orchestration.inspectOnly");
    }
    if (agent.executionBoundary === "managed_prerequisites" || (!agent.executionBoundary && agent.support === "supported")) {
      return t("orchestration.managedPrerequisites");
    }
    return t("orchestration.notDispatchable");
  };
  const load = async () => {
    if (!connected || busy) return;
    if (open) { setOpen(false); return; }
    const ticket = ++version.current;
    setBusy(true);
    setError("");
    try {
      const [catalog, isolation] = await Promise.all([
        orchestrationRequest<{ agents: Agent[] }>("agent.catalog"),
        orchestrationRequest<{ probe: Probe }>("platform.probe"),
      ]);
      const current = useOrchestrationStore.getState();
      if (version.current !== ticket || !current.connected || current.generation !== generation) return;
      const rows = catalog.ok ? catalog.result?.agents : null;
      const host = isolation.ok ? isolation.result?.probe : undefined;
      setAgents(Array.isArray(rows) ? rows : []);
      setProbe(host);
      if (!Array.isArray(rows) || !host) setError(t("orchestration.probeFailed"));
      setOpen(true);
    } catch {
      if (version.current === ticket) setError(t("orchestration.probeFailed"));
    } finally {
      if (version.current === ticket) setBusy(false);
    }
  };

  return <div>
    <Button variant="link" data-testid="fleet-catalog-check" busy={busy}
      disabled={!connected} aria-expanded={open} onClick={() => void load()}>
      {t(open ? "orchestration.hideCatalog" : "orchestration.checkCatalog")}
    </Button>
    {error && <p role="alert">{error}</p>}
    {open && <div data-testid="fleet-catalog" className="space-y-2">
      <p className="text-[var(--taomni-text-muted)]">{t("orchestration.catalogNote")}</p>
      {probe && <dl className="grid grid-cols-[1fr_auto] gap-x-3 gap-y-1">
        <dt>{probe.platform}</dt><dd>{probe.evidenceVersion}</dd>
        <dt>{t("orchestration.processTree")}</dt><dd>{level(probe.processTreeControl)}</dd>
        <dt>{t("orchestration.sandbox")}</dt><dd>{level(probe.filesystemSandbox)}</dd>
        <dt>{t("orchestration.networkIsolation")}</dt><dd>{level(probe.networkIsolation)}</dd>
      </dl>}
      {agents.length > 0 && <ul tabIndex={0} aria-label={t("orchestration.checkCatalog")}
        className="max-h-40 overflow-y-auto rounded border border-[var(--taomni-card-border)]">
        {agents.map((agent) => <li key={agent.id} aria-current={agent.name === selected || undefined}
          className="flex flex-wrap justify-between gap-1 px-2 py-1 aria-[current=true]:bg-[var(--taomni-selected)]">
          <span>{agent.name}</span>
          <span>{agent.tier} · {agent.transport} · {execution(agent)}</span>
        </li>)}
      </ul>}
    </div>}
  </div>;
}
