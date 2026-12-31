import { useState, type ComponentProps } from "react";
import { useT } from "../../lib/i18n";
import { comparisonRun, type ComparisonRun } from "../../lib/orchestration/historyComparison";
import type { OrchestrationRun } from "../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { FleetHistoryCompare } from "./FleetHistoryCompare";
import { FleetHistorySources } from "./FleetHistorySources";

type Props = ComponentProps<typeof FleetHistoryCompare>;

// Core holds one active cross-run review. Switching mode unmounts the old
// panel and withdraws that exact context before a new one can be created.
function Modes({ original, subscription, project, first, runs }: {
  original: Props; subscription: string; project: string; first: ComparisonRun; runs: OrchestrationRun[];
}) {
  const t = useT();
  const [mixed, setMixed] = useState(false);
  return <>
    <Button data-testid="fleet-sources-toggle" aria-pressed={mixed} onClick={() => setMixed(!mixed)}>
      {t("orchestration.sourcesToggle")}
    </Button>
    {mixed ? <FleetHistorySources generation={original.generation} epoch={original.epoch} anchor={original.anchor}
      subscription={subscription} project={project} first={first} runs={runs} /> : <FleetHistoryCompare {...original} />}
  </>;
}

export function FleetHistoryModes(props: Props) {
  const runs = fleet((s) => s.runs);
  const subscription = fleet((s) => s.subscriptionId);
  const permit = fleet((s) => s.connected && s.windowLabel === "main" && s.generation === props.generation
    && s.capabilities.includes("run.tools") && s.capabilities.includes("history.sources"));
  const unlocked = vault((s) => s.securityEpoch === props.epoch && s.state !== "locked"
    && !s.requiresUnlock && !s.transitionPending);
  const anchors = runs.filter((entry) => entry.id === props.runId);
  const primary = anchors.length === 1 ? anchors[0] : undefined;
  const first = primary && comparisonRun(primary);
  if (!subscription || !permit || !unlocked || !first || !primary) return <FleetHistoryCompare {...props} />;
  const key = JSON.stringify([props.generation, subscription, props.epoch, primary.projectId, first, props.anchor]);
  return <Modes key={key} original={props} project={primary.projectId} first={first} subscription={subscription} runs={runs} />;
}
