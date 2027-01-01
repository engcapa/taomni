import { useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { orchestrationRequest } from "../../lib/orchestration/ipc";
import { isolationTargetOS, validIsolation, type IsolationReport } from "../../lib/orchestration/isolationReport";
import { useVaultStore } from "../../stores/vaultStore";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { Button } from "../ui/Button";
import { FleetClineProbe } from "./FleetClineProbe";
import { readCatalog, type CatalogEntry, type SupportLevel } from "../../lib/orchestration/agentCatalog";
import type { CatalogLead } from "../../lib/orchestration/catalogPlan";
import type { PtyPreset } from "../../lib/orchestration/ptyReview";
import { FleetCatalogList } from "./FleetCatalogList";

function catalogOwner() {
  const fleet = useOrchestrationStore.getState();
  const vault = useVaultStore.getState();
  return JSON.stringify([fleet.generation, fleet.connected, fleet.windowLabel, fleet.subscriptionId,
    fleet.newRunOpen, fleet.capabilities.includes("run.tools"),
    vault.state, vault.requiresUnlock, vault.transitionPending, vault.securityEpoch, document.hidden]);
}

interface Props {
  selected: string;
  programs?: readonly PtyPreset[];
  leads?: readonly CatalogLead[];
  held?: boolean;
}

export function FleetAgentCapabilities({ selected, programs, leads = [], held }: Props) {
  const t = useT();
  const { generation, connected, windowLabel, subscriptionId, capabilities } = useOrchestrationStore();
  const epoch = useVaultStore((s) => s.securityEpoch);
  const locked = useVaultStore((s) => s.requiresUnlock || s.transitionPending || s.state === "locked");
  const unlocked = useVaultStore((s) => s.state === "unlocked");
  const available = connected && !!generation && !!subscriptionId && capabilities.includes("run.tools") && !locked;
  const canPlan = available && unlocked && windowLabel === "main" && capabilities.includes("run.plan");
  const [busy, setBusy] = useState(false);
  const [open, setOpen] = useState(false);
  const [agents, setAgents] = useState<CatalogEntry[]>([]);
  const toggle = useRef<HTMLButtonElement>(null);
  const [report, setReport] = useState<IsolationReport>();
  const probe = report?.probe;
  const helper = report?.helper;
  const mounts = report?.mounts;
  const apple = helper?.kind === "macos.app-sandbox.v1";
  const [failed, setFailed] = useState(false);
  const version = useRef(0);
  const owner = useRef(0);
  const [revision, setRevision] = useState(0);
  const pending = useRef(false);
  useLayoutEffect(() => {
    // Reject an old response even if the previous owner returns in the
    // same render batch. The two read-only queries form a single view.
    let current = catalogOwner();
    const observe = () => {
      const next = catalogOwner();
      if (next === current) return;
      current = next;
      setRevision(++owner.current);
      pending.current = false;
      setBusy(false);
      close();
    };
    const stopFleet = useOrchestrationStore.subscribe(observe);
    const stopVault = useVaultStore.subscribe(observe);
    document.addEventListener("visibilitychange", observe);
    return () => {
      version.current++;
      stopFleet();
      stopVault();
      document.removeEventListener("visibilitychange", observe);
    };
  }, []);
  const level = (value: SupportLevel) => value === "supported" ? t("orchestration.supported")
    : value === "unsupported" ? t("orchestration.unsupported") : t("orchestration.unverified");
  const close = () => {
    version.current++;
    setOpen(false);
    setAgents([]);
    setFailed(false);
    setReport(undefined);
  };
  const load = async () => {
    if (revision !== owner.current || document.hidden || !available || busy || pending.current) return;
    if (open) { close(); return; }
    const ticket = ++version.current;
    pending.current = true;
    const live = () => {
      const state = useOrchestrationStore.getState();
      const vault = useVaultStore.getState();
      return revision === owner.current && !document.hidden && version.current === ticket && state.connected && state.generation === generation
        && state.windowLabel === windowLabel && state.subscriptionId === subscriptionId && state.capabilities.includes("run.tools")
        && !vault.requiresUnlock && !vault.transitionPending
        && vault.state !== "locked" && vault.securityEpoch === epoch;
    };
    setAgents([]);
    setReport(undefined);
    setBusy(true);
    setFailed(false);
    try {
      const catalogId = "agent-catalog-" + crypto.randomUUID();
      const probeId = "platform-probe-" + crypto.randomUUID();
      const [catalog, isolation] = await Promise.all([
        orchestrationRequest<{ agents: unknown }>("agent.catalog", {}, catalogId),
        orchestrationRequest<IsolationReport>("platform.probe", {}, probeId),
      ]);
      if (!live()) return;
      const rows = catalog?.ok === true && catalog.requestId === catalogId && catalog.error == null
        ? readCatalog(catalog.result?.agents) : undefined;
      const host = isolation?.ok === true && isolation.requestId === probeId && isolation.error == null
        && validIsolation(isolation.result) ? isolation.result : undefined;
      setAgents(rows ?? []);
      setReport(host);
      setOpen(true);
    } catch {
      if (live()) setFailed(true);
    } finally {
      if (version.current === ticket) {
        pending.current = false;
        setBusy(false);
      }
    }
  };

  return <div>
    <Button ref={toggle} variant="link" data-testid="fleet-catalog-check" busy={busy}
      disabled={!available} aria-expanded={open} onClick={() => void load()}>
      {t(open ? "orchestration.hideCatalog" : "orchestration.checkCatalog")}
    </Button>
    {failed && <p role="alert">{t("orchestration.probeFailed")}</p>}
    {open && <div data-testid="fleet-catalog" className="space-y-2">
      {(!agents.length || !report) && <p role="alert">
        {!agents.length && <span className="block">{t("orchestration.catalogInvalid")}</span>}
        {!report && <span className="block">{t("orchestration.catalogHostUnknown")}</span>}
      </p>}
      {generation.startsWith("browser-stub") && <p>{t("orchestration.catalogExample")}</p>}
      <p className="text-[var(--taomni-text-muted)]">{t("orchestration.catalogNote")}</p>
      {probe && <dl className="grid grid-cols-2 gap-x-3 gap-y-1 break-words">
        <dt>{t(isolationTargetOS(probe.platform) ? "orchestration.catalogBuildTarget" : "orchestration.catalogPlatform")}</dt>
        <dd>{probe.platform}</dd>
        <dt>{t("orchestration.catalogCheckVersion")}</dt><dd>{probe.evidenceVersion}</dd>
        <dt>{t("orchestration.processTree")}</dt><dd>{level(probe.processTreeControl)}</dd>
        <dt>{t("orchestration.sandbox")}</dt><dd>{level(probe.filesystemSandbox)}</dd>
        <dt>{t("orchestration.networkIsolation")}</dt><dd>{level(probe.networkIsolation)}</dd>
      </dl>}
      {mounts && <section data-testid="fleet-linux-mounts" role="status"
        className="space-y-1 break-words rounded border border-[var(--taomni-card-border)] p-2">
        <p className="font-medium">{t("orchestration.catalogLinuxMounts")}</p>
        <dl className="grid grid-cols-[1fr_auto] gap-x-2">
          {([
            ["orchestration.catalogLinuxWritable", mounts.worktree],
            ["orchestration.catalogLinuxHidden", mounts.hidden],
            ["orchestration.catalogLinuxReadOnly", mounts.readOnly],
            ["orchestration.catalogLinuxCleanup", mounts.cleaned],
          ] as const).map(([label, ok]) => <div key={label} className="contents">
            <dt>{t(label)}</dt><dd>{t(ok ? "orchestration.lpacVerified" : "orchestration.unverified")}</dd>
          </div>)}
        </dl>
        <p>{t("orchestration.catalogLinuxScope")}</p>
      </section>}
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
        && agent.transport === "pty" && agent.support === "unverified" && agent.declaredBoundary
        && agent.executionBoundary === "not_dispatchable") &&
        <FleetClineProbe key={selected} isolated={probe.filesystemSandbox === "supported"
          && probe.networkIsolation === "supported"} />}
      {agents.length > 0 && <FleetCatalogList agents={agents} selected={selected} held={held}
        programs={canPlan ? programs : undefined} leads={canPlan ? leads : []} onClose={() => {
        close();
        toggle.current?.focus();
      }} />}
    </div>}
  </div>;
}
