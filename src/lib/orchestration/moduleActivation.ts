import { invoke } from "@tauri-apps/api/core";
import { fields, time, uuid } from "./workerOperation";

export const moduleActivationCapability = "plugin.ownerActivation";
export const imageReviewCapability = "plugin.ownerImageReview";
export const visioActivationCapability = "plugin.ownerVisioActivation";
export const wordActivationCapability = "plugin.ownerWordActivation";
export const pptActivationCapability = "plugin.ownerPptActivation";
export const pdfReviewCapability = "plugin.ownerPdfReview";
export const editorReviewCapabilities = {
  "taoffice-word": "plugin.ownerWordReview",
  "taoffice-ppt": "plugin.ownerPptReview",
  "taoffice-visio": "plugin.ownerVisioReview",
} as const;
export const moduleActivationCommand = "plugin_owner_activation";
export const modulePermission = "fs.readUserFile";

export const modulesForActivation = {
  "taoffice-image": { moduleId: "taomni-plugin-taoffice-image", name: "TaOffice Image", version: "0.2.5" },
  "taoffice-pdf": { moduleId: "taomni-plugin-taoffice-pdf", name: "TaOffice PDF", version: "0.3.47" },
  "taoffice-visio": { moduleId: "taomni-plugin-taoffice-visio", name: "TaOffice Visio", version: "0.4.11" },
  "taoffice-word": { moduleId: "taomni-plugin-taoffice-word", name: "TaOffice Word", version: "0.6.55" },
  "taoffice-ppt": { moduleId: "taomni-plugin-taoffice-ppt", name: "TaOffice PowerPoint", version: "0.3.65" },
} as const;

export type ActivationTarget = keyof typeof modulesForActivation;

export const targetAllowed = (value: unknown): value is ActivationTarget =>
  typeof value === "string" && Object.hasOwn(modulesForActivation, value);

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
export type DisableReview = Omit<ModuleReview, "status"> & { status: "reviewDisable" | "reviewDisableEditor" | "reviewDisablePdf" };
type Refusal = { status: "exclusiveRequired" | "alreadyUsed" | "busy" };
type Deactivated = { status: "deactivated" | "deactivatedEditor" | "deactivatedPdf"; package: ModuleEvidence };
type Reply = ModuleReading | ModuleReview | Applied | { status: "cancelled" }
  | DisableReview | Refusal | Deactivated | { status: "cancelledDisable" | "cancelledDisableEditor" | "cancelledDisablePdf" };

type Command = { type: "inspect" | "review" | "cancel" | "reviewDisable" | "cancelDisable"
    | "reviewDisableEditor" | "cancelDisableEditor" | "reviewDisablePdf" | "cancelDisablePdf" }
  | { type: "disable" | "disableEditor" | "disablePdf"; approval: {
    evidence: ModuleEvidence & { confirmation: string; confirmed: true };
    exclusiveSession: true;
    preserveData: true;
  } }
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
  const owner = { ...binding };
  const reply = await invoke<{ binding: ActivationBinding; result: Reply }>(moduleActivationCommand, {
    request: { binding: { ...binding }, command },
  });
  if (!fields(reply, 2) || !exactBinding(owner, reply.binding) || !exactBinding(owner, binding)) throw new Error();
  return reply.result;
}

function reading(binding: ActivationBinding, reply: Reply): ModuleReading {
  if (reply.status === "unavailable" && fields(reply, 1)) return reply;
  if ((reply.status === "enabled" || reply.status === "disabled")
    && fields(reply, 2) && reviewed(binding, reply.package)) return reply;
  throw new Error();
}

function reviewValid(
  binding: ActivationBinding, reply: ModuleReview | DisableReview, purpose: "review" | DisableReview["status"] = "review",
) {
  const now = Date.now();
  return fields(reply, 4) && reply.status === purpose && uuid(reply.confirmation)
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

// A PDF package is already known to older clients for activation. Its
// consent, cancellation and readback stay separate from earlier commands.
const disableCommands = {
  image: { review: "reviewDisable", cancel: "cancelDisable", cancelled: "cancelledDisable", apply: "disable", done: "deactivated" },
  editor: { review: "reviewDisableEditor", cancel: "cancelDisableEditor", cancelled: "cancelledDisableEditor",
    apply: "disableEditor", done: "deactivatedEditor" },
  pdf: { review: "reviewDisablePdf", cancel: "cancelDisablePdf", cancelled: "cancelledDisablePdf",
    apply: "disablePdf", done: "deactivatedPdf" },
} as const;
type Family = keyof typeof disableCommands;

function requireDisable(binding: ActivationBinding, family: Family) {
  if (!valid(binding)) throw new Error();
  const allowed = family === "editor" ? Object.hasOwn(editorReviewCapabilities, binding.module)
    : binding.module === (family === "image" ? "taoffice-image" : "taoffice-pdf");
  if (!allowed) throw new Error();
  return disableCommands[family];
}

async function requestDisable(
  binding: ActivationBinding, family: Family,
): Promise<DisableReview | Refusal | ModuleReading> {
  const type = requireDisable(binding, family).review;
  const reply = await request(binding, { type });
  if (reply.status === type && reviewValid(binding, reply, type)) return reply;
  if ((reply.status === "exclusiveRequired" || reply.status === "alreadyUsed" || reply.status === "busy")
    && fields(reply, 1)) return reply;
  if (reply.status === "disabled" || reply.status === "unavailable") return reading(binding, reply);
  throw new Error();
}

export const reviewImageDisable = (binding: ActivationBinding) => requestDisable(binding, "image");
export const reviewEditorDisable = (binding: ActivationBinding) => requestDisable(binding, "editor");
export const reviewPdfDisable = (binding: ActivationBinding) => requestDisable(binding, "pdf");

async function cancelDisable(binding: ActivationBinding, family: Family) {
  const commands = requireDisable(binding, family);
  const reply = await request(binding, { type: commands.cancel });
  if (!fields(reply, 1) || reply.status !== commands.cancelled) throw new Error();
}

export const cancelImageDisable = (binding: ActivationBinding) => cancelDisable(binding, "image");
export const cancelEditorDisable = (binding: ActivationBinding) => cancelDisable(binding, "editor");
export const cancelPdfDisable = (binding: ActivationBinding) => cancelDisable(binding, "pdf");

async function commitDisable(
  family: Family, binding: ActivationBinding, review: DisableReview, exclusiveSession: boolean, preserveData: boolean,
): Promise<Deactivated> {
  const commands = requireDisable(binding, family);
  if (exclusiveSession !== true || preserveData !== true || !reviewValid(binding, review, commands.review)) throw new Error();
  const expected = { ...review.package };
  const reply = await request(binding, {
    type: commands.apply,
    approval: {
      evidence: { ...expected, confirmation: review.confirmation, confirmed: true },
      exclusiveSession, preserveData,
    },
  });
  if (!fields(reply, 2) || reply.status !== commands.done
    || !reviewed(binding, reply.package) || !sameModule(expected, reply.package)) throw new Error();
  return reply;
}

export function disableImage(
  binding: ActivationBinding, review: DisableReview, exclusiveSession: boolean, preserveData: boolean,
) {
  return commitDisable("image", binding, review, exclusiveSession, preserveData);
}

export function disableEditor(
  binding: ActivationBinding, review: DisableReview, exclusiveSession: boolean, preserveData: boolean,
) {
  return commitDisable("editor", binding, review, exclusiveSession, preserveData);
}

export function disablePdf(
  binding: ActivationBinding, review: DisableReview, exclusiveSession: boolean, preserveData: boolean,
) {
  return commitDisable("pdf", binding, review, exclusiveSession, preserveData);
}
