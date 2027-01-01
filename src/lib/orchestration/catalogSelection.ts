// Only products with an independently bound target and owner may use this
// lifecycle. Each product keeps its own ticket map and acknowledgement shape.
import { fields, operationApi, time, uuid } from "./workerOperation";
import { checkedRemoteStart } from "./remoteSession";
import { checkedCatalogHistory, createCatalogReceipts } from "./catalogReceipts";
import {
  readDatabaseCatalog, readDatabaseHistory, validDatabaseRoute,
  type DatabaseBinding, type DatabaseRecord, type DatabaseRoute, type DatabaseTarget, type MariaTarget, type PanweiTarget, type ClickhouseTarget, type StarrocksTarget, type TrinoTarget,
  type PublicScoresTarget, type redisScoresAction,
  type PrestoTarget, type SqlserverTarget, type OracleTarget, type HbaseFlagsTarget, type PgStatsTarget,
  type mariaAction, type panweiAction, type clickhouseAction, type starrocksAction, type trinoAction, type prestoAction, type sqlserverAction, type oracleAction, type hbaseFlagsAction, type pgStatsAction,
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
  readonly needsOracleReader?: true;
  readonly needsFlagsReader?: true;
}

type Owner = "scoreOwner" | "mariadbOwner" | "panweiOwner" | "clickhouseOwner" | "starrocksOwner" | "trinoOwner" | "prestoOwner" | "sqlserverOwner" | "oracleOwner" | "flagsOwner" | "statsOwner";
type Reference = "publicScoresTarget" | "mariadbTarget" | "panweiTarget" | "clickhouseTarget" | "starrocksTarget" | "trinoTarget" | "prestoTarget" | "sqlserverTarget" | "oracleTarget" | "flagsTarget" | "statsTarget";
type Evidence = "acknowledgePublicScores" | "acknowledgeMariadb" | "acknowledgePanwei" | "acknowledgeClickhouse" | "acknowledgeStarrocks" | "acknowledgeTrino" | "acknowledgePresto" | "acknowledgeSqlserver" | "acknowledgeOracle" | "acknowledgeFlags" | "acknowledgeRelationStats";
export type CatalogTarget = PublicScoresTarget | MariaTarget | PanweiTarget | ClickhouseTarget | StarrocksTarget | TrinoTarget | PrestoTarget | SqlserverTarget | OracleTarget | HbaseFlagsTarget | PgStatsTarget;

// Narrow the actual target union before recording relational fields.
// HBase and Redis scores bind the complete ordered assignment in their own policies.
function relationPins(target: CatalogTarget) {
  if (target.engine === "hbase" || target.engine === "redis") return [];
  return [target.serverMajor, target.database, target.schema, target.table, target.columns];
}

interface Contract<T extends CatalogTarget, Consent> {
  action: typeof redisScoresAction | typeof mariaAction | typeof panweiAction | typeof clickhouseAction | typeof starrocksAction | typeof trinoAction | typeof prestoAction | typeof sqlserverAction | typeof oracleAction | typeof hbaseFlagsAction | typeof pgStatsAction;
  subscriber: Owner;
  reference: Reference;
  evidence: Evidence;
  valid: (target: DatabaseTarget) => target is T;
  verify?: (target: T) => Promise<void>;
  pins: (target: T) => ReadonlyArray<string | number>;
  confirm: (scope: Selection<T>, consent: Consent) => Record<string, unknown>;
}

export async function selectionHistory(binding: DatabaseBinding) {
  const result = await readDatabaseHistory(binding);
  checkedCatalogHistory(binding, result, []);
  return result;
}

export function createSelectionReceipts() {
  return createCatalogReceipts(readDatabaseHistory, request);
}

export function catalogSelection<T extends CatalogTarget, Consent>(policy: Contract<T, Consent>) {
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
      target.id, target.targetRef, target.environment, target.engine, target.host, target.port, target.principal,
      ...relationPins(target),
      policy.pins(target),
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
    const needsOracleReader = answer.status === "readerTokenRequired" && scope.target.engine === "oracle"
      && policy.subscriber === "oracleOwner" && policy.action === "db.oracle.describe";
    const needsFlagsReader = answer.status === "readerTokenRequired" && scope.target.engine === "hbase"
      && policy.subscriber === "flagsOwner" && policy.action === "hbase.get_flags";
    if ((!needsOracleReader && !needsFlagsReader && answer.status !== "review") || !uuid(answer.review) || !time(answer.expiresAtMs)
      || answer.expiresAtMs <= Date.now() || answer.expiresAtMs > Date.now() + 60000
      || !owner || !policy.valid(answer.target) || snapshot(scope) !== selection
      || snapshot({ binding, owner, target: answer.target, route: answer.route }) !== selection) throw new Error();
    if (policy.verify) {
      const { expiresAtMs, review, status } = answer;
      await policy.verify(answer.target);
      if (snapshot(scope) !== selection || snapshot({ binding, owner, target: answer.target, route: answer.route }) !== selection
        || owner !== answer[policy.subscriber] || review !== answer.review || status !== answer.status
        || expiresAtMs !== answer.expiresAtMs || expiresAtMs <= Date.now()) throw new Error();
    }
    const ticket = Object.freeze({ review: answer.review, expiresAtMs: answer.expiresAtMs,
      ...(needsFlagsReader ? { needsFlagsReader: true as const } : {}),
      ...(needsOracleReader ? { needsOracleReader: true as const } : {}) });
    issued.set(ticket, { binding, selection });
    return ticket;
  }

  async function discard(ticket: SelectionTicket) {
    const current = issued.get(ticket);
    if (!current) return;
    issued.delete(ticket);
    await decide(current.binding, ticket.review, false);
  }

  async function startReceipt(scope: Selection<T>, ticket: SelectionTicket, check: Consent, previous: DatabaseRecord[]) {
    const grant = issued.get(ticket);
    if (!grant) throw new Error();
    issued.delete(ticket);
    if (ticket.needsOracleReader || ticket.needsFlagsReader || grant.selection !== snapshot(scope) || ticket.expiresAtMs <= Date.now()) throw new Error();
    const notBeforeMs = Date.now();
    const result = await request<Opening>(grant.binding, {
      type: "start", review: ticket.review, confirmed: true, [policy.evidence]: policy.confirm(scope, check),
    }, 5);
    if (grant.selection !== snapshot(scope) || result[policy.reference] !== scope.target.targetRef) throw new Error();
    return checkedRemoteStart(grant.binding, ticket.review, previous, notBeforeMs, result);
  }

  async function start(scope: Selection<T>, ticket: SelectionTicket, check: Consent) {
    return (await startReceipt(scope, ticket, check, [])).operationId;
  }

  async function bindReader(scope: Selection<T>, ticket: SelectionTicket, token: string) {
    const grant = issued.get(ticket);
    if (!grant || (!ticket.needsOracleReader && !ticket.needsFlagsReader)) throw new Error();
    issued.delete(ticket);
    const target = scope.target;
    if (grant.selection !== snapshot(scope) || ticket.expiresAtMs <= Date.now()
      || typeof token !== "string" || !/^[0-9a-f]{64}$/.test(token) || token === "0".repeat(64)) throw new Error();
    const decision = { review: ticket.review, targetRef: target.targetRef, confirmed: true, serviceOnly: true, token };
    let command: { type: string; [key: string]: unknown };
    if (ticket.needsOracleReader && policy.subscriber === "oracleOwner" && policy.action === "db.oracle.describe"
      && target.engine === "oracle" && target.oracle) {
      command = { type: "bindOracleReader", decision: { ...decision, oracleOwner: scope.owner,
        serviceId: target.oracle.serviceId, tokenSha256: target.oracle.tokenSha256 } };
    } else if (ticket.needsFlagsReader && policy.subscriber === "flagsOwner" && policy.action === "hbase.get_flags"
      && target.engine === "hbase") {
      command = { type: "bindHbaseFlagsReader", decision: { ...decision, flagsOwner: scope.owner,
        serviceId: target.hbaseFlags.serviceId, tokenSha256: target.hbaseFlags.tokenSha256, scopeSha256: target.scopeSha256 } };
    } else throw new Error();
    const reply = await request<Partial<Record<Owner, string>> & {
      status: string; review: string; targetRef: string;
    }>(grant.binding, command, 4);
    if (reply.status !== "readerBound" || reply.review !== ticket.review || reply.targetRef !== target.targetRef
      || reply[policy.subscriber] !== scope.owner || grant.selection !== snapshot(scope)) throw new Error();
  }

  return { action: policy.action, list, prepare, discard, start, startReceipt, bindReader };
}
