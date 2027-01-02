import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import BrowserView from "./BrowserView";
import type { Api, State } from "./control";

afterEach(cleanup);

function state(): State {
  return {
    revision: 4, hostInstance: "host", engine: "blocked", reason: "G-CEF-01", version: "0.1.0",
    settings: {
      custom: {},
      profile: {
        defaultId: "main", startup: "ask", rules: [],
        identities: [{
          id: "main", name: "Home", enabled: true, bookmarks: [],
          preferences: { search: "https://search.test/?q={query}", network: { mode: "direct" }, showCompleted: true },
        }],
      },
    },
  };
}

it("shows six settings, selects the requested section and keeps edits attached to their revision", async () => {
  const invoke = vi.fn().mockResolvedValueOnce(state()).mockRejectedValueOnce(Error("browser-stale"))
    .mockResolvedValueOnce({ ...state(), revision: 6 });
  render(<BrowserView active api={{ invoke }} settingsSection="browser-network" />);
  expect((await screen.findByTestId("bv2-proxy-mode")).getAttribute("data-value")).toBe("none");
  expect(screen.getAllByRole("tab")).toHaveLength(6);
  expect(screen.queryByTestId("bv2-workbench")).toBeNull();
  expect(screen.getByTestId("bv2-gate").textContent).toContain("G-CEF-01");
  fireEvent.click(screen.getByTestId("bv2-browser-identities"));
  fireEvent.change(screen.getByTestId("bv2-new-identity"), { target: { value: "Work" } });
  fireEvent.click(screen.getByTestId("bv2-create"));
  expect((await screen.findByRole("alert")).textContent).toContain("another window");
  expect(invoke.mock.calls[1][1]).toEqual({
    hostInstance: "host", revision: 4, identityId: "main", edit: { action: "create", name: "Work" },
  });
  expect((screen.getByTestId("bv2-new-identity") as HTMLInputElement).value).toBe("Work");
  fireEvent.click(screen.getByText("Reload settings"));
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  expect(invoke.mock.calls[2][0]).toBe("browser/state");
});

it("ignores IME Enter, cancels old completions and isolates a blank private draft", async () => {
  let complete!: (value: unknown) => void;
  const invoke = vi.fn().mockResolvedValueOnce(state())
    .mockImplementationOnce(() => new Promise((resolve) => { complete = resolve; }))
    .mockResolvedValueOnce({ address: "https://private.test/", origin: "https://private.test",
      identityId: "private", effective: "blocked" });
  render(<BrowserView active api={{ invoke }} />);
  const field = await screen.findByTestId("bv2-address") as HTMLInputElement;
  fireEvent.change(field, { target: { value: "old.test" } });
  fireEvent.keyDown(field, { key: "Enter", isComposing: true, keyCode: 229 });
  expect(invoke).toHaveBeenCalledTimes(1);
  fireEvent.keyDown(field, { key: "Enter" });
  fireEvent.click(screen.getByTestId("bv2-private"));
  expect(invoke.mock.calls[1][2].signal.aborted).toBe(true);
  expect(field.value).toBe("");
  expect(document.activeElement).toBe(field);
  await act(async () => complete({ identityId: "main", effective: "blocked", address: "https://old.test/" }));
  expect(screen.queryByTestId("bv2-destination")).toBeNull();
  fireEvent.change(field, { target: { value: "private.test" } });
  fireEvent.click(screen.getByTestId("bv2-resolve"));
  expect((await screen.findByTestId("bv2-destination")).textContent).toContain("https://private.test");
  expect(invoke.mock.calls[2][1]).toEqual({ hostInstance: "host", revision: 4, ephemeral: true, input: "private.test" });
  expect(screen.queryByText("Bookmark")).toBeNull();
  fireEvent.click(screen.getByTestId("bv2-close-tab"));
  expect(field.value).toBe("old.test");
  expect(screen.queryByTestId("bv2-destination")).toBeNull();
});

it("accepts a single Core destination without loading a page or writing a bookmark", async () => {
  let deliver!: Parameters<NonNullable<Api["receiveBrowserLinks"]>>[0];
  const dispose = vi.fn();
  const invoke = vi.fn().mockResolvedValue(state());
  const api: Api = { invoke, receiveBrowserLinks: (listener) => { deliver = listener; return dispose; } };
  const view = render(<BrowserView active api={api} />);
  const field = await screen.findByTestId("bv2-address") as HTMLInputElement;
  act(() => deliver({ address: "https://work.test/", identityId: "main", revision: 4 }));
  expect(field.value).toBe("https://work.test/");
  expect(invoke).toHaveBeenCalledTimes(1);
  expect(screen.getByTestId("bv2-gate").textContent).toContain("Preview only");
  view.unmount();
  expect(dispose).toHaveBeenCalled();
});

it.each([
  ["BrowserAdmissionError", "admission", "could not be authorized"],
  ["BrowserPairingError", "pairing", "connect to the local browser"],
  ["BrowserStartupError", "startup", "engine did not start"],
  ["Error", "other", "Check the address"],
])("reports %s on its own tab without exposing internal details", async (name, stage, message) => {
  const openPage = vi.fn().mockRejectedValue(Object.assign(new Error("private detail"), { name }));
  const invoke = vi.fn().mockResolvedValueOnce({ ...state(), engine: "ready" })
    .mockResolvedValueOnce({ address: "https://work.test/", origin: "https://work.test",
      identityId: "main", effective: "direct" });
  render(<BrowserView active api={{ invoke, openPage }} />);
  const field = await screen.findByTestId("bv2-address");
  fireEvent.change(field, { target: { value: "work.test" } });
  fireEvent.click(screen.getByRole("button", { name: "Go" }));
  const alert = await screen.findByRole("alert");
  expect(alert.dataset.pageFailure).toBe(stage);
  expect(alert.style.userSelect).toBe("text");
  expect(alert.textContent).toContain(message);
  expect(alert.textContent).not.toContain("private detail");
  fireEvent.click(screen.getByTestId("bv2-new-tab"));
  expect(screen.queryByRole("alert")).toBeNull();
});

it("closes a late page if its tab was switched during native open", async () => {
  let finish!: (page: unknown) => void;
  const openPage = vi.fn().mockImplementation(() => new Promise((resolve) => { finish = resolve; }));
  const invoke = vi.fn().mockResolvedValueOnce({ ...state(), engine: "ready" })
    .mockResolvedValueOnce({ address: "https://work.test/", origin: "https://work.test",
      identityId: "main", effective: "direct" });
  render(<BrowserView active api={{ invoke, openPage }} />);
  const field = await screen.findByTestId("bv2-address") as HTMLInputElement;
  fireEvent.change(field, { target: { value: "work.test" } });
  fireEvent.click(screen.getByRole("button", { name: "Go" }));
  await waitFor(() => expect(openPage).toHaveBeenCalledOnce());
  fireEvent.click(screen.getByTestId("bv2-new-tab"));
  expect(openPage.mock.calls[0][1].aborted).toBe(true);
  const dispose = vi.fn();
  await act(async () => finish({ dispose, write: vi.fn() }));
  expect(dispose).toHaveBeenCalledOnce();
  expect(field.value).toBe("");
  expect(screen.queryByRole("alert")).toBeNull();
});

it("keeps a canceled proxy draft, surfaces save failure and confirms private direct mode", async () => {
  const current = state();
  current.settings.profile.identities[0].preferences.network = { mode: "reconfigure" };
  const invoke = vi.fn().mockResolvedValueOnce(current).mockRejectedValueOnce(Error("browser-write-failed"));
  const api = { invoke };
  const view = render(<BrowserView active api={api} />);
  fireEvent.click(await screen.findByTestId("bv2-private"));
  expect(screen.getByTestId("confirm-dialog-message").textContent).toContain("directly");
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  expect(screen.queryByText(/Private ·/)).toBeNull();
  fireEvent.click(screen.getByTestId("bv2-more"));
  fireEvent.click(screen.getByTestId("bv2-open-network"));
  fireEvent.click(screen.getByTestId("bv2-proxy-edit"));
  const host = screen.getByTestId("bv2-proxy-host") as HTMLInputElement;
  expect(document.activeElement).toBe(host);
  fireEvent.change(host, { target: { value: "proxy.test" } });
  fireEvent.change(screen.getByTestId("bv2-proxy-port"), { target: { value: "65536" } });
  expect((screen.getByTestId("bv2-proxy-save") as HTMLButtonElement).disabled).toBe(true);
  fireEvent.change(screen.getByTestId("bv2-proxy-port"), { target: { value: "8080" } });
  fireEvent.click(screen.getByTestId("bv2-proxy-cancel"));
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  expect(host.value).toBe("proxy.test");
  fireEvent.click(screen.getByTestId("bv2-proxy-save"));
  expect(await screen.findByText(/Review the draft/)).toBeTruthy();
  expect(host.value).toBe("proxy.test");
  expect(invoke.mock.calls[1][1]).toMatchObject({ identityId: "main", revision: 4, edit: {
    action: "saveProxy", kind: "http", host: "proxy.test", port: 8080,
  } });
  view.rerender(<BrowserView active={false} api={api} />);
  expect(screen.queryByTestId("bv2-proxy-editor")).toBeNull();
});

it("reports a stable local session until the signed host changes, without exposing its UUID", async () => {
  const original = { ...state(), engine: "ready", reason: undefined, hostInstance: crypto.randomUUID() };
  const next = { ...original, hostInstance: crypto.randomUUID(), version: "0.2.1" };
  const invoke = vi.fn().mockResolvedValue(original);
  render(<BrowserView active api={{ invoke, openPage: vi.fn() }} settingsSection="browser-about" />);
  const version = await screen.findByTestId("bv2-host-version");
  expect(version.textContent).toContain(original.version);
  const root = screen.getByTestId("bv2-control");
  const session = root.dataset.browserSession;
  expect(session).toBeTruthy();
  expect(root.outerHTML).not.toContain(original.hostInstance);
  fireEvent.click(screen.getByTestId("bv2-settings-reload"));
  await waitFor(() => expect(invoke).toHaveBeenCalledTimes(2));
  expect(root.dataset.browserSession).toBe(session);
  invoke.mockResolvedValue(next);
  fireEvent.click(screen.getByTestId("bv2-settings-reload"));
  await waitFor(() => expect(root.dataset.version).toBe("0.2.1"));
  expect(root.dataset.browserSession).not.toBe(session);
  expect(root.outerHTML).not.toContain(next.hostInstance);
});

it("waits for a retiring identity and rechecks the engine without replaying a URL", async () => {
  const openPage = vi.fn();
  const invoke = vi.fn().mockResolvedValueOnce({ ...state(), reason: "browser-profile-retiring" })
    .mockResolvedValue({ ...state(), engine: "ready", reason: undefined });
  render(<BrowserView active api={{ invoke, openPage }} />);
  expect((await screen.findByTestId("bv2-gate")).textContent).toContain("Finishing");
  expect(screen.getByTestId("bv2-gate").textContent).not.toContain("Preview only");
  await waitFor(() => expect(screen.getByTestId("bv2-control").dataset.engine).toBe("ready"),
    { timeout: 2500 });
  expect(screen.queryByTestId("bv2-gate")).toBeNull();
  expect(openPage).not.toHaveBeenCalled();
  expect(invoke.mock.calls.map(([method]) => method)).toEqual(["browser/state", "browser/state"]);
});

it("keeps an unverified owner blocked on recheck and explains recovery", async () => {
  const openPage = vi.fn();
  const invoke = vi.fn().mockResolvedValue({ ...state(), reason: "browser-profile-quarantined" });
  render(<BrowserView active api={{ invoke, openPage }} />);
  expect((await screen.findByTestId("bv2-gate")).textContent).toContain("restart Taomni");
  fireEvent.click(screen.getByTestId("bv2-recheck-owner"));
  await waitFor(() => expect(invoke).toHaveBeenCalledTimes(2));
  expect(screen.getByTestId("bv2-control").dataset.engine).toBe("blocked");
  expect(openPage).not.toHaveBeenCalled();
});

function rpc(code: number, message: string) {
  return Object.assign(new Error(message), { code, name: "PluginRequestError" });
}

it.each([
  [-32007, "tao-browser: plugin host request timed out"],
  [-32008, "tao-browser: plugin host exited unexpectedly"],
  [-32603, "plugin host is unavailable for tao-browser: plugin host request timed out"],
] as const)("rechecks a cold host once after transient RPC %s without replaying a page", async (code, message) => {
  const invoke = vi.fn().mockRejectedValueOnce(rpc(code, message)).mockResolvedValue({
    ...state(), engine: "ready", reason: undefined,
  });
  const openPage = vi.fn();
  render(<BrowserView active api={{ invoke, openPage }} />);
  await screen.findByTestId("bv2-address", {}, { timeout: 2000 });
  expect(screen.queryByTestId("bv2-settings-error")).toBeNull();
  expect(invoke.mock.calls.map(([method]) => method)).toEqual(["browser/state", "browser/state"]);
  expect(openPage).not.toHaveBeenCalled();
});

it("shows a sanitized startup failure after one retry and lets the user reconnect", async () => {
  const invoke = vi.fn().mockRejectedValue(rpc(-32007, "private-path"));
  const openPage = vi.fn();
  render(<BrowserView active api={{ invoke, openPage }} />);
  const error = await screen.findByTestId("bv2-settings-error", {}, { timeout: 2000 });
  expect(error.textContent).toContain("timed out");
  expect(error.textContent).not.toContain("private-path");
  expect(invoke).toHaveBeenCalledTimes(2);
  invoke.mockResolvedValue({ ...state(), engine: "ready", reason: undefined });
  fireEvent.click(screen.getByTestId("bv2-settings-reload"));
  await screen.findByTestId("bv2-address");
  expect(invoke).toHaveBeenCalledTimes(3);
  expect(openPage).not.toHaveBeenCalled();
});

it("does not retry a signed host permission failure or keep an older activation's address", async () => {
  const old = { invoke: vi.fn().mockResolvedValue(state()) };
  const view = render(<BrowserView active api={old} />);
  const input = await screen.findByTestId("bv2-address");
  fireEvent.change(input, { target: { value: "https://old.invalid/" } });
  const invoke = vi.fn().mockRejectedValue(rpc(-32004, "/private/path"));
  view.rerender(<BrowserView active api={{ invoke }} />);
  const error = await screen.findByTestId("bv2-settings-error");
  expect(error.textContent).toContain("permission");
  expect(error.textContent).not.toContain("/private/path");
  expect(screen.queryByTestId("bv2-address")).toBeNull();
  expect(invoke).toHaveBeenCalledOnce();
});

it("lets slow retirement reads finish instead of cancelling them every half second", async () => {
  let complete!: (value: unknown) => void;
  const invoke = vi.fn().mockResolvedValueOnce({ ...state(), reason: "browser-profile-retiring" })
    .mockImplementation(() => new Promise((resolve) => { complete = resolve; }));
  const openPage = vi.fn();
  vi.useFakeTimers();
  try {
    await act(async () => { render(<BrowserView active api={{ invoke, openPage }} />); });
    await act(async () => { await vi.advanceTimersByTimeAsync(500); });
    await act(async () => { await vi.advanceTimersByTimeAsync(1500); });
    expect(invoke).toHaveBeenCalledTimes(2);
    expect(invoke.mock.calls[1][2].signal.aborted).toBe(false);
    await act(async () => complete({ ...state(), engine: "ready", reason: undefined }));
    expect(screen.getByTestId("bv2-control").dataset.engine).toBe("ready");
    expect(openPage).not.toHaveBeenCalled();
  } finally { vi.useRealTimers(); }
});

it("cancels a pending cold retry on deactivation and does not auto-reconnect an established session", async () => {
  const invoke = vi.fn().mockRejectedValue(rpc(-32008, "private detail"));
  const api: Api = { invoke, openPage: vi.fn() };
  vi.useFakeTimers();
  try {
    let view!: ReturnType<typeof render>;
    await act(async () => { view = render(<BrowserView active api={api} />); });
    view.rerender(<BrowserView active={false} api={api} />);
    await act(async () => { await vi.advanceTimersByTimeAsync(5000); });
    expect(invoke).toHaveBeenCalledOnce();
    invoke.mockResolvedValueOnce({ ...state(), engine: "ready", reason: undefined });
    await act(async () => view.rerender(<BrowserView active api={api} />));
    expect(screen.getByTestId("bv2-address")).toBeTruthy();
    view.rerender(<BrowserView active={false} api={api} />);
    await act(async () => view.rerender(<BrowserView active api={api} />));
    await act(async () => { await vi.advanceTimersByTimeAsync(5000); });
    expect(invoke).toHaveBeenCalledTimes(3);
    expect(screen.getByTestId("bv2-settings-error").textContent).toContain("browser host");
    expect(api.openPage).not.toHaveBeenCalled();
  } finally { vi.useRealTimers(); }
});
