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

const field = (id: string) => screen.getByTestId("backup-published-" + id);
const missing = (id: string) => screen.queryByTestId("backup-published-" + id);
const choose = (id: string, value: string) => fireEvent.change(field(id), { target: { value } });
const phase = (value: string) => fireEvent.change(screen.getByTestId("backup-journal-phase"), { target: { value } });
function publication() {
  open();
  phase("published");
}
function review() {
  choose("result", "eligible");
  choose("moved", "0");
  choose("count", "1");
}

it("retains both earlier scopes and requests no file, identity, history or permission from settings", () => {
  render(<BackupPreviousAgents />);
  open();
  expect(screen.getByTestId("backup-journal-result")).toHaveFocus();
  expect(guide()).toHaveTextContent("--agent-journal-members");
  phase("partial");
  expect(guide()).toHaveTextContent("--agent-rotating-members");
  phase("published");
  expect(field("command").textContent).toBe('taomni-cli orchestration profile-privacy --agent-published-members --profile-dir "<data-directory>" --json');
  expect(guide()).not.toHaveTextContent("--agent-journal-members");
  expect(guide()).not.toHaveTextContent("--agent-rotating-members");
  expect(guide()).toHaveTextContent("both the original journal and instruction remain");
  expect(guide()).toHaveTextContent("If another user ever had write access or the history is unknown, stop");
  expect(guide()).toHaveTextContent("matchedGuardedCopies with guardedFiles");
  expect(guide()).toHaveTextContent("remainingOld and pendingPublish must be empty");
  expect(field("result")).toHaveValue("");
  expect(within(guide()).queryByRole("button")).toBeNull();
  expect(within(guide()).queryByRole("textbox")).toBeNull();
  review();
  phase("partial");
  expect(missing("guide")).toBeNull();
  expect(screen.getByTestId("backup-rotation-result")).toHaveValue("");
  phase("published");
  expect(field("result")).toHaveValue("");
  expect(missing("next")).toBeNull();
  phase("before");
  expect(screen.getByTestId("backup-journal-result")).toHaveValue("");
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("distinguishes an explicit empty predecessor from no choice and permits exactly one to four new files", () => {
  render(<BackupPreviousAgents />);
  publication();
  choose("result", "eligible");
  expect(field("count")).toBeDisabled();
  expect(field("moved")).toHaveValue("");
  expect(missing("next")).toBeNull();
  const options = (name: string) => within(field(name)).getAllByRole("option").map((o) => o.getAttribute("value"));
  expect(options("moved")).toEqual(["", "0", "1", "2", "3", "4"]);
  expect(options("count")).toEqual(["", "1", "2", "3", "4"]);
  for (const previous of ["0", "1", "2", "3", "4"]) {
    choose("moved", previous);
    expect(field("count")).toBeEnabled();
    expect(field("count")).toHaveValue("");
    expect(missing("next")).toBeNull();
    for (const published of ["1", "2", "3", "4"]) {
      choose("count", published);
      expect(field("next")).toHaveTextContent("--agent-published-member <id> --ordinal <number> --moved-files "
        + previous + " --published-files " + published + " --verified-original-journal --verified-read-only-history");
      expect(field("next")).toHaveTextContent("--confirm-review <review> before --json");
      expect(field("next")).not.toHaveTextContent("--completed-steps");
    }
  }
  choose("moved", "");
  expect(field("count")).toBeDisabled();
  expect(missing("next")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("shows distinct failure and readback actions without carrying a review into another result or language", () => {
  render(<BackupPreviousAgents />);
  publication();
  review();
  for (const [result, expected] of [
    ["blocked", "A missing instruction, changed digest, unfamiliar file or incomplete family is ineligible"],
    ["changed", "Discard all previous reviews"],
    ["incomplete", "Never reapply an old approval"],
    ["applied", "Both counts, lists and every other file must match"],
    ["verified", "Publication alone cannot authorize a restore"],
  ]) {
    choose("result", result);
    expect(field("next")).toHaveTextContent(expected);
    expect(field("next")).not.toHaveTextContent("--confirm-review");
    expect(missing("count")).toBeNull();
  }
  review();
  act(() => setLocale("zh-CN"));
  expect(field("next")).toHaveTextContent("--moved-files 0 --published-files 1");
  expect(field("next")).toHaveTextContent("仅所选的编号文件可收紧权限");
  choose("result", "blocked");
  expect(field("next")).toHaveTextContent("请勿补建日志或移动文件");
  choose("result", "verified");
  expect(field("next")).toHaveTextContent("仅在本人仍希望执行原还原指令时正常启动");
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("keeps Escape in IME then restores the initiating control and forgets both file counts", () => {
  render(<BackupPreviousAgents />);
  publication();
  review();
  for (const composing of [{ isComposing: true }, { keyCode: 229 }]) {
    fireEvent.keyDown(field("count"), { key: "Escape", ...composing });
    expect(field("next")).toHaveTextContent("--moved-files 0 --published-files 1");
  }
  fireEvent.keyDown(field("count"), { key: "Escape" });
  expect(toggle()).toHaveFocus();
  expect(missing("guide")).toBeNull();
  publication();
  expect(field("result")).toHaveValue("");
  expect(missing("moved")).toBeNull();
  expect(missing("next")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("clears owner instructions on Vault, generation, platform and detached-window changes", () => {
  const { rerender } = render(<BackupPreviousAgents />);
  publication();
  review();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(missing("guide")).toBeNull();
  expect(toggle()).toHaveAttribute("aria-expanded", "false");
  publication();
  review();
  act(() => vault.setState({ transitionPending: true }));
  expect(missing("guide")).toBeNull();
  act(() => vault.setState({ transitionPending: false }));
  publication();
  controls.label.mockReturnValue("other");
  rerender(<BackupPreviousAgents />);
  expect(missing("guide")).toBeNull();
  controls.label.mockReturnValue("main");
  controls.platform.mockReturnValue("macos");
  rerender(<BackupPreviousAgents />);
  expect(screen.queryByTestId("backup-journal-toggle")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});
