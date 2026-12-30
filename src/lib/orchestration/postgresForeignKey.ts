// A specific owner and catalog selection can produce a single current
// decision. A lost start may only be reconciled from operation history.
import { fields, operationApi, time, uuid } from "./workerOperation";
import {
  validDatabaseRoute, validForeignKey, type DatabaseBinding, type DatabaseRoute, type ForeignKeyTarget,
} from "./databaseSession";

const { request, decide } = operationApi("orchestration_database_session");

interface Preview {
  status: string;
  target: ForeignKeyTarget;
  route: DatabaseRoute;
  foreignKeyOwner: string;
  review: string;
  expiresAtMs: number;
}

interface Ticket {
  snapshot: string;
  review?: string;
  expiresAtMs?: number;
}

const issued = new WeakMap<ForeignKeyTarget, Ticket>();

function snapshot(binding: DatabaseBinding, owner: string, route: DatabaseRoute, t: ForeignKeyTarget) {
  if (!fields(binding, 3) || !binding.generation || !binding.taskId || !binding.dispatchId
    || typeof owner !== "string" || !owner || owner.length > 128 || !validDatabaseRoute(route)
    || !validForeignKey(t)) throw new Error();
  const key = t.foreignKey;
  return JSON.stringify([binding.generation, binding.taskId, binding.dispatchId, owner, route.mode,
    route.mode === "custom" ? route.url : null, t.id, t.targetRef, t.environment, t.engine, t.host,
    t.port, t.serverMajor, t.database, t.principal, t.schema, t.table, t.columns, key.sourceOid, key.targetOid,
    key.constraintOid, key.name, key.table, key.columns]);
}

export async function reviewForeignKey(binding: DatabaseBinding, target: ForeignKeyTarget, route: DatabaseRoute, owner: string) {
  const prior = { snapshot: snapshot(binding, owner, route, target) };
  issued.set(target, prior);
  const reply = await request<Preview>(binding, {
    type: "review", targetRef: target.targetRef, route, foreignKeyOwner: owner,
  }, 6);
  if (issued.get(target) !== prior || reply.status !== "review" || !uuid(reply.review)
    || !time(reply.expiresAtMs) || reply.expiresAtMs <= Date.now() || reply.expiresAtMs > Date.now() + 60000
    || snapshot(binding, owner, route, target) !== prior.snapshot
    || snapshot(binding, reply.foreignKeyOwner, reply.route, reply.target) !== prior.snapshot) throw new Error();
  const { review, expiresAtMs } = reply;
  issued.set(target, { ...prior, review, expiresAtMs });
  return { review, expiresAtMs, hostChanged: false };
}

export async function decideForeignKey(binding: DatabaseBinding, target: ForeignKeyTarget, route: DatabaseRoute,
  owner: string, review: string, approved: boolean) {
  const ticket = issued.get(target);
  if (!ticket || !uuid(review) || ticket.review !== review) throw new Error();
  issued.delete(target);
  if (!ticket.expiresAtMs || ticket.expiresAtMs <= Date.now() || ticket.snapshot !== snapshot(binding, owner, route, target)) {
    throw new Error();
  }
  if (approved === false) return decide(binding, review, false);
  if (approved !== true) throw new Error();
  const acknowledgeForeignKey = {
    confirmed: true, bothTables: true, foreignKeyOwner: owner, targetRef: target.targetRef,
    schema: target.schema, table: target.table, columns: [...target.columns],
    foreignKey: { ...target.foreignKey, columns: [...target.foreignKey.columns] },
  };
  const result = await request<{
    status: string; operationId: string; expiresAtMs: number; review: string; foreignKeyTarget: string;
  }>(binding, { type: "start", review, confirmed: true, acknowledgeForeignKey }, 5);
  if (ticket.snapshot !== snapshot(binding, owner, route, target) || result.status !== "started"
    || result.review !== review || result.foreignKeyTarget !== target.targetRef || !uuid(result.operationId)
    || result.operationId === review || !time(result.expiresAtMs) || result.expiresAtMs <= Date.now()
    || result.expiresAtMs > Date.now() + 90000) throw new Error();
  return result.operationId;
}
