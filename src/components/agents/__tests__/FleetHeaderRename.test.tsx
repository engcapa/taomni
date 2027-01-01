import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { references, rename } from "../../../lib/orchestration/languageJob";
import { headerRename, localCapabilities } from "../../../lib/orchestration/localPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const id = (key: string) => screen.getByTestId("fleet-" + key);
const absent = (key: string) => screen.queryByTestId("fleet-" + key);
const set = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
const click = (key: string) => fireEvent.click(id(key));
const calls = (type: string) => invoke.mock.calls
  .filter(([cmd, args]) => cmd === "orchestration_workspace_job" && args.request.command.preview?.command.type === type)
  .map(([, args]) => args.request.command.preview);
const original = window.location.href;
const locale = getLocale();

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  vi.unstubAllGlobals();
  setLocale(locale);
  window.history.replaceState({}, "", original);
});

const flags = "&renameHeaders=1";
const names = "bridge.hpp\nmath.hpp";
const launched = () => invoke.mock.calls.filter(([cmd, args]) => {
  if (cmd !== "orchestration_workspace_job") return false;
  const c = args.request.command;
  return [c.type, c.set?.command.type, c.pair?.command.type, c.preview?.command.type].includes("start");
});

async function open(options = flags) {
  window.history.replaceState({}, "", "/?fleetFixture=language-job" + options);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await waitFor(() => expect(id("job-tools")).toBeEnabled());
  click("job-tools");
  await screen.findByTestId("fleet-job-recipe");
  set("job-recipe", "cpp-rename-preview");
  set("job-path", "src/example.cpp");
  set("language-line", "2");
  set("language-column", "21");
  set("language-identifier", "total");
  set("language-replacement", "amount");
}

async function prepare(extra = "", one = false) {
  await open(flags + extra);
  expect(id("headers-source")).toBeChecked();
  expect(id("job-review")).toBeEnabled();
  click("headers-select");
  expect(absent("discover-select")).toBeNull();
  expect(absent("header-select")).toBeNull();
  expect(id("job-review")).toBeDisabled();
  set("headers-names", one ? "math.hpp" : names);
  click("headers-public");
  expect(id("job-review")).toBeEnabled();
  click("job-review");
}

async function approve(extra = "", one = false) {
  await prepare(extra, one);
  const dialog = await screen.findByTestId("fleet-headers-review");
  expect(dialog).toHaveTextContent("Claude Code");
  expect(id("rename-proposal")).toHaveTextContent("total → amount");
  expect(id("headers-review-confirm")).toBeDisabled();
  click("headers-ack");
  if (!one) {
    click("headers-next");
    click("headers-ack");
  }
  expect(id("headers-review-confirm")).toBeDisabled();
  click("headers-share");
  click("headers-review-confirm");
}

async function show(extra = "", one = false) {
  await approve(extra, one);
  fireEvent.click(await screen.findByTestId("fleet-rename-preview"));
  await screen.findByTestId("fleet-rename-summary");
  expect(launched()).toHaveLength(1);
}

it("does not infer a rename grant from a lookup grant, discovery, navigation or a raw flag", async () => {
  const settings = { maxConcurrentSlots: 3, activeSlots: 1, publicHeader: true, publicHeaders: true,
    publicRename: true, headerDiscovery: true, workspaceActions: [rename] };
  const raw = ["run.plan", headerRename];
  expect(localCapabilities(raw, "main", settings)).toContain(headerRename);
  expect(localCapabilities(raw, "other", settings)).not.toContain(headerRename);
  expect(localCapabilities(raw, "main", { ...settings, publicRename: false })).not.toContain(headerRename);
  expect(localCapabilities(raw, "main", { ...settings, workspaceActions: [references] })).not.toContain(headerRename);
  await open("&header=1&headers=1&navigate=1&discover=1");
  expect(absent("headers-select")).toBeNull();
  click("job-review");
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("total");
  expect(calls("inspect")).toHaveLength(0);
});

it("retains the original read-only scope and resets plan confirmation on capability changes", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  set("new-run-objective", "Review a public rename");
  set("new-run-project", "sample");
  set("new-run-scope", "read");
  set("request-job", rename);
  expect(id("new-run-modal")).toHaveTextContent("1 to 8 public headers");
  expect(id("plan-scope")).toHaveTextContent(rename);
  expect(id("plan-scope")).not.toHaveTextContent("worktree:write");
  click("new-run-submit");
  fireEvent.click(await screen.findByTestId("fleet-approve-job"));
  expect(id("plan-approve")).toBeEnabled();
  const capabilities = fleet.getState().capabilities;
  act(() => fleet.setState({ capabilities: capabilities.filter((v) => v !== headerRename) }));
  expect(id("plan-approve")).toBeDisabled();
  expect(id("approve-job")).not.toBeChecked();
  act(() => fleet.setState({ capabilities }));
  expect(id("plan-approve")).toBeDisabled();
  expect(launched()).toHaveLength(0);
});

it("prevents stale acknowledgement after editing either name, the source, dependency order or IME submission", async () => {
  await open();
  click("headers-select");
  for (const invalid of ["path/math.hpp", "math.hpp\nMath.hpp", "../other.hpp", "password.h"]) {
    set("headers-names", invalid);
    expect(id("headers-invalid")).toBeVisible();
    expect(id("headers-public")).toBeDisabled();
  }
  set("headers-names", names);
  click("headers-public");
  set("language-replacement", "main");
  expect(id("headers-public")).not.toBeChecked();
  expect(id("headers-public")).toBeDisabled();
  set("language-replacement", "amount");
  click("headers-public");
  set("language-identifier", "other");
  expect(id("job-review")).toBeDisabled();
  set("language-identifier", "total");
  click("headers-public");
  set("headers-names", "math.hpp\nbridge.hpp");
  expect(id("job-review")).toBeDisabled();
  set("headers-names", names);
  click("headers-public");
  fireEvent.compositionStart(id("language-replacement"));
  fireEvent.keyDown(id("language-replacement"), { key: "Enter" });
  fireEvent.compositionEnd(id("language-replacement"));
  expect(calls("inspect")).toHaveLength(0);
  set("job-path", "src/other.cpp");
  expect(id("headers-names")).toHaveValue("");
  expect(id("job-review")).toBeDisabled();
});

it("checks each ordered member and the distinct recipient consent, then cancels without execution", async () => {
  await prepare();
  const dialog = await screen.findByTestId("fleet-headers-review");
  expect(dialog).toHaveTextContent("Claude Code");
  expect(dialog).toHaveTextContent("up to 128 edit positions");
  expect(id("headers-review-cancel")).toHaveFocus();
  expect(id("headers-member")).toHaveTextContent("f578379f");
  click("headers-ack");
  expect(id("headers-share")).toBeDisabled();
  click("headers-next");
  expect(id("headers-member")).toHaveTextContent("24ddf2b4");
  expect(id("headers-ack")).toHaveFocus();
  click("headers-ack");
  click("headers-share");
  expect(id("headers-review-confirm")).toBeEnabled();
  click("headers-prev");
  click("headers-ack");
  expect(id("headers-share")).not.toBeChecked();
  expect(id("headers-review-confirm")).toBeDisabled();
  click("headers-review-cancel");
  await screen.findByTestId("fleet-job-notice");
  expect(id("headers-public")).not.toBeChecked();
  expect(launched()).toHaveLength(0);
  expect(calls("inspect")).toHaveLength(1);
});

it("explores each source, unchanged relay, definition and digest and withdraws the unclaimed receipt", async () => {
  await show("&header=1&headers=1&discover=1&navigate=1");
  expect(calls("start")[0].command.reviewedHeaders).toHaveLength(2);
  expect(calls("locations")).toHaveLength(1);
  expect(id("rename-summary")).toHaveTextContent("3 proposed edits in 2 of 3 files");
  expect(id("rename-summary")).not.toHaveTextContent("math.hpp");
  expect(id("rename-edit")).toHaveTextContent("be1050ea");
  expect(id("rename-edit")).toHaveTextContent("7c56bc9e");
  expect(id("rename-edit")).toHaveTextContent("columns 21–25");
  expect(id("rename-edit")).toHaveTextContent("Selected use");
  click("rename-next");
  expect(id("rename-edit")).toHaveTextContent("columns 31–35");
  expect(id("rename-next")).toBeDisabled();
  click("rename-prev");
  expect(id("rename-prev")).toBeDisabled();
  set("rename-file", "1");
  expect(id("rename-edit")).toHaveTextContent("No edit");
  expect(id("rename-edit")).toHaveTextContent("f578379f");
  expect(id("rename-next")).toBeDisabled();
  set("rename-file", "2");
  expect(id("rename-edit")).toHaveTextContent("Verified definition");
  expect(id("rename-edit")).toHaveTextContent("columns 12–16");
  expect(id("rename-edit")).toHaveTextContent("474595f1");
  expect(absent("line")).toBeNull();
  expect(absent("header-locations")).toBeNull();
  expect(id("job-history")).not.toHaveTextContent("amount");
  expect(id("job-history")).not.toHaveTextContent("src/");
  expect(id("job-history")).not.toHaveTextContent("7c56bc9e");
  fireEvent.keyDown(id("rename-next"), { key: "Escape", isComposing: true });
  expect(id("rename-summary")).toBeVisible();
  fireEvent.keyDown(id("rename-file"), { key: "Escape" });
  expect(absent("rename-summary")).toBeNull();
  expect(id("rename-preview")).toHaveFocus();
  click("rename-preview");
  await screen.findByTestId("fleet-rename-summary");
  expect(calls("locations")).toHaveLength(2);
  expect(launched()).toHaveLength(1);
  click("job-stop");
  await waitFor(() => expect(id("job-history")).toHaveTextContent("Permission withdrawn"));
  expect(absent("rename-preview")).toBeNull();
  expect(absent("rename-summary")).toBeNull();
});

it("uses the same strict preview envelope for exactly one explicitly selected header", async () => {
  await show("", true);
  expect(calls("start")[0].command.reviewedHeaders).toHaveLength(1);
  expect(id("rename-file").querySelectorAll("option")).toHaveLength(2);
  expect(id("rename-edit")).toHaveTextContent("c07fce54");
  set("rename-file", "1");
  expect(id("rename-edit")).toHaveTextContent("Verified definition");
});

it("does not show an execution dialog for a failed manifest", async () => {
  await prepare("&renameStale=1");
  expect(await screen.findByTestId("fleet-job-notice")).toHaveTextContent("Could not verify");
  expect(absent("headers-review")).toBeNull();
  expect(launched()).toHaveLength(0);
});

it("refuses a changed source after confirmation and does not switch to the legacy path", async () => {
  await approve("&renameChanged=1");
  expect(await screen.findByTestId("fleet-job-notice")).toHaveTextContent("Could not verify");
  expect(absent("rename-preview")).toBeNull();
  expect(launched()).toHaveLength(1);
  expect(id("job-tools")).toBeDisabled();
});

it("recovers by history after a lost start receipt without replay or implicit disclosure", async () => {
  await approve("&renameLost=1");
  await screen.findByTestId("fleet-job-notice");
  await screen.findByTestId("fleet-rename-preview");
  expect(calls("locations")).toHaveLength(0);
  click("rename-preview");
  expect(await screen.findByTestId("fleet-rename-summary")).toHaveTextContent("total → amount");
  expect(launched()).toHaveLength(1);
});

it("discards the complete projection on a missing candidate digest", async () => {
  await approve("&renamePartial=1");
  fireEvent.click(await screen.findByTestId("fleet-rename-preview"));
  await screen.findByTestId("fleet-rename-unavailable");
  expect(absent("rename-summary")).toBeNull();
  expect(absent("rename-edit")).toBeNull();
  expect(launched()).toHaveLength(1);
});

it("synchronously withdraws an open review on subscriber ABA", async () => {
  await prepare();
  await screen.findByTestId("fleet-headers-review");
  const subscriptionId = fleet.getState().subscriptionId;
  act(() => {
    fleet.setState({ subscriptionId: "swapped" });
    fleet.setState({ subscriptionId });
  });
  await waitFor(() => expect(absent("headers-review")).toBeNull());
  expect(absent("headers-public")).toBeNull();
  expect(id("job-review")).toBeDisabled();
  expect(launched()).toHaveLength(0);
});

it("drops a pending owner read on Vault suspension and never accepts the same reply later", async () => {
  await approve();
  const button = await screen.findByTestId("fleet-rename-preview");
  let release!: () => void;
  const waiting = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementationOnce(async (...args: Parameters<typeof invokeOrchestration>) => {
    const response = await invokeOrchestration(...args);
    await waiting;
    return response;
  });
  fireEvent.click(button);
  expect(calls("locations")).toHaveLength(1);
  act(() => {
    vault.setState({ transitionPending: true });
    vault.setState({ transitionPending: false });
  });
  await act(async () => { release(); await waiting; });
  expect(absent("rename-summary")).toBeNull();
  expect(launched()).toHaveLength(1);
});

const discover = "&renameHeaders=1&discoverRename=1";
function nextFile() {
  expect(id("discover-public")).not.toBeChecked();
  expect(id("discover-continue")).toBeDisabled();
  click("discover-public");
  click("discover-continue");
}

async function fromEntry(extra = "") {
  await open(discover + extra);
  click("discover-select");
  expect(absent("headers-names")).toBeNull();
  expect(absent("job-review")).toBeNull();
  expect(id("discover-rename")).toHaveTextContent("total → amount");
  set("discover-limit", "2");
  nextFile();
  expect(await screen.findByTestId("fleet-discover-next")).toHaveTextContent("bridge.hpp");
  expect(id("discover-index")).not.toHaveTextContent("math.hpp");
  nextFile();
  await waitFor(() => expect(id("discover-next")).toHaveTextContent("math.hpp"));
  nextFile();
  await screen.findByTestId("fleet-discover-complete");
  expect(launched()).toHaveLength(0);
  nextFile();
}

it("never infers rename discovery from an ordinary lookup, raw flag or detached window", async () => {
  const key = "lsp.renameDiscovery";
  const settings = { maxConcurrentSlots: 3, activeSlots: 1, publicRename: true, renameDiscovery: true, workspaceActions: [rename] };
  const raw = ["run.plan", key, headerRename];
  expect(localCapabilities(raw, "main", settings)).toContain(key);
  expect(localCapabilities(raw, "other", settings)).not.toContain(key);
  for (const change of [{ publicRename: false }, { renameDiscovery: false }, { workspaceActions: [references] }]) {
    expect(localCapabilities(raw, "main", { ...settings, ...change })).not.toContain(key);
  }
  await open(flags + "&header=1&headers=1&discover=1");
  expect(absent("discover-select")).toBeNull();
});

it("shows a separate read-only decision for every file after rename discovery", async () => {
  await fromEntry();
  await screen.findByTestId("fleet-headers-review");
  expect(launched()).toHaveLength(0);
  expect(id("rename-proposal")).toHaveTextContent("total → amount");
  expect(id("headers-review-confirm")).toBeDisabled();
  click("headers-ack");
  click("headers-next");
  click("headers-ack");
  expect(id("headers-review-confirm")).toBeDisabled();
  click("headers-share");
  click("headers-review-confirm");
  fireEvent.click(await screen.findByTestId("fleet-rename-preview"));
  expect(await screen.findByTestId("fleet-rename-summary")).toHaveTextContent("3 proposed edits in 2 of 3 files");
  expect(launched()).toHaveLength(1);
  expect(calls("inspect")).toHaveLength(0);
});

it.each(["&replacedIndex=1", "&renameStale=1"])("rejects a changed index or rename manifest on finish (%s)", async (flag) => {
  await fromEntry(flag);
  await screen.findByTestId("fleet-discover-notice");
  expect(absent("headers-review")).toBeNull();
  expect(launched()).toHaveLength(0);
});

it("invalidates the prepared rename after even a transient loss of discovery authority", async () => {
  await fromEntry();
  await screen.findByTestId("fleet-headers-review");
  click("headers-ack");
  click("headers-next");
  click("headers-ack");
  click("headers-share");
  const stale = id("headers-review-confirm");
  const { capabilities } = fleet.getState();
  await act(async () => {
    fleet.setState({ capabilities: capabilities.filter((v) => v !== "lsp.renameDiscovery") });
    fleet.setState({ capabilities });
    stale.click();
  });
  expect(absent("headers-review")).toBeNull();
  expect(launched()).toHaveLength(0);
  expect(absent("discover-index")).toBeNull();
});

it("resets public consent and explains a disallowed name before reading a source", async () => {
  await open(discover);
  click("discover-select");
  click("discover-public");
  set("language-replacement", "class");
  expect(id("discover-hint")).toHaveAttribute("role", "alert");
  expect(id("discover-hint")).toHaveTextContent("reserved");
  expect(absent("discover-public")).toBeNull();
  set("language-replacement", "amount");
  expect(id("discover-public")).not.toBeChecked();
  expect(id("discover-continue")).toBeDisabled();
  expect(launched()).toHaveLength(0);
});

it("keeps a discovered single header on the separate rename path and can dismiss it", async () => {
  await open(discover + "&singleRename=1");
  click("discover-select");
  nextFile();
  expect(await screen.findByTestId("fleet-discover-next")).toHaveTextContent("math.hpp");
  nextFile();
  await screen.findByTestId("fleet-discover-complete");
  nextFile();
  await screen.findByTestId("fleet-headers-review");
  expect(id("rename-proposal")).toHaveTextContent("total → amount");
  expect(id("headers-review-cancel")).toHaveFocus();
  expect(id("headers-review-confirm")).toBeDisabled();
  click("headers-review-cancel");
  await screen.findByTestId("fleet-job-notice");
  expect(id("discover-public")).not.toBeChecked();
  expect(launched()).toHaveLength(0);
  expect(calls("inspect")).toHaveLength(0);
});
