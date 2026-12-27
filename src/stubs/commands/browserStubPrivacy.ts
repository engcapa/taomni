//! Preview fixture: model only the browser data it owns. Never claim that a
//! WebView cookie jar, cache or OS grant was deleted by a renderer.
import {categories,type Category,type Review,type Outcome,type Selection,type Pair} from "../../lib/ipc/browserPrivacy";
import {browserError,currentWindowLabel,loadState,saveState,selectStubScope} from "./browserStubState";
import {previewSiteClear} from "./browserStubSites";
type Ticket={review:Review;generation:string|undefined;revision:number;expires:number};
let pending:Ticket|undefined;
const hours={hour:1,day:24,week:168,month:720,all:0};
const native=(c:Category)=>c==="cookies"||c==="cache";
const key=()=>typeof crypto.randomUUID==="function"?crypto.randomUUID():`preview-${Date.now()}-${Math.random()}`;
export function previewPrivacy(command:string,args:Record<string,unknown>){
 const s=loadState();
 if(currentWindowLabel()!=="main")throw browserError("POLICY_DENIED",false,"clear-ordinary-settings");
 const identities=(s.identities??[]).map(i=>[i.id,i.name]),revision=s.identityRevision??0;
 if(command==="browser_privacy_targets")return {revision,current:s.currentIdentity??s.defaultIdentityId,identities};
 if(command==="browser_privacy_review"){
  const x=args.selection as Selection;
  if(!x||x.revision!==revision||!Array.isArray(x.identities)||!Array.isArray(x.categories)||!x.identities.length||!x.categories.length||!(x.range in hours)||x.identities.some(id=>!identities.some(i=>i[0]===id))||x.categories.some(c=>!categories.includes(c))||new Set(x.identities).size!==x.identities.length||new Set(x.categories).size!==x.categories.length)throw browserError("STALE_OWNER",true,"clear-selection");
  const until=Date.now(),since=x.range==="all"?0:Math.max(0,until-hours[x.range]*3600000);
  const review={token:key(),range:x.range,pairs:x.identities.flatMap(identityId=>x.categories.map(category=>({identityId,category}))),since,until,broader:x.categories.some(native)&&(x.range!=="all"||!x.categories.includes("cookies")||!x.categories.includes("cache"))};
  pending={review,generation:s.generation,revision,expires:until+120000};return review;
 }
 const b=pending;if(!b||b.review.token!==args.token||b.generation!==s.generation||b.revision!==revision||Date.now()>=b.expires)throw browserError("STALE_OWNER",true,"clear-review");
 if(b.review.broader&&args.acceptBroader!==true)throw browserError("POLICY_DENIED",false,"clear-wider-consent");
 pending=undefined;const before=s.currentIdentity??s.defaultIdentityId!,cleared:Pair[]=[],failed:Outcome["failed"]=[];
 const inside=(n:number)=>n>=b.review.since&&n<=b.review.until;
 try{for(const pair of b.review.pairs){
   selectStubScope(s,pair.identityId);
   if(native(pair.category)){failed.push({pair,reason:"native-site-store-unavailable-in-preview"});continue;}
   if(pair.category==="project-grants"){failed.push({pair,reason:"project-grants-unavailable"});continue;}
   if(pair.category==="history"){s.history=s.history.filter(r=>!inside(r.visitedAt));s.closedStack=s.closedStack.filter(r=>!inside(r.closedAt??0));}
   if(pair.category==="download-records")s.downloads=s.downloads.filter(d=>!(["completed","cancelled"].includes(d.state)&&inside(d.completedAt??d.updatedAt)));
   if(pair.category==="restore"&&s.pendingRestore&&inside(s.restoreTimestamp??0))s.pendingRestore=null;
   if(pair.category==="site-permissions")previewSiteClear(s,b.review.since,b.review.until);
   cleared.push(pair);
 }}finally{selectStubScope(s,before);saveState(s);}
 const retry=failed.length?{...b.review,token:key(),pairs:failed.map(f=>f.pair),broader:b.review.broader&&failed.some(f=>native(f.pair.category))}:null;
 if(retry)pending={...b,review:retry,expires:Date.now()+120000};return {cleared,failed,retry};
}
