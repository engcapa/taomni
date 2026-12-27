import {act,cleanup,fireEvent,render,screen,waitFor} from "@testing-library/react";
import {afterEach,beforeEach,expect,it,vi} from "vitest";
import {BrowserSiteInfo} from "./BrowserSiteInfo";
import {useBrowserStore} from "../../stores/browserStore";
import type {BrowserTab} from "../../lib/ipc/browser";
import type {SiteInfo} from "../../lib/ipc/browserSite";
const {read,revoke}=vi.hoisted(()=>({read:vi.fn(),revoke:vi.fn()}));vi.mock("../../lib/ipc/browserSite",()=>({browserSiteInfo:read,browserSiteRevoke:revoke}));
const tab:BrowserTab={id:"tab-1",kind:"web",order:0,pinned:false,title:"A",committedUrl:"https://site.example/a?hidden=1",pendingUrl:null,navId:8,phase:"ready",canGoBack:false,canGoForward:false,zoom:1};
const info:SiteInfo={tabId:tab.id,navId:8,origin:"https://site.example",state:"https",certificate:{status:"not-exposed",issuer:null,subject:null},routeState:"pending",egress:null,private:false,permissionEngine:"unattached",rules:{rows:[],revision:0}};
beforeEach(()=>{read.mockReset();revoke.mockReset();useBrowserStore.setState({leaseId:"lease-a",epoch:3});});afterEach(cleanup);
it("reads on user interaction, reports only the returned origin and never infers a valid certificate from https",async()=>{
 read.mockResolvedValue(info);render(<BrowserSiteInfo tab={tab}/>);expect(read).not.toHaveBeenCalled();fireEvent.click(screen.getByTestId("browser-site-info"));
 await waitFor(()=>expect(screen.getByTestId("browser-site-origin").textContent).toBe("https://site.example"));expect(read).toHaveBeenCalledWith("lease-a",3,"tab-1",8);expect(screen.getByTestId("browser-site-dialog")).not.toHaveTextContent("hidden=1");expect(screen.getByTestId("browser-site-certificate").textContent).not.toMatch(/verified by|已由原生引擎验证/i);fireEvent.click(screen.getByTestId("browser-site-close"));expect(screen.queryByTestId("browser-site-dialog")).toBeNull();
});
it("does not display a delayed reply after same-tab navigation or identity change",async()=>{
 let done!:(v:SiteInfo)=>void;read.mockReturnValueOnce(new Promise<SiteInfo>(r=>{done=r;}));const view=render(<BrowserSiteInfo tab={tab}/>);fireEvent.click(screen.getByTestId("browser-site-info"));await waitFor(()=>expect(read).toHaveBeenCalledTimes(1));view.rerender(<BrowserSiteInfo tab={{...tab,navId:9,pendingUrl:"https://other.example/"}}/>);done(info);await waitFor(()=>expect(screen.queryByTestId("browser-site-dialog")).toBeNull());expect(screen.queryByText(info.origin!)).toBeNull();
});
it("keeps the original window on a read failure and allows a separate retry",async()=>{
 read.mockRejectedValueOnce(new Error("stale lease")).mockResolvedValueOnce({...info,certificate:{status:"verified",issuer:"Fixture issuer",subject:"Fixture leaf"}});render(<BrowserSiteInfo tab={tab}/>);fireEvent.click(screen.getByTestId("browser-site-info"));fireEvent.click(await screen.findByTestId("browser-site-retry"));expect(await screen.findByText("Fixture issuer")).toBeVisible();expect(read).toHaveBeenCalledTimes(2);
});

it("revokes only the displayed capability using the unchanged live lease, navigation and rule revision",async()=>{
 read.mockResolvedValueOnce({...info,rules:{revision:17,rows:[{capability:"popup",allow:false,duration:"persistent"}]}}).mockResolvedValue(info);revoke.mockResolvedValue(undefined);
 render(<BrowserSiteInfo tab={tab}/>);fireEvent.click(screen.getByTestId("browser-site-info"));fireEvent.click(await screen.findByTestId("browser-site-rule-revoke"));
 await waitFor(()=>expect(screen.getByTestId("browser-site-rules")).toHaveAttribute("data-rule-count","0"));expect(revoke).toHaveBeenCalledExactlyOnceWith("lease-a",3,"tab-1",8,17,"popup");
});

it("reports the applied route of this active tab before its first destination, not the settings form",async()=>{
 read.mockResolvedValue({...info,state:"unavailable",origin:null,routeState:"applied",egress:"custom",certificate:{status:"not-applicable"}});
 render(<BrowserSiteInfo tab={{...tab,committedUrl:null,phase:"blank"}}/>);
 fireEvent.click(screen.getByTestId("browser-site-info"));
 const route=await screen.findByTestId("browser-site-route");
 expect(route).toHaveAttribute("data-route-state","applied");
 expect(route).toHaveAttribute("data-egress","custom");
 expect(read).toHaveBeenCalledWith("lease-a",3,"tab-1",8);
});

it.each([false, true])("identifies only the active Core origin's returned private intent (%s), not the OS cookie store", async privateMode => {
  read.mockResolvedValue({ ...info, private: privateMode });
  render(<BrowserSiteInfo tab={tab} />);
  fireEvent.click(screen.getByTestId("browser-site-info"));
  const origin = await screen.findByTestId("browser-site-origin");
  expect(origin).toHaveAttribute("data-origin", info.origin);
  expect(origin).toHaveAttribute("data-private-mode", String(privateMode));
});

it("retains the inspector through completion of the same committed page, never its stale certificate or rules", async () => {
  let refreshed!: (value: SiteInfo) => void;
  read.mockResolvedValueOnce({ ...info, certificate: { ...info.certificate, issuer: "old observation" } })
    .mockReturnValueOnce(new Promise<SiteInfo>((resolve) => { refreshed = resolve; }));
  const page = { ...tab, phase: "loading" as const, pendingUrl: tab.committedUrl };
  const view = render(<BrowserSiteInfo tab={page} />);
  fireEvent.click(screen.getByTestId("browser-site-info"));
  expect(await screen.findByText("old observation")).toBeVisible();
  view.rerender(<BrowserSiteInfo tab={tab} />);
  expect(screen.getByTestId("browser-site-info")).toHaveAttribute("aria-expanded", "true");
  expect(screen.queryByText("old observation")).toBeNull();
  expect(screen.queryByTestId("browser-site-rules")).toBeNull();
  await waitFor(() => expect(read).toHaveBeenCalledTimes(2));
  refreshed({ ...info, certificate: { ...info.certificate, issuer: "fresh observation" } });
  expect(await screen.findByText("fresh observation")).toBeVisible();
  expect(screen.getByTestId("browser-site-origin")).toHaveAttribute("data-origin", info.origin);
});

it.each(["pending target", "lease", "epoch", "failed page"] as const)(
  "immediately closes and discards the last site observation when the %s changes", async kind => {
    read.mockResolvedValue(info);
    const view = render(<BrowserSiteInfo tab={tab} />);
    fireEvent.click(screen.getByTestId("browser-site-info"));
    expect(await screen.findByTestId("browser-site-origin")).toHaveAttribute("data-origin", info.origin);
    if (kind === "lease" || kind === "epoch") {
      await act(async () => { useBrowserStore.setState(kind === "lease" ? { leaseId: "lease-b" } : { epoch: 4 }); });
    } else {
      view.rerender(<BrowserSiteInfo tab={kind === "pending target" ? {
        ...tab, phase: "loading", pendingUrl: "https://other.example/"
      } : { ...tab, phase: "failed" }} />);
    }
    expect(screen.getByTestId("browser-site-info")).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByTestId("browser-site-dialog")).toBeNull();
    expect(screen.queryByTestId("browser-site-origin")).toBeNull();
  }
);

it.each([{ tabId: "another-tab" }, { navId: 9 }])("rejects a mismatched Core record without exposing its site", async mismatch => {
  read.mockResolvedValue({ ...info, ...mismatch });
  render(<BrowserSiteInfo tab={tab} />);
  fireEvent.click(screen.getByTestId("browser-site-info"));
  expect(await screen.findByTestId("browser-site-retry")).toBeVisible();
  expect(screen.queryByTestId("browser-site-origin")).toBeNull();
  expect(screen.queryByTestId("browser-site-rule-revoke")).toBeNull();
  expect(screen.queryByText(info.origin!)).toBeNull();
});

it("opens before the original site read settles and marks only a matching reply as ready", async () => {
  let resolve!: (value: SiteInfo) => void;
  read.mockReturnValueOnce(new Promise<SiteInfo>((done) => { resolve = done; }));
  render(<BrowserSiteInfo tab={tab} />);
  fireEvent.click(screen.getByTestId("browser-site-info"));
  const dialog = screen.getByTestId("browser-site-dialog");
  expect(dialog.querySelector('[aria-live="polite"]')).toHaveAttribute("aria-busy", "true");
  expect(screen.queryByTestId("browser-site-origin")).toBeNull();
  await act(async () => { resolve(info); });
  const origin = dialog.querySelector('[aria-busy="false"] [data-testid="browser-site-origin"]');
  expect(origin).toHaveAttribute("data-origin", info.origin);
  expect(origin?.textContent).toBe(info.origin);
  expect(read).toHaveBeenCalledTimes(1);
});
