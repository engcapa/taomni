import { invoke } from "@tauri-apps/api/core";
import { fields, time, uuid } from "./workerOperation";

export const moduleActivationCapability = "plugin.ownerActivation";
export const moduleActivationCommand = "plugin_owner_activation";
export const modulePermission = "fs.readUserFile";

export const modulesForActivation = {
  "taoffice-image": { moduleId: "taomni-plugin-taoffice-image", name: "TaOffice Image", version: "0.2.4" },
  "taoffice-pdf": { moduleId: "taomni-plugin-taoffice-pdf", name: "TaOffice PDF", version: "0.3.46" },
} as const;

export type ActivationTarget = keyof typeof modulesForActivation;

export const targetAllowed = (value: unknown): value is ActivationTarget =>
  value === "taoffice-image" || value === "taoffice-pdf";

export interface ActivationBinding {
  module: ActivationTarget;
  generation: string;
  subscriptionId: string;
  operation: string;
}

export interface ModuleEvidence {
  moduleId: string;
  version: string;
  archiveSha256: string;
  permission: typeof modulePermission;
}

export interface ModuleReview {
  status: "review";
  package: ModuleEvidence;
  expiresAtMs: number;
  confirmation: string;
}

export type ModuleReading = { status: "enabled" | "disabled"; package: ModuleEvidence } | { status: "unavailable" };
type Applied = { status: "activated"; package: ModuleEvidence };
type Reply = ModuleReading | ModuleReview | Applied | { status: "cancelled" };

type Command = { type: "inspect" | "review" | "cancel" }
  | { type: "enable"; approval: ModuleEvidence & { confirmation: string; confirmed: true } };

export function nextActivation(generation: string, subscriptionId: string, module: ActivationTarget): ActivationBinding {
  return { generation, subscriptionId, module, operation: crypto.randomUUID() };
}

function valid(binding: ActivationBinding) {
  return fields(binding, 4) && targetAllowed(binding.module) && uuid(binding.operation)
    && typeof binding.generation === "string" && binding.generation.length > 0 && binding.generation.length <= 256
    && !/[\s\p{Cc}\p{Cf}\p{Cs}]/u.test(binding.generation)
    && typeof binding.subscriptionId === "string"
    && /^sub-[0-9a-f]{12}4[0-9a-f]{3}[89ab][0-9a-f]{15}$/.test(binding.subscriptionId);
}

function exactBinding(expected: ActivationBinding, result: ActivationBinding) {
  return valid(result) && expected.module === result.module && expected.operation === result.operation
    && expected.generation === result.generation && expected.subscriptionId === result.subscriptionId;
}

function reviewed(binding: ActivationBinding, evidence: ModuleEvidence) {
  const known = modulesForActivation[binding.module];
  return fields(evidence, 4) && evidence.moduleId === known.moduleId && evidence.version === known.version
    && evidence.permission === modulePermission && typeof evidence.archiveSha256 === "string"
    && /^[0-9a-f]{64}$/.test(evidence.archiveSha256);
}

export function sameModule(left: ModuleEvidence, right: ModuleEvidence) {
  return left.moduleId === right.moduleId && left.version === right.version
    && left.archiveSha256 === right.archiveSha256 && left.permission === right.permission;
}

async function request(binding: ActivationBinding, command: Command): Promise<Reply> {
  if (!valid(binding)) throw new Error();
  const reply = await invoke<{ binding: ActivationBinding; result: Reply }>(moduleActivationCommand, {
    request: { binding: { ...binding }, command },
  });
  if (!fields(reply, 2) || !exactBinding(binding, reply.binding)) throw new Error();
  return reply.result;
}

function reading(binding: ActivationBinding, reply: Reply): ModuleReading {
  if (reply.status === "unavailable" && fields(reply, 1)) return reply;
  if ((reply.status === "enabled" || reply.status === "disabled")
    && fields(reply, 2) && reviewed(binding, reply.package)) return reply;
  throw new Error();
}

function reviewValid(binding: ActivationBinding, reply: ModuleReview) {
  const now = Date.now();
  return fields(reply, 4) && reply.status === "review" && uuid(reply.confirmation)
    && time(reply.expiresAtMs) && reply.expiresAtMs > now && reply.expiresAtMs <= now + 60_000
    && reviewed(binding, reply.package);
}

export async function inspectModule(binding: ActivationBinding) {
  return reading(binding, await request(binding, { type: "inspect" }));
}

export async function reviewModule(binding: ActivationBinding): Promise<ModuleReview | ModuleReading> {
  const reply = await request(binding, { type: "review" });
  if (reply.status !== "review") return reading(binding, reply);
  if (!reviewValid(binding, reply)) throw new Error();
  return reply;
}

export async function cancelModuleReview(binding: ActivationBinding) {
  const reply = await request(binding, { type: "cancel" });
  if (!fields(reply, 1) || reply.status !== "cancelled") throw new Error();
}

export async function enableModule(binding: ActivationBinding, review: ModuleReview, consent: boolean): Promise<Applied> {
  if (consent !== true || !valid(binding) || !reviewValid(binding, review)) throw new Error();
  const reply = await request(binding, {
    type: "enable",
    approval: { confirmation: review.confirmation, ...review.package, confirmed: true },
  });
  if (!fields(reply, 2) || reply.status !== "activated" || !reviewed(binding, reply.package)
    || !sameModule(reply.package, review.package)) throw new Error();
  return reply;
}
