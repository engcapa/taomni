import {proxyEdit} from "../../lib/ipc/proxyEditor";
import {beforeEach,expect,it} from "vitest";
import {invoke} from "../tauri-core";
import type {AppProxyConfig} from "../../lib/ipc/proxy";
import type {BrowserLeaveRequirement,BrowserMount} from "../../lib/ipc/browser";
import type {IdentityActivateResult,IdentityApplyResult} from "../../lib/ipc/browserIdentity";
import {loadState,resetBrowserStubForTests,saveState} from "./browserStubState";
import {resetProxyPreview} from "./browserStubGlobalProxy";
beforeEach(()=>{resetBrowserStubForTests();resetProxyPreview()});
it("binds the settings-shell approval to the other regular contexts as well as the edited candidate",async()=>{
 await invoke<BrowserMount>("browser_open",{mountId:"global-main",protocol:1});
 let initial=await invoke<AppProxyConfig>("get_app_proxy_config");let candidate={...initial,enabled:true,host:"fixture.example",port:8123};
 const pre=()=>invoke<BrowserLeaveRequirement>("browser_app_proxy_preflight",{expected:proxyEdit(initial),config:proxyEdit(candidate)});
 const a=await pre();expect((await pre()).token).toBe(a.token);
 const state=loadState();state.preferences.network.mode="app";const page=Object.values(state.groups)[0].tabs[0];page.phase="ready";page.committedUrl="https://private.fixture.example/";saveState(state);
 const created=await invoke<IdentityApplyResult>("browser_identity_apply",{requestId:"make-scope",expectedRevision:state.identityRevision,action:{type:"create",name:"Second"}});
 const id=created.directory.identities.find(x=>x.name==="Second")!.id;
 await invoke<IdentityActivateResult>("browser_identity_activate",{requestId:"switch",mountId:"global-main",identityId:id});
 await expect(invoke("save_app_proxy_config",{config:proxyEdit(candidate),approvalToken:a.token})).rejects.toMatchObject({detailId:"proxy-editor-stale"});const fresh=await invoke<AppProxyConfig>("get_app_proxy_config");expect(fresh.editId).not.toBe(initial.editId);expect(fresh.host).toBe(initial.host);initial=fresh;candidate={...candidate,editId:fresh.editId};
 const b=await pre();expect(b.token).not.toBe(a.token);expect(b.rebuildViews.length).toBeGreaterThan(0);expect(JSON.stringify(b)).not.toContain("private.fixture.example");
 await invoke("save_app_proxy_config",{config:proxyEdit(candidate),approvalToken:b.token});expect(await invoke("get_app_proxy_config")).toMatchObject({host:candidate.host,port:candidate.port,enabled:true});
 await expect(invoke("browser_app_proxy_preflight",{config:proxyEdit(initial),expected:proxyEdit(initial)})).rejects.toMatchObject({detailId:"proxy-editor-stale"});
});


it("never returns stored authentication in either read path and rejects storage-shaped writes",async()=>{
 const state=loadState();for(const c of [state.preferences.network.custom,state.preferences.localHtml.network.custom]){
 c.username="qa-account";c.session_id="qa-private-session";c.password_ref="vault:qa-private-value"}saveState(state);
 const prefs=await invoke<import("../../lib/ipc/browser").BrowserPreferences>("browser_preferences_read");
 expect(prefs.network.custom).toMatchObject({hasUsername:true,hasPassword:true,hasSession:true});
 expect(JSON.stringify(prefs)).not.toMatch(/qa-account|qa-private|vault:|password_ref|session_id/);
 const mount=await invoke<BrowserMount>("browser_open",{mountId:"read-safe",protocol:1});
 for(const action of [{type:"preferences.read"},{type:"network.read"}]) {
   const out=await invoke("browser_apply",{leaseId:mount.leaseId,epoch:mount.epoch,requestId:action.type,baseRevision:0,action});expect(JSON.stringify(out)).not.toMatch(/qa-account|qa-private|vault:|password_ref|session_id/);
 }
 await expect(invoke("browser_preferences_write",{expectedRevision:prefs.revision,preferences:{...state.preferences,network:{...state.preferences.network,custom:{...state.preferences.network.custom,password_ref:"vault:qa-alternate"}}}})).rejects.toMatchObject({detailId:"proxy-editor-input"});
 expect(loadState().preferences.network.custom.password_ref).toBe("vault:qa-private-value");
});
