import type {BrowserTab} from "../../lib/ipc/browser";

/** Only display the origin of the attempted page. Even expanded diagnostic
 * text and clipboard copy omit the path, query and fragment. */
export function failedOrigin(tab:BrowserTab):string|null {
  const raw=tab.phase==="failed"?tab.pendingUrl:tab.retry?.url;
  try{const u=new URL(raw??"");return /^https?:$/.test(u.protocol)&&!u.username&&!u.password?u.origin:null}catch{return null}
}
export function externalRecovery(tab:BrowserTab):boolean{
  if(tab.phase!=="failed"||!failedOrigin(tab)||tab.pendingUrl!==tab.retry?.url||tab.retry?.method!=="GET"||!tab.retry.replayable)return false;
  const e=tab.error;
  return e?.code==="TLS_FAILED"?tab.pendingUrl!.startsWith("https://"):e?.code==="TIMEOUT"||(e?.code==="UNAVAILABLE"&&e.detailId==="network");
}
