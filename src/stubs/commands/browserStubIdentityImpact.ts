import type { IdentityImpact, ModuleAccessRow } from "../../lib/ipc/browserIdentity";
import { browserError, nextId, type BrowserStubState } from "./browserStubState";

export interface StubImpactTicket {token:string; caller:string; id:string; op:string; revision:number; until:number; resources:string}
function inspect(s:BrowserStubState,id:string) {
  if(!s.identities?.some(x=>x.id===id))throw browserError("NOT_FOUND",false,"identity");
  const target=s.currentIdentity===id?s:s.storedIdentities?.[id];
  const windows=Object.entries(s.identityBindings??{}).filter(([label,b])=>b.context.identityId===id&&s.leases[label]?.leaseId===b.leaseId)
    .map(([label,b])=>[label,b.leaseId,b.epoch]).sort();
  const tabs=Object.values(target?.groups??{}).flatMap(g=>g.tabs.map(x=>[g.id,x.id,x.navId])).sort();
  const local=Object.values(target?.groups??{}).flatMap(g=>g.tabs).filter(t=>t.kind==="local"&&!t.local?.readOnlyReason).length;
  const drafts=Object.keys(target?.addressDrafts??{}).filter(k=>target?.addressDrafts?.[k]).sort();
  const tasks=(target?.downloads??[]).filter(t=>t.state!=="completed"&&t.state!=="cancelled").map(t=>[t.id,t.state]).sort();
  const offers=(target?.offers??[]).map(o=>o.offerId).sort();
  const rules=(s.routeRules??[]).filter(r=>r.identityId===id).map(r=>r.id).sort();
  const mustSwitch=s.defaultIdentityId===id||s.windowIdentities?.main===id;
  const canCommit=!mustSwitch&&!windows.length&&!local&&!!s.identities?.some(x=>x.id!==id&&x.state==="active");
  return {resources:JSON.stringify({windows,tabs,local,drafts,tasks,offers,rules}),windows:windows.length,tabs:tabs.length,
    localDocuments:local,addressDrafts:drafts.length,unfinishedDownloads:tasks.length+offers.length,guardedPages:0,leaveState:"notApplicable",rules:rules.length,mustSwitch,canCommit};
}
export function prepareImpact(s:BrowserStubState,caller:string,id:string,op:string):IdentityImpact {
  if(op!=="disable"&&op!=="delete")throw browserError("POLICY_DENIED",false,"identity-impact-operation");
  const {resources,...summary}=inspect(s,id), token=nextId(s,"impact");
  s.impactTickets=(s.impactTickets??[]).filter(t=>t.until>Date.now()&&!(t.id===id&&t.caller===caller)).slice(-31);
  s.impactTickets.push({caller,id,op,token,revision:s.identityRevision!,resources,until:Date.now()+120_000});
  return {token,...summary};
}
export function checkImpact(s:BrowserStubState,caller:string,id:string,op:string,token:unknown) {
  const ticket=s.impactTickets?.find(t=>t.token===token&&t.op===op&&t.caller===caller&&t.id===id&&t.until>Date.now()&&t.revision===s.identityRevision);
  if(!ticket)throw browserError("POLICY_DENIED",false,"identity-confirmation-required");
  const impact=inspect(s,id);
  if(impact.mustSwitch)throw browserError("POLICY_DENIED",false,"identity-switch-or-default-first");
  if(ticket.resources!==impact.resources)throw browserError("STALE_OWNER",true,"identity-impact-changed");
  if(!impact.canCommit)throw browserError("POLICY_DENIED",false,"identity-finish-edits-first");
}
export function previewModuleGrants(keep?: (row: ModuleAccessRow) => boolean): ModuleAccessRow[] {
  const slot = "taomni.browser.preview.module-grants.v1";
  const rows = JSON.parse(localStorage.getItem(slot) ?? "[]") as ModuleAccessRow[];
  if (!keep) return rows;
  const next = rows.filter(keep);
  if (next.length !== rows.length) localStorage.setItem(slot, JSON.stringify(next));
  return next;
}

export function finishImpact(s:BrowserStubState,id:string,op:string){
  previewModuleGrants((row) => row.grant.key.identity !== id || (op === "disable" && row.scope === "persistent"));
  s.impactTickets=(s.impactTickets??[]).filter(t=>t.id!==id);
  const target=s.storedIdentities?.[id];
  if(target){
    for(const t of target.downloads){if(["connecting","downloading","pausing","verifying"].includes(t.state))t.state="paused"}
    target.offers=[];target.decisions=[];
    if(op==="delete")delete s.storedIdentities![id];
  }
  s.pendingDecisions=s.pendingDecisions?.filter(x=>!x.identityIds.includes(id));
}
