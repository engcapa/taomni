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
const set = (id: string) => by("set-" + id);
const absent = (id: string) => expect(screen.queryByTestId("backup-retained-" + id)).toBeNull();
const hidden = (id: string) => absent("set-" + id);
const choose = (id: string, value: string) => fireEvent.change(by(id), { target: { value } });
const missing = (id: string, value: string) => choose("missing-" + id, value);
const pick = (id: string, value: string) => choose("set-" + id, value);
const roles = ["primary", "journal", "shm", "wal"];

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

function inventory(base = 4, slots = ["missing", "gap", "gap", "missing"]) {
  fireEvent.click(toggle());
  fireEvent.change(screen.getByTestId("backup-restart-problem"), { target: { value: "retained" } });
  choose("controls", "absent");
  choose("source", "independent");
  choose("history", "record");
  choose("generation", "independent");
  choose("record-result", "matched");
  choose("member-mode", "multiple");
  missing("group", String(base));
  missing("members", String(slots.filter((s) => s !== "gap").length));
  missing("others", base === 4 ? "2" : "0");
  roles.forEach((role, i) => missing(role, slots[i]));
}

function approve(...ids: number[]) {
  for (const ordinal of ids) {
    missing("position", String(ordinal));
    missing("result", "matched");
  }
}

function pair() {
  inventory();
  approve(7, 4);
  pick("evidence", "independent");
}

it("R2864 uses all and only the pre-existing omissions after both historical checks", () => {
  inventory();
  hidden("evidence");
  approve(7);
  hidden("evidence");
  approve(4);
  expect(set("evidence")).toHaveValue("");
  hidden("command");
  pick("evidence", "independent");
  expect(set("command").textContent).toBe('taomni-cli orchestration profile-privacy --agent-retained-copy-set --copy-set-stdin --commit-sha256 "<independent-commit-digest>" --original-generation "<independent-generation>" --restore-id "<original-id>" --members "4:orchestration.db,7:orchestration.db-wal" --verified-independent-record --verified-member-records --verified-member-sizes --json');
  expect(set("command")).not.toHaveTextContent(/--profile-dir|--confirm-review|--apply|member-sha256|--copy-path/);
  expect(guide().querySelector("input,textarea,button,a")).toBeNull();
  expect(guide()).toHaveTextContent("34,359,804,482");
  expect(guide()).toHaveTextContent("copyDigestsMatched=true");
  expect(guide()).toHaveTextContent("sourceVerified=false");
  absent("primary-command");
  absent("copy-command");
  hidden("primary");
  pick("result", "matched");
  hidden("command");
  hidden("journal");
  hidden("shm");
  expect(set("primary").querySelector('[value="empty"]')).toBeNull();
  expect(set("wal").querySelector('[value="empty"]')).toBeInTheDocument();
  pick("wal", "empty");
  hidden("outcome");
  pick("primary", "nonempty");
  expect(set("outcome")).toHaveAttribute("role", "status");
  expect(set("outcome")).toHaveTextContent("cannot distinguish sources");
  expect(set("outcome")).toHaveTextContent("Do not restore");
  act(() => setLocale("zh-CN"));
  expect(set("outcome")).toHaveTextContent("空文件无法区分来源");
  expect(set("outcome")).toHaveTextContent("不得还原、重启、修改权限或清理");
});

it.each([0, 4])("R2864 compares all four original numbers at offset %d in the original order", (base) => {
  inventory(base, roles.map(() => "missing"));
  approve(...[3, 0, 2, 1].map((n) => n + base));
  pick("evidence", "independent");
  const members = ["", "-journal", "-shm", "-wal"].map((suffix, i) => (base + i) + ":orchestration.db" + suffix);
  expect(set("command")).toHaveTextContent('--members "' + members.join(",") + '"');
  pick("result", "matched");
  for (const role of roles) {
    hidden("outcome");
    pick(role, "nonempty");
  }
  expect(set("outcome")).toHaveTextContent("WAL consistency");
  pick("shm", "conflict");
  expect(set("outcome")).toHaveAttribute("role", "alert");
  expect(set("outcome")).toHaveFocus();
  hidden("command");
  hidden("wal");
  hidden("primary");
  expect(set("outcome")).not.toHaveTextContent("reported a match");
});

it("R2864 excludes a surviving primary and never substitutes a partial group", () => {
  inventory(0, ["present", "missing", "missing", "missing"]);
  approve(3, 2, 1);
  for (const issue of ["partial", "derived", "live", "unknown", "invalid"]) {
    pick("evidence", issue);
    hidden("command");
    hidden("result");
    expect(set("outcome")).toHaveAttribute("role", "alert");
  }
  pick("evidence", "independent");
  expect(set("command")).toHaveTextContent('--members "1:orchestration.db-journal,2:orchestration.db-shm,3:orchestration.db-wal"');
  pick("result", "matched");
  hidden("primary");
  pick("journal", "empty");
  pick("wal", "nonempty");
  hidden("outcome");
  missing("wal", "present");
  hidden("evidence");
  expect(by("missing-progress")).toHaveTextContent("0 of 2");
});

it.each(["invalid", "windows", "terminal", "stream", "evidence", "content", "unknown", "unexpected"])(
  "R2864 rejects the entire result on %s and preserves the historical comparisons", (reason) => {
    pair();
    pick("result", reason);
    hidden("command");
    hidden("primary");
    hidden("wal");
    expect(set("outcome")).toHaveAttribute("role", "alert");
    expect(by("missing-progress")).toHaveTextContent("2 of 2");
  });

it.each(["selection", "scope", "authority", "empty", "controls", "evidence"])(
  "R2864 clears the pending set when the original %s changes", (mode) => {
    pair();
    pick("result", "matched");
    pick("wal", "empty");
    if (mode === "selection") missing("result", "digest");
    if (mode === "scope") choose("member-mode", "single");
    if (mode === "authority") choose("generation", "unknown");
    if (mode === "controls") choose("controls", "present");
    if (mode === "empty") {
      pick("primary", "empty");
      expect(set("outcome")).toHaveFocus();
      expect(set("outcome")).toHaveAttribute("role", "alert");
    }
    if (mode === "evidence") {
      pick("evidence", "partial");
      pick("evidence", "independent");
      expect(set("result")).toHaveValue("");
    }
    hidden("wal");
    hidden("primary");
    if (mode !== "evidence") hidden("command");
  });

it.each(["escape", "window", "platform", "lock", "epoch", "transition", "unlock"])(
  "R2865 closes a private review without retaining its members after %s", (mode) => {
    pair();
    pick("result", "matched");
    pick("wal", "empty");
    if (mode === "escape") {
      fireEvent.keyDown(set("wal"), { key: "Escape", isComposing: true });
      fireEvent.keyDown(set("wal"), { key: "Escape", keyCode: 229 });
      expect(set("wal")).toHaveValue("empty");
      fireEvent.keyDown(set("wal"), { key: "Escape" });
      expect(toggle()).toHaveFocus();
    } else act(() => {
      const previous = vault.getState();
      if (mode === "window") surface.window = "detached-2";
      if (mode === "platform") surface.platform = "linux";
      document.dispatchEvent(new Event("visibilitychange"));
      if (mode === "lock") vault.setState({ state: "locked" });
      if (mode === "transition") vault.setState({ transitionPending: true });
      if (mode === "unlock") vault.setState({ requiresUnlock: true });
      if (mode === "epoch") vault.setState({ securityEpoch: previous.securityEpoch + 1 });
      surface.window = "main";
      surface.platform = "windows";
      vault.setState(previous, true);
      document.dispatchEvent(new Event("visibilitychange"));
    });
    hidden("evidence");
    hidden("wal");
    expect(toggle()).toHaveAttribute("aria-expanded", "false");
    inventory();
    expect(by("missing-progress")).toHaveTextContent("0 of 2");
    hidden("evidence");
  });
