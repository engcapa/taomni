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

const field = (id: string) => screen.getByTestId("backup-replaced-" + id);
const missing = (id: string) => screen.queryByTestId("backup-replaced-" + id);
const choose = (id: string, value: string) => fireEvent.change(field(id), { target: { value } });
const phase = (value: string) => fireEvent.change(screen.getByTestId("backup-journal-phase"), { target: { value } });
const tick = (id: string) => fireEvent.click(field(id));
function start() {
  open();
  phase("replaced");
}
function preview() {
  choose("result", "eligible");
  choose("families", "2");
  choose("primaries", "1");
  choose("sidecars", "0");
}
function ready() {
  preview();
  tick("order");
  tick("confirm");
}

it("distinguishes the observed forward order from the unchanged and committed modes without performing maintenance", () => {
  render(<BackupPreviousAgents />);
  open();
  expect(screen.getByTestId("backup-journal-result")).toHaveFocus();
  for (const [other, command] of [
    ["before", "--agent-journal-members"],
    ["partial", "--agent-rotating-members"],
    ["published", "--agent-published-members"],
    ["uncommitted", "--agent-uncommitted-members"],
  ]) {
    phase(other);
    expect(guide()).toHaveTextContent(command);
    expect(missing("guide")).toBeNull();
    phase("replaced");
    expect(guide()).not.toHaveTextContent(command);
    expect(field("command").textContent).toBe('taomni-cli orchestration profile-privacy --agent-replaced-members --profile-dir "<data-directory>" --json');
    expect(guide()).toHaveTextContent("committed=false, activeMatchesSaved=false and forwardPrefixMatched=true");
    expect(guide()).toHaveTextContent("This cannot prove exactly where the program stopped");
    expect(guide()).toHaveTextContent("If another user ever had write access or the history is unknown, stop");
    expect(guide()).toHaveTextContent("Originally absent slots never count as removals");
    expect(field("result")).toHaveValue("");
    expect(missing("next")).toBeNull();
    ready();
    expect(within(guide()).queryByRole("textbox")).toBeNull();
    expect(within(guide()).queryByRole("button")).toBeNull();
    expect(field("next")).toHaveTextContent("--verified-manifest-order --verified-replacement-set");
  }
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("requires a positive ordered primary count and an explicit companion count including zero", () => {
  render(<BackupPreviousAgents />);
  start();
  choose("result", "eligible");
  expect(field("primaries")).toBeDisabled();
  expect(field("sidecars")).toBeDisabled();
  for (let databases = 1; databases <= 3; databases += 1) {
    choose("families", String(databases));
    for (let primary = 1; primary <= 3; primary += 1) {
      choose("primaries", String(primary));
      expect(field("sidecars")).toHaveValue("");
      expect(missing("next")).toBeNull();
      expect(missing("order")).toBeNull();
      if (primary > databases) {
        expect(field("sidecars")).toBeDisabled();
        expect(field("mismatch")).toHaveTextContent("Replaced primaries cannot exceed all databases");
        continue;
      }
      for (let missingCount = 0; missingCount <= 9; missingCount += 1) {
        choose("sidecars", String(missingCount));
        expect(missing("next")).toBeNull();
        if (missingCount > 3 * primary) {
          expect(field("mismatch")).toHaveTextContent("at most three original companions");
          expect(missing("confirm")).toBeNull();
          continue;
        }
        expect(missing("mismatch")).toBeNull();
        expect(field("order")).not.toBeChecked();
        expect(field("confirm")).toBeDisabled();
        tick("order");
        expect(missing("next")).toBeNull();
        tick("confirm");
        expect(field("next")).toHaveTextContent("--replaced-primaries " + primary + " --removed-sidecars " + missingCount);
        expect(field("next")).toHaveTextContent("--verified-original-journal --verified-manifest-order --verified-replacement-set --verified-read-only-history");
        expect(field("next")).toHaveTextContent("--confirm-review <review> before --json");
      }
    }
  }
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("clears the example whenever order, consent, target counts or the original preview changes", () => {
  render(<BackupPreviousAgents />);
  start();
  ready();
  tick("order");
  expect(missing("next")).toBeNull();
  expect(field("confirm")).toBeDisabled();
  expect(field("confirm")).not.toBeChecked();
  tick("order");
  expect(missing("next")).toBeNull();
  tick("confirm");
  choose("sidecars", "1");
  expect(field("order")).not.toBeChecked();
  expect(field("confirm")).not.toBeChecked();
  tick("order");
  tick("confirm");
  choose("primaries", "2");
  expect(field("sidecars")).toHaveValue("");
  expect(missing("confirm")).toBeNull();
  choose("families", "1");
  expect(field("primaries")).toHaveValue("");
  expect(field("sidecars")).toBeDisabled();
  expect(missing("next")).toBeNull();
  choose("result", "");
  expect(missing("families")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("explains the receipt, missing primary, uncertain access and rollback separately in both languages", () => {
  render(<BackupPreviousAgents />);
  start();
  ready();
  for (const [result, check] of [
    ["blocked", "Stop for a missing primary, indistinguishable versions, inconsistent order"],
    ["changed", "Discard all previous reviews"],
    ["incomplete", "Never reapply an old approval"],
    ["applied", "activeChanged=false, journalChanged=false, rotationChanged=false and restoreAuthorized=false"],
    ["verified", "Normal startup rolls back the uncommitted restore"],
  ]) {
    choose("result", result);
    expect(field("next")).toHaveTextContent(check);
    expect(field("next")).not.toHaveTextContent("--confirm-review");
    expect(missing("confirm")).toBeNull();
  }
  ready();
  act(() => setLocale("zh-CN"));
  expect(guide()).toHaveTextContent("仅凭文件分布无法确认程序的实际停止位置");
  expect(field("next")).toHaveTextContent("--replaced-primaries 1 --removed-sidecars 0");
  expect(field("next")).toHaveTextContent("仅所选原编号文件可收紧权限");
  choose("result", "blocked");
  expect(field("next")).toHaveTextContent("请勿创建标记");
  choose("result", "verified");
  expect(field("next")).toHaveTextContent("正常启动会回滚未提交的还原");
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("leaves IME composition alone, clears on plain Escape and restores keyboard focus", () => {
  render(<BackupPreviousAgents />);
  start();
  ready();
  for (const composing of [{ isComposing: true }, { keyCode: 229 }]) {
    fireEvent.keyDown(field("confirm"), { key: "Escape", ...composing });
    expect(field("next")).toHaveTextContent("--replaced-primaries 1 --removed-sidecars 0");
  }
  fireEvent.keyDown(field("confirm"), { key: "Escape" });
  expect(toggle()).toHaveFocus();
  expect(missing("guide")).toBeNull();
  start();
  expect(field("result")).toHaveValue("");
  expect(missing("families")).toBeNull();
  expect(missing("next")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("withdraws the guide on Vault, window and platform changes without retaining an offline decision", () => {
  const { rerender } = render(<BackupPreviousAgents />);
  start();
  ready();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(missing("guide")).toBeNull();
  expect(toggle()).toHaveAttribute("aria-expanded", "false");
  start();
  ready();
  act(() => vault.setState({ transitionPending: true }));
  expect(missing("guide")).toBeNull();
  act(() => vault.setState({ transitionPending: false }));
  start();
  controls.label.mockReturnValue("other");
  rerender(<BackupPreviousAgents />);
  expect(missing("guide")).toBeNull();
  controls.label.mockReturnValue("main");
  controls.platform.mockReturnValue("linux");
  rerender(<BackupPreviousAgents />);
  expect(screen.queryByTestId("backup-journal-toggle")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});
