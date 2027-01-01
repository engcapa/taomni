import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { relaunchApp } from "../../../lib/updateService";
import { useBackupStore } from "../../../stores/backupStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { deferred } from "../../../test/backupHarness";
import { BackupRestoreDialog } from "./BackupRestoreDialog";
import { useBackupRestore } from "./useBackupRestore";

// Exercise the real relaunch service and document approval transaction. Only
// mock the desktop boundary and the user's decision about open documents.
const api = vi.hoisted(() => ({
  invoke: vi.fn(), picker: vi.fn(), review: vi.fn(), label: vi.fn(), restart: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: api.invoke }));
vi.mock("../../../lib/ipc", () => ({ selectFilePath: api.picker }));
vi.mock("../../../lib/openFile/documentExit", () => ({ prepareDocumentExitApproval: api.review }));
vi.mock("../../../lib/runtime", () => ({ getAppPlatform: () => "windows", isTauriRuntime: () => true }));
vi.mock("../../../lib/windowLabel", () => ({ currentWindowLabel: api.label }));

const path = "C:\\backups\\history.taobak";
const manifest = {
  formatVersion: 1, appName: "Taomni", appVersion: "0.6.13", createdAt: 1788500000000, backupScope: "core", encrypted: false,
  files: [{ path: "databases/orchestration.db", sizeBytes: 4096, sha256: "a".repeat(64) }],
};
const preview = { ...manifest, reviewId: "d".repeat(64), agentRestoreReview: "b".repeat(32) };
const required = "browser-exit-approval-required";
const locale = getLocale();
const oldVault = vault.getState();
const oldBackup = useBackupStore.getState();
const by = (part: string) => screen.getByTestId("backup-restore-" + part);
const staged = () => api.invoke.mock.calls.filter(([cmd]) => cmd === "backup_stage_restore");
const dispatched = () => api.invoke.mock.calls.filter(([cmd]) => cmd === "restart_app");
const approval = () => ({
  isCurrent: () => true, operationId: () => "reviewed",
  release: vi.fn().mockResolvedValue(undefined), finalize: vi.fn().mockResolvedValue(undefined),
});

function Panel() {
  const { restore, openRestoreModal, handleSelectRestoreFile } = useBackupRestore("C:\\backups");
  return <>
    <button onClick={() => void openRestoreModal(path)}>History</button>
    <button onClick={() => void handleSelectRestoreFile()}>Import</button>
    {restore && <BackupRestoreDialog key={restore.review.id} {...restore} />}
  </>;
}

beforeEach(() => {
  vi.resetAllMocks();
  setLocale("en");
  api.picker.mockResolvedValue(path);
  api.label.mockReturnValue("main");
  api.review.mockResolvedValue(approval());
  api.restart.mockRejectedValueOnce(required).mockResolvedValue(undefined);
  api.invoke.mockImplementation(async (command, args) => {
    if (command === "backup_inspect") return preview;
    if (command === "backup_stage_restore") return { manifest, restartRequired: true, message: "staged" };
    if (command === "restart_app") return api.restart(args);
    throw new Error("Unexpected IPC command");
  });
  useBackupStore.setState({ restoring: false });
  vault.setState({ state: "unlocked", securityEpoch: 1, transitionPending: false, requiresUnlock: false });
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  setLocale(locale);
  useBackupStore.setState(oldBackup, true);
  vault.setState(oldVault, true);
});

async function start(entry = "History") {
  const panel = render(<Panel />);
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: entry })); });
  fireEvent.change(by("name"), { target: { value: "history.taobak" } });
  fireEvent.change(by("vault-password"), { target: { value: "current" } });
  vi.useFakeTimers();
  await act(async () => { fireEvent.click(by("confirm")); });
  expect(by("staged")).toBeVisible();
  expect(staged()).toHaveLength(1);
  expect(dispatched()).toEqual([]);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1500);
    vi.useRealTimers();
    await vi.dynamicImportSettled();
  });
  return panel;
}

function hideBriefly() {
  const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
  try {
    document.dispatchEvent(new Event("visibilitychange"));
  } finally {
    hidden.mockRestore();
    document.dispatchEvent(new Event("visibilitychange"));
  }
}

function closedForRestart(text: string) {
  expect(by("error")).toHaveTextContent(text);
  expect(by("cancel")).toHaveAccessibleName("Close");
  expect(by("cancel")).toHaveAccessibleDescription(/Do not submit the archive again/);
  expect(by("cancel")).toHaveFocus();
  expect(screen.queryByRole("button", { name: "Restart now" })).toBeNull();
  for (const part of ["staged", "files", "confirm", "vault-password", "name"]) {
    expect(screen.queryByTestId("backup-restore-" + part)).toBeNull();
  }
  expect(staged()).toHaveLength(1);
}

it.each(["History", "Import"])("hands off one staged Agent restore from %s to the reviewed restart", async entry => {
  const decision = approval();
  api.review.mockResolvedValueOnce(decision);
  await start(entry);
  expect(api.review).toHaveBeenCalledOnce();
  expect(dispatched()).toEqual([["restart_app"], ["restart_app", { operationId: "reviewed" }]]);
  expect(decision.finalize).toHaveBeenCalledOnce();
  expect(decision.release).toHaveBeenCalledOnce();
  expect(staged()).toHaveLength(1);
});

it.each(["hidden", "relocked", "epoch", "window", "unmounted"])(
  "retires the staged restart when the owner is %s during document approval", async interruption => {
    const response = deferred<ReturnType<typeof approval>>();
    api.review.mockReturnValueOnce(response.promise);
    const panel = await start(interruption === "epoch" ? "Import" : "History");
    expect(dispatched()).toEqual([["restart_app"]]);
    expect(api.review).toHaveBeenCalledOnce();
    act(() => {
      if (interruption === "hidden") hideBriefly();
      if (interruption === "relocked") {
        vault.setState({ transitionPending: true });
        vault.setState({ transitionPending: false });
      }
      if (interruption === "epoch") vault.setState({ securityEpoch: 2 });
      if (interruption === "window") api.label.mockReturnValue("reader");
      if (interruption === "unmounted") panel.unmount();
    });
    const decision = approval();
    await act(async () => response.resolve(decision));
    expect(dispatched()).toEqual([["restart_app"]]);
    expect(decision.finalize).not.toHaveBeenCalled();
    expect(decision.release).toHaveBeenCalledOnce();
    if (interruption !== "unmounted") closedForRestart("Staging completed");
    else expect(screen.queryByTestId("backup-restore-dialog")).toBeNull();
  },
);

it("does not open document approval for a late pre-mutation refusal after owner loss", async () => {
  const pending = deferred<void>();
  api.restart.mockReset().mockReturnValueOnce(pending.promise);
  await start();
  expect(dispatched()).toEqual([["restart_app"]]);
  act(hideBriefly);
  await act(async () => pending.reject(required));
  expect(api.review).not.toHaveBeenCalled();
  expect(dispatched()).toEqual([["restart_app"]]);
  closedForRestart("A restart was requested");
});

it.each(["unknown", "array", "approved", "finalize", "release"])(
  "never repeats a restart after an unconfirmed %s result", async reason => {
    const decision = approval();
    api.review.mockResolvedValueOnce(decision);
    const cancelled = new Error("browser-exit-cancelled");
    if (reason === "unknown") api.restart.mockReset().mockRejectedValueOnce("private path inside failure");
    if (reason === "array") api.restart.mockReset().mockRejectedValueOnce([required]);
    if (reason === "approved") api.restart.mockRejectedValueOnce(cancelled);
    if (reason === "finalize") decision.finalize.mockRejectedValueOnce(cancelled);
    if (reason === "release") decision.release.mockRejectedValueOnce(cancelled);
    await start();
    const reviewed = reason !== "array" && reason !== "unknown";
    expect(dispatched()).toHaveLength(reviewed ? 2 : 1);
    expect(api.review).toHaveBeenCalledTimes(reviewed ? 1 : 0);
    expect(decision.release).toHaveBeenCalledTimes(reviewed ? 1 : 0);
    expect(decision.finalize).toHaveBeenCalledTimes(reason === "finalize" || reason === "release" ? 1 : 0);
    closedForRestart("A restart was requested");
    expect(by("dialog")).not.toHaveTextContent(/private path|browser-exit/);
  },
);

it("retains an explicit restart after document cancellation without resubmitting the archive", async () => {
  api.review.mockResolvedValueOnce(null);
  await start();
  expect(dispatched()).toEqual([["restart_app"]]);
  const retry = screen.getByRole("button", { name: "Restart now" });
  expect(retry).toHaveFocus();
  expect(retry).toHaveAccessibleDescription(/Staging completed/);
  expect(by("dialog")).not.toHaveTextContent("browser-exit-cancelled");
  expect(screen.queryByTestId("backup-restore-confirm")).toBeNull();
  const decision = approval();
  api.restart.mockRejectedValueOnce(required);
  api.review.mockResolvedValueOnce(decision);
  await act(async () => { fireEvent.click(retry); await vi.dynamicImportSettled(); });
  expect(dispatched()).toEqual([["restart_app"], ["restart_app"], ["restart_app", { operationId: "reviewed" }]]);
  expect(api.review).toHaveBeenCalledTimes(2);
  expect(decision.finalize).toHaveBeenCalledOnce();
  expect(decision.release).toHaveBeenCalledOnce();
  expect(staged()).toHaveLength(1);
});

it("withdraws a manual restart on a transient loss of the original Vault", async () => {
  api.review.mockResolvedValueOnce(null);
  await start();
  expect(screen.getByRole("button", { name: "Restart now" })).toHaveFocus();
  act(() => {
    vault.setState({ requiresUnlock: true });
    vault.setState({ requiresUnlock: false });
  });
  closedForRestart("Staging completed");
  expect(dispatched()).toEqual([["restart_app"]]);
});

it("checks the owner before dispatch even after asynchronous imports", async () => {
  let current = true;
  const pending = relaunchApp(() => current);
  current = false;
  await expect(pending).rejects.toThrow("browser-exit-stale");
  expect(dispatched()).toEqual([]);
  expect(api.review).not.toHaveBeenCalled();
});

it("preserves the updater's unguarded approval and restart", async () => {
  const decision = approval();
  api.review.mockResolvedValueOnce(decision);
  await relaunchApp();
  expect(dispatched()).toEqual([["restart_app"], ["restart_app", { operationId: "reviewed" }]]);
  expect(decision.release).toHaveBeenCalledOnce();
  expect(decision.finalize).toHaveBeenCalledOnce();
});
