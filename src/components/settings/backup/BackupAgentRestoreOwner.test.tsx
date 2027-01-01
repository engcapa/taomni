import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useBackupStore } from "../../../stores/backupStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { backupHarness, deferred } from "../../../test/backupHarness";
import { BackupSettingsPanel } from "../BackupSettingsPanel";

const controls = vi.hoisted(() => ({
  invoke: vi.fn(), listen: vi.fn(), choose: vi.fn(), relaunch: vi.fn(), inspect: vi.fn(), stage: vi.fn(), label: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: controls.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: controls.listen }));
vi.mock("@tauri-apps/plugin-shell", () => ({ open: vi.fn() }));
vi.mock("../../../lib/windowLabel", () => ({ currentWindowLabel: controls.label }));
vi.mock("../../../lib/ipc", () => ({
  selectFilePath: controls.choose, selectSaveDirectory: vi.fn(), selectSaveFilePath: vi.fn(),
}));
vi.mock("../../../lib/updateService", () => ({ relaunchApp: controls.relaunch }));

const locale = getLocale();
const initialVault = vault.getState();
const manifest = {
  formatVersion: 1, appName: "Taomni", appVersion: "0.6.13", createdAt: 1788500000000, backupScope: "core", encrypted: false,
  files: [{ path: "databases/orchestration.db", sizeBytes: 4096, sha256: "a".repeat(64) }],
};
const preview = { ...manifest, reviewId: "1".repeat(64), agentRestoreReview: "b".repeat(32),
  agentStagingRecovery: { id: "c".repeat(32), files: 1, bytes: "4096" } };
const receipt = { manifest, restartRequired: true, message: "staged" };
const path = "/backups/legacy.taobak";
const by = (part: string) => screen.getByTestId("backup-restore-" + part);
const consent = "backup-agent-resume-consent";
const history = () => fireEvent.click(screen.getByTestId("backup-history-restore"));
const releases = () => controls.invoke.mock.calls.flatMap(([cmd, args]) =>
  cmd === "backup_inspect" && args.withdrawAgentReview ? [args] : []);
const firstRelease = { path, password: null, withdrawAgentReview: preview.agentRestoreReview };

beforeEach(() => {
  vi.resetAllMocks();
  setLocale("en");
  const harness = backupHarness();
  controls.label.mockReturnValue("main");
  controls.inspect.mockResolvedValue(preview);
  controls.stage.mockResolvedValue(receipt);
  controls.invoke.mockImplementation((cmd, args) => {
    if (cmd === "backup_inspect") return args.withdrawAgentReview ? Promise.resolve(null) : controls.inspect(args);
    if (cmd === "backup_stage_restore") return controls.stage(args);
    return harness.invoke(cmd, args);
  });
  controls.listen.mockResolvedValue(vi.fn());
  useBackupStore.setState({ history: harness.history, defaultBackupDir: "/backups", error: null, restoring: false });
  vault.setState({ state: "unlocked", transitionPending: false, requiresUnlock: false, securityEpoch: 5,
    refresh: vi.fn().mockResolvedValue(undefined) });
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vault.setState(initialVault, true);
  setLocale(locale);
});

function brieflyHide() {
  const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
  try {
    document.dispatchEvent(new Event("visibilitychange"));
  } finally {
    hidden.mockRestore();
    document.dispatchEvent(new Event("visibilitychange"));
  }
}

async function approve() {
  render(<BackupSettingsPanel />);
  history();
  fireEvent.click(await screen.findByTestId(consent));
  fireEvent.change(by("name"), { target: { value: "legacy.taobak" } });
  fireEvent.change(by("vault-password"), { target: { value: "current" } });
  expect(by("confirm")).toBeEnabled();
}

function checkRetired() {
  expect(by("cancel")).toHaveFocus();
  for (const target of [consent, "backup-restore-files", "backup-restore-name", "backup-restore-vault-password",
    "backup-restore-confirm", "backup-restore-staged"]) expect(screen.queryByTestId(target)).toBeNull();
  expect(controls.relaunch).not.toHaveBeenCalled();
}

it.each(["hide", "vault", "window"])("withdraws a delayed Agent inspection after %s interruption", async reason => {
  const late = deferred<unknown>();
  controls.inspect.mockReturnValueOnce(late.promise);
  render(<BackupSettingsPanel />);
  history();
  act(() => {
    if (reason === "hide") brieflyHide();
    if (reason === "window") controls.label.mockReturnValue("reader");
    if (reason === "vault") {
      vault.setState({ transitionPending: true });
      vault.setState({ transitionPending: false });
    }
  });
  await act(async () => late.resolve(preview));
  expect(by("error")).toHaveTextContent(/review changed|main desktop window/i);
  checkRetired();
  expect(releases()).toEqual([firstRelease]);
  expect(controls.stage).not.toHaveBeenCalled();
});

it("retires an approved review on hiding and requires fresh consent on the same path", async () => {
  await approve();
  act(brieflyHide);
  expect(by("error")).toHaveTextContent("review changed");
  checkRetired();
  expect(releases()).toEqual([firstRelease]);
  fireEvent.click(by("cancel"));
  controls.inspect.mockResolvedValueOnce({ ...preview, agentRestoreReview: "d".repeat(32) });
  history();
  expect(await screen.findByTestId(consent)).not.toBeChecked();
  expect(by("name")).toHaveValue("");
  expect(by("vault-password")).toHaveValue("");
  expect(by("confirm")).toBeDisabled();
  expect(releases()).toEqual([firstRelease]);
});

it.each(["submitting", "staged"])("stops automatic restart after brief hiding while %s", async when => {
  const result = deferred<unknown>();
  controls.stage.mockReturnValueOnce(result.promise);
  await approve();
  vi.useFakeTimers();
  fireEvent.click(by("confirm"));
  if (when === "staged") {
    await act(async () => result.resolve(receipt));
    expect(by("staged")).toBeVisible();
  }
  act(brieflyHide);
  if (when === "submitting") await act(async () => result.resolve(receipt));
  await act(async () => vi.advanceTimersByTimeAsync(1500));
  expect(by("error")).toHaveTextContent("Automatic restart was stopped");
  expect(by("error")).toHaveTextContent(when === "staged" ? "Staging completed" : "Staging may have finished");
  expect(by("error")).toHaveTextContent("Do not submit the archive again");
  expect(by("cancel")).toHaveAccessibleName("Close");
  expect(by("cancel")).toHaveAccessibleDescription(/Do not submit the archive again/);
  checkRetired();
  expect(controls.stage).toHaveBeenCalledTimes(1);
});

it.each(["VAULT_BAD_PASSWORD with unknown outcome", "missing VAULT_PASSWORD_REQUIRED receipt", "connection lost"])(
  "treats an unrecognized staging failure as unconfirmed (%s)", async reason => {
    controls.stage.mockRejectedValueOnce(new Error(reason));
    await approve();
    fireEvent.click(by("confirm"));
    const error = await screen.findByTestId("backup-restore-error");
    expect(error).toHaveTextContent("Staging may have finished");
    expect(error).not.toHaveTextContent(reason);
    expect(by("cancel")).toHaveAccessibleName("Close");
    checkRetired();
    expect(controls.stage).toHaveBeenCalledTimes(1);
  },
);

it("does not coerce an unexpected failure payload to a password code", async () => {
  controls.stage.mockRejectedValueOnce(["VAULT_BAD_PASSWORD"]);
  await approve();
  fireEvent.click(by("confirm"));
  expect(await screen.findByTestId("backup-restore-error")).toHaveTextContent("Staging may have finished");
  checkRetired();
});

it("keeps the exact preflight password refusal retryable and distinguishes an issued restart", async () => {
  const handoff = deferred<void>();
  controls.stage.mockRejectedValueOnce("VAULT_BAD_PASSWORD");
  controls.relaunch.mockImplementationOnce(guard => {
    expect(guard("dispatch")).toBe(true);
    return handoff.promise;
  });
  await approve();
  fireEvent.click(by("confirm"));
  expect(await screen.findByTestId("backup-restore-error")).toHaveTextContent("Incorrect vault master password");
  expect(by("vault-password")).toHaveValue("");
  expect(screen.getByTestId(consent)).toBeChecked();
  expect(releases()).toHaveLength(0);
  fireEvent.change(by("vault-password"), { target: { value: "corrected" } });
  vi.useFakeTimers();
  await act(async () => fireEvent.click(by("confirm")));
  await act(async () => vi.advanceTimersByTimeAsync(1500));
  expect(controls.relaunch).toHaveBeenCalledTimes(1);
  act(brieflyHide);
  await act(async () => handoff.reject(new Error("late private error")));
  expect(by("error")).toHaveTextContent("A restart was requested");
  expect(by("error")).not.toHaveTextContent("stopped");
  expect(screen.queryByRole("button", { name: "Restart now" })).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(by("error")).toHaveTextContent("请勿再次提交归档");
  expect(controls.stage).toHaveBeenCalledTimes(2);
  expect(releases()).toHaveLength(0);
});

it("checks the original main window again when the automatic restart timer fires", async () => {
  await approve();
  vi.useFakeTimers();
  await act(async () => fireEvent.click(by("confirm")));
  expect(by("staged")).toBeVisible();
  controls.label.mockReturnValue("detached");
  await act(async () => vi.advanceTimersByTimeAsync(1500));
  expect(by("error")).toHaveTextContent("Staging completed");
  checkRetired();
});

it("clears Windows staging instructions when the originating window is hidden", async () => {
  controls.inspect.mockRejectedValueOnce("AGENT_STAGING_PRIVACY_REVIEW_REQUIRED");
  render(<BackupSettingsPanel />);
  history();
  expect(await screen.findByTestId("backup-agent-staging-help")).toBeVisible();
  act(brieflyHide);
  expect(screen.queryByTestId("backup-agent-staging-help")).toBeNull();
  expect(by("error")).toHaveTextContent("review changed");
  checkRetired();
});

it("preserves a system picker that hides before selection and allows cancel without inspection", async () => {
  const pick = deferred<string>();
  controls.choose.mockResolvedValueOnce(null).mockReturnValueOnce(pick.promise);
  render(<BackupSettingsPanel />);
  const button = screen.getByRole("button", { name: /select backup file/i });
  await act(async () => fireEvent.click(button));
  expect(controls.inspect).not.toHaveBeenCalled();
  fireEvent.click(button);
  act(brieflyHide);
  await act(async () => pick.resolve(path));
  expect(await screen.findByTestId(consent)).not.toBeChecked();
  expect(controls.inspect).toHaveBeenCalledExactlyOnceWith({ path, password: null });
  expect(releases()).toHaveLength(0);
});

it("starts one inspection only after the picker returns to a visible window", async () => {
  const pick = deferred<string>();
  controls.choose.mockReturnValueOnce(pick.promise);
  render(<BackupSettingsPanel />);
  fireEvent.click(screen.getByRole("button", { name: /select backup file/i }));
  const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
  try {
    act(() => { document.dispatchEvent(new Event("visibilitychange")); });
    await act(async () => pick.resolve(path));
    expect(controls.inspect).not.toHaveBeenCalled();
  } finally {
    hidden.mockRestore();
    act(() => { document.dispatchEvent(new Event("visibilitychange")); });
  }
  expect(await screen.findByTestId(consent)).not.toBeChecked();
  expect(controls.inspect).toHaveBeenCalledExactlyOnceWith({ path, password: null });
});

it("preserves ordinary inspection and confirmation across a visibility change", async () => {
  const ordinary = { ...manifest, files: [{ ...manifest.files[0], path: "configs/tunnels.json" }] };
  const late = deferred<unknown>();
  controls.inspect.mockReturnValueOnce(late.promise);
  controls.stage.mockResolvedValueOnce({ ...receipt, manifest: ordinary });
  render(<BackupSettingsPanel />);
  history();
  act(brieflyHide);
  await act(async () => late.resolve({ ...ordinary, reviewId: preview.reviewId }));
  fireEvent.change(by("name"), { target: { value: "legacy.taobak" } });
  fireEvent.change(by("vault-password"), { target: { value: "current" } });
  act(brieflyHide);
  vi.useFakeTimers();
  await act(async () => fireEvent.click(by("confirm")));
  expect(by("staged")).toBeVisible();
  await act(async () => vi.advanceTimersByTimeAsync(1500));
  expect(controls.relaunch).toHaveBeenCalledTimes(1);
  expect(releases()).toHaveLength(0);
});
