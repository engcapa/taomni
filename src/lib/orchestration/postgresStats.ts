// The catalog and the review each describe the same physical relation.
// Only the original renderer ticket can authorize one read. A visible
// receipt contains no estimates, role, table name or object numbers.
import { fields, operationApi, time, uuid } from "./workerOperation";
import {
  pgStatsAction, readDatabaseCatalog, readDatabaseHistory, validDatabaseRoute, validPgStats,
  type DatabaseBinding, type DatabaseRoute, type PgStatsTarget,
} from "./databaseSession";

const { request, decide } = operationApi("orchestration_database_session");

export interface StatsScope {
  binding: DatabaseBinding;
  owner: string;
  route: DatabaseRoute;
  target: PgStatsTarget;
}

export interface StatsTicket {
  readonly review: string;
  readonly expiresAtMs: number;
}

interface Preview extends StatsTicket {
  status: string;
  target: PgStatsTarget;
  route: DatabaseRoute;
  statsOwner: string;
}
interface Opening extends StatsTicket {
  status: string;
  operationId: string;
  statsTarget: string;
}

const issued = new WeakMap<StatsTicket, { selection: string; binding: DatabaseBinding }>();

function snapshot({ binding, owner, route, target }: StatsScope) {
  const id = (v: unknown) => typeof v === "string" && v.length > 0 && v.length <= 128;
  if (!fields(binding, 3) || !id(binding.generation) || !id(binding.taskId) || !id(binding.dispatchId)
    || !id(owner) || !validDatabaseRoute(route) || !validPgStats(target)) throw new Error();
  const pin = target.relationStats;
  return JSON.stringify([
    binding.generation, binding.taskId, binding.dispatchId, owner,
    route.mode, route.mode === "custom" ? route.url : null,
    target.id, target.targetRef, target.environment, target.engine, target.host, target.port, target.serverMajor,
    target.principal, target.database, target.schema, target.table,
    pin.databaseOid, pin.namespaceOid, pin.relationOid, pin.fileNode,
  ]);
}

export async function statsCatalog(binding: DatabaseBinding) {
  const { targets, route } = await readDatabaseCatalog(binding, pgStatsAction);
  if (!targets.every(validPgStats)) throw new Error();
  return { targets, route };
}

export async function statsHistory(binding: DatabaseBinding) {
  const result = await readDatabaseHistory(binding);
  if (result.some((item, i) => item.updatedAtMs > Date.now() || item.updatedAtMs < item.startedAtMs
    || (i > 0 && result[i - 1].updatedAtMs < item.updatedAtMs))) throw new Error();
  return result;
}

export async function prepareStats(scope: StatsScope): Promise<StatsTicket> {
  const selection = snapshot(scope);
  const binding = { ...scope.binding };
  const answer = await request<Preview>(binding, {
    type: "review", targetRef: scope.target.targetRef, statsOwner: scope.owner, route: { ...scope.route },
  }, 6);
  if (answer.status !== "review" || !uuid(answer.review) || !time(answer.expiresAtMs)
    || answer.expiresAtMs <= Date.now() || answer.expiresAtMs > Date.now() + 60000
    || snapshot(scope) !== selection
    || snapshot({ binding, owner: answer.statsOwner, target: answer.target, route: answer.route }) !== selection) {
    throw new Error();
  }
  const ticket = Object.freeze({ review: answer.review, expiresAtMs: answer.expiresAtMs });
  issued.set(ticket, { binding, selection });
  return ticket;
}

export async function discardStats(ticket: StatsTicket) {
  const current = issued.get(ticket);
  if (!current) return;
  issued.delete(ticket);
  await decide(current.binding, ticket.review, false);
}

export async function startStats(scope: StatsScope, ticket: StatsTicket,
  check: { noBusinessAccess: boolean; acceptApproximation: boolean }) {
  const grant = issued.get(ticket);
  if (!grant) throw new Error();
  issued.delete(ticket);
  if (!fields(check, 2) || check.noBusinessAccess !== true || check.acceptApproximation !== true
    || grant.selection !== snapshot(scope) || ticket.expiresAtMs <= Date.now()) throw new Error();
  const { target } = scope;
  const result = await request<Opening>(grant.binding, {
    type: "start", review: ticket.review, confirmed: true,
    acknowledgeRelationStats: {
      confirmed: true, acceptApproximation: true, noBusinessAccess: true,
      statsOwner: scope.owner, targetRef: target.targetRef, database: target.database,
      schema: target.schema, table: target.table, relationStats: { ...target.relationStats },
    },
  }, 5);
  if (grant.selection !== snapshot(scope) || result.review !== ticket.review
    || result.statsTarget !== target.targetRef || result.status !== "started"
    || !uuid(result.operationId) || result.operationId === ticket.review
    || !time(result.expiresAtMs) || result.expiresAtMs <= Date.now() || result.expiresAtMs > Date.now() + 90000) {
    throw new Error();
  }
  return result.operationId;
}
