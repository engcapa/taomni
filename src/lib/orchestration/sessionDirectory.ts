// Each category can occur once. Only the desktop chooses a real profile.
// The Worker receives its own separate directory view via the bound CLI.
import {
  current, key, liveName, maxProfiles, ownKeys, profileGateway, receipt, reject, selectedPage, validRows,
  type Available, type NameProjection, type ProfileAudience, type ProfileCandidate, type ProfileReceipt,
} from "./publicProfileWire";

export const purposes = {
  frontend: "orchestration.sessionDirectoryFrontend",
  api: "orchestration.sessionDirectoryApi",
  docs: "orchestration.sessionDirectoryDocs",
  admin: "orchestration.sessionDirectoryAdmin",
  preview: "orchestration.sessionDirectoryPreview",
  testing: "orchestration.sessionDirectoryTesting",
  monitoring: "orchestration.sessionDirectoryMonitoring",
  sandbox: "orchestration.sessionDirectorySandbox",
} as const;
export type Purpose = keyof typeof purposes;
export const isPurpose = (value: unknown): value is Purpose =>
  typeof value === "string" && Object.hasOwn(purposes, value);

export interface DirectoryTarget {
  source: Available;
  purpose: Purpose;
}
export interface DirectoryOffer extends ProfileAudience {
  status: "review";
  review: string;
  expiresAtMs: number;
  profiles: Array<NameProjection & { profileOperationId: string; purpose: Purpose }>;
}
export interface DirectoryReceipt extends ProfileReceipt {
  pagesReleased: number | null;
}

const perPage = 2;
const maxPages = Math.ceil(maxProfiles / perPage);
const gateway = profileGateway("shareDirectory");
export const dismissDirectory = gateway.dismiss;
export const revokeDirectory = gateway.revoke;

function record(row: unknown): row is DirectoryReceipt {
  if (!ownKeys(row, ["operationId", "dispatchId", "state", "startedAtMs", "updatedAtMs", "expiresAtMs", "pagesReleased"])) {
    return false;
  }
  const { pagesReleased, ...body } = row;
  if (!receipt(body) || body.updatedAtMs > Date.now()) return false;
  if (pagesReleased === null) return true;
  if (typeof pagesReleased !== "number" || !Number.isInteger(pagesReleased)
    || pagesReleased < 0 || pagesReleased > maxPages) return false;
  if (body.state === "ready" || body.state === "consumed") {
    return body.updatedAtMs < body.expiresAtMs && (body.state !== "consumed" || pagesReleased > 0);
  }
  return pagesReleased === 0 || body.state === "revoked" || body.state === "expired";
}

export async function directoryHistory(context: ProfileAudience): Promise<DirectoryReceipt[]> {
  const response = await gateway.request(context, { type: "history" }, ["items"]);
  const rows = response.items;
  if (response.status !== "history" || !Array.isArray(rows) || rows.length > 20 || !rows.every(record)
    || new Set(rows.map((row) => row.operationId)).size !== rows.length
    || rows.some((r, i) => i > 0 && r.updatedAtMs > rows[i - 1].updatedAtMs)
    || rows.filter((r) => r.dispatchId === context.dispatchId && liveName(r)).length > 1) return reject();
  return rows;
}

export interface DirectoryProgress {
  receipt: DirectoryReceipt;
  limit: number;
  released: number;
  finalCount: boolean;
}
export interface DirectoryApproval {
  operationId: string;
  count: number;
}

function compatible(before: DirectoryReceipt, row: DirectoryReceipt) {
  if (row.dispatchId !== before.dispatchId || row.startedAtMs !== before.startedAtMs
    || row.expiresAtMs !== before.expiresAtMs || row.updatedAtMs < before.updatedAtMs) return false;
  // Page releases do not change the operation timestamp. Polling can skip
  // intermediate states, but a terminal decision cannot be reopened.
  if (row.state === before.state) return row.updatedAtMs === before.updatedAtMs;
  if (before.state === "ready") return ["revoked", "expired", "consumed"].includes(row.state);
  if (before.state === "cancelling") {
    return ["revoked", "cancelled", "failed", "interrupted", "unconfirmed"].includes(row.state);
  }
  return before.state === "reading";
}

// Keep only the current owner's latest 20 receipt identities and page bounds.
// An unverifiable count allows withdrawal without lowering an observed count.
export function followDirectory(
  prior: readonly DirectoryProgress[], rows: readonly DirectoryReceipt[], dispatchId: string | null,
  approval?: DirectoryApproval,
): DirectoryProgress[] {
  const active = prior.find(({ receipt }) => receipt.dispatchId === dispatchId && liveName(receipt));
  if (active && !rows.some((row) => row.operationId === active.receipt.operationId)) return reject();
  return rows.map((row) => {
    const before = prior.find(({ receipt }) => receipt.operationId === row.operationId);
    if (before && !compatible(before.receipt, row)) return reject();
    const limit = before?.limit ?? (approval?.operationId === row.operationId ? Math.ceil(approval.count / perPage) : maxPages);
    const released = row.pagesReleased ?? before?.released ?? 0;
    if (released > limit || (before && released < before.released)
      || (before?.finalCount && released !== before.released)) return reject();
    const finalCount = !!before?.finalCount || (!liveName(row) && row.pagesReleased !== null);
    return { receipt: { ...row }, limit, released, finalCount };
  });
}

function eligible(row: Available) {
  return !/(github_pat_|ghp_|sk-ant-|sk-proj-|xoxb-|lease-|bearer eyj|AIza)/i.test(row.name);
}

export function matchesSelection(targets: readonly DirectoryTarget[], min: number) {
  const sources = targets.map((t) => t.source);
  return validRows(sources, min, maxProfiles) && sources.every(eligible)
    && targets.every((t) => ownKeys(t, ["source", "purpose"]) && isPurpose(t.purpose))
    && new Set(targets.map((t) => t.purpose)).size === targets.length;
}

export async function directoryPage(
  context: ProfileAudience, selected: readonly DirectoryTarget[], after?: ProfileCandidate,
) {
  if (!matchesSelection(selected, 0)) return reject();
  const page = await selectedPage(gateway, context, selected.map((item) => item.source), after);
  if (page.items.some((row) => row.status === "matches" && !eligible(row))) return reject();
  return page;
}

function validate(
  binding: ProfileAudience, selected: readonly DirectoryTarget[], view: unknown,
): asserts view is DirectoryOffer {
  if (!binding.dispatchId || !matchesSelection(selected, 2)
    || !ownKeys(view, ["generation", "subscriptionId", "runId", "taskId", "dispatchId", "agentId", "context",
      "status", "review", "expiresAtMs", "profiles"])
    || view.status !== "review" || view.generation !== binding.generation || view.subscriptionId !== binding.subscriptionId
    || view.taskId !== binding.taskId || view.dispatchId !== binding.dispatchId || view.agentId !== binding.agentId
    || view.runId !== binding.runId || view.context !== binding.context || !current(view.expiresAtMs)
    || !key(view.review) || view.review === binding.context || selected.some((t) => t.source.operationId === view.review)
    || !Array.isArray(view.profiles) || view.profiles.length !== selected.length
    || !view.profiles.every((item: unknown, i: number) =>
      ownKeys(item, ["profileOperationId", "purpose", "name", "protocol", "developmentOnly", "hasCredentials"])
      && item.profileOperationId === selected[i].source.operationId && item.purpose === selected[i].purpose
      && item.name === selected[i].source.name && item.protocol === "Browser"
      && item.developmentOnly === true && item.hasCredentials === false)) reject();
}

function choices(selected: readonly DirectoryTarget[]) {
  return selected.map(({ source, purpose }) => ({ profileOperationId: source.operationId, purpose }));
}

export async function reviewDirectory(
  binding: ProfileAudience, selected: readonly DirectoryTarget[], prior?: DirectoryOffer,
): Promise<DirectoryOffer> {
  if (!binding.dispatchId || !matchesSelection(selected, 2)) return reject();
  if (prior) validate(binding, selected, prior);
  const command = prior ? { type: "check", review: prior.review }
    : { type: "reviewDirectory", targets: choices(selected) };
  const view = await gateway.request(binding, command, ["review", "expiresAtMs", "runId", "agentId", "profiles"]);
  validate(binding, selected, view);
  if (prior && (view.review !== prior.review || view.expiresAtMs !== prior.expiresAtMs)) return reject();
  return view;
}

function content(view: DirectoryOffer) {
  return JSON.stringify([
    "public-development-directory-v1", view.generation, view.subscriptionId, view.runId, view.taskId,
    view.dispatchId, view.agentId, view.context, view.review, view.expiresAtMs, perPage, 1,
    view.profiles.map((p) => [p.profileOperationId, p.purpose, p.name, p.protocol, p.developmentOnly, p.hasCredentials]),
  ]);
}

export async function directoryDigest(view: DirectoryOffer) {
  const wire = content(view);
  const bytes = new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(wire)));
  if (content(view) !== wire) return reject();
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

export async function authorizeDirectory(
  binding: ProfileAudience, selected: readonly DirectoryTarget[], view: DirectoryOffer,
  consent: ReadonlyMap<string, Purpose>, singleChoice: boolean, live: () => boolean, sending: () => void,
) {
  const complete = () => singleChoice && live() && consent.size === selected.length
    && selected.every((item) => consent.get(item.source.operationId) === item.purpose);
  if (!complete()) return reject();
  validate(binding, selected, view);
  const previewDigest = await directoryDigest(view);
  if (!complete()) return reject();
  validate(binding, selected, view);
  const approved = choices(selected).map((row) => ({ ...row, publicNameOnly: true }));
  sending();
  const response = await gateway.request(binding, {
    type: "startDirectory", review: view.review, confirmed: true, singleChoice: true, approved, previewDigest,
  }, ["review", "operationId", "expiresAtMs"]);
  if (response.status !== "started" || response.review !== view.review || !key(response.operationId)
    || response.operationId === binding.context || response.operationId === view.review
    || approved.some((r) => r.profileOperationId === response.operationId)
    || !current(response.expiresAtMs) || response.expiresAtMs > view.expiresAtMs) return reject();
  return { operationId: response.operationId, expiresAtMs: response.expiresAtMs };
}
