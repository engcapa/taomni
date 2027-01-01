import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { BackupPreviousAgents } from "./BackupPreviousAgents";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("../../../lib/windowLabel", () => ({ currentWindowLabel: () => "main" }));
vi.mock("../../../lib/runtime", async (original) => ({
  ...await original<typeof import("../../../lib/runtime")>(), getAppPlatform: () => "windows", isTauriRuntime: () => true,
}));
const locale = getLocale();
const toggle = () => screen.getByTestId("backup-journal-toggle");
const problem = () => screen.getByTestId("backup-restart-problem");
const guide = () => screen.getByTestId("backup-journal-guide");
const retained = (part: string) => screen.getByTestId("backup-retained-" + part);
const missing = (part: string) => expect(screen.queryByTestId("backup-retained-" + part)).toBeNull();
const pick = (part: string, value: string) => fireEvent.change(retained(part), { target: { value } });
const counts = (members: string, published: string, guarded: string, others: string) => {
  pick("members", members);
  pick("published", published);
  pick("guarded", guarded);
  pick("guarded-published", others);
};
function open() {
  fireEvent.click(toggle());
  fireEvent.change(problem(), { target: { value: "retained" } });
}
function compare() {
  open();
  pick("controls", "absent");
  pick("source", "independent");
  pick("history", "verified");
}

beforeEach(() => {
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  setLocale("en");
  invoke.mockReset();
  render(<BackupPreviousAgents />);
});
afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  expect(invoke).not.toHaveBeenCalled();
});

it("preserves any surviving controls and refuses missing, re-derived and uncertain records", () => {
  open();
  missing("comparison");
  missing("source");
  expect(guide()).toHaveTextContent("Never remove a journal, instruction or staging folder");
  expect(guide()).toHaveTextContent("grants no permission");
  expect(guide()).not.toHaveTextContent("Keep the original journal, instruction");
  expect(retained("controls")).toHaveAccessibleName("What remains in the original profile?");
  for (const value of ["present", "unknown", "other"]) {
    pick("controls", value);
    expect(guide()).toHaveTextContent("Preserve the profile exactly as found");
    missing("source");
    missing("comparison");
  }
  pick("controls", "absent");
  expect(guide()).toHaveTextContent("1–65,536 bytes");
  expect(guide()).toHaveTextContent("64 lowercase hexadecimal characters");
  for (const value of ["derived", "unknown", "other"]) {
    pick("source", value);
    expect(guide()).toHaveTextContent("cannot establish the original commit");
    missing("history");
    missing("comparison");
  }
  pick("source", "independent");
  for (const value of ["writable", "unknown", "other"]) {
    pick("history", value);
    expect(guide()).toHaveTextContent("cannot prove the full access history");
    missing("comparison");
    missing("result");
  }
  pick("history", "verified");
  expect(retained("comparison")).toHaveTextContent("--original-journal-stdin");
  expect(guide()).toHaveTextContent("Redirect the unchanged bytes to standard input");
  expect(guide()).toHaveTextContent("Never paste the journal into a terminal");
  expect(guide()).toHaveTextContent("exit code 0, ok=true, scope=agent-retained-members");
  expect(guide()).toHaveTextContent("originalMatched=true, controlsAbsent=true, applied=false and restoreAuthorized=false");
  expect(guide()).toHaveTextContent("Stop if any value differs or a review token appears");
  expect(guide()).toHaveTextContent("ordinal, name, bytes and readShared");
  expect(guide()).toHaveTextContent("Each readShared flag describes current access");
  expect(guide()).toHaveTextContent("current.movedFiles separately");
  expect(guide().querySelector("input, textarea, button")).toBeNull();
});

it("removes every dependent choice when evidence is withdrawn or replaced", () => {
  compare();
  pick("result", "shared");
  counts("2", "2", "1", "1");
  expect(retained("outcome")).toHaveTextContent("Keep it isolated");
  pick("history", "unknown");
  missing("outcome");
  missing("comparison");
  pick("history", "verified");
  expect(retained("result")).toHaveValue("");
  pick("source", "derived");
  missing("comparison");
  missing("result");
  pick("source", "independent");
  expect(retained("history")).toHaveValue("");
  pick("history", "verified");
  pick("controls", "present");
  missing("comparison");
  missing("source");
  pick("controls", "absent");
  expect(retained("source")).toHaveValue("");
  missing("history");
  fireEvent.change(problem(), { target: { value: "orphaned" } });
  missing("controls");
  expect(guide().querySelector("code")).toBeNull();
  fireEvent.change(problem(), { target: { value: "retained" } });
  expect(retained("controls")).toHaveValue("");
});

it("stops on a terminal stream, failed comparison, incomplete reply or invalid selection", () => {
  compare();
  pick("result", "stream");
  expect(retained("outcome")).toHaveTextContent("Never paste or re-encode");
  missing("comparison");
  for (const value of ["blocked", "unknown", "other", ""]) {
    pick("result", value);
    expect(retained("outcome")).toHaveTextContent("Do not switch to a repair command");
    missing("members");
    expect(guide().querySelector("code, textarea, input, button")).toBeNull();
    expect(guide()).not.toHaveTextContent("--confirm-review");
  }
});

it("compares both publication counts without guessing missing values or inferring a restore", () => {
  compare();
  pick("result", "private");
  missing("comparison");
  const outcome = () => retained("outcome");
  expect(outcome()).toHaveTextContent("Never assume a missing count is zero");
  counts("1", "1", "0", "0");
  expect(outcome()).toHaveTextContent("Only the counts have been compared");
  pick("published", "2");
  expect(outcome()).toHaveTextContent("counts disagree");
  counts("4", "4", "8", "7");
  expect(outcome()).toHaveTextContent("counts disagree");
  pick("guarded-published", "8");
  expect(outcome()).toHaveTextContent("cannot establish file identity");
  for (const [part, invalid] of [["members", "0"], ["published", "5"], ["guarded", ""], ["guarded-published", "9"]]) {
    pick(part, invalid);
    expect(outcome()).toHaveTextContent("Never assume a missing count is zero");
    counts("4", "4", "8", "8");
    expect(outcome()).toHaveTextContent("Only the counts have been compared");
  }
  pick("result", "shared");
  for (const part of ["members", "published", "guarded", "guarded-published"]) expect(retained(part)).toHaveValue("");
  counts("2", "2", "1", "1");
  expect(outcome()).toHaveTextContent("Keep it isolated");
  expect(outcome()).toHaveTextContent("no authority to change permissions, restore or clean up");
  expect(guide().querySelector("code, textarea, input, button")).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(guide()).toHaveTextContent("切勿为了进行比对而移除日志");
  expect(outcome()).toHaveTextContent("至少一份 Agent 副本允许共享读取");
  pick("result", "blocked");
  expect(outcome()).toHaveTextContent("切勿改用修复命令");
  missing("members");
  pick("result", "private");
  expect(outcome()).toHaveTextContent("不能将缺失的计数当作零");
});

it.each(["Escape", "hidden", "Vault", "epoch"])("forgets the retained reply after %s", (cause) => {
  compare();
  pick("result", "private");
  counts("1", "1", "0", "0");
  expect(retained("outcome")).toHaveTextContent("Only the counts have been compared");
  if (cause === "Escape") {
    fireEvent.keyDown(retained("guarded-published"), { key: "Escape" });
    expect(toggle()).toHaveFocus();
  } else act(() => {
    const previous = vault.getState();
    if (cause === "hidden") {
      const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
      document.dispatchEvent(new Event("visibilitychange"));
      hidden.mockReturnValue(false);
      document.dispatchEvent(new Event("visibilitychange"));
      hidden.mockRestore();
    }
    if (cause === "Vault") vault.setState({ transitionPending: true });
    if (cause === "epoch") vault.setState({ securityEpoch: previous.securityEpoch + 1 });
    vault.setState(previous, true);
  });
  expect(toggle()).toHaveAttribute("aria-expanded", "false");
  missing("outcome");
  open();
  expect(retained("controls")).toHaveValue("");
  missing("comparison");
  missing("result");
});
