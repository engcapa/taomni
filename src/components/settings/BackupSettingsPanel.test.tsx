import { StrictMode } from "react";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { BackupSettingsPanel } from "./BackupSettingsPanel";
import { useBackupStore } from "../../stores/backupStore";
import { useBackupSettingsStore as settings } from "../../stores/backupSettingsStore";
import { useVaultStore } from "../../stores/vaultStore";
import { backupHarness, deferred } from "../../test/backupHarness";
import { setLocale } from "../../lib/i18n";
const mocks = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn(), saveFile: vi.fn(), directory: vi.fn(), open: vi.fn(), relaunch: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));
vi.mock("@tauri-apps/plugin-shell", () => ({ open: mocks.open }));
vi.mock("../../lib/ipc", () => ({ selectFilePath: vi.fn(), selectSaveDirectory: mocks.directory, selectSaveFilePath: mocks.saveFile }));
vi.mock("../../lib/updateService", () => ({ relaunchApp: mocks.relaunch }));
let h: ReturnType<typeof backupHarness>;
beforeEach(() => {
  vi.clearAllMocks(); setLocale("en"); h = backupHarness();
  mocks.invoke.mockImplementation(h.invoke); mocks.listen.mockResolvedValue(vi.fn());
  useBackupStore.setState({ history: h.history, defaultBackupDir: "/backups", error: null, creating: false, restoring: false });
  useVaultStore.setState({ state: "unlocked", refresh: vi.fn().mockResolvedValue(undefined) });
});
afterEach(() => { cleanup(); vi.useRealTimers(); setLocale("en"); });
it("recovers the Vault status after a snapshot without repeating writes or touching the active draft", async () => {
  const retry = deferred<void>();
  const refresh = vi.fn().mockRejectedValueOnce("REQUEST_TIMEOUT").mockReturnValueOnce(retry.promise);
  useVaultStore.setState({ refresh });
  render(<StrictMode><BackupSettingsPanel /></StrictMode>);
  const issue = await screen.findByRole("alert");
  expect(issue).toHaveTextContent("Vault status check timed out");
  expect(within(issue).getByRole("button", { name: "Copy error details" })).toBeEnabled();
  expect(refresh).toHaveBeenCalledTimes(1);
  const complete = [...mocks.listen.mock.calls].reverse().find(([event]) => event === "backup-completed")![1];
  await act(async () => { complete(); complete(); });
  expect(refresh).toHaveBeenCalledTimes(2);
  expect(screen.getByRole("alert")).toBeVisible();
  await act(async () => { retry.resolve(); });
  expect(screen.queryByRole("alert")).toBeNull();
  await act(async () => { complete(); });
  expect(refresh).toHaveBeenCalledTimes(2);
  expect(mocks.invoke.mock.calls.map(([cmd]) => cmd)).not.toContain("backup_settings_patch");
  expect(mocks.invoke.mock.calls.map(([cmd]) => cmd)).not.toContain("backup_run_manual");
  expect(useVaultStore.getState().state).toBe("unlocked");
});

it("does not recheck Vault on completion or polling after a successful read", async () => {
  vi.useFakeTimers();
  const refresh = vi.fn().mockResolvedValue(undefined);
  useVaultStore.setState({ refresh });
  render(<BackupSettingsPanel />);
  await act(async () => { await vi.advanceTimersByTimeAsync(30_000); });
  const complete = mocks.listen.mock.calls.find(([event]) => event === "backup-completed")![1];
  await act(async () => { complete(); });
  expect(refresh).toHaveBeenCalledTimes(1);
  expect(screen.queryByRole("alert")).toBeNull();
});

it("bounds the automatic retry and removes it on unmount", async () => {
  vi.useFakeTimers();
  const refresh = vi.fn().mockRejectedValue(new Error("REQUEST_TIMEOUT"));
  useVaultStore.setState({ refresh });
  const view = render(<BackupSettingsPanel />);
  await act(async () => { await vi.advanceTimersByTimeAsync(60_000); });
  expect(refresh).toHaveBeenCalledTimes(2);
  expect(screen.getByRole("alert")).toBeVisible();
  view.unmount();
  await act(async () => { await vi.advanceTimersByTimeAsync(30_000); });
  expect(refresh).toHaveBeenCalledTimes(2);
});

it("retries other Vault read errors only on explicit refresh and keeps the details private", async () => {
  const recovery = deferred<void>();
  const refresh = vi.fn().mockRejectedValueOnce(new Error("sensitive input")).mockReturnValueOnce(recovery.promise);
  useVaultStore.setState({ refresh });
  render(<BackupSettingsPanel />);
  const issue = await screen.findByRole("alert");
  expect(issue).toHaveTextContent("Could not check Vault status");
  expect(issue).not.toHaveTextContent("sensitive input");
  const complete = mocks.listen.mock.calls.find(([event]) => event === "backup-completed")![1];
  await act(async () => { complete(); setLocale("zh-CN"); });
  expect(refresh).toHaveBeenCalledTimes(1);
  expect(issue).toHaveTextContent("无法检查保险箱状态");
  const button = screen.getByTestId("backup-history-refresh");
  button.focus();
  fireEvent.click(button);
  fireEvent.click(button);
  expect(button).toHaveAttribute("aria-busy", "true");
  expect(button).toHaveAttribute("aria-disabled", "true");
  expect(issue).toBeVisible();
  await act(async () => { recovery.resolve(); });
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  expect(button).not.toHaveAttribute("aria-busy");
  expect(button).toHaveFocus();
  expect(mocks.invoke.mock.calls.map(([cmd]) => cmd)).not.toContain("backup_settings_patch");
  expect(mocks.invoke.mock.calls.map(([cmd]) => cmd)).not.toContain("backup_run_manual");
  expect(refresh).toHaveBeenCalledTimes(2);
});

it("ignores stale Vault failures from a different backup view or security epoch", async () => {
  const previous = deferred<void>(), next = deferred<void>();
  const refresh = vi.fn().mockReturnValueOnce(previous.promise).mockReturnValueOnce(next.promise);
  useVaultStore.setState({ refresh });
  const view = render(<BackupSettingsPanel />);
  await waitFor(() => expect(refresh).toHaveBeenCalledTimes(1));
  view.unmount();
  render(<BackupSettingsPanel />);
  await waitFor(() => expect(refresh).toHaveBeenCalledTimes(2));
  await act(async () => {
    useVaultStore.setState(s => ({ securityEpoch: s.securityEpoch + 1 }));
    previous.reject("REQUEST_TIMEOUT");
    next.reject("REQUEST_TIMEOUT");
  });
  expect(screen.queryByRole("alert")).toBeNull();
});
it("saves full data with mail, restores it after remount, and removes manual scope inputs", async () => {
  const view = render(<BackupSettingsPanel />);
  fireEvent.click(screen.getByTestId("backup-global-include-mail"));
  expect(screen.getByTestId("backup-global-include-mail")).toBeChecked();
  await settings.getState().flush(); view.unmount();
  settings.setState({ draft: null });
  render(<BackupSettingsPanel />);
  await waitFor(() => expect(screen.getByTestId("backup-global-include-mail")).toBeChecked());
  expect(within(screen.getByTestId("backup-manual")).queryByRole("combobox")).toBeNull();
  fireEvent.click(screen.getByTestId("backup-global-include-mail"));
  fireEvent.click(screen.getByTestId("backup-selected-start"));
  await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith("backup_run_manual", expect.objectContaining({ request: expect.objectContaining({ expectedPolicyRevision: 2 }) })));
  expect(h.disk.policy).toMatchObject({ defaultScope: "custom", includeMail: false });
});
it("keeps rapid frequency changes visible while saving", async () => {
  const held = deferred<unknown>(); let writes = 0;
  mocks.invoke.mockImplementation(async (cmd, args) => { if (cmd === "backup_settings_patch" && ++writes === 1) await held.promise; return h.invoke(cmd, args); });
  render(<BackupSettingsPanel />);
  fireEvent.change(screen.getByTestId("backup-auto-frequency"), { target: { value: "daily" } });
  fireEvent.change(screen.getByTestId("backup-auto-frequency"), { target: { value: "on_exit" } });
  expect(screen.getByTestId("backup-auto-frequency")).toHaveValue("on_exit");
  expect(screen.getByTestId("backup-settings-save-status")).toHaveTextContent("Saving");
  await act(async () => { held.resolve(null); await settings.getState().flush(); });
  expect(h.disk.policy.frequency).toBe("on_exit");
});
it("preserves failed drafts visibly, blocks execution and offers retry", async () => {
  mocks.invoke.mockImplementation((cmd, args) => cmd === "backup_settings_patch" ? Promise.reject(new Error("disk failed")) : h.invoke(cmd, args));
  render(<BackupSettingsPanel />);
  fireEvent.click(screen.getByTestId("backup-global-include-mail"));
  await screen.findByTestId("backup-settings-retry");
  expect(screen.getByTestId("backup-global-include-mail")).toBeChecked();
  expect(screen.getByTestId("backup-selected-start")).toBeDisabled();
  mocks.invoke.mockImplementation(h.invoke);
  fireEvent.click(screen.getByTestId("backup-settings-retry"));
  await waitFor(() => expect(screen.getByTestId("backup-settings-save-status")).toHaveTextContent("Saved"));
});
it("switches languages without resetting range or pending edits", async () => {
  render(<BackupSettingsPanel />);
  fireEvent.click(screen.getByTestId("backup-global-include-mail"));
  await act(async () => { await settings.getState().flush(); setLocale("zh-CN"); });
  expect(screen.getByText("全局默认配置")).toBeDefined();
  expect(screen.getByTestId("backup-global-include-mail")).toBeChecked();
  expect(screen.getByTestId("backup-settings-save-status")).toHaveTextContent("已保存");
});
it("uses the global revision for file export and retains local encryption", async () => {
  mocks.saveFile.mockResolvedValue("/exports/full.taobak");
  render(<BackupSettingsPanel />);
  fireEvent.click(screen.getByTestId("backup-local-encryption"));
  fireEvent.change(screen.getByTestId("backup-local-password"), { target: { value: "archive-password" } });
  fireEvent.click(screen.getByTestId("backup-export"));
  await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith("backup_run_manual", { request: { destination: { kind: "file", path: "/exports/full.taobak", password: "archive-password" }, expectedPolicyRevision: 0, expectedControlRevision: 0 } }));
});
it("keeps custom directory changes and local history operations", async () => {
  h.disk.policy.customBackupDir = "/custom"; h.reset(); mocks.directory.mockResolvedValue("/new");
  render(<BackupSettingsPanel />);
  expect(screen.getByTestId("backup-effective-directory")).toHaveTextContent("/custom");
  expect(screen.getByText("2.00 MB")).toBeDefined(); expect(screen.getByText("legacy.taobak")).toBeDefined();
  fireEvent.click(screen.getByTestId("backup-change-directory"));
  await waitFor(() => expect(h.disk.policy.customBackupDir).toBe("/new"));
});
it("requires the exact archive name and the current Vault password before staging", async () => {
  render(<BackupSettingsPanel />);
  fireEvent.click(screen.getByTestId("backup-history-restore"));
  const dialog = screen.getByRole("dialog", { name: "Restore Confirmation" });
  expect(dialog).toHaveAttribute("open");
  expect(screen.getByTestId("backup-restore-cancel")).toHaveFocus();
  const name = await screen.findByLabelText("Type the archive name legacy.taobak to confirm the restore.");
  const confirm = screen.getByTestId("backup-restore-confirm");
  expect(confirm).toBeDisabled();
  fireEvent.change(name, { target: { value: "other.taobak" } });
  expect(confirm).toBeDisabled();
  fireEvent.change(name, { target: { value: "legacy.taobak" } });
  fireEvent.click(confirm);
  expect(screen.getByRole("alert")).toHaveTextContent("Vault master password is required.");
  expect(screen.getByTestId("backup-restore-vault-password")).toHaveFocus();
  expect(mocks.invoke.mock.calls.some(([cmd]) => cmd === "backup_stage_restore")).toBe(false);
});

it("discards a late archive inspection when the user opens another backup", async () => {
  const pending = deferred<unknown>();
  let first = true;
  mocks.invoke.mockImplementation((cmd, args) => {
    if (cmd === "backup_inspect" && first) { first = false; return pending.promise; }
    return h.invoke(cmd, args);
  });
  render(<BackupSettingsPanel />);
  const trigger = screen.getByTestId("backup-history-restore");
  trigger.focus();
  fireEvent.click(trigger);
  fireEvent.keyDown(screen.getByTestId("backup-restore-cancel"), { key: "Escape" });
  expect(trigger).toHaveFocus();
  fireEvent.click(trigger);
  await screen.findByText("0.3.0");
  await act(async () => pending.reject(new Error("late archive error")));
  expect(screen.queryByText("late archive error")).toBeNull();
  expect(screen.getByTestId("backup-restore-files")).toBeVisible();
});

it("warns about the ignored legacy Browser section of a mixed restore and clears it for the next archive", async () => {
  const members = ["browser/portable-v1.json", "configs/tunnels.json"];
  mocks.invoke.mockImplementation(async (cmd, args) => {
    const response = await h.invoke(cmd, args);
    if (cmd !== "backup_inspect") return response;
    return {
      ...response,
      files: members.map(path => ({ path, sizeBytes: 70, sha256: "1".repeat(64) })),
    };
  });
  render(<BackupSettingsPanel />);
  const trigger = screen.getByTestId("backup-history-restore");
  trigger.focus();
  fireEvent.click(trigger);
  const notice = await screen.findByText(/legacy browser data will not be imported/i);
  const confirm = screen.getByTestId("backup-restore-confirm");
  expect(confirm).toHaveAccessibleDescription(/legacy browser data will not be imported/i);
  expect(confirm).toBeDisabled();
  expect(screen.getByTestId("backup-restore-files")).toHaveTextContent("configs/tunnels.json");
  expect(screen.getByTestId("backup-restore-files")).toHaveTextContent("browser/portable-v1.json");
  fireEvent.keyDown(screen.getByTestId("backup-restore-cancel"), { key: "Escape" });
  expect(trigger).toHaveFocus();
  expect(notice).not.toBeInTheDocument();
  expect(mocks.invoke.mock.calls.some(([cmd]) => cmd === "backup_stage_restore")).toBe(false);

  members.pop();
  fireEvent.click(trigger);
  expect(await screen.findByTestId("backup-restore-files")).toHaveTextContent("browser/portable-v1.json");
  expect(screen.queryByText(/legacy browser data will not be imported/i)).toBeNull();
  expect(screen.getByTestId("backup-restore-confirm")).toHaveAccessibleDescription(/legacy browser data is the only content/i);
  expect(screen.getByTestId("backup-restore-confirm")).not.toHaveAccessibleDescription(/restore the other files/i);
});

it("cannot use the direct restore path when an inspection returns no review identifier", async () => {
  mocks.invoke.mockImplementation(async (cmd, args) => {
    const result = await h.invoke(cmd, args);
    return cmd === "backup_inspect" ? { ...result, reviewId: "" } : result;
  });
  render(<BackupSettingsPanel />);
  fireEvent.click(screen.getByTestId("backup-history-restore"));
  const name = await screen.findByTestId("backup-restore-name");
  fireEvent.change(name, { target: { value: "legacy.taobak" } });
  fireEvent.change(screen.getByTestId("backup-restore-vault-password"), { target: { value: "current" } });
  fireEvent.click(screen.getByTestId("backup-restore-confirm"));
  expect(await screen.findByTestId("backup-restore-error")).toHaveTextContent(/inspect the file again/i);
  expect(screen.getByTestId("backup-restore-confirm")).toBeDisabled();
  expect(screen.getByTestId("backup-restore-cancel")).toHaveFocus();
  expect(mocks.invoke.mock.calls.some(([cmd]) => cmd === "backup_stage_restore")).toBe(false);
  expect(mocks.relaunch).not.toHaveBeenCalled();
});

it("pins the inspected backup across Vault entry and requires a fresh review if the archive changes", async () => {
  const consoleError = vi.spyOn(console, "error").mockImplementation(() => {});
  try {
    let reviewId = "a".repeat(64);
    mocks.invoke.mockImplementation(async (cmd, args) => {
      if (cmd === "backup_stage_restore") throw new Error("BACKUP_REVIEW_CHANGED");
      const result = await h.invoke(cmd, args);
      if (cmd !== "backup_inspect") return result;
      const paths = reviewId.startsWith("a")
        ? ["browser/portable-v1.json", "configs/tunnels.json"]
        : ["browser/portable-v1.json"];
      return { ...result, reviewId, files: paths.map(path => ({ path, sizeBytes: 12, sha256: "2".repeat(64) })) };
    });
    render(<BackupSettingsPanel />);
    const trigger = screen.getByTestId("backup-history-restore");
    trigger.focus();
    fireEvent.click(trigger);
    const name = await screen.findByTestId("backup-restore-name");
    const password = screen.getByTestId("backup-restore-vault-password");
    expect(screen.getByText(/legacy browser data will not be imported/i)).toBeVisible();
    act(() => setLocale("zh-CN"));
    expect(screen.getByTestId("backup-restore-confirm")).toHaveAccessibleDescription(/不会导入旧版浏览器数据/);
    act(() => setLocale("en"));
    fireEvent.change(name, { target: { value: "legacy.taobak" } });
    fireEvent.change(password, { target: { value: "current" } });
    reviewId = "b".repeat(64);
    const confirm = screen.getByTestId("backup-restore-confirm");
    fireEvent.click(confirm);
    expect(await screen.findByTestId("backup-restore-error")).toHaveTextContent(/backup changed after inspection/i);
    expect(screen.queryByText(/legacy browser data will not be imported/i)).toBeNull();
    expect(mocks.invoke).toHaveBeenCalledWith("backup_stage_restore", expect.objectContaining({ reviewId: "a".repeat(64) }));
    expect(confirm).toBeDisabled();
    expect(name).toBeDisabled();
    expect(password).toHaveValue("");
    expect(password).toBeDisabled();
    const cancel = screen.getByTestId("backup-restore-cancel");
    expect(cancel).toHaveAccessibleDescription(/backup changed after inspection/i);
    expect(cancel).toHaveFocus();
    expect(cancel).toBeEnabled();
    act(() => setLocale("zh-CN"));
    expect(cancel).toHaveAccessibleDescription(/备份在检查后发生了变化/);
    expect(cancel).toHaveFocus();
    expect(mocks.invoke.mock.calls.filter(([cmd]) => cmd === "backup_inspect")).toHaveLength(1);
    act(() => setLocale("en"));
    expect(mocks.relaunch).not.toHaveBeenCalled();
    expect(screen.queryByTestId("backup-restore-staged")).toBeNull();
    fireEvent.click(cancel);
    expect(trigger).toHaveFocus();
    fireEvent.click(trigger);
    const freshName = await screen.findByTestId("backup-restore-name");
    expect(freshName).toBeEnabled();
    expect(freshName).toHaveValue("");
    expect(screen.getByTestId("backup-restore-files")).not.toHaveTextContent("configs/tunnels.json");
    expect(screen.queryByTestId("backup-restore-error")).toBeNull();
    fireEvent.change(freshName, { target: { value: "legacy.taobak" } });
    fireEvent.change(screen.getByTestId("backup-restore-vault-password"), { target: { value: "current" } });
    fireEvent.click(screen.getByTestId("backup-restore-confirm"));
    await screen.findByTestId("backup-restore-error");
    expect(mocks.invoke).toHaveBeenCalledWith("backup_stage_restore", expect.objectContaining({ reviewId }));
    expect(consoleError).not.toHaveBeenCalled();
  } finally {
    consoleError.mockRestore();
  }
});

it("shows expected password rejection, then stages once and waits before relaunch", async () => {
  const consoleError = vi.spyOn(console, "error").mockImplementation(() => {});
  try {
    mocks.invoke.mockImplementation((cmd, args) => {
      if (cmd === "backup_stage_restore" && args?.vaultPassword !== "current-master") return Promise.reject(new Error("VAULT_BAD_PASSWORD"));
      return h.invoke(cmd, args);
    });
    render(<BackupSettingsPanel />);
    fireEvent.click(screen.getByTestId("backup-history-restore"));
    await screen.findByTestId("backup-restore-vault-password");
    fireEvent.change(screen.getByTestId("backup-restore-name"), { target: { value: "legacy.taobak" } });
    fireEvent.change(screen.getByTestId("backup-restore-vault-password"), { target: { value: "wrong" } });
    fireEvent.click(screen.getByTestId("backup-restore-confirm"));
    expect(await screen.findByTestId("backup-restore-error")).toHaveTextContent("Incorrect vault master password");
    expect(screen.queryByTestId("backup-restore-staged")).toBeNull();
    expect(mocks.relaunch).not.toHaveBeenCalled();
    expect(consoleError).not.toHaveBeenCalled();
    vi.useFakeTimers();
    fireEvent.change(screen.getByTestId("backup-restore-vault-password"), { target: { value: "current-master" } });
    await act(async () => { fireEvent.click(screen.getByTestId("backup-restore-confirm")); });
    expect(screen.getByTestId("backup-restore-staged")).toHaveTextContent("Staging complete");
    expect(screen.getByTestId("backup-restore-confirm")).toBeDisabled();
    expect(screen.queryByTestId("backup-restore-error")).toBeNull();
    expect(mocks.relaunch).not.toHaveBeenCalled();
    await act(async () => { await vi.advanceTimersByTimeAsync(1500); });
    expect(mocks.relaunch).toHaveBeenCalledTimes(1);
    expect(mocks.invoke.mock.calls.filter(([cmd]) => cmd === "backup_stage_restore")).toHaveLength(2);
  } finally {
    consoleError.mockRestore();
  }
});
it("retries a failed restart without staging the archive a second time", async () => {
  mocks.relaunch.mockRejectedValueOnce(new Error("desktop is busy")).mockResolvedValueOnce(undefined);
  render(<BackupSettingsPanel />);
  fireEvent.click(screen.getByTestId("backup-history-restore"));
  const name = await screen.findByTestId("backup-restore-name");
  fireEvent.change(name, { target: { value: "legacy.taobak" } });
  fireEvent.change(screen.getByTestId("backup-restore-vault-password"), { target: { value: "current" } });
  vi.useFakeTimers();
  await act(async () => { fireEvent.click(screen.getByTestId("backup-restore-confirm")); });
  await act(async () => { await vi.advanceTimersByTimeAsync(1500); });
  expect(screen.getByRole("alert")).toHaveTextContent("desktop is busy");
  expect(screen.getByTestId("backup-restore-confirm")).toBeDisabled();
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Restart now" })); });
  expect(mocks.relaunch).toHaveBeenCalledTimes(2);
  expect(mocks.invoke.mock.calls.filter(([cmd]) => cmd === "backup_stage_restore")).toHaveLength(1);
});

it("refreshes history and background timestamp on completion", async () => {
  render(<BackupSettingsPanel />);
  await waitFor(() => expect(useBackupStore.getState().loading).toBe(false));
  h.disk.policy.lastBackupAt = 1788501000000; h.history = [{ ...h.history[0], fileName: "auto.taobak" }];
  await act(async () => { await mocks.listen.mock.calls.find(([event]) => event === "backup-completed")![1]({ payload: {} }); });
  await screen.findByText("auto.taobak");
  expect(screen.getByTestId("backup-last-success")).not.toHaveTextContent("Never");
});
it("polls shared disk history and stops all observers when closed", async () => {
  vi.useFakeTimers(); const view = render(<BackupSettingsPanel />); await act(async () => {});
  h.history = [{ ...h.history[0], fileName: "other-instance.taobak" }];
  await act(async () => { await vi.advanceTimersByTimeAsync(15000); });
  expect(screen.getByText("other-instance.taobak")).toBeDefined();
  view.unmount(); mocks.invoke.mockClear(); await act(async () => { await vi.advanceTimersByTimeAsync(15000); });
  expect(mocks.invoke).not.toHaveBeenCalled();
});
it("cleans listeners registered after the panel was closed", async () => {
  const held = deferred<() => void>(), stop = vi.fn();
  mocks.listen.mockImplementation((event) => event === "backup-completed" ? held.promise : Promise.resolve(vi.fn()));
  const view = render(<BackupSettingsPanel />); view.unmount();
  await act(async () => held.resolve(stop)); expect(stop).toHaveBeenCalledOnce();
});
