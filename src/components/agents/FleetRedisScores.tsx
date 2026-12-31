import { useState } from "react";
import { Button } from "../ui/Button";
import { useT } from "../../lib/i18n";
import { databaseStates, redisScoresAction, type PublicScoresTarget } from "../../lib/orchestration/databaseSession";
import { redisScores } from "../../lib/orchestration/redisScores";
import { CatalogReviewPanel } from "./CatalogControls";
import { endpoint } from "./FleetDatabaseTarget";
import { useCatalogSelection, useSelectionOwner, type SelectionProps } from "./useCatalogSelection";
import type { DisclosureTask } from "./useDisclosureOwner";

const ids = {
  panel: "fleet-redis-scores",
  list: "fleet-redis-scores-list",
  refresh: "fleet-redis-scores-refresh",
  review: "fleet-redis-scores-review",
  recipient: "fleet-redis-scores-recipient",
  role: "fleet-redis-scores-role",
  projection: "fleet-redis-scores-projection",
  start: "fleet-redis-scores-start",
  dismiss: "fleet-redis-scores-dismiss",
  cancel: "fleet-redis-scores-cancel",
  notice: "fleet-redis-scores-notice",
  history: "fleet-redis-scores-history",
} as const;

const labels = {
  title: "orchestration.redisScoresTitle",
  hint: "orchestration.redisScoresHint",
  list: "orchestration.redisScoresList",
  route: "orchestration.redisScoresRoute",
  release: "orchestration.redisScoresRelease",
  recipient: "orchestration.redisScoresRecipient",
  role: "orchestration.redisScoresRole",
  projection: "orchestration.redisScoresProjection",
  both: "orchestration.redisScoresBoth",
  dismiss: "orchestration.redisScoresDismiss",
} as const;

const notices = {
  dismissed: "orchestration.redisScoresDismissed",
  expired: "orchestration.redisScoresExpired",
  changed: "orchestration.redisScoresChanged",
  unknown: "orchestration.redisScoresUnknown",
  lost: "orchestration.redisScoresLost",
} as const;

const states = {
  ...databaseStates,
  reading: "orchestration.redisScoresReading",
  cancelling: "orchestration.remoteCancelling",
  cancelled: "orchestration.redisScoresCancelled",
  interrupted: "orchestration.remoteInterrupted",
  permissions: "orchestration.redisScoresPermissions",
  failed: "orchestration.redisScoresFailed",
  ready: "orchestration.redisScoresReady",
  consumed: "orchestration.redisScoresConsumed",
  unconfirmed: "orchestration.redisScoresUnconfirmed",
} as const;

export function FleetRedisScores(props: DisclosureTask) {
  const { owner, runnable } = useSelectionOwner(props, redisScoresAction);
  if (!owner) return null;
  const { generation, epoch, task, readOnly } = props;
  const key = JSON.stringify([owner, generation, epoch, task.id, task.runId, task.agentId, task.activeDispatchId,
    task.revision, task.operationId, task.slotHeld, task.state, task.dispatchState, readOnly]);
  return <ScoresPanel {...props} key={key} owner={owner} runnable={runnable} />;
}

function ScoreIdentity({ target, reviewing, approved, approve }: {
  target: PublicScoresTarget;
  reviewing: boolean;
  approved: ReadonlySet<string>;
  approve(alias: string, checked: boolean): void;
}) {
  const t = useT();
  const [index, show] = useState(0);
  const rows = target.redis.publicScores.members;
  const current = rows[index];
  return <>
    <dl className="space-y-1" data-testid="fleet-redis-scores-identity">
      <dt>{t("orchestration.redisScoresSource")}</dt>
      <dd className="break-all font-mono">{target.id} · {endpoint(target)}</dd>
      <dd>{t(target.environment === "test" ? "orchestration.dbTest" : "orchestration.dbDev")}</dd>
      <dt>{t("orchestration.redisScoresKey")}</dt>
      <dd className="break-all font-mono">{target.redis.keys[0]}</dd>
      <dt>{t("orchestration.redisScoresDigest")}</dt>
      <dd className="break-all font-mono">{target.targetRef}</dd>
    </dl>
    <ol data-testid="fleet-redis-scores-pairs" className="space-y-1 break-all">
      {rows.map((row, i) => <li className="font-mono" key={row.alias}>
        {t("orchestration.redisScoresPair", { index: i + 1, name: row.name, alias: row.alias })}
      </li>)}
    </ol>
    {reviewing && current && <div className="space-y-2">
      <p role="status" data-testid="fleet-redis-scores-progress">
        {t("orchestration.redisScoresProgress", { index: index + 1, total: rows.length, approved: approved.size })}
      </p>
      <label className="flex min-h-6 items-start gap-2 break-all">
        <input type="checkbox" className="taomni-checkbox" data-testid="fleet-redis-scores-member"
          checked={approved.has(current.alias)} onChange={(event) => approve(current.alias, event.target.checked)} />
        {t("orchestration.redisScoresAllow", { name: current.name, alias: current.alias })}
      </label>
      {rows.length > 1 && <div className="flex flex-wrap items-center gap-2">
        <Button data-testid="fleet-redis-scores-previous" disabled={index === 0} onClick={() => show(index - 1)}>
          {t("orchestration.redisScoresPrevious")}
        </Button>
        <Button data-testid="fleet-redis-scores-next" disabled={index + 1 >= rows.length} onClick={() => show(index + 1)}>
          {t("orchestration.redisScoresNext")}
        </Button>
      </div>}
    </div>}
  </>;
}

function ScoresPanel(props: SelectionProps & { runnable: boolean }) {
  const view = useCatalogSelection(props, redisScores);
  const { ticket, target } = view;
  return <CatalogReviewPanel task={props.task} readOnly={props.readOnly} runnable={props.runnable}
    view={view} ids={ids} states={states} labels={labels} notices={notices}
    identity={target && <ScoreIdentity key={ticket?.review ?? target.targetRef} target={target}
      reviewing={!!ticket} approved={view.approved} approve={(alias, checked) => {
        view.approveMember(alias, checked);
        view.checkAuthority(false);
        view.checkProjection(false);
      }} />} />;
}
