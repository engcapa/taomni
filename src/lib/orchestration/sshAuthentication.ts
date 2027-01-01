import { sshRevisionAction, validDatabaseRoute, type DatabaseRecord, type DatabaseRoute } from "./databaseSession";
import { enrolledTarget, readRemoteCatalog, type Project } from "./remoteSession";
import { fields, operationApi, time, uuid, type OperationBinding } from "./workerOperation";

const api = operationApi("orchestration_remote_session");

// This pin applies to the scoped SSH factor only.
export const reviewedMfaVersion = "0.1.6";

export interface AuthenticationReview extends OperationBinding {
  subscriptionId: string;
  status: "authenticationReview";
  operationId: string;
  target: Project;
  route: DatabaseRoute;
  agentId: string;
  roundId: string;
  view: string;
  expiresAtMs: number;
  method: "keyboard-interactive";
  moduleVersion: typeof reviewedMfaVersion;
}

function subscribed(binding: OperationBinding, subscriptionId: string) {
  return { generation: binding.generation, taskId: binding.taskId, dispatchId: binding.dispatchId, subscriptionId };
}

function live(at: number) {
  return time(at) && at > Date.now() && at <= Date.now() + 30000;
}

function verify(binding: OperationBinding, owner: string, ticket: AuthenticationReview) {
  if (!owner || owner.length > 128 || !binding.dispatchId || !fields(ticket, 14)
    || ticket.subscriptionId !== owner || ticket.taskId !== binding.taskId
    || ticket.generation !== binding.generation || ticket.dispatchId !== binding.dispatchId
    || ticket.status !== "authenticationReview" || ticket.method !== "keyboard-interactive"
    || ticket.moduleVersion !== reviewedMfaVersion || !enrolledTarget(ticket.target)
    || typeof ticket.agentId !== "string" || !ticket.agentId
    || !validDatabaseRoute(ticket.route) || !live(ticket.expiresAtMs)
    || ![ticket.view, ticket.operationId, ticket.roundId].every(uuid)
    || new Set([ticket.view, ticket.operationId, ticket.roundId]).size !== 3) throw new Error();
}

// Both sides have passed enrolledTarget. Compare every field, independent
// of the order in which the catalog and the challenge serialize SSH keys.
function sameEnrolledProject(a: Project, b: Project) {
  return (Object.keys(a) as (keyof Project)[]).every((key) => key === "ssh" || a[key] === b[key])
    && (Object.keys(a.ssh) as (keyof Project["ssh"])[]).every((key) => a.ssh[key] === b.ssh[key]);
}

export async function reviewAuthentication(
  binding: OperationBinding, owner: string, record: DatabaseRecord, agent: string,
): Promise<AuthenticationReview> {
  if (!owner || !binding.dispatchId || binding.dispatchId !== record.dispatchId
    || record.state !== "reading" || record.authentication !== "awaitingAuthentication" || record.textPhase
    || !uuid(record.operationId) || !time(record.expiresAtMs) || record.expiresAtMs <= Date.now()) throw new Error();
  const result = await api.request<AuthenticationReview>(subscribed(binding, owner),
    { type: "reviewAuthentication", operationId: record.operationId }, 11);
  verify(binding, owner, result);
  if (result.agentId !== agent || result.operationId !== record.operationId || result.expiresAtMs > record.expiresAtMs) throw new Error();
  // Re-check the independent catalog. A returned label cannot redirect
  // the decision to another account, host, fingerprint or comparison.
  const { targets } = await readRemoteCatalog(binding, sshRevisionAction);
  const target = targets.find((t) => t.targetRef === result.target.targetRef);
  if (!target || !enrolledTarget(target) || !live(result.expiresAtMs)
    || !sameEnrolledProject(target, result.target)) throw new Error();
  return result;
}

// Send only identifiers from the reviewed challenge. Neither the owner nor
// a renderer can supply a prompt, account, verification code or destination.
export async function authorizeAuthentication(binding: OperationBinding, owner: string, ticket: AuthenticationReview) {
  verify(binding, owner, ticket);
  const { view, roundId, operationId, expiresAtMs, target: { targetRef } } = ticket;
  const result = await api.request<{
    subscriptionId: string; status: string; operationId: string; view: string;
    roundId: string; targetRef: string; expiresAtMs: number;
  }>(subscribed(binding, owner), {
    type: "authorizeAuthentication", operationId, consent: { view, roundId, targetRef, expiresAtMs, confirmed: true },
  }, 7);
  if (result.status !== "authenticating" || result.subscriptionId !== owner || result.operationId !== operationId
    || result.view !== view || result.roundId !== roundId || result.targetRef !== targetRef
    || result.expiresAtMs !== expiresAtMs || !live(expiresAtMs)) throw new Error();
}
