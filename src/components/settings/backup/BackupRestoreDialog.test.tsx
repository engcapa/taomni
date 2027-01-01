import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { BackupManifest } from "../../../lib/backup";
import { setLocale } from "../../../lib/i18n";
import { useBackupStore } from "../../../stores/backupStore";
import { useVaultStore } from "../../../stores/vaultStore";
import { backupRestoreStub } from "../../../stubs/backupRestoreStub";
import { backupHarness, deferred } from "../../../test/backupHarness";
import { BackupSettingsPanel } from "../BackupSettingsPanel";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(), listen: vi.fn(), choose: vi.fn(), relaunch: vi.fn(), stage: vi.fn(), inspect: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));
vi.mock("@tauri-apps/plugin-shell", () => ({ open: vi.fn() }));
vi.mock("../../../lib/ipc", () => ({
  selectFilePath: mocks.choose, selectSaveDirectory: vi.fn(), selectSaveFilePath: vi.fn(),
}));
vi.mock("../../../lib/updateService", () => ({ relaunchApp: mocks.relaunch }));

const portable = "browser/portable-v1.json";
const other = "configs/tunnels.json";
const reviewId = "1".repeat(64);
function manifest(...paths: string[]): BackupManifest {
  return {
    appName: "Taomni", appVersion: "0.6.13", backupScope: "core", formatVersion: 1,
    encrypted: false, createdAt: 1718696240000,
    files: paths.map(path => ({ path, sizeBytes: 130, sha256: "a".repeat(64) })),
  };
}
const only = manifest(portable);
const mixed = manifest(portable, other);

function receipt(value: BackupManifest, restartRequired: boolean) {
  return { manifest: value, restartRequired, message: "Do not display this raw transport text" };
}

beforeEach(() => {
  vi.resetAllMocks();
  setLocale("en");
  const h = backupHarness();
  mocks.inspect.mockResolvedValue({ ...only, reviewId });
  mocks.stage.mockResolvedValue(receipt(only, false));
  mocks.invoke.mockImplementation((cmd, args) => {
    if (cmd === "backup_inspect") return mocks.inspect(args);
    if (cmd === "backup_stage_restore") return mocks.stage(args);
    return h.invoke(cmd, args);
  });
  mocks.listen.mockResolvedValue(vi.fn());
  useBackupStore.setState({ history: h.history, defaultBackupDir: "/backups", error: null, restoring: false });
  useVaultStore.setState({
    state: "unlocked", securityEpoch: 1, requiresUnlock: false, transitionPending: false,
    refresh: vi.fn().mockResolvedValue(undefined),
  });
});

afterEach(() => {
  cleanup();
  localStorage.clear();
  vi.useRealTimers();
  setLocale("en");
});

const by = (part: string) => screen.getByTestId("backup-restore-" + part);
const trigger = () => screen.getByTestId("backup-history-restore");
const type = (field: string, value: string) => fireEvent.change(by(field), { target: { value } });
async function review() {
  const opener = trigger();
  opener.focus();
  fireEvent.click(opener);
  await screen.findByTestId("backup-restore-files");
  return opener;
}
function fill() {
  type("name", "legacy.taobak");
  type("vault-password", "current");
}

it("verifies a legacy-only archive once, clears secrets, and returns focus without a restart", async () => {
  const pending = deferred<unknown>();
  mocks.stage.mockReturnValueOnce(pending.promise);
  render(<BackupSettingsPanel />);
  const opener = await review();
  const dialog = by("dialog");
  expect(dialog).toHaveAccessibleName("Verify legacy backup");
  expect(by("vault-password")).toHaveAttribute("placeholder", "Current Vault master password");
  expect(within(dialog).getByText("1 file", { selector: "dd" })).toBeVisible();
  expect(within(dialog).queryByText("1 files")).toBeNull();
  expect(by("cancel")).toHaveFocus();
  expect(by("confirm")).toHaveTextContent("Verify backup");
  expect(by("confirm")).toHaveAttribute("data-primary", "true");
  expect(by("confirm")).not.toHaveAttribute("data-danger");
  expect(by("confirm")).toHaveAccessibleDescription(/Legacy Browser data/);
  expect(dialog).not.toHaveTextContent(/overwrite|restore the other files|restart/i);
  expect(by("confirm")).toBeDisabled();
  type("name", "wrong.taobak");
  expect(by("confirm")).toBeDisabled();
  type("name", "legacy.taobak");
  fireEvent.click(by("confirm"));
  expect(by("vault-password")).toHaveFocus();
  expect(mocks.stage).not.toHaveBeenCalled();
  type("vault-password", "current");
  act(() => setLocale("zh-CN"));
  expect(by("confirm")).toHaveTextContent("验证备份");
  expect(by("confirm")).toHaveAccessibleDescription(/旧版浏览器/);
  expect(by("vault-password")).toHaveAttribute("placeholder", "当前保险箱主密码");
  expect(within(dialog).getByText("1 个文件", { selector: "dd" })).toBeVisible();
  expect(by("name")).toHaveValue("legacy.taobak");
  act(() => setLocale("en"));
  vi.useFakeTimers();
  fireEvent.click(by("confirm"));
  fireEvent.click(by("confirm"));
  expect(mocks.stage).toHaveBeenCalledExactlyOnceWith({
    path: "/backups/legacy.taobak", password: null, vaultPassword: "current", reviewId,
  });
  expect(by("confirm")).toHaveAttribute("aria-busy", "true");
  expect(by("confirm")).toHaveTextContent("Verify backup");
  expect(by("cancel")).toBeDisabled();
  expect(by("name")).toBeDisabled();
  expect(by("vault-password")).toBeDisabled();
  fireEvent.keyDown(dialog, { key: "Escape" });
  expect(dialog).toHaveAttribute("open");
  await act(async () => pending.resolve(receipt(only, false)));
  expect(within(dialog).getByRole("status")).toHaveTextContent("No files changed");
  expect(dialog).not.toHaveTextContent("raw transport");
  expect(by("files")).toHaveTextContent(portable);
  expect(screen.queryByTestId("backup-restore-confirm")).toBeNull();
  expect(screen.queryByTestId("backup-restore-name")).toBeNull();
  expect(screen.queryByTestId("backup-restore-vault-password")).toBeNull();
  expect(screen.queryByTestId("backup-restore-staged")).toBeNull();
  expect(by("cancel")).toHaveFocus();
  expect(by("cancel")).toHaveAccessibleName("Close");
  act(() => setLocale("zh-CN"));
  expect(dialog).toHaveTextContent("未更改任何文件");
  expect(by("cancel")).toHaveFocus();
  await act(async () => vi.advanceTimersByTimeAsync(5000));
  expect(mocks.relaunch).not.toHaveBeenCalled();
  fireEvent.keyDown(by("cancel"), { key: "Escape" });
  expect(opener).toHaveFocus();
  expect(dialog).not.toBeInTheDocument();
});

it("reinspects the actual preview history after same-name replacement and leaves no pending backup", async () => {
  const key = "taomni.stub.backup.archives.v1";
  const staged = "taomni.stub.backup.staged.v1";
  const path = "/preview/backups/browser-mixed.taobak";
  const seed = (value: BackupManifest) => localStorage.setItem(key, JSON.stringify({
    [path]: { manifest: value, encrypted: false },
  }));
  seed(mixed);
  useVaultStore.setState({ state: "empty" });
  const fallback = mocks.invoke.getMockImplementation()!;
  mocks.invoke.mockImplementation(async (cmd, args) => {
    if (["backup_inspect", "backup_stage_restore", "backup_list_history"].includes(cmd)) {
      return backupRestoreStub(cmd, args ?? {});
    }
    return fallback(cmd, args);
  });
  render(<BackupSettingsPanel />);
  await screen.findByText("browser-mixed.taobak");
  const opener = await review();
  expect(by("confirm")).toHaveAccessibleDescription(/restore the other files/i);
  type("name", "browser-mixed.taobak");
  seed(only);
  fireEvent.click(by("confirm"));
  expect(await screen.findByTestId("backup-restore-error")).toHaveTextContent(/backup changed/i);
  expect(by("cancel")).toHaveFocus();
  expect(by("confirm")).toBeDisabled();
  expect(localStorage.getItem(staged)).toBeNull();
  fireEvent.keyDown(by("cancel"), { key: "Escape" });
  expect(opener).toHaveFocus();
  await review();
  expect(by("name")).toHaveValue("");
  expect(by("confirm")).toHaveTextContent("Verify backup");
  type("name", "browser-mixed.taobak");
  fireEvent.keyDown(by("name"), { key: "Enter" });
  await screen.findByText(/No files changed/);
  expect(within(by("dialog")).getByRole("status")).toHaveAttribute("data-result", "verified");
  expect(within(by("dialog")).getAllByRole("button")).toEqual([by("cancel")]);
  expect(by("cancel")).toHaveFocus();
  fireEvent.keyDown(by("cancel"), { key: "Tab" });
  expect(by("cancel")).toHaveFocus();
  fireEvent.keyDown(by("cancel"), { key: "Escape" });
  expect(opener).toHaveFocus();
  expect(localStorage.getItem(staged)).toBeNull();
  expect(mocks.relaunch).not.toHaveBeenCalled();
  expect(mocks.invoke.mock.calls.filter(([cmd]) => cmd === "backup_stage_restore")).toHaveLength(2);
});

it("does not apply a delayed system selection over another active review", async () => {
  const picker = deferred<string>();
  mocks.choose.mockReturnValue(picker.promise);
  render(<BackupSettingsPanel />);
  fireEvent.click(screen.getByRole("button", { name: /select backup file/i }));
  await review();
  fill();
  await act(async () => picker.resolve("/other/legacy.taobak"));
  expect(mocks.inspect).toHaveBeenCalledTimes(1);
  expect(by("name")).toHaveValue("legacy.taobak");
  expect(by("vault-password")).toHaveValue("current");
});

it.each([
  ["unexpected restart for legacy-only", only, receipt(only, true)],
  ["missing restart for mixed", mixed, receipt(mixed, false)],
  ["foreign inventory", mixed, receipt(manifest(other), true)],
  ["changed size", only, receipt({ ...only, files: [{ ...only.files[0], sizeBytes: 131 }] }, false)],
  ["absent flag", mixed, { manifest: mixed }],
  ["missing receipt", mixed, null],
] as const)("blocks a conflicting result and never schedules a relaunch for %s", async (_, reviewed, result) => {
  mocks.inspect.mockResolvedValue({ ...reviewed, reviewId });
  mocks.stage.mockResolvedValue(result);
  render(<BackupSettingsPanel />);
  await review();
  fill();
  fireEvent.click(by("confirm"));
  expect(await screen.findByTestId("backup-restore-error")).toHaveTextContent(/could not confirm/i);
  expect(by("cancel")).toHaveFocus();
  expect(by("confirm")).toBeDisabled();
  expect(by("vault-password")).toHaveValue("");
  expect(screen.queryByTestId("backup-restore-staged")).toBeNull();
  expect(by("dialog")).not.toHaveTextContent(/No files changed/i);
  expect(mocks.relaunch).not.toHaveBeenCalled();
});

it("handles an encrypted legacy archive through a separate password review and keyboard verification", async () => {
  const archive = { ...only, encrypted: true };
  mocks.inspect.mockRejectedValueOnce(new Error("BACKUP_PASSWORD_REQUIRED"))
    .mockRejectedValueOnce(new Error("BACKUP_BAD_PASSWORD"))
    .mockResolvedValueOnce({ ...archive, reviewId });
  mocks.stage.mockResolvedValueOnce(receipt(archive, false));
  render(<BackupSettingsPanel />);
  fireEvent.click(trigger());
  await screen.findByTestId("backup-restore-password");
  expect(by("unlock")).toBeDisabled();
  expect(by("password")).toHaveFocus();
  expect(fireEvent.keyDown(by("password"), { key: "Enter", keyCode: 229 })).toBe(false);
  type("password", "bad");
  fireEvent.click(by("unlock"));
  const invalid = await screen.findByTestId("backup-restore-error");
  expect(invalid).toHaveAttribute("role", "alert");
  expect(by("password")).toHaveFocus();
  expect(by("password")).toHaveValue("");
  type("password", "  archive password  ");
  fireEvent.click(by("unlock"));
  await screen.findByTestId("backup-restore-name");
  expect(mocks.inspect).toHaveBeenLastCalledWith({
    path: "/backups/legacy.taobak", password: "  archive password  ",
  });
  fill();
  for (const key of [{ key: "Enter", isComposing: true }, { key: "Enter", keyCode: 229 }]) {
    fireEvent.keyDown(by("vault-password"), key);
  }
  fireEvent.keyDown(by("vault-password"), { key: "Escape", isComposing: true });
  expect(by("dialog")).toHaveAttribute("open");
  expect(mocks.stage).not.toHaveBeenCalled();
  fireEvent.keyDown(by("vault-password"), { key: "Enter" });
  await screen.findByText(/No files changed/);
  expect(mocks.stage).toHaveBeenCalledExactlyOnceWith({
    path: "/backups/legacy.taobak", password: "  archive password  ", vaultPassword: "current", reviewId,
  });
  expect(screen.queryByTestId("backup-restore-password")).toBeNull();
  expect(mocks.relaunch).not.toHaveBeenCalled();
});

it("requires explicit danger confirmation for mixed archives and matches the full original inventory", async () => {
  const provenance = { snapshotId: "sample", deviceId: "local", deviceName: "Office", sourceKind: "taomni", sourceSchemaVersion: 1 };
  mocks.inspect.mockResolvedValue({ ...mixed, provenance, reviewId });
  mocks.stage.mockResolvedValue(receipt({ provenance, ...mixed }, true));
  useVaultStore.setState({ state: "empty" });
  render(<BackupSettingsPanel />);
  await review();
  expect(by("confirm")).toHaveAttribute("data-danger", "true");
  expect(by("confirm")).toHaveAccessibleDescription(/restore the other files/i);
  expect(screen.queryByTestId("backup-restore-vault-password")).toBeNull();
  type("name", "legacy.taobak");
  fireEvent.keyDown(by("name"), { key: "Enter" });
  expect(mocks.stage).not.toHaveBeenCalled();
  vi.useFakeTimers();
  await act(async () => fireEvent.click(by("confirm")));
  expect(mocks.stage).toHaveBeenCalledExactlyOnceWith({
    path: "/backups/legacy.taobak", password: null, vaultPassword: null, reviewId,
  });
  expect(by("files")).toHaveTextContent(portable);
  expect(by("files")).toHaveTextContent(other);
  expect(by("staged")).toHaveTextContent("Staging complete");
  expect(by("cancel")).toBeDisabled();
  fireEvent.keyDown(by("dialog"), { key: "Escape" });
  expect(by("dialog")).toHaveAttribute("open");
  await act(async () => vi.advanceTimersByTimeAsync(1499));
  expect(mocks.relaunch).not.toHaveBeenCalled();
  await act(async () => vi.advanceTimersByTimeAsync(1));
  expect(mocks.relaunch).toHaveBeenCalledOnce();
});

it.each(["unmount", "lock"] as const)("retires an old restart timer on %s", async action => {
  mocks.inspect.mockResolvedValue({ ...mixed, reviewId });
  mocks.stage.mockResolvedValue(receipt(mixed, true));
  const panel = render(<BackupSettingsPanel />);
  await review();
  fill();
  vi.useFakeTimers();
  await act(async () => fireEvent.click(by("confirm")));
  expect(by("staged")).toBeInTheDocument();
  if (action === "unmount") panel.unmount();
  else act(() => useVaultStore.setState({ securityEpoch: 2, state: "locked" }));
  expect(screen.queryByTestId("backup-restore-dialog")).toBeNull();
  await act(async () => vi.advanceTimersByTimeAsync(3000));
  expect(mocks.relaunch).not.toHaveBeenCalled();
});

it.each(["failure", "success"] as const)("ignores a previous panel's late staging %s", async mode => {
  const old = deferred<unknown>();
  mocks.inspect.mockResolvedValueOnce({ ...mixed, reviewId });
  mocks.stage.mockReturnValueOnce(old.promise);
  const first = render(<BackupSettingsPanel />);
  await review();
  fill();
  fireEvent.click(by("confirm"));
  first.unmount();
  render(<BackupSettingsPanel />);
  await review();
  fill();
  expect(by("confirm")).toBeDisabled();
  vi.useFakeTimers();
  await act(async () => {
    if (mode === "failure") old.reject(new Error("BACKUP_REVIEW_CHANGED"));
    else old.resolve(receipt(mixed, true));
  });
  expect(by("confirm")).toBeEnabled();
  expect(by("confirm")).toHaveTextContent("Verify backup");
  expect(by("name")).toHaveValue("legacy.taobak");
  expect(by("vault-password")).toHaveValue("current");
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.queryByTestId("backup-restore-staged")).toBeNull();
  await act(async () => vi.advanceTimersByTimeAsync(3000));
  expect(mocks.relaunch).not.toHaveBeenCalled();
});

it.each([
  ["missing entry", [null]],
  ["invalid digest", [{ ...only.files[0], sha256: "short" }]],
  ["missing length", [{ path: portable, sha256: only.files[0].sha256 }]],
  ["duplicate legacy payload", [...only.files, ...only.files]],
  ["differently cased legacy member", manifest(portable.toUpperCase()).files],
  ["mixed legacy alias", manifest(portable, "Browser/portable-v1.json").files],
  ["colliding unrelated members", manifest(portable, other, other.toUpperCase()).files],
  ["unexpected legacy destination", manifest("browser/portable-v2.json").files],
])("offers no verification or restore for an invalid inspection with %s", async (_, files) => {
  mocks.inspect.mockResolvedValue({ ...only, files, reviewId });
  render(<BackupSettingsPanel />);
  fireEvent.click(trigger());
  expect(await screen.findByTestId("backup-restore-error")).toHaveTextContent(/verify the archive/i);
  expect(by("cancel")).toHaveFocus();
  expect(screen.queryByTestId("backup-restore-confirm")).toBeNull();
  expect(screen.queryByTestId("backup-restore-password")).toBeNull();
  expect(mocks.stage).not.toHaveBeenCalled();
});

it("does not let an earlier unlock publish a result into a new same-path review", async () => {
  const pending = deferred<unknown>();
  mocks.inspect.mockReturnValueOnce(pending.promise);
  render(<BackupSettingsPanel />);
  fireEvent.click(trigger());
  expect(by("dialog")).toHaveAttribute("open");
  act(() => useVaultStore.setState({ state: "locked", securityEpoch: 2 }));
  expect(screen.queryByTestId("backup-restore-dialog")).toBeNull();
  act(() => useVaultStore.setState({ state: "unlocked", securityEpoch: 3 }));
  await review();
  fill();
  await act(async () => pending.resolve({ ...mixed, reviewId: "5".repeat(64) }));
  expect(by("confirm")).toHaveTextContent("Verify backup");
  expect(by("files")).not.toHaveTextContent(other);
  fireEvent.click(by("confirm"));
  await screen.findByText(/No files changed/);
  expect(mocks.stage.mock.calls[0][0].reviewId).toBe(reviewId);
});

it("can retry failed verification without displaying a secret or staging a restore", async () => {
  mocks.stage.mockRejectedValueOnce(new Error("temporary detail containing a-secret-password"));
  render(<BackupSettingsPanel />);
  await review();
  type("name", "legacy.taobak");
  type("vault-password", "a-secret-password");
  fireEvent.click(by("confirm"));
  expect(await screen.findByTestId("backup-restore-error")).toHaveTextContent(/verify the archive/i);
  expect(screen.getAllByRole("alert")).toHaveLength(1);
  expect(screen.queryByText(/a-secret-password/)).toBeNull();
  expect(by("vault-password")).toHaveValue("");
  type("vault-password", "current");
  fireEvent.click(by("confirm"));
  await waitFor(() => expect(by("dialog")).toHaveTextContent("No files changed"));
  expect(mocks.stage).toHaveBeenCalledTimes(2);
  expect(mocks.relaunch).not.toHaveBeenCalled();
});
