// Browser renderer exercises only. These records cannot authorize a real
// Worker, browse a user's sessions, or attest to a delivery.
import { directoryDigest, isPurpose, type DirectoryOffer, type DirectoryReceipt } from "../../lib/orchestration/sessionDirectory";
import type { ProfileCandidate } from "../../lib/orchestration/publicProfileWire";

interface Plan {
  started: number;
  view?: DirectoryOffer;
  receipts: DirectoryReceipt[];
  pageMismatch?: number;
}
interface Item {
  profileOperationId: string;
  purpose: string;
  publicNameOnly?: boolean;
}
interface Command {
  type: string;
  after?: string | null;
  review?: string;
  operationId?: string;
  confirmed?: boolean;
  singleChoice?: boolean;
  targets?: Item[];
  approved?: Item[];
  previewDigest?: string;
}
const sessions = new WeakMap<object, Map<string, Plan>>();
const ids = Array.from({ length: 12 }, (_, index) => "ca455ef4-b017-415d-a927-" + String(4000 - index).padStart(12, "0"));

function row(index: number, opened: number): ProfileCandidate {
  const common = { operationId: ids[index], action: "session.create" as const, authorizedAtMs: opened - 60000 * (index + 1) };
  if (index === 1) return { ...common, status: "missing" };
  if (index === 2) return { ...common, status: "unavailable" };
  return { ...common, status: "matches",
    name: index === 0 ? "Dev · River UI" : index === 10 ? "Dev · Hill API" : "Dev · Lab " + index };
}

export async function sessionDirectoryFixture(args: Record<string, unknown>, state: { generation: string }) {
  const query = new URLSearchParams(location.search);
  const { generation, subscriptionId, profile } = args.request as {
    generation: string; subscriptionId: string;
    profile: { request: { context: string; taskId: string; dispatchId: string; command: Command } };
  };
  const { context, taskId, dispatchId, command } = profile.request;
  if (query.get("fleetFixture") !== "session-directory" || !subscriptionId || !context || generation !== state.generation
    || !((taskId === "T-141" && dispatchId === "disp-141") || (taskId === "T-142" && dispatchId === "disp-142"))) throw new Error();
  const map = sessions.get(state) ?? new Map<string, Plan>();
  sessions.set(state, map);
  const now = Date.now();
  const plan: Plan = map.get(taskId) ?? { started: now, receipts: [] };
  map.set(taskId, plan);
  const base = { context, taskId, dispatchId, generation, subscriptionId };
  const active = plan.receipts[0];
  if (active?.state === "ready" && now >= active.expiresAtMs) {
    active.state = "expired";
    active.updatedAtMs = now;
  }
  if (command.type === "history") {
    if (query.has("dirHistory")) throw new Error();
    const items = structuredClone(plan.receipts);
    if (items.length && plan.pageMismatch !== undefined) {
      items[0].pagesReleased = plan.pageMismatch;
      delete plan.pageMismatch;
    }
    return { ...base, status: "history", items };
  }
  if (command.type === "cancel") {
    if (active?.state !== "ready" || command.operationId !== active.operationId) throw new Error();
    active.state = "revoked";
    active.updatedAtMs = now;
    if (query.has("dirPageRollback") && active.pagesReleased === 2) plan.pageMismatch = 1;
    if (query.has("dirRevokeLost")) throw new Error();
    return { ...base, status: query.has("dirAckDrift") ? "cancelling" : "revoked", operationId: active.operationId };
  }
  const view = plan.view;
  if (command.type === "dismiss") {
    if (view && view.context === context && view.subscriptionId === subscriptionId
      && (!command.review || command.review === view.review)) delete plan.view;
    return { ...base, status: "dismissed", review: command.review };
  }
  if (active?.state === "ready") throw new Error();
  if (command.type === "list") {
    if (command.after !== null && command.after !== ids[9]) throw new Error();
    const more = !command.after && !query.has("dirEmpty");
    const indexes = command.after ? [10, 11] : more ? Array.from({ length: 10 }, (_, i) => i) : [];
    return { ...base, status: "profiles", after: command.after, items: indexes.map((i) => row(i, plan.started)), more };
  }
  if (command.type === "reviewDirectory") {
    const targets = command.targets;
    if (!targets || targets.length < 2 || targets.length > 8 || query.has("dirEmpty")
      || new Set(targets.map((r) => r.profileOperationId)).size !== targets.length
      || new Set(targets.map((r) => r.purpose)).size !== targets.length) throw new Error();
    const offer: DirectoryOffer = {
      ...base, status: "review", runId: "run-billing-1", agentId: taskId === "T-141" ? "Claude Code" : "Codex",
      review: crypto.randomUUID(), expiresAtMs: now + (query.has("dirShort") ? 1500 : 90000),
      profiles: targets.map(({ profileOperationId, purpose }) => {
        const index = ids.indexOf(profileOperationId);
        const source = row(index, plan.started);
        if (index < 0 || !isPurpose(purpose) || source.status !== "matches") throw new Error();
        return { profileOperationId, purpose, name: source.name, protocol: "Browser", developmentOnly: true, hasCredentials: false };
      }),
    };
    plan.view = offer;
    if (query.has("dirDelay")) await new Promise((resolve) => window.setTimeout(resolve, 2400));
    const result = structuredClone(offer);
    if (query.has("dirCorrupt")) result.profiles.reverse();
    return result;
  }
  if (!view || view.review !== command.review || view.subscriptionId !== subscriptionId || view.context !== context
    || view.expiresAtMs <= now || query.has("dirChanged")) throw new Error();
  if (command.type === "check") return structuredClone(view);
  const choices = command.approved;
  if (command.type !== "startDirectory" || !command.confirmed || !command.singleChoice || !choices
    || choices.length !== view.profiles.length || choices.some((item, i) => item.publicNameOnly !== true
      || item.purpose !== view.profiles[i].purpose || item.profileOperationId !== view.profiles[i].profileOperationId)
    || await directoryDigest(view) !== command.previewDigest || view !== plan.view) throw new Error();
  delete plan.view;
  const operationId = crypto.randomUUID();
  const consumed = query.has("dirConsumed");
  const released = query.has("dirPageRollback") && choices.length >= 3 ? 2 : consumed || query.has("dirPage") ? 1 : 0;
  plan.receipts.unshift({ dispatchId, operationId, startedAtMs: now, updatedAtMs: now, expiresAtMs: view.expiresAtMs,
    state: consumed ? "consumed" : "ready", pagesReleased: query.has("dirUnknownPages") ? null : released });
  if (query.has("dirPageOverrun")) plan.pageMismatch = Math.ceil(choices.length / 2) + 1;
  plan.receipts = plan.receipts.slice(0, 20);
  if (query.has("dirLost")) throw new Error();
  return { ...base, status: "started", operationId, review: view.review,
    expiresAtMs: view.expiresAtMs - (query.has("dirAckDrift") ? 1 : 0) };
}
