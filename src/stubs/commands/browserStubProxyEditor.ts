/** Preview enforces the same *public* contract. It never accepts or persists
 * a new password or claims to test a real route or write a native Vault. */
import type {BrowserPreferences} from "../../lib/ipc/browser";
import type {AppProxyConfig} from "../../lib/ipc/proxy";
import type {ProxyArea} from "../../lib/ipc/proxyEditor";
import { browserError, currentWindowLabel, existingPreviewState, loadState } from "./browserStubState";
import {loadSessions} from "./session";
type Slot={id:string;owner:string;base:string;expires:number;choices:Map<string,string>};
const slots=new Map<string,Slot>();
let actor="";
function fail(detail:string):never{throw browserError("POLICY_DENIED",false,detail)}
const id=()=>crypto.randomUUID();
const safeHost=(s:string)=>{if(!s)return "";if(!/^[a-zA-Z0-9.:\u005b\u005d-]+$/.test(s)||s.length>253)return "";try{return new URL("http://"+s).hostname?s:""}catch{return ""}};
function owner(area: ProxyArea) {
  const state = area === "application" ? existingPreviewState() : loadState();
  const context = state
    ? JSON.stringify([state.generation, state.currentIdentity, state.identityRevision])
    : "unbound";
  if (context !== actor) {
    // Opening the first consumer adds a review obligation. A later identity
    // switch or generation change retires all previous edits.
    if (actor !== "unbound") slots.clear();
    actor = context;
  }
  return JSON.stringify([area === "application" ? "application" : context, area, currentWindowLabel()]);
}
function raw(c:AppProxyConfig){return JSON.stringify([c.enabled,c.mode,c.kind,c.host,c.port,c.username,c.password_ref,c.session_id])}
function lookup(a:ProxyArea,c:AppProxyConfig,t:unknown){const o=owner(a),s=slots.get(String(t));if(currentWindowLabel()!=="main"||!s||s.owner!==o||s.base!==raw(c)||s.expires<=Date.now())fail("proxy-editor-stale");return s}
function endpoint(c:AppProxyConfig){if(!c.enabled)return;let {host,port,kind}=c,needsPassword=!!c.password_ref;
 if(c.mode==="session"){const row=loadSessions().find(r=>r.session_type==="Proxy"&&r.id===c.session_id);if(!row)return;try{const opt=JSON.parse(row.options_json);host=row.host;port=row.port;kind=opt.proxyKind??"http";needsPassword=!!opt.passwordRef}catch{return}}
 if(!safeHost(host)||!(port>0&&port<=65535)||!["http","socks5"].includes(kind))return;return {host,port,kind,needsPassword};}
export function view(a:ProxyArea,c:AppProxyConfig,mutable=true){
 const key=owner(a);let editId:string|undefined;
 for(const [t,s] of slots)if(s.expires<=Date.now()||(s.owner===key&&s.base!==raw(c)))slots.delete(t);
 if(mutable&&currentWindowLabel()==="main"){
   const base=raw(c);let s=[...slots.values()].find(s=>s.owner===key&&s.base===base);
   if(!s){if(slots.size>=128)slots.delete(slots.keys().next().value!);s={id:id(),owner:key,base,expires:Date.now()+900000,choices:new Map()};slots.set(s.id,s)}editId=s.id;
 }
 return {projectionVersion:1,area:a,enabled:c.enabled,mode:["manual","session"].includes(c.mode)?c.mode:"invalid",kind:["http","socks5"].includes(c.kind)?c.kind:"invalid",host:safeHost(c.host),port:c.port,
 hasUsername:!!c.username,hasPassword:!!c.password_ref,hasSession:!!c.session_id,...(editId?{editId}:{}),...(a==="application"&&endpoint(c)?{activeEndpoint:endpoint(c)}:{})} as unknown as AppProxyConfig;
}
export function planned(a:ProxyArea,c:AppProxyConfig,input:unknown,keep=false):AppProxyConfig{
 if(!input||typeof input!=="object")fail("proxy-editor-input");const e=input as Record<string,unknown>;
 if(keep&&e.keep===true&&Object.keys(e).length===1)return {...c};
 if(Object.keys(e).some(k=>!["editId","enabled","mode","kind","host","port","usernameChange","passwordChange","sessionChange"].includes(k)))fail("proxy-editor-input");
 const s=lookup(a,c,e.editId);
 if(typeof e.enabled!=="boolean"||typeof e.host!=="string"||(e.host!==""&&!safeHost(e.host))||!["manual","session"].includes(String(e.mode))||!["http","socks5"].includes(String(e.kind))||!Number.isInteger(e.port)||Number(e.port)<=0||Number(e.port)>65535)fail("proxy-editor-input");
 const t={...c,enabled:e.enabled,mode:String(e.mode),kind:String(e.kind),host:e.host,port:Number(e.port)};
 if(t.host!==c.host||t.kind!==c.kind||t.port!==c.port){t.username="";t.password_ref=""}
 if(e.usernameChange!==undefined){if(typeof e.usernameChange!=="string"||e.usernameChange.length>256||/[\x00-\x1f]/.test(e.usernameChange))fail("proxy-editor-input");if(t.username!==e.usernameChange)t.password_ref="";t.username=e.usernameChange?"preview-configured-user":""}
 if(e.passwordChange!==undefined){if(e.passwordChange!=="")fail("native-vault-required");t.password_ref=""}
 if(e.sessionChange!==undefined)t.session_id=e.sessionChange===""?"":s.choices.get(String(e.sessionChange))??fail("proxy-editor-stale");
 return t;
}
export function editorCommand(cmd:string,a:ProxyArea,c:AppProxyConfig,args:Record<string,unknown>){
 const s=lookup(a,c,args.editId??(args.edit as {editId?:string})?.editId);
 if(cmd==="proxy_editor_options"){
  const rows=loadSessions().filter(r=>r.session_type==="Proxy");if(rows.length>512)fail("proxy-session-limit");
  const result=rows.map(r=>{let handle=[...s.choices].find(([,v])=>v===r.id)?.[0];if(!handle){handle=id();s.choices.set(handle,r.id)}return {id:handle,name:r.name.replace(/[\x00-\x1f]/g,"").slice(0,160),host:safeHost(r.host),port:r.port}});
  for(const k of s.choices.keys())if(!result.some(r=>r.id===k))s.choices.delete(k);return result;
 }
 if(cmd==="proxy_editor_discard")return;
 fail("native-proxy-required");
}
function regularOwner():string|null {
 const s=loadState(),label=currentWindowLabel(),context=s.identityBindings?.[label]?.context;
 return context ? context.kind==="regular" ? context.identityId??null : null
   : label==="main" ? s.currentIdentity??s.defaultIdentityId??null : null;
}
export function publicPrefs(p:BrowserPreferences,mutable=true):BrowserPreferences{
 const {regularOwner:_projection,...stored}=p;
 return {...stored,...(mutable?{regularOwner:regularOwner()}:{}),network:{...p.network,custom:view("web",p.network.custom,mutable)},localHtml:{...p.localHtml,network:{...p.localHtml.network,custom:view("local-html",p.localHtml.network.custom,mutable)}}};
}
export function privatePrefs(p:BrowserPreferences,base:BrowserPreferences):BrowserPreferences{
 const {regularOwner:observed,...edited}=p;
 if(observed!==undefined && observed!==regularOwner())throw browserError("STALE_OWNER",true,"settings-identity");
 return {...edited,network:{...p.network,custom:planned("web",base.network.custom,p.network.custom,true)},localHtml:{...p.localHtml,network:{...p.localHtml.network,custom:planned("local-html",base.localHtml.network.custom,p.localHtml.network.custom,true)}}};
}
export function resetProxyEditors(){slots.clear();actor=""}
