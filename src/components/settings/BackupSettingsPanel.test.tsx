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

const token = "a".repeat(32);
const archiveReview = "d".repeat(64);
const archiveMember = { path: "databases/orchestration.db", sizeBytes: 4096, sha256: "b".repeat(64) };
const reviewed = (review: unknown = token, files = [archiveMember]) => ({
  formatVersion: 1, appName: "Taomni", appVersion: "0.4.0", createdAt: 1788500000000,
  backupScope: "core", encrypted: false, files, reviewId: archiveReview, agentRestoreReview: review,
});
const withdrawCalls = () => mocks.invoke.mock.calls.filter(([name, args]) => name === "backup_inspect" && args.withdrawAgentReview);
const stageCalls = () => mocks.invoke.mock.calls.filter(([name]) => name === "backup_stage_restore");

function reviewFixture(inspect: () => unknown, stage?: (args: Record<string, unknown>) => unknown) {
  mocks.invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "backup_inspect") return args.withdrawAgentReview ? null : inspect();
    if (cmd === "backup_stage_restore" && stage) return stage(args);
    return h.invoke(cmd, args);
  });
  render(<BackupSettingsPanel />);
  const button = screen.getByTestId("backup-history-restore");
  button.focus();
  fireEvent.click(button);
  return button;
}

it("R391 explains the previous Windows safety copy with a preview-only CLI and cancels back to that archive", async () => {
  const button = reviewFixture(() => { throw new Error("AGENT_SAFETY_COPY_REVIEW_REQUIRED"); });
  const help = await screen.findByTestId("backup-agent-safety-help");
  expect(help).toHaveTextContent("profile-privacy --agent-safety-copy --profile-dir");
  expect(help).toHaveTextContent("changeBackupsDirectory, changeSafetyDirectory, changeFiles and stagedIntent");
  expect(help).toHaveTextContent("future inheritance");
  expect(help).toHaveTextContent("Leave restore journals in place");
  expect(help.querySelector("code")).not.toHaveTextContent("--confirm-review");
  expect(screen.queryByTestId("backup-restore-confirm")).toBeNull();
  expect(screen.queryByTestId("backup-restore-password")).toBeNull();
  expect(screen.getByTestId("backup-restore-cancel")).toHaveFocus();
  act(() => setLocale("zh-CN"));
  expect(help).toHaveTextContent("请单独使用 --agent-safety-copy");
  expect(help).toHaveTextContent("请保留恢复日志");
  fireEvent.keyDown(screen.getByTestId("backup-restore-cancel"), { key: "Escape" });
  expect(button).toHaveFocus();
  expect(stageCalls()).toHaveLength(0);
  expect(mocks.relaunch).not.toHaveBeenCalled();
  expect(mocks.invoke.mock.calls.some(([cmd]) => String(cmd).includes("cli"))).toBe(false);
});

it.each([
  ["archived manifest without a review", () => reviewed(null)],
  ["wrong token", () => reviewed("bad")],
  ["duplicate Agent entry", () => reviewed(token, [archiveMember, archiveMember])],
  ["extraneous token", () => reviewed(token, [])],
] as const)("R391 refuses a malformed inspection with %s", async (_name, sample) => {
  reviewFixture(sample);
  expect(await screen.findByTestId("backup-restore-error")).toHaveTextContent("Cancel and open the archive again");
  expect(screen.queryByTestId("backup-restore-confirm")).toBeNull();
  expect(screen.queryByTestId("backup-restore-vault-password")).toBeNull();
  expect(stageCalls()).toHaveLength(0);
});

it("R391 releases a late reply only for its original path after cancellation", async () => {
  const deferredPreview = deferred<unknown>();
  const button = reviewFixture(() => deferredPreview.promise);
  fireEvent.click(screen.getByTestId("backup-restore-cancel"));
  expect(button).toHaveFocus();
  await act(async () => deferredPreview.resolve(reviewed()));
  expect(withdrawCalls()).toEqual([["backup_inspect", {
    path: "/backups/legacy.taobak", password: null, withdrawAgentReview: token,
  }]]);
  expect(screen.queryByTestId("backup-restore-dialog")).toBeNull();
  expect(stageCalls()).toHaveLength(0);
});

it("R391 withdraws a reviewed archive on an epoch change and consumes no old password or approval", async () => {
  const previous = useVaultStore.getState();
  try {
    reviewFixture(() => reviewed());
    expect(await screen.findByTestId("backup-agent-review-scope")).toHaveTextContent("five minutes");
    fireEvent.change(screen.getByTestId("backup-restore-name"), { target: { value: "legacy.taobak" } });
    fireEvent.change(screen.getByTestId("backup-restore-vault-password"), { target: { value: "temporary" } });
    act(() => useVaultStore.setState({ securityEpoch: previous.securityEpoch + 2 }));
    expect(await screen.findByTestId("backup-restore-error")).toHaveTextContent("review changed");
    expect(screen.getByTestId("backup-restore-cancel")).toHaveFocus();
    expect(screen.queryByTestId("backup-restore-confirm")).toBeNull();
    expect(screen.queryByTestId("backup-restore-vault-password")).toBeNull();
    expect(withdrawCalls()).toHaveLength(1);
    expect(JSON.stringify(withdrawCalls())).not.toContain("temporary");
    expect(stageCalls()).toHaveLength(0);
  } finally {
    act(() => useVaultStore.setState(previous, true));
  }
});

it("R391 preserves the Vault challenge, refuses a replaced archive and never schedules a restart", async () => {
  reviewFixture(() => reviewed(), (args) => {
    if (args.vaultPassword !== "current") throw new Error("VAULT_BAD_PASSWORD");
    throw new Error("AGENT_RESTORE_REVIEW_CHANGED");
  });
  await screen.findByTestId("backup-agent-review-scope");
  const enter = (key: string, value: string) =>
    fireEvent.change(screen.getByTestId("backup-restore-" + key), { target: { value } });
  enter("name", "legacy.taobak");
  const confirm = screen.getByTestId("backup-restore-confirm");
  fireEvent.click(confirm);
  expect(stageCalls()).toHaveLength(0);
  enter("vault-password", "wrong");
  fireEvent.click(confirm);
  await waitFor(() => expect(screen.getByTestId("backup-restore-error")).toHaveTextContent("Incorrect vault master password"));
  expect(withdrawCalls()).toHaveLength(0);
  enter("vault-password", "current");
  fireEvent.click(confirm);
  await waitFor(() => expect(screen.getByTestId("backup-restore-error")).toHaveTextContent("review changed"));
  expect(stageCalls()).toHaveLength(2);
  expect(stageCalls()[1][1]).toEqual({
    path: "/backups/legacy.taobak", password: null, vaultPassword: "current", reviewId: archiveReview, agentRestoreReview: token,
  });
  expect(screen.queryByTestId("backup-restore-staged")).toBeNull();
  expect(screen.queryByTestId("backup-restore-files")).toBeNull();
  expect(screen.queryByTestId("backup-restore-confirm")).toBeNull();
  expect(screen.getByTestId("backup-restore-cancel")).toHaveFocus();
  expect(mocks.relaunch).not.toHaveBeenCalled();
});

it("R391 requires an authorized window and retains existing restore material without submitting", async () => {
  let denied = true;
  const button = reviewFixture(() => { throw new Error(denied ? "AGENT_RESTORE_MAIN_REQUIRED" : "AGENT_RESTORE_ALREADY_PENDING"); });
  expect(await screen.findByTestId("backup-restore-error")).toHaveTextContent("main desktop window");
  fireEvent.click(screen.getByTestId("backup-restore-cancel"));
  denied = false;
  fireEvent.click(button);
  expect(await screen.findByTestId("backup-restore-error")).toHaveTextContent("recovery journal");
  expect(screen.queryByTestId("backup-restore-name")).toBeNull();
  expect(stageCalls()).toHaveLength(0);
});

it.each([true, false])("R1888 requires the complete Agent and legacy Browser inventory in the receipt (complete=%s)", async complete => {
  const oldBrowser = { ...archiveMember, path: "browser/portable-v1.json", sha256: "e".repeat(64) };
  const files = [archiveMember, oldBrowser];
  const receipt = resumeReceipt();
  reviewFixture(() => reviewed(token, files), () => ({
    ...receipt, manifest: { ...receipt.manifest, files: complete ? files : [archiveMember] },
  }));
  expect(await screen.findByText(/legacy browser data will not be imported/i)).toBeVisible();
  fireEvent.click(fillRestoreApproval());
  expect(stageCalls()[0][1]).toMatchObject({ reviewId: archiveReview, agentRestoreReview: token });
  if (complete) {
    expect(await screen.findByTestId("backup-restore-staged")).toBeVisible();
  } else {
    expect(await screen.findByTestId("backup-restore-error")).toBeVisible();
    expect(screen.queryByTestId("backup-restore-staged")).toBeNull();
    expect(mocks.relaunch).not.toHaveBeenCalled();
  }
});

const recovered = { id: "c".repeat(32), bytes: "4096", files: 1 };
const resumePreview = () => ({ ...reviewed(), agentStagingRecovery: recovered });
const resumeReceipt = () => {
  const manifest = { ...reviewed() };
  Reflect.deleteProperty(manifest, "agentRestoreReview");
  Reflect.deleteProperty(manifest, "reviewId");
  return { manifest, restartRequired: true, message: "staged" };
};

function fillRestoreApproval() {
  fireEvent.change(screen.getByTestId("backup-restore-name"), { target: { value: "legacy.taobak" } });
  fireEvent.change(screen.getByTestId("backup-restore-vault-password"), { target: { value: "current" } });
  return screen.getByTestId("backup-restore-confirm");
}

it.each([
  ["empty inspection", null],
  ["no Agent member", { ...resumePreview(), files: [], agentRestoreReview: undefined }],
  ["one shared ticket", { ...resumePreview(), agentStagingRecovery: { ...recovered, id: token } }],
  ["changed count", { ...resumePreview(), agentStagingRecovery: { ...recovered, files: 2 } }],
  ["incorrect byte count", { ...resumePreview(), agentStagingRecovery: { ...recovered, bytes: "04096" } }],
  ["missing content digest", { ...resumePreview(), files: [{ ...archiveMember, sha256: "" }] }],
  ["hidden target", { ...resumePreview(), agentStagingRecovery: { ...recovered, path: "/other" } }],
  ["aliases", { ...resumePreview(), files: [archiveMember, { ...archiveMember, path: archiveMember.path.toUpperCase() }],
    agentStagingRecovery: { ...recovered, files: 2, bytes: "8192" } }],
] as const)("R396 rejects a recovery offer with %s", async (_case, preview) => {
  reviewFixture(() => preview);
  expect(await screen.findByTestId("backup-restore-error")).toHaveTextContent("Cancel and open the archive again");
  expect(screen.queryByTestId("backup-agent-resume")).toBeNull();
  expect(screen.queryByTestId("backup-restore-confirm")).toBeNull();
  expect(stageCalls()).toHaveLength(0);
});

it("R396 binds explicit recovery and password approval to one unchanged inspection", async () => {
  const trigger = reviewFixture(resumePreview, resumeReceipt);
  const hint = await screen.findByTestId("backup-agent-resume");
  expect(hint).toHaveTextContent("File count is 1, totaling 4096 bytes");
  expect(hint).not.toHaveTextContent(recovered.id);
  const button = fillRestoreApproval();
  expect(button).toBeDisabled();
  const checkbox = screen.getByTestId("backup-agent-resume-consent");
  expect(checkbox).not.toBeChecked();
  fireEvent.click(checkbox);
  expect(button).toBeEnabled();
  act(() => setLocale("zh-CN"));
  expect(hint).toHaveTextContent("共 4096 字节");
  expect(checkbox).toHaveAccessibleName(/同意使用上述暂存文件/);
  fireEvent.keyDown(checkbox, { key: "Escape" });
  expect(trigger).toHaveFocus();
  expect(withdrawCalls()).toHaveLength(1);
  expect(stageCalls()).toHaveLength(0);
  fireEvent.click(trigger);
  const renewed = await screen.findByTestId("backup-agent-resume-consent");
  expect(renewed).not.toBeChecked();
  expect(screen.getByTestId("backup-restore-name")).toHaveValue("");
  expect(screen.getByTestId("backup-restore-vault-password")).toHaveValue("");
  const submit = fillRestoreApproval();
  fireEvent.click(renewed);
  vi.useFakeTimers();
  await act(async () => { fireEvent.click(submit); });
  expect(stageCalls()).toEqual([["backup_stage_restore", {
    path: "/backups/legacy.taobak", password: null, vaultPassword: "current",
    reviewId: archiveReview, agentRestoreReview: token, agentStagingRecovery: recovered.id,
  }]]);
  expect(renewed).toBeDisabled();
  expect(screen.getByTestId("backup-restore-vault-password")).toHaveValue("");
  expect(screen.getByTestId("backup-restore-staged")).toBeVisible();
  await act(async () => { await vi.advanceTimersByTimeAsync(1500); });
  expect(mocks.relaunch).toHaveBeenCalledOnce();
});

it.each([
  ["extra ticket", (): unknown => ({ ...resumeReceipt(), manifest: resumePreview() })],
  ["another file", (): unknown => ({ ...resumeReceipt(), manifest: { ...resumeReceipt().manifest, files: [{ ...archiveMember, sha256: "a".repeat(64) }] } })],
  ["missing restart", (): unknown => ({ ...resumeReceipt(), restartRequired: false })],
  ["unreviewed provenance", (): unknown => ({ ...resumeReceipt(), manifest: { ...resumeReceipt().manifest, provenance: { deviceName: "other" } } })],
  ["missing data", (): unknown => null],
] as const)("R396 stops an automatic restart after a staging result with %s", async (_label, result) => {
  reviewFixture(resumePreview, result);
  fireEvent.click(await screen.findByTestId("backup-agent-resume-consent"));
  fireEvent.click(fillRestoreApproval());
  expect(await screen.findByTestId("backup-restore-error")).toHaveTextContent("Staging may have finished");
  expect(screen.getByTestId("backup-restore-cancel")).toHaveFocus();
  expect(screen.queryByTestId("backup-restore-confirm")).toBeNull();
  expect(screen.queryByTestId("backup-restore-staged")).toBeNull();
  expect(stageCalls()).toHaveLength(1);
  expect(mocks.relaunch).not.toHaveBeenCalled();
});

it.each(["during staging", "after staging"] as const)("R396 stops automatic restart if Vault changes %s", async (when) => {
  const oldEpoch = useVaultStore.getState().securityEpoch;
  const result = deferred<unknown>();
  try {
    reviewFixture(resumePreview, () => result.promise);
    fireEvent.click(await screen.findByTestId("backup-agent-resume-consent"));
    const submit = fillRestoreApproval();
    vi.useFakeTimers();
    fireEvent.click(submit);
    expect(screen.getByTestId("backup-agent-resume-consent")).toBeDisabled();
    if (when === "after staging") {
      await act(async () => result.resolve(resumeReceipt()));
      expect(screen.getByTestId("backup-restore-staged")).toBeVisible();
    }
    act(() => useVaultStore.setState({ securityEpoch: oldEpoch + 1 }));
    if (when === "during staging") await act(async () => result.resolve(resumeReceipt()));
    await act(async () => { await vi.advanceTimersByTimeAsync(1500); });
    expect(screen.getByTestId("backup-restore-error")).toHaveTextContent("Automatic restart was stopped");
    expect(screen.getByTestId("backup-restore-cancel")).toBeEnabled();
    expect(screen.queryByTestId("backup-agent-resume")).toBeNull();
    expect(mocks.relaunch).not.toHaveBeenCalled();
  } finally {
    act(() => useVaultStore.setState({ securityEpoch: oldEpoch }));
  }
});

it("R491 keeps staged Agent permissions separate from the rolling copy and any restore approval", async () => {
  const trigger = reviewFixture(() => { throw new Error("AGENT_STAGING_PRIVACY_REVIEW_REQUIRED"); });
  const help = await screen.findByTestId("backup-agent-staging-help");
  expect(screen.getByTestId("backup-restore-error")).toHaveTextContent("read sharing on the staged Agent data");
  expect(help.querySelector("code")).toHaveTextContent("profile-privacy --agent-staging --profile-dir");
  expect(help.querySelector("code")).not.toHaveTextContent("--confirm-review");
  expect(help).toHaveTextContent("changeStagingDirectory, changeDatabasesDirectory, changeFiles and stagedIntent");
  expect(help).toHaveTextContent("only .pending_restore, its databases folder and orchestration.db");
  expect(help).toHaveTextContent("A permission change cannot approve a restore");
  expect(help).toHaveTextContent("reopen the original archive");
  expect(screen.queryByTestId("backup-agent-safety-help")).toBeNull();
  expect(screen.queryByTestId("backup-agent-resume")).toBeNull();
  expect(screen.queryByTestId("backup-restore-password")).toBeNull();
  expect(screen.queryByTestId("backup-restore-confirm")).toBeNull();
  expect(screen.getByTestId("backup-restore-cancel")).toHaveFocus();
  act(() => setLocale("zh-CN"));
  expect(help).toHaveTextContent("请保留原还原指令和日志");
  expect(help).toHaveTextContent("权限变更不能批准还原");
  fireEvent.keyDown(screen.getByTestId("backup-restore-cancel"), { key: "Escape" });
  expect(trigger).toHaveFocus();
  expect(stageCalls()).toHaveLength(0);
  expect(mocks.relaunch).not.toHaveBeenCalled();
  expect(mocks.invoke.mock.calls.some(([cmd]) => String(cmd).includes("cli"))).toBe(false);
});

it("R491 withdraws both approvals after a staged permission change during confirmation", async () => {
  const trigger = reviewFixture(resumePreview, () => { throw new Error("AGENT_STAGING_PRIVACY_REVIEW_REQUIRED"); });
  fireEvent.click(await screen.findByTestId("backup-agent-resume-consent"));
  fireEvent.click(fillRestoreApproval());
  expect(await screen.findByTestId("backup-agent-staging-help")).toHaveTextContent("trusted backup");
  expect(screen.getByTestId("backup-restore-cancel")).toHaveFocus();
  expect(screen.queryByTestId("backup-restore-vault-password")).toBeNull();
  expect(screen.queryByTestId("backup-agent-resume-consent")).toBeNull();
  expect(screen.queryByTestId("backup-restore-staged")).toBeNull();
  expect(stageCalls()).toHaveLength(1);
  expect(withdrawCalls()).toEqual([["backup_inspect", {
    path: "/backups/legacy.taobak", password: null, withdrawAgentReview: token,
  }]]);
  fireEvent.click(screen.getByTestId("backup-restore-cancel"));
  fireEvent.click(trigger);
  expect(await screen.findByTestId("backup-agent-resume-consent")).not.toBeChecked();
  expect(screen.getByTestId("backup-restore-name")).toHaveValue("");
  expect(screen.getByTestId("backup-restore-vault-password")).toHaveValue("");
  expect(screen.getByTestId("backup-restore-confirm")).toBeDisabled();
  expect(mocks.relaunch).not.toHaveBeenCalled();
});
