import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { AppProxyConfig } from "../../lib/ipc";
import { useVaultStore } from "../../stores/vaultStore";
import { ApplicationProxySettings } from "./ApplicationProxySettings";
import { AppProxyPanel } from "./AppProxyPanel";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const vault = useVaultStore.getState();
const username = () => screen.findByTestId("app-proxy-username") as Promise<HTMLInputElement>;
const writes = () => invoke.mock.calls
  .filter(([cmd]) => cmd === "save_app_proxy_config").map(([, args]) => args.config);
const projection = (editId: string): AppProxyConfig => ({
  projectionVersion: 1, area: "application", editId, enabled: true, mode: "manual", kind: "http",
  host: "127.0.0.1", port: 3128, hasPassword: false, hasUsername: true,
  session_id: "", username: "", password_ref: "",
});

function install(onWrite?: (config: AppProxyConfig) => Promise<AppProxyConfig>) {
  let version = 0;
  invoke.mockImplementation(async (cmd: string, args: { config?: AppProxyConfig }) => {
    if (cmd === "get_app_proxy_config") return projection("owner-" + version);
    if (cmd === "proxy_editor_options") return [];
    if (cmd === "save_app_proxy_config") {
      if (onWrite) return onWrite(args.config!);
      return { ...projection("owner-" + ++version), hasUsername: args.config!.usernameChange !== "" };
    }
    throw new Error("Unexpected command " + cmd);
  });
  return render(<ApplicationProxySettings />);
}

async function edit(input: HTMLInputElement, value: string) {
  await act(async () => {
    input.focus();
    fireEvent.input(input, { target: { value } });
  });
}

beforeEach(() => {
  invoke.mockReset();
  useVaultStore.setState({ ...vault, state: "unlocked" }, true);
});
afterEach(() => {
  cleanup();
  useVaultStore.setState(vault, true);
});

it("keeps a replacement local across separate keystrokes, then commits the whole username once", async () => {
  install();
  const input = await username();
  for (const part of ["qa", "-", "用户"]) {
    await edit(input, input.value + part);
  }
  expect(input.value).toBe("qa-用户");
  expect(writes()).toEqual([]);
  fireEvent.keyDown(input, { key: "Enter" });
  fireEvent.blur(input);
  expect(input).toHaveValue("");
  await waitFor(() => expect(writes()).toHaveLength(1));
  expect(writes()[0]).toMatchObject({ editId: "owner-0", usernameChange: "qa-用户" });
  expect(writes()[0]).not.toHaveProperty("passwordChange");
  expect(writes()[0]).not.toHaveProperty("username");
  expect(input).toHaveValue("");
});

it("distinguishes untouched, cancelled, and intentionally erased replacements", async () => {
  install();
  const input = await username();
  fireEvent.focus(input);
  fireEvent.blur(input);
  await edit(input, "abandoned");
  expect(fireEvent.keyDown(input, { key: "Escape" })).toBe(false);
  fireEvent.blur(input);
  expect(input).toHaveValue("");
  expect(writes()).toEqual([]);
  await edit(input, "replace");
  await edit(input, "");
  fireEvent.blur(input);
  await waitFor(() => expect(writes()).toHaveLength(1));
  expect(writes()[0]).toMatchObject({ usernameChange: "" });
});

it("leaves IME candidate keys alone and only commits completed text on blur", async () => {
  install();
  const field = await username();
  field.focus();
  fireEvent.compositionStart(field);
  await edit(field, "pin");
  for (const key of ["Enter", "Escape"]) {
    expect(fireEvent.keyDown(field, { key, isComposing: true })).toBe(true);
    expect(fireEvent.keyDown(field, { key, keyCode: 229 })).toBe(true);
  }
  expect(field).toHaveValue("pin");
  expect(writes()).toEqual([]);
  fireEvent.compositionEnd(field);
  await edit(field, "拼");
  fireEvent.blur(field);
  await waitFor(() => expect(writes()).toHaveLength(1));
  expect(writes()[0].usernameChange).toBe("拼");
});

it("does not persist a composition that loses focus before completion", async () => {
  install();
  const input = await username();
  input.focus();
  fireEvent.compositionStart(input);
  await edit(input, "pending");
  fireEvent.blur(input);
  await act(async () => { fireEvent.compositionEnd(input); });
  expect(input).toHaveValue("");
  expect(writes()).toEqual([]);
});

it("drops partial input on Vault lockdown without transferring it to the next owner", async () => {
  install();
  const old = await username();
  await edit(old, "pending");
  act(() => useVaultStore.setState({
    state: "locked", requiresUnlock: true, securityEpoch: vault.securityEpoch + 1,
  }));
  expect(old.isConnected).toBe(false);
  act(() => useVaultStore.setState({
    state: "unlocked", requiresUnlock: false, securityEpoch: vault.securityEpoch + 2,
  }));
  const current = await username();
  expect(current).not.toBe(old);
  expect(current).toHaveValue("");
  fireEvent.blur(old);
  fireEvent.blur(current);
  expect(writes()).toEqual([]);
});

it("does not repopulate a submitted value from a failed save or the masked projection", async () => {
  install(async () => { throw new Error("proxy-write-failed"); });
  const input = await username();
  await edit(input, "private-edit");
  fireEvent.blur(input);
  await waitFor(() => expect(writes()).toHaveLength(1));
  expect(input).toHaveValue("");
  expect(document.body).not.toHaveTextContent("private-edit");
});

it("leaves the synchronous draft contract for an embedded feature intact", async () => {
  const onDraft = vi.fn();
  invoke.mockResolvedValue([]);
  const value = { ...projection("embedded"), username: "current" };
  render(<AppProxyPanel testIdPrefix="feature" value={value} onDraft={onDraft} />);
  const input = screen.getByTestId("feature-username");
  expect(input).toHaveValue("current");
  fireEvent.input(input, { target: { value: "new" } });
  expect(onDraft).toHaveBeenCalledWith(expect.objectContaining({ username: "new" }));
  expect(writes()).toEqual([]);
});
it("keeps newer local typing when an ordinary receipt rotates the grant", async () => {
  let resolve!: (value: AppProxyConfig) => void;
  const first = new Promise<AppProxyConfig>(done => { resolve = done; });
  install(async config => config.editId === "owner-0" ? first : projection("owner-2"));
  const input = await username();
  await edit(input, "first");
  fireEvent.keyDown(input, { key: "Enter" });
  await waitFor(() => expect(writes()).toHaveLength(1));
  expect(input).toHaveValue("");
  await edit(input, "next");
  await act(async () => { resolve(projection("owner-1")); });
  expect(input).toHaveValue("next");
  expect(screen.queryByTestId("app-proxy-write-status")).toBeNull();
  fireEvent.blur(input);
  await waitFor(() => expect(writes()).toHaveLength(2));
  expect(writes()[1]).toMatchObject({ usernameChange: "next", editId: "owner-1" });
  expect(input).toHaveValue("");
});

it("never sends a pending replacement to the owner acquired after a stale write", async () => {
  let reject!: (error: Error) => void;
  const first = new Promise<AppProxyConfig>((_, fail) => { reject = fail; });
  install(async () => first);
  const old = await username();
  await edit(old, "first");
  fireEvent.keyDown(old, { key: "Enter" });
  await waitFor(() => expect(writes()).toHaveLength(1));
  await edit(old, "pending");
  await act(async () => { reject(new Error("proxy-editor-stale")); });
  await waitFor(() => expect(old.isConnected).toBe(false));
  const fresh = await username();
  expect(fresh).toHaveValue("");
  fireEvent.blur(old);
  fireEvent.blur(fresh);
  expect(writes()).toHaveLength(1);
  expect(screen.queryByTestId("app-proxy-write-status")).toBeNull();
});

it("does not intercept modified keys or late input after the field loses focus", async () => {
  install();
  const input = await username();
  await edit(input, "editing");
  for (const modifiers of [{ altKey: true }, { metaKey: true }, { ctrlKey: true }, { repeat: true }]) {
    expect(fireEvent.keyDown(input, { key: "Enter", ...modifiers })).toBe(true);
  }
  expect(input).toHaveValue("editing");
  fireEvent.keyDown(input, { key: "Escape" });
  act(() => input.blur());
  await act(async () => {
    fireEvent.input(input, { target: { value: "late" } });
    fireEvent.blur(input);
  });
  expect(input).toHaveValue("");
  expect(writes()).toEqual([]);
});
