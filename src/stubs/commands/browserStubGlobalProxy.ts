import type {AppProxyConfig} from "../../lib/ipc/proxy";
import type {BrowserLeaveRequirement} from "../../lib/ipc/browser";
import {browserError,currentWindowLabel,loadState,nextId,saveState} from "./browserStubState";
/** Modeled settings/leave protocol only; the preview never changes a system proxy. */
const initial:AppProxyConfig={enabled:false,mode:"manual",session_id:"",kind:"http",host:"",port:8080,username:"",password_ref:""};
let current={...initial};
let reviews:{key:string;resources:string;until:number}[]=[];
function config(v:unknown){const c=v as AppProxyConfig|undefined;return c?[c.enabled,c.mode,c.session_id,c.kind,c.host,c.port,c.username,c.password_ref]:null}
export function resetProxyPreview(){current={...initial};reviews=[]}
export function globalProxyPreview(cmd:string,args:Record<string,unknown>){
 if(currentWindowLabel()!=="main")throw browserError("POLICY_DENIED",false,"proxy-settings-owner");
 if(cmd==="get_app_proxy_config")return {...current};
 const s=loadState();const all=Object.entries(s.storedIdentities??{}).map(([id,scope])=>({id,scope}));all.push({id:s.currentIdentity??s.defaultIdentityId!,scope:s});
 const views:string[]=[];const impact=all.sort((a,b)=>a.id.localeCompare(b.id)).map(({id,scope})=>{
   const tabs=Object.values(scope.groups).flatMap(g=>g.tabs.map(t=>[g.id,t.id,t.navId,t.phase]));if(scope.preferences.network.mode==="app"){for(const row of tabs)if(row[3]==="ready"||row[3]==="loading")views.push(id===s.currentIdentity?String(row[1]):"private-view-"+views.length)}
   return [id,scope.preferences.revision,tabs];
 });
 const resources=JSON.stringify([s.generation,config(current),config(args.config),impact]);
 reviews=reviews.filter(r=>r.until>Date.now());
 if(cmd==="browser_app_proxy_preflight"){
   if(args.expected&&JSON.stringify(config(args.expected))!==JSON.stringify(config(current)))throw browserError("STALE_OWNER",true,"proxy-preflight-stale");
   let k=reviews.find(r=>r.resources===resources);if(!k){k={key:nextId(s,"proxy-review"),resources,until:Date.now()+120000};reviews=reviews.slice(-15);reviews.push(k);saveState(s)}
   return {token:k.key,state:"allowed",items:[],rebuildViews:views,platformLeaveSupported:false} satisfies BrowserLeaveRequirement;
 }
 if(cmd==="save_app_proxy_config"){
   if(JSON.stringify(config(args.config))===JSON.stringify(config(current)))return;
   const k=reviews.find(r=>r.key===args.approvalToken);reviews=reviews.filter(r=>r!==k);
   if(!k||k.resources!==resources)throw browserError("STALE_OWNER",true,"proxy-preflight-stale");
   current={...(args.config as AppProxyConfig)};return;
 }
 throw browserError("POLICY_DENIED",false,"proxy-settings-command");
}
