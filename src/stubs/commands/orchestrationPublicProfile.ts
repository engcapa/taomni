// Renderer examples only. No desktop database or Worker connection.
import {
  nameConsentDigest, type ProfileCandidate, type ProfileReceipt, type PublicNameOffer,
} from "../../lib/orchestration/publicProfile";

interface Example {
  staleRead?: boolean;
  review?: PublicNameOffer;
  pending?: ProfileReceipt;
}
const samples = new WeakMap<object, Map<string, Example>>();
const ids = Array.from({ length: 12 }, (_, i) => "fd0507ec-a7db-45f2-96d7-" + String(1000 - i).padStart(12, "0"));

function sample(i: number): ProfileCandidate {
  const row = { operationId: ids[i], action: "session.create" as const, authorizedAtMs: Date.now() - (i + 1) * 60000 };
  if (i === 1) return { ...row, status: "missing" };
  if (i === 2) return { ...row, status: "unavailable" };
  return { ...row, status: "matches", name: i === 0 ? "Dev · Atlas sandbox" : "Dev · Local sample " + i };
}

export async function publicProfileFixture(args: Record<string, unknown>, state: { generation: string }) {
  const query = new URLSearchParams(location.search);
  const { generation, subscriptionId, profile: { request } } = args.request as {
    generation: string; subscriptionId: string; profile: { request: {
      context: string; taskId: string; dispatchId: string;
      command: { type: string; after?: string | null; profileOperationId?: string; review?: string | null;
        confirmed?: boolean; publicNameOnly?: boolean; previewDigest?: string; operationId?: string };
    } };
  };
  const { context, dispatchId, taskId, command } = request;
  if (query.get("fleetFixture") !== "public-profile" || generation !== state.generation || !subscriptionId || !context
    || !((taskId === "T-141" && dispatchId === "disp-141") || (taskId === "T-142" && dispatchId === "disp-142"))) throw new Error();
  const map = samples.get(state) ?? new Map<string, Example>();
  samples.set(state, map);
  const example: Example = map.get(taskId) ?? {};
  map.set(taskId, example);
  const base = { context, generation, subscriptionId, taskId, dispatchId };
  const prior = example.review;
  const receipt = example.pending;
  const now = Date.now();
  if (receipt && receipt.state === "ready" && receipt.expiresAtMs <= now) {
    receipt.state = "expired";
    receipt.updatedAtMs = now;
  }
  if (command.type === "history") {
    const items = receipt ? [{ ...receipt }] : [];
    if (example.staleRead && items.length) items[0].state = "ready";
    example.staleRead = false;
    return { ...base, status: "history", items };
  }
  if (command.type === "cancel") {
    if (!receipt || receipt.state !== "ready" || receipt.operationId !== command.operationId) throw new Error();
    receipt.state = "revoked";
    receipt.updatedAtMs = now;
    example.staleRead = query.has("profileReceiptDrift");
    return { ...base, status: "revoked", operationId: receipt.operationId };
  }
  if (command.type === "dismiss") {
    if (prior?.context === context && prior.subscriptionId === subscriptionId
      && (!command.review || command.review === prior.review)) delete example.review;
    return { ...base, status: "dismissed", review: command.review };
  }
  if (receipt?.state === "ready") throw new Error();
  if (command.type === "list") {
    if (command.after !== null && command.after !== ids[9]) throw new Error();
    const more = !command.after && !query.has("profileEmpty");
    const indexes = command.after ? [10, 11] : more ? Array.from({ length: 10 }, (_, i) => i) : [];
    return { ...base, status: "profiles", after: command.after, more, items: indexes.map(sample) };
  }
  if (command.type === "review") {
    const n = ids.indexOf(command.profileOperationId ?? "");
    if (n < 0 || query.has("profileEmpty")) throw new Error();
    const chosen = sample(n);
    if (chosen.status !== "matches") throw new Error();
    const view: PublicNameOffer = {
      ...base, status: "review", runId: "run-billing-1", agentId: taskId === "T-141" ? "Claude Code" : "Codex",
      review: crypto.randomUUID(), profileOperationId: chosen.operationId, expiresAtMs: now + 60000,
      projection: { name: chosen.name, protocol: "Browser", developmentOnly: true, hasCredentials: false },
    };
    example.review = view;
    if (query.has("profileSlow")) await new Promise((done) => window.setTimeout(done, 6000));
    return structuredClone(view);
  }
  if (!prior || prior.review !== command.review || prior.context !== context || prior.expiresAtMs <= now
    || prior.subscriptionId !== subscriptionId || query.has("profileChanged")) throw new Error();
  if (command.type === "check") return structuredClone(prior);
  if (command.type !== "start" || command.confirmed !== true || command.publicNameOnly !== true
    || command.profileOperationId !== prior.profileOperationId || await nameConsentDigest(prior) !== command.previewDigest
    || example.review !== prior) throw new Error();
  delete example.review;
  const operationId = crypto.randomUUID();
  const expiresAtMs = prior.expiresAtMs;
  example.pending = { operationId, dispatchId, startedAtMs: now, updatedAtMs: now, expiresAtMs, state: "ready" };
  if (query.has("profileLost")) throw new Error();
  return { ...base, status: "started", review: prior.review, operationId,
    expiresAtMs: expiresAtMs - (query.has("profileReceiptDrift") ? 1 : 0) };
}
