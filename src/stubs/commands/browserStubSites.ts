import type {BrowserStubState} from "./browserStubState";
import type {RuleSet} from "../../lib/ipc/browserSite";
const sessions=new Map<string,Map<string,number>>();
function id(s:BrowserStubState){return JSON.stringify([s.generation,s.currentIdentity]);}
export function previewSiteRows(s:BrowserStubState,origin:string):RuleSet{
 const session=sessions.get(id(s))?.has(origin),deny=s.popupDenied?.includes(origin),always=s.popupSites?.includes(origin);
 return {revision:s.sitePermissionRevision??0,rows:session||deny||always?[{capability:"popup",allow:!deny,duration:session?"session":"persistent"}]:[]};
}
export function previewSiteChoice(s:BrowserStubState,origin:string,choice:"always"|"session"|"always-deny"|"forget"){
 const key=id(s),rows=sessions.get(key)??new Map<string,number>();rows.delete(origin);
 s.popupSites=(s.popupSites??[]).filter(v=>v!==origin);s.popupDenied=(s.popupDenied??[]).filter(v=>v!==origin);
 delete (s.siteDecisionTimes??={})[origin];if(choice==="session")rows.set(origin,Date.now());if(choice==="always"||choice==="always-deny")s.siteDecisionTimes[origin]=Date.now();if(choice==="always")s.popupSites.push(origin);if(choice==="always-deny")s.popupDenied.push(origin);
 sessions.set(key,rows);s.sitePermissionRevision=(s.sitePermissionRevision??0)+1;
}

export function previewSiteClear(s:BrowserStubState,since:number,until:number){
 const matches=(n:number)=>n>=since&&n<=until, rows=sessions.get(id(s));
 rows?.forEach((time,origin)=>{if(matches(time))rows.delete(origin);});
 const keep=(o:string)=>!matches(s.siteDecisionTimes?.[o]??0);
 s.popupSites=s.popupSites?.filter(keep);s.popupDenied=s.popupDenied?.filter(keep);
 for(const [o,n]of Object.entries(s.siteDecisionTimes??{}))if(matches(n))delete s.siteDecisionTimes![o];
 s.sitePermissionRevision=(s.sitePermissionRevision??0)+1;
}
