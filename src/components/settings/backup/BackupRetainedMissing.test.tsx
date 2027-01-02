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
const by = (id: string) => screen.getByTestId("backup-retained-" + id);
const field = (name: string) => by("missing-" + name);
const absent = (name: string) => expect(screen.queryByTestId("backup-retained-" + name)).toBeNull();
const missing = (name: string) => absent("missing-" + name);
const change = (id: string, value: string) => fireEvent.change(by(id), { target: { value } });
const pick = (name: string, value: string) => change("missing-" + name, value);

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

function record() {
  fireEvent.click(toggle());
  fireEvent.change(screen.getByTestId("backup-restart-problem"), { target: { value: "retained" } });
  change("controls", "absent");
  change("source", "independent");
  change("history", "record");
  change("generation", "independent");
  change("record-result", "matched");
  change("member-mode", "multiple");
}

function pair() {
  record();
  pick("group", "4");
  pick("members", "2");
  pick("others", "2");
  pick("primary", "missing");
  pick("journal", "gap");
  pick("shm", "gap");
  pick("wal", "missing");
}

it("preserves holes and independently binds two omitted numbered records without a live profile path", () => {
  pair();
  absent("member-evidence");
  absent("member-command");
  absent("primary-slot");
  missing("command");
  expect(field("position")).toHaveTextContent("4 · orchestration.db");
  expect(field("position")).toHaveTextContent("7 · orchestration.db-wal");
  expect(field("position")).not.toHaveTextContent("orchestration.db-shm");
  expect(field("primary").querySelector('[value="gap"]')).toBeNull();
  expect(guide()).toHaveTextContent("Save each placeholder offline before closing Taomni");
  expect(guide().querySelector("input,textarea,button,a")).toBeNull();
  pick("position", "7");
  expect(field("command").textContent).toBe('taomni-cli orchestration profile-privacy --agent-retained-member-record --member-digest-and-journal-stdin --commit-sha256 "<independent-commit-digest>" --original-generation "<independent-generation>" --restore-id "<original-id>" --ordinal 7 --agent-file "orchestration.db-wal" --verified-independent-record --verified-member-record --json');
  expect(guide()).toHaveTextContent("profileChecked=false");
  expect(guide()).toHaveTextContent("member.ordinal=7");
  pick("result", "matched");
  missing("command");
  expect(field("progress")).toHaveTextContent("1 of 2");
  missing("complete");
  pick("position", "4");
  expect(field("result")).toHaveValue("");
  expect(field("command")).toHaveTextContent('--ordinal 4 --agent-file "orchestration.db"');
  expect(field("command")).not.toHaveTextContent(/profile-dir|--approve|--apply|published-primary/);
  pick("position", "7");
  expect(field("result")).toHaveValue("matched");
  missing("command");
  expect(field("progress")).toHaveTextContent("1 of 2");
  pick("position", "4");
  pick("result", "matched");
  expect(field("progress")).toHaveTextContent("2 of 2");
  expect(field("complete")).toHaveTextContent("No files or access rights were checked");
  expect(field("complete")).toHaveTextContent("Do not restore");
  missing("command");
  absent("primary-command");
});

it.each(["0", "4"])("uses all four original roles at offset %s, including rollback journal and shared memory", (base) => {
  record();
  pick("group", base);
  pick("members", "4");
  pick("others", base === "4" ? "8" : "0");
  for (const role of ["primary", "journal", "shm", "wal"]) pick(role, "missing");
  for (const [index, suffix] of ["", "-journal", "-shm", "-wal"].entries()) {
    const ordinal = String(Number(base) + index);
    pick("position", ordinal);
    expect(field("command")).toHaveTextContent('--ordinal ' + ordinal + ' --agent-file "orchestration.db' + suffix + '"');
    expect(field("result")).toHaveValue("");
    pick("result", "matched");
    missing("command");
    expect(field("progress")).toHaveTextContent((index + 1) + " of 4");
  }
  expect(field("complete")).toBeVisible();
  pick("result", "digest");
  missing("complete");
  expect(field("stop")).toHaveTextContent("Keep all independent records");
  missing("command");
});

it("requires an intact record, coherent original layout, independent evidence and at least two prior omissions", () => {
  record();
  pick("group", "other");
  missing("members");
  expect(field("stop")).toBeVisible();
  pick("group", "4");
  pick("members", "2");
  for (const other of ["0", "1", "09", "9"]) {
    pick("others", other);
    missing("primary");
    expect(field("stop")).toBeVisible();
  }
  pick("others", "2");
  pick("primary", "gap");
  expect(field("stop")).toBeVisible();
  pick("primary", "present");
  pick("journal", "gap");
  pick("shm", "gap");
  missing("position");
  pick("wal", "missing");
  expect(field("stop")).toHaveTextContent("at least two");
  missing("position");
  pick("journal", "missing");
  expect(field("stop")).toHaveTextContent("record.members");
  missing("position");
  pick("members", "3");
  // Changing an upstream count clears all lower evidence.
  expect(field("primary")).toHaveValue("");
  pick("primary", "present");
  pick("journal", "missing");
  pick("shm", "gap");
  pick("wal", "missing");
  expect(field("position")).not.toHaveTextContent("4 · orchestration.db");
  pick("position", "7");
  expect(field("command")).toHaveTextContent("orchestration.db-wal");
  for (const input of ["unknown", "altered", "invalid"]) {
    pick("shm", input);
    missing("position");
    missing("command");
    expect(field("stop")).toBeVisible();
  }
  pick("group", "0");
  pick("members", "4");
  pick("others", "5");
  expect(field("stop")).toBeVisible();
  missing("primary");
  change("record-result", "generation");
  absent("member-mode");
  missing("group");
});

it("keeps the retained primary out of three historical checks and resets on changed inventory or mode", () => {
  record();
  pick("group", "0");
  pick("members", "4");
  pick("others", "4");
  pick("primary", "present");
  for (const role of ["journal", "shm", "wal"]) pick(role, "missing");
  expect(field("position")).not.toHaveTextContent("0 · orchestration.db");
  pick("position", "3");
  pick("result", "matched");
  act(() => setLocale("zh-CN"));
  expect(guide()).toHaveTextContent("逐份离线保存占位模板");
  expect(field("progress")).toHaveTextContent("已人工核对 1 / 3 份独立记录。未检查文件。");
  pick("journal", "present");
  expect(field("progress")).toHaveTextContent("已人工核对 0 / 2");
  expect(field("position")).toHaveValue("");
  for (const ordinal of ["3", "2"]) {
    pick("position", ordinal);
    expect(field("result")).toHaveValue("");
    pick("result", "matched");
  }
  expect(field("complete")).toHaveTextContent("未检查任何文件或访问权限。不得还原、重启、修改权限或清理");
  change("member-mode", "single");
  missing("complete");
  expect(by("member-evidence")).toHaveValue("");
  change("member-evidence", "independent");
  expect(by("member-command")).toHaveTextContent('--ordinal "<original-number>"');
  change("member-mode", "multiple");
  absent("member-command");
  expect(field("group")).toHaveValue("");
  missing("progress");
  change("member-mode", "invalid");
  missing("group");
  absent("member-evidence");
});

it.each(["position", "selection", "digest", "unknown", "invalid"])(
  "stops all comparisons and focuses the warning on a conflicting %s",
  (reason) => {
    pair();
    pick("position", "4");
    pick("result", "matched");
    pick("position", "7");
    if (reason === "position") pick("position", "5");
    else pick("result", reason);
    expect(field("stop")).toHaveFocus();
    missing("position");
    missing("command");
    missing("progress");
    missing("complete");
    absent("primary-command");
  },
);

it.each(["Escape", "lock", "epoch", "transition", "unlock", "window", "platform"])(
  "withdraws a partial comparison on %s and reopens without any checked records",
  (reason) => {
    pair();
    pick("position", "7");
    pick("result", "matched");
    pick("position", "4");
    expect(field("progress")).toHaveTextContent("1 of 2");
    if (reason === "Escape") {
      fireEvent.keyDown(field("result"), { key: "Escape", isComposing: true });
      fireEvent.keyDown(field("result"), { key: "Escape", keyCode: 229 });
      expect(field("command")).toBeInTheDocument();
      fireEvent.keyDown(field("result"), { key: "Escape" });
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
    missing("command");
    missing("progress");
    expect(toggle()).toHaveAttribute("aria-expanded", "false");
    pair();
    expect(field("progress")).toHaveTextContent("0 of 2");
    expect(field("position")).toHaveValue("");
  },
);
