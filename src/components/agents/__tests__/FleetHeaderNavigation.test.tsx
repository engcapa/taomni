import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { definition, references, rename, type LanguageAction } from "../../../lib/orchestration/languageJob";
import { headerNavigation, localCapabilities } from "../../../lib/orchestration/localPlan";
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
const line = (key: string) => screen.findByTestId("fleet-line-" + key);
const calls = (type: string) => invoke.mock.calls
  .filter(([cmd, args]) => cmd === "orchestration_workspace_job" && args.request.command.navigation?.command.type === type)
  .map(([, args]) => args.request.command.navigation);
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

async function open(action: LanguageAction = definition, flags = "&headers=1") {
  window.history.replaceState({}, "", "/?fleetFixture=language-job" + flags);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  const task = action === definition ? "T-143" : action === references ? "T-142" : "T-141";
  fireEvent.click(await screen.findByTestId("fleet-task-item-" + task));
  await waitFor(() => expect(id("job-tools")).toBeEnabled());
  click("job-tools");
  await screen.findByTestId("fleet-job-recipe");
  set("job-recipe", action === definition ? "cpp-definition" : action === references ? "cpp-references" : "cpp-rename-preview");
  set("job-path", "src/example.cpp");
  set("language-line", "2");
  set("language-column", "21");
  set("language-identifier", "total");
}

const names = "bridge.hpp\nmath.hpp";
function choose() {
  expect(id("headers-select")).not.toBeChecked();
  expect(id("job-review")).toBeEnabled();
  click("headers-select");
  expect(id("job-review")).toBeDisabled();
  set("headers-names", names);
  click("headers-public");
  expect(id("job-review")).toBeEnabled();
}

async function start(extra = "", enabled = true) {
  await open(references, "&headers=1" + (enabled ? "&navigate=1" : "") + extra);
  choose();
  click("job-review");
  await screen.findByTestId("fleet-headers-review");
  click("headers-ack");
  click("headers-next");
  click("headers-ack");
  click("headers-share");
  click("headers-review-confirm");
  fireEvent.click(await screen.findByTestId("fleet-header-locations"));
  await screen.findByTestId("fleet-headers-snapshot");
  if (enabled) await line("group");
}

async function approve() {
  click("line-review");
  const details = await line("offer");
  expect(id("line-discard")).toHaveFocus();
  expect(id("line-public")).not.toBeChecked();
  expect(id("line-show")).toBeDisabled();
  expect(absent("line-code")).toBeNull();
  expect(id("line-group")).toBeDisabled();
  expect(details).toHaveTextContent("Show it only in this window");
  click("line-public");
  expect(id("line-show")).toBeEnabled();
}

async function visible(text: string) {
  click("line-show");
  const body = await line("code");
  expect(body.textContent).toBe(text);
  expect(id("line-hit")).toHaveTextContent("total");
  expect(body.querySelector("a,button,iframe,script")).toBeNull();
  expect(id("line-hide")).toHaveFocus();
  expect(id("line-group")).toBeDisabled();
  expect(id("job-history")).not.toHaveTextContent(text);
}

it("requires an independent main-only grant and keeps previous session locations usable", async () => {
  const settings = { maxConcurrentSlots: 2, activeSlots: 1, publicHeaders: true, headerNavigation: true,
    workspaceActions: [references] };
  const raw = ["run.plan", headerNavigation, "lsp.publicHeader", "lsp.publicHeaders"];
  expect(localCapabilities(raw, "main", settings)).toContain(headerNavigation);
  expect(localCapabilities(raw, "other", settings)).not.toContain(headerNavigation);
  expect(localCapabilities(raw, "main", { ...settings, headerNavigation: false })).not.toContain(headerNavigation);
  expect(localCapabilities(raw, "main", { ...settings, publicHeaders: false })).not.toContain(headerNavigation);
  expect(localCapabilities(raw, "main", { ...settings, workspaceActions: [rename] })).not.toContain(headerNavigation);
  await start("", false);
  expect(absent("line")).toBeNull();
  expect(id("headers-snapshot")).toHaveTextContent("total");
});

it("opens the exact grouped definition and reference with a new decision and fresh highlight per visit", async () => {
  await start();
  expect(id("line-group")).toHaveValue("definition");
  expect(id("line-group").querySelectorAll("option")).toHaveLength(4);
  expect(id("line-position")).toHaveTextContent("line 2, columns 12–16");
  await approve();
  expect(id("line-offer")).toHaveTextContent("math.hpp");
  expect(id("line-offer")).toHaveTextContent("Worker Codex");
  expect(id("line-offer")).not.toHaveTextContent("return 7");
  await visible("inline int total() { return 7; }");
  expect(id("line-hit").previousSibling?.textContent).toBe("inline int ");
  click("line-hide");
  expect(id("line-review")).toHaveFocus();
  expect(absent("line-code")).toBeNull();
  set("line-group", "header-1");
  expect(id("line-position")).toHaveTextContent("line 3, columns 29–33");
  await approve();
  expect(id("line-offer")).toHaveTextContent("bridge.hpp");
  await visible("inline int step0() { return total(); }");
  act(() => setLocale("zh-CN"));
  expect(id("line-hide")).toHaveTextContent("隐藏这一行");
  fireEvent.keyDown(id("line-hide"), { key: "Escape" });
  expect(id("line-review")).toHaveFocus();
  expect(absent("line-visible")).toBeNull();
  expect(calls("show")).toHaveLength(2);
  expect(calls("dismiss")).toHaveLength(2);
  expect(id("headers-snapshot")).toBeVisible();
});

it("selects the second same-line reference without changing the language job or selecting the first token", async () => {
  await start();
  set("line-group", "source");
  expect(id("line-prev")).toBeDisabled();
  click("line-next");
  expect(id("line-position")).toHaveTextContent("Match 2 of 2 · line 2, columns 31–35");
  expect(id("line-next")).toBeDisabled();
  click("line-prev");
  expect(id("line-position")).toHaveTextContent("Match 1 of 2");
  click("line-next");
  await approve();
  await visible("int main() { return total() + total(); }");
  expect(id("line-hit").previousSibling?.textContent).toBe("int main() { return total() + ");
  expect(calls("review")[0].command.selection).toMatchObject({ occurrence: 2, ordinal: 0, character: 30 });
  expect(calls("current").length).toBeGreaterThan(0);
  click("job-stop");
  await waitFor(() => expect(absent("header-locations")).toBeNull());
  expect(absent("line-visible")).toBeNull();
  expect(calls("show")).toHaveLength(1);
});

it("keeps the prior single-header approval and reveals no line until a separate owner confirmation", async () => {
  await open(definition, "&header=1&navigate=1");
  click("header-select");
  set("header-name", "math.hpp");
  click("header-public");
  click("job-review");
  fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
  fireEvent.click(await screen.findByTestId("fleet-header-locations"));
  await line("group");
  expect(id("line-group").querySelectorAll("option")).toHaveLength(2);
  set("line-group", "origin");
  await approve();
  click("line-discard");
  expect(id("line-review")).toHaveFocus();
  expect(calls("show")).toHaveLength(0);
  await approve();
  await visible("int main() { return total() + total(); }");
  fireEvent.blur(window);
  expect(absent("line-visible")).toBeNull();
  expect(calls("dismiss")).toHaveLength(2);
  expect(id("header-snapshot")).toBeVisible();
});

it("preserves IME edits and discards only the pending review before the surrounding snapshot closes", async () => {
  await start();
  await approve();
  for (const key of [{ isComposing: true }, { keyCode: 229 }, { repeat: true }]) {
    fireEvent.keyDown(id("line-public"), { key: "Escape", ...key });
    expect(id("line-show")).toBeEnabled();
  }
  fireEvent.keyDown(id("line-public"), { key: "Escape" });
  expect(id("line-review")).toHaveFocus();
  expect(id("line-message")).toHaveTextContent("Review discarded");
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("show")).toHaveLength(0);
  await approve();
  act(() => vault.setState({ transitionPending: true }));
  expect(absent("line-offer")).toBeNull();
  expect(calls("dismiss")).toHaveLength(2);
});

it("rejects a changed body and an uncertain delivery without repeating the show command", async () => {
  await start("&changedLine=1");
  await approve();
  click("line-show");
  expect(await line("message")).toHaveTextContent("No verified line");
  expect(absent("line-code")).toBeNull();
  expect(calls("show")).toHaveLength(1);
  expect(calls("dismiss")).toHaveLength(1);
  window.history.replaceState({}, "", "/?fleetFixture=language-job&headers=1&navigate=1&lostLine=1");
  await approve();
  click("line-show");
  expect(await line("message")).toHaveTextContent("Do not resubmit");
  expect(absent("line-visible")).toBeNull();
  expect(calls("show")).toHaveLength(2);
  expect(id("headers-snapshot")).toBeVisible();
});

it("discards a delayed reply on a different subscription and never restores a formerly visible line", async () => {
  await start();
  await approve();
  let release!: () => void;
  const waiting = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementationOnce(async (...args: Parameters<typeof invokeOrchestration>) => {
    const result = await invokeOrchestration(...args);
    await waiting;
    return result;
  });
  click("line-show");
  expect(calls("show")).toHaveLength(1);
  act(() => fleet.setState({ subscriptionId: "another" }));
  await act(async () => { release(); await waiting; });
  expect(absent("line-code")).toBeNull();
  expect(absent("line-offer")).toBeNull();
  expect(calls("show")).toHaveLength(1);
});

it("a later failed validity read hides all code and a removed role cannot reinstate it", async () => {
  await start();
  await approve();
  await visible("inline int total() { return 7; }");
  window.history.replaceState({}, "", "/?fleetFixture=language-job&headers=1&navigate=1&expiredLine=1");
  await waitFor(() => expect(absent("line-code")).toBeNull(), { timeout: 2_000 });
  expect(id("line-message")).toHaveTextContent("The line is hidden");
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((s) => s !== headerNavigation) }));
  expect(absent("line")).toBeNull();
  expect(id("headers-snapshot")).toBeVisible();
});

it("stops showing the line if the private status IPC stalls and ignores late success", async () => {
  await start();
  await approve();
  await visible("inline int total() { return 7; }");
  let unblock!: () => void;
  const stalled = new Promise<void>((resolve) => { unblock = resolve; });
  invoke.mockImplementation(async (...args: Parameters<typeof invokeOrchestration>) => {
    const result = await invokeOrchestration(...args);
    const command = (args[1] as { request?: { command?: { navigation?: { command?: { type?: string } } } } } | undefined)
      ?.request?.command?.navigation?.command;
    if (command?.type === "current") await stalled;
    return result;
  });
  try {
    await waitFor(() => expect(absent("line-code")).toBeNull(), { timeout: 3_500 });
    expect(calls("current")).toHaveLength(2);
    expect(calls("dismiss")).toHaveLength(1);
    expect(id("line-message")).toHaveTextContent("The line is hidden");
  } finally {
    await act(async () => { unblock(); await stalled; });
  }
  expect(absent("line-code")).toBeNull();
  expect(calls("show")).toHaveLength(1);
}, 7_000);

it("retires an owner line immediately if the live slot is lost even before the next status poll", async () => {
  await start();
  await approve();
  await visible("inline int total() { return 7; }");
  const tasks = fleet.getState().tasks;
  act(() => fleet.setState({ tasks: tasks.map((t) => t.id === "T-142" ? { ...t, slotHeld: false } : t) }));
  expect(absent("line")).toBeNull();
  act(() => fleet.setState({ tasks }));
  expect(absent("line-code")).toBeNull();
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("show")).toHaveLength(1);
});
