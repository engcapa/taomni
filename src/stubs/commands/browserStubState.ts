import { downloadDeltaOwner, windowDownloads } from "./browserStubDownloadOwners";
/**
 * Shared state, QA observation and event helpers for the browser-mode stub.
 *
 * Browser-mode tests exercise the trusted shell UI, not a native WebView. The
 * stub keeps one logical browser session in `localStorage` so a detached
 * preview window (`?browser=<id>`) can mount the moved group, and records
 * observable results on `window.__taomniBrowserQa`.
 */
import {
  BROWSER_CHANGE_EVENT,
  BROWSER_PREFERENCES_EVENT,
  defaultBrowserPreferences,
  type BrowserBookmark,
  type BrowserCaps,
  type BrowserChange,
  type BrowserDownloadDecision,
  type BrowserDownloadDelta,
  type BrowserDownloadOffer,
  type BrowserDownloadTask,
  type BrowserError,
  type BrowserGroup,
  type BrowserHistoryEntry,
  type BrowserPendingRestore,
  type BrowserPreferences,
  type BrowserRestoreEntry,
  type BrowserSnapshot,
  type BrowserTab,
  type BrowserTabPhase,
  type BrowserNoticeDelta,
  type BrowserFindDelta,
  type BrowserOpenRequestEvent,
} from "../../lib/ipc/browser";
import type {
  AccessDecision,
  AccessSubject,
  BrowserBinding,
  IdentityActivateResult,
  IdentityApplyResult,
  IdentitySummary,
} from "../../lib/ipc/browserIdentity";
import { emitTo } from "../tauri-event";
import { DEFAULT_STUB_ORIGIN, readBrowserQaScenario, scenarioOrigin, type BrowserQaScenario } from "../../lib/browser/stubPage";
import { displayHost } from "../../lib/browser/url";
import { browserWindowLabel, detectBrowserRoute } from "../../lib/browser/browserWindow";
import { BROWSER_WINDOW_PREFIX } from "../../lib/browser/browserConstants";

export const STUB_STATE_KEY = "taomni.browser.stub.state.v1";

export interface StubLease {
  leaseId: string;
  label: string;
  epoch: number;
  groupId: string;
}

export interface StubOfferMeta {
  riskPath?: string;
  lowSpace?: boolean;
  routeRevision?: number;
  existing: boolean;
  sha256?: string;
  fail?: "proxy" | "needsSource" | "restart";
  slowMs?: number;
}

export interface StubHistoryStack {
  entries: string[];
  index: number;
}

export interface StubGrant {
  ownerWindow: string;
  path: string;
  name: string;
  source: string;
  readOnlyReason?: string;
  expiresAt: number;
}

export interface StubPendingDecision {
  /** Core-issued authorization is not transferable to a replacement lease. */
  binding: BrowserBinding;
  requestId: string;
  window: string;
  subject: AccessSubject;
  capability: string;
  identityIds: string[];
  expiresAt: number;
}

const scopeFields = [
  "showCompleted", "addressDrafts", "groups", "tabHistory", "closedStack", "pendingRestore", "downloads", "offers", "decisions",
  "offerMeta", "downloadOwners", "bookmarks", "history", "preferences", "grants",
  "pendingOpenRequests", "placeholderTabs", "routeRevision", "routeQuotes", "popupSites", "popupDenied","sitePermissionRevision","siteDecisionTimes","restoreTimestamp", "popupRequests",
] as const;
type StubScope = Pick<BrowserStubState, (typeof scopeFields)[number]>;

export interface BrowserStubState {
  startupMode?:import("../../lib/ipc/browserIdentity").BrowserStartupMode;
  showCompleted?:boolean;
  addressDrafts?:Record<string,boolean>;
  impactTickets?:import("./browserStubIdentityImpact").StubImpactTicket[];
  routeRules?:import("../../lib/ipc/browserIdentity").RouteRule[];
  pendingRouteChoices?:{token:string;host:string;url:string;source:string;requestId:string;until:number}[];
  routingResults?:Record<string,{url:string;source:string;result:import("../../lib/ipc/browser").BrowserOpenResult}>;
  currentIdentity?: string;
  windowIdentities?: Record<string, string>;
  storedIdentities?: Record<string, StubScope>;
  routeRevision?: number;
  routeQuotes?: Record<string,{revision:number;op:"resume"|"retry";until:number}>;
  popupSites?: string[];
  popupDenied?:string[]; sitePermissionRevision?:number;siteDecisionTimes?:Record<string,number>;restoreTimestamp?:number;
  popupRequests?: Record<string, { source: string; navId: number; origin: string }>;
  revision: number;
  epochCounter: number;
  navSeq: number;
  idSeq: number;
  groups: Record<string, BrowserGroup>;
  activeWindow: string;
  leases: Record<string, StubLease>;
  tabHistory: Record<string, StubHistoryStack>;
  closedStack: { url: string; title: string;closedAt?:number }[];
  pendingRestore: BrowserPendingRestore | null;
  downloads: BrowserDownloadTask[];
  offers: BrowserDownloadOffer[];
  decisions: BrowserDownloadDecision[];
  offerMeta: Record<string, StubOfferMeta>;
  downloadOwners?: Record<string, string>;
  bookmarks: BrowserBookmark[];
  history: BrowserHistoryEntry[];
  preferences: BrowserPreferences;
  grants: Record<string, StubGrant>;
  pendingOpenRequests: Record<string, BrowserOpenRequestEvent[]>;
  placeholderTabs?: string[];
  exitBatch?: import("./browserStubExit").StubExitBatch;
  pendingExitFinalize?: import("./browserStubExit").StubExitFinalize;
  generation?: string;
  identities?: IdentitySummary[];
  identityRevision?: number;
  defaultIdentityId?: string;
  identityBindings?: Record<string, BrowserBinding>;
  identityRequests?: Record<string, IdentityApplyResult>;
  identityActivations?: Record<string, IdentityActivateResult>;
  pendingDecisions?: StubPendingDecision[];
  resolvedDecisions?: Record<string, AccessDecision>;
}

export interface BrowserQaObservation {
  navigations: { url: string; ts: number }[];
  requests: { url: string; ts: number }[];
  externalOpens: string[];
  clicks: { testId?: string; href?: string; ts: number }[];
  notices: { code: string; tabId?: string; ts: number }[];
  downloads: { event: string; offerId?: string; taskId?: string; state?: string; ts: number }[];
  focus: { target: string; tabId?: string; ts: number }[];
  layouts: { windowLabel: string; rect: { x: number; y: number; width: number; height: number }; visible: boolean; layoutSeq: number; ts: number }[];
  openRequests: { requestId?: string; operationId?: string; source?: string; resource?: unknown; disposition?: string; ts: number }[];
  commands: { command: string; source?: string; ts: number }[];
}

export const browserQa: BrowserQaObservation = {
  navigations: [],
  requests: [],
  externalOpens: [],
  clicks: [],
  notices: [],
  downloads: [],
  focus: [],
  layouts: [],
  openRequests: [],
  commands: [],
};

export interface BrowserStubControl {
  emitCommand: (command: string, tabId?: string) => void;
  emitNotice: (code: string, tabId?: string) => void;
  getState: () => BrowserStubState | null;
  reset: () => void;
}

declare global {
  interface Window {
    readonly __taomniBrowserQa?: BrowserQaObservation;
    readonly __taomniExternalOpens?: string[];
    readonly __taomniBrowserOpenRequests?: BrowserQaObservation["openRequests"];
    __taomniBrowserStubControl?: BrowserStubControl;
  }
}

let memoryState: BrowserStubState | null = null;

export function currentWindowLabel(): string {
  const route = detectBrowserRoute();
  if (route) return browserWindowLabel(route.id);
  return "main";
}

export function isDetachedWindow(): boolean {
  return detectBrowserRoute() !== null;
}

export function emptyCaps(): BrowserCaps {
  return {
    isolated: false,
    routes: ["app", "custom", "none"],
    persistentSites: false,
    liveMove: true,
    find: true,
    downloadKinds: ["managed-get"],
    engine: "browser-stub",
    limitations: [{ capability: "native-webview", code: "UNSUPPORTED", detailId: "browser-stub-simulation" }],
    capabilities: [
      { capability: "engine", state: "available", effectiveValue: "browser-stub", requiresRebuild: false },
      { capability: "isolated", state: "unavailable", detailId: "browser-stub-simulation", effectiveValue: false, requiresRebuild: true },
      { capability: "routes", state: "available", effectiveValue: ["app", "custom", "none"], requiresRebuild: true },
      { capability: "persistentSites", state: "unavailable", detailId: "browser-stub-simulation", effectiveValue: false, requiresRebuild: false },
      { capability: "liveMove", state: "available", effectiveValue: true, requiresRebuild: false },
      { capability: "find", state: "available", effectiveValue: true, requiresRebuild: false },
      { capability: "downloads", state: "available", effectiveValue: ["managed-get"], requiresRebuild: false },
      { capability: "native-webview", state: "unavailable", detailId: "browser-stub-simulation", requiresRebuild: false },
    ],
  };
}

function scenarioPreferences(scenario: BrowserQaScenario): BrowserPreferences {
  const defaults = defaultBrowserPreferences();
  const incoming = scenario.preferences ?? {};
  return {
    ...defaults,
    ...incoming,
    schemaVersion: 1,
    revision: 0,
    network: { ...defaults.network, ...(incoming.network ?? {}) },
    localHtml: {
      ...defaults.localHtml,
      ...(incoming.localHtml ?? {}),
      network: { ...defaults.localHtml.network, ...(incoming.localHtml?.network ?? {}) },
    },
  };
}

function restoreFromScenario(scenario: BrowserQaScenario): BrowserPendingRestore | null {
  if (!scenario.restore || scenario.restore.length === 0) return null;
  const entries: BrowserRestoreEntry[] = scenario.restore.map((entry, index) => ({
    id: entry.id ?? `restore-${index + 1}`,
    kind: entry.kind ?? "web",
    title: entry.title ?? "",
    url: entry.url,
    path: entry.path,
    pinned: entry.pinned ?? false,
    zoom: entry.zoom ?? 1,
    status: entry.status ?? "restorable",
    reason: entry.reason,
    readOnlyReason: entry.readOnlyReason,
    source: entry.source,
  }));
  return {
    generation: scenario.restoreGeneration ?? 1,
    entries,
    promptDismissed: scenario.restorePromptDismissed ?? false,
    totalRestorable: entries.filter((entry) => entry.status === "restorable").length,
  };
}

export function freshState(scenario: BrowserQaScenario = readBrowserQaScenario()): BrowserStubState {
  const state: BrowserStubState = {
    revision: 0,
    epochCounter: 0,
    navSeq: 0,
    idSeq: 0,
    groups: {},
    activeWindow: "main",
    leases: {},
    tabHistory: {},
    closedStack: [],
    pendingRestore: restoreFromScenario(scenario),
    downloads: [],
    offers: [],
    decisions: [],
    offerMeta: {},
    bookmarks: scenario.bookmarks ?? [],
    history: scenario.history ?? [],
    preferences: scenarioPreferences(scenario),
    grants: {},
    pendingOpenRequests: {},
    generation: "stub-generation",
  };
  ensureStubIdentityState(state);
  return state;
}

/**
 * Create the blank default identity for stub state saved before identity
 * support existed. Existing groups/history/preferences stay untouched.
 */
export function ensureStubIdentityState(state: BrowserStubState): void {
  if (!Array.isArray(state.identities) || state.identities.length === 0) {
    const id = "idn-default";
    state.identities = [{
      id,
      name: "Default",
      state: "active",
      isDefault: true,
      revision: 1,
    }];
    state.defaultIdentityId = id;
    state.identityRevision = Math.max(1, state.identityRevision ?? 1);
  }
  if (!state.defaultIdentityId || !state.identities.some((item) => item.id === state.defaultIdentityId)) {
    state.defaultIdentityId = state.identities.find((item) => item.isDefault)?.id ?? state.identities[0].id;
  }
  if (typeof state.identityRevision !== "number" || state.identityRevision < 1) {
    state.identityRevision = 1;
  }
  state.identityBindings ??= {};
  state.identityRequests ??= {};
  state.identityActivations ??= {};
  state.pendingDecisions ??= [];
  state.resolvedDecisions ??= {};
  state.generation ??= "stub-generation";
}

/** Preview each native service with its own data projection; metadata and
 * host-issued IDs stay at the application scope. No real cookies or grants
 * are handed to another identity. */
export function keepStubScope(input:BrowserStubState):StubScope{return Object.fromEntries(scopeFields.map(k=>[k,input[k]])) as StubScope}
export function selectStubScope(state: BrowserStubState, id: string): void {
  const old = state.currentIdentity ?? state.defaultIdentityId!;
  if (old !== id) {
    const storage = state.storedIdentities ??= {};
    storage[old] = keepStubScope(state);
    const next = storage[id] ?? keepStubScope(freshState({}));
    Object.assign(state, Object.fromEntries(scopeFields.map(k => [k, next[k]])));
    delete storage[id];
  }
  state.currentIdentity = id;
}
function forPreviewWindow(state: BrowserStubState): BrowserStubState {
  const label = currentWindowLabel();
  const chosen = state.windowIdentities?.[label] ?? state.identityBindings?.[label]?.context.identityId
    ?? (label === "main" ? state.defaultIdentityId : state.currentIdentity) ?? state.defaultIdentityId!;
  selectStubScope(state, chosen);
  (state.windowIdentities ??= {})[label] = chosen;
  return state;
}

/** Read live consumers without allocating an online identity for Core settings. */
export function existingPreviewState(): BrowserStubState | undefined {
  try {
    const raw = typeof localStorage !== "undefined" ? localStorage.getItem(STUB_STATE_KEY) : null;
    if (raw === null) return memoryState ? forPreviewWindow(memoryState) : undefined;
    const state = JSON.parse(raw) as BrowserStubState;
    if (state && typeof state.revision === "number" && state.groups) {
      ensureStubIdentityState(state);
      return forPreviewWindow(state);
    }
  } catch {
    // A failed lookup cannot prove that no active views need review.
  }
  throw browserError("UNAVAILABLE", true, "proxy-contexts");
}

export function loadState(): BrowserStubState {
  try {
    const existing = existingPreviewState();
    if (existing) return existing;
  } catch {
    /* preserve preview initialization when storage is unavailable */
  }
  if (memoryState) return forPreviewWindow(memoryState);
  memoryState = freshState();
  saveState(memoryState);
  return memoryState;
}

export function saveState(state: BrowserStubState): void {
  memoryState = state;
  try {
    if (typeof localStorage !== "undefined") localStorage.setItem(STUB_STATE_KEY, JSON.stringify(state));
  } catch {
    /* storage may be unavailable; memory state still works for this window */
  }
}

export function resetBrowserStubForTests(): void {
  memoryState = null;
  try {
    if (typeof localStorage !== "undefined") localStorage.removeItem(STUB_STATE_KEY);
  } catch {
    /* ignore */
  }
  browserQa.navigations.length = 0;
  browserQa.requests.length = 0;
  browserQa.externalOpens.length = 0;
  browserQa.clicks.length = 0;
  browserQa.notices.length = 0;
  browserQa.downloads.length = 0;
  browserQa.focus.length = 0;
  browserQa.layouts.length = 0;
  browserQa.openRequests.length = 0;
  browserQa.commands.length = 0;
}

export function browserError(code: BrowserError["code"], retryable = true, detailId?: string): BrowserError {
  return { code, retryable, ...(detailId ? { detailId } : {}) };
}

export function nextId(state: BrowserStubState, prefix: string): string {
  state.idSeq += 1;
  return `${prefix}-${state.idSeq}`;
}

export function bumpRevision(state: BrowserStubState): number {
  state.revision += 1;
  return state.revision;
}

export function groupOf(state: BrowserStubState, label: string): BrowserGroup | undefined {
  return state.groups[label];
}

export function ensureGroup(state: BrowserStubState, label: string): BrowserGroup {
  const existing = state.groups[label];
  if (existing) return existing;
  const id = state.currentIdentity && state.currentIdentity !== state.defaultIdentityId
    ? nextId(state, "group")
    : label === "main" ? "group-main" : `group-${label.slice(BROWSER_WINDOW_PREFIX.length) || label}`;
  const group: BrowserGroup = { id, windowLabel: label, activeTabId: null, tabs: [] };
  state.groups[label] = group;
  return group;
}

export function sortedTabs(group: BrowserGroup): BrowserTab[] {
  return [...group.tabs].sort((a, b) => a.order - b.order);
}

export function normalizeOrders(group: BrowserGroup): void {
  sortedTabs(group).forEach((tab, index) => {
    tab.order = index;
  });
}

export function activeTabOfGroup(group: BrowserGroup): BrowserTab | null {
  if (group.activeTabId) {
    const found = group.tabs.find((tab) => tab.id === group.activeTabId);
    if (found) return found;
  }
  return sortedTabs(group)[0] ?? null;
}

export function createTab(state: BrowserStubState, input: {
  kind?: "web" | "local";
  order?: number;
  pinned?: boolean;
  title?: string;
  phase?: BrowserTabPhase;
} = {}): BrowserTab {
  return {
    id: nextId(state, "tab"),
    kind: input.kind ?? "web",
    order: input.order ?? 0,
    pinned: input.pinned ?? false,
    title: input.title ?? "",
    committedUrl: null,
    pendingUrl: null,
    navId: 0,
    phase: input.phase ?? "blank",
    canGoBack: false,
    canGoForward: false,
    zoom: 1,
  };
}

export function appendTab(group: BrowserGroup, tab: BrowserTab): BrowserTab {
  const maxOrder = group.tabs.reduce((max, item) => Math.max(max, item.order), -1);
  tab.order = maxOrder + 1;
  group.tabs.push(tab);
  return tab;
}

export function ensureBlankTab(state: BrowserStubState, label: string): BrowserTab {
  const group = ensureGroup(state, label);
  if (group.tabs.length > 0) return activeTabOfGroup(group) ?? group.tabs[0];
  const tab = createTab(state);
  appendTab(group, tab);
  group.activeTabId = tab.id;
  const placeholders = new Set(state.placeholderTabs ?? []);
  placeholders.add(tab.id);
  state.placeholderTabs = [...placeholders];
  return tab;
}

export function removeBlankTabs(state: BrowserStubState, group: BrowserGroup): void {
  const placeholders = new Set(state.placeholderTabs ?? []);
  const blank = group.tabs.filter((tab) => placeholders.has(tab.id) && tab.kind === "web" && tab.phase === "blank" && !tab.committedUrl && !tab.pendingUrl);
  if (blank.length === 0) return;
  const ids = new Set(blank.map((tab) => tab.id));
  state.placeholderTabs = [...placeholders].filter((id) => !ids.has(id));
  group.tabs = group.tabs.filter((tab) => !ids.has(tab.id));
  if (group.activeTabId && ids.has(group.activeTabId)) group.activeTabId = null;
  for (const id of ids) delete state.tabHistory[id];
}

export function findTab(state: BrowserStubState, tabId: string): { label: string; group: BrowserGroup; tab: BrowserTab } | null {
  for (const [label, group] of Object.entries(state.groups)) {
    const tab = group.tabs.find((item) => item.id === tabId);
    if (tab) return { label, group, tab };
  }
  return null;
}

/** Choose the successor after removing tabs: same position, else previous, else first. */
export function pickActiveAfterRemoval(remaining: BrowserTab[], oldIndex: number, previousActiveId: string | null): string | null {
  if (previousActiveId && remaining.some((tab) => tab.id === previousActiveId)) return previousActiveId;
  if (remaining.length === 0) return null;
  const sorted = [...remaining].sort((a, b) => a.order - b.order);
  return sorted[Math.min(Math.max(0, oldIndex), sorted.length - 1)]?.id ?? null;
}

export function snapshotFor(state: BrowserStubState, label: string): BrowserSnapshot {
  const group = state.groups[label] ?? { id: label === "main" ? "group-main" : `group-${label}`, windowLabel: label, activeTabId: null, tabs: [] };
  const copy: BrowserGroup = { ...group, tabs: sortedTabs(group).map((tab) => ({ ...tab })) };
  return {
    revision: state.revision,
    group: copy,
    pendingRestore: label === "main" ? state.pendingRestore : null,
    ...windowDownloads(state, label),
  };
}

function leaseOfLabel(state: BrowserStubState, label: string): StubLease | undefined {
  return Object.values(state.leases).find((lease) => lease.label === label);
}

function baseChange(state: BrowserStubState, label: string, extra: Omit<BrowserChange, "epoch" | "groupId" | "revision">): BrowserChange | null {
  const lease = leaseOfLabel(state, label);
  const group = state.groups[label];
  if (!lease || !group) return null;
  return { epoch: lease.epoch, groupId: group.id, revision: state.revision, ...extra };
}

export function emitSnapshot(state: BrowserStubState, label: string): void {
  const change = baseChange(state, label, { kind: "snapshot", delta: snapshotFor(state, label) });
  if (change) void emitTo(label, BROWSER_CHANGE_EVENT, change);
}

export function emitTab(state: BrowserStubState, label: string, tab: BrowserTab): void {
  const change = baseChange(state, label, {
    tabId: tab.id,
    navId: tab.navId,
    kind: "tab",
    delta: { ...tab, local: tab.local ? { ...tab.local } : undefined },
  });
  if (change) void emitTo(label, BROWSER_CHANGE_EVENT, change);
}

export function emitDownloadDelta(state: BrowserStubState, delta: BrowserDownloadDelta): void {
  const label = downloadDeltaOwner(state, delta);
  if (!label) return;
  const change = baseChange(state, label, { kind: "download", delta });
  if (change) void emitTo(label, BROWSER_CHANGE_EVENT, change);
}

export function emitFindDelta(state: BrowserStubState, label: string, delta: BrowserFindDelta): void {
  const change = baseChange(state, label, { tabId: delta.tabId, navId: delta.navId, kind: "find", delta });
  if (change) void emitTo(label, BROWSER_CHANGE_EVENT, change);
}

export function emitNoticeDelta(state: BrowserStubState, label: string, delta: BrowserNoticeDelta): void {
  const change = baseChange(state, label, {
    ...(delta.tabId ? { tabId: delta.tabId } : {}),
    kind: "notice",
    delta,
  });
  if (change) void emitTo(label, BROWSER_CHANGE_EVENT, change);
  browserQa.notices.push({ code: delta.code, tabId: delta.tabId, ts: Date.now() });
  if (browserQa.notices.length > 128) browserQa.notices.shift();
}

export function emitPreferencesChanged(state: BrowserStubState): void {
  void emitTo("*", BROWSER_PREFERENCES_EVENT, { revision: state.preferences.revision });
}

export function logNavigation(url: string): void {
  browserQa.navigations.push({ url, ts: Date.now() });
  if (browserQa.navigations.length > 256) browserQa.navigations.shift();
}

export function logRequest(url: string): void {
  browserQa.requests.push({ url, ts: Date.now() });
  if (browserQa.requests.length > 256) browserQa.requests.shift();
}

export function recordExternalOpen(url: string): void {
  browserQa.externalOpens.push(url);
  if (browserQa.externalOpens.length > 64) browserQa.externalOpens.shift();
}

export function defaultOrigin(scenario: BrowserQaScenario = readBrowserQaScenario()): string {
  return scenarioOrigin(scenario) || DEFAULT_STUB_ORIGIN;
}

export function hostOf(url: string | null | undefined): string {
  return displayHost(url);
}

export function makeLocalTabLocal(grant: StubGrant, needsOpen: boolean, preferences: BrowserPreferences): NonNullable<BrowserTab["local"]> {
  return {
    path: grant.path,
    name: grant.name,
    readOnlyReason: grant.readOnlyReason,
    allowScripts: preferences.localHtml.scripts,
    allowNetwork: false,
    needsOpen,
    documentGeneration: 0,
    source: grant.source,
    proxyMode: preferences.localHtml.network.mode,
  };
}

export function installBrowserStubGlobals(): void {
  if (typeof window === "undefined") return;
  const define = (name: string, getter: () => unknown) => {
    try {
      Object.defineProperty(window, name, { configurable: true, get: getter });
    } catch {
      /* already defined */
    }
  };
  define("__taomniBrowserQa", () => browserQa);
  define("__taomniExternalOpens", () => browserQa.externalOpens);
  define("__taomniBrowserOpenRequests", () => browserQa.openRequests);
  define("__taomniBrowserStubControl", () => {
    const control: BrowserStubControl = {
      emitCommand: (command, tabId) => {
        browserQa.commands.push({ command, source: "stub-control", ts: Date.now() });
        void emitTo(currentWindowLabel(), "browser://command", { command, ...(tabId ? { tabId } : {}) });
      },
      emitNotice: (code, tabId) => {
        const state = loadState();
        emitNoticeDelta(state, currentWindowLabel(), { code, ...(tabId ? { tabId } : {}) });
      },
      getState: () => loadState(),
      reset: () => resetBrowserStubForTests(),
    };
    return control;
  });
}

if (typeof window !== "undefined") installBrowserStubGlobals();
