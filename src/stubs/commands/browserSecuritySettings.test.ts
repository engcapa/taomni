import {beforeEach,expect,it} from "vitest";
import {invokeBrowser} from "./browser";
import {loadState,saveState,resetBrowserStubForTests} from "./browserStubState";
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
