// Browser UI examples only. No native registry, file, permission, signature,
// plugin command or persistent module setting can be accessed here.
import type { OrchestrationSubscriptionSnapshot } from "../../lib/orchestration/ipc";
import type {
  ActivationBinding, ActivationTarget, ModuleEvidence, ModuleReview,
} from "../../lib/orchestration/moduleActivation";
import { loadStubVault } from "./vault";

interface Root { generation: string }
interface Example {
  root: Root;
  subscriptionId: string;
  enabled: Set<ActivationTarget>;
  seen: Set<string>;
  pending?: { key: string; review: ModuleReview };
  release?: () => void;
}
let sample: Example | undefined;

export function subscribeModuleExample(root: Root, snapshot: OrchestrationSubscriptionSnapshot) {
  sample?.release?.();
  snapshot.subscriptionId = "sub-" + crypto.randomUUID().replaceAll("-", "");
  snapshot.windowLabel = "main";
  snapshot.capabilities = ["plugin.ownerActivation"];
  snapshot.approvals = [];
  snapshot.questions = [];
  sample = { root, subscriptionId: snapshot.subscriptionId,
    enabled: sample?.root === root ? sample.enabled : new Set(), seen: new Set() };
}

function evidence(module: ActivationTarget): ModuleEvidence {
  const image = module === "taoffice-image";
  return {
    moduleId: image ? "taomni-plugin-taoffice-image" : "taomni-plugin-taoffice-pdf",
    version: image ? "0.2.4" : "0.3.46", permission: "fs.readUserFile",
    archiveSha256: (image ? "a" : "b").repeat(64),
  };
}

interface ExampleRequest {
  binding: ActivationBinding;
  command: { type: string; approval?: ModuleEvidence & { confirmed: boolean; confirmation: string } };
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
  if ((module !== "taoffice-pdf" && module !== "taoffice-image")
    || binding.subscriptionId !== session.subscriptionId || binding.generation !== session.root.generation) throw new Error();
  const key = JSON.stringify(binding);
  const item = evidence(module);
  const now = Date.now();
  if (session.pending && session.pending.review.expiresAtMs <= now) delete session.pending;
  if (command.type === "cancel") {
    if (session.pending?.key === key) {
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
  if (!approval || !approval.confirmed || approval.confirmation !== review.confirmation
    || item.archiveSha256 !== approval.archiveSha256 || item.moduleId !== approval.moduleId
    || item.version !== approval.version || item.permission !== approval.permission || mode === "blocked") throw new Error();
  session.enabled.add(module);
  if (mode === "lost") throw new Error();
  if (mode === "mismatch") item.archiveSha256 = "f".repeat(64);
  return { binding, result: { status: "activated", package: item } };
}
