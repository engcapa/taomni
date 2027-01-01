// Renderer examples only. No executable discovery, host trust or model activity.
import type { OrchestrationResponse, OrchestrationSubscriptionSnapshot } from "../../lib/orchestration/ipc";

interface Active {
  operationId: string;
  reviewId: string;
  stop?: () => void;
}

interface Example {
  generation: string;
  subscriptionId: string;
  active?: Active;
  fenced?: boolean;
}

let session: Example | null = null;
const selected = () => new URLSearchParams(location.search).get("fleetFixture") === "cline-acp";
const digest = "5a".repeat(32);
const programRef = "ec".repeat(32);

export function resetClineProbe() {
  session?.active?.stop?.();
  session = null;
}

export function withClineProbe(snapshot: OrchestrationSubscriptionSnapshot) {
  if (!selected()) return snapshot;
  resetClineProbe();
  session = { generation: snapshot.generation, subscriptionId: "sub-" + crypto.randomUUID().replaceAll("-", "") };
  return {
    ...snapshot,
    subscriptionId: session.subscriptionId,
    windowLabel: "main",
    capabilities: ["run.tools", "run.plan", "provider.clineAcpProbe"],
  };
}

export function clineProbeExample(
  command: string, params: Record<string, unknown>, requestId: string, seq: number,
): OrchestrationResponse | Promise<OrchestrationResponse> | undefined {
  const own = session;
  if (!own || !selected()) return;
  const mode = new URLSearchParams(location.search).get("cline");
  const ok = (result: Record<string, unknown>) => ({ ok: true, requestId, seq: String(seq), result });
  if (command === "agent.catalog") return ok({ agents: [
    { id: "cline", name: "Cline", tier: "tier3", transport: "pty",
      support: "unverified", executionBoundary: "not_dispatchable" },
  ] });
  if (command !== "platform.probe") return;
  if (!Object.hasOwn(params, "clineAcp")) {
    return ok({ probe: {
      platform: "linux-x86_64", evidenceVersion: "example-only", processTreeControl: "unverified",
      filesystemSandbox: mode === "readonly" ? "unverified" : "supported",
      networkIsolation: mode === "isolation" ? "unverified" : "supported",
    }, ...(mode === "mounts" || mode === "readonly" ? {
      mounts: { worktree: true, hidden: true, readOnly: mode === "mounts", cleaned: true },
    } : {}) });
  }

  const denied = { ok: false, requestId };
  const { operationId, generation, subscriptionId } = params;
  if (typeof operationId !== "string" || generation !== own.generation || subscriptionId !== own.subscriptionId
    || !params.clineAcp || typeof params.clineAcp !== "object") return denied;
  const action = params.clineAcp as Record<string, unknown>;
  const context = { operationId, generation, subscriptionId };
  const reply = (status: string) => ok({ ...context, status });

  if (action.action === "review") {
    if (own.fenced) return reply("quarantined");
    if (mode === "mismatch") return reply("programMismatch");
    if (mode === "unconfigured") return reply("unconfigured");
    if (own.active?.stop) return reply("busy");
    const reviewId = crypto.randomUUID();
    own.active = { operationId, reviewId };
    return ok({ ...context, status: "review", review: {
      reviewId, programRef, package: "@cline/cli-linux-x64", version: "3.0.65",
      agentName: "cline", sha256: digest, bytes: 151000000, validForMs: 90000,
    } });
  }
  const active = own.active;
  if (action.action === "cancel") {
    if (!active || active.operationId !== operationId) return reply("notActive");
    own.active = undefined;
    active.stop?.();
    return reply(active.stop ? "cancelRequested" : "discarded");
  }
  if (action.action !== "open" || !active || active.operationId !== operationId || active.stop
    || action.reviewId !== active.reviewId || action.programRef !== programRef || action.approved !== true
    || typeof action.checkPlan !== "boolean") return denied;
  const proof = (stage: string, exit: string, loadSession: boolean | null, planMode: string | null) =>
    ok({ ...context, status: "completed", receipt: {
      reviewId: active.reviewId, programRef: mode === "stale" ? "e0".repeat(32) : programRef,
      checkPlan: action.checkPlan, observation: { stage, exit, loadSession, planMode },
    } });
  if (mode === "cancel") return new Promise((resolve) => {
    const timer = setTimeout(() => {
      own.active = undefined;
      resolve(proof("timedOut", "failed", null, null));
    }, 60000);
    active.stop = () => {
      clearTimeout(timer);
      resolve(proof("cancelled", "clean", null, null));
    };
  });
  own.active = undefined;
  if (mode === "unknown") {
    own.fenced = true;
    return proof("exitUnconfirmed", "unconfirmed", null, null);
  }
  if (mode === "auth") return proof("authenticationRequired", "clean", false, null);
  if (mode === "changed") return proof("programChanged", "notStarted", null, null);
  if (mode === "identity") return proof("identityMismatch", "failed", null, null);
  return proof("opened", "clean", true, action.checkPlan ? mode === "ack" ? "acknowledged" : "confirmed" : "notRequested");
}
