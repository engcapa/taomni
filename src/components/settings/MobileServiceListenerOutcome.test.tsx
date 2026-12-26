import {act, cleanup, fireEvent, render, screen, waitFor} from "@testing-library/react";
import {afterEach, beforeEach, expect, it, vi} from "vitest";
import {setLocale} from "../../lib/i18n";
import {MobileServiceSettings} from "./MobileServiceSettings";

const ipc=vi.hoisted(()=>vi.fn());
vi.mock("@tauri-apps/api/core",()=>({invoke:ipc}));
vi.mock("./FeishuAdapterSettings",()=>({FeishuAdapterSettings:()=>null}));
vi.mock("../../lib/mfa/qrSvg",()=>({qrSvgModel:async()=>({size:21,path:"M0 0h1v1H0z"})}));
const off={enabled:false,address:null,failed_attempts:0,devices:[]};
const first={...off,enabled:true,address:"http://127.0.0.1:31401"};
const second={...first,address:"http://127.0.0.1:31402"};
const hosts={allowed_hosts:[],allow_all_hosts:false};
beforeEach(()=>setLocale("en"));
afterEach(()=>{cleanup();vi.restoreAllMocks();ipc.mockReset();});

it.each([false,true])("keeps the actual listener state when a requested change returns the opposite: running=%s",async running=>{
  const value=running?first:off, command=running?"mobile_stop":"mobile_start";
  const interval=vi.spyOn(globalThis,"setInterval");
  ipc.mockImplementation(async cmd=>cmd==="mobile_status"||cmd===command?value:hosts);
  render(<MobileServiceSettings/>);
  await waitFor(()=>expect(screen.getByTestId("mobile-settings-status")).toHaveAttribute("data-state",running?"running":"disabled"));
  if(!running) fireEvent.change(screen.getByTestId("mobile-settings-port"),{target:{value:"0"}});
  fireEvent.click(screen.getByTestId("mobile-settings-toggle"));
  const state=screen.getByTestId("mobile-settings-status");
  await waitFor(()=>expect(state).toHaveAttribute("data-listener-change",running?"stop-not-confirmed":"start-not-confirmed"));
  expect(state).toHaveAttribute("data-state",running?"running":"disabled");
  expect(screen.getByTestId("mobile-settings-error")).toHaveTextContent(running?"listener_stop_not_confirmed":"listener_start_not_confirmed");
  const tick=interval.mock.calls.find(([,ms])=>ms===3000)?.[0];
  expect(typeof tick).toBe("function");
  await act(async()=>{(tick as ()=>void)();});
  expect(screen.getByTestId("mobile-settings-error")).toBeInTheDocument();
  expect(ipc.mock.calls.filter(([c])=>c===command)).toHaveLength(1);
  if(!running) expect(ipc).toHaveBeenCalledWith("mobile_start",{lan:false,port:0});
  expect(ipc.mock.calls.some(([c])=>c==="mobile_pairing_code")).toBe(false);
});

it("removes stale display material on an unconfirmed passive read without removing Stop or restoring old content on recovery",async()=>{
  let reads=0;
  const interval=vi.spyOn(globalThis,"setInterval");
  ipc.mockImplementation(async cmd=>{
    if(cmd==="mobile_status"){++reads;if(reads===3) throw Error("listener_status_unconfirmed");return reads>=4?second:first;}
    if(cmd==="mobile_pairing_code")return "fixture-display-only";
    return hosts;
  });
  render(<MobileServiceSettings/>);
  await screen.findByText("Running · "+first.address);
  fireEvent.change(screen.getByTestId("mobile-settings-endpoint"),{target:{value:"https://fixture.example.test"}});
  fireEvent.click(screen.getByTestId("mobile-settings-pair"));
  await screen.findByTestId("mobile-settings-qr");
  const tick=interval.mock.calls.find(([,ms])=>ms===3000)?.[0] as ()=>void;
  await act(async()=>{tick();});
  expect(screen.getByTestId("mobile-settings-status")).toHaveAttribute("data-state","unconfirmed");
  expect(screen.queryByTestId("mobile-settings-code")).toBeNull();
  expect(screen.queryByTestId("mobile-settings-qr")).toBeNull();
  expect(screen.queryByTestId("mobile-settings-pair")).toBeNull();
  expect(screen.getByTestId("mobile-settings-toggle")).toBeEnabled();
  fireEvent.click(screen.getByTestId("mobile-settings-refresh"));
  await screen.findByText("Running · "+second.address);
  expect(screen.queryByTestId("mobile-settings-code")).toBeNull();
  expect(screen.getByTestId("mobile-settings-endpoint")).toHaveValue(second.address);
  expect(ipc.mock.calls.filter(([c])=>c==="mobile_pairing_code")).toHaveLength(1);
  expect(ipc.mock.calls.some(([c])=>c==="mobile_start"||c==="mobile_stop")).toBe(false);
});

it("never publishes a new display code received before readback detects a different listener",async()=>{
  let reads=0; let release!:(v:typeof second)=>void;
  ipc.mockImplementation(async cmd=>{
    if(cmd==="mobile_status")return ++reads===1?first:new Promise(resolve=>{release=resolve;});
    if(cmd==="mobile_pairing_code")return "fixture-display-only";
    return hosts;
  });
  render(<MobileServiceSettings/>);
  await screen.findByText("Running · "+first.address);
  fireEvent.click(screen.getByTestId("mobile-settings-pair"));
  await waitFor(()=>expect(reads).toBe(2));
  expect(screen.queryByTestId("mobile-settings-code")).toBeNull();
  await act(async()=>release(second));
  await screen.findByText("Running · "+second.address);
  expect(screen.queryByTestId("mobile-settings-code")).toBeNull();
  expect(screen.queryByTestId("mobile-settings-qr")).toBeNull();
  expect(screen.getByTestId("mobile-settings-error")).toHaveTextContent("listener_binding_changed");
});
