import {beforeEach,expect,it} from "vitest";
import {invokeBrowser} from "./browser";
import {loadState,saveState,resetBrowserStubForTests} from "./browserStubState";
import type {IdentityApplyResult} from "../../lib/ipc/browserIdentity";
import type {BrowserPreferences,BrowserMount} from "../../lib/ipc/browser";
import type {BrowserSettingsScope} from "../../lib/ipc/browserSecurity";
beforeEach(()=>resetBrowserStubForTests());
it("preview exposes no native facts and can only commit a display change to the current identity",async()=>{
 const a=await invokeBrowser<BrowserSettingsScope>("browser_settings_scope");expect(a.security.engineVersion).toBeNull();expect(a.security.observations.processSandbox).toBeUndefined();
 const draft={identity:a.identity,generation:a.generation,expected:a.showCompleted,showCompleted:!a.showCompleted};
 const saved=await invokeBrowser<BrowserSettingsScope>("browser_settings_scope",{change:draft});expect(saved.showCompleted).toBe(!a.showCompleted);
 await expect(invokeBrowser("browser_settings_scope",{change:draft})).rejects.toMatchObject({detailId:"settings-identity"});
 const s=loadState();s.currentIdentity="another";saveState(s);
 await expect(invokeBrowser("browser_settings_scope",{change:{...draft,expected:saved.showCompleted}})).rejects.toMatchObject({detailId:"settings-identity"});
});

it("returns the actual ordinary preference owner and treats an observed owner as comparison, not routing",async()=>{
 const mount=await invokeBrowser<BrowserMount>("browser_open",{mountId:"settings-migration",protocol:1});
 const readonly=await invokeBrowser("browser_apply",{leaseId:mount.leaseId,epoch:mount.epoch,requestId:"read-only-settings",baseRevision:0,action:{type:"preferences.read"}});
 expect(JSON.stringify(readonly)).not.toContain('"regularOwner"');
 const first=await invokeBrowser<BrowserPreferences>("browser_preferences_read");
 expect(first.regularOwner).toBeTruthy();
 const created=await invokeBrowser<IdentityApplyResult>("browser_identity_apply",{requestId:"other-settings-owner",
   expectedRevision:loadState().identityRevision,action:{type:"create",name:"Other settings owner"}});
 const id=created.directory.identities.find(v=>v.name==="Other settings owner")!.id;
 await invokeBrowser("browser_identity_activate",{requestId:"switch-settings-owner",mountId:"settings-migration",identityId:id});
 const before=loadState().preferences,edit={...first,linkTarget:"system",network:{...first.network,custom:{keep:true}},
   localHtml:{...first.localHtml,network:{...first.localHtml.network,custom:{keep:true}}}};
 await expect(invokeBrowser("browser_preferences_write",{expectedRevision:before.revision,preferences:edit}))
   .rejects.toMatchObject({code:"STALE_OWNER",detailId:"settings-identity"});
 expect(loadState().preferences).toEqual(before);
 const actual=await invokeBrowser<BrowserPreferences>("browser_preferences_read");
 expect(actual.regularOwner).toBe(id);
 expect(loadState().preferences).not.toHaveProperty("regularOwner"); // projection only
});
