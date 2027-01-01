import { useState } from "react";
import { Button } from "../ui/Button";
import { CatalogReviewPanel } from "./CatalogControls";
import { useT } from "../../lib/i18n";
import { databaseStates, objectPathsAction } from "../../lib/orchestration/databaseSession";
import { createObjectPathSession } from "../../lib/orchestration/objectPaths";
import type { ObjectPathsTarget } from "../../lib/orchestration/storageSession";
import type { ObjectPath } from "../../lib/orchestration/objectPathPolicy";
import { remoteHistoryOwner, remoteTaskOwner } from "../../stores/remoteSessionOwner";
import { useDeadline } from "./FleetApproval";
import { endpoint } from "./FleetDatabaseTarget";
import type { DisclosureTask } from "./useDisclosureOwner";
import { type SelectionProps, useCatalogSelection, useSelectionOwner } from "./useCatalogSelection";
import { useObservedOwner } from "./useObservedOwner";

const notices = {
  dismissed: "orchestration.objectPathsDismissed",
  expired: "orchestration.objectPathsExpired",
  changed: "orchestration.objectPathsChanged",
  unknown: "orchestration.objectPathsUnknown",
  lost: "orchestration.objectPathsLost",
} as const;

const states = {
  ...databaseStates,
  reading: "orchestration.objectPathsReading",
  cancelling: "orchestration.remoteCancelling",
  cancelled: "orchestration.objectPathsCancelled",
  interrupted: "orchestration.remoteInterrupted",
  failed: "orchestration.objectPathsFailed",
  permissions: "orchestration.objectPathsPermissions",
  ready: "orchestration.objectPathsReady",
  consumed: "orchestration.objectPathsConsumed",
  unconfirmed: "orchestration.objectPathsUnconfirmed",
} as const;

const ids = {
  panel: "fleet-object-paths",
  list: "fleet-object-paths-list",
  refresh: "fleet-object-paths-refresh",
  cancel: "fleet-object-paths-cancel",
  notice: "fleet-object-paths-notice",
  recipient: "fleet-object-paths-recipient",
  role: "fleet-object-paths-role",
  projection: "fleet-object-paths-projection",
  start: "fleet-object-paths-start",
  dismiss: "fleet-object-paths-dismiss",
  review: "fleet-object-paths-review",
  history: "fleet-object-paths-history",
} as const;

const labels = {
  list: "orchestration.objectChoose",
  title: "orchestration.objectPathsTitle",
  hint: "orchestration.objectPathsHint",
  route: "orchestration.objectPathsRoute",
  release: "orchestration.objectPathsRelease",
  recipient: "orchestration.objectPathsRecipient",
  role: "orchestration.objectPathsRole",
  projection: "orchestration.objectPathsProjection",
  both: "orchestration.objectPathsBoth",
  dismiss: "orchestration.objectPathsDismiss",
} as const;

export function FleetObjectPaths(props: DisclosureTask) {
  const { owner, runnable } = useSelectionOwner(props, objectPathsAction);
  const { task, readOnly, generation, epoch } = props;
  const session = useObservedOwner(task.id, readOnly ? remoteHistoryOwner : remoteTaskOwner);
  if (!owner || !session.binding) return null;
  const key = JSON.stringify([session.binding, owner, generation, epoch, task.runId, task.id, task.revision, task.agentId,
    task.activeDispatchId, task.operationId, task.slotHeld, task.state, task.dispatchState, readOnly]);
  return <Panel key={key} {...props} owner={owner} runnable={runnable} />;
}


function Identity({ target }: { target: ObjectPathsTarget }) {
  const t = useT();
  const { verify, paths } = target.object;
  return <dl className="space-y-1" data-testid="fleet-object-paths-identity">
    <dt>{t("orchestration.objectPathsSource")}</dt>
    <dd className="break-all font-mono">{target.id} · {endpoint(target)}</dd>
    <dd>{t(target.environment === "test" ? "orchestration.dbTest" : "orchestration.dbDev")}</dd>
    <dt>{t("orchestration.objectPathsVersion")}</dt>
    <dd className="break-all font-mono">{paths.versionId}</dd>
    <dt>{t("orchestration.objectPathsTag")}</dt>
    <dd className="break-all font-mono">{paths.etag}</dd>
    <dt>{t("orchestration.objectPathsBytes", { bytes: verify.bytes })}</dt>
    <dd className="break-all font-mono">{verify.sha256}</dd>
    <dt>{t("orchestration.objectPathsProfile")}</dt>
    <dd className="break-all font-mono">{target.targetRef}</dd>
  </dl>;
}

function Mappings({ rows, reviewing, approved, approve }: {
  rows: ObjectPath[];
  reviewing: boolean;
  approved: ReadonlySet<string>;
  approve: (name: string, allow: boolean) => void;
}) {
  const t = useT();
  const [index, select] = useState(0);
  const current = rows[index];
  function describe(item: ObjectPath) {
    return t("orchestration.objectPathsPair", {
      path: item.segments.join("."), name: item.name,
      type: t(item.kind === "integer" ? "orchestration.objectPathsInteger" : "orchestration.objectPathsBoolean"),
    });
  }
  return <div className="space-y-2">
    <p className="font-medium">{t("orchestration.objectPathsMappings")}</p>
    <ol className="list-decimal space-y-1 pl-5" data-testid="fleet-object-paths-order">
      {rows.map((row, i) => <li key={row.name} className="break-all" aria-current={reviewing && i === index ? "step" : undefined}>
        <span className="font-mono">{describe(row)}</span>
        {reviewing && <span> · {t(approved.has(row.name)
          ? "orchestration.objectPathsAllowed" : "orchestration.objectPathsPending")}</span>}
      </li>)}
    </ol>
    {reviewing && <>
      <p role="status">{t("orchestration.objectPathsProgress", {
        index: index + 1, count: rows.length, approved: approved.size,
      })}</p>
      <label className="flex min-h-6 items-start gap-2 break-all">
        <input className="taomni-checkbox" type="checkbox" data-testid="fleet-object-paths-member"
          checked={approved.has(current.name)} onChange={(e) => approve(current.name, e.target.checked)} />
        {t("orchestration.objectPathsMember", { entry: describe(current) })}
      </label>
      {rows.length > 1 && <div className="flex flex-wrap items-center gap-2">
        <Button data-testid="fleet-object-paths-previous" disabled={index === 0} onClick={() => select(index - 1)}>
          {t("orchestration.objectPathsPrevious")}
        </Button>
        <Button data-testid="fleet-object-paths-next" disabled={index + 1 >= rows.length} onClick={() => select(index + 1)}>
          {t("orchestration.objectPathsNext")}
        </Button>
      </div>}
    </>}
  </div>;
}

function Panel(props: SelectionProps & { runnable: boolean }) {
  const [session] = useState(createObjectPathSession);
  const view = useCatalogSelection(props, session);
  const { target, ticket } = view;
  const elapsed = useDeadline(view.live?.state === "ready" ? view.live.expiresAtMs : undefined);
  // Core can still be finalizing a pickup at the deadline. Keep polling,
  // without advertising availability or guessing which terminal state won.
  const display = elapsed ? { ...view, notice: "lost" as const, history: undefined, live: undefined } : view;
  return <CatalogReviewPanel task={props.task} readOnly={props.readOnly} runnable={props.runnable}
    view={display} ids={ids} labels={labels} states={states}
    notices={elapsed ? { ...notices, lost: "orchestration.objectPathsClosing" } : notices}
    identity={target && <>
      <Identity target={target} />
      <Mappings key={ticket?.review ?? target.targetRef} rows={target.object.paths.select}
        reviewing={!!ticket} approved={view.approved} approve={view.approveMember} />
    </>} />;
}
