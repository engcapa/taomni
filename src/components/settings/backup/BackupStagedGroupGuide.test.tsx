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

const field = (id: string) => screen.getByTestId("backup-group-" + id);
const missing = (id: string) => screen.queryByTestId("backup-group-" + id);
const pick = (id: string, value: string) => fireEvent.change(field(id), { target: { value } });
const phase = (value: string) => fireEvent.change(screen.getByTestId("backup-journal-phase"), { target: { value } });
const tick = (id: string) => fireEvent.click(field(id));
const roles = () => within(field("role")).getAllByRole("option").map((option) => option.getAttribute("value"));
const start = () => {
  open();
  phase("group");
};

const both = "orchestration.db,taomni.db";
const all = "notes.db," + both;
const options = () => within(field("shared")).getAllByRole("option").map((option) => option.getAttribute("value"));

function target(layout = "three", role = "agent") {
  pick("layout", layout);
  pick("role", role);
  pick("source", "originals");
  pick("result", "eligible");
  pick("shared", layout === "three" ? all : both);
  pick("numbered", "3");
  pick("previous", "0");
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

it("requires independent custody and never requests the actual path, receipt or proof", () => {
  render(<BackupPreviousAgents />);
  start();
  expect(field("layout")).toHaveValue("");
  expect(missing("command")).toBeNull();
  expect(field("stop")).toHaveTextContent("writable or unknown history");
  pick("layout", "two");
  expect(roles()).toEqual(["", "agent", "sessions"]);
  expect(field("records")).toHaveTextContent("agent-stage-<id>.sha256");
  expect(field("records")).not.toHaveTextContent("stage-tail");
  pick("role", "agent");
  pick("source", "unknown");
  expect(field("missing")).toHaveTextContent("Stop and preserve all files");
  expect(missing("command")).toBeNull();
  pick("source", "originals");
  expect(field("command").textContent).toBe("taomni-cli orchestration profile-privacy --staged-group orchestration.db <id>"
    + ' --staged-files 2 --cleared 0 --commit-sha256 <commit> --stage-sha256 <stage>'
    + ' --verified-independent-record --profile-dir "<data-directory>" --json');
  expect(field("order")).toHaveTextContent("stagingComplete=true and tailMatched=false");
  expect(field("guide").querySelector("input, textarea, [contenteditable], button")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it.each([
  ["two", "agent", "orchestration.db"],
  ["two", "sessions", "taomni.db"],
  ["three", "notes", "notes.db"],
  ["three", "agent", "orchestration.db"],
  ["three", "sessions", "taomni.db"],
  ["partial", "agent", "orchestration.db"],
  ["partial", "sessions", "taomni.db"],
])("binds layout %s and target %s to the original order, only offering subsets containing that target", (layout, role, name) => {
  render(<BackupPreviousAgents />);
  start();
  target(layout, role);
  const list = layout === "three" ? all : both;
  const args = name + " <id> --staged-files " + (layout === "two" ? 2 : 3) + " --cleared " + (layout === "partial" ? 1 : 0);
  expect(roles()).toEqual(layout === "three" ? ["", "notes", "agent", "sessions"] : ["", "agent", "sessions"]);
  expect(field("command")).toHaveTextContent("--staged-group " + args);
  expect(field("order")).toHaveTextContent(list.replaceAll(",", ", "));
  expect(options()).toHaveLength(layout === "three" ? 5 : 3);
  for (const value of options().slice(1)) {
    const items = value!.split(",");
    expect(items).toContain(name);
    expect(items).toEqual(list.split(",").filter((entry) => items.includes(entry)));
  }
  approve();
  const proof = " --commit-sha256 <commit> --stage-sha256 <stage>" + (layout === "partial" ? " --tail-sha256 <tail>" : "");
  expect(field("apply").querySelector("code")?.textContent).toBe(
    "taomni-cli orchestration profile-privacy --protect-staged-group " + args + " --sizes <sizes> --read-shared " + list
    + " --numbered-files 3 --previous-files 0 --verified-all-members --verified-original-journal --verified-read-only-history"
    + proof + ' --verified-independent-record --profile-dir "<data-directory>" --confirm-review <review> --json');
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("requires the extra step witness after Notes removal and invalidates every later decision on earlier changes", () => {
  render(<BackupPreviousAgents />);
  start();
  target("partial");
  expect(field("records")).toHaveTextContent("agent-stage-tail-<id>-1.sha256");
  expect(field("command")).toHaveTextContent("--cleared 1");
  expect(field("order")).toHaveTextContent("stagingComplete=false and tailMatched=true");
  pick("numbered", "2");
  expect(field("mismatch")).toHaveTextContent("3 to 12");
  expect(missing("members")).toBeNull();
  pick("numbered", "12");
  approve();
  for (const [id, value] of [["shared", "orchestration.db"], ["numbered", "3"], ["previous", "4"]]) {
    pick(id, value);
    expect(missing("apply")).toBeNull();
    expect(field("members")).not.toBeChecked();
    approve();
  }
  tick("members");
  expect(field("journal")).not.toBeChecked();
  expect(field("history")).not.toBeChecked();
  expect(missing("apply")).toBeNull();
  approve();
  pick("role", "sessions");
  expect(field("source")).toHaveValue("");
  expect(missing("command")).toBeNull();
  pick("source", "unknown");
  expect(field("missing")).toHaveTextContent("Never compute a replacement hash");
  pick("layout", "three");
  expect(field("role")).toHaveValue("");
  expect(missing("source")).toBeNull();
  phase("tail");
  expect(missing("guide")).toBeNull();
  phase("group");
  expect(field("layout")).toHaveValue("");
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("separates blocked, changed, lost and completed replies and requires fresh evidence even after success", () => {
  render(<BackupPreviousAgents />);
  start();
  target();
  approve();
  for (const [outcome, message] of [
    ["blocked", "Check the independent records"],
    ["changed", "Discard the old review"],
    ["incomplete", "Do not repeat the command"],
    ["applied", "membersAttested=true"],
    ["verified", "select one remaining role and obtain a new review"],
  ]) {
    pick("result", outcome);
    expect(field("next")).toHaveTextContent(message);
    expect(missing("apply")).toBeNull();
    expect(missing("members")).toBeNull();
  }
  act(() => setLocale("zh-CN"));
  expect(field("next")).toHaveTextContent("另选一份剩余文件重新预览");
  expect(field("guide")).toHaveTextContent("原件顺序");
  pick("result", "eligible");
  expect(field("shared")).toHaveValue("");
  expect(field("guide")).toHaveTextContent("本次预览的 current.readShared");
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
