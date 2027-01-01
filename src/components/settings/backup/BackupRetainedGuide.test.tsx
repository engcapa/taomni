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

function checkRecord() {
  open();
  pick("controls", "absent");
  pick("source", "independent");
  pick("history", "record");
}

it("separates a retained record check from the live comparison when a required file is missing", () => {
  checkRecord();
  missing("comparison");
  missing("record");
  missing("record-result");
  expect(retained("generation")).toHaveAccessibleName("Where did you obtain the original profile generation?");
  expect(guide()).toHaveTextContent("cannot verify the current profile, files, access rights or missing controls");
  for (const uncertain of ["derived", "unknown", "other"]) {
    pick("generation", uncertain);
    expect(guide()).toHaveTextContent("Never infer it from a file");
    missing("record");
    missing("record-result");
  }
  pick("generation", "independent");
  expect(retained("record").textContent).toBe(
    'taomni-cli orchestration profile-privacy --agent-retained-record --original-journal-stdin --commit-sha256 "<independent-digest>" --original-generation "<independent-generation>" --verified-independent-record --json',
  );
  expect(guide().querySelector("input, textarea, button")).toBeNull();
  expect(guide()).not.toHaveTextContent("--profile-dir");
  expect(guide()).not.toHaveTextContent("--confirm-review");
  expect(guide()).not.toHaveTextContent("controlsAbsent=true");
  expect(guide()).toHaveTextContent("Never paste the journal into a terminal");
  expect(guide()).toHaveTextContent("exit code 0, ok=true, scope=agent-retained-record");
  expect(guide()).toHaveTextContent("digestMatched=true, generationMatched=true, layoutMatched=true");
  expect(guide()).toHaveTextContent("profileChecked=false, filesChecked=false, applied=false and restoreAuthorized=false");
  expect(guide()).toHaveTextContent("record.members entry by ordinal and name");
  expect(guide()).toHaveTextContent("Keep gaps in the original numbering");
  expect(retained("record-result")).toHaveAccessibleName("What did the record check report?");
  pick("record-result", "matched");
  const result = retained("record-outcome");
  expect(result).toHaveAttribute("role", "status");
  expect(result).toHaveTextContent("no permission to restore, restart, change access or clean up");
  expect(guide().querySelector("code")).toBeNull();
  missing("comparison");
  missing("result");
  missing("members");
  act(() => setLocale("zh-CN"));
  expect(result).toHaveTextContent("仅确认留存字节、代次与记录布局相符");
  expect(guide()).toHaveTextContent("保留原编号空位");
});

it("identifies original-stream, generation, digest and layout failures without offering repair", () => {
  checkRecord();
  pick("generation", "independent");
  const reasons = [
    ["terminal", "ORIGINAL_JOURNAL_STREAM_REQUIRED", "cannot supply the original byte stream"],
    ["stream", "RETAINED_RECORD_STREAM_INVALID", "Never truncate the stream"],
    ["digest", "RETAINED_RECORD_DIGEST_MISMATCH", "Do not calculate a replacement digest"],
    ["generation", "RETAINED_RECORD_GENERATION_MISMATCH", "substitute a generation"],
    ["layout", "RETAINED_RECORD_LAYOUT_UNVERIFIED", "Never fill a gap"],
    ["unknown", "Other error", "Do not switch to a repair command"],
    ["unrecognized", "Other error", "Do not switch to a repair command"],
  ];
  for (const [value, code, answer] of reasons) {
    expect(retained("record-result")).toHaveTextContent(code);
    pick("record-result", value);
    expect(retained("record-outcome")).toHaveAttribute("role", "alert");
    expect(retained("record-outcome")).toHaveTextContent(answer);
    expect(guide().querySelector("code, input, textarea, button")).toBeNull();
    missing("result");
  }
});

it("discards a retained report when any independent declaration changes or the owner returns to a live check", () => {
  checkRecord();
  pick("generation", "independent");
  pick("record-result", "matched");
  pick("generation", "derived");
  missing("record-outcome");
  missing("record");
  pick("generation", "independent");
  expect(retained("record-result")).toHaveValue("");
  pick("history", "verified");
  missing("generation");
  missing("record");
  expect(retained("comparison")).toHaveTextContent("--agent-retained-members");
  pick("result", "private");
  counts("1", "1", "0", "0");
  pick("history", "record");
  missing("outcome");
  missing("comparison");
  expect(retained("generation")).toHaveValue("");
  pick("generation", "independent");
  pick("history", "writable");
  missing("record");
  missing("generation");
  pick("history", "record");
  pick("generation", "independent");
  pick("source", "derived");
  missing("record");
  missing("history");
  pick("source", "independent");
  pick("history", "record");
  pick("generation", "independent");
  pick("controls", "present");
  missing("record");
  missing("source");
  fireEvent.change(problem(), { target: { value: "primary" } });
  expect(guide()).toHaveTextContent("check the record alone");
  expect(guide().querySelector("code")).toBeNull();
});

it.each(["Escape", "hidden", "Vault", "epoch"])("removes the independent record template after %s", (cause) => {
  checkRecord();
  pick("generation", "independent");
  expect(retained("record")).toBeInTheDocument();
  if (cause === "Escape") {
    fireEvent.keyDown(retained("record-result"), { key: "Escape", isComposing: true });
    expect(retained("record")).toBeInTheDocument();
    fireEvent.keyDown(retained("record-result"), { key: "Escape" });
    expect(toggle()).toHaveFocus();
  } else act(() => {
    const previous = vault.getState();
    if (cause === "hidden") {
      const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
      document.dispatchEvent(new Event("visibilitychange"));
      hidden.mockRestore();
      document.dispatchEvent(new Event("visibilitychange"));
    }
    if (cause === "Vault") vault.setState({ state: "locked" });
    if (cause === "epoch") vault.setState({ securityEpoch: previous.securityEpoch + 1 });
    vault.setState(previous, true);
  });
  missing("record");
  expect(toggle()).toHaveAttribute("aria-expanded", "false");
  open();
  expect(retained("controls")).toHaveValue("");
  missing("generation");
});
