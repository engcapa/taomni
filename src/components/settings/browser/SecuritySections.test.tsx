import {afterEach,expect,it,vi} from "vitest";
import {cleanup,fireEvent,render,screen,waitFor} from "@testing-library/react";
import {BrowserSecurityFacts,DownloadsSettings,useSecurityScope} from "./SecuritySections";
import {changedSections,resetBrowserPreferences} from "./defaults";
import {defaultBrowserPreferences} from "../../../lib/ipc/browser";
import {proxyEdit} from "../../../lib/ipc/proxyEditor";
const f=vi.hoisted(()=>vi.fn());
vi.mock("../../../lib/ipc/browserSecurity",()=>({browserSettingsScope:f}));
afterEach(()=>{cleanup();f.mockReset()});
function Probe(){const data=useSecurityScope();return <><BrowserSecurityFacts data={data}/><DownloadsSettings data={data}/></>}
const base={identity:"A",generation:"g",showCompleted:true,security:{platform:"preview",engine:null,engineVersion:null,observations:{},isolated:null,limitations:[]}};
it("distinguishes unmeasured engine/transport from proven disabled and never persists simulated protection",async()=>{
 f.mockResolvedValueOnce(base).mockResolvedValue({...base,security:{...base.security,platform:"linux",engine:"WebKitGTK 2.52.1",engineVersion:"2.52.1",observations:{webRtcDisabled:true,processSandbox:false}}});
 render(<Probe/>);expect(await screen.findByText(/preview cannot inspect a native engine/i)).toBeVisible();
 expect(screen.getByText("No independent transport measurement")).toBeVisible();
 fireEvent.click(screen.getByTestId("browser-security-refresh"));
 expect(await screen.findByText("2.52.1")).toBeVisible();expect(screen.getByText("Disabled on the configured view")).toBeVisible();expect(screen.getByText("Reported unavailable or off")).toBeVisible();
});
it("does not reissue a stale identity's download write in its successor",async()=>{
 f.mockResolvedValueOnce(base).mockRejectedValueOnce(new Error("settings-identity")).mockResolvedValue({...base,identity:"B",showCompleted:false});
 render(<Probe/>);const c=screen.getByTestId("browser-settings-show-completed");
 await waitFor(()=>expect(c).toBeEnabled());fireEvent.click(c);await waitFor(()=>expect(c).toBeDisabled());expect(f).toHaveBeenNthCalledWith(2,base,false);
 fireEvent.click(screen.getByTestId("browser-security-refresh"));await waitFor(()=>expect(c).toBeEnabled());expect(c).not.toBeChecked();expect(f).toHaveBeenCalledTimes(3);
});
it("reset strips existing credentials through an owner-bound edit and does not count a fresh token as a modified default",()=>{
 const p=defaultBrowserPreferences();p.network.custom={...p.network.custom,projectionVersion:1,editId:"native-a",hasPassword:false,hasSession:false};
 expect(changedSections(p).sections).toBe(0);p.network.custom.hasPassword=true;expect(changedSections(p).network).toBe(true);
 const d=resetBrowserPreferences(p);expect(proxyEdit(d.network.custom)).toMatchObject({editId:"native-a",usernameChange:"",passwordChange:"",sessionChange:""});expect(changedSections(d).network).toBe(false);expect(p.network.custom.hasPassword).toBe(true);
 delete p.network.custom.editId;expect(()=>resetBrowserPreferences(p)).toThrow("proxy-editor-owner");
});

it("describes a measured reputation request without claiming an online verdict; missing or off are distinct",async()=>{
 f.mockResolvedValueOnce({...base,security:{...base.security,platform:"windows",safeBrowsing:"requested"}}).mockResolvedValueOnce({...base,security:{...base.security,platform:"windows",safeBrowsing:"off"}});
 render(<Probe/>);expect(await screen.findByText(/engine requests its built-in warning/i)).toBeVisible();
 expect(screen.getByTestId("browser-security-report")).toHaveAttribute("data-reputation","requested");
 expect(screen.getByTestId("browser-engine-advice")).toHaveTextContent(/older version alone does not block/i);
 fireEvent.click(screen.getByTestId("browser-security-refresh"));expect(await screen.findByText(/built-in warning setting is off/i)).toBeVisible();
});
