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

const field = (id: string) => screen.getByTestId("backup-uncommitted-" + id);
const missing = (id: string) => screen.queryByTestId("backup-uncommitted-" + id);
const choose = (id: string, value: string) => fireEvent.change(field(id), { target: { value } });
const phase = (value: string) => fireEvent.change(screen.getByTestId("backup-journal-phase"), { target: { value } });
const check = () => fireEvent.click(field("confirm"));
function uncommitted() {
  open();
  phase("uncommitted");
}
function ready() {
  choose("result", "eligible");
  choose("families", "2");
  choose("matched", "2");
  choose("absent", "6");
  check();
}

it("keeps rollback guidance separate from all three committed phases and never invokes a privileged command", () => {
  render(<BackupPreviousAgents />);
  open();
  expect(screen.getByTestId("backup-journal-result")).toHaveFocus();
  for (const [stage, command] of [
    ["before", "--agent-journal-members"],
    ["partial", "--agent-rotating-members"],
    ["published", "--agent-published-members"],
  ]) {
    phase(stage);
    expect(guide()).toHaveTextContent(command);
    expect(missing("guide")).toBeNull();
    phase("uncommitted");
    expect(field("command").textContent).toBe('taomni-cli orchestration profile-privacy --agent-uncommitted-members --profile-dir "<data-directory>" --json');
    expect(guide()).not.toHaveTextContent(command);
    expect(guide()).toHaveTextContent("while the original uncommitted journal and instruction remain");
    expect(guide()).toHaveTextContent("If another user ever had write access or the history is unknown, stop");
    expect(guide()).toHaveTextContent("committed=false and activeMatchesSaved=true");
    expect(guide()).toHaveTextContent("Matching bytes alone cannot prove ownership");
    expect(field("result")).toHaveValue("");
    expect(missing("confirm")).toBeNull();
    expect(missing("next")).toBeNull();
    ready();
    expect(within(guide()).queryByRole("button")).toBeNull();
    expect(within(guide()).queryByRole("textbox")).toBeNull();
    expect(field("next")).toHaveTextContent("--matched-files 2 --absent-slots 6");
  }
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("requires an independent acknowledgement for each legal count pair including exact zeros across all families", () => {
  render(<BackupPreviousAgents />);
  uncommitted();
  choose("result", "eligible");
  expect(field("matched")).toBeDisabled();
  expect(field("absent")).toBeDisabled();
  const values = (name: string) => within(field(name)).getAllByRole("option").map((o) => o.getAttribute("value"));
  expect(values("families")).toEqual(["", "1", "2", "3"]);
  for (const f of [1, 2, 3]) {
    choose("families", String(f));
    expect(field("matched")).toHaveValue("");
    expect(field("absent")).toHaveValue("");
    expect(missing("next")).toBeNull();
    const offsets = Array.from({ length: 3 * f + 1 }, (_, index) => index);
    expect(values("matched")).toEqual(["", ...offsets.map((n) => String(f + n))]);
    expect(values("absent")).toEqual(["", ...offsets.map(String)]);
    for (const n of offsets) {
      const files = String(f + n);
      const absent = String(3 * f - n);
      choose("matched", files);
      expect(field("absent")).toHaveValue("");
      expect(missing("confirm")).toBeNull();
      expect(missing("next")).toBeNull();
      choose("absent", absent);
      expect(field("confirm")).not.toBeChecked();
      expect(missing("next")).toBeNull();
      check();
      expect(field("next")).toHaveTextContent("--agent-uncommitted-member <id> --ordinal <number> --matched-files "
        + files + " --absent-slots " + absent + " --verified-original-journal --verified-current-set --verified-read-only-history");
      expect(field("next")).toHaveTextContent("--confirm-review <review> before --json");
      expect(field("next")).not.toHaveTextContent("--published-files");
    }
  }
  check();
  expect(missing("next")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("clears an acknowledgement on changed counts and blocks mismatching totals instead of inferring a missing value", () => {
  render(<BackupPreviousAgents />);
  uncommitted();
  ready();
  for (const wrong of ["1", "4", "5"]) {
    choose("absent", wrong);
    expect(field("mismatch")).toHaveTextContent("Stop and check the original preview");
    expect(missing("confirm")).toBeNull();
    expect(missing("next")).toBeNull();
    choose("absent", "6");
    expect(missing("mismatch")).toBeNull();
    expect(field("confirm")).not.toBeChecked();
    check();
  }
  choose("families", "");
  expect(field("matched")).toBeDisabled();
  expect(field("absent")).toBeDisabled();
  expect(missing("confirm")).toBeNull();
  expect(missing("next")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("gives separate failure, fresh readback and rollback instructions in both languages", () => {
  render(<BackupPreviousAgents />);
  uncommitted();
  ready();
  for (const [result, expected] of [
    ["blocked", "Never rebuild the journal or switch to a committed mode"],
    ["changed", "Discard all previous reviews"],
    ["incomplete", "Never reapply an old approval"],
    ["applied", "activeChanged=false, journalChanged=false, rotationChanged=false and restoreAuthorized=false"],
    ["verified", "Normal startup rolls back the uncommitted restore"],
  ]) {
    choose("result", result);
    expect(field("next")).toHaveTextContent(expected);
    expect(field("next")).not.toHaveTextContent("--confirm-review");
    expect(missing("families")).toBeNull();
    expect(missing("confirm")).toBeNull();
  }
  ready();
  act(() => setLocale("zh-CN"));
  expect(field("next")).toHaveTextContent("--matched-files 2 --absent-slots 6");
  expect(field("next")).toHaveTextContent("仅所选编号文件可收紧权限");
  choose("result", "blocked");
  expect(field("next")).toHaveTextContent("请勿重建日志或切换到已提交模式");
  choose("result", "verified");
  expect(field("next")).toHaveTextContent("正常启动会回滚未提交的还原");
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("keeps Escape with the IME then clears instructions and returns focus to the original trigger", () => {
  render(<BackupPreviousAgents />);
  uncommitted();
  ready();
  for (const composing of [{ isComposing: true }, { keyCode: 229 }]) {
    fireEvent.keyDown(field("confirm"), { key: "Escape", ...composing });
    expect(field("next")).toHaveTextContent("--matched-files 2 --absent-slots 6");
  }
  fireEvent.keyDown(field("confirm"), { key: "Escape" });
  expect(toggle()).toHaveFocus();
  expect(missing("guide")).toBeNull();
  uncommitted();
  expect(field("result")).toHaveValue("");
  expect(missing("families")).toBeNull();
  expect(missing("next")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("drops offline instructions on a Vault transition, epoch change, detached window or non-Windows platform", () => {
  const { rerender } = render(<BackupPreviousAgents />);
  uncommitted();
  ready();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(missing("guide")).toBeNull();
  expect(toggle()).toHaveAttribute("aria-expanded", "false");
  uncommitted();
  ready();
  act(() => vault.setState({ transitionPending: true }));
  expect(missing("guide")).toBeNull();
  act(() => vault.setState({ transitionPending: false }));
  uncommitted();
  controls.label.mockReturnValue("other");
  rerender(<BackupPreviousAgents />);
  expect(missing("guide")).toBeNull();
  controls.label.mockReturnValue("main");
  controls.platform.mockReturnValue("linux");
  rerender(<BackupPreviousAgents />);
  expect(screen.queryByTestId("backup-journal-toggle")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});
