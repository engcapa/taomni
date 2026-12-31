import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { BackupPreviousAgents } from "./BackupPreviousAgents";

const controls = vi.hoisted(() => ({ invoke: vi.fn(), label: vi.fn(), platform: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: controls.invoke }));
vi.mock("../../../lib/windowLabel", () => ({ currentWindowLabel: controls.label }));
vi.mock("../../../lib/runtime", async (original) => ({
  ...await original<typeof import("../../../lib/runtime")>(),
  getAppPlatform: controls.platform,
  isTauriRuntime: () => true,
}));

const initial = getLocale();
const toggle = () => screen.getByTestId("backup-journal-toggle");
const phase = () => screen.getByTestId("backup-journal-phase");
const row = (name: string) => screen.getByTestId("backup-input-" + name);
const absent = (name: string) => expect(screen.queryByTestId("backup-input-" + name)).toBeNull();
const change = (node: HTMLElement, value: string) => fireEvent.change(node, { target: { value } });
const pick = (name: string, value: string) => change(row(name), value);
const check = (name: string) => fireEvent.click(row(name));
const options = (name: string) => within(row(name)).getAllByRole("option").map((node) => node.getAttribute("value"));
const primary = "orchestration.db";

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
  setLocale(initial);
  expect(controls.invoke).not.toHaveBeenCalled();
});

const approvals = ["one", "roles", "journal", "empty", "history"];

function begin(state = "replacing") {
  render(<BackupPreviousAgents />);
  fireEvent.click(toggle());
  expect(screen.getByTestId("backup-journal-result")).toHaveFocus();
  change(phase(), "firstInputs");
  expect(screen.getByTestId("backup-journal-guide")).toHaveTextContent("A missing old file is a reason to stop");
  expect(row("state")).toHaveValue("");
  expect(options("state")).toEqual(["", "unchanged", "replacing"]);
  absent("preview");
  absent("result");
  pick("state", state);
  expect(row("preview").textContent).toBe("taomni-cli orchestration profile-privacy --agent-first-inputs"
    + " --input-state " + state + ' --profile-dir "<data-directory>" --json');
  for (const phrase of ["scope=first-restore-input", "originalRollingAgentSlotsEmpty=true",
    "current.rollingFiles=0", "current.rolling=[]", "committed=false", "applied=false"]) {
    expect(row("guide")).toHaveTextContent(phrase);
  }
  expect(within(row("guide")).queryByRole("textbox")).toBeNull();
  absent("active");
  pick("result", "eligible");
  expect(row("rolling")).toBeDisabled();
  pick("active", "2");
  pick("staged", "2");
  expect(row("rolling")).toHaveValue("");
  expect(options("rolling")).toEqual(["", "0"]);
  expect(row("numbered")).toBeDisabled();
  absent("source");
}

function inventory(state = "replacing") {
  begin(state);
  pick("rolling", "0");
  if (state === "replacing") {
    expect(options("replaced")).toEqual(["", "1", "2"]);
    pick("replaced", "1");
    expect(options("removed")).toEqual(["", "0", "1", "2", "3"]);
    pick("removed", "0");
  } else {
    absent("replaced");
    absent("removed");
  }
  expect(options("numbered")).toEqual(["", "3", "4", "5", "6"]);
  pick("numbered", "3");
  expect(options("source")).toEqual(["", "active", "staged"]);
  absent("file");
}

function approve() {
  for (const step of approvals) {
    absent("apply");
    expect(row(step)).toBeEnabled();
    check(step);
  }
  return within(row("apply")).getByText(/^taomni-cli orchestration/).textContent;
}

function ready() {
  inventory();
  pick("source", "active");
  pick("file", primary);
  expect(approve()).toContain("--agent-protect-first-input");
}

it.each([
  ["replacing", "active", primary],
  ["replacing", "active", primary + "-wal"],
  ["replacing", "active", primary + "-shm"],
  ["replacing", "staged", primary],
  ["unchanged", "active", primary + "-journal"],
  ["unchanged", "staged", primary],
])("binds %s %s %s and all four vacant slots to the same exact template", (state, source, name) => {
  inventory(state);
  pick("source", source);
  expect(options("file")).toEqual(source === "staged" ? ["", primary]
    : ["", primary, primary + "-wal", primary + "-shm", primary + "-journal"]);
  pick("file", name);
  expect(row("empty")).toHaveAccessibleName(/four empty Agent slots/);
  expect(row("empty")).toBeDisabled();
  expect(row("history")).toBeDisabled();
  expect(approve()).toBe("taomni-cli orchestration profile-privacy --agent-protect-first-input"
    + " --input-state " + state + " <id> --active-agent-files 2 --staged-files 2"
    + " --rolling-files 0 --numbered-files 3 --replaced-primaries " + (state === "replacing" ? "1" : "0")
    + " --removed-sidecars 0 --verified-original-intent --verified-no-prior-agent-copy"
    + " --source " + source + " --agent-file " + name + " --bytes <bytes>"
    + " --verified-uncommitted-inputs --verified-all-members --verified-original-journal"
    + ' --verified-read-only-history --profile-dir "<data-directory>" --confirm-review <review> --json');
  expect(within(row("guide")).queryByRole("link")).toBeNull();
});

it.each(["one", "roles", "journal", "empty", "history"])("clearing %s revokes every later first-input decision", (step) => {
  ready();
  check(step);
  absent("apply");
  expect(row(step)).not.toBeChecked();
  for (const later of approvals.slice(approvals.indexOf(step) + 1)) {
    expect(row(later)).not.toBeChecked();
    expect(row(later)).toBeDisabled();
  }
});

it.each([
  ["blocked", "Never replace a missing file or directory"],
  ["changed", "Discard all previous reviews"],
  ["incomplete", "Do not repeat the command"],
  ["applied", "noPriorAgentCopyAttested=true"],
  ["private", "check any numbered files"],
])("withdraws first-input authority when the owner reviews %s", (result, text) => {
  ready();
  pick("result", result);
  expect(row("next")).toHaveTextContent(text);
  expect(row("next")).not.toHaveTextContent("inspect the old rolling backup separately");
  absent("apply");
  absent("empty");
  pick("result", "eligible");
  expect(row("active")).toHaveValue("");
  absent("source");
});

it("keeps explicit zero separate from an unknown count and from the original workflow", () => {
  ready();
  pick("rolling", "");
  expect(row("numbered")).toBeDisabled();
  absent("apply");
  absent("source");
  change(phase(), "inputs");
  expect(row("state")).toHaveValue("");
  absent("preview");
  pick("state", "unchanged");
  expect(row("preview")).toHaveTextContent("--agent-uncommitted-inputs");
  pick("result", "eligible");
  pick("active", "1");
  pick("staged", "1");
  expect(options("rolling")).toEqual(["", "1", "2", "3", "4"]);
  pick("rolling", "1");
  pick("numbered", "1");
  pick("source", "staged");
  pick("file", primary);
  absent("empty");
  for (const item of ["one", "roles", "journal", "history"]) check(item);
  expect(row("apply")).toHaveTextContent("--agent-protect-uncommitted-input");
  expect(row("apply")).not.toHaveTextContent("--verified-no-prior-agent-copy");
  change(phase(), "firstInputs");
  expect(row("state")).toHaveValue("");
  absent("apply");
});

it("never transfers a staged claim to an active role of equal name or the same location again", () => {
  ready();
  pick("source", "staged");
  absent("apply");
  expect(row("file")).toHaveValue("");
  pick("file", primary);
  expect(row("empty")).toBeDisabled();
  expect(approve()).toContain("--source staged");
  pick("source", "active");
  absent("empty");
  pick("file", primary);
  expect(row("empty")).not.toBeChecked();
  approve();
  pick("file", primary + "-wal");
  absent("apply");
  expect(row("one")).not.toBeChecked();
  expect(row("empty")).toBeDisabled();
});

it("forces a fresh source after changing guarded counts or the replacement state", () => {
  ready();
  pick("removed", "1");
  expect(options("numbered")).toEqual(["", "4", "5", "6", "7"]);
  absent("source");
  absent("apply");
  pick("numbered", "4");
  pick("source", "active");
  pick("file", primary);
  expect(approve()).toContain("--removed-sidecars 1");
  pick("state", "unchanged");
  expect(row("result")).toHaveValue("");
  absent("apply");
  absent("active");
});

it("supports an actual one-DB first restore without suggesting nonexistent sidecars", () => {
  begin("unchanged");
  pick("active", "1");
  pick("staged", "1");
  pick("rolling", "0");
  expect(options("numbered")).toEqual(["", "1"]);
  pick("numbered", "1");
  pick("source", "active");
  expect(options("file")).toEqual(["", primary]);
  pick("file", primary);
  expect(approve()).toContain("--rolling-files 0 --numbered-files 1");
});

it("drops the template on lock and cannot inherit consent after another Vault epoch", () => {
  ready();
  act(() => vault.setState({ state: "locked" }));
  absent("guide");
  expect(screen.queryByTestId("backup-journal-toggle")).toBeNull();
  act(() => vault.setState({ state: "unlocked" }));
  expect(toggle()).toHaveAttribute("aria-expanded", "false");
  fireEvent.click(toggle());
  change(phase(), "firstInputs");
  expect(row("state")).toHaveValue("");
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  absent("guide");
  expect(toggle()).toHaveAttribute("aria-expanded", "false");
});

it("keeps localized empty-slot conditions visible through IME, Escape and focus return", () => {
  ready();
  act(() => setLocale("zh-CN"));
  expect(row("empty")).toHaveAccessibleName(/没有旧文件丢失/);
  expect(row("guide")).toHaveTextContent("原始与当前滚动 Agent 文件数");
  for (const options of [{ isComposing: true }, { keyCode: 229 }]) {
    fireEvent.keyDown(row("empty"), { key: "Escape", ...options });
    expect(row("apply")).toHaveTextContent("--verified-no-prior-agent-copy");
  }
  fireEvent.keyDown(row("empty"), { key: "Escape" });
  absent("guide");
  expect(toggle()).toHaveFocus();
  fireEvent.click(toggle());
  expect(phase()).toHaveValue("before");
});

it.each(["linux", "macos"])("does not expose first-input guidance on %s", (platform) => {
  controls.platform.mockReturnValue(platform);
  render(<BackupPreviousAgents />);
  expect(screen.queryByTestId("backup-journal-toggle")).toBeNull();
});

it("does not expose first-input guidance to another window", () => {
  controls.label.mockReturnValue("detached");
  render(<BackupPreviousAgents />);
  expect(screen.queryByTestId("backup-journal-toggle")).toBeNull();
});
