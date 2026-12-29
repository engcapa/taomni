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
const inspect = () => screen.getByTestId("backup-parent-inspect");
const selection = () => screen.getByTestId("backup-parent-choice");
const command = () => screen.queryByTestId("backup-parent-command");
const choose = (position: number) => {
  const item = within(selection()).getAllByRole("option")[position] as HTMLOptionElement;
  fireEvent.change(selection(), { target: { value: item.value } });
  return item.value;
};
const open = async () => {
  fireEvent.click(inspect());
  await screen.findByTestId("backup-parent-choice");
};
beforeEach(() => {
  window.history.replaceState(null, "", "/?agentRestoreFixture=parents");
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

it("checks one enclosing folder only on request and offers a preview with no approval action", async () => {
  render(<BackupPreviousAgents />);
  expect(controls.invoke).not.toHaveBeenCalled();
  await open();
  expect(controls.invoke).toHaveBeenCalledTimes(1);
  expect(screen.getByTestId("backup-parent-summary")).toHaveTextContent(
    "Eligible folders 12 · Empty copies 1 · Agent copies to protect first 3 · Unverified entries 2",
  );
  expect(screen.getByTestId("backup-parent-prior")).toHaveTextContent("--agent-previous");
  expect(screen.getByTestId("backup-parent-blocked")).toHaveTextContent("Keep empty or unverified copies untouched");
  expect(within(selection()).getAllByRole("option")).toHaveLength(11);
  expect(command()).toBeNull();
  const id = choose(1);
  const guide = screen.getByTestId("backup-parent-guide");
  expect(guide).toHaveTextContent("original Agent rotation");
  expect(guide).toHaveTextContent("--verified-agent-rotation --verified-read-only-history");
  expect(guide).toHaveTextContent("current.changeDirectory");
  expect(command()).toHaveTextContent('--agent-restore-parent ' + id + ' --profile-dir "<data-directory>" --json');
  expect(command()).not.toHaveTextContent("--confirm-review");
  expect(command()).not.toHaveTextContent("--verified");
  const details = screen.getByTestId("backup-parent-detail");
  expect(details).toHaveTextContent("Private numbered rollback files 2 · 1000 bytes in total");
  expect(details).toHaveTextContent("orchestration.db · orchestration.db-wal");
  expect(within(details).queryByRole("button")).toBeNull();
  choose(2);
  expect(command()).toBeNull();
  expect(screen.getByTestId("backup-parent-private")).toHaveTextContent("origin and earlier access");
  act(() => setLocale("zh-CN"));
  expect(screen.getByTestId("backup-parent-private")).toHaveTextContent("目录来源和历史访问情况仍须独立核实");
  choose(1);
  expect(screen.getByTestId("backup-parent-guide")).toHaveTextContent("证据不足时请保留原状");
  expect(controls.invoke).toHaveBeenCalledTimes(1);
});

it("clears the reviewed target on pagination, refresh, switching scope and explicit dismissal", async () => {
  render(<BackupPreviousAgents />);
  await open();
  const first = choose(1);
  fireEvent.click(screen.getByTestId("backup-parent-next"));
  expect(selection()).toHaveFocus();
  expect(selection()).toHaveValue("");
  expect(command()).toBeNull();
  expect(screen.getByTestId("backup-parent-page")).toHaveTextContent("Folders 11–12 of 12");
  expect(screen.getByTestId("backup-parent-next")).toBeDisabled();
  expect(within(selection()).getAllByRole("option")).toHaveLength(3);
  expect(command()).toBeNull();
  const other = choose(1);
  expect(command()).toHaveTextContent(other);
  expect(command()).not.toHaveTextContent(first);
  fireEvent.click(screen.getByTestId("backup-parent-back"));
  expect(selection()).toHaveFocus();
  expect(command()).toBeNull();
  choose(1);
  await open();
  expect(selection()).toHaveValue("");
  expect(command()).toBeNull();
  choose(1);
  fireEvent.click(screen.getByTestId("backup-previous-inspect"));
  expect(await screen.findByTestId("backup-previous-summary")).toHaveTextContent("Available copies 0");
  expect(command()).toBeNull();
  expect(screen.queryByTestId("backup-parent-summary")).toBeNull();
  fireEvent.click(screen.getByTestId("backup-previous-clear"));
  expect(screen.getByTestId("backup-previous-inspect")).toHaveFocus();
  await open();
  fireEvent.click(screen.getByTestId("backup-previous-clear"));
  expect(inspect()).toHaveFocus();
  expect(command()).toBeNull();
});

it("cancels a parent scan while busy without withdrawing an intervening previous-copy inspection", async () => {
  let finish!: (value: unknown) => void;
  controls.invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  render(<BackupPreviousAgents />);
  fireEvent.click(inspect());
  expect(inspect()).toBeDisabled();
  expect(inspect()).toHaveAttribute("aria-busy", "true");
  const prior = screen.getByTestId("backup-previous-inspect");
  expect(prior).toBeDisabled();
  const args = controls.invoke.mock.calls[0][1];
  const requestId = args.agentPrevious.requestId;
  fireEvent.click(screen.getByTestId("backup-previous-clear"));
  expect(controls.invoke).toHaveBeenNthCalledWith(2, "backup_inspect", {
    path: "", agentPrevious: { requestId, lookup: "restoreParents", cancel: true },
  });
  expect(inspect()).toHaveFocus();
  const stale = backupRestoreStub("backup_inspect", args);
  window.history.replaceState(null, "", "/?agentRestoreFixture=previous");
  fireEvent.click(prior);
  await screen.findByTestId("backup-previous-choice");
  await act(async () => finish(stale));
  expect(screen.getByTestId("backup-previous-choice")).toBeEnabled();
  expect(screen.queryByTestId("backup-parent-choice")).toBeNull();
  expect(controls.invoke).toHaveBeenCalledTimes(3);
});

it("requires separate root protection and never interprets an unavailable list as private", async () => {
  window.history.replaceState(null, "", "/?agentRestoreFixture=parent-root");
  render(<BackupPreviousAgents />);
  fireEvent.click(inspect());
  expect(await screen.findByTestId("backup-parent-root")).toHaveTextContent("--agent-safety-copy");
  expect(screen.queryByTestId("backup-parent-summary")).toBeNull();
  expect(command()).toBeNull();
  window.history.replaceState(null, "", "/?agentRestoreFixture=parent-unavailable");
  fireEvent.click(inspect());
  expect(await screen.findByTestId("backup-parent-failed")).toHaveTextContent("Never create or replace a lock");
  expect(screen.queryByTestId("backup-parent-root")).toBeNull();
  expect(screen.queryByTestId("backup-parent-choice")).toBeNull();
  controls.invoke.mockRejectedValueOnce(new Error("private profile path"));
  fireEvent.click(inspect());
  expect(await screen.findByRole("alert")).not.toHaveTextContent("private profile path");
  window.history.replaceState(null, "", "/");
  fireEvent.click(inspect());
  expect(await screen.findByTestId("backup-parent-summary")).toHaveTextContent("Eligible folders 0");
  expect(screen.queryByRole("alert")).toBeNull();
  expect(command()).toBeNull();
});

it("clears visible folder metadata on a Vault transition and cancels the original read on unmount", async () => {
  controls.label.mockReturnValue("secondary");
  const view = render(<BackupPreviousAgents />);
  expect(screen.queryByTestId("backup-parent-inspect")).toBeNull();
  controls.label.mockReturnValue("main");
  controls.platform.mockReturnValue("macos");
  view.rerender(<BackupPreviousAgents />);
  expect(screen.queryByTestId("backup-parent-inspect")).toBeNull();
  controls.platform.mockReturnValue("windows");
  view.rerender(<BackupPreviousAgents />);
  await open();
  choose(1);
  act(() => vault.setState({ transitionPending: true }));
  expect(command()).toBeNull();
  act(() => vault.setState({ transitionPending: false, state: "locked" }));
  expect(screen.queryByTestId("backup-parent-inspect")).toBeNull();
  act(() => vault.setState({ state: "unlocked", securityEpoch: 9 }));
  expect(inspect()).toBeEnabled();
  expect(command()).toBeNull();
  controls.invoke.mockImplementationOnce(() => new Promise(() => {}));
  fireEvent.click(inspect());
  const requestId = controls.invoke.mock.calls.at(-1)![1].agentPrevious.requestId;
  view.unmount();
  expect(controls.invoke).toHaveBeenLastCalledWith("backup_inspect", {
    path: "", agentPrevious: { requestId, lookup: "restoreParents", cancel: true },
  });
});

it("keeps private history independent of pending archive and mixed mode inputs", () => {
  const request = { requestId: crypto.randomUUID(), cancel: false, lookup: "restoreParents" };
  const call = (extra: object, path = "") => backupRestoreStub("backup_inspect", { path, agentPrevious: { ...request, ...extra } });
  for (const extra of [{ path: "hidden" }, { lookup: null }, { lookup: "previous" }, { confirm: true }, { target: "1" }]) {
    expect(() => call(extra)).toThrow();
  }
  expect(() => call({}, "private")).toThrow();
  expect(() => backupRestoreStub("backup_stage_restore", { path: "", agentPrevious: request })).toThrow();
  saveStubVault({ state: "locked", entries: [] });
  expect(() => call({})).toThrow();
  expect(localStorage.getItem("taomni.stub.backup.staged.v1")).toBeNull();
});

it("recovers after withdrawing a held read from the browser example", async () => {
  window.history.replaceState(null, "", "/?agentRestoreFixture=parent-cancel");
  render(<BackupPreviousAgents />);
  fireEvent.click(inspect());
  expect(inspect()).toBeDisabled();
  const clear = screen.getByTestId("backup-previous-clear");
  expect(clear).toHaveTextContent("Cancel inspection");
  fireEvent.click(clear);
  expect(inspect()).toHaveFocus();
  await open();
  expect(selection()).toHaveValue("");
  expect(command()).toBeNull();
  expect(controls.invoke).toHaveBeenCalledTimes(3);
});
