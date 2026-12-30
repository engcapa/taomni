// Only products with an independently bound target and owner may use this
// lifecycle. Each product keeps its own ticket map and acknowledgement shape.
import { fields, operationApi, time, uuid } from "./workerOperation";
import {
  readDatabaseCatalog, readDatabaseHistory, validDatabaseRoute,
  type DatabaseBinding, type DatabaseRoute, type DatabaseTarget, type MariaTarget, type PanweiTarget, type ClickhouseTarget, type StarrocksTarget, type TrinoTarget,
  type PrestoTarget, type SqlserverTarget, type PgStatsTarget,
  type mariaAction, type panweiAction, type clickhouseAction, type starrocksAction, type trinoAction, type prestoAction, type sqlserverAction, type pgStatsAction,
} from "./databaseSession";

const { request, decide } = operationApi("orchestration_database_session");

export interface Selection<T> {
  binding: DatabaseBinding;
  owner: string;
  route: DatabaseRoute;
  target: T;
}

export interface SelectionTicket {
  readonly review: string;
  readonly expiresAtMs: number;
}

type Owner = "mariadbOwner" | "panweiOwner" | "clickhouseOwner" | "starrocksOwner" | "trinoOwner" | "prestoOwner" | "sqlserverOwner" | "statsOwner";
type Reference = "mariadbTarget" | "panweiTarget" | "clickhouseTarget" | "starrocksTarget" | "trinoTarget" | "prestoTarget" | "sqlserverTarget" | "statsTarget";
type Evidence = "acknowledgeMariadb" | "acknowledgePanwei" | "acknowledgeClickhouse" | "acknowledgeStarrocks" | "acknowledgeTrino" | "acknowledgePresto" | "acknowledgeSqlserver" | "acknowledgeRelationStats";
interface Contract<T extends MariaTarget | PanweiTarget | ClickhouseTarget | StarrocksTarget | TrinoTarget | PrestoTarget | SqlserverTarget | PgStatsTarget, Consent> {
  action: typeof mariaAction | typeof panweiAction | typeof clickhouseAction | typeof starrocksAction | typeof trinoAction | typeof prestoAction | typeof sqlserverAction | typeof pgStatsAction;
  subscriber: Owner;
  reference: Reference;
  evidence: Evidence;
  valid: (target: DatabaseTarget) => target is T;
  pins: (target: T) => ReadonlyArray<string | number>;
  confirm: (scope: Selection<T>, consent: Consent) => Record<string, unknown>;
}

export async function selectionHistory(binding: DatabaseBinding) {
  const result = await readDatabaseHistory(binding);
  if (result.some((item, i) => item.updatedAtMs > Date.now() || item.updatedAtMs < item.startedAtMs
    || (i > 0 && result[i - 1].updatedAtMs < item.updatedAtMs))) throw new Error();
  return result;
}

export function catalogSelection<T extends MariaTarget | PanweiTarget | ClickhouseTarget | StarrocksTarget | TrinoTarget | PrestoTarget | SqlserverTarget | PgStatsTarget, Consent>(policy: Contract<T, Consent>) {
  type Preview = SelectionTicket & Partial<Record<Owner, string>> & {
    status: string;
    target: DatabaseTarget;
    route: DatabaseRoute;
  };
  type Opening = SelectionTicket & Partial<Record<Reference, string>> & {
    status: string;
    operationId: string;
  };

  const issued = new WeakMap<SelectionTicket, { selection: string; binding: DatabaseBinding }>();

  function snapshot({ binding, owner, route, target }: Selection<T>) {
    const id = (v: unknown) => typeof v === "string" && v.length > 0 && v.length <= 128;
    if (!fields(binding, 3) || !id(binding.generation) || !id(binding.taskId) || !id(binding.dispatchId)
      || !id(owner) || !validDatabaseRoute(route) || !policy.valid(target)) throw new Error();
    return JSON.stringify([
      binding.generation, binding.taskId, binding.dispatchId, owner,
      route.mode, route.mode === "custom" ? route.url : null,
      target.id, target.targetRef, target.environment, target.engine, target.host, target.port, target.serverMajor,
      target.principal, target.database, target.schema, target.table, target.columns, policy.pins(target),
    ]);
  }

  async function list(binding: DatabaseBinding) {
    const { targets, route } = await readDatabaseCatalog(binding, policy.action);
    if (!targets.every(policy.valid)) throw new Error();
    return { targets, route };
  }

  async function prepare(scope: Selection<T>): Promise<SelectionTicket> {
    const selection = snapshot(scope);
    const binding = { ...scope.binding };
    const answer = await request<Preview>(binding, {
      type: "review", targetRef: scope.target.targetRef, [policy.subscriber]: scope.owner, route: { ...scope.route },
    }, 6);
    const owner = answer[policy.subscriber];
    if (answer.status !== "review" || !uuid(answer.review) || !time(answer.expiresAtMs)
      || answer.expiresAtMs <= Date.now() || answer.expiresAtMs > Date.now() + 60000
      || !owner || !policy.valid(answer.target) || snapshot(scope) !== selection
      || snapshot({ binding, owner, target: answer.target, route: answer.route }) !== selection) throw new Error();
    const ticket = Object.freeze({ review: answer.review, expiresAtMs: answer.expiresAtMs });
    issued.set(ticket, { binding, selection });
    return ticket;
  }

  async function discard(ticket: SelectionTicket) {
    const current = issued.get(ticket);
    if (!current) return;
    issued.delete(ticket);
    await decide(current.binding, ticket.review, false);
  }

  async function start(scope: Selection<T>, ticket: SelectionTicket, check: Consent) {
    const grant = issued.get(ticket);
    if (!grant) throw new Error();
    issued.delete(ticket);
    if (grant.selection !== snapshot(scope) || ticket.expiresAtMs <= Date.now()) throw new Error();
    const result = await request<Opening>(grant.binding, {
      type: "start", review: ticket.review, confirmed: true, [policy.evidence]: policy.confirm(scope, check),
    }, 5);
    if (grant.selection !== snapshot(scope) || result.review !== ticket.review || result.status !== "started"
      || result[policy.reference] !== scope.target.targetRef || !uuid(result.operationId)
      || result.operationId === ticket.review || !time(result.expiresAtMs) || result.expiresAtMs <= Date.now()
      || result.expiresAtMs > Date.now() + 90000) throw new Error();
    return result.operationId;
  }

  return { action: policy.action, list, prepare, discard, start };
}
