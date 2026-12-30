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
function start() {
  open();
  phase("remainder");
}
function preview() {
  choose("source", "pair");
  choose("result", "eligible");
  choose("staged", "2");
  choose("numbered", "5");
  choose("previous", "1");
}
function ready() {
  preview();
  tick("original");
  tick("history");
}

it("requires a separately verified pair and never collects a real restore value or calls the system", () => {
  render(<BackupPreviousAgents />);
  start();
  expect(guide()).toHaveTextContent("no restore_intent.json and all original .pending_restore files");
  expect(field("guide")).toHaveTextContent("backups/agent-commit-<id>.sha256");
  expect(field("guide")).toHaveTextContent("backups/agent-stage-<id>.sha256");
  expect(field("guide")).toHaveTextContent("If either save fails, ordinary cleanup continues");
  expect(missing("command")).toBeNull();
  choose("source", "unknown");
  expect(field("stop")).toHaveAttribute("role", "alert");
  expect(missing("command")).toBeNull();
  expect(missing("result")).toBeNull();
  choose("source", "pair");
  expect(field("command")).toHaveTextContent("--agent-staged-remainder --commit-sha256 <commit> --stage-sha256 <stage>");
  expect(field("command")).toHaveTextContent('--verified-independent-record --profile-dir "<data-directory>" --json');
  expect(field("command")).not.toHaveTextContent("--confirm-review");
  expect(field("guide")).toHaveTextContent("activeMatched and originalsMatched");
  expect(field("guide")).toHaveTextContent("64 MiB");
  expect(within(field("guide")).queryByRole("textbox")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("cross-checks complete sets, count bounds, two separate declarations and one fixed Agent target", () => {
  render(<BackupPreviousAgents />);
  start();
  choose("source", "pair");
  choose("result", "eligible");
  const values = (key: string) => within(field(key)).getAllByRole("option").map((node) => node.getAttribute("value"));
  expect(values("staged")).toEqual(["", "1", "2", "3"]);
  expect(values("numbered")).toEqual(["", ...Array.from({ length: 12 }, (_, n) => String(n + 1))]);
  expect(values("previous")).toEqual(["", "0", "1", "2", "3", "4"]);
  expect(missing("history")).toBeNull();
  choose("previous", "0");
  for (const [staged, total] of [["2", "1"], ["3", "2"], ["1", "5"], ["2", "9"]]) {
    choose("staged", staged);
    choose("numbered", total);
    expect(field("mismatch")).toHaveAttribute("role", "alert");
    expect(missing("history")).toBeNull();
    expect(missing("next")).toBeNull();
  }
  for (const [staged, total] of [["1", "1"], ["1", "4"], ["2", "2"], ["2", "8"], ["3", "3"], ["3", "12"]]) {
    choose("staged", staged);
    choose("numbered", total);
    expect(missing("mismatch")).toBeNull();
    expect(field("history")).toBeDisabled();
    tick("original");
    expect(missing("next")).toBeNull();
    tick("history");
    const example = field("next");
    expect(example).toHaveTextContent("--agent-protect-staged-remainder <id> --bytes <bytes>");
    expect(example).toHaveTextContent("--staged-files " + staged + " --numbered-files " + total + " --previous-files 0");
    expect(example).toHaveTextContent("--verified-original-journal --verified-read-only-history");
    expect(example).toHaveTextContent("--commit-sha256 <commit> --stage-sha256 <stage> --verified-independent-record");
    expect(example).toHaveTextContent('--profile-dir "<data-directory>" --confirm-review <review> --json');
    expect(example).not.toHaveTextContent("--ordinal");
    tick("original");
    expect(field("history")).not.toBeChecked();
    expect(missing("next")).toBeNull();
  }
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("revokes examples after every change and keeps original restore phases independent", () => {
  render(<BackupPreviousAgents />);
  start();
  for (const [key, value] of [["staged", "3"], ["numbered", "4"], ["previous", "0"]]) {
    ready();
    choose(key, value);
    expect(field("history")).toBeDisabled();
    expect(field("original")).not.toBeChecked();
    expect(missing("next")).toBeNull();
  }
  ready();
  choose("source", "unknown");
  expect(missing("command")).toBeNull();
  expect(missing("next")).toBeNull();
  choose("source", "pair");
  expect(field("result")).toHaveValue("");
  ready();
  phase("closed");
  expect(missing("guide")).toBeNull();
  expect(screen.getByTestId("backup-closed-source")).toHaveValue("");
  phase("remainder");
  expect(field("source")).toHaveValue("");
  for (const [other, command] of [
    ["before", "--agent-journal-members"], ["partial", "--agent-rotating-members"],
    ["published", "--agent-published-members"], ["uncommitted", "--agent-uncommitted-members"],
    ["replaced", "--agent-replaced-members"],
  ]) {
    ready();
    phase(other);
    expect(missing("guide")).toBeNull();
    expect(guide()).toHaveTextContent(command);
    phase("remainder");
    expect(field("source")).toHaveValue("");
  }
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("distinguishes uncertain delivery, successful protection and a fresh private preview in English and Chinese", () => {
  render(<BackupPreviousAgents />);
  start();
  ready();
  for (const [result, expected] of [
    ["blocked", "Never recreate missing files"],
    ["changed", "Discard the old decision"],
    ["incomplete", "Do not repeat the command or re-enable sharing"],
    ["applied", "filesMoved=false and restoreAuthorized=false"],
    ["verified", "Only restart normally if the original restore is still intended"],
  ]) {
    choose("result", result);
    expect(field("next")).toHaveTextContent(expected);
    expect(field("next")).not.toHaveTextContent("--confirm-review");
    expect(missing("history")).toBeNull();
  }
  act(() => setLocale("zh-CN"));
  expect(field("guide")).toHaveTextContent("两份记录独立留存并核验");
  expect(field("next")).toHaveTextContent("保留独立记录");
  ready();
  expect(field("next")).toHaveTextContent("只能将选定的暂存文件设为私有");
  choose("source", "unknown");
  expect(field("stop")).toHaveTextContent("均无法证明原始历史");
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("preserves the IME candidate, returns focus on Escape and invalidates each old owner context", () => {
  const { rerender } = render(<BackupPreviousAgents />);
  start();
  ready();
  for (const composing of [{ isComposing: true }, { keyCode: 229 }]) {
    fireEvent.keyDown(field("history"), { key: "Escape", ...composing });
    expect(field("next")).toHaveTextContent("--previous-files 1");
  }
  fireEvent.keyDown(field("history"), { key: "Escape" });
  expect(missing("guide")).toBeNull();
  expect(toggle()).toHaveFocus();
  start();
  expect(field("source")).toHaveValue("");
  ready();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(missing("guide")).toBeNull();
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
