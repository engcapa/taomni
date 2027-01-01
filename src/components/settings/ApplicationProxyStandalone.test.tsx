import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setLocale } from "../../lib/i18n";
import { useVaultStore } from "../../stores/vaultStore";
import { ApplicationProxySettings } from "./ApplicationProxySettings";

const commands = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke: commands }));
const initial = useVaultStore.getState();
const projection = (editId?: string, enabled = true) => ({
  projectionVersion: 1, area: "application", editId, enabled, mode: "manual", kind: "http",
  host: "127.0.0.1", port: 3128, hasUsername: true, hasPassword: true,
});
const names = () => commands.mock.calls.map(([name]) => name);
const mount = () => render(<ApplicationProxySettings testIdPrefix="standalone" />);
const lock = () => act(() => useVaultStore.setState(state => ({
  state: "locked", securityEpoch: state.securityEpoch + 1, requiresUnlock: true, transitionPending: true,
})));
const unlock = () => act(() => useVaultStore.setState(state => ({
  state: "unlocked", securityEpoch: state.securityEpoch + 1, requiresUnlock: false, transitionPending: false,
})));

beforeEach(() => {
  localStorage.clear();
  setLocale("en");
  commands.mockReset();
  useVaultStore.setState({ ...initial, state: "unlocked" }, true);
});
afterEach(() => {
  vi.useRealTimers();
  cleanup();
  useVaultStore.setState(initial, true);
});

describe("standalone Core application proxy editor", () => {
  it("recovers the actual preview editor, refuses a transport probe and preserves a competing save", async () => {
    const { invoke } = await import("../../stubs/tauri-core");
    const PREVIEW_APP_PROXY_KEY = "taomni.preview.application-proxy.v1";
    const STUB_STATE_KEY = "taomni.browser.stub.state.v1";
    commands.mockImplementation(async (name: string, args?: Record<string, unknown>) =>
      invoke(name, args ?? {}));
    const write = (value: object) => localStorage.setItem(PREVIEW_APP_PROXY_KEY, JSON.stringify(value));
    write({ enabled: "bad", host: "invalid-preview.example" });
    render(<ApplicationProxySettings />);
    const retry = await screen.findByTestId("app-proxy-retry");
    expect(screen.getByRole("alert")).not.toHaveTextContent("invalid-preview.example");
    const original = {
      enabled: false, mode: "manual", kind: "http", host: "127.0.0.1", port: 41731,
      username: "", password_ref: "", session_id: "",
    };
    write(original);
    retry.focus();
    fireEvent.click(retry);
    const toggle = await screen.findByTestId("app-proxy-enabled");
    await waitFor(() => expect(toggle).toHaveFocus());
    fireEvent.click(toggle);
    await waitFor(() => expect(screen.getByTestId("app-proxy-write-status")).toHaveAttribute("data-saved-port", "41731"));
    const enabled = { ...original, enabled: true };
    expect(localStorage.getItem(PREVIEW_APP_PROXY_KEY)).toBe(JSON.stringify(enabled));
    fireEvent.click(screen.getByTestId("app-proxy-test"));
    expect(await screen.findByRole("alert")).toHaveTextContent("Proxy test failed.");
    expect(localStorage.getItem(PREVIEW_APP_PROXY_KEY)).toBe(JSON.stringify(enabled));
    const competing = { ...enabled, port: 41738 };
    write(competing);
    fireEvent.click(toggle);
    await waitFor(() => expect(screen.getByRole("alert")).toHaveAttribute("data-reason", "changed"));
    expect(screen.getByTestId("app-proxy-port")).toHaveValue(41738);
    expect(toggle).toHaveAttribute("aria-checked", "true");
    expect(localStorage.getItem(PREVIEW_APP_PROXY_KEY)).toBe(JSON.stringify(competing));
    fireEvent.click(toggle);
    await waitFor(() => expect(screen.getByTestId("app-proxy-write-status")).toHaveAttribute("data-state", "saved"));
    expect(localStorage.getItem(PREVIEW_APP_PROXY_KEY)).toBe(JSON.stringify({ ...competing, enabled: false }));
    expect(localStorage.getItem(STUB_STATE_KEY)).toBeNull();
    expect(names().filter(name => name.startsWith("browser_"))).toEqual([]);
  });

  it("saves the native receipt with no Browser store, leave prompt or embedded settings mutation", async () => {
    commands.mockImplementation(async (name: string) => {
      if (name === "get_app_proxy_config") return projection("original", false);
      if (name === "proxy_editor_options") return [];
      if (name === "save_app_proxy_config") return projection("committed");
      throw new Error("unexpected command");
    });
    mount();
    const toggle = await screen.findByTestId("app-proxy-enabled");
    expect(toggle).toHaveAttribute("aria-checked", "false");
    fireEvent.click(toggle);
    await waitFor(() => expect(screen.getByTestId("app-proxy-write-status")).toHaveAttribute("data-state", "saved"));
    expect(toggle).toHaveAttribute("aria-checked", "true");
    expect(names().filter(n => n.startsWith("browser_"))).toEqual([]);
    const saves = commands.mock.calls.filter(([cmd]) => cmd === "save_app_proxy_config");
    expect(saves).toEqual([["save_app_proxy_config", { config: {
      editId: "original", enabled: true, mode: "manual", kind: "http", host: "127.0.0.1", port: 3128,
    } }]]);
    expect(names().filter(n => n === "get_app_proxy_config")).toHaveLength(1);
  });

  it.each([null, projection(undefined), { ...projection("foreign"), area: "web" }])(
    "does not present an unconfirmed or foreign receipt as a committed change",
    async result => {
      commands.mockImplementation(async (name: string) => {
        if (name === "get_app_proxy_config") return projection("original", false);
        if (name === "proxy_editor_options") return [];
        if (name === "save_app_proxy_config") return result;
        throw new Error("unexpected command");
      });
      mount();
      fireEvent.click(await screen.findByTestId("app-proxy-enabled"));
      await waitFor(() => expect(screen.getByRole("alert")).toHaveAttribute("data-reason", "changed"));
      expect(screen.getByTestId("app-proxy-enabled")).toHaveAttribute("aria-checked", "false");
      expect(screen.queryByTestId("app-proxy-write-status")).toBeNull();
      expect(names().filter(n => n === "get_app_proxy_config")).toHaveLength(2);
    },
  );

  it.each(["proxy_editor_stage", "proxy_editor_test", "proxy_editor_save_session"])(
    "keeps %s failure details private and leaves the committed endpoint visible",
    async operation => {
      commands.mockImplementation(async (name: string) => {
        if (name === "get_app_proxy_config") return projection("original");
        if (name === "proxy_editor_options") return [];
        if (name === "vault_status") return { state: "unlocked", entry_count: 1 };
        if (name === operation) throw new Error("raw-detail /private/path vault:fixture");
        throw new Error("unexpected command");
      });
      render(<ApplicationProxySettings />);
      const password = await screen.findByTestId("app-proxy-password");
      if (operation === "proxy_editor_stage") {
        fireEvent.change(password, { target: { value: "unsaved-data" } });
        fireEvent.click(screen.getByTestId("app-proxy-password-store"));
      } else if (operation === "proxy_editor_test") {
        fireEvent.click(screen.getByTestId("app-proxy-test"));
      } else {
        fireEvent.click(screen.getByTestId("app-proxy-save-as-session"));
      }
      const error = await screen.findByRole("alert");
      expect(error).not.toHaveTextContent(/raw-detail|private|fixture|vault:|unsaved-data/);
      expect(names()).toContain(operation);
      expect(names()).not.toContain("save_app_proxy_config");
      expect(screen.getByTestId("app-proxy-port")).toHaveValue(3128);
      expect(screen.queryByTestId("app-proxy-write-status")).toBeNull();
    },
  );

  it("retires a pending write and uncommitted password at lock before reading a new editor", async () => {
    let resolve!: (receipt: ReturnType<typeof projection>) => void;
    let read = 0;
    commands.mockImplementation(async (name: string) => {
      if (name === "get_app_proxy_config") return projection("read-" + ++read);
      if (name === "proxy_editor_options") return [];
      if (name === "save_app_proxy_config") return new Promise(done => { resolve = done; });
      throw new Error("unexpected command");
    });
    mount();
    const secret = await screen.findByTestId("standalone-password");
    fireEvent.change(secret, { target: { value: "unstored-fixture" } });
    const port = screen.getByTestId("standalone-port");
    fireEvent.input(port, { target: { value: "4567" } });
    fireEvent.blur(port);
    await waitFor(() => expect(names()).toContain("save_app_proxy_config"));
    lock();
    expect(screen.getByTestId("app-proxy-locked")).toBeInTheDocument();
    expect(screen.queryByTestId("standalone-password")).toBeNull();
    act(() => useVaultStore.setState({ state: "unlocked", transitionPending: false, requiresUnlock: true }));
    expect(screen.getByTestId("app-proxy-locked")).toBeInTheDocument();
    await act(async () => { resolve({ ...projection("stale"), port: 4567 }); });
    expect(names().filter(name => name === "save_app_proxy_config")).toHaveLength(1);
    expect(screen.queryByTestId("app-proxy-write-status")).toBeNull();
    expect(names().filter(name => name.startsWith("browser_"))).toEqual([]);
    expect(names()).not.toContain("proxy_editor_stage");
    expect(read).toBe(1);
    unlock();
    expect(await screen.findByTestId("standalone-password")).toHaveValue("");
    expect(screen.getByTestId("standalone-port")).toHaveValue(3128);
    expect(read).toBe(2);
  });

  it.each(["unavailable", "foreign", "read-only"])("can retry a %s read without exposing protected fields", async reason => {
    commands.mockImplementationOnce(async () => {
      if (reason === "unavailable") throw new Error("/private/path");
      if (reason === "foreign") return { ...projection("wrong"), area: "web" };
      return projection(undefined);
    }).mockResolvedValueOnce(projection("fresh", false)).mockResolvedValue([]);
    mount();
    const error = await screen.findByRole("alert");
    expect(error).not.toHaveTextContent("/private");
    expect(screen.queryByTestId("app-proxy-enabled")).toBeNull();
    expect(names()).toEqual(["get_app_proxy_config"]);
    const retry = screen.getByTestId("app-proxy-retry");
    retry.focus();
    fireEvent.click(retry);
    expect(await screen.findByTestId("app-proxy-enabled")).toHaveAttribute("aria-checked", "false");
    expect(screen.queryByRole("alert")).toBeNull();
    await waitFor(() => expect(screen.getByTestId("app-proxy-enabled")).toHaveFocus());
    expect(names()).not.toContain("save_app_proxy_config");
  });

  it("leaves focus with another setting selected while a retry is pending", async () => {
    let resolve!: (value: ReturnType<typeof projection>) => void;
    commands.mockRejectedValueOnce(new Error("read failed"))
      .mockReturnValueOnce(new Promise(accept => { resolve = accept; })).mockResolvedValue([]);
    const { getByText } = render(<>
      <ApplicationProxySettings testIdPrefix="standalone" />
      <button type="button">Another setting</button>
    </>);
    const retry = await screen.findByTestId("app-proxy-retry");
    retry.focus();
    fireEvent.click(retry);
    const other = getByText("Another setting");
    other.focus();
    await act(async () => { resolve(projection("fresh", false)); });
    expect(screen.getByTestId("app-proxy-enabled")).toHaveAttribute("aria-checked", "false");
    expect(other).toHaveFocus();
    expect(names()).not.toContain("save_app_proxy_config");
  });

  it("keeps the retry labelled, blocks duplicate reads and restores retry focus after another failure", async () => {
    let reject!: () => void;
    commands.mockRejectedValueOnce(new Error("bad file"))
      .mockReturnValueOnce(new Promise((_, fail) => { reject = () => fail(new Error("read failed")); }));
    mount();
    const retry = await screen.findByTestId("app-proxy-retry");
    vi.useFakeTimers();
    retry.focus();
    fireEvent.click(retry);
    expect(retry).toBeDisabled();
    fireEvent.click(retry);
    expect(names()).toEqual(["get_app_proxy_config", "get_app_proxy_config"]);
    await act(() => vi.advanceTimersByTimeAsync(150));
    expect(retry).toHaveAttribute("aria-busy", "true");
    expect(retry).toHaveTextContent("Retry");
    await act(async () => { reject(); });
    await act(() => vi.advanceTimersByTimeAsync(300));
    expect(retry).toBeEnabled();
    expect(retry).toHaveFocus();
    expect(screen.getByRole("alert")).not.toHaveTextContent("read failed");
  });

  it("waits 150 ms to show a local spinner and holds a visible one for at least 300 ms", async () => {
    vi.useFakeTimers();
    let finish!: (value: ReturnType<typeof projection>) => void;
    commands.mockReturnValueOnce(new Promise(done => { finish = done; })).mockResolvedValue([]);
    const { container } = mount();
    expect(container.querySelector("[aria-busy=true]")).not.toBeNull();
    await act(() => vi.advanceTimersByTimeAsync(149));
    expect(screen.queryByRole("status")).toBeNull();
    await act(() => vi.advanceTimersByTimeAsync(1));
    expect(screen.getByRole("status")).toHaveTextContent("Checking application proxy settings");
    await act(async () => { finish(projection("fresh", false)); });
    await act(() => vi.advanceTimersByTimeAsync(299));
    expect(screen.queryByTestId("app-proxy-enabled")).toBeNull();
    await act(() => vi.advanceTimersByTimeAsync(1));
    expect(screen.getByTestId("app-proxy-enabled")).toBeEnabled();
    expect(container.querySelector("[aria-busy=true]")).toBeNull();
  });

  it("does not request a writable projection while a Vault transition is in progress", async () => {
    setLocale("zh-CN");
    lock();
    mount();
    expect(screen.getByTestId("app-proxy-locked")).toHaveTextContent("解锁");
    expect(commands).not.toHaveBeenCalled();
    commands.mockResolvedValueOnce(projection("fresh", false)).mockResolvedValue([]);
    unlock();
    expect(await screen.findByTestId("app-proxy-enabled")).toBeEnabled();
  });
});
