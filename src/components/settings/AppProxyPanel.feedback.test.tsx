import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { AppProxyPanel } from "./AppProxyPanel";
import { setLocale } from "../../lib/i18n";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
afterEach(cleanup);
function mounted(enabled: boolean, respond: (cmd:string,args:Record<string,unknown>)=>unknown) {
  setLocale("en"); invoke.mockReset();
  const cfg={projectionVersion:1,area:"application",editId:"owned-form",enabled,mode:"manual",kind:"http",
    host:"old.example.test",port:3128,session_id:"",username:"",password_ref:""};
  invoke.mockImplementation(async(cmd,args)=>{
    if (cmd==="get_app_proxy_config") return cfg;
    if (cmd==="proxy_editor_options") return [];
    const result = await respond(cmd, args ?? {});
    return cmd === "save_app_proxy_config" ? result ?? { ...cfg, ...args.config } : result;
  });
  render(<AppProxyPanel testIdPrefix="feedback"/>);
}
const called=(key:string)=>invoke.mock.calls.filter(([cmd])=>cmd===key);
it("keeps a safe failed-enable reason visible after rollback, without echoing native error contents",async()=>{
  mounted(false,cmd=>{if(cmd==="save_app_proxy_config") throw Error("raw fixture address and private debug detail");});
  const toggle=await screen.findByTestId("app-proxy-enabled");fireEvent.click(toggle);
  await waitFor(()=>expect(toggle).not.toBeChecked());
  expect(screen.queryByTestId("feedback-host")).toBeNull();
  const feedback=screen.getByRole("alert");expect(feedback).toHaveAttribute("data-reason","not-saved");
  expect(feedback).toHaveTextContent(/not saved/i);expect(document.body.textContent).not.toContain("private debug detail");
  expect(called("save_app_proxy_config")).toHaveLength(1);
  expect(called("browser_app_proxy_preflight")).toHaveLength(0);
  expect(screen.queryByTestId("app-proxy-write-status")).toBeNull();
});
it("cancels a host draft with Escape and keeps the older route without sending a write", async () => {
  mounted(true, () => null);
  const host = await screen.findByTestId("feedback-host");
  fireEvent.input(host, { target: { value: "new.example.test" } });
  expect(host).toHaveValue("new.example.test");
  fireEvent.keyDown(host, { key: "Escape" });
  fireEvent.blur(host);
  expect(host).toHaveValue("old.example.test");
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.queryByTestId("app-proxy-write-status")).toBeNull();
  expect(called("save_app_proxy_config")).toHaveLength(0);
  expect(called("browser_app_proxy_preflight")).toHaveLength(0);
});
it("never proposes partial global hostnames and commits only the completed visible endpoint",async()=>{
  mounted(true,()=>null);
  const host=await screen.findByTestId("feedback-host");
  for(const value of ["","f","fixture","fixture.example.test"]){
    fireEvent.input(host,{target:{value}});await act(async()=>{});
  }
  expect(called("browser_app_proxy_preflight")).toHaveLength(0);
  expect(called("save_app_proxy_config")).toHaveLength(0);
  fireEvent.blur(host);
  await waitFor(()=>expect(called("save_app_proxy_config")).toHaveLength(1));
  expect(called("save_app_proxy_config")[0][1].config.host).toBe("fixture.example.test");
  fireEvent.input(host,{target:{value:"not a hostname"}});
  fireEvent.keyDown(host,{key:"Enter"});
  expect(host).toHaveValue("fixture.example.test");
  expect(screen.getByTestId("app-proxy-host-error")).toHaveTextContent(/hostname/i);
  expect(called("browser_app_proxy_preflight")).toHaveLength(0);
  expect(called("save_app_proxy_config")).toHaveLength(1);
});

it("never presents an old endpoint's pending test as proof for a later edit", async () => {
  let finish!: (value: string) => void;
  const reply = new Promise<string>(resolve => { finish = resolve; });
  let attempts = 0;
  mounted(true, cmd => cmd === "proxy_editor_test" ? (++attempts === 1 ? reply : "Connected to edited fixture") : null);
  const host = await screen.findByTestId("feedback-host");
  fireEvent.click(screen.getByRole("button", { name: /^Test$/ }));
  await waitFor(() => expect(called("proxy_editor_test")).toHaveLength(1));
  fireEvent.input(host, { target: { value: "edited.example.test" } });
  await act(async () => finish("Connected to previous fixture"));
  expect(screen.queryByText("Connected to previous fixture")).not.toBeInTheDocument();
  fireEvent.blur(host);
  await waitFor(() => expect(called("save_app_proxy_config")).toHaveLength(1));
  fireEvent.click(screen.getByRole("button", { name: /^Test$/ }));
  expect(await screen.findByText("Connected to edited fixture")).toBeVisible();
  expect(called("proxy_editor_test")[1][1].edit.host).toBe("edited.example.test");
});
