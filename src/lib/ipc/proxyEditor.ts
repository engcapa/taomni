import {invoke} from "@tauri-apps/api/core";
import type {AppProxyConfig} from "./proxy";
export type ProxyArea="application"|"web"|"local-html";
export interface SafeProxyFields{
 projectionVersion?:1;area?:ProxyArea;editId?:string;hasUsername?:boolean;hasPassword?:boolean;hasSession?:boolean;
 activeEndpoint?:{host:string;port:number;kind:string;needsPassword:boolean};
 usernameChange?:string;passwordChange?:string;sessionChange?:string;
}
export interface ProxyChoice{id:string;name:string;host:string;port:number}
/** Compatibility fields are always blank for native protected views. Only the
 * opaque edit object below is sent back; those blanks never erase a secret. */
export function decodeProxy(c:AppProxyConfig):AppProxyConfig{
 if(c.projectionVersion===1)return {projectionVersion:1,area:c.area,editId:c.editId,enabled:c.enabled,mode:c.mode,kind:c.kind,host:c.host,port:c.port,hasUsername:c.hasUsername,hasPassword:c.hasPassword,hasSession:c.hasSession,...(c.activeEndpoint?{activeEndpoint:{host:c.activeEndpoint.host,port:c.activeEndpoint.port,kind:c.activeEndpoint.kind,needsPassword:c.activeEndpoint.needsPassword}}:{}),username:"",password_ref:"",session_id:""};
 // Legacy native builds cannot issue an owner-bound editor. Do not expose
 // their storage representation or enable writes using foreign IDs.
 return {projectionVersion:1,enabled:Boolean(c.enabled),mode:c.mode,kind:c.kind,host:"",port:c.port,
  hasUsername:Boolean(c.username),hasPassword:Boolean(c.password_ref),hasSession:Boolean(c.session_id),username:"",password_ref:"",session_id:""};
}
export function proxyEdit(c:AppProxyConfig){
 if(c.projectionVersion!==1)return {keep:true};
 if(!c.editId)return {keep:true};
 return {editId:c.editId,enabled:c.enabled,mode:c.mode,kind:c.kind,host:c.host,port:c.port,
 ...(c.usernameChange===undefined?{}:{usernameChange:c.usernameChange}),...(c.passwordChange===undefined?{}:{passwordChange:c.passwordChange}),
 ...(c.sessionChange===undefined?{}:{sessionChange:c.sessionChange})};
}
export const proxyChoices=(c:AppProxyConfig)=>invoke<ProxyChoice[]>("proxy_editor_options",{area:c.area,editId:c.editId});
export const stageProxyPassword=(c:AppProxyConfig,password:string)=>invoke<string>("proxy_editor_stage",{area:c.area,editId:c.editId,password});
export const discardProxyPassword=(c:AppProxyConfig,change:string)=>invoke<void>("proxy_editor_discard",{area:c.area,editId:c.editId,change});
export const testOwnedProxy=(c:AppProxyConfig)=>invoke<string>("proxy_editor_test",{area:c.area,edit:proxyEdit(c)});
export const saveOwnedProxySession=(c:AppProxyConfig)=>invoke<string>("proxy_editor_save_session",{area:c.area,edit:proxyEdit(c)});
