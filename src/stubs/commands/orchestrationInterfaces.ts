// Browser-only synthetic counts. Never enumerate a browser or host API.
import type { OrchestrationSubscriptionSnapshot } from "../../lib/orchestration/ipc";
import { loadStubVault } from "./vault";

type Session = { generation: string };
type Pending = { review: string; expiresAtMs: number; last?: number; remaining: number };
type ReviewState = {
  subscriptionId: string;
  pending?: Pending;
  release?: () => void;
  delayed: boolean;
};
const states = new WeakMap<Session, ReviewState>();

export function subscribeInterfaceFixture(owner: Session, snapshot: OrchestrationSubscriptionSnapshot) {
  states.get(owner)?.release?.();
  const subscriptionId = "sub-" + crypto.randomUUID().replaceAll("-", "");
  states.set(owner, { subscriptionId, delayed: false });
  snapshot.subscriptionId = subscriptionId;
  snapshot.windowLabel = "main";
  snapshot.settings.interfaceSummary = loadStubVault().state === "unlocked";
}

export function forgetInterfaceFixture(owner: Session, id: unknown) {
  const session = states.get(owner);
  if (session && session.subscriptionId === id) {
    states.delete(owner);
    session.release?.();
  }
}

function exact(value: unknown, size: number): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value) && Object.keys(value).length === size;
}

export function interfaceFixture(owner: Session, params: Record<string, unknown>, requestId: string) {
  const query = new URLSearchParams(location.search);
  const mode = query.get("interfacesMode");
  const session = states.get(owner);
  const cmd = params.command;
  const failed = (messageKey = "orch.error.interfacesUnavailable") => ({
    ok: false, requestId, error: { code: "TOOL_UNAVAILABLE", retryable: false, messageKey },
  });
  if (query.get("fleetFixture") !== "interface-summary" || !session || !exact(params, 4)
    || params.action !== "nettools.interface_summary" || params.generation !== owner.generation
    || session.subscriptionId !== params.subscriptionId || loadStubVault().state !== "unlocked") return failed();
  const bound = { action: "nettools.interface_summary", generation: owner.generation, subscriptionId: session.subscriptionId };
  const now = Date.now();
  if (exact(cmd, 1) && cmd.type === "review") {
    session.release?.();
    const pending = { review: crypto.randomUUID(), expiresAtMs: now + 30000, remaining: 9 };
    session.pending = pending;
    return { ok: true, requestId, result: { ...bound, review: pending.review, expiresAtMs: pending.expiresAtMs,
      limit: 64, intervalMs: 3000, checkLimit: 9 } };
  }
  const pending = session.pending;
  if (!pending || !(exact(cmd, 2) || exact(cmd, 4)) || pending.review !== cmd.review) return failed();
  const { review, expiresAtMs } = pending;
  if (cmd.type === "cancel" && exact(cmd, 2)) {
    session.pending = undefined;
    session.release?.();
    return { ok: true, requestId, result: { ...bound, review, cancelled: true } };
  }
  if (expiresAtMs <= now) return failed();
  if (cmd.type === "summarize" && exact(cmd, 4) && cmd.confirmed === true && cmd.compareWhileVisible === true
    && pending.last === undefined) {
    pending.last = now;
    if (!session.delayed && query.get("interfacesWait") === "1") {
      session.delayed = true;
      return new Promise((resolve) => {
        session.release = () => {
          session.release = undefined;
          resolve(failed());
        };
      });
    }
    if (mode === "unavailable" || mode === "limit") {
      session.pending = undefined;
      return failed(mode === "limit" ? "orch.error.interfacesLimit" : undefined);
    }
    const counts = {
      enabled: 0, disabled: 0, up: 0, down: 0, lowerLayerDown: 0, dormant: 0, testing: 0, notPresent: 0, unknown: 0,
    };
    if (mode !== "empty") counts.disabled = 2;
    if (mode !== "empty" && mode !== "disabled") {
      counts.enabled = mode === "invalid" ? 3 : 4;
      counts.up = 2;
      counts.lowerLayerDown = 1;
      counts.unknown = 1;
    }
    return { ok: true, requestId, result: { ...bound, review, expiresAtMs, counts } };
  }
  if (cmd.type === "check" && exact(cmd, 2) && pending.last !== undefined && now - pending.last >= 3000
    && pending.remaining > 0 && !session.release) {
    if (mode === "changed") {
      session.pending = undefined;
      return failed("orch.error.interfacesChanged");
    }
    pending.last = now;
    pending.remaining--;
    return { ok: true, requestId, result: { ...bound, review, expiresAtMs,
      current: true, checksLeft: pending.remaining } };
  }
  return failed();
}
