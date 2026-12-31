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


const row = (suffix: string) => screen.getByTestId("backup-" + suffix);
const absent = (suffix: string) => expect(screen.queryByTestId("backup-" + suffix)).toBeNull();
const pick = (suffix: string, value: string) => fireEvent.change(row(suffix), { target: { value } });
const check = (suffix: string) => fireEvent.click(row(suffix));
const options = (id: string) => within(row(id)).getAllByRole("option").map((o) => o.getAttribute("value"));
const main = "orchestration.db";

function start() {
  render(<BackupPreviousAgents />);
  open();
  pick("journal-phase", "original");
  absent("journal-result");
  absent("original-preview");
  absent("copy-result");
  expect(within(guide()).queryByRole("textbox")).toBeNull();
}

function approve() {
  for (const next of ["both", "members", "journal", "history"]) {
    absent("copy-apply");
    check("copy-" + next);
  }
  return row("copy-apply");
}

it.each(["unchanged", "replacing", "committed"])("limits %s review to one explicitly selected old file", (state) => {
  start();
  pick("original-state", state);
  expect(row("original-preview").textContent).toBe("taomni-cli orchestration profile-privacy --agent-original-copies"
    + " --original-state " + state + ' --profile-dir "<data-directory>" --json');
  expect(row("original-intent")).toBeDisabled();
  expect(row("original-numbered")).toBeDisabled();
  expect(row("original-rolling")).toHaveAccessibleName(/current.rollingFiles/);
  pick("original-rolling", "1");
  pick("original-numbered", "3");
  if (state === "replacing") {
    expect(row("original-intent")).toBeDisabled();
    pick("original-replaced", "2");
    expect(options("original-removed")).toEqual(["", "0", "1"]);
    pick("original-removed", "1");
  } else {
    absent("original-removed");
    absent("original-replaced");
  }
  check("original-intent");
  pick("copy-result", "eligible");
  expect(options("copy-family")).toEqual(["", "rolling"]);
  pick("copy-family", "rolling");
  expect(options("copy-file")).toEqual(["", main]);
  pick("copy-file", main);
  const result = approve();
  const command = result.querySelector("code")!.textContent;
  expect(command).toBe("taomni-cli orchestration profile-privacy --agent-protect-original-copy --original-state "
    + state + " <id> --rolling-files 1 --numbered-files 3"
    + (state === "replacing" ? " --replaced-primaries 2 --removed-sidecars 1" : " --replaced-primaries 0 --removed-sidecars 0")
    + " --verified-original-intent --family rolling --agent-file orchestration.db --bytes <bytes>"
    + " --verified-unrotated-family --verified-all-members --verified-original-journal --verified-read-only-history"
    + ' --profile-dir "<data-directory>" --confirm-review <review> --json');
  pick("original-numbered", "2");
  expect(row("original-intent")).not.toBeChecked();
  absent("copy-apply");
  absent("copy-result");
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("recomputes the replacement prefix when the number of originals changes", () => {
  start();
  pick("original-state", "replacing");
  pick("original-rolling", "4");
  pick("original-numbered", "12");
  pick("original-replaced", "3");
  expect(options("original-removed").at(-1)).toBe("9");
  pick("original-removed", "9");
  check("original-intent");
  pick("copy-result", "eligible");
  pick("copy-family", "rolling");
  pick("copy-file", main + "-shm");
  expect(approve()).toHaveTextContent("--agent-file " + main + "-shm");
  pick("copy-file", main + "-wal");
  absent("copy-apply");
  expect(row("copy-both")).not.toBeChecked();
  expect(approve()).toHaveTextContent("--agent-file " + main + "-wal");
  pick("original-numbered", "1");
  absent("copy-apply");
  expect(options("original-replaced")).toEqual(["", "1"]);
  pick("original-replaced", "1");
  expect(options("original-removed")).toEqual(["", "0"]);
  pick("original-removed", "0");
  check("original-intent");
  expect(row("copy-result")).toHaveValue("");
  pick("original-state", "unchanged");
  expect(row("original-rolling")).toHaveValue("");
  absent("original-removed");
  absent("copy-result");
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("withdraws all consent on a changed result or Vault generation and explains the outstanding numbered copies", () => {
  start();
  pick("original-state", "committed");
  pick("original-rolling", "2");
  pick("original-numbered", "3");
  check("original-intent");
  pick("copy-result", "eligible");
  pick("copy-family", "rolling");
  pick("copy-file", main);
  approve();
  pick("copy-result", "blocked");
  expect(row("copy-next")).toHaveTextContent("preserve every file");
  absent("copy-apply");
  pick("copy-result", "applied");
  expect(row("copy-next")).toHaveTextContent("rotationChanged=false");
  pick("copy-result", "verified");
  expect(row("copy-next")).toHaveTextContent("separate numbered review");
  pick("copy-result", "eligible");
  expect(row("copy-family")).toHaveValue("");
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  absent("original-guide");
  absent("journal-guide");
  expect(controls.invoke).not.toHaveBeenCalled();
});

it("keeps Escape local and respects IME while explaining incomplete history in Chinese", () => {
  start();
  act(() => setLocale("zh-CN"));
  expect(guide()).toHaveTextContent("任何 Agent 文件都不能已移动或发布");
  pick("original-state", "replacing");
  expect(row("original-stop")).toHaveTextContent("若检查失败，请保留所有文件");
  fireEvent.keyDown(row("original-rolling"), { key: "Escape", isComposing: true });
  expect(row("original-state")).toHaveValue("replacing");
  fireEvent.keyDown(row("original-rolling"), { key: "Escape", keyCode: 229 });
  expect(row("original-state")).toHaveValue("replacing");
  fireEvent.keyDown(row("original-rolling"), { key: "Escape" });
  absent("journal-guide");
  expect(toggle()).toHaveFocus();
  open();
  expect(row("journal-phase")).toHaveValue("before");
  expect(controls.invoke).not.toHaveBeenCalled();
});
