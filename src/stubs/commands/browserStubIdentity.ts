import { checkImpact, finishImpact } from "./browserStubIdentityImpact";
import { normalizeRoute } from "../../lib/browser/identityRoutes";
/**
 * Browser-mode stub for identity list/apply/activate, decision resolution and
 * the directed `browser://identity-change` event (DEC-01 / TASK-P0).
 */
import {
  BROWSER_IDENTITY_CHANGE_EVENT,
  type AccessDecision,
  type DecisionChoice,
  type DecisionResolveResult,
  type DecisionScope,
  type IdentityAction,
  type IdentityActivateResult,
  type IdentityApplyResult,
  type IdentityDirectorySnapshot,
  type IdentitySummary,
} from "../../lib/ipc/browserIdentity";
import type { BrowserError } from "../../lib/ipc/browser";
import {
  browserError,
  bumpRevision,
  ensureStubIdentityState,
  ensureGroup, ensureBlankTab, selectStubScope, keepStubScope, freshState,
  nextId,
  snapshotFor,
  type BrowserStubState,
  type StubPendingDecision,
} from "./browserStubState";
import { emitTo } from "../tauri-event";

const SESSION_DECISION_TTL_MS = 12 * 60 * 60 * 1000;

function clone<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

function withRequest(error: BrowserError, requestId: string): BrowserError {
  return { ...error, ...(requestId ? { requestId } : {}) };
}

function validateRequestId(raw: unknown): string {
  const requestId = String(raw ?? "").trim();
  if (!requestId || requestId.length > 128 || /[\u0000-\u001f]/.test(requestId)) {
    throw browserError("POLICY_DENIED", false, "request-id");
  }
  return requestId;
}

function normalizeName(raw: unknown): string {
  const name = String(raw ?? "").trim();
  if (!name || Array.from(name).length > 64 || /[\u0000-\u001f]/.test(name)) {
    throw browserError("POLICY_DENIED", false, "identity-name");
  }
  return name;
}

function normalizeOptional(raw: unknown, detail: string, max: number): string | undefined {
  if (raw === undefined || raw === null) return undefined;
  const value = String(raw).trim();
  if (Array.from(value).length > max || /[\u0000-\u001f]/.test(value)) {
    throw browserError("POLICY_DENIED", false, detail);
  }
  return value || undefined;
}

function directoryOf(state: BrowserStubState): IdentityDirectorySnapshot {
  ensureStubIdentityState(state);
  return {
    ...(state.startupMode?{startup:state.startupMode}:{}),
    ...(state.routeRules?.length ? {rules:clone(state.routeRules)} : {}),
    identities: clone(state.identities ?? []),
    defaultId: state.defaultIdentityId ?? "",
    revision: state.identityRevision ?? 1,
  };
}

function syncDefaults(state: BrowserStubState): void {
  const defaultId = state.defaultIdentityId;
  for (const identity of state.identities ?? []) {
    identity.isDefault = identity.id === defaultId;
  }
}

function findIdentity(state: BrowserStubState, identityId: string): IdentitySummary {
  const found = (state.identities ?? []).find((item) => item.id === identityId);
  if (!found) throw browserError("NOT_FOUND", false, "identity");
  return found;
}

function applyIdentityAction(state: BrowserStubState, action: IdentityAction): void {
  const identities = state.identities ?? [];
  switch (action.type) {
    case "setStartup":{if(!["ask","newTab","autoRestore","chooseIdentity"].includes(action.mode))throw browserError("POLICY_DENIED",false,"startup-mode");state.startupMode=action.mode;break;}
    case "putRule": {
      const list=state.routeRules??=[];
      if(findIdentity(state,action.identityId).state!=="active")throw browserError("POLICY_DENIED",false,"identity-disabled");
      const selector=normalizeRoute(action.selector);
      if(list.some(r=>r.id!==action.ruleId&&JSON.stringify(r.selector)===JSON.stringify(selector)))throw browserError("POLICY_DENIED",false,"identity-route-duplicate");
      const existing=action.ruleId?list.find(r=>r.id===action.ruleId):undefined;
      if(action.ruleId&&!existing)throw browserError("STALE_OWNER",true,"identity-rule");
      if(!existing&&list.length>=512)throw browserError("POLICY_DENIED",false,"identity-route-limit");
      if(existing)Object.assign(existing,{selector,identityId:action.identityId});
      else list.push({id:nextId(state,"rule"),selector,identityId:action.identityId});break;
    }
    case "removeRule": {
      const list=state.routeRules??=[];const i=list.findIndex(r=>r.id===action.ruleId);
      if(i<0)throw browserError("NOT_FOUND",false,"identity-rule");
      list.splice(i,1);break;
    }
    case "createFromCurrent":{
      const target=freshState({}), o=action.copy, prev=state.preferences;
      const network=(v:typeof prev.network)=>{const n=clone(v);if(n.mode!=="custom"){n.custom=clone(target.preferences.network.custom);return n}
        if(n.custom.username||n.custom.password_ref||n.custom.mode==="session"){n.custom={...clone(target.preferences.network.custom),mode:"session",session_id:""}}return n};
      if(o.search)target.preferences.searchTemplate=prev.searchTemplate;
      if(o.proxy)target.preferences.network=network(prev.network);
      if(o.html)target.preferences.localHtml={...clone(prev.localHtml),network:network(prev.localHtml.network)};
      if(o.bookmarks)target.bookmarks=state.bookmarks.map(b=>({...clone(b),id:nextId(state,"bmk")}));
      if(o.downloads)target.showCompleted=state.showCompleted!==false;
      const id=nextId(state,"idn");identities.push({id,name:normalizeName(action.name),state:"active",isDefault:false,revision:1});
      (state.storedIdentities??={})[id]=keepStubScope(target);break;
    }
    case "create": {
      const created: IdentitySummary = {
        id: nextId(state, "idn"),
        name: normalizeName(action.name),
        ...(action.avatarRef !== undefined ? { avatarRef: normalizeOptional(action.avatarRef, "identity-avatar", 256) } : {}),
        ...(action.color !== undefined ? { color: normalizeOptional(action.color, "identity-color", 32) } : {}),
        state: "active",
        isDefault: false,
        revision: 1,
      };
      identities.push(created);
      break;
    }
    case "edit": {
      if (action.name === undefined && action.avatarRef === undefined && action.color === undefined) {
        throw browserError("POLICY_DENIED", false, "identity-edit");
      }
      const identity = findIdentity(state, action.identityId);
      if (action.name !== undefined) identity.name = normalizeName(action.name);
      if (action.avatarRef !== undefined) {
        const value = normalizeOptional(action.avatarRef, "identity-avatar", 256);
        if (value === undefined) delete identity.avatarRef;
        else identity.avatarRef = value;
      }
      if (action.color !== undefined) {
        const value = normalizeOptional(action.color, "identity-color", 32);
        if (value === undefined) delete identity.color;
        else identity.color = value;
      }
      identity.revision += 1;
      break;
    }
    case "setDefault": {
      const identity = findIdentity(state, action.identityId);
      if (identity.state !== "active") throw browserError("POLICY_DENIED", false, "identity-disabled");
      if (state.defaultIdentityId !== identity.id) state.defaultIdentityId = identity.id;
      break;
    }
    case "disable": {
      const identity = findIdentity(state, action.identityId);
      if (identity.isDefault || state.defaultIdentityId === identity.id) {
        throw browserError("POLICY_DENIED", false, "identity-default");
      }
      if (identity.state !== "disabled") {
        identity.state = "disabled";
        identity.revision += 1;
      }
      break;
    }
    case "enable": {
      const identity = findIdentity(state, action.identityId);
      if (identity.state !== "active") {
        identity.state = "active";
        identity.revision += 1;
      }
      break;
    }
    case "delete": {
      const identity = findIdentity(state, action.identityId);
      if (identities.length <= 1) throw browserError("POLICY_DENIED", false, "identity-last");
      if (state.defaultIdentityId === identity.id) {
        const replacement = action.replacementDefaultId;
        if (!replacement || replacement === identity.id) {
          throw browserError("POLICY_DENIED", false, "identity-replacement");
        }
        const target = findIdentity(state, replacement);
        if (target.state !== "active") throw browserError("POLICY_DENIED", false, "identity-replacement");
        state.defaultIdentityId = replacement;
      }
      state.identities = identities.filter((item) => item.id !== identity.id);
      break;
    }
  }
  ensureStubIdentityState(state);
  state.identityRevision = (state.identityRevision ?? 1) + 1;
  syncDefaults(state);
}

function boundWindows(state: BrowserStubState): string[] {
  return Object.entries(state.identityBindings ?? {})
    .filter(([label, binding]) => {
      const lease = state.leases[label];
      return !!lease
        && lease.leaseId === binding.leaseId
        && lease.epoch === binding.epoch
        && lease.groupId === binding.groupId;
    })
    .map(([label]) => label)
    .sort();
}

export function emitIdentityChange(state: BrowserStubState): void {
  const revision = state.identityRevision ?? 1;
  for (const label of boundWindows(state)) {
    void emitTo(label, BROWSER_IDENTITY_CHANGE_EVENT, { revision });
  }
}

export function identityListCommand(state: BrowserStubState): IdentityDirectorySnapshot {
  ensureStubIdentityState(state);
  return directoryOf(state);
}

export function identityApplyCommand(
  state: BrowserStubState,
  windowLabel: string,
  args: Record<string, unknown>,
): IdentityApplyResult {
  const requestId = validateRequestId(args.requestId);
  const key = `${windowLabel}:${requestId}`;
  ensureStubIdentityState(state);
  const cached = state.identityRequests?.[key];
  if (cached) return clone(cached);
  const expectedRevision = Number(args.expectedRevision ?? -1);
  const directory = directoryOf(state);
  if (expectedRevision !== directory.revision) {
    return { accepted: false, conflict: true, requestId, directory };
  }
  try {
    const action=args.action as IdentityAction;
    const retire=action.type==="delete"||action.type==="disable";
    if(retire)checkImpact(state,windowLabel,action.identityId,action.type,args.impactToken);
    applyIdentityAction(state, action);
    if(retire)finishImpact(state,action.identityId,action.type);
  } catch (error) {
    throw withRequest(error as BrowserError, requestId);
  }
  const result: IdentityApplyResult = {
    accepted: true,
    conflict: false,
    requestId,
    directory: directoryOf(state),
  };
  state.identityRequests![key] = clone(result);
  return result;
}

export function identityActivateCommand(
  state: BrowserStubState,
  windowLabel: string,
  args: Record<string, unknown>,
): IdentityActivateResult {
  const requestId = validateRequestId(args.requestId);
  const identityId = String(args.identityId ?? "").trim();
  const mountId = String(args.mountId ?? "").trim();
  if (!mountId || mountId.length > 128) throw withRequest(browserError("POLICY_DENIED", false, "mount-id"), requestId);
  ensureStubIdentityState(state);
  const key = `${windowLabel}:${requestId}`;
  const cached = state.identityActivations?.[key];
  const lease = state.leases[windowLabel];
  if (!lease) throw withRequest(browserError("STALE_OWNER", true, "lease"), requestId);
  const binding = state.identityBindings?.[windowLabel];
  if (!binding || binding.leaseId !== lease.leaseId || binding.mountId !== mountId) {
    throw withRequest(browserError("STALE_OWNER", true, "binding"), requestId);
  }
  if (cached && cached.binding.leaseId === lease.leaseId && cached.binding.context.identityId === identityId) return clone(cached);
  let target: IdentitySummary;
  try {
    target = findIdentity(state, identityId);
  } catch (error) {
    throw withRequest(error as BrowserError, requestId);
  }
  if (target.state !== "active") {
    throw withRequest(browserError("POLICY_DENIED", false, "identity-disabled"), requestId);
  }
  const same = binding.context.kind === "regular" && binding.context.identityId === identityId;
  let nextBinding = binding;
  if (!same) {
    if (windowLabel !== "main") throw withRequest(browserError("POLICY_DENIED", false, "detached-identity-fixed"), requestId);
    selectStubScope(state, identityId);
    (state.windowIdentities ??= {})[windowLabel] = identityId;
    const group = ensureGroup(state, windowLabel);
    ensureBlankTab(state, windowLabel);
    const nextLeaseId = nextId(state, "lease");
    state.leases[windowLabel] = { ...lease, groupId: group.id, leaseId: nextLeaseId };
    const generation = state.generation ?? "stub-generation";
    nextBinding = {
      mountId,
      leaseId: nextLeaseId,
      epoch: lease.epoch,
      windowLabel,
      groupId: group.id,
      generation,
      context: {
        kind: "regular",
        contextId: `regular-${identityId}`,
        generation,
        identityId,
      },
    };
    state.identityBindings![windowLabel] = nextBinding;
    bumpRevision(state);
  }
  const result: IdentityActivateResult = {
    requestId,
    binding: clone(nextBinding),
    snapshot: snapshotFor(state, windowLabel),
  };
  state.identityActivations![key] = clone(result);
  return result;
}

function discarded(requestId: string, reason: string, retryEntry: string): DecisionResolveResult {
  return { requestId, status: "discarded", reason, retryEntry };
}

export function decisionResolveCommand(
  state: BrowserStubState,
  windowLabel: string,
  args: Record<string, unknown>,
): DecisionResolveResult {
  const requestId = validateRequestId(args.requestId);
  const choice = args.choice as DecisionChoice;
  if (choice !== "allow" && choice !== "deny") {
    throw withRequest(browserError("POLICY_DENIED", false, "decision-choice"), requestId);
  }
  const requestedScope = args.scope as DecisionScope | undefined;
  if (requestedScope && !["once", "session", "persistent"].includes(requestedScope)) {
    throw withRequest(browserError("POLICY_DENIED", false, "decision-scope"), requestId);
  }
  ensureStubIdentityState(state);
  if (state.resolvedDecisions?.[requestId]) {
    return discarded(requestId, "decision-already-resolved", "new-request");
  }
  const pending: StubPendingDecision | undefined = state.pendingDecisions?.find((item) => item.requestId === requestId);
  if (!pending) throw withRequest(browserError("NOT_FOUND", false, "decision"), requestId);
  if (pending.window !== windowLabel) {
    throw withRequest(browserError("POLICY_DENIED", false, "decision-window"), requestId);
  }
  const removePending = () => {
    state.pendingDecisions = (state.pendingDecisions ?? []).filter((item) => item.requestId !== requestId);
  };
  const binding = state.identityBindings?.[windowLabel];
  const lease = state.leases[windowLabel];
  const liveWindow = !!binding && !!lease && lease.leaseId === binding.leaseId && lease.epoch === binding.epoch;
  if (!liveWindow) {
    removePending();
    return discarded(requestId, "decision-window-closed", "reopen-window");
  }
  const issued = pending.binding;
  if (!issued || !binding || issued.leaseId !== binding.leaseId || issued.mountId !== binding.mountId
    || issued.groupId !== binding.groupId || issued.windowLabel !== binding.windowLabel
    || issued.epoch !== binding.epoch || issued.generation !== binding.generation
    || issued.context.contextId !== binding.context.contextId || issued.context.kind !== binding.context.kind
    || issued.context.generation !== binding.context.generation
    || issued.context.identityId !== binding.context.identityId) {
    removePending();
    return discarded(requestId, "decision-binding-changed", "new-request");
  }
  const now = Date.now();
  if (pending.expiresAt <= now) {
    removePending();
    return discarded(requestId, "decision-expired", "new-request");
  }
  const activeIds = (state.identities ?? [])
    .filter((identity) => identity.state === "active")
    .map((identity) => identity.id);
  const currentIdentity = binding?.context.identityId;
  const identitiesValid = pending.identityIds.length > 0
    && pending.identityIds.every((id) => activeIds.includes(id));
  const activeMatches = !!currentIdentity && pending.identityIds.includes(currentIdentity);
  if (!identitiesValid || !activeMatches) {
    removePending();
    return discarded(requestId, "decision-identity-changed", "reopen-identity");
  }
  const scope: DecisionScope = requestedScope ?? "once";
  const expiresAt = scope === "once" ? now : scope === "session" ? now + SESSION_DECISION_TTL_MS : undefined;
  const decision: AccessDecision = {
    requestId,
    window: pending.window,
    subject: clone(pending.subject),
    capability: pending.capability,
    identityIds: [...pending.identityIds],
    scope,
    ...(expiresAt !== undefined ? { expiresAt } : {}),
    decision: choice,
  };
  removePending();
  state.resolvedDecisions![requestId] = clone(decision);
  return { requestId, status: "resolved", decision };
}
