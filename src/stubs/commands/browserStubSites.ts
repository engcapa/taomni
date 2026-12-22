import type {BrowserStubState} from "./browserStubState";
import type {RuleSet} from "../../lib/ipc/browserSite";
const sessions=new Map<string,Set<string>>();
function id(s:BrowserStubState){return JSON.stringify([s.generation,s.currentIdentity]);}
export function previewSiteRows(s:BrowserStubState,origin:string):RuleSet{
 const session=sessions.get(id(s))?.has(origin),deny=s.popupDenied?.includes(origin),always=s.popupSites?.includes(origin);
 return {revision:s.sitePermissionRevision??0,rows:session||deny||always?[{capability:"popup",allow:!deny,duration:session?"session":"persistent"}]:[]};
}
export function previewSiteChoice(s:BrowserStubState,origin:string,choice:"always"|"session"|"always-deny"|"forget"){
 const key=id(s),rows=sessions.get(key)??new Set<string>();rows.delete(origin);
 s.popupSites=(s.popupSites??[]).filter(v=>v!==origin);s.popupDenied=(s.popupDenied??[]).filter(v=>v!==origin);
 if(choice==="session")rows.add(origin);if(choice==="always")s.popupSites.push(origin);if(choice==="always-deny")s.popupDenied.push(origin);
 sessions.set(key,rows);s.sitePermissionRevision=(s.sitePermissionRevision??0)+1;
}
