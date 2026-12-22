import { invoke } from "@tauri-apps/api/core";
export type SiteCapability="camera"|"microphone"|"camera-microphone"|"geolocation"|"notifications"|"clipboard-read"|"popup"|"automatic-downloads"|"local-network"|"autoplay"|"webrtc"|{external:string};
export type RuleSet={revision:number;rows:{capability:SiteCapability;allow:boolean;duration:"session"|"persistent"}[]};
export interface SiteInfo {
  tabId: string; navId: number; origin: string | null;
  state: "local"|"pending"|"https"|"http"|"tls-rejected"|"unavailable";
  certificate: {status:"verified"|"mixed"|"rejected"|"not-exposed"|"not-applicable"; subject:string|null; issuer:string|null};
  routeState: "applied"|"blocked"|"pending"|"unavailable"; egress: "direct"|"app"|"custom"|null; private:boolean; rules:RuleSet|null; permissionEngine:"preview"|"unattached"|"webview2"|"webkitgtk"|"wkwebview";
}
export const browserSiteInfo=(leaseId:string,epoch:number,tabId:string,navId:number)=>invoke<SiteInfo>("browser_site_info",{leaseId,epoch,tabId,navId});

export const browserSiteRevoke=(leaseId:string,epoch:number,tabId:string,navId:number,revision:number,capability:SiteCapability)=>invoke<void>("browser_site_rule_revoke",{leaseId,epoch,tabId,navId,revision,capability});
