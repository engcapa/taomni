import { describe, expect, it } from "vitest";
import { defaultBrowserPreferences, type BrowserNetworkPreferences } from "../../lib/ipc/browser";
import { previewEgressChanged } from "./browserStubRouteChanges";

const direct = defaultBrowserPreferences().network;
const app = {...direct, mode:"app" as const};
const endpoint = {...direct.custom, enabled:true, host:"127.0.0.1", port:8317};
const custom: BrowserNetworkPreferences = {mode:"custom", custom:endpoint};

describe("browser preview effective route comparisons", () => {
  it("distinguishes a changed endpoint from identical direct and identical configured selections", () => {
    expect(previewEgressChanged(direct, app, {...endpoint,enabled:false})).toBe(false);
    expect(previewEgressChanged(direct, app, endpoint)).toBe(true);
    expect(previewEgressChanged(app,custom,endpoint)).toBe(false);
    expect(previewEgressChanged(custom,{...custom,custom:{...endpoint,port:8318}},endpoint)).toBe(true);
    expect(previewEgressChanged(direct,direct,endpoint,{...endpoint,host:"localhost"})).toBe(false);
    expect(previewEgressChanged(app,app,endpoint,{...endpoint,host:"localhost"})).toBe(true);
  });
  it("treats configured credentials and selected saved sessions as private equality inputs", () => {
    const compare = (next: typeof endpoint) => previewEgressChanged(custom,{...custom,custom:next},endpoint);
    expect(compare({...endpoint,username:"fixture-only"})).toBe(true);
    expect(compare({...endpoint,password_ref:"fixture-reference"})).toBe(true);
    const saved = {...endpoint, mode:"session" as const, session_id:"session-one"};
    expect(previewEgressChanged({mode:"custom",custom:saved},{mode:"custom",custom:{...saved,session_id:"session-two"}},endpoint)).toBe(true);
  });
});
