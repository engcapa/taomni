import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { AppProxyPanel } from "./AppProxyPanel";
const ipc = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke: ipc }));
afterEach(cleanup);
const initial = { projectionVersion:1,area:"application",editId:"qa-editor",enabled: true, mode: "manual", kind: "http", host: "old",
  port: 3128, session_id: "", username: "", password_ref: "" };
const approved = { token: "qa-token", items: [], rebuildViews: [], state: "clear", platformLeaveSupported: true };
const calls = (key: string) => ipc.mock.calls.filter(([c]) => c === key);
function renderPanel(respond: (command: string, args: { config: { mode: string } }) => unknown) {
  ipc.mockClear();
  ipc.mockImplementation(async (command, args) => {
    if (command === "get_app_proxy_config") return initial;
    if (command === "proxy_editor_options") return [];
    if (command === "vault_status") return { state: "unlocked" };
    return respond(command, args);
  });
  render(<AppProxyPanel testIdPrefix="r6" />);
}

it("B1 keeps the displayed and saved endpoints identical across an in-flight edit", async () => {
  let release!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  renderPanel(async (command) => {
    if (command === "browser_app_proxy_preflight") {
      await gate;
      return approved;
    }
    return null;
  });
  const host = await screen.findByTestId("r6-host") as HTMLInputElement;
  fireEvent.change(host, { target: { value: "new" } });
  await waitFor(() => expect(calls("browser_app_proxy_preflight")).toHaveLength(1));
  fireEvent.change(screen.getByTestId("r6-port"), { target: { value: "8080" } });
  release();
  await waitFor(() => expect(calls("save_app_proxy_config").length).toBeGreaterThan(0));
  const saved = calls("save_app_proxy_config").at(-1)![1].config;
  expect(saved.port).toBe(8080);
  fireEvent.click(screen.getByText("Test", { exact: true }));
  await waitFor(() => expect(calls("proxy_editor_test")).toHaveLength(1));
  expect.soft(saved.host).toBe(host.value);
  expect(calls("proxy_editor_test")[0][1].edit.host).toBe(saved.host);
});

it("B2 avoids a tokenless save when a port resolves to its original value", async () => {
  renderPanel((command) => command === "browser_app_proxy_preflight" ? approved : null);
  const port = await screen.findByTestId("r6-port");
  await act(async () => {
    fireEvent.change(port, { target: { value: "03128" } });
  });
  expect(port).toHaveValue(3128);
  expect(calls("save_app_proxy_config").filter(([, a]) => !a.approvalToken)).toHaveLength(0);
});

it("B3 retries session creation before switching after the first insert failed", async () => {
  const stored = new Set<string>();
  renderPanel((command) => {
    if (command === "browser_app_proxy_preflight") return null;
    if (command === "proxy_editor_save_session") {
      if (calls(command).length === 1) throw new Error("database busy");
      stored.add("opaque-choice");return "opaque-choice";
    }
    return null;
  });
  const button = await screen.findByTestId("r6-save-as-session");
  fireEvent.click(button);
  expect(await screen.findByText(/database busy/)).toBeVisible();
  expect(calls("save_app_proxy_config")).toHaveLength(0);
  fireEvent.click(button);
  expect(await screen.findByText("Proxy session saved")).toBeVisible();
  expect.soft(calls("proxy_editor_save_session")).toHaveLength(2);
  const switched = calls("save_app_proxy_config").at(-1)?.[1].config;
  expect(stored.has(switched?.sessionChange)).toBe(true);
});

it("B4 reuses or removes an unclaimed Vault reference after failed preflight", async () => {
  renderPanel((command) => {
    if (command === "proxy_editor_stage") return "qa-stage-"+calls(command).length;
    if (command === "browser_app_proxy_preflight") throw new Error("offline");
    return null;
  });
  fireEvent.change(await screen.findByTestId("r6-password"), { target: { value: "example" } });
  const button = screen.getByTestId("r6-save-as-session");
  for (let attempt = 0; attempt < 2; attempt++) {
    fireEvent.click(button);
    await waitFor(() => expect(button).toBeEnabled());
  }
  expect(calls("proxy_editor_save_session")).toHaveLength(0);
  expect(calls("proxy_editor_stage")).toHaveLength(2);expect(calls("proxy_editor_discard")).toHaveLength(2);expect(calls("vault_put")).toHaveLength(0);
});

it("B5 reuses a confirmed session and saved reference on switch retry", async () => {
  renderPanel((command, args) => {
    if (command === "proxy_editor_stage") return "qa-stage";
    if (command === "proxy_editor_save_session") return "qa-choice";
    if (command === "browser_app_proxy_preflight") return approved;
    if (command === "save_app_proxy_config" && args.config.mode === "session"
        && calls(command).length === 2) throw new Error("retry");
    return null;
  });
  const password = await screen.findByTestId("r6-password");
  fireEvent.change(password, { target: { value: "example" } });
  const button = screen.getByTestId("r6-save-as-session");
  fireEvent.click(button);
  expect(await screen.findByText(/Retry to apply it/)).toBeVisible();
  expect(password).toHaveValue("example");
  fireEvent.click(button);
  expect(await screen.findByText("Proxy session saved")).toBeVisible();
  expect(calls("proxy_editor_stage")).toHaveLength(1);expect(calls("vault_put")).toHaveLength(0);
  expect(calls("proxy_editor_save_session")).toHaveLength(1);
  const id = "qa-choice";
  expect(calls("save_app_proxy_config").slice(1).map(([, a]) => a.config.sessionChange)).toEqual([id, id]);
});

it("invalidates connection feedback on the next proxy edit, including a pending test", async () => {
  let complete!: (value: string) => void;
  const pending = new Promise<string>((resolve) => { complete = resolve; });
  let tests = 0;
  renderPanel((command) => {
    if (command === "proxy_editor_test") return ++tests === 1 ? "Connected to old" : pending;
    return command === "browser_app_proxy_preflight" ? approved : null;
  });
  const host = await screen.findByTestId("r6-host");
  fireEvent.click(screen.getByText("Test"));
  expect(await screen.findByText("Connected to old")).toBeVisible();
  fireEvent.change(host, { target: { value: "new" } });
  expect(screen.queryByText("Connected to old")).toBeNull();
  fireEvent.click(screen.getByText("Test"));
  await waitFor(() => expect(tests).toBe(2));
  fireEvent.change(screen.getByTestId("r6-password"), { target: { value: "changed" } });
  await act(async () => complete("Late test result"));
  expect(screen.queryByText("Late test result")).toBeNull();
  expect(screen.getByText("Test")).toBeEnabled();
});

it("retains a newer connection result when the same draft finishes saving", async () => {
  let release!: () => void;
  const pending = new Promise<void>((resolve) => { release = resolve; });
  renderPanel((command) => {
    if (command === "save_app_proxy_config") return pending;
    if (command === "proxy_editor_test") return "Connected to new";
    return approved;
  });
  fireEvent.change(await screen.findByTestId("r6-host"), { target: { value: "new" } });
  await waitFor(() => expect(calls("save_app_proxy_config")).toHaveLength(1));
  fireEvent.click(screen.getByText("Test"));
  expect(await screen.findByText("Connected to new")).toBeVisible();
  await act(async () => release());
  expect(screen.getByText("Connected to new")).toBeVisible();
});

it("clears the previous persistence failure on a successful retry", async () => {
  let attempts = 0;
  renderPanel((command) => {
    if (command === "save_app_proxy_config" && ++attempts === 1) throw new Error("Save failed");
    return command === "browser_app_proxy_preflight" ? approved : null;
  });
  const host = await screen.findByTestId("r6-host");
  fireEvent.change(host, { target: { value: "first" } });
  const failure = await screen.findByRole("alert");
  expect(failure).toHaveAttribute("data-reason", "not-saved");
  expect(failure).toHaveTextContent(/not saved/i);
  fireEvent.change(host, { target: { value: "second" } });
  await waitFor(() => expect(attempts).toBe(2));
  expect(screen.queryByRole("alert")).toBeNull();
});
