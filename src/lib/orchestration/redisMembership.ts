// Hold only the latest review for this particular public selection.
// A stale dialog may never spend the decision of a newer owner or task.
import { fields, operationApi, time, uuid } from "./workerOperation";
import { checkedRemoteStart } from "./remoteSession";
import {
  validDatabaseRoute, validSetTarget, type DatabaseBinding, type DatabaseRecord, type DatabaseRoute, type PublicSetTarget,
} from "./databaseSession";

const { request, decide } = operationApi("orchestration_database_session");
interface Decision {
  snapshot: string;
  review?: string;
  expiresAtMs?: number;
}
const issued = new WeakMap<PublicSetTarget, Decision>();

function snapshot(binding: DatabaseBinding, route: DatabaseRoute, owner: string, target: PublicSetTarget) {
  if (!fields(binding, 3) || !binding.generation || !binding.taskId || !binding.dispatchId
    || typeof owner !== "string" || !owner || owner.length > 128 || !validDatabaseRoute(route)
    || !validSetTarget(target)) throw new Error();
  return JSON.stringify([binding.generation, binding.taskId, binding.dispatchId, route.mode,
    route.mode === "custom" ? route.url : null, owner, target]);
}

interface Preview {
  status: string;
  target: PublicSetTarget;
  route: DatabaseRoute;
  setOwner: string;
  review: string;
  expiresAtMs: number;
}

export async function reviewSet(binding: DatabaseBinding, target: PublicSetTarget, route: DatabaseRoute, owner: string) {
  const ticket = { snapshot: snapshot(binding, route, owner, target) };
  issued.set(target, ticket);
  const view = await request<Preview>(binding, {
    type: "review", setOwner: owner, targetRef: target.targetRef, route,
  }, 6);
  if (issued.get(target) !== ticket || view.status !== "review" || !uuid(view.review) || !time(view.expiresAtMs)
    || view.expiresAtMs <= Date.now() || view.expiresAtMs > Date.now() + 60_000
    || ticket.snapshot !== snapshot(binding, route, owner, target)
    || ticket.snapshot !== snapshot(binding, view.route, view.setOwner, view.target)) throw new Error();
  const { review, expiresAtMs } = view;
  issued.set(target, { snapshot: ticket.snapshot, review, expiresAtMs });
  return { review, expiresAtMs, hostChanged: false };
}

function consume(binding: DatabaseBinding, target: PublicSetTarget, route: DatabaseRoute, owner: string, review: string) {
  const ticket = issued.get(target);
  if (!ticket || ticket.review !== review || !uuid(review)) throw new Error();
  issued.delete(target);
  if (!ticket.expiresAtMs || ticket.expiresAtMs <= Date.now() || ticket.snapshot !== snapshot(binding, route, owner, target)) {
    throw new Error();
  }
  return ticket.snapshot;
}

export async function startSetReceipt(binding: DatabaseBinding, target: PublicSetTarget, route: DatabaseRoute,
  owner: string, review: string, previous: DatabaseRecord[]) {
  const approved = consume(binding, target, route, owner, review);
  const acknowledgePublicSet = {
    confirmed: true, allMembersPublic: true, setOwner: owner,
    targetRef: target.targetRef, key: target.redis.keys[0], members: [...target.redis.publicSet.members],
  };
  const notBeforeMs = Date.now();
  const receipt = await request<{
    status: string; operationId: string; expiresAtMs: number; review: string; publicSetTarget: string;
  }>(binding, { type: "start", review, confirmed: true, acknowledgePublicSet }, 5);
  if (approved !== snapshot(binding, route, owner, target) || receipt.publicSetTarget !== target.targetRef) throw new Error();
  return checkedRemoteStart(binding, review, previous, notBeforeMs, receipt);
}

export async function decideSet(binding: DatabaseBinding, target: PublicSetTarget, route: DatabaseRoute,
  owner: string, review: string, approved: boolean) {
  if (approved === true) return (await startSetReceipt(binding, target, route, owner, review, [])).operationId;
  consume(binding, target, route, owner, review);
  if (approved !== false) throw new Error();
  await decide(binding, review, false);
}
