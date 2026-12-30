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

const field = (id: string) => screen.getByTestId("backup-tail-" + id);
const missing = (id: string) => screen.queryByTestId("backup-tail-" + id);
const pick = (id: string, value: string) => fireEvent.change(field(id), { target: { value } });
const phase = (value: string) => fireEvent.change(screen.getByTestId("backup-journal-phase"), { target: { value } });
const tick = (id: string) => fireEvent.click(field(id));
const roles = () => within(field("role")).getAllByRole("option").map((option) => option.getAttribute("value"));
const start = () => {
  open();
  phase("tail");
};

function counts(numbered = "3", previous = "0") {
  pick("numbered", numbered);
  pick("previous", previous);
}

function target(layout = "three-one", role = "sessions") {
  pick("layout", layout);
  pick("role", role);
  pick("source", "originals");
  pick("result", "eligible");
  counts();
}

function confirm() {
  expect(field("history")).toBeDisabled();
  tick("original");
  expect(missing("next")).toBeNull();
  tick("history");
  expect(field("next")).toHaveTextContent("--verified-original-journal --verified-read-only-history");
  expect(field("next")).toHaveTextContent("--confirm-review <review> --json");
}

it("separates the three completed prefixes from both older complete group guides and requests no private data", () => {
  render(<BackupPreviousAgents />);
  start();
  expect(field("layout")).toHaveValue("");
  expect(missing("role")).toBeNull();
  expect(field("guide")).toHaveTextContent("all three originals from independent custody");
  expect(field("restrictions")).toHaveTextContent("Never recreate a missing file");
  pick("layout", "two-one");
  expect(roles()).toEqual(["", "agent"]);
  expect(field("order")).toHaveTextContent("Removed taomni.db");
  expect(missing("source")).toBeNull();
  pick("role", "agent");
  expect(field("records")).toHaveTextContent("agent-stage-tail-<id>-1.sha256");
  pick("source", "unknown");
  expect(field("stop")).toHaveAttribute("role", "alert");
  expect(missing("command")).toBeNull();
  pick("source", "originals");
  expect(field("command")).toHaveTextContent("--staged-tail orchestration.db <id> --staged-files 2 --cleared 1");
  expect(field("command")).toHaveTextContent("--tail-sha256 <tail> --verified-independent-record");
  expect(field("guide")).toHaveTextContent("stagingComplete=false");
  expect(field("guide")).toHaveTextContent("remainingFiles=1");
  expect(field("guide")).not.toHaveTextContent("--agent-staged-remainder");
  expect(within(guide()).queryByRole("textbox")).toBeNull();
  phase("remainder");
  expect(missing("guide")).toBeNull();
  fireEvent.change(screen.getByTestId("backup-remainder-source"), { target: { value: "pair" } });
  expect(screen.getByTestId("backup-remainder-command")).toHaveTextContent("--agent-staged-remainder");
  phase("companion");
  expect(screen.getByTestId("backup-companion-role")).toHaveValue("");
  phase("tail");
  expect(field("layout")).toHaveValue("");
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("binds each owner decision to the original group even when all staged contents are identical", () => {
  render(<BackupPreviousAgents />);
  start();
  target();
  expect(roles()).toEqual(["", "agent", "sessions"]);
  expect(field("order")).toHaveTextContent("Removed notes.db");
  expect(field("guide")).toHaveTextContent("current.name=taomni.db, stagedFiles=3, cleared=1, remainingFiles=2");
  counts("2");
  expect(field("mismatch")).toHaveAttribute("role", "alert");
  expect(missing("original")).toBeNull();
  counts("12", "4");
  confirm();
  expect(field("next")).toHaveTextContent("--protect-staged-tail taomni.db <id> --staged-files 3 --cleared 1");
  expect(field("next")).toHaveTextContent("--bytes <bytes> --numbered-files 12 --previous-files 4");
  pick("role", "agent");
  expect(field("source")).toHaveValue("");
  expect(missing("command")).toBeNull();
  expect(missing("next")).toBeNull();
  pick("source", "originals");
  expect(field("result")).toHaveValue("");
  pick("result", "eligible");
  counts();
  confirm();
  expect(field("next")).toHaveTextContent("--protect-staged-tail orchestration.db");
  pick("layout", "three-two");
  expect(roles()).toEqual(["", "agent"]);
  expect(field("role")).toHaveValue("");
  expect(missing("source")).toBeNull();
  pick("role", "agent");
  expect(field("records")).toHaveTextContent("agent-stage-tail-<id>-2.sha256");
  pick("source", "originals");
  expect(field("command")).toHaveTextContent("--staged-files 3 --cleared 2");
  expect(field("order")).toHaveTextContent("Removed notes.db then taomni.db");
  expect(missing("original")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("clears both historical declarations on any change, including the previous group count and evidence provenance", () => {
  render(<BackupPreviousAgents />);
  start();
  target("two-one", "agent");
  counts("9");
  expect(field("mismatch")).toHaveTextContent("2 to 8 numbered copies");
  counts("8", "0");
  confirm();
  pick("previous", "1");
  expect(field("original")).not.toBeChecked();
  expect(field("history")).toBeDisabled();
  expect(missing("next")).toBeNull();
  confirm();
  pick("numbered", "2");
  expect(missing("next")).toBeNull();
  confirm();
  tick("original");
  expect(field("history")).not.toBeChecked();
  expect(missing("next")).toBeNull();
  confirm();
  pick("source", "unknown");
  expect(missing("command")).toBeNull();
  expect(missing("history")).toBeNull();
  expect(missing("next")).toBeNull();
  pick("source", "originals");
  expect(field("result")).toHaveValue("");
  expect(missing("previous")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("shows owner-only recovery guidance for interrupted, stale and verified receipts in both languages", () => {
  render(<BackupPreviousAgents />);
  start();
  target();
  confirm();
  for (const [outcome, text] of [
    ["blocked", "Recheck the three original records"],
    ["changed", "Discard the old decision"],
    ["incomplete", "Do not repeat the command or re-enable sharing"],
    ["applied", "filesRemoved=false and restoreAuthorized=false"],
    ["verified", "Only restart normally if the original restore is still intended"],
  ]) {
    pick("result", outcome);
    expect(field("next")).toHaveTextContent(text);
    expect(field("next")).not.toHaveTextContent("--confirm-review");
    expect(missing("history")).toBeNull();
  }
  act(() => setLocale("zh-CN"));
  expect(field("guide")).toHaveTextContent("独立核实全部三份原始记录");
  expect(field("guide")).toHaveTextContent("会话库 · taomni.db");
  expect(field("order")).toHaveTextContent("已清除 notes.db");
  pick("result", "eligible");
  counts();
  confirm();
  expect(field("guide")).toHaveTextContent("仅需保护原暂存的 taomni.db");
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("keeps IME focus, cancels on Escape and drops the decision on Vault, platform or window changes", () => {
  const { rerender } = render(<BackupPreviousAgents />);
  start();
  target();
  confirm();
  for (const composing of [{ isComposing: true }, { keyCode: 229 }]) {
    fireEvent.keyDown(field("history"), { key: "Escape", ...composing });
    expect(field("next")).toHaveTextContent("--previous-files 0");
  }
  fireEvent.keyDown(field("history"), { key: "Escape" });
  expect(toggle()).toHaveFocus();
  expect(missing("next")).toBeNull();
  start();
  expect(field("layout")).toHaveValue("");
  target();
  confirm();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(missing("guide")).toBeNull();
  start();
  target("three-two", "agent");
  confirm();
  act(() => vault.setState({ transitionPending: true }));
  expect(missing("next")).toBeNull();
  act(() => vault.setState({ transitionPending: false }));
  start();
  expect(field("layout")).toHaveValue("");
  controls.label.mockReturnValue("other");
  rerender(<BackupPreviousAgents />);
  expect(missing("guide")).toBeNull();
  controls.label.mockReturnValue("main");
  controls.platform.mockReturnValue("linux");
  rerender(<BackupPreviousAgents />);
  expect(screen.queryByTestId("backup-journal-toggle")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});
