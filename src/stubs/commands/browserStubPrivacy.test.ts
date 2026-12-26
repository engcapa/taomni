import {beforeEach,expect,it} from "vitest";
import {invokeBrowser} from "./browserStubCommands";
import {loadState,saveState,resetBrowserStubForTests,selectStubScope} from "./browserStubState";
import type {Outcome,Review,Targets} from "../../lib/ipc/browserPrivacy";
beforeEach(()=>{localStorage.clear();resetBrowserStubForTests();});
it("review and cancel are inert, current identity and timestamps bound the actual IPC, and old tokens cannot reapply",async()=>{
 const s=loadState(), id=s.defaultIdentityId!, now=Date.now();
 s.identities!.push({...s.identities![0],id:"idn-second",name:"other",isDefault:false});s.identityRevision!++;
 s.history=[{id:"old",url:"https://fixture.example/old",title:"older",visitedAt:now-8_000_000},{id:"recent",url:"https://fixture.example/recent",title:"recent",visitedAt:now-1}];
 selectStubScope(s,"idn-second");s.history=[{id:"other",url:"https://other.example",title:"other",visitedAt:now}];selectStubScope(s,id);saveState(s);
 const targets=await invokeBrowser<Targets>("browser_privacy_targets");const make=(identities:string[])=>invokeBrowser<Review>("browser_privacy_review",{selection:{identities,revision:targets.revision,categories:["history","cookies"],range:"hour"}});
 await expect(make(["remote"])).rejects.toMatchObject({code:"STALE_OWNER"});const review=await make([id]);expect(review.broader).toBe(true);expect(loadState().history).toHaveLength(2);
 await expect(invokeBrowser("browser_privacy_apply",{token:review.token,acceptBroader:false})).rejects.toMatchObject({code:"POLICY_DENIED"});expect(loadState().history).toHaveLength(2);
 const res=await invokeBrowser<Outcome>("browser_privacy_apply",{token:review.token,acceptBroader:true});expect(res.cleared).toEqual([{identityId:id,category:"history"}]);expect(res.retry?.pairs).toEqual([{identityId:id,category:"cookies"}]);expect(loadState().history.map(x=>x.id)).toEqual(["old"]);const after=loadState();selectStubScope(after,"idn-second");expect(after.history.map(x=>x.id)).toEqual(["other"]);
 await expect(invokeBrowser("browser_privacy_apply",{token:review.token,acceptBroader:true})).rejects.toMatchObject({code:"STALE_OWNER"});
});
