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

const element = (id: string) => screen.getByTestId("backup-rotation-" + id);
const missing = (id: string) => screen.queryByTestId("backup-rotation-" + id);
const choose = (id: string, value: string) => fireEvent.change(element(id), { target: { value } });
const phase = (value: string) => fireEvent.change(screen.getByTestId("backup-journal-phase"), { target: { value } });
function partial() {
  open();
  phase("partial");
}
function review() {
  choose("result", "eligible");
  choose("total", "5");
  choose("done", "3");
}

it("keeps original and interrupted instructions distinct without accepting identifiers, paths or approvals", () => {
  render(<BackupPreviousAgents />);
  open();
  expect(screen.getByTestId("backup-journal-result")).toHaveFocus();
  expect(screen.getByTestId("backup-journal-phase")).toHaveValue("before");
  expect(missing("guide")).toBeNull();
  fireEvent.change(screen.getByTestId("backup-journal-result"), { target: { value: "eligible" } });
  expect(guide()).not.toHaveTextContent("--confirm-review");
  fireEvent.change(screen.getByTestId("backup-journal-member"), { target: { value: "3" } });
  fireEvent.click(screen.getByTestId("backup-journal-verified"));
  fireEvent.click(screen.getByTestId("backup-journal-history"));
  expect(guide()).toHaveTextContent('--agent-journal-member "<id>" --ordinal 3');
  phase("partial");
  expect(guide()).not.toHaveTextContent("--agent-journal-member");
  expect(guide()).toHaveTextContent("Preserve the journal, instruction, staging, numbered files and both backup sets");
  expect(guide()).toHaveTextContent("If another user ever had write access or the history is unknown, stop");
  expect(guide()).toHaveTextContent("Do not create missing files or locks");
  expect(guide()).toHaveTextContent("Old files move in order from the database to WAL, SHM and journal");
  expect(guide()).toHaveTextContent("moved and remainingOld");
  expect(guide()).toHaveTextContent("published and pendingPublish");
  expect(element("command").textContent).toBe('taomni-cli orchestration profile-privacy --agent-rotating-members --profile-dir "<data-directory>" --json');
  expect(element("command")).not.toHaveTextContent("--confirm-review");
  expect(element("result")).toHaveValue("");
  expect(within(guide()).queryByRole("button")).toBeNull();
  expect(within(guide()).queryByRole("textbox")).toBeNull();
  review();
  phase("before");
  expect(missing("guide")).toBeNull();
  expect(screen.getByTestId("backup-journal-result")).toHaveValue("");
  expect(guide()).not.toHaveTextContent("--confirm-review");
  phase("partial");
  expect(element("result")).toHaveValue("");
  expect(missing("done")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("only explains a positive completed count strictly below the total and clears stale steps on every edit", () => {
  render(<BackupPreviousAgents />);
  partial();
  choose("result", "eligible");
  expect(element("done")).toBeDisabled();
  expect(missing("next")).toBeNull();
  expect(within(element("total")).getAllByRole("option")).toHaveLength(8);
  for (let total = 2; total <= 8; total++) {
    choose("total", String(total));
    expect(element("done")).toBeEnabled();
    expect(element("done")).toHaveValue("0");
    expect(missing("next")).toBeNull();
    const counts = within(element("done")).getAllByRole("option").map((o) => o.getAttribute("value"));
    expect(counts).toEqual(Array.from({ length: total }, (_, i) => String(i)));
    choose("done", String(total - 1));
    expect(element("next")).toHaveTextContent("--agent-rotating-member <id> --ordinal <number> --completed-steps " + (total - 1));
    expect(element("next")).toHaveTextContent("--verified-original-journal --verified-read-only-history");
    expect(element("next")).toHaveTextContent("--confirm-review <review> before --json");
  }
  choose("done", "0");
  expect(missing("next")).toBeNull();
  choose("total", "0");
  expect(element("done")).toBeDisabled();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("separates a failed check, a stale review, an uncertain permission and final verification in both languages", () => {
  render(<BackupPreviousAgents />);
  partial();
  review();
  for (const [result, expected] of [
    ["blocked", "Never move a file to make the check pass"],
    ["changed", "Discard all previous reviews"],
    ["incomplete", "Never reapply an old approval"],
    ["applied", "journalChanged=false, rotationChanged=false and restoreAuthorized=false"],
    ["verified", "Only the original startup recovery can proceed"],
  ]) {
    choose("result", result);
    expect(element("next")).toHaveTextContent(expected);
    expect(element("next")).not.toHaveTextContent("--confirm-review");
    expect(missing("total")).toBeNull();
  }
  choose("result", "eligible");
  expect(element("total")).toHaveValue("0");
  choose("total", "3");
  choose("done", "2");
  act(() => setLocale("zh-CN"));
  expect(element("next")).toHaveTextContent("--completed-steps 2");
  expect(element("next")).toHaveTextContent("仅该编号文件可收紧权限");
  choose("result", "blocked");
  expect(element("next")).toHaveTextContent("切勿为通过检查而移动文件");
  choose("result", "verified");
  expect(element("next")).toHaveTextContent("只能由原启动恢复流程继续");
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("keeps Escape inside IME composition then restores the offline guide button and discards every count", () => {
  render(<BackupPreviousAgents />);
  partial();
  review();
  fireEvent.keyDown(element("done"), { key: "Escape", isComposing: true });
  fireEvent.keyDown(element("done"), { key: "Escape", keyCode: 229 });
  expect(element("next")).toHaveTextContent("--completed-steps 3");
  fireEvent.keyDown(element("done"), { key: "Escape" });
  expect(toggle()).toHaveFocus();
  expect(missing("guide")).toBeNull();
  partial();
  expect(element("result")).toHaveValue("");
  expect(missing("total")).toBeNull();
  expect(missing("next")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("discards interrupted instructions on profile replacement, Vault transition, detachment and unsupported platforms", () => {
  const { rerender } = render(<BackupPreviousAgents />);
  partial();
  review();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(missing("guide")).toBeNull();
  expect(toggle()).toHaveAttribute("aria-expanded", "false");
  partial();
  review();
  act(() => vault.setState({ transitionPending: true }));
  expect(missing("guide")).toBeNull();
  act(() => vault.setState({ transitionPending: false }));
  expect(toggle()).toHaveAttribute("aria-expanded", "false");
  partial();
  review();
  controls.label.mockReturnValue("other");
  rerender(<BackupPreviousAgents />);
  expect(missing("guide")).toBeNull();
  controls.label.mockReturnValue("main");
  controls.platform.mockReturnValue("macos");
  rerender(<BackupPreviousAgents />);
  expect(screen.queryByTestId("backup-journal-toggle")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

const copy = (id: string) => screen.getByTestId("backup-copy-" + id);
const noCopy = (id: string) => expect(screen.queryByTestId("backup-copy-" + id)).toBeNull();
const setCopy = (id: string, value: string) => fireEvent.change(copy(id), { target: { value } });
const choices = (select: HTMLElement) => within(select).getAllByRole("option")
  .map((option) => (option as HTMLOptionElement).value);

function counts(moved: number, left: number, published: number, pending: number) {
  choose("moved", String(moved));
  choose("left", String(left));
  choose("published", String(published));
  choose("pending", String(pending));
  fireEvent.click(element("intent"));
  setCopy("result", "eligible");
}

function approve() {
  expect(copy("members")).toBeDisabled();
  for (const id of ["both", "members", "journal", "history"]) {
    noCopy("apply");
    fireEvent.click(copy(id));
  }
}

it("keeps old rolling files separate, accepts the move gap and forgets consent on every count change", () => {
  render(<BackupPreviousAgents />);
  partial();
  review();
  choose("result", "copies");
  expect(missing("next")).toBeNull();
  expect(missing("total")).toBeNull();
  expect(element("preview")).toHaveTextContent('--agent-rotating-copies --profile-dir "<data-directory>" --json');
  expect(element("copies")).toHaveTextContent("scope=rotating-copy");
  expect(element("left")).toBeDisabled();
  expect(element("intent")).toBeDisabled();
  noCopy("result");
  counts(2, 2, 0, 4);
  expect(element("position")).toHaveTextContent("Completed 2 of 8 steps. Only old files");
  expect(choices(element("left"))).toEqual(["", "0", "1", "2"]);
  expect(choices(element("published"))).toEqual(["", "0"]);
  setCopy("family", "previous");
  expect(choices(copy("file"))).toEqual(["", "orchestration.db", "orchestration.db-wal"]);
  setCopy("family", "rolling");
  expect(copy("family")).toHaveTextContent("Unmoved old");
  expect(choices(copy("file"))).toEqual(["", "orchestration.db-shm", "orchestration.db-journal"]);
  setCopy("file", "orchestration.db-shm");
  approve();
  expect(copy("apply")).toHaveTextContent("--agent-protect-rotating-copy <id> --moved-files 2 --remaining-old 2 --published-files 0 --pending-files 4 --verified-original-intent");
  expect(copy("apply")).toHaveTextContent("--family rolling --agent-file orchestration.db-shm --bytes <bytes>");
  expect(copy("apply")).toHaveTextContent("--confirm-review <review> --json");
  choose("pending", "1");
  expect(element("intent")).not.toBeChecked();
  noCopy("result");
  noCopy("apply");
  choose("left", "0");
  expect(element("published")).toHaveValue("");
  expect(element("pending")).toBeDisabled();
  expect(element("intent")).toBeDisabled();
  counts(1, 0, 0, 3);
  expect(element("position")).toHaveTextContent("no Agent files");
  expect(choices(copy("family"))).toEqual(["", "previous"]);
  setCopy("family", "previous");
  expect(choices(copy("file"))).toEqual(["", "orchestration.db"]);
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("limits the first published sidecars by the pending suffix and resets identical names across families", () => {
  render(<BackupPreviousAgents />);
  partial();
  choose("result", "copies");
  counts(0, 0, 1, 3);
  expect(choices(element("left"))).toEqual(["", "0"]);
  expect(choices(element("published"))).toEqual(["", "1", "2", "3"]);
  expect(choices(element("pending"))).toEqual(["", "1", "2", "3"]);
  expect(choices(copy("family"))).toEqual(["", "rolling"]);
  setCopy("family", "rolling");
  expect(choices(copy("file"))).toEqual(["", "orchestration.db-journal"]);
  counts(4, 0, 3, 1);
  expect(element("position")).toHaveTextContent("Completed 7 of 8 steps. Only new sidecars");
  setCopy("family", "previous");
  setCopy("file", "orchestration.db-wal");
  approve();
  expect(copy("apply")).toHaveTextContent("--family previous");
  setCopy("family", "rolling");
  noCopy("apply");
  expect(copy("file")).toHaveValue("");
  setCopy("file", "orchestration.db-wal");
  approve();
  expect(copy("apply")).toHaveTextContent("--family rolling");
  fireEvent.click(copy("members"));
  expect(copy("history")).toBeDisabled();
  noCopy("apply");
  setCopy("result", "blocked");
  expect(copy("next")).toHaveTextContent("Never move a file");
  setCopy("result", "applied");
  expect(copy("next")).toHaveTextContent("rotationChanged=false");
  setCopy("result", "verified");
  expect(copy("next")).toHaveTextContent("--agent-rotating-members");
  fireEvent.click(element("intent"));
  noCopy("next");
  choose("result", "eligible");
  expect(element("total")).toHaveValue("0");
  expect(missing("copies")).toBeNull();
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("clears the localized rotating-copy guide on a Vault epoch change or Escape after IME finishes", () => {
  setLocale("zh-CN");
  render(<BackupPreviousAgents />);
  partial();
  choose("result", "copies");
  counts(2, 0, 1, 1);
  expect(element("position")).toHaveTextContent("已完成 3 步，共 4 步");
  setCopy("family", "rolling");
  setCopy("file", "orchestration.db-shm");
  approve();
  fireEvent.keyDown(copy("history"), { key: "Escape", isComposing: true });
  expect(copy("apply")).toHaveTextContent("--pending-files 1");
  fireEvent.keyDown(copy("history"), { key: "Escape" });
  expect(toggle()).toHaveFocus();
  noCopy("apply");
  partial();
  choose("result", "copies");
  expect(element("moved")).toHaveValue("");
  counts(1, 0, 0, 1);
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(missing("copies")).toBeNull();
  noCopy("result");
  expect(controls.invoke).not.toHaveBeenCalled();
});
