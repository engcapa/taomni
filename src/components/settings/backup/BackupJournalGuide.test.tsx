import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { BackupPreviousAgents } from "./BackupPreviousAgents";

const controls = vi.hoisted(() => ({ invoke: vi.fn(), label: vi.fn(), platform: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: controls.invoke }));
vi.mock("../../../lib/windowLabel", () => ({ currentWindowLabel: controls.label }));
vi.mock("../../../lib/runtime", async (original) => ({
  ...await original<typeof import("../../../lib/runtime")>(), getAppPlatform: controls.platform, isTauriRuntime: () => true,
}));
const locale = getLocale();
const toggle = () => screen.getByTestId("backup-journal-toggle");
const guide = () => screen.getByTestId("backup-journal-guide");
const select = () => screen.getByTestId("backup-journal-result");
const next = () => screen.queryByTestId("backup-journal-next");
const choose = (value: string) => fireEvent.change(select(), { target: { value } });
const open = () => fireEvent.click(toggle());

beforeEach(() => {
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  setLocale("en");
  controls.invoke.mockReset();
  controls.label.mockReturnValue("main");
  controls.platform.mockReturnValue("windows");
});
afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
});

it("offers an inert preview for the original committed journal with no path, token or write action", () => {
  render(<BackupPreviousAgents />);
  expect(toggle()).toHaveAttribute("aria-expanded", "false");
  expect(screen.queryByTestId("backup-journal-guide")).toBeNull();
  open();
  expect(toggle()).toHaveAttribute("aria-controls", guide().id);
  expect(toggle()).toHaveAttribute("aria-expanded", "true");
  expect(select()).toHaveFocus();
  expect(select()).toHaveAccessibleName("Which result did the offline CLI report?");
  expect(next()).toBeNull();
  expect(guide()).toHaveTextContent("before any prior Agent copy moved");
  expect(guide()).toHaveTextContent("If another user ever had write access or the history is unknown, stop");
  expect(guide()).toHaveTextContent("Do not create missing files or locks");
  expect(within(guide()).queryByRole("textbox")).toBeNull();
  expect(within(guide()).queryByRole("button")).toBeNull();
  const command = screen.getByTestId("backup-journal-command");
  expect(command.textContent).toBe('taomni-cli orchestration profile-privacy --agent-journal-members --profile-dir "<data-directory>" --json');
  choose("eligible");
  expect(next()).toHaveTextContent("Compare current.id and each ordinal, name and byte count");
  expect(next()).toHaveTextContent("--agent-journal-member <id> --ordinal <number> --verified-original-journal --verified-read-only-history");
  expect(next()).toHaveTextContent("--confirm-review <review> before --json");
  expect(command).not.toHaveTextContent("--confirm-review");
  expect(command).not.toHaveTextContent("--verified");
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("keeps blocked, expired, uncertain and verified outcomes separate across languages", () => {
  render(<BackupPreviousAgents />);
  open();
  choose("eligible");
  for (const [result, message] of [
    ["blocked", "Never infer ownership from a number"],
    ["changed", "Discard all previous reviews"],
    ["incomplete", "Never reapply an old approval"],
    ["applied", "Every additional member requires a fresh review and separate consent"],
    ["verified", "Restart normally only if the original instruction is still intended"],
  ]) {
    choose(result);
    expect(next()).toHaveTextContent(message);
    expect(next()).not.toHaveTextContent("--confirm-review");
  }
  act(() => setLocale("zh-CN"));
  expect(select()).toHaveValue("verified");
  expect(guide()).toHaveTextContent("若其他用户曾可写入或历史不明，请停止操作");
  expect(next()).toHaveTextContent("仅原启动恢复流程可完成已提交的还原");
  choose("applied");
  expect(next()).toHaveTextContent("journalChanged=false 和 restoreAuthorized=false");
  choose("eligible");
  expect(next()).toHaveTextContent("只使用选中行最新的 review");
  choose("");
  expect(next()).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("respects IME Escape, then restores focus and clears the prior explanation on reopen", () => {
  render(<BackupPreviousAgents />);
  open();
  choose("eligible");
  fireEvent.keyDown(select(), { key: "Escape", isComposing: true });
  fireEvent.keyDown(select(), { key: "Escape", keyCode: 229 });
  expect(next()).toHaveTextContent("--confirm-review");
  fireEvent.keyDown(select(), { key: "Escape" });
  expect(toggle()).toHaveFocus();
  expect(next()).toBeNull();
  open();
  expect(select()).toHaveFocus();
  expect(select()).toHaveValue("");
  fireEvent.click(toggle());
  expect(toggle()).toHaveFocus();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("drops the local guide when another scope starts and does not resume it after cancellation", async () => {
  let resolve: (v: unknown) => void = () => {};
  const pending = new Promise((done) => { resolve = done; });
  controls.invoke.mockResolvedValue({}).mockReturnValueOnce(pending);
  render(<BackupPreviousAgents />);
  open();
  choose("eligible");
  const parent = screen.getByTestId("backup-parent-inspect");
  fireEvent.click(parent);
  expect(parent).toBeDisabled();
  expect(screen.queryByTestId("backup-journal-toggle")).toBeNull();
  expect(next()).toBeNull();
  fireEvent.click(screen.getByTestId("backup-previous-clear"));
  expect(parent).toHaveFocus();
  expect(toggle()).toHaveAttribute("aria-expanded", "false");
  open();
  expect(select()).toHaveValue("");
  await act(async () => { resolve({}); await pending; });
  expect(screen.queryByTestId("backup-parent-failed")).toBeNull();
  expect(select()).toHaveFocus();
  expect(next()).toBeNull();
  expect(controls.invoke.mock.calls.every(([command]) => command === "backup_inspect")).toBe(true);
});

it("clears on Vault state, profile epoch, platform and owner changes without starting an inspector", () => {
  const { rerender } = render(<BackupPreviousAgents />);
  const hidden = () => expect(screen.queryByTestId("backup-journal-toggle")).toBeNull();
  open();
  choose("eligible");
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(next()).toBeNull();
  expect(toggle()).toHaveAttribute("aria-expanded", "false");
  for (const invalid of [{ transitionPending: true }, { requiresUnlock: true }, { state: "locked" as const }]) {
    open();
    choose("changed");
    act(() => vault.setState(invalid));
    hidden();
    act(() => vault.setState({ state: "unlocked", transitionPending: false, requiresUnlock: false }));
    expect(toggle()).toHaveAttribute("aria-expanded", "false");
  }
  controls.label.mockReturnValue("detached");
  rerender(<BackupPreviousAgents />);
  hidden();
  controls.label.mockReturnValue("main");
  for (const other of ["linux", "macos"]) {
    controls.platform.mockReturnValue(other);
    rerender(<BackupPreviousAgents />);
    hidden();
  }
  expect(controls.invoke).not.toHaveBeenCalled();
});
