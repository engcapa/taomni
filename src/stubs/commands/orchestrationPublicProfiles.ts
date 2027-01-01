// Browser layout and owner flow only. This never reads the system library,
// issues a grant or acknowledges delivery to a Worker.
import { groupConsentDigest, type ProfileGroup } from "../../lib/orchestration/publicProfiles";
import type { ProfileCandidate, ProfileReceipt } from "../../lib/orchestration/publicProfileWire";

interface Example {
  staleRead?: boolean;
  started: number;
  offer?: ProfileGroup;
  receipt?: ProfileReceipt;
}
interface FixtureCommand {
  type: string;
  after?: string | null;
  operationId?: string;
  profileOperationIds?: string[];
  review?: string | null;
  confirmed?: boolean;
  approved?: Array<{ profileOperationId: string; publicNameOnly: boolean }>;
  previewDigest?: string;
}
const examples = new WeakMap<object, Map<string, Example>>();
const ids = Array.from({ length: 12 }, (_, index) => "fd0507ec-a7db-45f2-96d7-" + String(2000 - index).padStart(12, "0"));

function sample(index: number, clock: number): ProfileCandidate {
  const item = { operationId: ids[index], action: "session.create" as const, authorizedAtMs: clock - (index + 1) * 60000 };
  if (index === 1) return { ...item, status: "missing" };
  if (index === 2) return { ...item, status: "unavailable" };
  const name = index === 0 ? "Dev · Atlas sample" : index === 10 ? "Dev · Beacon build" : "Dev · Preview " + index;
  return { ...item, status: "matches", name };
}

export async function publicProfilesFixture(args: Record<string, unknown>, state: { generation: string }) {
  const query = new URLSearchParams(location.search);
  const { generation, subscriptionId, profile: { request } } = args.request as {
    generation: string; subscriptionId: string;
    profile: { request: { context: string; taskId: string; dispatchId: string; command: FixtureCommand } };
  };
  const { context, dispatchId, taskId, command } = request;
  if (query.get("fleetFixture") !== "public-profiles" || generation !== state.generation || !subscriptionId || !context
    || !((taskId === "T-141" && dispatchId === "disp-141") || (taskId === "T-142" && dispatchId === "disp-142"))) throw new Error();
  const map = examples.get(state) ?? new Map<string, Example>();
  examples.set(state, map);
  const now = Date.now();
  const item: Example = map.get(taskId) ?? { started: now };
  map.set(taskId, item);
  const base = { context, generation, subscriptionId, taskId, dispatchId };
  const previous = item.offer;
  const receipt = item.receipt;
  if (receipt && receipt.state === "ready" && receipt.expiresAtMs <= now) {
    receipt.state = "expired";
    receipt.updatedAtMs = now;
  }
  if (command.type === "history") {
    const items = receipt ? [{ ...receipt }] : [];
    if (item.staleRead && items.length) items[0].state = "ready";
    item.staleRead = false;
    return { ...base, status: "history", items };
  }
  if (command.type === "cancel") {
    if (!receipt || receipt.state !== "ready" || receipt.operationId !== command.operationId) throw new Error();
    receipt.state = "revoked";
    receipt.updatedAtMs = now;
    item.staleRead = query.has("profileReceiptDrift");
    return { ...base, status: "revoked", operationId: receipt.operationId };
  }
  if (command.type === "dismiss") {
    if (previous?.context === context && previous.subscriptionId === subscriptionId
      && previous.review === command.review) delete item.offer;
    return { ...base, status: "dismissed", review: command.review };
  }
  if (receipt?.state === "ready") throw new Error();
  if (command.type === "list") {
    if (command.after !== null && command.after !== ids[9]) throw new Error();
    const more = !command.after && !query.has("namesEmpty");
    const indexes = command.after ? [10, 11] : more ? Array.from({ length: 10 }, (_, i) => i) : [];
    return { ...base, status: "profiles", after: command.after, more, items: indexes.map((i) => sample(i, item.started)) };
  }
  if (command.type === "reviewNames") {
    const choices = command.profileOperationIds;
    if (!choices || choices.length < 2 || choices.length > 8 || new Set(choices).size !== choices.length
      || query.has("namesEmpty")) throw new Error();
    const view: ProfileGroup = {
      ...base, status: "review", runId: "run-billing-1", agentId: taskId === "T-141" ? "Claude Code" : "Codex",
      review: crypto.randomUUID(), expiresAtMs: now + 60000,
      profiles: choices.map((profileOperationId) => {
        const index = ids.indexOf(profileOperationId);
        const row = sample(index, item.started);
        if (index < 0 || row.status !== "matches") throw new Error();
        return { name: row.name, profileOperationId, protocol: "Browser", developmentOnly: true, hasCredentials: false };
      }),
    };
    item.offer = view;
    if (query.has("namesSlow")) await new Promise((done) => window.setTimeout(done, 2400));
    return structuredClone(view);
  }
  if (!previous || previous.review !== command.review || previous.context !== context || previous.expiresAtMs <= now
    || previous.subscriptionId !== subscriptionId || query.has("namesChanged")) throw new Error();
  if (command.type === "check") return structuredClone(previous);
  const rows = command.approved;
  if (command.type !== "startNames" || command.confirmed !== true || rows?.length !== previous.profiles.length
    || rows.some((row, i) => row.profileOperationId !== previous.profiles[i].profileOperationId || row.publicNameOnly !== true)
    || await groupConsentDigest(previous) !== command.previewDigest || item.offer !== previous) throw new Error();
  delete item.offer;
  const operationId = crypto.randomUUID();
  const expiresAtMs = previous.expiresAtMs;
  item.receipt = { operationId, dispatchId, startedAtMs: now, updatedAtMs: now, expiresAtMs, state: "ready" };
  if (query.has("namesLost")) throw new Error();
  return { ...base, status: "started", review: previous.review, operationId,
    expiresAtMs: expiresAtMs - (query.has("profileReceiptDrift") ? 1 : 0) };
}
