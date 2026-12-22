import { invoke } from "@tauri-apps/api/core";
export interface SiteInfo {
  tabId: string; navId: number; origin: string | null;
  state: "local"|"pending"|"https"|"http"|"tls-rejected"|"unavailable";
  certificate: {status:"verified"|"mixed"|"rejected"|"not-exposed"|"not-applicable"; subject:string|null; issuer:string|null};
  routeState: "applied"|"blocked"|"pending"|"unavailable"; egress: "direct"|"app"|"custom"|null; private:boolean;
}
export const browserSiteInfo=(leaseId:string,epoch:number,tabId:string,navId:number)=>invoke<SiteInfo>("browser_site_info",{leaseId,epoch,tabId,navId});
