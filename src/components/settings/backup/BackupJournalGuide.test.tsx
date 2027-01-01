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
  confirmMember();
  expect(next()).toHaveTextContent("Compare current.id and each ordinal, name and byte count");
  expect(next()).toHaveTextContent('--agent-journal-member "<id>" --ordinal 3 --verified-original-journal --verified-read-only-history');
  expect(next()).toHaveTextContent('--confirm-review "<review>" --json');
  expect(command).not.toHaveTextContent("--confirm-review");
  expect(command).not.toHaveTextContent("--verified");
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("keeps blocked, expired, uncertain and verified outcomes separate across languages", () => {
  render(<BackupPreviousAgents />);
  open();
  choose("eligible");
  confirmMember();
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
  confirmMember();
  expect(next()).toHaveTextContent("只使用选中行最新的 review");
  choose("");
  expect(next()).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("respects IME Escape, then restores focus and clears the prior explanation on reopen", () => {
  render(<BackupPreviousAgents />);
  open();
  choose("eligible");
  confirmMember();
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
  confirmMember();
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
  confirmMember();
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

it("withdraws every permission template while reviewing any restart failure and resets prior decisions", () => {
  render(<BackupPreviousAgents />);
  open();
  choose("eligible");
  confirmMember();
  const problem = screen.getByTestId("backup-restart-problem");
  const chooseIssue = (value: string) => fireEvent.change(problem, { target: { value } });
  expect(problem).toHaveAccessibleName("Did recovery stop during a restart check?");
  expect(guide()).toHaveTextContent("before advancing the profile generation");
  for (const [key, advice] of [
    ["controls", "Do not recreate an instruction"],
    ["inventory", "Never rename, renumber or fill a gap"],
    ["saved", "Never rebuild a missing copy from live data"],
    ["legacy", "An older journal can lack a digest"],
    ["rotation", "The old primary must move first"],
    ["cleanup", "Keep the journal until the original cleanup finishes"],
    ["changed", "Some changes may already have taken effect"],
  ]) {
    chooseIssue(key);
    const stop = within(guide()).getByRole("status");
    expect(stop).toHaveTextContent("Stop recovery and close all instances");
    expect(stop).toHaveTextContent(advice);
    if (key === "cleanup") {
      expect(stop).toHaveTextContent("every staged database must match its entry");
      expect(stop).toHaveTextContent("never recreate a removed file");
      expect(stop).toHaveTextContent("New journals check the remaining originals in cleanup order");
      expect(stop).toHaveTextContent("Even an identical copy is a different file");
      expect(stop).toHaveTextContent("Keep older journals as they are");
      expect(stop).toHaveTextContent("The cleanup order is notes, sessions, then Agent data");
      expect(stop).toHaveTextContent("A gap in this order stops cleanup even with an older journal");
      expect(stop).toHaveTextContent("Do not empty the folder");
    }
    if (key === "rotation") {
      expect(stop).toHaveTextContent("A copy with identical contents cannot replace the original");
      expect(stop).toHaveTextContent("Keep any remaining controls and staging files");
    }
    expect(stop).toHaveTextContent("keep the profile isolated");
    expect(guide()).not.toHaveTextContent("taomni-cli");
    expect(guide().querySelector("input, textarea, code, button")).toBeNull();
    expect(next()).toBeNull();
  }
  chooseIssue("");
  expect(select()).toHaveValue("");
  expect(next()).toBeNull();
  fireEvent.change(screen.getByTestId("backup-journal-phase"), { target: { value: "inputs" } });
  fireEvent.change(screen.getByTestId("backup-input-state"), { target: { value: "replacing" } });
  expect(guide()).toHaveTextContent("--agent-uncommitted-inputs");
  chooseIssue("inventory");
  expect(guide()).not.toHaveTextContent("taomni-cli");
  act(() => setLocale("zh-CN"));
  chooseIssue("rotation");
  expect(guide()).toHaveTextContent("旧主库应最先移出，新主库应最后发布");
  expect(guide()).toHaveTextContent("内容相同的副本也不能替代原件");
  expect(guide()).toHaveTextContent("保留尚存的控制文件和暂存文件");
  chooseIssue("cleanup");
  expect(guide()).toHaveTextContent("原清理流程结束前，保留恢复日志");
  expect(guide()).toHaveTextContent("每个暂存数据库都要与清单一致");
  expect(guide()).toHaveTextContent("不要补建已移除的文件");
  expect(guide()).toHaveTextContent("新日志按清理顺序核对剩余原件");
  expect(guide()).toHaveTextContent("依次清理笔记、会话和 Agent 数据");
  expect(guide()).toHaveTextContent("即使是旧日志，顺序不符也会停止清理");
  expect(guide()).toHaveTextContent("内容相同的副本也不能替代原件");
  expect(guide()).toHaveTextContent("请原样保留旧日志");
  expect(guide()).toHaveTextContent("不要手动清空目录");
  expect(guide()).not.toHaveTextContent("taomni-cli");
  chooseIssue("inventory");
  expect(guide()).toHaveTextContent("按日志顺序核对每个角色和位置");
  fireEvent.keyDown(problem, { key: "Escape", keyCode: 229 });
  expect(problem).toHaveValue("inventory");
  fireEvent.keyDown(problem, { key: "Escape" });
  expect(toggle()).toHaveFocus();
  open();
  expect(screen.getByTestId("backup-restart-problem")).toHaveValue("");
  expect(screen.getByTestId("backup-journal-phase")).toHaveValue("before");
  expect(controls.invoke).not.toHaveBeenCalled();
});

it.each(["changed", "cleanup", "retained"])("clears the %s assessment across empty, locked or replaced Vault sessions", (reason) => {
  render(<BackupPreviousAgents />);
  for (const transition of [{ state: "empty" as const }, { state: "locked" as const },
    { transitionPending: true }, { requiresUnlock: true }, { securityEpoch: 47 }]) {
    open();
    fireEvent.change(screen.getByTestId("backup-restart-problem"), { target: { value: reason } });
    expect(screen.getByTestId("backup-restart-stop")).toBeVisible();
    act(() => vault.setState(transition));
    expect(screen.queryByTestId("backup-journal-guide")).toBeNull();
    act(() => vault.setState({ state: "unlocked", transitionPending: false, requiresUnlock: false }));
    expect(toggle()).toHaveAttribute("aria-expanded", "false");
  }
  expect(controls.invoke).not.toHaveBeenCalled();
});

it.each(["hidden", "transition", "empty", "epoch"])("withdraws a restore template even when %s is restored in one render", (cause) => {
  render(<BackupPreviousAgents />);
  open();
  choose("eligible");
  confirmMember();
  expect(next()).toHaveTextContent("--confirm-review");
  act(() => {
    const previous = vault.getState();
    if (cause === "hidden") {
      const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
      document.dispatchEvent(new Event("visibilitychange"));
      hidden.mockReturnValue(false);
      document.dispatchEvent(new Event("visibilitychange"));
      hidden.mockRestore();
    }
    if (cause === "transition") vault.setState({ transitionPending: true });
    if (cause === "empty") vault.setState({ state: "empty" });
    if (cause === "epoch") vault.setState({ securityEpoch: previous.securityEpoch + 1 });
    vault.setState(previous, true);
  });
  expect(next()).toBeNull();
  expect(toggle()).toHaveAttribute("aria-expanded", "false");
  open();
  expect(select()).toHaveValue("");
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("reserves unmodified Escape for one guide dismissal and keeps held or modified keys inside", () => {
  const outer = vi.fn();
  render(<div onKeyDown={outer}><BackupPreviousAgents /></div>);
  open();
  choose("eligible");
  confirmMember();
  for (const modifiers of [{ repeat: true }, { altKey: true }, { ctrlKey: true }, { metaKey: true }, { shiftKey: true }]) {
    fireEvent.keyDown(select(), { key: "Escape", ...modifiers });
    expect(next()).toBeVisible();
  }
  toggle().focus();
  fireEvent.keyDown(toggle(), { key: "Escape" });
  expect(next()).toBeNull();
  expect(toggle()).toHaveFocus();
  fireEvent.keyDown(toggle(), { key: "Escape", repeat: true });
  expect(outer).not.toHaveBeenCalled();
  fireEvent.keyDown(toggle(), { key: "Escape" });
  expect(outer).toHaveBeenCalledOnce();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it.each([
  ["orphaned", "A number does not identify the original restore", "编号不能证明文件属于哪一次还原"],
  ["primary", "Never promote a sidecar", "不要把伴随文件改作主库"],
])("separates %s evidence from repairable permissions and clears the old command", (reason, english, chinese) => {
  render(<BackupPreviousAgents />);
  open();
  choose("eligible");
  confirmMember();
  const problem = screen.getByTestId("backup-restart-problem");
  fireEvent.change(problem, { target: { value: reason } });
  expect(problem).toHaveValue(reason);
  expect(screen.getByTestId("backup-restart-stop")).toHaveTextContent(english);
  expect(guide().querySelector("code, input, textarea, button")).toBeNull();
  expect(screen.queryByTestId("backup-journal-phase")).toBeNull();
  expect(next()).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(screen.getByTestId("backup-restart-stop")).toHaveTextContent(chinese);
  fireEvent.change(problem, { target: { value: "" } });
  expect(select()).toHaveValue("");
  expect(next()).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it.each(["restart-problem", "journal-phase"])("withdraws templates if %s loses its selected option", (name) => {
  render(<BackupPreviousAgents />);
  open();
  choose("eligible");
  confirmMember();
  const picker = screen.getByTestId("backup-" + name);
  fireEvent.change(picker, { target: { value: "missing-choice" } });
  expect(screen.getByTestId("backup-restart-stop")).toHaveTextContent("Do not recreate an instruction");
  expect(guide()).not.toHaveTextContent("taomni-cli");
  expect(next()).toBeNull();
  fireEvent.keyDown(screen.getByTestId("backup-restart-problem"), { key: "Escape" });
  expect(toggle()).toHaveFocus();
  expect(controls.invoke).not.toHaveBeenCalled();
});

function pick(ordinal: string) {
  fireEvent.change(screen.getByTestId("backup-journal-member"), { target: { value: ordinal } });
}
function confirmMember(ordinal = "3") {
  pick(ordinal);
  fireEvent.click(screen.getByTestId("backup-journal-verified"));
  fireEvent.click(screen.getByTestId("backup-journal-history"));
}
const template = () => screen.queryByTestId("backup-journal-apply");

it("separates a fresh committed preview from a receipt with remaining files but no new review", () => {
  render(<BackupPreviousAgents />);
  open();
  choose("eligible");
  expect(next()).toHaveTextContent("scope=agent-journal-members");
  expect(next()).toHaveTextContent("committed=true");
  expect(next()).toHaveTextContent("applied=false");
  expect(next()).toHaveTextContent("restoreAuthorized=false");
  expect(next()).toHaveTextContent("current.guardedFiles");
  expect(next()).toHaveTextContent("current.remainingChanges");
  expect(next()).toHaveTextContent("64 lowercase hexadecimal characters");
  expect(screen.getByTestId("backup-journal-member")).toHaveDisplayValue("Choose the exact ordinal and file…");
  expect(next()).not.toHaveTextContent("--confirm-review");
  confirmMember("0");
  expect(template()).toBeVisible();
  choose("applied");
  expect(next()).toHaveTextContent("scope=agent-journal-member");
  expect(next()).toHaveTextContent("review=null");
  expect(next()).toHaveTextContent("change=true");
  expect(next()).toHaveTextContent("verifiedOriginalJournal=true");
  expect(next()).toHaveTextContent("verifiedReadOnlyHistory=true");
  expect(template()).toBeNull();
  expect(screen.queryByTestId("backup-journal-member")).toBeNull();
  choose("conflict");
  expect(next()).toHaveTextContent("Stop");
  expect(next()).not.toHaveTextContent("--confirm-review");
  act(() => setLocale("zh-CN"));
  expect(next()).toHaveTextContent("停止");
  choose("verified");
  expect(next()).toHaveTextContent("applied=false");
  expect(next()).toHaveTextContent("current.remainingChanges=0");
  choose("eligible");
  expect(screen.getByTestId("backup-journal-member")).toHaveValue("");
  expect(template()).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("uses sorted original ordinals across empty slots and requires a new choice for every row", () => {
  render(<BackupPreviousAgents />);
  open();
  choose("eligible");
  const members = screen.getByTestId("backup-journal-member");
  expect(within(members).getAllByRole("option")).toHaveLength(9);
  for (const offset of [0, 4]) {
    for (const [index, suffix] of ["", "-journal", "-shm", "-wal"].entries()) {
      const ordinal = String(index + offset);
      const name = "orchestration.db" + suffix;
      expect(within(members).getByRole("option", { name: ordinal + " · " + name })).toHaveValue(ordinal);
      pick(ordinal);
      const row = screen.getByTestId("backup-journal-verified");
      const history = screen.getByTestId("backup-journal-history");
      expect(row).not.toBeChecked();
      expect(row).toHaveAccessibleName(new RegExp(ordinal + " · " + name));
      expect(history).toBeDisabled();
      expect(template()).toBeNull();
      fireEvent.click(row);
      expect(template()).toBeNull();
      fireEvent.click(history);
      const code = template()?.querySelector("code");
      expect(code?.textContent).toBe('taomni-cli orchestration profile-privacy --agent-journal-member "<id>" --ordinal '
        + ordinal + ' --verified-original-journal --verified-read-only-history --profile-dir "<data-directory>" --confirm-review "<review>" --json');
      expect(code).not.toHaveTextContent(name);
    }
  }
  pick("8");
  expect(template()).toBeNull();
  expect(screen.queryByTestId("backup-journal-history")).toBeNull();
  expect(within(guide()).queryByRole("textbox")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("withdraws both declarations on a changed row and clears them before switching phases", () => {
  render(<BackupPreviousAgents />);
  open();
  choose("eligible");
  confirmMember("5");
  fireEvent.click(screen.getByTestId("backup-journal-verified"));
  expect(template()).toBeNull();
  expect(screen.getByTestId("backup-journal-history")).not.toBeChecked();
  expect(screen.getByTestId("backup-journal-history")).toBeDisabled();
  fireEvent.click(screen.getByTestId("backup-journal-verified"));
  expect(template()).toBeNull();
  fireEvent.click(screen.getByTestId("backup-journal-history"));
  act(() => setLocale("zh-CN"));
  expect(template()).toHaveTextContent("只使用选中行最新的 review");
  expect(template()).toHaveTextContent("--ordinal 5");
  choose("blocked");
  expect(template()).toBeNull();
  choose("eligible");
  confirmMember("3");
  fireEvent.change(screen.getByTestId("backup-journal-phase"), { target: { value: "partial" } });
  expect(template()).toBeNull();
  fireEvent.change(screen.getByTestId("backup-journal-phase"), { target: { value: "before" } });
  expect(select()).toHaveValue("");
  expect(next()).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("limits a retained journal to comparison and withdraws it with either independent record missing", () => {
  render(<BackupPreviousAgents />);
  open();
  choose("eligible");
  confirmMember();
  const problem = screen.getByTestId("backup-restart-problem");
  fireEvent.change(problem, { target: { value: "retained" } });
  expect(problem).toHaveValue("retained");
  expect(screen.getByTestId("backup-restart-stop")).toHaveTextContent("original bytes");
  expect(screen.queryByTestId("backup-retained-comparison")).toBeNull();
  fireEvent.change(screen.getByTestId("backup-retained-controls"), { target: { value: "absent" } });
  fireEvent.change(screen.getByTestId("backup-retained-source"), { target: { value: "independent" } });
  fireEvent.change(screen.getByTestId("backup-retained-history"), { target: { value: "verified" } });
  expect(guide()).toHaveTextContent("exit code 0, ok=true");
  expect(guide()).toHaveTextContent("controlsAbsent=true");
  expect(guide()).toHaveTextContent("restoreAuthorized=false");
  expect(guide()).toHaveTextContent("No permission change");
  expect(screen.getByTestId("backup-retained-comparison").textContent).toBe(
    'taomni-cli orchestration profile-privacy --agent-retained-members --original-journal-stdin --commit-sha256 "<independent-digest>" --verified-independent-record --profile-dir "<data-directory>" --json',
  );
  expect(guide()).not.toHaveTextContent("--confirm-review");
  expect(guide().querySelector("input, textarea, button")).toBeNull();
  expect(template()).toBeNull();
  expect(next()).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(guide()).toHaveTextContent("原始字节");
  expect(guide()).toHaveTextContent("不能证明还原已经完成");
  fireEvent.change(problem, { target: { value: "orphaned" } });
  expect(guide().querySelector("code")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});
