import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { retireAppProxyEditor } from "../../lib/appProxyLifecycle";
import type { AppProxyConfig } from "../../lib/ipc/proxy";
import { deferred } from "../../lib/tests/pluginFrontendHarness";
import { ApplicationProxySettings } from "./ApplicationProxySettings";

const ipc = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke: ipc }));

function projection(editId: string, port = 3128): AppProxyConfig {
  return {
    projectionVersion: 1, area: "application", editId, enabled: true, mode: "manual", kind: "http",
    host: "localhost", port, username: "", password_ref: "", session_id: "",
  };
}

let owned: AppProxyConfig;
let save: (input: AppProxyConfig) => Promise<AppProxyConfig>;
let protectedAction: Promise<string> | undefined;
let replacement: Promise<AppProxyConfig> | undefined;
const calls = (name: string) => ipc.mock.calls.filter(([cmd]) => cmd === name);
function reopenAs(id: string, port = 4000) {
  owned = projection(id, port);
  act(retireAppProxyEditor);
}
async function open() {
  render(<ApplicationProxySettings testIdPrefix="owner" />);
  return screen.findByTestId("owner-port") as Promise<HTMLInputElement>;
}
const change = (port: HTMLInputElement, value: number) => {
  fireEvent.input(port, { target: { value: String(value) } });
};

beforeEach(() => {
  owned = projection("original");
  protectedAction = undefined;
  replacement = undefined;
  save = async (input) => ({ ...owned, port: input.port, editId: "rotated" });
  ipc.mockReset().mockImplementation(async (cmd, args) => {
    if (cmd === "get_app_proxy_config") return replacement ?? { ...owned };
    if (cmd === "proxy_editor_options") return [];
    if (cmd === "vault_status") return { state: "unlocked" };
    if (cmd === "proxy_editor_discard") return;
    if (protectedAction && (cmd === "proxy_editor_stage" || cmd === "proxy_editor_save_session")) {
      return protectedAction;
    }
    if (cmd === "save_app_proxy_config") return save(args.config);
    throw new Error("Unexpected proxy command");
  });
});
afterEach(() => {
  expect(ipc.mock.calls.filter(([cmd]) => cmd.startsWith("browser_"))).toEqual([]);
  cleanup();
});

it("drops an unfinished endpoint and password when the application editor is replaced", async () => {
  const original = await open();
  change(original, 4711);
  fireEvent.change(screen.getByTestId("owner-password"), { target: { value: "dummy-unstored-test-input" } });
  reopenAs("new");
  const port = await screen.findByTestId("owner-port") as HTMLInputElement;
  await waitFor(() => expect(port).toHaveValue(4000));
  expect(calls("get_app_proxy_config")).toHaveLength(2);
  expect(screen.getByTestId("owner-password")).toHaveValue("");
  expect(calls("vault_put")).toEqual([]);
  expect(calls("proxy_editor_stage")).toEqual([]);
  expect(calls("save_app_proxy_config")).toEqual([]);
  change(port, 4280);
  fireEvent.blur(port);
  await waitFor(() => expect(screen.getByTestId("app-proxy-write-status")).toHaveAttribute("data-saved-port", "4280"));
  expect(calls("save_app_proxy_config")).toEqual([
    ["save_app_proxy_config", { config: expect.objectContaining({ editId: "new", port: 4280 }) }],
  ]);
});

it("discards a delayed receipt and never replays the old queue against a new editor", async () => {
  const pending = deferred<AppProxyConfig>();
  save = () => pending.promise;
  const port = await open();
  change(port, 4288);
  fireEvent.blur(port);
  await waitFor(() => expect(calls("save_app_proxy_config")).toHaveLength(1));
  change(port, 4289);
  fireEvent.blur(port);
  reopenAs("replacement");
  await act(async () => pending.resolve(projection("retired", 4288)));
  expect(calls("get_app_proxy_config")).toHaveLength(2);
  expect(calls("save_app_proxy_config")).toHaveLength(1);
  expect(screen.queryByTestId("app-proxy-write-status")).toBeNull();
  expect(await screen.findByTestId("owner-port")).toHaveValue(4000);
});

it("never applies a queued field or an uncommitted password after a stale editor rejection", async () => {
  const pending = deferred<AppProxyConfig>();
  save = () => pending.promise;
  const port = await open();
  change(port, 4201);
  fireEvent.blur(port);
  await waitFor(() => expect(calls("save_app_proxy_config")).toHaveLength(1));
  change(port, 4202);
  fireEvent.blur(port);
  fireEvent.change(screen.getByTestId("owner-password"), { target: { value: "unstored" } });
  owned = projection("new", 4500);
  await act(async () => pending.reject(new Error("proxy-editor-stale")));
  expect(await screen.findByRole("alert")).toHaveAttribute("data-reason", "changed");
  expect(screen.getByTestId("owner-port")).toHaveValue(4500);
  expect(screen.getByTestId("owner-password")).toHaveValue("");
  expect(calls("get_app_proxy_config")).toHaveLength(2);
  expect(calls("save_app_proxy_config")).toHaveLength(1);
  expect(calls("proxy_editor_stage")).toHaveLength(0);
  expect(screen.queryByTestId("app-proxy-write-status")).toBeNull();
});

it.each(["proxy_editor_stage", "proxy_editor_save_session"])(
  "never applies a late %s response to a replacement application editor",
  async command => {
    const action = deferred<string>();
    const pending = deferred<AppProxyConfig>();
    save = () => pending.promise;
    protectedAction = action.promise;
    const port = await open();
    change(port, 4401);
    fireEvent.blur(port);
    await waitFor(() => expect(calls("save_app_proxy_config")).toHaveLength(1));
    if (command === "proxy_editor_stage") {
      fireEvent.change(screen.getByTestId("owner-password"), { target: { value: "unstored" } });
      fireEvent.click(screen.getByTestId("owner-password-store"));
    } else {
      fireEvent.click(screen.getByTestId("owner-save-as-session"));
    }
    await waitFor(() => expect(calls(command)).toHaveLength(1));
    owned = projection("replacement", 4500);
    await act(async () => pending.reject(new Error("proxy-editor-stale")));
    expect(screen.getByTestId("owner-port")).toHaveValue(4500);
    await act(async () => action.resolve("old-choice"));
    expect(calls("save_app_proxy_config")).toHaveLength(1);
    expect(calls("proxy_editor_discard")).toEqual(command === "proxy_editor_stage" ? [
      ["proxy_editor_discard", { area: "application", editId: "original", change: "old-choice" }],
    ] : []);
    expect(calls("proxy_editor_options").map(([, args]) => args.editId)).toEqual(["original", "replacement"]);
    expect(screen.getByTestId("owner-port")).toHaveValue(4500);
    expect(screen.getByTestId("owner-password")).toHaveValue("");
    expect(screen.getByRole("alert")).toHaveAttribute("data-reason", "changed");
    expect(screen.queryByTestId("app-proxy-write-status")).toBeNull();
  },
);

it("blocks editing and discards even a late change event while the replacement grant is pending", async () => {
  const port = await open();
  const reading = deferred<AppProxyConfig>();
  replacement = reading.promise;
  save = async () => { throw new Error("proxy-editor-stale"); };
  change(port, 4401);
  fireEvent.blur(port);
  await waitFor(() => expect(calls("get_app_proxy_config")).toHaveLength(2));
  const secret = screen.getByTestId("owner-password");
  expect(secret.closest("[inert]")).toHaveAttribute("aria-busy", "true");
  fireEvent.change(secret, { target: { value: "late-field-event" } });
  fireEvent.click(screen.getByTestId("owner-password-store"));
  await act(async () => reading.resolve(projection("new", 4500)));
  expect(screen.getByTestId("owner-password")).toHaveValue("");
  expect(screen.getByTestId("owner-password").closest("[inert]")).toBeNull();
  expect(screen.getByTestId("owner-port")).toHaveValue(4500);
  expect(calls("proxy_editor_stage")).toHaveLength(0);
  expect(calls("save_app_proxy_config")).toHaveLength(1);
});

it("hides unusable controls if a stale write cannot acquire a new editor and permits an explicit retry", async () => {
  const original = await open();
  owned = projection("", 4600);
  save = async () => { throw new Error("proxy-editor-stale"); };
  change(original, 4401);
  fireEvent.blur(original);
  await waitFor(() => expect(calls("get_app_proxy_config")).toHaveLength(2));
  expect(screen.queryByTestId("owner-port")).toBeNull();
  expect(screen.queryByTestId("owner-password")).toBeNull();
  expect(screen.getByTestId("app-proxy-unavailable")).toBeVisible();
  owned = projection("replacement", 4500);
  fireEvent.click(screen.getByTestId("app-proxy-retry"));
  expect(await screen.findByTestId("owner-port")).toHaveValue(4500);
  expect(calls("get_app_proxy_config")).toHaveLength(3);
  expect(calls("save_app_proxy_config")).toHaveLength(1);
  expect(screen.queryByTestId("app-proxy-write-status")).toBeNull();
});

it("keeps current typing across unrelated changes and retires it for the next application generation", async () => {
  const field = await open();
  change(field, 4777);
  act(() => { window.dispatchEvent(new Event("taomni:browser-preferences")); });
  expect(screen.getByTestId("owner-port")).toBe(field);
  expect(field).toHaveValue(4777);
  expect(calls("get_app_proxy_config")).toHaveLength(1);
  reopenAs("next-generation");
  await waitFor(() => expect(screen.getByTestId("owner-port")).toHaveValue(4000));
  expect(calls("get_app_proxy_config")).toHaveLength(2);
  expect(calls("save_app_proxy_config")).toEqual([]);
});
