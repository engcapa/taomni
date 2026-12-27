import {view,planned,resetProxyEditors,editorCommand} from "./browserStubProxyEditor";
import type {AppProxyConfig} from "../../lib/ipc/proxy";
import type {BrowserDownloadTask,BrowserLeaveRequirement,BrowserPreferences} from "../../lib/ipc/browser";
import {browserError,bumpRevision,currentWindowLabel,emitDownloadDelta,emitPreferencesChanged,loadState,nextId,saveState,type BrowserStubState} from "./browserStubState";
import {invalidatePreviewTransfers,previewEgressChanged} from "./browserStubRouteChanges";
import {initialPreviewAppProxy, PREVIEW_APP_PROXY_KEY, readPreviewAppProxy, writePreviewAppProxy} from "./browserStubAppProxyStorage";
/** Modeled settings/leave protocol only; the preview never changes a system proxy. */
let current=initialPreviewAppProxy();
let reviews:{key:string;resources:string;until:number}[]=[];
function config(v:unknown){const c=v as AppProxyConfig|undefined;return c?[c.enabled,c.mode,c.session_id,c.kind,c.host,c.port,c.username,c.password_ref]:null}
export function resetProxyPreview(){localStorage.removeItem(PREVIEW_APP_PROXY_KEY);current=initialPreviewAppProxy();reviews=[];resetProxyEditors()}
/** All three browser settings entry points commit through the same route boundary,
 * after revision and editor validation. Unrelated preference writes do not stop a transfer.
 */
export function commitPreviewPreferences(state: BrowserStubState, next: BrowserPreferences) {
  current = readPreviewAppProxy();
  const changed = previewEgressChanged(state.preferences.network, next.network, current);
  const paused = changed ? invalidatePreviewTransfers(state) : [];
  state.preferences = {...next, revision: state.preferences.revision + 1};
  if (changed) bumpRevision(state);
  saveState(state);
  for (const task of paused) emitDownloadDelta(state, {task});
  emitPreferencesChanged(state);
}
export function globalProxyPreview(cmd:string,args:Record<string,unknown>){
 if(currentWindowLabel()!=="main")throw browserError("POLICY_DENIED",false,"proxy-settings-owner");
 current = readPreviewAppProxy();
 if(cmd==="get_app_proxy_config")return view("application",current);
 if(cmd.startsWith("proxy_editor_")){const a=args.area;if(a!=="application"&&a!=="web"&&a!=="local-html")throw browserError("POLICY_DENIED",false,"proxy-editor-input");const p=loadState().preferences;return editorCommand(cmd,a,a==="application"?current:a==="web"?p.network.custom:p.localHtml.network.custom,args)}
 const candidate=args.config?planned("application",current,args.config):undefined;
 const expected=args.expected?planned("application",current,args.expected):undefined;
 const s=loadState();const all=Object.entries(s.storedIdentities??{}).map(([id,scope])=>({id,scope}));all.push({id:s.currentIdentity??s.defaultIdentityId!,scope:s});
 const views:string[]=[];const impact=all.sort((a,b)=>a.id.localeCompare(b.id)).map(({id,scope})=>{
   const tabs=Object.values(scope.groups).flatMap(g=>g.tabs.map(t=>[g.id,t.id,t.navId,t.phase]));if(scope.preferences.network.mode==="app"){for(const row of tabs)if(row[3]==="ready"||row[3]==="loading")views.push(id===s.currentIdentity?String(row[1]):"private-view-"+views.length)}
   return [id,scope.preferences.revision,tabs];
 });
 const resources=JSON.stringify([s.generation,config(current),config(candidate),impact]);
 reviews=reviews.filter(r=>r.until>Date.now());
 if(cmd==="browser_app_proxy_preflight"){
   if(expected&&JSON.stringify(config(expected))!==JSON.stringify(config(current)))throw browserError("STALE_OWNER",true,"proxy-preflight-stale");
   let k=reviews.find(r=>r.resources===resources);if(!k){k={key:nextId(s,"proxy-review"),resources,until:Date.now()+120000};reviews=reviews.slice(-15);reviews.push(k);saveState(s)}
   return {token:k.key,state:"allowed",items:[],rebuildViews:views,platformLeaveSupported:false} satisfies BrowserLeaveRequirement;
 }
 if(cmd==="save_app_proxy_config"){
   if(JSON.stringify(config(candidate))===JSON.stringify(config(current)))return view("application",current);
   const k=reviews.find(r=>r.key===args.approvalToken);reviews=reviews.filter(r=>r!==k);
   if(!k||k.resources!==resources)throw browserError("STALE_OWNER",true,"proxy-preflight-stale");
   if(!candidate)throw browserError("POLICY_DENIED",false,"proxy-editor-input");
   // Persist the redacted preview configuration before mutating modeled routes.
   // Receipt and editor capabilities are deliberately never stored.
   try { writePreviewAppProxy(candidate); }
   catch { throw browserError("UNAVAILABLE",true,"proxy-save-failed"); }
   let changed = false; const visible: BrowserDownloadTask[] = [];
   for (const {scope} of all) {
     if (!previewEgressChanged(scope.preferences.network, scope.preferences.network, current, candidate)) continue;
     changed = true;
     const paused = invalidatePreviewTransfers(scope);
     // Inactive identities keep their own task/quote epoch; never broadcast their filenames.
     if (scope === s) visible.push(...paused);
   }
   current={...candidate};
   if (changed) {
     bumpRevision(s); saveState(s);
     for (const task of visible) emitDownloadDelta(s, {task});
   }
   return view("application",current);
 }
 throw browserError("POLICY_DENIED",false,"proxy-settings-command");
}
