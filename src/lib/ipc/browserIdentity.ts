/**
 * Browser identity, binding, capability and access-decision IPC contracts
 * (DEC-01 / TASK-P0). Wire fields are camelCase on both sides.
 *
 * The existing browser operations keep their payload meaning; identity fields
 * are optional additions so older clients that only parse existing fields keep
 * working.
 */
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { nextBrowserRequestId, type BrowserSnapshot } from "./browser";

export const BROWSER_IDENTITY_CHANGE_EVENT = "browser://identity-change";

export type BrowserContextKind = "regular" | "private" | "remote";

export interface BrowserContext {
  kind: BrowserContextKind;
  contextId: string;
  generation: string;
  /** Present for regular environments. */
  identityId?: string;
}

export type IdentityState = "active" | "disabled";

/** Public identity summary only: no site data, logins, paths or credentials. */
export interface IdentitySummary {
  id: string;
  name: string;
  avatarRef?: string;
  color?: string;
  state: IdentityState;
  isDefault: boolean;
  revision: number;
}

export type RouteSelector = {kind:"exactHost";authority:string} | {kind:"subdomain";suffix:string} | {kind:"module";moduleId:string};
export interface RouteRule {id:string; selector:RouteSelector; identityId:string}
export interface RouteChoice {token:string;host:string}
export interface RouteNotice {previousLeaseId:string;activation:IdentityActivateResult}
export type BrowserStartupMode="ask"|"newTab"|"autoRestore"|"chooseIdentity";
export interface IdentityDirectorySnapshot {
  startup?:BrowserStartupMode;
  rules?:RouteRule[];
  cleanupPending?:string[];
  identities: IdentitySummary[];
  defaultId: string;
  revision: number;
}

export interface IdentityCopySelection { search:boolean;proxy:boolean;bookmarks:boolean;downloads:boolean;html:boolean }
export type IdentityAction =
  | {type:"setStartup";mode:BrowserStartupMode}
  | {type:"createFromCurrent";name:string;copy:IdentityCopySelection}
  | {type:"putRule";ruleId?:string;selector:RouteSelector;identityId:string}
  | {type:"removeRule";ruleId:string}
  | { type: "create"; name: string; avatarRef?: string; color?: string }
  | { type: "edit"; identityId: string; name?: string; avatarRef?: string; color?: string }
  | { type: "setDefault"; identityId: string }
  | { type: "disable"; identityId: string }
  | { type: "enable"; identityId: string }
  | { type: "delete"; identityId: string; replacementDefaultId?: string };

export interface IdentityApplyResult {
  accepted: boolean;
  conflict: boolean;
  requestId: string;
  directory: IdentityDirectorySnapshot;
}

/** Binds an existing mount/lease/epoch to a window, context, group and generation. */
export interface BrowserBinding {
  mountId: string;
  leaseId: string;
  epoch: number;
  windowLabel: string;
  groupId: string;
  generation: string;
  context: BrowserContext;
}

export interface IdentityActivateResult {
  requestId: string;
  binding: BrowserBinding;
  snapshot: BrowserSnapshot;
}

export type CapabilityStatus = "available" | "limited" | "unavailable" | "unknown";

export interface CapabilityState {
  capability: string;
  state: CapabilityStatus;
  detailId?: string;
  effectiveValue?: unknown;
  requiresRebuild: boolean;
}

export type AccessSubjectKind = "site" | "plugin";

/** Site subjects use the normalized origin; plugin subjects use the module identity. */
export interface AccessSubject {
  kind: AccessSubjectKind;
  id: string;
}

export type DecisionScope = "once" | "session" | "persistent";
export type DecisionChoice = "allow" | "deny";
export type AccessDecisionValue = "allow" | "deny";

export interface AccessDecision {
  requestId: string;
  window: string;
  subject: AccessSubject;
  capability: string;
  identityIds: string[];
  scope: DecisionScope;
  expiresAt?: number;
  decision: AccessDecisionValue;
}

export interface DecisionResolveResult {
  requestId: string;
  status: "resolved" | "discarded";
  decision?: AccessDecision;
  reason?: string;
  retryEntry?: string;
}

export interface BrowserIdentityChangeEvent {
  revision: number;
}

export async function browserIdentityList(): Promise<IdentityDirectorySnapshot> {
  return invoke<IdentityDirectorySnapshot>("browser_identity_list");
}

export async function browserIdentityApply(args: {
  requestId?: string;
  expectedRevision: number;
  action: IdentityAction;
  impactToken?:string;
}): Promise<IdentityApplyResult> {
  return invoke<IdentityApplyResult>("browser_identity_apply", {
    requestId: args.requestId ?? nextBrowserRequestId("identity"),
    expectedRevision: args.expectedRevision,
    action: args.action,
    ...(args.impactToken?{impactToken:args.impactToken}:{}),
  });
}

export async function browserIdentityActivate(args: {
  requestId?: string;
  identityId: string;
  mountId: string;
}): Promise<IdentityActivateResult> {
  return invoke<IdentityActivateResult>("browser_identity_activate", {
    requestId: args.requestId ?? nextBrowserRequestId("activate"),
    identityId: args.identityId,
    mountId: args.mountId,
  });
}

export async function browserDecisionResolve(args: {
  requestId: string;
  choice: DecisionChoice;
  scope?: DecisionScope;
}): Promise<DecisionResolveResult> {
  return invoke<DecisionResolveResult>("browser_decision_resolve", {
    requestId: args.requestId,
    choice: args.choice,
    ...(args.scope ? { scope: args.scope } : {}),
  });
}

/** `browser://identity-change` payload carries only the directory revision. */
export function listenBrowserIdentityChanges(
  handler: (event: BrowserIdentityChangeEvent) => void,
): Promise<UnlistenFn> {
  return listen<BrowserIdentityChangeEvent>(BROWSER_IDENTITY_CHANGE_EVENT, (event) => handler(event.payload));
}

export const browserRouteChoices=()=>invoke<RouteChoice[]>("browser_route_choices");
export const browserRouteAnswer=(token:string,identityId?:string)=>invoke("browser_route_answer",{token,identityId});
export const listenRouteChoice=(handler:()=>void)=>listen("browser://route-choice",handler);
export const listenIdentityRebind=(handler:(note:RouteNotice)=>void)=>listen<RouteNotice>("browser://identity-rebind",e=>handler(e.payload));

export const browserIdentityReopen=(args:{leaseId:string;epoch:number;tabId:string;identityId:string;requestId?:string})=>invoke<import("./browser").BrowserOpenResult>("browser_identity_reopen",{...args,requestId:args.requestId??nextBrowserRequestId("reopen")});

export interface IdentityImpact {token:string;windows:number;tabs:number;addressDrafts:number;localDocuments:number;unfinishedDownloads:number;guardedPages:number;leaveState:string;rules:number;mustSwitch:boolean;canCommit:boolean}
export const browserIdentityImpact=(identityId:string,operation:"disable"|"delete")=>invoke<IdentityImpact>("browser_identity_impact",{identityId,operation});
export const browserIdentityCleanup=(identityId:string)=>invoke<IdentityDirectorySnapshot>("browser_identity_cleanup",{identityId});
export const browserIdentityDraft=(leaseId:string,epoch:number,tabId:string,present:boolean)=>invoke<void>("browser_identity_draft",{leaseId,epoch,tabId,present});

export const browserDownloadDisplay=(leaseId:string,epoch:number,showCompleted?:boolean)=>invoke<boolean>("browser_identity_download_display",{leaseId,epoch,showCompleted});

export const browserIdentityStartup=(leaseId:string,epoch:number,dismiss=false)=>invoke<"none"|"choose"|"blocked">("browser_identity_startup",{leaseId,epoch,dismiss});

export interface PrivateCloseReview { pending: number; approved: boolean; token?: string | null }
export const browserPrivateOpen = () => invoke<void>("browser_private_open");
export const browserPrivateReview = (token?:string) => invoke<PrivateCloseReview>("browser_private_review",{token:token??null});

export const browserPrivateCleanupStatus = (retry=false) => invoke<boolean>("browser_private_cleanup_status",{retry});

export interface ModuleAccessKey {module:string;capability:string;identity:string}
export interface ModuleAccessRow {grant:{key:ModuleAccessKey;versionAtGrant:string;grantedAt:number};scope:"session"|"persistent"}
export const browserModuleGrants = (revoke?:ModuleAccessKey) => invoke<ModuleAccessRow[]>("browser_module_grants",{revoke:revoke??null});
