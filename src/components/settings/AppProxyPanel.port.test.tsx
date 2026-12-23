import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { AppProxyPanel } from "./AppProxyPanel";
import type { AppProxyConfig } from "../../lib/ipc";

const ipc = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke: ipc }));
afterEach(cleanup);
const initial: AppProxyConfig = { projectionVersion: 1, area: "application", editId: "qa-editor",
  enabled: true, mode: "manual", kind: "http", host: "localhost", port: 3128,
  session_id: "", username: "", password_ref: "" };

function mount(beforeSave?: () => Promise<void>) {
  let persisted = initial;
  let revision = 0;
  ipc.mockClear();
  ipc.mockImplementation(async (cmd: string, args?: { config?: AppProxyConfig }) => {
    if (cmd === "get_app_proxy_config") return persisted;
    if (cmd === "proxy_editor_options") return [];
    if (cmd === "browser_app_proxy_preflight") {
      const port = args!.config!.port;
      if (!Number.isInteger(port) || port < 1 || port > 65535) throw Error("Invalid port");
      return { token: "qa-approval", items: [], rebuildViews: [], state: "clear", platformLeaveSupported: true };
    }
    if (cmd === "save_app_proxy_config") {
      await beforeSave?.();
      if (args!.config!.editId !== persisted.editId) throw Error("proxy-editor-stale");
      persisted = { ...persisted, ...args!.config!, editId: `qa-revision-${++revision}` };
      return persisted;
    }
    return null;
  });
  const ports = (cmd: string) => ipc.mock.calls.filter(([c]) => c === cmd).map(([, a]) => a.config.port);
  return { ports, ...render(<AppProxyPanel testIdPrefix="port-regression" />) };
}

it("a real clear followed by individual number input events never routes through zero or prefix ports", async () => {
  const s = mount();
  const field = await screen.findByTestId("port-regression-port") as HTMLInputElement;
  await act(async () => { field.focus(); fireEvent.input(field, { target: { value: "" } }); });
  expect(field.value).toBe("");
  for (const digit of "53641") {
    await act(async () => { fireEvent.input(field, { target: { value: field.value + digit } }); });
  }
  expect(field.value).toBe("53641");
  expect(s.ports("browser_app_proxy_preflight")).toEqual([]);
  expect(s.ports("save_app_proxy_config")).toEqual([]);
  fireEvent.blur(field);
  await waitFor(() => expect(s.ports("save_app_proxy_config")).toEqual([53641]));
  expect(s.ports("browser_app_proxy_preflight")).toEqual([53641]);
  s.unmount();
  render(<AppProxyPanel testIdPrefix="verify-reopened" />);
  expect(await screen.findByTestId("verify-reopened-port")).toHaveValue(53641);
});

it("Escape abandons an unfinished or invalid edit; Enter commits a valid whole port only once", async () => {
  const s = mount();
  const field = await screen.findByTestId("port-regression-port") as HTMLInputElement;
  await act(async () => { field.focus(); fireEvent.input(field, { target: { value: "90000" } }); });
  expect(field).toHaveAttribute("aria-invalid", "true");
  fireEvent.keyDown(field, { key: "Escape" });
  expect(field).toHaveValue(3128);
  expect(s.ports("browser_app_proxy_preflight")).toEqual([]);
  fireEvent.input(field, { target: { value: "4430" } });
  fireEvent.keyDown(field, { key: "Enter" });
  fireEvent.blur(field);
  await waitFor(() => expect(s.ports("save_app_proxy_config")).toEqual([4430]));
  expect(s.ports("browser_app_proxy_preflight")).toEqual([4430]);
});

it("an already approved host save may rotate the edit token while a human is still typing the port", async () => {
  let release!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  const s = mount(() => gate);
  const host = await screen.findByTestId("port-regression-host");
  fireEvent.change(host, { target: { value: "localhost.test" } });
  await waitFor(() => expect(s.ports("save_app_proxy_config")).toEqual([3128]));
  const field = screen.getByTestId("port-regression-port") as HTMLInputElement;
  field.focus();
  fireEvent.input(field, { target: { value: "53" } });
  await act(async () => { release(); await gate; });
  expect(screen.getByTestId("port-regression-port")).toBe(field);
  expect(field).toHaveFocus();
  expect(field).toHaveValue(53);
  fireEvent.input(field, { target: { value: "53641" } });
  fireEvent.blur(field);
  await waitFor(() => expect(s.ports("save_app_proxy_config")).toEqual([3128, 53641]));
  const saved = ipc.mock.calls.filter(([c]) => c === "save_app_proxy_config");
  expect(saved[1][1].config.editId).toBe("qa-revision-1");
});

it("an out-of-range blur reports the error without even preflighting a route", async () => {
  const s = mount();
  const field = await screen.findByTestId("port-regression-port");
  fireEvent.input(field, { target: { value: "65536" } });
  fireEvent.blur(field);
  expect(field).toHaveValue(3128);
  expect(screen.getByRole("alert")).toBeVisible();
  expect(s.ports("browser_app_proxy_preflight")).toEqual([]);
  expect(s.ports("save_app_proxy_config")).toEqual([]);
});

it("an editor rejected as stale discards contemporaneous typing, never applying it to refreshed authority", async () => {
  let reject!: (error: Error) => void;
  const gate = new Promise<void>((_, r) => { reject = r; });
  const s = mount(() => gate);
  const host = await screen.findByTestId("port-regression-host");
  fireEvent.change(host, { target: { value: "localhost.test" } });
  await waitFor(() => expect(s.ports("save_app_proxy_config")).toEqual([3128]));
  const oldField = screen.getByTestId("port-regression-port");
  fireEvent.input(oldField, { target: { value: "536" } });
  await act(async () => { reject(Error("proxy-editor-stale")); });
  const freshField = screen.getByTestId("port-regression-port");
  expect(freshField).not.toBe(oldField);
  expect(freshField).toHaveValue(3128);
  expect(screen.getByRole("alert")).toHaveTextContent("Check the settings");
  fireEvent.blur(freshField);
  expect(s.ports("browser_app_proxy_preflight")).toEqual([3128]);
});

it("never calls an optimistic port saved; the current authoritative write, not a timer, produces the receipt", async () => {
  let resolve!: () => void;
  const gate = new Promise<void>(r => { resolve = r; });
  const s = mount(() => gate);
  const field = await screen.findByTestId("port-regression-port");
  fireEvent.input(field, { target: { value: "43117" } });
  expect(screen.queryByTestId("app-proxy-write-status")).toBeNull();
  fireEvent.blur(field);
  await waitFor(() => expect(s.ports("save_app_proxy_config")).toEqual([43117]));
  const pending = screen.getByTestId("app-proxy-write-status");
  expect(pending).toHaveAttribute("data-state", "saving");
  expect(pending).not.toHaveAttribute("data-saved-port");
  await act(async () => { resolve(); await gate; });
  const saved = screen.getByTestId("app-proxy-write-status");
  expect(saved).toHaveAttribute("data-state", "saved");
  expect(saved).toHaveAttribute("data-saved-port", "43117");
  expect(saved).toHaveTextContent("Saved");
  fireEvent.input(field, { target: { value: "43" } });
  expect(screen.queryByTestId("app-proxy-write-status")).toBeNull();
});

it("a late approved save cannot certify a second unfinished port draft", async () => {
  let resolve!: () => void;
  const gate = new Promise<void>(r => { resolve = r; });
  const s = mount(() => gate);
  const field = await screen.findByTestId("port-regression-port");
  fireEvent.input(field, { target: { value: "43117" } });
  fireEvent.blur(field);
  await waitFor(() => expect(s.ports("save_app_proxy_config")).toEqual([43117]));
  fireEvent.input(field, { target: { value: "54" } });
  await act(async () => { resolve(); await gate; });
  expect(field).toHaveValue(54);
  expect(screen.queryByTestId("app-proxy-write-status")).toBeNull();
});
