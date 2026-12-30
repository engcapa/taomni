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

const copy = (name: string) => screen.getByTestId("backup-copy-" + name);
const absent = (name: string) => screen.queryByTestId("backup-copy-" + name);
const selectCopy = (name: string, value: string) => fireEvent.change(copy(name), { target: { value } });
const confirmCopy = () => {
  for (const name of ["both", "members", "journal", "history"]) {
    expect(absent("apply")).toBeNull();
    expect(copy(name)).toBeEnabled();
    fireEvent.click(copy(name));
  }
};

function copies(layout: string) {
  open();
  phase("copies");
  pick("layout", layout);
  pick("source", "originals");
  selectCopy("result", "eligible");
  selectCopy("family", "previous");
  selectCopy("file", "orchestration.db");
}

it.each([
  ["one", 1, 0], ["two", 2, 0], ["three", 3, 0], ["twoOne", 2, 1], ["threeOne", 3, 1], ["threeTwo", 3, 2],
] as const)("separates both copies and the numbered review for the %s layout", (layout, count, cleared) => {
  render(<BackupPreviousAgents />);
  copies(layout);
  expect(field("command")).toHaveTextContent("--staged-copies <id> --staged-files " + count + " --cleared " + cleared);
  expect(field("command").textContent?.includes("--tail-sha256 <tail>")).toBe(cleared > 0);
  expect(field("check")).toHaveTextContent("scope=staged-copy");
  expect(missing("result")).toBeNull();
  for (const name of ["members", "journal", "history"]) expect(copy(name)).toBeDisabled();
  confirmCopy();
  expect(copy("apply")).toHaveTextContent("--family previous --agent-file orchestration.db --bytes <bytes>");
  expect(copy("apply")).toHaveTextContent("--verified-both-families --verified-all-members");
  expect(copy("apply")).not.toHaveTextContent("--ordinal");
  selectCopy("family", "rolling");
  expect(copy("file")).toHaveValue("");
  expect(absent("apply")).toBeNull();
  selectCopy("file", "orchestration.db");
  expect(copy("both")).not.toBeChecked();
  confirmCopy();
  expect(copy("apply")).toHaveTextContent("--family rolling --agent-file orchestration.db --bytes <bytes>");
  phase("ordinal");
  expect(field("layout")).toHaveValue("");
  expect(absent("apply")).toBeNull();
  expect(missing("command")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("withdraws the final command for every changed selector and review prerequisite", () => {
  render(<BackupPreviousAgents />);
  copies("threeOne");
  expect(within(copy("file")).getAllByRole("option")).toHaveLength(5);
  for (const suffix of ["-journal", "-shm", "-wal", ""]) {
    selectCopy("file", "orchestration.db" + suffix);
    expect(copy("both")).not.toBeChecked();
    confirmCopy();
    expect(copy("apply")).toHaveTextContent("--agent-file orchestration.db" + suffix + " --bytes <bytes>");
    fireEvent.click(copy("both"));
    for (const name of ["members", "journal", "history"]) {
      expect(copy(name)).not.toBeChecked();
      expect(copy(name)).toBeDisabled();
    }
    expect(absent("apply")).toBeNull();
  }
  confirmCopy();
  for (const mode of ["blocked", "changed", "incomplete", "applied", "verified"]) {
    selectCopy("result", mode);
    expect(copy("next")).toBeVisible();
    expect(absent("apply")).toBeNull();
    expect(absent("family")).toBeNull();
  }
  expect(copy("next")).toHaveTextContent("remainingCopyChanges=0");
  selectCopy("result", "eligible");
  expect(copy("family")).toHaveValue("");
  pick("source", "unknown");
  expect(field("missing")).toBeVisible();
  expect(absent("result")).toBeNull();
  expect(missing("command")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("keeps access local to the current unlocked Windows owner and respects composition and focus", () => {
  render(<BackupPreviousAgents />);
  copies("twoOne");
  confirmCopy();
  act(() => setLocale("zh-CN"));
  expect(copy("apply")).toHaveTextContent("用所选代次及文件对应的值替换");
  fireEvent.keyDown(copy("history"), { key: "Escape", isComposing: true });
  expect(copy("apply")).toBeVisible();
  fireEvent.keyDown(copy("history"), { key: "Escape" });
  expect(toggle()).toHaveFocus();
  expect(absent("apply")).toBeNull();
  copies("one");
  confirmCopy();
  act(() => vault.setState({ state: "locked", securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(absent("apply")).toBeNull();
  expect(missing("guide")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});
