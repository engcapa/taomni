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

const field = (id: string) => screen.getByTestId("backup-closed-" + id);
const missing = (id: string) => screen.queryByTestId("backup-closed-" + id);
const choose = (id: string, value: string) => fireEvent.change(field(id), { target: { value } });
const phase = (value: string) => fireEvent.change(screen.getByTestId("backup-journal-phase"), { target: { value } });
const tick = (id: string) => fireEvent.click(field(id));
function start() {
  open();
  phase("closed");
}
function preview(source = "record") {
  choose("source", source);
  choose("result", "eligible");
  choose("ordinal", "0");
  choose("moved", "0");
  choose("published", "1");
  choose("guarded", "1");
}
function ready() {
  preview();
  tick("original");
  tick("history");
}

it("requires independent evidence and never computes a witness from the surviving file", () => {
  render(<BackupPreviousAgents />);
  start();
  expect(field("guide")).toHaveTextContent("backups/agent-commit-<restore-uuid>.sha256");
  expect(field("guide")).toHaveTextContent("A failed save does not stop cleanup");
  expect(field("guide")).toHaveTextContent("Never use the surviving journal as its own witness");
  expect(guide()).toHaveTextContent("restore_intent.json and .pending_restore are both absent");
  expect(missing("command")).toBeNull();
  choose("source", "unknown");
  expect(field("stop")).toHaveAttribute("role", "alert");
  expect(missing("result")).toBeNull();
  expect(missing("command")).toBeNull();
  choose("source", "journal");
  expect(field("journal")).toHaveTextContent("(Get-FileHash -Algorithm SHA256 -LiteralPath '<independent-copy>').Hash.ToLowerInvariant()");
  expect(field("command")).toHaveTextContent("--agent-closed-members --commit-sha256 <trusted-digest> --verified-independent-record");
  expect(field("command")).not.toHaveTextContent("--confirm-review");
  choose("source", "record");
  expect(missing("journal")).toBeNull();
  expect(within(field("guide")).queryByRole("textbox")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("matches all selectable ordinal groups, minimum publication and companion counts before consent", () => {
  render(<BackupPreviousAgents />);
  start();
  choose("source", "record");
  choose("result", "eligible");
  for (const [key, count] of [["ordinal", 9], ["moved", 6], ["published", 5], ["guarded", 10]] as const) {
    expect(field(key)).toHaveValue("");
    expect(within(field(key)).getAllByRole("option")).toHaveLength(count);
  }
  choose("moved", "0");
  expect(missing("original")).toBeNull();
  for (const [ordinal, published, guarded, allowed] of [
    [0, 1, 0, true], [0, 4, 4, true], [2, 4, 0, true], [3, 1, 2, false],
    [3, 2, 5, false], [4, 1, 1, false], [4, 1, 2, true], [5, 1, 6, false],
    [6, 3, 8, true], [7, 2, 2, true], [7, 4, 1, false],
  ] as const) {
    choose("ordinal", String(ordinal));
    choose("published", String(published));
    choose("guarded", String(guarded));
    if (!allowed) {
      expect(field("mismatch")).toHaveAttribute("role", "alert");
      expect(missing("original")).toBeNull();
      expect(missing("next")).toBeNull();
      continue;
    }
    expect(field("original")).not.toBeChecked();
    expect(field("history")).toBeDisabled();
    tick("original");
    expect(missing("next")).toBeNull();
    tick("history");
    expect(field("next")).toHaveTextContent("--agent-closed-member <id> --ordinal " + ordinal
      + " --moved-files 0 --published-files " + published + " --guarded-files " + guarded);
    expect(field("next")).toHaveTextContent("--verified-original-journal --verified-read-only-history --commit-sha256 <trusted-digest> --verified-independent-record");
    expect(field("next")).toHaveTextContent("--confirm-review <review> --json");
  }
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("discards example approval on any count, phase, evidence or history change", () => {
  render(<BackupPreviousAgents />);
  start();
  ready();
  expect(field("next")).toHaveTextContent("--ordinal 0 --moved-files 0 --published-files 1 --guarded-files 1");
  tick("original");
  expect(missing("next")).toBeNull();
  expect(field("history")).toBeDisabled();
  expect(field("history")).not.toBeChecked();
  for (const [key, value] of [["moved", "4"], ["published", "3"], ["guarded", "3"], ["ordinal", "4"]]) {
    tick("original");
    tick("history");
    choose(key, value);
    expect(field("original")).not.toBeChecked();
    expect(field("history")).not.toBeChecked();
    expect(missing("next")).toBeNull();
  }
  tick("original");
  tick("history");
  choose("source", "journal");
  expect(missing("next")).toBeNull();
  expect(field("result")).toHaveValue("");
  preview("journal");
  choose("result", "");
  expect(missing("ordinal")).toBeNull();
  for (const [other, cmd] of [
    ["before", "--agent-journal-members"], ["partial", "--agent-rotating-members"],
    ["published", "--agent-published-members"], ["uncommitted", "--agent-uncommitted-members"],
    ["replaced", "--agent-replaced-members"],
  ]) {
    ready();
    phase(other);
    expect(missing("guide")).toBeNull();
    expect(guide()).toHaveTextContent(cmd);
    phase("closed");
    expect(field("source")).toHaveValue("");
    expect(missing("next")).toBeNull();
  }
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("separates a missing receipt from post-change verification and normal startup in both languages", () => {
  render(<BackupPreviousAgents />);
  start();
  ready();
  for (const [status, message] of [
    ["blocked", "Stop and retain all evidence"],
    ["changed", "Discard the old approval"],
    ["incomplete", "Do not replay the approval"],
    ["applied", "journalChanged=false, rotationChanged=false and restoreAuthorized=false"],
    ["verified", "The CLI cannot resume the restore or validate the active version"],
  ]) {
    choose("result", status);
    expect(field("next")).toHaveTextContent(message);
    expect(field("next")).not.toHaveTextContent("--confirm-review");
    expect(missing("history")).toBeNull();
  }
  act(() => setLocale("zh-CN"));
  expect(field("guide")).toHaveTextContent("普通备份及自动轮换不包含此记录");
  expect(field("next")).toHaveTextContent("CLI 无权继续还原");
  ready();
  expect(field("next")).toHaveTextContent("仅使用所选 change=true 行");
  choose("source", "unknown");
  expect(field("stop")).toHaveTextContent("不得用现场日志自证");
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("preserves the IME candidate, returns focus on Escape and invalidates each old owner context", () => {
  const { rerender } = render(<BackupPreviousAgents />);
  start();
  ready();
  for (const composing of [{ isComposing: true }, { keyCode: 229 }]) {
    fireEvent.keyDown(field("history"), { key: "Escape", ...composing });
    expect(field("next")).toHaveTextContent("--ordinal 0");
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

const copy = (name: string) => screen.getByTestId("backup-copy-" + name);
const pickCopy = (name: string, value: string) => fireEvent.change(copy(name), { target: { value } });
function completed(count: string) {
  render(<BackupPreviousAgents />);
  start();
  choose("source", "families");
  choose("count", count);
  expect(missing("preview")).toBeNull();
  expect(missing("command")).toBeNull();
  tick("cleared");
}

it.each(["1", "2", "3"])("binds each independent closed-copy check to %s original files", (count) => {
  completed(count);
  expect(field("copies")).toHaveTextContent("agent-cleanup-<id>.sha256");
  expect(field("copies")).toHaveTextContent("scope=closed-copy");
  expect(field("preview")).toHaveTextContent("--closed-copies <id> --staged-files " + count
    + " --commit-sha256 <original> --stage-sha256 <paired> --cleanup-sha256 <completed> --verified-independent-record");
  expect(field("preview")).not.toHaveTextContent("--tail-sha256");
  expect(field("preview")).not.toHaveTextContent("--confirm-review");
  expect(within(field("guide")).queryByRole("textbox")).toBeNull();
  pickCopy("result", "eligible");
  pickCopy("family", "previous");
  pickCopy("file", "orchestration.db-wal");
  expect(copy("history")).toBeDisabled();
  for (const name of ["both", "members", "journal", "history"]) {
    expect(screen.queryByTestId("backup-copy-apply")).toBeNull();
    fireEvent.click(copy(name));
  }
  expect(copy("apply")).toHaveTextContent("--protect-closed-copy <id> --staged-files " + count);
  expect(copy("apply")).toHaveTextContent("--verified-independent-record --verified-cleanup-complete --family previous");
  expect(copy("apply")).toHaveTextContent("--agent-file orchestration.db-wal --bytes <bytes>");
  expect(copy("apply")).toHaveTextContent("--confirm-review <review> --json");
  expect(copy("apply")).not.toHaveTextContent("--protect-staged-copy");
  pickCopy("family", "rolling");
  expect(copy("file")).toHaveValue("");
  expect(screen.queryByTestId("backup-copy-apply")).toBeNull();
  pickCopy("file", "orchestration.db");
  expect(copy("both")).not.toBeChecked();
  choose("count", count === "2" ? "3" : "2");
  expect(field("cleared")).not.toBeChecked();
  expect(missing("preview")).toBeNull();
  expect(screen.queryByTestId("backup-copy-result")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("keeps closed recovery, incomplete results and original numbered evidence distinct", () => {
  completed("3");
  pickCopy("result", "blocked");
  expect(copy("next")).toHaveTextContent("Stop and retain the original journal");
  pickCopy("result", "applied");
  expect(copy("next")).toHaveTextContent("cleanupAttested=true");
  pickCopy("result", "verified");
  expect(copy("next")).toHaveTextContent("--agent-closed-members");
  expect(copy("next")).not.toHaveTextContent("--staged-ordinals");
  pickCopy("result", "incomplete");
  expect(screen.queryByTestId("backup-copy-apply")).toBeNull();
  tick("cleared");
  expect(missing("preview")).toBeNull();
  tick("cleared");
  expect(copy("result")).toHaveValue("");
  act(() => setLocale("zh-CN"));
  expect(field("copies")).toHaveTextContent("部分清理的记录不能代替最终记录");
  choose("source", "record");
  expect(missing("copies")).toBeNull();
  expect(field("command")).toHaveTextContent("--agent-closed-members");
  choose("source", "families");
  expect(field("count")).toHaveValue("");
  expect(missing("cleared")).toBeNull();
  act(() => vault.setState({ state: "locked" }));
  expect(missing("guide")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});
