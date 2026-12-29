import {publicPrefs,privatePrefs} from "./browserStubProxyEditor";
import {previewPrivacy} from "./browserStubPrivacy";
import {previewSiteChoice,previewSiteRows} from "./browserStubSites";
import { commitPreviewPreferences, globalProxyPreview } from "./browserStubGlobalProxy";
import { prepareImpact, previewModuleGrants } from "./browserStubIdentityImpact";
import { resolveIdentityRoute } from "../../lib/browser/identityRoutes";
import { invokePlugin as previewPlugin } from "./plugin";
/**
 * Browser-mode stub commands (`browser_*`, `open_external_url`): mount
 * lifecycle, open requests, grants, preferences and data clearing.
 */
import {
  BROWSER_OPEN_REQUEST_EVENT,
  type BrowserAction,
  type BrowserApplyResult,
  type BrowserGroup,
  type BrowserLocalGrant,
  type BrowserOpenRequestEvent,
  type BrowserOpenResource,
  type BrowserOpenResult,
  type BrowserPreferences,
  type BrowserPreferencesWriteResult,
  type BrowserTab,
} from "../../lib/ipc/browser";
import {
  appendTab,
  browserError,
  browserQa,
  bumpRevision,
  createTab,
  currentWindowLabel,
  emitSnapshot,
  emptyCaps,
  ensureBlankTab,
  ensureGroup,
  ensureStubIdentityState,
  selectStubScope,
  findTab,
  loadState,
  makeLocalTabLocal,
  nextId,
  recordExternalOpen,
  removeBlankTabs,
  saveState,
  snapshotFor,
  type BrowserStubState,
  type StubLease,
} from "./browserStubState";
import { emitTo } from "../tauri-event";
import { validateSearchTemplate, validateWebUrl } from "../../lib/browser/url";
import { applyAction, resetBrowserStubActionsForTests } from "./browserStubActions";
import { clearBrowsingData, resetBrowserStubEngineForTests, startNavigation } from "./browserStubEngine";
import { acknowledgeTransfer, pendingAddressTransfer, pendingHandoffs, takeTransfer } from "./browserStubHandoff";
import { stubTransferGuards } from "./browserStubClose";
import { stubExitCancel, stubExitCommit, stubExitFinalizeAck, stubExitPrepare } from "./browserStubExit";
import {
  decisionResolveCommand,
  emitIdentityChange,
  identityActivateCommand,
  identityApplyCommand,
  identityListCommand,
} from "./browserStubIdentity";

function validateLease(state: BrowserStubState, leaseId: string, epoch: number): StubLease {
  const lease = Object.values(state.leases).find((item) => item.leaseId === leaseId);
  if (!lease || lease.epoch !== epoch) throw browserError("STALE_OWNER", true);
  return lease;
}

function ensureWindowMounted(state: BrowserStubState, label: string): BrowserGroup {
  const group = ensureGroup(state, label);
  if (group.tabs.length === 0) ensureBlankTab(state, label);
  return group;
}

function requestTarget(state: BrowserStubState, resource: BrowserOpenResource, sourceLabel: string): { label: string; disposition: "opened" | "focused"; existing: boolean } {
  void sourceLabel;
  const main = state.groups["main"];
  if (resource.kind === "local") {
    const grant = state.grants[resource.grantId];
    if (grant) {
      for (const [label, group] of Object.entries(state.groups)) {
        if (group.tabs.some((tab) => tab.kind === "local" && tab.local?.path === grant.path)) {
          return { label, disposition: label === "main" ? "opened" : "focused", existing: true };
        }
      }
    }
  }
  // R06 parity with Core request_open: only prefer the main window when it
  // actually owns pages; an emptied main group must not capture links away
  // from the most recent detached browser window.
  const mainHasPages = main?.tabs.some((tab) => !(
    tab.kind === "web" && tab.phase === "blank" && !tab.committedUrl && !tab.pendingUrl
  )) ?? false;
  if (main && mainHasPages) return { label: "main", disposition: "opened", existing: true };
  const detached = Object.keys(state.groups).filter((label) => label !== "main");
  if (detached.length > 0) {
    const populated = detached.filter((label) => (state.groups[label]?.tabs.length ?? 0) > 0);
    const candidates = populated.length > 0 ? populated : detached;
    const label = state.activeWindow && candidates.includes(state.activeWindow)
      ? state.activeWindow
      : candidates[candidates.length - 1];
    return { label, disposition: "focused", existing: true };
  }
  return { label: "main", disposition: "opened", existing: false };
}

async function requestOpen(args: { request?: { requestId?: string; source?: string; resource?: BrowserOpenResource } } & Record<string, unknown>): Promise<BrowserOpenResult> {
  const request = (args.request ?? args) as { requestId?: string; source?: string; resource?: BrowserOpenResource };
  const resource = request.resource ?? { kind: "home" };
  const state = loadState();
  const caller=currentWindowLabel();
  if(resource.kind==="web"){
    if(!validateWebUrl(resource.url).ok)throw browserError("INVALID_URL",false,"invalid-url");
    const key=caller+":"+request.requestId;
    const prior=state.routingResults?.[key];
    if(prior){if(prior.source!==request.source||prior.url!==resource.url)throw browserError("POLICY_DENIED",false,"request-reuse");return prior.result;}
    const pending=state.pendingRouteChoices?.find(r=>r.requestId===request.requestId&&r.until>Date.now());
    if(pending && args.explicitIdentityId===undefined){if(pending.url!==resource.url||pending.source!==request.source)throw browserError("POLICY_DENIED",false,"request-reuse");return {operationId:pending.requestId,disposition:"queued"}}
    const explicit=typeof args.explicitIdentityId==="string"?args.explicitIdentityId:undefined;
    if(explicit && caller!=="main")throw browserError("POLICY_DENIED",false,"identity-choice-owner");
    const moduleId=typeof args.moduleId==="string"?args.moduleId:undefined;
    const modules=moduleId?await previewPlugin<{manifest?:{id?:string};state?:string;lifecycle?:string}[]>("plugin_list"):[];
    const verified=modules.some(r=>r.manifest?.id===moduleId&&(r.lifecycle??r.state)==="enabled")?moduleId:undefined;
    let id:string;
    try{id=resolveIdentityRoute(identityListCommand(state),resource.url,verified,explicit??(caller!=="main"?state.currentIdentity:undefined));}
    catch(e){if((e as {detailId?:string}).detailId!=="identity-route-choose")throw e;
      const entries=state.pendingRouteChoices=(state.pendingRouteChoices??[]).filter(x=>x.until>Date.now());
      if(entries.length>=10)throw browserError("POLICY_DENIED",false,"identity-route-busy");
      entries.push({token:nextId(state,"route"),host:new URL(resource.url).hostname,url:resource.url,source:String(request.source),requestId:String(request.requestId),until:Date.now()+120000});
      saveState(state);await emitTo("main","browser://route-choice",{});return {operationId:String(request.requestId),disposition:"queued"};
    }
    if((state.currentIdentity??state.defaultIdentityId)!==id){
      const binding=state.identityBindings?.main;
      if(binding){const activation=identityActivateCommand(state,"main",{requestId:nextId(state,"route-switch"),mountId:binding.mountId,identityId:id});saveState(state);await emitTo("main","browser://identity-rebind",{previousLeaseId:binding.leaseId,activation});}
      else {selectStubScope(state,id);(state.windowIdentities??={}).main=id;saveState(state);}
    }
  }
  const target = requestTarget(state, resource, currentWindowLabel());
  const label = target.label;
  let tabId: string | undefined;
  let mode: "open" | "focus" = target.disposition === "opened" ? "open" : "focus";
  const group = ensureGroup(state, label);
  if (resource.kind === "home") {
    if (label === "main" && state.groups["main"] === undefined) ensureGroup(state, "main");
    ensureBlankTab(state, label);
    const mainGroup = state.groups["main"];
    if (mainGroup && group.tabs.length === 0) ensureBlankTab(state, label);
    mode = target.disposition === "opened" ? "open" : "focus";
    target.existing = true;
  } else if (resource.kind === "web") {
    const validated = validateWebUrl(resource.url);
    if (!validated.ok) throw browserError("INVALID_URL", false);
    removeBlankTabs(state, group);
    const tab = createTab(state);
    appendTab(group, tab);
    group.activeTabId = tab.id;
    tabId = tab.id;
    bumpRevision(state);
    saveState(state);
    startNavigation(state, label, tab, validated.url.href, { kind: "push" });
    // Emit the active-tab snapshot after the navigation has claimed the tab:
    // a blank-phase snapshot would let a receiving detached window auto-focus
    // its address bar with an empty draft before the pending URL arrives.
    emitSnapshot(state, label);
    mode = target.disposition === "opened" ? "open" : "focus";
  } else {
    const grant = state.grants[resource.grantId];
    if (!grant) throw browserError("STALE_OWNER", true, "grant-unknown");
    if (grant.ownerWindow !== caller) throw browserError("STALE_OWNER", true, "grant-owner");
    if (grant.expiresAt <= Date.now()) throw browserError("STALE_OWNER", true, "grant-expired");
    let existingTab: BrowserTab | undefined;
    for (const candidate of Object.values(state.groups)) {
      existingTab = candidate.tabs.find((tab) => tab.kind === "local" && tab.local?.path === grant.path);
      if (existingTab) break;
    }
    if (existingTab) {
      const located = findTab(state, existingTab.id);
      if (located) {
        located.group.activeTabId = existingTab.id;
        tabId = existingTab.id;
        bumpRevision(state);
        saveState(state);
        emitSnapshot(state, located.label);
      }
    } else {
      removeBlankTabs(state, group);
      const tab = createTab(state, { kind: "local", title: grant.name, phase: "blank" });
      tab.local = makeLocalTabLocal(grant, true, state.preferences);
      appendTab(group, tab);
      group.activeTabId = tab.id;
      tabId = tab.id;
      bumpRevision(state);
      saveState(state);
      emitSnapshot(state, label);
    }
  }
  const operationId = nextId(state, "op");
  const event: BrowserOpenRequestEvent = { operationId, groupId: group.id, resource, mode };
  if (!state.leases[label]) {
    state.pendingOpenRequests[label] = [...(state.pendingOpenRequests[label] ?? []), event];
  }
  state.activeWindow = label;
  saveState(state);
  browserQa.openRequests.push({ requestId: request.requestId, operationId, source: request.source, resource, disposition: target.disposition, ts: Date.now() });
  if (browserQa.openRequests.length > 128) browserQa.openRequests.shift();
  void emitTo(label, BROWSER_OPEN_REQUEST_EVENT, event);
  void emitTo(label === "main" ? "*" : label, BROWSER_OPEN_REQUEST_EVENT, event);
  const result={ operationId, disposition: target.disposition, ...(tabId ? { tabId } : {}) };
  if(resource.kind==="web"&&request.requestId){const cache=state.routingResults??={};cache[caller+":"+request.requestId]={url:resource.url,source:String(request.source),result};const keys=Object.keys(cache);if(keys.length>256)delete cache[keys[0]];saveState(state);}
  return result;
}

function openBrowser(args: { mountId?: string; groupId?: string; transferId?: string }): {
  pendingHandoffs: string[];
  leaseId: string;
  epoch: number;
  groupId: string;
  caps: ReturnType<typeof emptyCaps>;
  snapshot: ReturnType<typeof snapshotFor>;
  binding: NonNullable<import("../../lib/ipc/browserIdentity").BrowserBinding>;
} {
  const state = loadState();
  const label = currentWindowLabel();
  const mountId=String(args.mountId??`mount-${label}`);
  const prior=state.identityBindings?.[label];
  let lease = Object.values(state.leases).find((item) => item.label === label);
  if (!lease||prior&&prior.mountId!==mountId) {
    state.epochCounter += 1;
    lease = {
      leaseId: nextId(state, "lease"),
      label,
      epoch: state.epochCounter,
      groupId: state.groups[label]?.id ?? (label === "main" ? "group-main" : `group-${label}`),
    };
    state.leases[label] = lease;
  }
  const group = ensureWindowMounted(state, label);
  lease.groupId = group.id;
  state.activeWindow = label;
  ensureStubIdentityState(state);
  const previous = state.identityBindings?.[label];
  const previousIdentity = previous?.context.identityId;
  const reusable = previous
    && previous.leaseId === lease.leaseId
    && previous.groupId === group.id
    && previous.mountId === mountId
    && previous.context.kind === "regular"
    && !!previousIdentity
    && state.identities?.some((item) => item.id === previousIdentity && item.state === "active");
  const selected=state.windowIdentities?.[label]??state.currentIdentity;
  const identityId = reusable ? previousIdentity! : (state.identities?.find(i=>i.id===selected&&i.state==="active")?.id??state.defaultIdentityId??"");
  if (!identityId) throw browserError("UNAVAILABLE", true, "identity-directory");
  const generation = state.generation ?? "stub-generation";
  const binding = {
    mountId,
    leaseId: lease.leaseId,
    epoch: lease.epoch,
    windowLabel: label,
    groupId: group.id,
    generation,
    context: {
      kind: "regular" as const,
      contextId: `regular-${identityId}`,
      generation,
      identityId,
    },
  };
  state.identityBindings![label] = binding;
  const snapshot = snapshotFor(state, label);
  const pending = state.pendingOpenRequests[label] ?? [];
  if (pending.length > 0) {
    delete state.pendingOpenRequests[label];
  }
  saveState(state);
  for (const request of pending) void emitTo(label, BROWSER_OPEN_REQUEST_EVENT, request);
  return { leaseId: lease.leaseId, epoch: lease.epoch, groupId: group.id, caps: emptyCaps(), snapshot,
    binding, pendingHandoffs: pendingHandoffs(label, group.id, lease.leaseId) };
}

function releaseBrowser(args: { leaseId: string; epoch: number }): void {
  const state = loadState();
  const lease = Object.values(state.leases).find((item) => item.leaseId === args.leaseId);
  if (!lease) return;
  const binding = state.identityBindings?.[lease.label];
  if (binding?.leaseId === lease.leaseId) delete state.identityBindings![lease.label];
  delete state.leases[lease.label];
  const group = state.groups[lease.label];
  if (group && group.tabs.length === 0) delete state.groups[lease.label];
  if (state.activeWindow === lease.label) {
    const others = Object.keys(state.leases);
    state.activeWindow = others[0] ?? "main";
  }
  saveState(state);
}

function grantLocal(args: { path?: string; source?: string; readOnlyReason?: string; requestId?: string }): BrowserLocalGrant {
  const path = String(args.path ?? "");
  if (!path) throw browserError("INVALID_URL", false);
  const name = path.split(/[\\/]/).pop() || path;
  const state = loadState();
  const grantId = nextId(state, "grant");
  const expiresAt = Date.now() + 60_000;
  state.grants[grantId] = { ownerWindow: currentWindowLabel(), path, name, source: String(args.source ?? "local"), readOnlyReason: args.readOnlyReason, expiresAt };
  saveState(state);
  return { grantId, path, name, source: String(args.source ?? "local"), ...(args.readOnlyReason ? { readOnlyReason: args.readOnlyReason } : {}), expiresAt };
}

function preferencesWrite(args: { expectedRevision?: number; preferences?: BrowserPreferences }): BrowserPreferencesWriteResult {
  const state = loadState();
  const incoming = args.preferences;
  const expected = args.expectedRevision ?? -1;
  if (!incoming || expected !== state.preferences.revision) {
    return { accepted: false, conflict: true, revision: state.preferences.revision };
  }
  const check = validateSearchTemplate(incoming.searchTemplate);
  if (!check.ok) throw browserError("INVALID_URL", false);
  commitPreviewPreferences(state, privatePrefs(incoming, state.preferences));
  return { accepted: true, conflict: false, revision: state.preferences.revision, preferences: publicPrefs(state.preferences) };
}

function dataClear(args: { clearHistory?: boolean; clearRestore?: boolean; clearSiteData?: boolean; clearDownloadRecords?: boolean }) {
  const state = loadState();
  const result = clearBrowsingData(state, args);
  saveState(state);
  if (args.clearRestore) emitSnapshot(state, "main");
  return result;
}

let boot:{id:string;mode:import("../../lib/ipc/browserIdentity").BrowserStartupMode;done:boolean}|undefined;
export function resetStartupForNextLaunch(){boot=undefined}
function applyCommand(state: BrowserStubState, args: Record<string, unknown>): Promise<BrowserApplyResult> | BrowserApplyResult {
  const lease = validateLease(state, String(args.leaseId ?? ""), Number(args.epoch ?? -1));
  return applyAction(state, lease, args.action as BrowserAction, args.requestId as string | undefined);
}

function snapshotCommand(args: Record<string, unknown>) {
  const state = loadState();
  const lease = validateLease(state, String(args.leaseId ?? ""), Number(args.epoch ?? -1));
  return snapshotFor(state, lease.label);
}

/** Entry point used by `stubs/tauri-core.ts` for `browser_*` and external opens. */
export async function invokeBrowser<T = unknown>(command: string, args: Record<string, unknown> = {}): Promise<T> {
  switch (command) {
    case "browser_privacy_targets":case "browser_privacy_review":case "browser_privacy_apply": return previewPrivacy(command,args) as T;
    case "browser_site_rule_revoke":
    case "browser_site_info": {
      const s=loadState(),l=validateLease(s,String(args.leaseId),Number(args.epoch)),f=findTab(s,String(args.tabId));
      if(!f||f.label!==l.label||f.group.activeTabId!==f.tab.id||f.tab.navId!==Number(args.navId)) throw browserError("STALE_OWNER",true,"site-navigation");
      const tab=f.tab; const u=tab.committedUrl?new URL(tab.committedUrl):null;
      const state=tab.kind==="local"?"local":tab.error?.code==="TLS_FAILED"?"tls-rejected":tab.pendingUrl||tab.phase==="loading"?"pending":tab.phase==="ready"&&u?.protocol==="https:"?"https":tab.phase==="ready"&&u?.protocol==="http:"?"http":"unavailable";
      const origin=state==="https"||state==="http"?u?.origin:null;const rules=origin?previewSiteRows(s,origin):null;
      if(command==="browser_site_rule_revoke"){if(!origin||!rules||Number(args.revision)!==rules.revision||args.capability!=="popup")throw browserError("STALE_OWNER",true,"site-rule-changed");previewSiteChoice(s,origin,"forget");saveState(s);return undefined as T;}
      return {tabId:tab.id,navId:tab.navId,origin,rules,permissionEngine:"preview",state,certificate:{status:state==="https"?"not-exposed":state==="tls-rejected"?"rejected":"not-applicable",subject:null,issuer:null},routeState:"unavailable",egress:null,private:false} as T;
    }
    case "browser_module_grants": {
      if(currentWindowLabel()!=="main")throw browserError("POLICY_DENIED",false,"main-only");
      const key = args.revoke as import("../../lib/ipc/browserIdentity").ModuleAccessKey | null;
      return previewModuleGrants(key ? (row) => {
        const current = row.grant.key;
        return current.module !== key.module || current.capability !== key.capability || current.identity !== key.identity;
      } : undefined) as T;
    }
    case "browser_private_cleanup_status": return false as T; // Preview owns no native scratch.
    case "browser_private_open":
    case "browser_private_review":
      // The browser renderer cannot provide an OS-private engine. Never present
      // an ordinary same-origin preview as a private desktop browsing context.
      throw browserError("UNSUPPORTED",false,"private-store-preview");
    case "browser_identity_startup":{
      if(currentWindowLabel()!=="main")throw browserError("POLICY_DENIED",false,"startup-main-only");
      const s=loadState(),l=validateLease(s,String(args.leaseId),Number(args.epoch));if(l.label!=="main")throw browserError("STALE_OWNER",true,"lease");
      const id=s.currentIdentity??s.defaultIdentityId!;const b=boot??={id,mode:s.startupMode??"ask",done:false};
      if(b.done||args.dismiss===true||b.id!==id||s.groups.main?.tabs.some(t=>t.kind!=="web"||t.phase!=="blank")){b.done=true;return "none" as T}
      if(b.mode==="chooseIdentity")return "choose" as T;
      if(b.mode==="newTab"&&s.pendingRestore?.totalRestorable)await applyAction(s,l,{type:"session.defer"});
      // A preview does not establish a real unlocked vault, OS store or network route.
      if(b.mode==="autoRestore"&&s.pendingRestore?.totalRestorable)return "blocked" as T;
      b.done=true;return "none" as T;
    }
    case "browser_identity_download_display":{
      const s=loadState(),l=validateLease(s,String(args.leaseId),Number(args.epoch));if(l.label!==currentWindowLabel())throw browserError("STALE_OWNER",true,"lease");
      if(typeof args.showCompleted==="boolean"){s.showCompleted=args.showCompleted;saveState(s)}return (s.showCompleted!==false) as T;
    }
    case "browser_identity_impact": {
      const s=loadState();const res=prepareImpact(s,currentWindowLabel(),String(args.identityId),String(args.operation));saveState(s);return res as T;
    }
    case "browser_identity_cleanup":throw browserError("NOT_FOUND",false,"identity-cleanup");
    case "browser_identity_draft": {
      const s=loadState(),l=validateLease(s,String(args.leaseId),Number(args.epoch)),tab=String(args.tabId);
      if(l.label!==currentWindowLabel()||!s.groups[l.label]?.tabs.some(t=>t.id===tab))throw browserError("STALE_OWNER",true,"tab");
      if(args.present===true)(s.addressDrafts??={})[tab]=true;else if(s.addressDrafts)delete s.addressDrafts[tab];
      saveState(s);return undefined as T;
    }
    case "browser_identity_list":
      return identityListCommand(loadState()) as T;
    case "browser_identity_apply": {
      const state = loadState();
      const result = identityApplyCommand(state, currentWindowLabel(), args);
      saveState(state);
      if (result.accepted) emitIdentityChange(state);
      return result as T;
    }
    case "browser_identity_activate": {
      const state = loadState();
      const result = identityActivateCommand(state, currentWindowLabel(), args);
      saveState(state);
      return result as T;
    }
    case "browser_decision_resolve": {
      const state = loadState();
      const result = decisionResolveCommand(state, currentWindowLabel(), args);
      saveState(state);
      return result as T;
    }
    case "browser_identity_reopen": {
      const state=loadState(),lease=validateLease(state,String(args.leaseId),Number(args.epoch)),g=state.groups[lease.label];
      const tab=g?.tabs.find(t=>t.id===args.tabId);
      if(!tab||tab.kind!=="web"||!tab.committedUrl)throw browserError("POLICY_DENIED",false,"identity-reopen-url-only");
      if(!state.identities?.some(i=>i.id===args.identityId&&i.state==="active"))throw browserError("POLICY_DENIED",false,"identity-route-choose");
      return await requestOpen({request:{requestId:String(args.requestId),source:"identity-reopen",resource:{kind:"web",url:tab.committedUrl}},explicitIdentityId:args.identityId}) as T;
    }
    case "browser_route_choices": {
      if(currentWindowLabel()!=="main")throw browserError("POLICY_DENIED",false,"identity-choice-owner");
      return (loadState().pendingRouteChoices??[]).filter(x=>x.until>Date.now()).map(({token,host})=>({token,host})) as T;
    }
    case "browser_route_answer": {
      if(currentWindowLabel()!=="main")throw browserError("POLICY_DENIED",false,"identity-choice-owner");
      const state=loadState(), ticket=state.pendingRouteChoices?.find(t=>t.token===args.token&&t.until>Date.now());
      if(!ticket)throw browserError("STALE_OWNER",true,"identity-route-expired");
      if(args.identityId&&!state.identities?.some(i=>i.id===args.identityId&&i.state==="active"))throw browserError("POLICY_DENIED",false,"identity-route-choose");
      const result=args.identityId?await requestOpen({request:{requestId:ticket.requestId,source:ticket.source,resource:{kind:"web",url:ticket.url}},explicitIdentityId:args.identityId}):null;
      const latest=loadState();latest.pendingRouteChoices=latest.pendingRouteChoices?.filter(t=>t.token!==args.token);saveState(latest);return result as T;
    }
    case "browser_request_open":
      return await requestOpen(args as never) as T;
    case "browser_open":{
      const result=openBrowser(args as never);
      if(currentWindowLabel()==="main"&&!args.transferId&&!boot){const s=loadState();boot={id:s.currentIdentity??s.defaultIdentityId!,mode:s.startupMode??"ask",done:false}}
      return result as T;
    }
    case "browser_apply": {
      const state = loadState();
      return await applyCommand(state, args) as T;
    }
    case "browser_snapshot":
      return snapshotCommand(args) as T;
    case "browser_retire_empty_main": {
      const state = loadState();
      const main = state.leases.main;
      const group = state.groups.main;
      if (currentWindowLabel() !== "main" || !main || main.leaseId !== args.leaseId || main.epoch !== args.epoch
        || main.groupId !== args.groupId || !group || group.id !== args.groupId || group.tabs.length
        || [...stubTransferGuards.values()].some(guard => guard.label === "main" || guard.target === "main")) return false as T;
      releaseBrowser(args as never);
      return true as T;
    }
    case "browser_release":
      releaseBrowser(args as never);
      return undefined as T;
    case "viewer_local_html_cancel_grant": {
      const state = loadState();
      const id = String(args.grantId ?? "");
      if (state.grants[id]?.ownerWindow === currentWindowLabel()) {
        delete state.grants[id];
        saveState(state);
      }
      return undefined as T;
    }
    case "browser_local_grant":
      if (args.source === "mail-attachment") throw browserError("POLICY_DENIED", false, "attachment-core-only");
      return grantLocal(args as never) as T;
    case "browser_popup_permissions": {
      const state = loadState();
      if (args.revoke) {
        previewSiteChoice(state,String(args.revoke),"forget");
        saveState(state);
      }
      return (state.popupSites ?? []) as T;
    }
    case "browser_review_linux_sandbox":
       throw browserError("UNSUPPORTED",false,"sandbox-native-required");
    case "browser_open_failed_system":
       throw browserError("UNSUPPORTED",false,"preview-no-system-browser");
    case "browser_settings_scope":{
       if(currentWindowLabel()!=="main")throw browserError("POLICY_DENIED",false,"settings-owner");
       const s=loadState(),identity=s.currentIdentity??s.defaultIdentityId,generation=s.generation,expected=s.showCompleted??true;
       const c=args.change as {identity:string;generation:string;expected:boolean;showCompleted:boolean}|undefined;
       if(c){if(c.identity!==identity||c.generation!==generation||c.expected!==expected||typeof c.showCompleted!=="boolean")throw browserError("STALE_OWNER",true,"settings-identity");s.showCompleted=c.showCompleted;saveState(s)}
       return {identity,generation,showCompleted:s.showCompleted??true,security:{routeState:"unknown",routeMode:null,platform:"preview",engine:null,engineVersion:null,observations:{},safeBrowsing:"system-unverified",systemPermissions:"system-managed",isolated:null,routes:[],downloadKinds:[],limitations:[]}} as T;
    }
    case "browser_preferences_read": {
      const state = loadState();
      return publicPrefs(state.preferences) as T;
    }
    case "browser_preferences_write":
      return preferencesWrite(args as never) as T;
    case "browser_link_target_read": {
      const state = loadState();
      return { linkTarget: state.preferences.linkTarget, revision: state.preferences.revision } as T;
    }
    case "browser_data_clear":
      return dataClear(args as never) as T;
    case "browser_transfer_close_receipt":
      // The browser preview does not witness a native empty source awaiting
      // its OS-window close. Never manufacture a native commit for it.
      return null as T;
    case "browser_transfer_ack":
      return acknowledgeTransfer(loadState(), currentWindowLabel(), args as never) as T;
    case "browser_transfer_pending":
      return pendingAddressTransfer(loadState(), currentWindowLabel(), args as never) as T;
    case "browser_transfer_take":
      return takeTransfer(loadState(), currentWindowLabel(), args as never) as T;
    case "browser_exit_prepare": {
      const state = loadState();
      return stubExitPrepare(state, (args.docs as never[]) ?? []) as T;
    }
    case "browser_exit_commit": {
      const state = loadState();
      return stubExitCommit(
        state,
        String(args.operationId ?? ""),
        (args.decisions as never[]) ?? [],
        (args.confirmedLeave as never[]) ?? [],
      ) as T;
    }
    case "browser_exit_cancel": {
      const state = loadState();
      return stubExitCancel(state, String(args.operationId ?? "")) as T;
    }
    case "browser_exit_finalize_ack": {
      const state = loadState();
      return stubExitFinalizeAck(state, String(args.operationId ?? ""), currentWindowLabel()) as T;
    }
    case "browser_app_proxy_preflight":
      return globalProxyPreview(command,args) as T;
    case "open_external_url": {
      const url = String(args.url ?? "");
      if (url) recordExternalOpen(url);
      return undefined as T;
    }
    default:
      throw browserError("UNSUPPORTED", false);
  }
}

/** Test helper: mark a tab as deleted for cleanup in fake-timer tests. */
export function resetBrowserStubTimersForTests(): void {
  resetStartupForNextLaunch();
  resetBrowserStubEngineForTests();
  resetBrowserStubActionsForTests();
}
