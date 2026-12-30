import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { definition, references, rename, type LanguageAction } from "../../../lib/orchestration/languageJob";
import { headerDiscovery, localCapabilities } from "../../../lib/orchestration/localPlan";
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
  .filter(([cmd, args]) => cmd === "orchestration_workspace_job" && args.request.command.discovery?.command.type === type)
  .map(([, args]) => args.request.command.discovery);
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

const flags = "&header=1&headers=1&discover=1&navigate=1";

async function open(action: LanguageAction = references, options = flags) {
  window.history.replaceState({}, "", "/?fleetFixture=language-job" + options);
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

const launched = () => invoke.mock.calls.filter(([cmd, args]) => {
  if (cmd !== "orchestration_workspace_job") return false;
  const c = args.request.command;
  return c.set?.command.type === "start" || c.pair?.command.type === "start" || c.type === "start";
});

function accept() {
  expect(id("discover-public")).not.toBeChecked();
  expect(id("discover-continue")).toBeDisabled();
  click("discover-public");
  expect(id("discover-continue")).toBeEnabled();
  click("discover-continue");
}

async function ready(action: LanguageAction = references, options = flags) {
  await open(action, options);
  expect(id("headers-source")).toBeChecked();
  expect(id("discover-select")).not.toBeChecked();
  click("discover-select");
  expect(absent("job-review")).toBeNull();
  expect(absent("headers-names")).toBeNull();
  accept();
  await screen.findByTestId("fleet-discover-next");
}

async function finish() {
  accept();
  await waitFor(() => expect(id("discover-next")).toHaveTextContent("math.hpp"));
  accept();
  await screen.findByTestId("fleet-discover-complete");
  expect(absent("discover-next")).toBeNull();
  expect(calls("read")).toHaveLength(2);
  expect(launched()).toHaveLength(0);
  accept();
  await screen.findByTestId("fleet-headers-review");
}

it("requires a new main grant and both original capabilities, including when raw flags are forged", async () => {
  const settings = { maxConcurrentSlots: 3, activeSlots: 1, publicHeader: true, publicHeaders: true,
    headerDiscovery: true, workspaceActions: [references] };
  const raw = ["run.plan", headerDiscovery, "lsp.publicHeader", "lsp.publicHeaders"];
  expect(localCapabilities(raw, "main", settings)).toContain(headerDiscovery);
  expect(localCapabilities(raw, "another", settings)).not.toContain(headerDiscovery);
  for (const change of [{ publicHeader: false }, { publicHeaders: false }, { headerDiscovery: false }, { workspaceActions: [rename] }]) {
    expect(localCapabilities(raw, "main", { ...settings, ...change })).not.toContain(headerDiscovery);
  }
  await open(references, "&header=1&headers=1&navigate=1");
  expect(absent("discover-select")).toBeNull();
  expect(id("job-review")).toBeEnabled();
  click("headers-select");
  expect(id("headers-names")).toHaveValue("");
  click("header-select");
  expect(id("header-name")).toHaveValue("");
});

it("binds the entry checkbox to the original scope, symbol and cap before any read", async () => {
  await open();
  click("discover-select");
  expect(id("discover-source")).toHaveTextContent("src/example.cpp");
  expect(id("discover-source")).toHaveTextContent("Codex");
  expect(id("discover-limit").querySelectorAll("option")).toHaveLength(8);
  click("discover-public");
  set("discover-limit", "8");
  expect(id("discover-public")).not.toBeChecked();
  click("discover-public");
  set("language-column", "22");
  expect(id("discover-public")).not.toBeChecked();
  set("language-column", "21");
  fireEvent.keyDown(id("language-identifier"), { key: "Enter" });
  expect(calls("begin")).toHaveLength(0);
  expect(absent("job-review")).toBeNull();
  expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
  click("headers-source");
  expect(id("job-review")).toBeEnabled();
});

it("shows only the unopened name, pins the original fields and cancels by Escape or button", async () => {
  await ready();
  expect(id("discover-next")).toHaveTextContent("bridge.hpp");
  expect(id("discover-index")).not.toHaveTextContent("math.hpp");
  expect(id("discover-index")).not.toHaveTextContent("56022b74");
  expect(id("discover-members").children).toHaveLength(0);
  expect(id("discover-public")).toHaveFocus();
  for (const key of ["job-path", "job-recipe", "job-refresh", "discover-limit", "header-select", "headers-source"]) {
    expect(id(key)).toBeDisabled();
  }
  for (const modifier of [{ isComposing: true }, { keyCode: 229 }, { repeat: true }]) {
    fireEvent.keyDown(id("discover-public"), { key: "Escape", ...modifier });
    expect(calls("discard")).toHaveLength(0);
  }
  fireEvent.keyDown(id("discover-public"), { key: "Escape" });
  expect(await screen.findByTestId("fleet-discover-notice")).toHaveTextContent("discarded");
  expect(id("discover-public")).not.toBeChecked();
  expect(id("discover-public")).toHaveFocus();
  expect(id("job-path")).toBeEnabled();
  accept();
  await screen.findByTestId("fleet-discover-next");
  click("discover-discard");
  await screen.findByTestId("fleet-discover-notice");
  expect(calls("discard")).toHaveLength(2);
  expect(calls("read")).toHaveLength(0);
  expect(launched()).toHaveLength(0);
});

it("presents source and nested member evidence before the original per-file review and position-only history", async () => {
  await ready();
  accept();
  await waitFor(() => expect(id("discover-next")).toHaveTextContent("math.hpp"));
  expect(id("discover-next")).toHaveTextContent("#1 bridge.hpp");
  expect(id("discover-members")).toHaveTextContent("56022b74");
  expect(id("discover-index")).not.toHaveTextContent("24ddf2b4");
  expect(calls("read")).toHaveLength(1);
  accept();
  await screen.findByTestId("fleet-discover-complete");
  expect(id("discover-members").children).toHaveLength(2);
  expect(id("discover-members")).toHaveTextContent("24ddf2b4");
  expect(id("discover-index")).toHaveTextContent("181 bytes");
  expect(calls("finish")).toHaveLength(0);
  expect(absent("headers-review")).toBeNull();
  accept();
  await screen.findByTestId("fleet-headers-review");
  expect(id("headers-review-confirm")).toBeDisabled();
  expect(id("headers-share")).toBeDisabled();
  click("headers-ack");
  click("headers-next");
  click("headers-ack");
  expect(id("headers-review-confirm")).toBeDisabled();
  expect(launched()).toHaveLength(0);
  click("headers-share");
  click("headers-review-confirm");
  fireEvent.click(await screen.findByTestId("fleet-header-locations"));
  await screen.findByTestId("fleet-headers-snapshot");
  expect(launched()).toHaveLength(1);
  expect(launched()[0][1].request.command.set.command.reviewedHeaders).toHaveLength(2);
  expect(id("line-group")).toHaveValue("definition");
  expect(absent("line-code")).toBeNull();
  expect(id("job-history")).not.toHaveTextContent("bridge.hpp");
  click("job-stop");
  await waitFor(() => expect(absent("header-locations")).toBeNull());
  expect(absent("headers-snapshot")).toBeNull();
});

it("does not reuse the index or a complete member approval when execution is dismissed", async () => {
  await ready();
  await finish();
  click("headers-ack");
  click("headers-review-cancel");
  await waitFor(() => expect(id("discover-public")).toBeEnabled());
  expect(id("job-notice")).toHaveTextContent("dismissed");
  expect(id("discover-public")).not.toBeChecked();
  expect(absent("discover-index")).toBeNull();
  expect(launched()).toHaveLength(0);
  accept();
  await screen.findByTestId("fleet-discover-next");
  expect(calls("begin")).toHaveLength(2);
  expect(calls("finish")).toHaveLength(1);
  expect(id("discover-members").children).toHaveLength(0);
});

it("keeps the single-header decision and can show definition coordinates without a navigation grant", async () => {
  await ready(definition, "&header=1&headers=1&discover=1");
  expect(id("discover-next")).toHaveTextContent("math.hpp");
  accept();
  await screen.findByTestId("fleet-discover-complete");
  expect(id("discover-index")).toHaveTextContent("107 bytes");
  accept();
  const launch = await screen.findByTestId("confirm-dialog-confirm");
  expect(launched()).toHaveLength(0);
  fireEvent.click(launch);
  fireEvent.click(await screen.findByTestId("fleet-header-locations"));
  await screen.findByTestId("fleet-header-snapshot");
  expect(launched()).toHaveLength(1);
  expect(launched()[0][1].request.command.type).toBe("publicHeader");
  expect(absent("line")).toBeNull();
});

it("stops at the chosen cap and restores an editable source without a partial execution", async () => {
  await open();
  click("discover-select");
  set("discover-limit", "1");
  accept();
  await screen.findByTestId("fleet-discover-next");
  accept();
  expect(await screen.findByTestId("fleet-discover-notice")).toHaveTextContent("file limit");
  expect(absent("discover-index")).toBeNull();
  expect(id("job-path")).toBeEnabled();
  expect(calls("begin")[0].command.limit).toBe(1);
  expect(calls("finish")).toHaveLength(0);
  expect(launched()).toHaveLength(0);
  set("discover-limit", "8");
  accept();
  await screen.findByTestId("fleet-discover-next");
  expect(id("discover-members").children).toHaveLength(0);
});

it("stops waiting for a delayed reply and discards it without reviving old UI", async () => {
  await ready();
  let release!: () => void;
  const waiting = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementationOnce(async (...args: Parameters<typeof invokeOrchestration>) => {
    const response = await invokeOrchestration(...args);
    await waiting;
    return response;
  });
  accept();
  expect(id("discover-pending")).toBeVisible();
  click("discover-discard");
  expect(id("discover-notice")).toHaveTextContent("may have reached");
  await act(async () => { release(); await waiting; });
  await waitFor(() => expect(calls("discard")).toHaveLength(1));
  expect(absent("discover-next")).toBeNull();
  expect(id("discover-public")).not.toBeChecked();
  expect(launched()).toHaveLength(0);
});

it("does not revive an approval when the original subscription is restored in the same render", async () => {
  await ready();
  const subscriptionId = fleet.getState().subscriptionId;
  act(() => {
    fleet.setState({ subscriptionId: "swapped" });
    fleet.setState({ subscriptionId });
  });
  await waitFor(() => expect(absent("discover-index")).toBeNull());
  expect(absent("discover-public")).toBeNull();
  expect(absent("job-review")).toBeNull();
  expect(calls("discard")).toHaveLength(1);
  expect(launched()).toHaveLength(0);
  click("job-refresh");
  await waitFor(() => expect(id("job-tools")).toBeEnabled());
  click("job-tools");
  expect(await screen.findByTestId("fleet-job-recipe")).toHaveValue("");
});

it("withdraws a prepared execution when Vault starts locking", async () => {
  await ready();
  await finish();
  click("headers-ack");
  act(() => vault.setState({ transitionPending: true }));
  await waitFor(() => expect(absent("headers-review")).toBeNull());
  expect(launched()).toHaveLength(0);
  expect(absent("discover-index")).toBeNull();
});

it("never retransmits a read after losing a member receipt", async () => {
  await ready(references, flags + "&lostIndex=1");
  accept();
  await screen.findByTestId("fleet-discover-notice");
  expect(absent("discover-index")).toBeNull();
  expect(calls("read")).toHaveLength(1);
  expect(id("job-refresh")).toBeEnabled();
  expect(launched()).toHaveLength(0);
});

it("refuses a changed source at the execution boundary", async () => {
  await ready(references, flags + "&replacedIndex=1");
  accept();
  await waitFor(() => expect(id("discover-next")).toHaveTextContent("math.hpp"));
  accept();
  await screen.findByTestId("fleet-discover-complete");
  accept();
  await screen.findByTestId("fleet-discover-notice");
  expect(launched()).toHaveLength(0);
  expect(calls("finish")).toHaveLength(1);
  expect(absent("headers-review")).toBeNull();
});
