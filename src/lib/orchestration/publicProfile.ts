// Only the single-profile plan can use this route. Keep its public API
// and original digest independent of grouped approvals.
import {
  candidate, current, key, ownKeys, profileGateway, reject,
  type Available, type NameProjection, type ProfileAudience,
} from "./publicProfileWire";
export {
  liveName, profileStates, type Available, type Catalog, type NameProjection, type ProfileAudience,
  type ProfileCandidate, type ProfileReceipt,
} from "./publicProfileWire";

const single = profileGateway("share");
const request = single.request;
export const listPublicProfiles = single.list;
export const revokePublicProfile = single.revoke;
export const dismissPublicProfile = single.dismiss;
export const profileHistory = single.history;

export interface PublicNameOffer extends ProfileAudience {
  profileOperationId: string;
  projection: NameProjection;
  review: string;
  expiresAtMs: number;
  status: "review";
}

export function verifyName(b: ProfileAudience, row: Available, value: unknown): asserts value is PublicNameOffer {
  if (!candidate(row) || row.status !== "matches" || !b.dispatchId
    || !ownKeys(value, ["generation", "subscriptionId", "context", "taskId", "dispatchId", "status",
      "profileOperationId", "review", "expiresAtMs", "agentId", "runId", "projection"])
    || value.status !== "review" || value.generation !== b.generation || value.subscriptionId !== b.subscriptionId
    || value.context !== b.context || value.taskId !== b.taskId || value.dispatchId !== b.dispatchId
    || value.agentId !== b.agentId || value.runId !== b.runId || value.profileOperationId !== row.operationId
    || !key(value.review) || value.review === row.operationId || !current(value.expiresAtMs)
    || !ownKeys(value.projection, ["name", "protocol", "developmentOnly", "hasCredentials"])
    || value.projection.name !== row.name || value.projection.protocol !== "Browser"
    || value.projection.developmentOnly !== true || value.projection.hasCredentials !== false) reject();
}

export async function reviewPublicProfile(b: ProfileAudience, row: Available, previous?: PublicNameOffer) {
  if (!candidate(row) || row.status !== "matches" || !b.dispatchId) return reject();
  if (previous) verifyName(b, row, previous);
  const command = previous ? { type: "check", review: previous.review }
    : { type: "review", profileOperationId: row.operationId };
  const data = await request(b, command, ["profileOperationId", "review", "expiresAtMs", "agentId", "runId", "projection"]);
  verifyName(b, row, data);
  if (previous && (data.review !== previous.review || data.expiresAtMs !== previous.expiresAtMs)) return reject();
  return data;
}

export async function nameConsentDigest(view: PublicNameOffer) {
  const p = view.projection;
  const wire = JSON.stringify([
    "public-development-name-v1", view.generation, view.runId, view.taskId, view.dispatchId, view.agentId,
    view.context, view.review, view.profileOperationId, view.expiresAtMs, p.name, p.protocol, p.developmentOnly, p.hasCredentials,
  ]);
  const bytes = new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(wire)));
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

export async function startPublicProfile(
  b: ProfileAudience, row: Available, view: PublicNameOffer, consent: boolean, active: () => boolean, submitting: () => void = () => {},
) {
  if (!consent || !active()) return reject();
  verifyName(b, row, view);
  const previewDigest = await nameConsentDigest(view);
  if (!active()) return reject();
  verifyName(b, row, view);
  submitting();
  const data = await request(b, {
    type: "start", review: view.review, profileOperationId: row.operationId,
    confirmed: true, publicNameOnly: true, previewDigest,
  }, ["review", "expiresAtMs", "operationId"]);
  if (data.status !== "started" || data.review !== view.review || !key(data.operationId)
    || data.operationId === row.operationId || data.operationId === view.review || data.operationId === b.context
    || !current(data.expiresAtMs) || data.expiresAtMs > view.expiresAtMs) return reject();
  return { operationId: data.operationId, expiresAtMs: data.expiresAtMs };
}
