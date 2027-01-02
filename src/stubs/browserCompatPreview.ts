// Browser QA only. There is no native request, connection, hardware access,
// approval token or persistent session associated with this preview.
import type { BrowserPageRequest } from "../lib/browserPage";
import { isTauriRuntime } from "../lib/runtime";

export const scenarioKey = "taomni.preview.tao-browser.compat.v1";
export const moduleKey = "taomni.preview.modules.tao-browser.v1";

type Scenario = {
  enabled: true;
  saveMs?: number;
  resolveMs?: number;
  toolMs?: number;
  failWrite?: boolean;
  applicationRevision?: string;
  remotePrompt?: { revision: number; value: "always" | "askEachLaunch" };
  appProxy?: "direct" | "proxy" | "blocked";
  camera?: "denied" | "unsupported";
  microphone?: "denied" | "unsupported";
  screen?: "denied" | "unsupported";
  draftWindow?: "pending" | "failed";
  diagnostic?: "cancel" | "pending" | "ended" | "unsupported" | "failed";
  cleanupLocked?: boolean;
  tabs?: number;
  downloads?: number;
  transfers?: boolean;
  invalidPolicy?: boolean;
};
type Model = {
  hostInstance: string;
  revision: number;
  policyRevision: number;
  sandboxPreference: string;
  routeRevisions: Record<string, number>;
};
type Identity = { id: string; enabled: boolean; preferences: { network: Record<string, unknown> } };
type Rule = { id: string; origin: string; top: string; device: "camera" | "microphone" | "screen" };
type Session = {
  host: string;
  accepted: Map<string, string>;
  diagnostics: Map<string, string>;
  cleanup: number;
  denials: Map<string, Rule[]>;
  live: Map<string, { identityId: string; revoke: () => void }>;
};
let current: Session | undefined;

export function scenario(): Scenario | undefined {
  if (isTauriRuntime() || typeof __TAOMNI_BROWSER_FIXTURES__ === "undefined" || !__TAOMNI_BROWSER_FIXTURES__) return;
  try {
    const value = JSON.parse(localStorage.getItem(scenarioKey) ?? "null");
    if (value?.enabled === true) return value;
  } catch { /* Invalid scenarios never activate a working surface. */ }
}

export function changed() {
  window.dispatchEvent(new Event("browser-policy-changed"));
}

export function previewSession(state: Pick<Model, "hostInstance">) {
  if (current?.host !== state.hostInstance) {
    for (const stream of current?.live.values() ?? []) stream.revoke();
    current = { host: state.hostInstance, accepted: new Map(), diagnostics: new Map(),
      cleanup: 0, denials: new Map(), live: new Map() };
  }
  return current;
}

function binding(state: Model, id: string, config: Scenario, network: Record<string, unknown>) {
  return JSON.stringify([id, network.mode, state.routeRevisions[id] ?? 0,
    network.mode === "application" ? config.applicationRevision ?? "0" : undefined]);
}

export function reviewState(state: Model, item: Identity, config: Scenario) {
  const { id, preferences: { network } } = item;
  const preview = previewSession(state);
  const resolvedRoute = !item.enabled || network.mode === "reconfigure" ? "blocked"
    : network.mode === "manual" ? "proxy" : network.mode === "application" ? config.appProxy ?? "direct" : "direct";
  const tabs = [...preview.live.values()].filter((page) => page.identityId === id).length;
  const active = tabs || config.tabs;
  const key = binding(state, id, config, network);
  return {
    effectiveRoute: active ? resolvedRoute : "notRunning", resolvedRoute,
    reviewRequired: resolvedRoute !== "blocked" && (id === "private" || preview.accepted.get(id) !== key),
    routeRevision: state.routeRevisions[id] ?? 0, tabs: tabs + (config.tabs ?? 0), downloads: config.downloads ?? 0,
    actualSandbox: active ? "enabled" : "notRunning",
    reason: resolvedRoute === "blocked" ? network.mode === "application"
      ? "application-proxy-unavailable" : "custom-proxy-missing" : undefined,
    denials: preview.denials.get(id) ?? [],
  };
}

export function sessionEdit(state: Model, item: Identity, config: Scenario, edit: { action: string; id?: string }) {
  const session = previewSession(state);
  if (edit.action === "forgetDenial") {
    session.denials.set(item.id, (session.denials.get(item.id) ?? []).filter((rule) => rule.id !== edit.id));
  } else if (edit.action === "retryCleanup") {
    if (config.cleanupLocked) throw Error("browser-cleanup-pending");
    session.cleanup = 0;
  } else if (edit.action === "stopDiagnostic") {
    if (!edit.id || !session.diagnostics.delete(edit.id)) throw Error("browser-stale");
    if (config.cleanupLocked) session.cleanup++;
  } else return false;
  return true;
}

export function switched(state: Model, item: Identity, config: Scenario) {
  const session = previewSession(state);
  session.accepted.set(item.id, binding(state, item.id, config, item.preferences.network));
  for (const page of session.live.values()) if (page.identityId === item.id) page.revoke();
}

export function projected(state: Model, identities: Identity[], config: Scenario) {
  const session = previewSession(state);
  const allowed = config.diagnostic !== "unsupported";
  const caps = ["nativeDirect", "proxy", "webRtc", "webTransport", "devices", "display", "observation"];
  const available = { state: "available" };
  return {
    policyRevision: state.policyRevision, sandboxPreference: state.sandboxPreference, repairRequired: !!config.invalidPolicy && state.policyRevision === 0,
    diagnosticAvailable: allowed, applicationRevision: config.applicationRevision ?? "0",
    applicationRoute: config.appProxy ?? "direct", transportPolicy: "chromeDefault",
    diagnostics: {
      windows: [...session.diagnostics.entries()].map(([id, status]) => ({ id, status })),
      pendingCleanup: session.cleanup,
    },
    capabilities: {
      ...Object.fromEntries(caps.map((name) => [name, available])),
      camera: { state: config.camera ?? "unknown" }, microphone: { state: config.microphone ?? "unknown" },
      screen: { state: config.screen ?? "unknown" },
      sandboxDiagnostic: allowed ? { ...available, reason: "requires-confirmation" }
        : { state: "unsupported", reason: "signed-helper-sandbox-required" },
    },
    identities: Object.fromEntries(identities.map((item) => [item.id, reviewState(state, item, config)])),
  };
}

export function delay(ms: number | undefined) {
  return new Promise<void>((resolve) => setTimeout(resolve, Math.min(5000, Math.max(0, ms ?? 0))));
}

type Ticket = { host: string; id: string; address: string; revision: number; policy: number; key: string };
const reviews = new Map<string, Ticket>();
export function previewResolution(state: Model, item: Identity, config: Scenario, address: string, active?: string) {
  const status = reviewState(state, item, config);
  const result = { effective: status.resolvedRoute, routeRevision: status.routeRevision };
  if (!status.reviewRequired || (item.id === "private" && active &&
      previewSession(state).live.get(active)?.identityId === item.id)) return result;
  const id = crypto.randomUUID();
  if (reviews.size >= 32) reviews.clear();
  reviews.set(id, { host: state.hostInstance, id: item.id, address,
    revision: state.revision, policy: state.policyRevision, key: binding(state, item.id, config, item.preferences.network) });
  return { ...result, review: {
    id, previous: item.preferences.network.mode === "application" ? "application" : status.resolvedRoute,
    next: status.resolvedRoute, policyRevision: state.policyRevision, tabs: status.tabs, downloads: status.downloads,
  } };
}

export function acceptPreview(state: Model, item: Identity, config: Scenario, request: BrowserPageRequest) {
  const token = request.reviewId;
  const status = reviewState(state, item, config);
  const ticket = token && reviews.get(token);
  if (token) reviews.delete(token);
  const key = binding(state, item.id, config, item.preferences.network);
  if (request.revision !== state.revision || request.hostInstance !== state.hostInstance ||
      status.resolvedRoute === "blocked" || request.routeRevision !== status.routeRevision ||
      (status.reviewRequired && (!ticket || ticket.key !== key || ticket.id !== request.identityId ||
        ticket.host !== state.hostInstance || ticket.address !== request.address ||
        ticket.revision !== state.revision || ticket.policy !== state.policyRevision))) throw Error("browser-stale");
  if (!request.ephemeral) previewSession(state).accepted.set(item.id, key);
}
