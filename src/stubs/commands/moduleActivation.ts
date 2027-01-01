// Browser UI examples only. No native registry, file, permission, signature,
// plugin command or persistent module setting can be accessed here.
import type { OrchestrationSubscriptionSnapshot } from "../../lib/orchestration/ipc";
import type {
  ActivationBinding, ActivationTarget, DisableReview, ModuleEvidence, ModuleReview,
} from "../../lib/orchestration/moduleActivation";
import { loadStubVault } from "./vault";

interface Root { generation: string }
interface Example {
  root: Root;
  subscriptionId: string;
  enabled: Set<ActivationTarget>;
  seen: Set<string>;
  pending?: { key: string; review: ModuleReview | DisableReview };
  release?: () => void;
}
let sample: Example | undefined;
const editors = [
  ["taoffice-word", "wordReview", "wordDisable", "plugin.ownerWordReview"],
  ["taoffice-ppt", "pptReview", "pptDisable", "plugin.ownerPptReview"],
  ["taoffice-visio", "visioReview", "visioDisable", "plugin.ownerVisioReview"],
] as const;

export function subscribeModuleExample(root: Root, snapshot: OrchestrationSubscriptionSnapshot) {
  sample?.release?.();
  snapshot.subscriptionId = "sub-" + crypto.randomUUID().replaceAll("-", "");
  snapshot.windowLabel = "main";
  const options = new URLSearchParams(window.location.search);
  const image = options.has("imageReview");
  snapshot.capabilities = image ? ["plugin.ownerActivation", "plugin.ownerImageReview"] : ["plugin.ownerActivation"];
  if (options.has("visioReview")) snapshot.capabilities.push("plugin.ownerVisioActivation");
  if (options.has("wordReview")) snapshot.capabilities.push("plugin.ownerWordActivation");
  if (options.has("pptReview")) snapshot.capabilities.push("plugin.ownerPptActivation");
  const enabled = new Set<ActivationTarget>(image ? ["taoffice-image"] : []);
  if (options.has("pdfDisable")) {
    snapshot.capabilities.push("plugin.ownerPdfReview");
    enabled.add("taoffice-pdf");
  }
  for (const [slug, activation, review, capability] of editors) {
    if (!options.has(activation) || !options.has(review)) continue;
    snapshot.capabilities.push(capability);
    enabled.add(slug);
  }
  snapshot.approvals = [];
  snapshot.questions = [];
  sample = { root, subscriptionId: snapshot.subscriptionId,
    enabled: sample?.root === root ? sample.enabled : enabled, seen: new Set() };
}

function evidence(module: ActivationTarget): ModuleEvidence {
  if (module === "taoffice-visio") return {
    moduleId: "taomni-plugin-taoffice-visio", version: "0.4.11", permission: "fs.readUserFile",
    archiveSha256: "c".repeat(64),
  };
  if (module === "taoffice-word") return {
    moduleId: "taomni-plugin-taoffice-word", version: "0.6.55", permission: "fs.readUserFile",
    archiveSha256: "d".repeat(64),
  };
  if (module === "taoffice-ppt") return {
    moduleId: "taomni-plugin-taoffice-ppt", version: "0.3.65", permission: "fs.readUserFile",
    archiveSha256: "e".repeat(64),
  };
  const image = module === "taoffice-image";
  return {
    moduleId: image ? "taomni-plugin-taoffice-image" : "taomni-plugin-taoffice-pdf",
    version: image ? "0.2.5" : "0.3.47", permission: "fs.readUserFile",
    archiveSha256: (image ? "a" : "b").repeat(64),
  };
}

type Approval = ModuleEvidence & { confirmed: boolean; confirmation: string };

function accepted(proof: Approval | undefined, review: DisableReview | ModuleReview) {
  return proof?.confirmed === true && proof.confirmation === review.confirmation
    && review.package.archiveSha256 === proof.archiveSha256 && review.package.moduleId === proof.moduleId
    && review.package.version === proof.version && review.package.permission === proof.permission;
}

interface ExampleRequest {
  binding: ActivationBinding;
  command: { type: string; approval?: Approval | {
    evidence: Approval; exclusiveSession: boolean; preserveData: boolean;
  } };
}

export async function moduleActivationExample(args?: Record<string, unknown>): Promise<unknown> {
  const options = new URLSearchParams(window.location.search);
  const session = sample;
  const request = args?.request as ExampleRequest | undefined;
  if (!request || !session || options.get("fleetFixture") !== "module-activation"
    || loadStubVault().state !== "unlocked") throw new Error("Module activation requires the desktop app");
  const { binding, command } = request;
  const module = binding.module;
  const mode = options.get("activation");
  if ((module !== "taoffice-pdf" && module !== "taoffice-image"
      && !(module === "taoffice-visio" && options.has("visioReview"))
      && !(module === "taoffice-word" && options.has("wordReview"))
      && !(module === "taoffice-ppt" && options.has("pptReview")))
    || binding.subscriptionId !== session.subscriptionId || binding.generation !== session.root.generation) throw new Error();
  const key = JSON.stringify(binding);
  const item = evidence(module);
  const now = Date.now();
  if (session.pending && session.pending.review.expiresAtMs <= now) delete session.pending;
  const editor = ["reviewDisableEditor", "cancelDisableEditor", "disableEditor"].includes(command.type);
  const pdf = ["reviewDisablePdf", "cancelDisablePdf", "disablePdf"].includes(command.type);
  if (pdf || editor || command.type === "reviewDisable" || command.type === "cancelDisable" || command.type === "disable") {
    if (pdf && module !== "taoffice-pdf") throw new Error();
    const flag = pdf ? "pdfDisable" : editor ? editors.find(([slug]) => slug === module)?.[2]
      : module === "taoffice-image" ? "imageReview" : undefined;
    const example = flag ? options.get(flag) : null;
    if (example === null) throw new Error();
    const status = pdf ? "reviewDisablePdf" : editor ? "reviewDisableEditor" : "reviewDisable";
    if (command.type === "cancelDisable" || command.type === "cancelDisableEditor" || command.type === "cancelDisablePdf") {
      if (session.pending?.key === key && session.pending.review.status === status) {
        delete session.pending;
        session.release?.();
        delete session.release;
      }
      if (example === "cancel-lost") throw new Error();
      return { binding, result: { status: pdf ? "cancelledDisablePdf" : editor ? "cancelledDisableEditor" : "cancelledDisable" } };
    }
    if (!session.enabled.has(module)) throw new Error();
    if (command.type === status) {
      if (session.pending || session.seen.has(key)) throw new Error();
      session.seen.add(key);
      if (["exclusiveRequired", "alreadyUsed", "busy"].includes(example)) {
        return { binding, result: { status: example } };
      }
      if (example === "disabled") return { binding, result: { status: "disabled", package: item } };
      if (example === "changed") item.archiveSha256 = (editor ? "f" : "e").repeat(64);
      const review: DisableReview = { status, confirmation: crypto.randomUUID(),
        package: item, expiresAtMs: now + 60_000 };
      session.pending = { key, review };
      if (example === "pending") await new Promise<void>((release) => { session.release = release; });
      return { binding, result: review };
    }
    if (session.pending?.key !== key || session.pending.review.status !== status) throw new Error();
    const { approval } = command;
    const { review } = session.pending;
    delete session.pending;
    if (!approval || !("evidence" in approval) || approval.exclusiveSession !== true
      || approval.preserveData !== true || !accepted(approval.evidence, review) || example === "blocked") throw new Error();
    session.enabled.delete(module);
    if (example === "lost") throw new Error();
    if (example === "mismatch") item.archiveSha256 = (editor ? "f" : "e").repeat(64);
    return { binding, result: { status: pdf ? "deactivatedPdf" : editor ? "deactivatedEditor" : "deactivated", package: item } };
  }
  if (command.type === "cancel") {
    if (session.pending?.key === key && session.pending.review.status === "review") {
      delete session.pending;
      session.release?.();
      delete session.release;
    }
    if (mode === "cancel-lost") throw new Error();
    return { binding, result: { status: "cancelled" } };
  }
  if (mode === "unavailable") return { binding, result: { status: "unavailable" } };
  if (session.enabled.has(module) || mode === "enabled") {
    if (command.type === "enable") throw new Error();
    return { binding, result: { status: "enabled", package: item } };
  }
  if (command.type === "inspect") return { binding, result: { status: "disabled", package: item } };
  if (command.type === "review" && !session.pending && !session.seen.has(key)) {
    session.seen.add(key);
    if (mode === "changed") item.archiveSha256 = "f".repeat(64);
    const review: ModuleReview = { status: "review", confirmation: crypto.randomUUID(),
      package: item, expiresAtMs: now + 60_000 };
    session.pending = { key, review };
    if (mode === "pending") await new Promise<void>((release) => { session.release = release; });
    return { binding, result: review };
  }
  if (command.type !== "enable" || session.pending?.key !== key) throw new Error();
  const { approval } = command;
  const { review } = session.pending;
  delete session.pending;
  if (!approval || "evidence" in approval || review.status !== "review" || !accepted(approval, review)
    || item.archiveSha256 !== approval.archiveSha256 || mode === "blocked") throw new Error();
  session.enabled.add(module);
  if (mode === "lost") throw new Error();
  if (mode === "mismatch") item.archiveSha256 = "f".repeat(64);
  return { binding, result: { status: "activated", package: item } };
}
