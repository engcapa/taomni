import { orchestrationRequest } from "./ipc";

export const clineCapability = "provider.clineAcpProbe";
export const clinePackage = "@cline/cli-linux-x64";
export const clineVersion = "3.0.65";

export interface ClineOperation {
  generation: string;
  subscriptionId: string;
  operationId: string;
}

export interface ClineReview {
  reviewId: string;
  programRef: string;
  package: typeof clinePackage;
  version: typeof clineVersion;
  agentName: string;
  sha256: string;
  bytes: number;
  validForMs: 90000;
}

const stages = [
  "programChanged", "isolationFailed", "launchFailed", "cancelled", "timedOut", "protocolMismatch",
  "identityMismatch", "sessionDenied", "authenticationRequired", "opened", "exitFailed", "exitUnconfirmed",
] as const;
const modes = ["notRequested", "notOffered", "alreadyPlan", "acknowledged", "confirmed", "refused"] as const;
const exits = ["notStarted", "clean", "failed", "unconfirmed"] as const;
type Mode = typeof modes[number];
type Exit = typeof exits[number];
type Stage = typeof stages[number];

export interface ClineObservation {
  stage: Stage;
  exit: Exit;
  loadSession: boolean | null;
  planMode: Mode | null;
}

const availability = ["busy", "cancelled", "unconfigured", "programMismatch", "readTimeout", "quarantined"] as const;
const cancelled = ["discarded", "cancelRequested", "notActive", "quarantined"] as const;

export type ClineSignal = typeof availability[number] | typeof cancelled[number];

export type ClineReply =
  | { status: ClineSignal }
  | { status: "review"; review: ClineReview }
  | { status: "completed"; observation: ClineObservation };

export type ClineAction = { action: "review" } | { action: "cancel" } | {
  action: "open";
  reviewId: string;
  programRef: string;
  approved: true;
  checkPlan: boolean;
};

function oneOf<T extends string>(list: readonly T[], value: unknown): value is T {
  return typeof value === "string" && list.some((v) => v === value);
}

function object(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

function exact(value: unknown, fields: string[]): value is Record<string, unknown> {
  return object(value) && Object.keys(value).length === fields.length && fields.every((key) => Object.hasOwn(value, key));
}

function digest(value: unknown): value is string {
  return typeof value === "string" && /^[a-f0-9]{64}$/.test(value) && !/^0+$/.test(value);
}

function validReview(v: unknown): v is ClineReview {
  return exact(v, ["reviewId", "programRef", "package", "version", "agentName", "sha256", "bytes", "validForMs"])
    && v.package === clinePackage && v.version === clineVersion
    && oneOf(["cline", "Cline", "cline-cli", "Cline CLI"], v.agentName)
    && typeof v.reviewId === "string" && /^[a-f\d]{8}-[a-f\d]{4}-4[a-f\d]{3}-[89ab][a-f\d]{3}-[a-f\d]{12}$/.test(v.reviewId)
    && digest(v.programRef) && digest(v.sha256) && v.programRef !== v.sha256
    && typeof v.bytes === "number" && Number.isSafeInteger(v.bytes) && v.bytes >= 120 && v.bytes <= 256 * 1024 * 1024
    && v.validForMs === 90000;
}

function validObservation(v: unknown, checkPlan: boolean): v is ClineObservation {
  if (!exact(v, ["stage", "exit", "loadSession", "planMode"])) return false;
  const { stage, exit, loadSession, planMode } = v;
  if (!oneOf(stages, stage) || !oneOf(exits, exit)) return false;
  if (stage === "opened") {
    return exit === "clean" && typeof loadSession === "boolean" && oneOf(modes, planMode)
      && checkPlan === (planMode !== "notRequested");
  }
  if (planMode !== null) return false;
  if (stage === "authenticationRequired" || stage === "sessionDenied") {
    return exit === "clean" && typeof loadSession === "boolean";
  }
  if (loadSession !== null) return false;
  if (stage === "exitUnconfirmed" || exit === "unconfirmed") {
    return stage === "exitUnconfirmed" && exit === "unconfirmed";
  }
  if (stage === "exitFailed") return exit === "failed";
  if (stage === "isolationFailed") return exit === "notStarted";
  if (stage === "timedOut" || stage === "protocolMismatch" || stage === "identityMismatch") {
    return exit !== "notStarted";
  }
  return true;
}

/** The renderer never accepts an old check, a raw peer message or an unrelated approval. */
export function clineReceipt(value: unknown, scope: ClineOperation, action: ClineAction): ClineReply | null {
  const common = ["generation", "subscriptionId", "operationId", "status"];
  if (!object(value) || value.generation !== scope.generation || value.subscriptionId !== scope.subscriptionId
    || value.operationId !== scope.operationId) return null;
  if (action.action === "cancel") {
    return exact(value, common) && oneOf(cancelled, value.status) ? { status: value.status } : null;
  }
  if (action.action === "review") {
    if (exact(value, common) && oneOf(availability, value.status)) return { status: value.status };
    return exact(value, [...common, "review"]) && value.status === "review" && validReview(value.review)
      ? { status: "review", review: { ...value.review } } : null;
  }
  if (!exact(value, [...common, "receipt"]) || value.status !== "completed") return null;
  const confirm = value.receipt;
  if (!exact(confirm, ["reviewId", "programRef", "checkPlan", "observation"])
    || confirm.reviewId !== action.reviewId || confirm.programRef !== action.programRef
    || confirm.checkPlan !== action.checkPlan || !validObservation(confirm.observation, action.checkPlan)) return null;
  return { status: "completed", observation: { ...confirm.observation } };
}

export async function requestCline(scope: ClineOperation, action: ClineAction): Promise<ClineReply | null> {
  try {
    const requestId = "cline-" + crypto.randomUUID();
    const reply = await orchestrationRequest<unknown>("platform.probe", { ...scope, clineAcp: action }, requestId);
    return reply.ok === true && reply.error == null && reply.requestId === requestId
      ? clineReceipt(reply.result, scope, action) : null;
  } catch {
    // IPC failures can contain local paths or text supplied by the provider.
    return null;
  }
}
