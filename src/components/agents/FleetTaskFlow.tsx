import { useT } from "../../lib/i18n";
import type { OrchestrationRun, OrchestrationTask } from "../../lib/orchestration/ipc";
import { blockingGates, flowNext, type TaskFlow } from "../../lib/orchestration/taskFlow";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { visibleTaskFlows } from "../../stores/taskFlowOwner";

interface TaskProps {
  task: OrchestrationTask;
  run?: OrchestrationRun;
}

export function TaskFlowSummary({ task, run, flow }: TaskProps & { flow: TaskFlow }) {
  const t = useT();
  const gates = blockingGates(flow);
  const blocked = run?.state === "active" && ["pending", "blocked_dependency", "ready"].includes(task.state);
  return (
    <div data-testid={`fleet-flow-summary-${task.id}`}
      className="mt-1 space-y-1 break-words text-ui-small text-[var(--taomni-text-muted)]">
      <div className="flex flex-wrap gap-x-2 tabular-nums">
        <span>{t("orchestration.flowDownstream")} {flow.blockedDownstream}</span>
        {flow.waitingOn > 0 && <span>{t("orchestration.flowWaiting")} {flow.waitingOn}</span>}
        {blocked && gates > 0 && <span className="text-[var(--taomni-warning-text)]">
          {t("orchestration.flowBlocking")} {gates}
        </span>}
      </div>
      <p>{t(flowNext(task, run, flow))}</p>
    </div>
  );
}

function Counts({ id, entries }: { id: string; entries: [string, number][] }) {
  return (
    <dl data-testid={id} className="space-y-1">
      {entries.map(([label, value]) => (
        <div key={label} className="flex flex-wrap justify-between gap-x-2">
          <dt>{label}</dt>
          <dd className="font-medium tabular-nums">{value}</dd>
        </div>
      ))}
    </dl>
  );
}

export function FleetTaskFlow({ task, run }: TaskProps) {
  const t = useT();
  const flows = useOrchestrationStore(visibleTaskFlows);
  if (!flows) return null;
  const flow = flows.get(task.id);
  if (!flow) return <p data-testid="fleet-flow-unavailable">{t("orchestration.flowUnavailable")}</p>;
  const { gates } = flow;
  const heading = t("orchestration.flowHeading");
  return (
    <section data-testid="fleet-task-flow" aria-label={heading}
      className="space-y-2 border-y border-[var(--taomni-card-border)] py-3">
      <h4 className="font-semibold">{heading}</h4>
      <p data-testid="fleet-flow-next" aria-live="polite" aria-atomic="true">
        <strong>{t("orchestration.flowNext")}</strong> {t(flowNext(task, run, flow))}
      </p>
      <Counts id="fleet-flow-dependencies" entries={[
        [t("orchestration.flowDownstream"), flow.blockedDownstream],
        [t("orchestration.flowWaiting"), flow.waitingOn],
        [t("orchestration.flowFailed"), flow.failedDependencies],
      ]} />
      <p className="text-[var(--taomni-text-muted)]">{t("orchestration.flowScope")}</p>
      <Counts id="fleet-flow-gates" entries={[
        [t("orchestration.flowOpen"), gates.open],
        [t("orchestration.flowDenied"), gates.denied],
        [t("orchestration.flowExpired"), gates.expired],
        [t("orchestration.flowApproved"), gates.approved],
      ]} />
      <p className="text-[var(--taomni-text-muted)]">{t("orchestration.flowLimits")}</p>
    </section>
  );
}
