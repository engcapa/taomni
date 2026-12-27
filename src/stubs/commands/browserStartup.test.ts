import {beforeEach,expect,it} from "vitest";
import {invokeBrowser,resetBrowserStubTimersForTests} from "./browser";
import {loadState,saveState,resetBrowserStubForTests,browserQa} from "./browserStubState";
import {resetStartupForNextLaunch} from "./browserStubCommands";
import type {BrowserMount} from "../../lib/ipc/browser";
beforeEach(()=>{resetBrowserStubForTests();resetBrowserStubTimersForTests()});
const mount=()=>invokeBrowser<BrowserMount>("browser_open",{mountId:crypto.randomUUID(),protocol:1});
const boot=(m:BrowserMount,dismiss=false)=>invokeBrowser<string>("browser_identity_startup",{leaseId:m.leaseId,epoch:m.epoch,dismiss});
it("keeps configuration for the next launch, rejects an old mount and cancels the chooser without navigation",async()=>{
 const a=await mount(),s=loadState();await invokeBrowser("browser_identity_apply",{requestId:"boot",expectedRevision:s.identityRevision,action:{type:"setStartup",mode:"chooseIdentity"}});
 expect(await boot(a)).toBe("none");resetStartupForNextLaunch();const b=await mount();await expect(boot(a)).rejects.toMatchObject({code:"STALE_OWNER"});expect(await boot(b)).toBe("choose");expect(await boot(b,true)).toBe("none");expect(await boot(b)).toBe("none");expect(browserQa.navigations).toEqual([]);
});
it("the preview cannot claim native vault/site/route readiness or load pending history on its own",async()=>{
 const s=loadState();s.startupMode="autoRestore";s.pendingRestore={generation:12,entries:[],totalRestorable:1,promptDismissed:false} as typeof s.pendingRestore;saveState(s);const a=await mount();
 expect(await boot(a)).toBe("blocked");expect(browserQa.navigations).toEqual([]);expect(loadState().pendingRestore?.generation).toBe(12);
});
