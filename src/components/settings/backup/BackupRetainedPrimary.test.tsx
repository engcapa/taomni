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

function offlineCopy(slot = "7") {
  record();
  pick("member-result", "matched");
  pick("copy-evidence", "independent");
  pick("copy-slot", slot);
}

it("R2749 requires the matched record, preserved independent size and one isolated copy", () => {
  record();
  missing("copy-evidence");
  for (const choice of ["header", "selection", "digest", "journal", "unknown"]) {
    pick("member-result", choice);
    missing("copy-evidence");
  }
  pick("member-result", "matched");
  expect(field("copy-evidence")).toHaveAccessibleName("Do you have one separate offline copy and independent evidence of the original size?");
  expect(field("copy-evidence")).toHaveValue("");
  missing("copy-slot");
  expect(field("primary-slot")).toBeInTheDocument();
  for (const choice of ["derived", "live", "unknown", "invalid"]) {
    pick("copy-evidence", choice);
    missing("copy-slot");
    missing("copy-command");
    missing("primary-command");
    expect(field("copy-outcome")).toHaveAttribute("role", "alert");
  }
  pick("copy-evidence", "independent");
  missing("primary-slot");
  expect(field("copy-slot")).toHaveValue("");
  for (const slot of ["unknown", "0x4", "07", "8", "gap"]) {
    pick("copy-slot", slot);
    missing("copy-command");
    missing("copy-result");
    expect(field("copy-outcome")).toHaveTextContent("never use the row number");
  }
  expect(guide().querySelector("code, input, textarea, button, a")).toBeNull();
});

it("R2749 fixes every original ordinal and exact name, keeps binary evidence outside the view and checks the receipt", () => {
  offlineCopy();
  expect(guide()).toHaveTextContent("one LF after each of three ASCII lines");
  expect(guide()).toHaveTextContent("1–65,536");
  expect(guide()).toHaveTextContent("8,589,934,592");
  expect(guide()).toHaveTextContent("no separator or trailing bytes");
  expect(guide()).toHaveTextContent("exit code 0, ok=true, scope=agent-retained-member-copy");
  expect(guide()).toHaveTextContent("copyLengthMatched=true, copyDigestMatched=true");
  expect(guide()).toHaveTextContent("sourceVerified=false, profileChecked=false, applied=false and restoreAuthorized=false");
  for (let slot = 0; slot < 8; slot++) {
    const name = ["orchestration.db", "orchestration.db-journal", "orchestration.db-shm", "orchestration.db-wal"][slot % 4];
    pick("copy-slot", String(slot));
    expect(field("copy-command").textContent).toBe(
      'taomni-cli orchestration profile-privacy --agent-retained-member-copy --member-copy-stdin --commit-sha256 "<independent-commit-digest>" --original-generation "<independent-generation>" --restore-id "<original-id>" --ordinal '
      + slot + ' --agent-file "' + name + '" --verified-independent-record --verified-member-record --verified-member-size --json',
    );
    expect(guide()).toHaveTextContent("member.ordinal=" + slot + " and member.name=" + name);
    expect(guide().querySelector("input, textarea, button, a")).toBeNull();
    expect(guide().querySelectorAll("code")).toHaveLength(1);
    expect(field("copy-result")).toHaveValue("");
    pick("copy-result", "matched");
    missing("copy-command");
    expect(field("copy-outcome")).toHaveAttribute("role", "status");
    expect(field("copy-outcome")).toHaveTextContent("cannot establish its origin, access history, current permissions or WAL consistency");
    expect(field("copy-outcome")).toHaveTextContent("Do not restore, restart, change permissions or clean up");
    pick("copy-result", "empty");
    if (slot % 4 === 0) expect(field("copy-outcome")).toHaveAttribute("role", "alert");
    else expect(field("copy-outcome")).toHaveTextContent("empty companion cannot identify its source");
  }
  act(() => setLocale("zh-CN"));
  expect(guide()).toHaveTextContent("member.ordinal=7、member.name=orchestration.db-wal");
  expect(field("copy-outcome")).toHaveTextContent("空伴随文件无法证明来源");
  expect(field("copy-outcome")).toHaveTextContent("不得还原、重启、调整权限或清理");
});

it("R2749 stops on every negative or conflicting receipt and discards choices when evidence changes", () => {
  offlineCopy();
  for (const [value, code] of [
    ["invalid", "INVALID_INPUT"], ["windows", "WINDOWS_REQUIRED"], ["terminal", "RETAINED_COPY_STREAM_REQUIRED"],
    ["stream", "RETAINED_COPY_STREAM_INVALID"], ["evidence", "RETAINED_COPY_EVIDENCE_FAILED"],
    ["content", "RETAINED_COPY_CONTENT_FAILED"], ["unknown", "Other error"], ["extra", "Other error"],
  ]) {
    expect(field("copy-result")).toHaveTextContent(code);
    pick("copy-result", value);
    expect(field("copy-outcome")).toHaveAttribute("role", "alert");
    missing("copy-command");
    missing("primary-slot");
  }
  pick("copy-evidence", "derived");
  pick("copy-evidence", "independent");
  expect(field("copy-slot")).toHaveValue("");
  pick("copy-slot", "4");
  pick("copy-evidence", "");
  missing("copy-command");
  expect(field("primary-slot")).toHaveValue("");
  pick("primary-slot", "4");
  pick("primary-scene", "missing");
  expect(field("primary-command")).toBeInTheDocument();
  pick("copy-evidence", "independent");
  missing("primary-command");
  pick("copy-slot", "0");
  pick("member-result", "digest");
  missing("copy-command");
  missing("copy-evidence");
  pick("member-result", "matched");
  expect(field("copy-evidence")).toHaveValue("");
  pick("member-mode", "multiple");
  missing("copy-evidence");
});

it.each(["Escape", "epoch", "window", "platform", "transition", "lock"])(
  "R2750 withdraws the offline copy guide on %s even when the original access returns", (reason) => {
    offlineCopy();
    if (reason === "Escape") {
      fireEvent.keyDown(field("copy-result"), { key: "Escape", isComposing: true });
      fireEvent.keyDown(field("copy-result"), { key: "Escape", keyCode: 229 });
      expect(field("copy-command")).toBeInTheDocument();
      fireEvent.keyDown(field("copy-result"), { key: "Escape" });
      expect(toggle()).toHaveFocus();
    } else act(() => {
      const previous = vault.getState();
      if (reason === "window") surface.window = "detached-2";
      if (reason === "platform") surface.platform = "linux";
      document.dispatchEvent(new Event("visibilitychange"));
      if (reason === "lock") vault.setState({ state: "locked" });
      if (reason === "transition") vault.setState({ transitionPending: true });
      if (reason === "epoch") vault.setState({ securityEpoch: previous.securityEpoch + 1 });
      surface.window = "main";
      surface.platform = "windows";
      vault.setState(previous, true);
      document.dispatchEvent(new Event("visibilitychange"));
    });
    missing("copy-command");
    missing("copy-evidence");
    expect(toggle()).toHaveAttribute("aria-expanded", "false");
    open();
    expect(field("controls")).toHaveValue("");
    missing("copy-slot");
  },
);
