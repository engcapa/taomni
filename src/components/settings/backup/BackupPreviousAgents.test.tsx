import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { backupRestoreStub } from "../../../stubs/backupRestoreStub";
import { saveStubVault } from "../../../stubs/commands/vault";
import { BackupPreviousAgents } from "./BackupPreviousAgents";

const controls = vi.hoisted(() => ({ invoke: vi.fn(), label: vi.fn(), platform: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: controls.invoke }));
vi.mock("../../../lib/windowLabel", () => ({ currentWindowLabel: controls.label }));
vi.mock("../../../lib/runtime", async (original) => ({
  ...await original<typeof import("../../../lib/runtime")>(), getAppPlatform: controls.platform, isTauriRuntime: () => true,
}));
const original = window.location.href;
const locale = getLocale();
const inspect = () => screen.getByTestId("backup-previous-inspect");
const selection = () => screen.getByTestId("backup-previous-choice");
const command = () => screen.queryByTestId("backup-previous-command");
const choose = (position: number) => {
  const item = within(selection()).getAllByRole("option")[position] as HTMLOptionElement;
  fireEvent.change(selection(), { target: { value: item.value } });
  return item.value;
};
const open = async () => {
  fireEvent.click(inspect());
  await screen.findByTestId("backup-previous-choice");
};
beforeEach(() => {
  window.history.replaceState(null, "", "/?agentRestoreFixture=previous");
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  saveStubVault({ state: "unlocked", entries: [] });
  setLocale("en");
  controls.invoke.mockReset().mockImplementation(async (cmd: string, args: Record<string, unknown>) => backupRestoreStub(cmd, args));
  controls.label.mockReturnValue("main");
  controls.platform.mockReturnValue("windows");
});
afterEach(() => {
  cleanup();
  window.history.replaceState(null, "", original);
  localStorage.clear();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
});

it("lists only on request and previews one fixed Windows CLI target, with no approval action", async () => {
  render(<BackupPreviousAgents />);
  expect(controls.invoke).not.toHaveBeenCalled();
  await open();
  expect(screen.getByTestId("backup-previous-summary")).toHaveTextContent("Available copies 12 · Empty folders 2 · Unverified entries 1");
  expect(within(selection()).getAllByRole("option")).toHaveLength(11);
  expect(command()).toBeNull();
  const id = choose(1);
  expect(command()).toHaveTextContent('profile-privacy --agent-previous ' + id + ' --profile-dir "<data-directory>" --json');
  expect(command()).not.toHaveTextContent("--confirm-review");
  expect(screen.getByTestId("backup-previous-outer")).toHaveTextContent("numbered rollback files stay unchanged");
  expect(screen.getByTestId("backup-previous-guide")).toHaveTextContent("Files that require protection · orchestration.db-wal");
  expect(within(screen.getByTestId("backup-previous-detail")).queryByRole("button")).toBeNull();
  choose(2);
  expect(command()).toBeNull();
  expect(screen.getByTestId("backup-previous-detail")).toHaveTextContent("meet current privacy checks");
  expect(screen.queryByTestId("backup-previous-outer")).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(screen.getByTestId("backup-previous-detail")).toHaveTextContent("历史访问情况和文件内容仍需独立核实");
  expect(controls.invoke).toHaveBeenCalledTimes(1);
});

it("clears old targets on paging, refresh and dismissal and restores keyboard focus", async () => {
  render(<BackupPreviousAgents />);
  await open();
  const first = choose(1);
  fireEvent.click(screen.getByTestId("backup-previous-next"));
  expect(selection()).toHaveFocus();
  expect(selection()).toHaveValue("");
  expect(command()).toBeNull();
  expect(screen.getByTestId("backup-previous-page")).toHaveTextContent("Copies 11–12 of 12");
  expect(screen.getByTestId("backup-previous-next")).toBeDisabled();
  expect(within(selection()).getAllByRole("option")).toHaveLength(3);
  const id = choose(1);
  expect(command()).toHaveTextContent(id);
  expect(command()).not.toHaveTextContent(first);
  expect(screen.getByTestId("backup-previous-guide")).not.toHaveTextContent("Files that require protection");
  await open();
  expect(selection()).toHaveValue("");
  expect(command()).toBeNull();
  fireEvent.click(screen.getByTestId("backup-previous-clear"));
  expect(screen.queryByTestId("backup-previous-summary")).toBeNull();
  expect(inspect()).toHaveFocus();
});

it("cancels the matching inspection only and ignores a stale reply after refresh", async () => {
  let finish!: (reply: unknown) => void;
  controls.invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  render(<BackupPreviousAgents />);
  fireEvent.click(inspect());
  expect(inspect()).toBeDisabled();
  expect(inspect()).toHaveAttribute("aria-busy", "true");
  const initial = controls.invoke.mock.calls[0][1];
  fireEvent.click(screen.getByTestId("backup-previous-clear"));
  expect(controls.invoke).toHaveBeenNthCalledWith(2, "backup_inspect", {
    path: "", agentPrevious: { requestId: initial.agentPrevious.requestId, cancel: true },
  });
  expect(inspect()).toHaveFocus();
  await open();
  const id = choose(1);
  await act(async () => finish(backupRestoreStub("backup_inspect", initial)));
  expect(command()).toHaveTextContent(id);
  expect(controls.invoke).toHaveBeenCalledTimes(3);
});

it("does not expose a target outside the Windows main window or across a Vault transition", async () => {
  controls.label.mockReturnValue("settings-other");
  const view = render(<BackupPreviousAgents />);
  expect(screen.queryByTestId("backup-previous-panel")).toBeNull();
  controls.label.mockReturnValue("main");
  controls.platform.mockReturnValue("linux");
  view.rerender(<BackupPreviousAgents />);
  expect(screen.queryByTestId("backup-previous-panel")).toBeNull();
  controls.platform.mockReturnValue("windows");
  view.rerender(<BackupPreviousAgents />);
  await open();
  choose(1);
  act(() => vault.setState({ transitionPending: true }));
  expect(command()).toBeNull();
  act(() => vault.setState({ transitionPending: false, state: "locked" }));
  expect(screen.queryByTestId("backup-previous-panel")).toBeNull();
  act(() => vault.setState({ state: "unlocked", securityEpoch: 2 }));
  expect(inspect()).toBeEnabled();
  expect(command()).toBeNull();
  expect(controls.invoke).toHaveBeenCalledTimes(1);
});

it("keeps backend diagnostics private and rejects a restore ticket in a history reply", async () => {
  controls.invoke.mockRejectedValueOnce("private profile path").mockResolvedValueOnce({ agentRestoreReview: "a".repeat(32) });
  render(<BackupPreviousAgents />);
  fireEvent.click(inspect());
  expect(await screen.findByTestId("backup-previous-failed")).not.toHaveTextContent("private profile path");
  fireEvent.click(inspect());
  expect(await screen.findByTestId("backup-previous-failed")).toHaveTextContent("Keep any restore journal in place");
  expect(command()).toBeNull();
  await open();
  expect(screen.queryByTestId("backup-previous-failed")).toBeNull();
  expect(controls.invoke.mock.calls.every(([name]) => name === "backup_inspect")).toBe(true);
});

it("discards an outstanding read on unmount and reports no historical data without inventing a copy", async () => {
  window.history.replaceState(null, "", "/");
  const view = render(<BackupPreviousAgents />);
  fireEvent.click(inspect());
  expect(await screen.findByTestId("backup-previous-summary")).toHaveTextContent("Available copies 0");
  expect(screen.queryByTestId("backup-previous-choice")).toBeNull();
  expect(command()).toBeNull();
  controls.invoke.mockImplementationOnce(() => new Promise(() => {}));
  fireEvent.click(inspect());
  expect(inspect()).toBeDisabled();
  const originalRequest = controls.invoke.mock.calls.at(-1)![1].agentPrevious;
  view.unmount();
  expect(controls.invoke).toHaveBeenLastCalledWith("backup_inspect", {
    path: "", agentPrevious: { requestId: originalRequest.requestId, cancel: true },
  });
});

it("refuses mixed restore requests and keeps the ordinary history and pending archive unchanged", () => {
  const history = { path: "", agentPrevious: { requestId: crypto.randomUUID(), cancel: false } };
  for (const extra of [{ path: "other" }, { password: "secret" }, { withdrawAgentReview: "a".repeat(32) }]) {
    expect(() => backupRestoreStub("backup_inspect", { ...history, ...extra })).toThrow();
  }
  expect(() => backupRestoreStub("backup_stage_restore", history)).toThrow();
  saveStubVault({ state: "locked", entries: [] });
  expect(() => backupRestoreStub("backup_inspect", history)).toThrow();
  expect(localStorage.getItem("taomni.stub.backup.staged.v1")).toBeNull();
});

it.each(["previous", "parents"])("cancels only the interrupted %s lookup even after immediate unlock", async (mode) => {
  let finish!: (reply: unknown) => void;
  controls.invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  render(<BackupPreviousAgents />);
  fireEvent.click(mode === "parents" ? screen.getByTestId("backup-parent-inspect") : inspect());
  const old = controls.invoke.mock.calls[0][1];
  act(() => {
    vault.setState({ requiresUnlock: true });
    vault.setState({ requiresUnlock: false });
  });
  expect(controls.invoke).toHaveBeenNthCalledWith(2, "backup_inspect", {
    path: "", agentPrevious: { ...old.agentPrevious, cancel: true },
  });
  expect(inspect()).toBeEnabled();
  await open();
  const id = choose(1);
  await act(async () => { finish(mode === "parents" ? {} : backupRestoreStub("backup_inspect", old)); });
  expect(command()).toHaveTextContent(id);
  expect(screen.queryByTestId("backup-parent-failed")).toBeNull();
  expect(controls.invoke).toHaveBeenCalledTimes(3);
});

it("clears private copy names on hide and never restores the old selection automatically", async () => {
  render(<BackupPreviousAgents />);
  await open();
  const id = choose(1);
  const hidden = vi.spyOn(document, "hidden", "get");
  try {
    act(() => {
      hidden.mockReturnValue(true);
      document.dispatchEvent(new Event("visibilitychange"));
    });
    expect(screen.queryByTestId("backup-previous-panel")).toBeNull();
    act(() => {
      hidden.mockReturnValue(false);
      document.dispatchEvent(new Event("visibilitychange"));
    });
    expect(inspect()).toBeEnabled();
    expect(document.body.textContent).not.toContain(id);
    expect(controls.invoke).toHaveBeenCalledOnce();
    await open();
    expect(selection()).toHaveValue("");
  } finally {
    hidden.mockRestore();
  }
});

it("keeps the current inspection across unrelated Vault updates", async () => {
  render(<BackupPreviousAgents />);
  await open();
  const id = choose(1);
  act(() => vault.setState({ entries: [] }));
  expect(command()).toHaveTextContent(id);
  expect(controls.invoke).toHaveBeenCalledOnce();
});
