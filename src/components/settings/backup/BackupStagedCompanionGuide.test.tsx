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

const field = (id: string) => screen.getByTestId("backup-remainder-" + id);
const missing = (id: string) => screen.queryByTestId("backup-remainder-" + id);
const choose = (id: string, value: string) => fireEvent.change(field(id), { target: { value } });
const phase = (value: string) => fireEvent.change(screen.getByTestId("backup-journal-phase"), { target: { value } });
const tick = (id: string) => fireEvent.click(field(id));
const role = () => screen.getByTestId("backup-companion-role");
const select = (value: string) => fireEvent.change(role(), { target: { value } });
const start = () => {
  open();
  phase("companion");
};
function decision(staged: number, total: number, previous: number) {
  choose("source", "pair");
  choose("result", "eligible");
  choose("staged", String(staged));
  choose("numbered", String(total));
  choose("previous", String(previous));
}
function confirm() {
  expect(field("history")).toBeDisabled();
  tick("original");
  expect(missing("next")).toBeNull();
  tick("history");
}

it("offers only two fixed roles, preserves the Agent path and never collects any real approval data", () => {
  render(<BackupPreviousAgents />);
  start();
  expect(role()).toHaveValue("");
  expect(within(role()).getAllByRole("option").map((item) => item.getAttribute("value"))).toEqual(["", "sessions", "notes"]);
  expect(screen.getByTestId("backup-companion-guards")).toHaveTextContent("Every other file must already be private");
  expect(missing("command")).toBeNull();
  expect(missing("source")).toBeNull();
  select("sessions");
  choose("source", "unknown");
  expect(field("stop")).toHaveAttribute("role", "alert");
  expect(missing("command")).toBeNull();
  choose("source", "pair");
  expect(field("command")).toHaveTextContent("--companion-staged-remainder taomni.db --commit-sha256 <commit> --stage-sha256 <stage>");
  expect(field("guide")).toHaveTextContent("scope=companion-staged-remainder and current.name=taomni.db");
  expect(field("guide")).toHaveTextContent("at least 2 original staged databases");
  expect(field("guide")).not.toHaveTextContent("--agent-staged-remainder");
  expect(within(guide()).queryByRole("textbox")).toBeNull();
  phase("remainder");
  expect(screen.queryByTestId("backup-companion-role")).toBeNull();
  expect(field("source")).toHaveValue("");
  choose("source", "pair");
  expect(field("command")).toHaveTextContent("--agent-staged-remainder --commit-sha256");
  expect(field("guide")).not.toHaveTextContent("--companion-staged-remainder");
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("requires a complete session family, verifies the count limits and clears consent when any witness changes", () => {
  render(<BackupPreviousAgents />);
  start();
  select("sessions");
  for (const [staged, total] of [[1, 1], [1, 4], [2, 1], [2, 9], [3, 2]]) {
    decision(staged, total, 0);
    expect(field("mismatch")).toHaveAttribute("role", "alert");
    expect(missing("history")).toBeNull();
    expect(missing("next")).toBeNull();
  }
  for (const [staged, total] of [[2, 2], [2, 8], [3, 3], [3, 12]]) {
    decision(staged, total, 0);
    confirm();
    expect(field("next")).toHaveTextContent("--companion-protect-staged-remainder taomni.db <id> --bytes <bytes>");
    expect(field("next")).toHaveTextContent("--staged-files " + staged + " --numbered-files " + total + " --previous-files 0");
    expect(field("next")).toHaveTextContent("--verified-original-journal --verified-read-only-history");
    expect(field("next")).not.toHaveTextContent("--ordinal");
    expect(field("next")).not.toHaveTextContent("notes.db");
    choose("previous", "1");
    expect(missing("next")).toBeNull();
    expect(field("original")).not.toBeChecked();
    expect(field("history")).toBeDisabled();
  }
  confirm();
  choose("source", "unknown");
  expect(missing("next")).toBeNull();
  expect(missing("command")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("drops equal-sized approvals when switching between session and notes files and requires all three original databases for notes", () => {
  render(<BackupPreviousAgents />);
  start();
  select("sessions");
  decision(3, 3, 1);
  confirm();
  expect(field("next")).toHaveTextContent("taomni.db");
  select("notes");
  expect(field("source")).toHaveValue("");
  expect(missing("next")).toBeNull();
  expect(missing("history")).toBeNull();
  expect(missing("result")).toBeNull();
  decision(2, 3, 1);
  expect(field("mismatch")).toHaveTextContent("cannot represent the original set");
  expect(missing("original")).toBeNull();
  choose("staged", "3");
  expect(field("guide")).toHaveTextContent("current.name=notes.db");
  expect(field("guide")).toHaveTextContent("at least 3 original staged databases");
  expect(field("command")).toHaveTextContent("--companion-staged-remainder notes.db");
  confirm();
  expect(field("next")).toHaveTextContent("--companion-protect-staged-remainder notes.db <id> --bytes <bytes>");
  expect(field("next")).toHaveTextContent('--profile-dir "<data-directory>" --confirm-review <review> --json');
  expect(field("next")).not.toHaveTextContent("taomni.db");
  select("sessions");
  expect(missing("next")).toBeNull();
  expect(field("source")).toHaveValue("");
  select("");
  expect(missing("guide")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("keeps historical refusal, lost responses and private readback separate in both languages", () => {
  render(<BackupPreviousAgents />);
  start();
  select("notes");
  decision(3, 5, 0);
  confirm();
  expect(field("result")).toHaveTextContent("COMPANION_STAGED_REMAINDER_UNSAFE_OR_BUSY");
  for (const [result, notice] of [
    ["blocked", "Never recreate missing files"],
    ["changed", "Discard the old decision"],
    ["incomplete", "Do not repeat the command or re-enable sharing"],
    ["applied", "filesMoved=false and restoreAuthorized=false"],
    ["verified", "Only restart normally if the original restore is still intended"],
  ]) {
    choose("result", result);
    expect(field("next")).toHaveTextContent(notice);
    expect(field("next")).not.toHaveTextContent("--confirm-review");
    expect(missing("original")).toBeNull();
  }
  act(() => setLocale("zh-CN"));
  expect(guide()).toHaveTextContent("笔记库 · notes.db");
  expect(guide()).toHaveTextContent("其余所有文件必须已私有");
  expect(field("next")).toHaveTextContent("保留独立记录");
  decision(3, 8, 0);
  expect(field("guide")).toHaveTextContent("仅需保护原暂存的 notes.db");
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("returns focus after Escape, keeps IME composition and never keeps the decision on a locked or secondary window", () => {
  const { rerender } = render(<BackupPreviousAgents />);
  start();
  select("sessions");
  decision(2, 3, 0);
  confirm();
  for (const composing of [{ isComposing: true }, { keyCode: 229 }]) {
    fireEvent.keyDown(field("history"), { key: "Escape", ...composing });
    expect(field("next")).toHaveTextContent("--previous-files 0");
  }
  fireEvent.keyDown(field("history"), { key: "Escape" });
  expect(toggle()).toHaveFocus();
  expect(missing("next")).toBeNull();
  start();
  expect(role()).toHaveValue("");
  select("notes");
  decision(3, 3, 0);
  confirm();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(missing("guide")).toBeNull();
  start();
  select("sessions");
  decision(2, 3, 0);
  confirm();
  act(() => vault.setState({ transitionPending: true }));
  expect(missing("next")).toBeNull();
  act(() => vault.setState({ transitionPending: false }));
  start();
  expect(role()).toHaveValue("");
  controls.label.mockReturnValue("other");
  rerender(<BackupPreviousAgents />);
  expect(screen.queryByTestId("backup-companion-guide")).toBeNull();
  controls.label.mockReturnValue("main");
  controls.platform.mockReturnValue("linux");
  rerender(<BackupPreviousAgents />);
  expect(screen.queryByTestId("backup-journal-toggle")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});
