import userEvent from "@testing-library/user-event";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { AppProxyPanel } from "./AppProxyPanel";
const ipc = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke: ipc }));
const calls = (key: string) => ipc.mock.calls.filter(([name]) => name === key);
const receipt = (args: { config: object }) => ({
  projectionVersion: 1, area: "application", ...args.config,
});
afterEach(() => {
  cleanup();
  expect(ipc.mock.calls.filter(([name]) => name.startsWith("browser_"))).toEqual([]);
});
it("retains application Settings persistence and its existing connection test", async () => {
  ipc.mockImplementation(async (command, args) => {
    if (command === "get_app_proxy_config") return { projectionVersion:1,area:"application",editId:"editor-1",enabled: true, mode: "manual", kind: "http", host: "old", port: 3128, session_id: "", username: "", password_ref: "" };
    if (command === "proxy_editor_options" || command==="list_sessions") return [];
    if (command === "proxy_editor_test") return "Connected";
    if (command === "save_app_proxy_config") return receipt(args);
    return null;
  });
  render(<AppProxyPanel />);
  fireEvent.change(await screen.findByPlaceholderText("Proxy host"), { target: { value: "proxy.local" } });
  await waitFor(() => expect(ipc).toHaveBeenCalledWith("save_app_proxy_config", { config: expect.objectContaining({ host: "proxy.local" }) }));
  fireEvent.click(screen.getByText("Test", { exact: true }));
  expect(await screen.findByText("Connected")).toBeVisible();
  expect(ipc).toHaveBeenCalledWith("proxy_editor_test",{area:"application",edit:expect.objectContaining({editId:"editor-1",host:"proxy.local"})});expect(ipc.mock.calls.some(([c])=>c==="test_proxy_connection")).toBe(false);
});
it("persists an embedded proxy without reading or overwriting application settings", async () => {
  ipc.mockClear();
  ipc.mockImplementation(async (command) => command === "proxy_editor_options" || command==="list_sessions" ? [] : null);
  const save = vi.fn().mockResolvedValue(undefined);
  render(<AppProxyPanel value={{ enabled: true, mode: "manual", kind: "http", host: "feature.proxy", port: 3128, username: "", password_ref: "vault:feature", session_id: "" }} onSave={save} />);
  fireEvent.change(screen.getByLabelText("Proxy host"), { target: { value: "independent.proxy" } });
  await waitFor(() => expect(save).toHaveBeenCalledWith(expect.objectContaining({ host: "independent.proxy", password_ref: "vault:feature" })));
  expect(ipc.mock.calls.some(([command]) => command === "get_app_proxy_config" || command === "save_app_proxy_config")).toBe(false);
});

it("retains the old route and never issues a receipt for a rejected save", async () => {
  ipc.mockClear();
  ipc.mockImplementation(async (command) => {
    if (command === "get_app_proxy_config") return { projectionVersion:1,area:"application",editId:"editor-1",enabled: true, mode: "manual", kind: "http",
      host: "old", port: 3128, session_id: "", username: "", password_ref: "" };
    if (command === "proxy_editor_options" || command==="list_sessions") return [];
    if (command === "save_app_proxy_config") throw new Error("not available");
    return null;
  });
  render(<AppProxyPanel />);
  fireEvent.change(await screen.findByPlaceholderText("Proxy host"), { target: { value: "new.local" } });
  expect(await screen.findByRole("alert")).toHaveTextContent(/not saved/i);
  expect(calls("save_app_proxy_config")).toHaveLength(1);
  expect(screen.getByPlaceholderText("Proxy host")).toHaveValue("old");
  expect(screen.queryByTestId("app-proxy-write-status")).toBeNull();
});

it("restores the last persisted proxy after two rapid edits", async () => {
  ipc.mockClear();
  let available = false;
  ipc.mockImplementation(async (command, args) => {
    if (command === "get_app_proxy_config") return { projectionVersion:1,area:"application",editId:"editor-1",enabled: true, mode: "manual",
      kind: "http", host: "old", port: 3128, session_id: "", username: "", password_ref: "" };
    if (command === "proxy_editor_options" || command==="list_sessions") return [];
    if (command === "save_app_proxy_config") {
      if (!available) throw new Error("write rejected");
      return receipt(args);
    }
    return null;
  });
  render(<AppProxyPanel />);
  const host = await screen.findByPlaceholderText("Proxy host");
  fireEvent.change(host, { target: { value: "first" } });
  fireEvent.change(host, { target: { value: "second" } });
  await waitFor(() => expect(host).not.toHaveValue("second"));
  expect(calls("save_app_proxy_config")).toHaveLength(1);
  expect(screen.queryByTestId("app-proxy-write-status")).toBeNull();
  expect(host).toHaveValue("old");
  available = true;
  fireEvent.change(screen.getByPlaceholderText("Port"), { target: { value: "8080" } });
  await waitFor(() => expect(calls("save_app_proxy_config")).toHaveLength(2));
  expect(screen.getByTestId("app-proxy-write-status")).toHaveAttribute("data-saved-port", "8080");
  expect(ipc).toHaveBeenCalledWith("save_app_proxy_config", {
    config: expect.objectContaining({ host: "old", port: 8080 }),
  });
});

it("keeps the typed password and discards the stage if the protected write fails", async () => {
  ipc.mockClear();
  ipc.mockImplementation(async (command) => {
    if (command === "get_app_proxy_config") return { projectionVersion:1,area:"application",editId:"editor-1",enabled: true, mode: "manual",
      kind: "http", host: "old", port: 3128, session_id: "", username: "", password_ref: "" };
    if (command === "proxy_editor_options" || command==="list_sessions") return [];
    if (command === "vault_status") return { state: "unlocked" };
    if (command === "proxy_editor_stage") return "qa-secret-change";
    if (command === "save_app_proxy_config") throw new Error("sensitive write failure");
    return null;
  });
  render(<AppProxyPanel testIdPrefix="r5" />);
  const password = await screen.findByTestId("r5-password");
  fireEvent.change(password, { target: { value: "qa-example" } });
  const button = screen.getByTestId("r5-save-as-session");
  fireEvent.click(button);
  await waitFor(() => expect(button).toBeEnabled());
  expect(calls("save_app_proxy_config")).toHaveLength(1);
  expect(calls("save_app_proxy_config")[0][1].config.passwordChange).toBe("qa-secret-change");
  expect(calls("proxy_editor_discard")).toEqual([["proxy_editor_discard", {
    area: "application", editId: "editor-1", change: "qa-secret-change",
  }]]);
  expect(calls("vault_put")).toHaveLength(0);
  expect(calls("proxy_editor_save_session")).toHaveLength(0);
  expect(password).toHaveValue("qa-example");
  expect(screen.queryByText("Proxy session saved")).toBeNull();
  expect(screen.getByRole("alert")).toHaveTextContent(/not saved/i);
  expect(document.body.textContent).not.toContain("sensitive write failure");
});

it("renders only credential presence and uses no general vault/session lookup when editing a protected route",async()=>{
 ipc.mockClear();ipc.mockImplementation(async c=>c==="proxy_editor_options"?[]:null);
 render(<AppProxyPanel value={{projectionVersion:1,area:"application",editId:"qa-editor",enabled:true,mode:"manual",kind:"http",host:"fixture",port:3128,username:"",password_ref:"",session_id:"",hasUsername:true,hasPassword:true}} onDraft={vi.fn()} testIdPrefix="protected"/>);
 expect(await screen.findByTestId("proxy-credential-status")).toBeVisible();
 expect(screen.getByTestId("protected-username")).toHaveValue("");expect(screen.getByTestId("protected-password")).toHaveValue("");
 expect(ipc.mock.calls.map(([c])=>c)).not.toContain("list_sessions");expect(ipc.mock.calls.map(([c])=>c)).not.toContain("vault_get");
});

it("allows keyboard users to enable and disable the real application proxy through its named switch", async () => {
  ipc.mockClear();
  ipc.mockImplementation(async (command, args) => {
    if (command === "save_app_proxy_config") return receipt(args);
    if (command === "get_app_proxy_config") return { projectionVersion:1,area:"application",editId:"editor",enabled:false,mode:"manual",kind:"http",host:"127.0.0.1",port:3128,username:"",password_ref:"",session_id:"" };
    if (command === "proxy_editor_options") return [];
    return null;
  });
  const user = userEvent.setup();
  render(<AppProxyPanel/>);
  const toggle = await screen.findByRole("switch", { name: "Enable application proxy" });
  expect(toggle).not.toBeChecked();
  expect(screen.queryByPlaceholderText("Proxy host")).not.toBeInTheDocument();
  toggle.focus(); await user.keyboard("[Space]");
  expect(toggle).toBeChecked();
  expect(await screen.findByPlaceholderText("Proxy host")).toBeVisible();
  await waitFor(() => expect(ipc).toHaveBeenCalledWith("save_app_proxy_config", expect.objectContaining({config:expect.objectContaining({enabled:true})})));
  await user.keyboard("[Enter]");
  expect(toggle).not.toBeChecked();
  expect(screen.queryByPlaceholderText("Proxy host")).not.toBeInTheDocument();
  await waitFor(() => expect(ipc).toHaveBeenCalledWith("save_app_proxy_config", expect.objectContaining({config:expect.objectContaining({enabled:false})})));
});
