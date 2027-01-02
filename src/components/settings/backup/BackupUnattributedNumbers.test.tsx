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
const field = (key: string) => screen.getByTestId("backup-retained-" + key);
const missing = (key: string) => expect(screen.queryByTestId("backup-retained-" + key)).toBeNull();
const choose = (key: string, value: string) => fireEvent.change(field(key), { target: { value } });
const result = (value: string) => choose("unattributed-result", value);
const check = (value: string) => choose("unattributed-evidence", value);

function retained() {
  fireEvent.click(toggle());
  fireEvent.change(screen.getByTestId("backup-restart-problem"), { target: { value: "retained" } });
}

function inventory() {
  retained();
  choose("controls", "absent");
  choose("source", "identifiers");
  check("verified");
}

beforeEach(() => {
  setLocale("en");
  surface.window = "main";
  surface.platform = "windows";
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

it("R2814 reserves the offline example for two independent identifiers and a numbered-only folder", () => {
  retained();
  missing("unattributed-evidence");
  for (const choice of ["present", "unknown"]) {
    choose("controls", choice);
    missing("source");
    missing("unattributed-command");
  }
  choose("controls", "absent");
  for (const choice of ["independent", "derived", "unknown", "invalid"]) {
    choose("source", choice);
    missing("unattributed-evidence");
  }
  choose("source", "identifiers");
  missing("history");
  missing("comparison");
  expect(guide()).not.toHaveTextContent("1–65,536 bytes");
  expect(field("unattributed-evidence")).toHaveAccessibleName("What did you verify before handling the files?");
  expect(guide()).toHaveTextContent("Never delete, move, rename or renumber");
  expect(guide()).toHaveTextContent("No previous-agent folder");
  for (const choice of ["changed", "writable", "unknown", "invalid"]) {
    check(choice);
    expect(guide()).toHaveTextContent("Do not infer identifiers");
    missing("unattributed-result");
    missing("unattributed-command");
  }
  check("verified");
  expect(field("unattributed-command").textContent).toBe(
    'taomni-cli orchestration profile-privacy --unattributed-numbered-files --restore-id "<independent-restore-id>" --original-generation "<independent-generation>" --verified-independent-identifiers --numbered-only-before-inspection --profile-dir "<original-profile>" --json',
  );
  expect(guide()).toHaveTextContent("close all instances");
  expect(guide()).toHaveTextContent("generationMatched=true, controlsAbsent=true, numberedOnly=true");
  expect(guide()).toHaveTextContent("sourceVerified=false, contentChecked=false, applied=false and restoreAuthorized=false");
  expect(guide()).toHaveTextContent("unique ascending ordinals from 0 to 11");
  expect(guide()).not.toHaveTextContent(/--agent-file|--protect|--confirm-review|--commit-sha256|--ordinal/);
  expect(guide().querySelector("button,input,textarea,a")).toBeNull();
});

it("R2814 cannot carry an observation across changed identifiers, controls or access conditions", () => {
  inventory();
  result("private");
  expect(field("unattributed-outcome")).toHaveTextContent("original roles and history remain unknown");
  missing("unattributed-command");
  check("changed");
  missing("unattributed-outcome");
  check("verified");
  expect(field("unattributed-result")).toHaveValue("");
  result("shared");
  expect(field("unattributed-outcome")).toHaveTextContent("Read sharing was detected in the access rules");
  expect(field("unattributed-outcome")).toHaveAttribute("role", "alert");
  choose("source", "independent");
  missing("unattributed-outcome");
  expect(field("history")).toHaveValue("");
  expect(guide()).toHaveTextContent("1–65,536 bytes");
  choose("history", "verified");
  expect(field("comparison")).toHaveTextContent("--agent-retained-members");
  choose("source", "identifiers");
  missing("comparison");
  expect(field("unattributed-evidence")).toHaveValue("");
  check("verified");
  choose("controls", "present");
  missing("unattributed-command");
  missing("unattributed-result");
  choose("controls", "absent");
  expect(field("source")).toHaveValue("");
});

it("R2814 refuses incomplete or inconsistent results in both languages", () => {
  inventory();
  for (const value of ["unknown", "extra", ""]) {
    result(value);
    expect(field("unattributed-outcome")).toHaveTextContent("incomplete or conflicting reply");
    missing("unattributed-command");
  }
  expect(field("unattributed-result")).toHaveTextContent("NUMBERED_INVENTORY_UNVERIFIED");
  result("blocked");
  expect(field("unattributed-outcome")).toHaveTextContent("no evidence of private access");
  act(() => setLocale("zh-CN"));
  expect(guide()).toHaveTextContent("错误不能证明权限私有");
  result("private");
  expect(field("unattributed-outcome")).toHaveTextContent("内容、原用途和历史仍不明");
  result("shared");
  expect(field("unattributed-outcome")).toHaveTextContent("检测到共享读取权限，无法据此判断文件是否被他人打开");
  expect(guide().querySelector("code,input,button,a")).toBeNull();
});

it.each(["Escape", "lock", "epoch", "window", "platform"])("R2814 discards the observation on %s", (reason) => {
  inventory();
  result("shared");
  if (reason === "Escape") {
    fireEvent.keyDown(field("unattributed-result"), { key: "Escape", isComposing: true });
    fireEvent.keyDown(field("unattributed-result"), { key: "Escape", keyCode: 229 });
    expect(field("unattributed-outcome")).toBeVisible();
    fireEvent.keyDown(field("unattributed-result"), { key: "Escape" });
    expect(toggle()).toHaveFocus();
  } else act(() => {
    const previous = vault.getState();
    if (reason === "window") surface.window = "detached-2";
    if (reason === "platform") surface.platform = "linux";
    document.dispatchEvent(new Event("visibilitychange"));
    if (reason === "lock") vault.setState({ state: "locked" });
    if (reason === "epoch") vault.setState({ securityEpoch: previous.securityEpoch + 1 });
    surface.window = "main";
    surface.platform = "windows";
    vault.setState(previous, true);
    document.dispatchEvent(new Event("visibilitychange"));
  });
  missing("unattributed-outcome");
  missing("unattributed-command");
  expect(toggle()).toHaveAttribute("aria-expanded", "false");
  retained();
  expect(field("controls")).toHaveValue("");
});
