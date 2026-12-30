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

const field = (id: string) => screen.getByTestId("backup-ordinal-" + id);
const missing = (id: string) => screen.queryByTestId("backup-ordinal-" + id);
const pick = (id: string, value: string) => fireEvent.change(field(id), { target: { value } });
const phase = (value: string) => fireEvent.change(screen.getByTestId("backup-journal-phase"), { target: { value } });
const tick = (id: string) => fireEvent.click(field(id));

const start = () => {
  open();
  phase("ordinal");
};
function target(layout = "three", ordinal = "4") {
  pick("layout", layout);
  pick("source", "originals");
  pick("result", "eligible");
  pick("member", ordinal);
}

function approve() {
  expect(field("journal")).toBeDisabled();
  expect(field("history")).toBeDisabled();
  tick("members");
  expect(field("history")).toBeDisabled();
  tick("journal");
  expect(missing("apply")).toBeNull();
  tick("history");
  expect(field("apply")).toHaveTextContent("--verified-all-members --verified-original-journal --verified-read-only-history");
  expect(field("apply")).toHaveTextContent("--confirm-review <review> --json");
}

const roles = ["notes.db", "orchestration.db", "taomni.db"] as const;
const layouts = [
  ["one", 1, 0, [roles[1]]],
  ["two", 2, 0, roles.slice(1)],
  ["three", 3, 0, roles],
  ["twoOne", 2, 1, [roles[1]]],
  ["threeOne", 3, 1, roles.slice(1)],
  ["threeTwo", 3, 2, [roles[1]]],
] as const;

it.each(layouts)("binds the original numbered slots in %s, including absent siblings", (layout, count, cleared, names) => {
  render(<BackupPreviousAgents />);
  start();
  expect(field("layout")).toHaveValue("");
  expect(within(field("layout")).getAllByRole("option")).toHaveLength(7);
  expect(missing("command")).toBeNull();
  expect(field("stop")).toHaveTextContent("writable or unknown history");
  pick("layout", layout);
  expect(field("records")).toHaveTextContent("agent-stage-<id>.sha256");
  if (cleared) expect(field("records")).toHaveTextContent("agent-stage-tail-<id>-" + cleared + ".sha256");
  else expect(field("records")).not.toHaveTextContent("stage-tail");
  pick("source", "unknown");
  expect(field("missing")).toHaveTextContent(cleared ? "Stop here" : "Stop and preserve all files");
  expect(missing("command")).toBeNull();
  pick("source", "originals");
  const args = " <id> --staged-files " + count + " --cleared " + cleared
    + " --commit-sha256 <commit> --stage-sha256 <stage>" + (cleared ? " --tail-sha256 <tail>" : "")
    + " --verified-independent-record";
  expect(field("command").textContent).toBe("taomni-cli orchestration profile-privacy --staged-ordinals" + args
    + ' --profile-dir "<data-directory>" --json');
  expect(field("check")).toHaveTextContent("tailMatched=" + Boolean(cleared));
  expect(field("check").textContent?.split("in order for ")[1]).toBe(names.join(", ") + ".");
  expect(missing("member")).toBeNull();
  pick("result", "eligible");
  const options = within(field("member")).getAllByRole("option");
  expect(options).toHaveLength(5);
  for (const [index, suffix] of ["", "-journal", "-shm", "-wal"].entries()) {
    const ordinal = index + (count === 3 ? 4 : 0);
    const name = "orchestration.db" + suffix;
    expect(options[index + 1]).toHaveTextContent(ordinal + " · " + name);
    pick("member", String(ordinal));
    expect(field("members")).not.toBeChecked();
    expect(missing("apply")).toBeNull();
    approve();
    expect(field("apply").querySelector("code")?.textContent).toBe(
      "taomni-cli orchestration profile-privacy --protect-staged-ordinal" + args
      + " --ordinal " + ordinal + " --agent-file " + name + " --bytes <bytes>"
      + " --verified-all-members --verified-original-journal --verified-read-only-history"
      + ' --profile-dir "<data-directory>" --confirm-review <review> --json');
  }
  expect(guide().querySelector('input:not([type="checkbox"]),textarea')).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("withdraws downstream decisions on a change to any earlier assertion, file, record or phase", () => {
  render(<BackupPreviousAgents />);
  start();
  target("threeTwo", "7");
  approve();
  tick("members");
  expect(missing("apply")).toBeNull();
  expect(field("journal")).not.toBeChecked();
  expect(field("history")).not.toBeChecked();
  approve();
  tick("journal");
  expect(field("history")).not.toBeChecked();
  expect(field("history")).toBeDisabled();
  pick("member", "5");
  approve();
  pick("source", "unknown");
  expect(missing("member")).toBeNull();
  pick("source", "originals");
  expect(field("result")).toHaveValue("");
  target("threeTwo", "4");
  approve();
  pick("layout", "threeOne");
  expect(field("source")).toHaveValue("");
  expect(missing("apply")).toBeNull();
  phase("group");
  expect(missing("guide")).toBeNull();
  expect(screen.getByTestId("backup-group-layout")).toHaveValue("");
  phase("ordinal");
  expect(field("layout")).toHaveValue("");
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("distinguishes each status and never grants action from a past result", () => {
  render(<BackupPreviousAgents />);
  start();
  target();
  approve();
  for (const [option, text] of [
    ["blocked", "Keep every file"],
    ["changed", "Discard the old review"],
    ["incomplete", "Do not repeat"],
    ["applied", "stagedChanged=false"],
    ["verified", "current.remainingChanges=0"],
  ]) {
    pick("result", option);
    expect(field("result")).toHaveTextContent("current.remainingChanges=0");
    expect(field("next")).toHaveTextContent(text);
    expect(missing("member")).toBeNull();
    expect(missing("apply")).toBeNull();
  }
  pick("result", "eligible");
  expect(field("member")).toHaveValue("");
  act(() => setLocale("zh-CN"));
  pick("member", "7");
  approve();
  expect(field("apply")).toHaveTextContent("该命令不会更改暂存文件");
  expect(field("apply")).toHaveTextContent("--ordinal 7 --agent-file orchestration.db-wal");
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("preserves IME Escape, returns focus on cancellation and clears the guide on profile, window or platform changes", () => {
  const { rerender } = render(<BackupPreviousAgents />);
  start();
  target();
  approve();
  for (const composing of [{ isComposing: true }, { keyCode: 229 }]) {
    fireEvent.keyDown(field("history"), { key: "Escape", ...composing });
    expect(field("apply")).toBeVisible();
  }
  fireEvent.keyDown(field("history"), { key: "Escape" });
  expect(toggle()).toHaveFocus();
  expect(missing("apply")).toBeNull();
  start();
  expect(field("layout")).toHaveValue("");
  target();
  approve();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(missing("guide")).toBeNull();
  start();
  target();
  approve();
  act(() => vault.setState({ transitionPending: true }));
  expect(missing("guide")).toBeNull();
  act(() => vault.setState({ transitionPending: false }));
  start();
  expect(field("layout")).toHaveValue("");
  expect(guide()).not.toHaveTextContent("--confirm-review");
  controls.label.mockReturnValue("other");
  rerender(<BackupPreviousAgents />);
  expect(missing("guide")).toBeNull();
  controls.label.mockReturnValue("main");
  controls.platform.mockReturnValue("linux");
  rerender(<BackupPreviousAgents />);
  expect(screen.queryByTestId("backup-journal-toggle")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});
