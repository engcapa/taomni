// A single ordered decision over two through eight owner-authorized sources.
// A changed tail invalidates the whole offer. No partial result can be started.
import {
  candidate, current, key, ownKeys, profileGateway, reject,
  type Available, type Catalog, type NameProjection, type ProfileAudience, type ProfileCandidate,
} from "./publicProfileWire";

export const maxProfiles = 8;
export interface ProfileGroup extends ProfileAudience {
  status: "review";
  review: string;
  expiresAtMs: number;
  profiles: Array<NameProjection & { profileOperationId: string }>;
}

const grouped = profileGateway("shareNames");
export const groupHistory = grouped.history;
export const dismissGroup = grouped.dismiss;
export const withdrawGroup = grouped.revoke;

function validRows(rows: readonly Available[], low: number, high: number) {
  return rows.length >= low && rows.length <= high
    && rows.every((row) => candidate(row) && row.status === "matches" && !/lease-/i.test(row.name))
    && new Set(rows.map((row) => row.operationId)).size === rows.length
    && new Set(rows.map((row) => row.name.toLowerCase())).size === rows.length;
}

export async function groupPage(
  b: ProfileAudience, selected: readonly Available[], after?: ProfileCandidate,
): Promise<Catalog> {
  if (!validRows(selected, 0, maxProfiles) || (after !== undefined && !candidate(after))) return reject();
  const page = await grouped.list(b, after?.operationId ?? null);
  const offered = page.items.filter((row): row is Available => row.status === "matches");
  if (!validRows(offered, 0, 10)) return reject();
  for (const row of page.items) {
    if (after && (row.authorizedAtMs > after.authorizedAtMs || (row.authorizedAtMs === after.authorizedAtMs
      && row.operationId >= after.operationId))) return reject();
    const prior = selected.find((item) => item.operationId === row.operationId);
    if (prior && (row.status !== "matches" || prior.name !== row.name
      || prior.authorizedAtMs !== row.authorizedAtMs || prior.action !== row.action)) return reject();
    if (!prior && row.status === "matches" && selected.some((item) => item.name.toLowerCase() === row.name.toLowerCase())) {
      return reject();
    }
  }
  return page;
}

function verifyGroup(
  b: ProfileAudience, rows: readonly Available[], data: unknown,
): asserts data is ProfileGroup {
  if (!b.dispatchId || !validRows(rows, 2, maxProfiles)
    || !ownKeys(data, ["generation", "subscriptionId", "context", "taskId", "dispatchId", "status",
      "runId", "agentId", "review", "expiresAtMs", "profiles"])
    || data.generation !== b.generation || data.subscriptionId !== b.subscriptionId || data.taskId !== b.taskId
    || data.context !== b.context || data.dispatchId !== b.dispatchId || data.runId !== b.runId || data.agentId !== b.agentId
    || data.status !== "review" || !key(data.review) || data.review === b.context || !current(data.expiresAtMs)
    || rows.some((r) => r.operationId === data.review)
    || !Array.isArray(data.profiles) || data.profiles.length !== rows.length
    || !data.profiles.every((raw: unknown, index: number) => ownKeys(raw, [
      "profileOperationId", "name", "protocol", "developmentOnly", "hasCredentials",
    ]) && raw.profileOperationId === rows[index].operationId && raw.name === rows[index].name
      && raw.protocol === "Browser" && raw.developmentOnly === true && raw.hasCredentials === false)) reject();
}

export async function reviewGroup(
  b: ProfileAudience, rows: readonly Available[], previous?: ProfileGroup,
): Promise<ProfileGroup> {
  if (!b.dispatchId || !validRows(rows, 2, maxProfiles)) return reject();
  if (previous) verifyGroup(b, rows, previous);
  const command = previous ? { type: "check", review: previous.review }
    : { type: "reviewNames", profileOperationIds: rows.map((row) => row.operationId) };
  const data = await grouped.request(b, command, ["review", "expiresAtMs", "runId", "agentId", "profiles"]);
  verifyGroup(b, rows, data);
  if (previous && (previous.review !== data.review || previous.expiresAtMs !== data.expiresAtMs)) return reject();
  return data;
}

function visible(group: ProfileGroup) {
  return JSON.stringify([
    "public-development-names-v1", group.generation, group.runId, group.taskId, group.dispatchId, group.agentId,
    group.context, group.review, group.expiresAtMs,
    group.profiles.map((p) => [p.profileOperationId, p.name, p.protocol, p.developmentOnly, p.hasCredentials]),
  ]);
}

export async function groupConsentDigest(group: ProfileGroup) {
  const wire = visible(group);
  const bytes = new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(wire)));
  if (wire !== visible(group)) return reject();
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

export async function authorizeGroup(
  b: ProfileAudience, rows: readonly Available[], group: ProfileGroup, allowed: ReadonlySet<string>,
  currentOwner: () => boolean, submitting: () => void,
) {
  const complete = () => currentOwner() && allowed.size === rows.length && rows.every((row) => allowed.has(row.operationId));
  if (!complete()) return reject();
  verifyGroup(b, rows, group);
  const previewDigest = await groupConsentDigest(group);
  if (!complete()) return reject();
  verifyGroup(b, rows, group);
  const approved = rows.map((row) => ({ profileOperationId: row.operationId, publicNameOnly: true }));
  submitting();
  const data = await grouped.request(b, {
    type: "startNames", review: group.review, confirmed: true, approved, previewDigest,
  }, ["review", "operationId", "expiresAtMs"]);
  if (data.status !== "started" || data.review !== group.review || !key(data.operationId)
    || data.operationId === group.review || data.operationId === b.context
    || approved.some((row) => row.profileOperationId === data.operationId)
    || !current(data.expiresAtMs) || data.expiresAtMs > group.expiresAtMs) return reject();
  return data.operationId;
}
