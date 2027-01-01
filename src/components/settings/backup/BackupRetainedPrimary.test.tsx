import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { BackupPreviousAgents } from "./BackupPreviousAgents";

const invoke = vi.hoisted(() => vi.fn());
const surface = vi.hoisted(() => ({ window: "main", platform: "windows" }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("../../../lib/windowLabel", () => ({ currentWindowLabel: () => surface.window }));
vi.mock("../../../lib/runtime", async (original) => ({
  ...await original<typeof import("../../../lib/runtime")>(), getAppPlatform: () => surface.platform, isTauriRuntime: () => true,
}));

const locale = getLocale();
const toggle = () => screen.getByTestId("backup-journal-toggle");
const guide = () => screen.getByTestId("backup-journal-guide");
const field = (part: string) => screen.getByTestId("backup-retained-" + part);
const missing = (part: string) => expect(screen.queryByTestId("backup-retained-" + part)).toBeNull();
const pick = (part: string, value: string) => fireEvent.change(field(part), { target: { value } });

beforeEach(() => {
  setLocale("en");
  surface.platform = "windows";
  surface.window = "main";
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset();
  render(<BackupPreviousAgents />);
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  expect(invoke).not.toHaveBeenCalled();
});

function open() {
  fireEvent.click(toggle());
  fireEvent.change(screen.getByTestId("backup-restart-problem"), { target: { value: "retained" } });
}

function record() {
  open();
  pick("controls", "absent");
  pick("source", "independent");
  pick("history", "record");
  pick("generation", "independent");
  pick("record-result", "matched");
  pick("member-evidence", "independent");
}

function primary(slot = "0") {
  record();
  pick("member-result", "matched");
  pick("primary-slot", slot);
  pick("primary-scene", "missing");
}

it("permits only a previously matched independent primary and a sole, pre-existing absence", () => {
  record();
  missing("primary-slot");
  for (const result of ["terminal", "header", "journal", "selection", "digest", "unknown"]) {
    pick("member-result", result);
    missing("primary-slot");
    missing("primary-command");
  }
  pick("member-result", "matched");
  expect(guide()).toHaveTextContent("Never delete, rename or move any file");
  expect(field("primary-slot")).toHaveAccessibleName("Which primary does the matched independent record identify?");
  missing("primary-scene");
  for (const slot of ["other", "unknown", "1", "00", "04", "orchestration.db-wal", "8"]) {
    pick("primary-slot", slot);
    expect(guide()).toHaveTextContent("never shift a companion into its place");
    missing("primary-scene");
    missing("primary-command");
  }
  pick("primary-slot", "0");
  expect(field("primary-scene")).toHaveValue("");
  expect(field("primary-scene")).toHaveAccessibleName(
    "The active primary, published rolling primary and all other required files must remain in place. Was this numbered primary the only copy already missing before any handling?",
  );
  expect(field("primary-scene")).toHaveTextContent("Yes, only this numbered primary was already missing");
  for (const scene of ["present", "additional", "changed", "unknown", "invalid"]) {
    pick("primary-scene", scene);
    expect(guide()).toHaveTextContent("already the sole missing copy");
    missing("primary-command");
    missing("primary-result");
  }
  expect(guide().querySelector("input, button, code, textarea, a")).toBeNull();
});

it.each(["0", "4"])("shows only a fixed primary and original slot %s without taking actual evidence", (slot) => {
  primary(slot);
  const command = field("primary-command");
  expect(command.textContent).toBe(
    'taomni-cli orchestration profile-privacy --agent-retained-published-primary --member-digest-and-journal-stdin --commit-sha256 "<independent-commit-digest>" --original-generation "<independent-generation>" --restore-id "<original-id>" --ordinal '
    + slot + ' --agent-file "orchestration.db" --verified-independent-record --verified-member-record --numbered-primary-already-missing --profile-dir "<original-profile-dir>" --json',
  );
  expect(command).not.toHaveTextContent(/--member-sha256|--confirm-review|--apply|[0-9a-f]{64}/);
  expect(guide().querySelectorAll("code")).toHaveLength(1);
  expect(guide().querySelector("input, button, textarea, a")).toBeNull();
  expect(guide()).toHaveTextContent("same independent records, restore ID and original absolute profile directory");
  expect(guide()).toHaveTextContent("exactly 64 lowercase hexadecimal ASCII bytes");
  expect(guide()).toHaveTextContent("one LF, then the unchanged original journal");
  expect(guide()).toHaveTextContent("Keep the member digest off the command line");
  expect(guide()).toHaveTextContent("exit code 0, ok=true, scope=agent-retained-published-primary, originalMatched=true, controlsAbsent=true, profileChecked=true, numberedPrimaryPresent=false, publishedDigestMatched=true, applied=false and restoreAuthorized=false");
  expect(guide()).toHaveTextContent("member.ordinal=" + slot + " and member.name=orchestration.db");
  expect(guide()).toHaveTextContent("Stop on any omission, conflict or approval token");
  expect(field("primary-result")).toHaveAccessibleName("What did the published primary check report?");
  missing("primary-outcome");
  missing("comparison");
  pick("primary-result", "matched");
  missing("primary-command");
  const outcome = field("primary-outcome");
  expect(outcome).toHaveAttribute("role", "status");
  expect(outcome).toHaveTextContent("cannot prove historical file identity, WAL consistency or completed recovery");
  expect(outcome).toHaveTextContent("Do not restore, restart, change permissions or clean up");
  act(() => setLocale("zh-CN"));
  expect(guide()).toHaveTextContent("绝不能为满足条件而删除、改名或挪动任何文件");
  expect(guide()).toHaveTextContent("member.ordinal=" + slot + "、member.name=orchestration.db");
  expect(outcome).toHaveTextContent("无法据此证明文件的历史身份、WAL 一致性或恢复完成");
  expect(outcome).toHaveTextContent("不得还原、重启、调整权限或清理");
  missing("comparison");
});

it("gives a conservative stop for all four error families and an incomplete, conflicting or unsupported receipt", () => {
  primary("4");
  for (const [result, code, text] of [
    ["invalid", "INVALID_INPUT", "Never substitute another restore ID"],
    ["windows", "WINDOWS_REQUIRED", "Do not transfer the files"],
    ["stream", "RETAINED_MEMBER_STREAM_REQUIRED", "Never paste the digest"],
    ["blocked", "RETAINED_PRIMARY_CHECK_FAILED", "did not identify a cause or path"],
    ["unknown", "Other error", "Do not switch to a repair command"],
    ["unsupported", "Other error", "Do not switch to a repair command"],
  ]) {
    expect(field("primary-result")).toHaveTextContent(code);
    pick("primary-result", result);
    expect(field("primary-outcome")).toHaveAttribute("role", "alert");
    expect(field("primary-outcome")).toHaveTextContent(text);
    expect(guide().querySelector("code, input, button, textarea, a")).toBeNull();
  }
});

it("discards the scene and reply when the matched slot or an earlier record changes", () => {
  primary("0");
  pick("primary-result", "matched");
  pick("primary-slot", "4");
  expect(field("primary-scene")).toHaveValue("");
  missing("primary-command");
  missing("primary-outcome");
  pick("primary-scene", "missing");
  expect(field("primary-command")).toHaveTextContent("--ordinal 4");
  pick("primary-result", "blocked");
  pick("primary-scene", "present");
  missing("primary-outcome");
  pick("primary-scene", "missing");
  expect(field("primary-result")).toHaveValue("");
  pick("member-result", "selection");
  missing("primary-slot");
  missing("primary-command");
  pick("member-result", "matched");
  expect(field("primary-slot")).toHaveValue("");
  pick("primary-slot", "0");
  pick("primary-scene", "missing");
  pick("member-evidence", "derived");
  missing("primary-command");
  missing("primary-slot");
  pick("history", "writable");
  missing("member-result");
  pick("history", "record");
  expect(field("generation")).toHaveValue("");
  missing("primary-slot");
  pick("controls", "present");
  missing("generation");
  missing("primary-command");
});

it.each(["Escape", "lock", "epoch", "transition", "unlock", "window", "platform"])(
  "withdraws the entire guide after %s and never resumes a prior selection",
  (reason) => {
    primary();
    if (reason === "Escape") {
      fireEvent.keyDown(field("primary-result"), { key: "Escape", isComposing: true });
      fireEvent.keyDown(field("primary-result"), { key: "Escape", keyCode: 229 });
      expect(field("primary-command")).toBeInTheDocument();
      fireEvent.keyDown(field("primary-result"), { key: "Escape" });
      expect(toggle()).toHaveFocus();
    } else act(() => {
      const previous = vault.getState();
      if (reason === "window") surface.window = "detached-2";
      if (reason === "platform") surface.platform = "linux";
      document.dispatchEvent(new Event("visibilitychange"));
      if (reason === "lock") vault.setState({ state: "locked" });
      if (reason === "transition") vault.setState({ transitionPending: true });
      if (reason === "unlock") vault.setState({ requiresUnlock: true });
      if (reason === "epoch") vault.setState({ securityEpoch: previous.securityEpoch + 1 });
      surface.window = "main";
      surface.platform = "windows";
      vault.setState(previous, true);
      document.dispatchEvent(new Event("visibilitychange"));
    });
    missing("primary-command");
    missing("primary-outcome");
    expect(toggle()).toHaveAttribute("aria-expanded", "false");
    open();
    expect(field("controls")).toHaveValue("");
    missing("primary-slot");
  },
);
