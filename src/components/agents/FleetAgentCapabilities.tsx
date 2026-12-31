import { useEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { orchestrationRequest } from "../../lib/orchestration/ipc";
import { validIsolation, type IsolationReport } from "../../lib/orchestration/isolationReport";
import { useVaultStore } from "../../stores/vaultStore";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { Button } from "../ui/Button";
import { FleetClineProbe } from "./FleetClineProbe";

type Level = "supported" | "unsupported" | "unverified";
interface Agent {
  id: string;
  name: string;
  tier: string;
  transport: string;
  support: Level;
  executionBoundary?: "managed_prerequisites" | "local_inspection" | "not_dispatchable";
}
export function FleetAgentCapabilities({ selected }: { selected: string }) {
  const t = useT();
  const { generation, connected, windowLabel, subscriptionId } = useOrchestrationStore();
  const epoch = useVaultStore((s) => s.securityEpoch);
  const locked = useVaultStore((s) => s.requiresUnlock || s.transitionPending || s.state === "locked");
  const [busy, setBusy] = useState(false);
  const [open, setOpen] = useState(false);
  const [agents, setAgents] = useState<Agent[]>([]);
  const [report, setReport] = useState<IsolationReport>();
  const probe = report?.probe;
  const helper = report?.helper;
  const apple = helper?.kind === "macos.app-sandbox.v1";
  const [error, setError] = useState("");
  const version = useRef(0);
  useEffect(() => {
    // Results and busy state belong to one live profile generation.
    version.current++;
    setBusy(false);
    setOpen(false);
    setAgents([]);
    setReport(undefined);
    setError("");
    return () => { version.current++; };
  }, [generation, connected, windowLabel, subscriptionId, epoch, locked]);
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
    if (!connected || busy || locked) return;
    if (open) { setOpen(false); return; }
    const ticket = ++version.current;
    const live = () => {
      const state = useOrchestrationStore.getState();
      const vault = useVaultStore.getState();
      return version.current === ticket && state.connected && state.generation === generation
        && state.windowLabel === windowLabel && state.subscriptionId === subscriptionId
        && !vault.requiresUnlock && !vault.transitionPending
        && vault.state !== "locked" && vault.securityEpoch === epoch;
    };
    setAgents([]);
    setReport(undefined);
    setBusy(true);
    setError("");
    try {
      const [catalog, isolation] = await Promise.all([
        orchestrationRequest<{ agents: Agent[] }>("agent.catalog"),
        orchestrationRequest<IsolationReport>("platform.probe"),
      ]);
      if (!live()) return;
      const rows = catalog.ok ? catalog.result?.agents : null;
      const host = isolation.ok && validIsolation(isolation.result) ? isolation.result : undefined;
      setAgents(Array.isArray(rows) ? rows : []);
      setReport(host);
      if (!Array.isArray(rows) || !host) setError(t("orchestration.probeFailed"));
      setOpen(true);
    } catch {
      if (live()) setError(t("orchestration.probeFailed"));
    } finally {
      if (version.current === ticket) setBusy(false);
    }
  };

  return <div>
    <Button variant="link" data-testid="fleet-catalog-check" busy={busy}
      disabled={!connected || locked} aria-expanded={open} onClick={() => void load()}>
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
      {helper && <section data-testid="fleet-container-check" role="status"
        className="space-y-1 break-words rounded border border-[var(--taomni-card-border)] p-2">
        <p className="font-medium">{t(apple
          ? helper.complete ? "orchestration.macHelperComplete" : "orchestration.macHelperIncomplete"
          : helper.complete ? "orchestration.lpacComplete" : "orchestration.lpacIncomplete")}</p>
        <p>{t(apple ? "orchestration.macHelperLimit" : "orchestration.lpacLimit")}</p>
        <dl className="grid grid-cols-[1fr_auto] gap-x-2">
          {([
            apple ? ["orchestration.macHelperProcess", helper.sandbox && helper.processGroup]
              : ["orchestration.lpacProcess", helper.job && helper.restrictedToken],
            ["orchestration.lpacFiles", helper.allowedRead && helper.deniedRead && helper.deniedWrite],
            ["orchestration.lpacNetwork", helper.deniedLoopback],
            [apple ? "orchestration.macHelperCleanup" : "orchestration.lpacCleanup", helper.cleaned],
          ] satisfies Array<[string, boolean]>).map(([label, ok]) => <div key={label} className="contents">
            <dt>{t(label)}</dt><dd>{t(ok ? "orchestration.lpacVerified" : "orchestration.unverified")}</dd>
          </div>)}
        </dl>
      </section>}
      {probe?.platform === "linux-x86_64" && agents.some((agent) => agent.id === "cline"
        && agent.transport === "pty" && agent.executionBoundary === "not_dispatchable") &&
        <FleetClineProbe key={selected} isolated={probe.filesystemSandbox === "supported"
          && probe.networkIsolation === "supported"} />}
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
