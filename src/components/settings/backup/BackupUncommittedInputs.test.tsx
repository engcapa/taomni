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

function start() {
  render(<BackupPreviousAgents />);
  fireEvent.click(toggle());
  expect(screen.getByTestId("backup-journal-result")).toHaveFocus();
  change(phase(), "inputs");
  expect(within(row("guide")).queryByRole("textbox")).toBeNull();
  expect(options("state")).toEqual(["", "unchanged", "replacing"]);
  absent("preview");
  absent("result");
}

function eligible(state = "replacing") {
  start();
  pick("state", state);
  expect(row("preview").textContent).toBe("taomni-cli orchestration profile-privacy --agent-uncommitted-inputs"
    + " --input-state " + state + ' --profile-dir "<data-directory>" --json');
  expect(row("guide")).toHaveTextContent("committed=false");
  absent("active");
  pick("result", "eligible");
  expect(row("staged")).toBeDisabled();
  expect(row("rolling")).toBeDisabled();
  expect(row("numbered")).toBeDisabled();
  absent("source");
}

function counts(state = "replacing") {
  eligible(state);
  pick("active", "2");
  pick("staged", "2");
  pick("rolling", "2");
  if (state === "replacing") {
    expect(row("removed")).toBeDisabled();
    pick("replaced", "1");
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
  for (const step of ["one", "roles", "journal", "history"]) {
    absent("apply");
    expect(row(step)).toBeEnabled();
    check(step);
  }
  return within(row("apply")).getByText(/^taomni-cli orchestration/).textContent;
}

function approved() {
  counts();
  pick("source", "active");
  pick("file", primary);
  expect(approve()).toContain("--source active");
}

it.each(["empty", "locked", "changing", "required", "other-window", "macos", "linux"])(
  "does not expose offline decisions to %s", (scope) => {
    if (scope === "empty" || scope === "locked") vault.setState({ state: scope });
    if (scope === "changing") vault.setState({ transitionPending: true });
    if (scope === "required") vault.setState({ requiresUnlock: true });
    if (scope === "other-window") controls.label.mockReturnValue("detached-7");
    if (scope === "macos" || scope === "linux") controls.platform.mockReturnValue(scope);
    render(<BackupPreviousAgents />);
    expect(screen.queryByTestId("backup-journal-toggle")).toBeNull();
    absent("guide");
  },
);

it.each([
  ["unchanged", "active", primary],
  ["unchanged", "active", primary + "-journal"],
  ["unchanged", "staged", primary],
  ["replacing", "active", primary + "-wal"],
  ["replacing", "active", primary + "-shm"],
  ["replacing", "staged", primary],
])("limits %s %s to the one approved %s template", (state, source, name) => {
  counts(state);
  pick("source", source);
  const files = source === "staged" ? [primary]
    : [primary, primary + "-wal", primary + "-shm", primary + "-journal"];
  expect(options("file")).toEqual(["", ...files]);
  pick("file", name);
  expect(row("one")).toHaveAccessibleName(new RegExp(source + " · " + name.replace(".", "\\.")));
  expect(row("roles")).toBeDisabled();
  expect(row("journal")).toBeDisabled();
  expect(row("history")).toBeDisabled();
  expect(approve()).toBe("taomni-cli orchestration profile-privacy --agent-protect-uncommitted-input"
    + " --input-state " + state + " <id> --active-agent-files 2 --staged-files 2"
    + " --rolling-files 2 --numbered-files 3 --replaced-primaries " + (state === "replacing" ? "1" : "0")
    + " --removed-sidecars 0 --verified-original-intent --source " + source
    + " --agent-file " + name + " --bytes <bytes> --verified-uncommitted-inputs"
    + " --verified-all-members --verified-original-journal --verified-read-only-history"
    + ' --profile-dir "<data-directory>" --confirm-review <review> --json');
  expect(within(row("guide")).queryByRole("link")).toBeNull();
});

it("reconciles a single Agent primary with deletions before offering a source", () => {
  eligible();
  pick("active", "1");
  pick("staged", "1");
  pick("rolling", "1");
  expect(options("replaced")).toEqual(["", "1"]);
  pick("replaced", "1");
  expect(options("removed")).toEqual(["", "0", "1", "2", "3"]);
  pick("removed", "2");
  expect(options("numbered")).toEqual(["", "3"]);
  pick("numbered", "3");
  pick("source", "active");
  expect(options("file")).toEqual(["", primary]);
  pick("file", primary);
  expect(approve()).toContain("--removed-sidecars 2");
  pick("removed", "0");
  expect(options("numbered")).toEqual(["", "1"]);
  absent("source");
  absent("apply");
});

it("bounds the maximum three-family prefix and resets an obsolete total", () => {
  eligible();
  pick("active", "1");
  pick("staged", "3");
  pick("rolling", "4");
  pick("replaced", "3");
  expect(options("removed").at(-1)).toBe("9");
  pick("removed", "9");
  expect(options("numbered")).toEqual(["", "12"]);
  pick("numbered", "12");
  pick("source", "staged");
  pick("file", primary);
  expect(approve()).toContain("--numbered-files 12 --replaced-primaries 3 --removed-sidecars 9");
  pick("active", "4");
  expect(row("staged")).toHaveValue("");
  expect(row("numbered")).toBeDisabled();
  absent("source");
  absent("apply");
  pick("staged", "1");
  pick("rolling", "1");
  pick("replaced", "1");
  expect(options("removed")).toEqual(["", "0"]);
});

it.each(["one", "roles", "journal", "history"])("revokes every later check after clearing %s", (item) => {
  approved();
  check(item);
  absent("apply");
  expect(row(item)).not.toBeChecked();
  const steps = ["one", "roles", "journal", "history"];
  for (const later of steps.slice(steps.indexOf(item) + 1)) {
    expect(row(later)).not.toBeChecked();
    expect(row(later)).toBeDisabled();
  }
});

it("does not transfer approvals to the same name in a different place or another role", () => {
  approved();
  pick("source", "staged");
  expect(row("file")).toHaveValue("");
  absent("apply");
  pick("file", primary);
  expect(row("one")).not.toBeChecked();
  expect(approve()).toContain("--source staged");
  pick("source", "active");
  pick("file", primary);
  expect(row("one")).not.toBeChecked();
  approve();
  pick("file", primary + "-wal");
  absent("apply");
  expect(row("one")).not.toBeChecked();
});

it.each([
  ["blocked", "Preserve every file"],
  ["changed", "Discard all previous reviews"],
  ["incomplete", "Do not repeat the command"],
  ["applied", "rollingChanged=false"],
  ["private", "inspect the old rolling backup separately"],
])("drops the earlier authority on %s and requires a new preview", (result, message) => {
  approved();
  pick("result", result);
  expect(row("next")).toHaveTextContent(message);
  absent("active");
  absent("apply");
  pick("result", "eligible");
  expect(row("active")).toHaveValue("");
  absent("source");
});

it("rejects a stale decision after changing the phase or original Vault generation", () => {
  approved();
  pick("state", "unchanged");
  expect(row("result")).toHaveValue("");
  absent("apply");
  absent("source");
  change(phase(), "original");
  absent("guide");
  expect(screen.getByTestId("backup-original-state")).toHaveValue("");
  change(phase(), "inputs");
  expect(row("state")).toHaveValue("");
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  absent("guide");
  expect(screen.queryByTestId("backup-journal-guide")).toBeNull();
});

it("discards the confirmed template on lock without creating another decision upon unlock", () => {
  approved();
  act(() => vault.setState({ state: "locked" }));
  absent("guide");
  expect(screen.queryByTestId("backup-journal-toggle")).toBeNull();
  act(() => vault.setState({ state: "unlocked" }));
  expect(toggle()).toHaveAttribute("aria-expanded", "false");
  absent("guide");
});

it("keeps the Chinese explanation, Escape ownership and IME composition local to the guide", () => {
  approved();
  act(() => setLocale("zh-CN"));
  expect(row("guide")).toHaveTextContent("现用 Agent 文件数");
  expect(row("one")).toHaveAccessibleName(/本次也只选 active/);
  for (const options of [{ isComposing: true }, { keyCode: 229 }]) {
    fireEvent.keyDown(row("history"), { key: "Escape", ...options });
    expect(row("apply")).toHaveTextContent("--input-state replacing");
  }
  fireEvent.keyDown(row("history"), { key: "Escape" });
  absent("guide");
  expect(toggle()).toHaveFocus();
  fireEvent.click(toggle());
  expect(phase()).toHaveValue("before");
  absent("apply");
});
