import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { definition, references, rename, type LanguageAction } from "../../../lib/orchestration/languageJob";
import { localCapabilities } from "../../../lib/orchestration/localPlan";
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
const dialog = (key: string) => screen.findByTestId("confirm-dialog-" + key);
const calls = (type: string) => invoke.mock.calls
  .filter(([cmd, args]) => cmd === "orchestration_workspace_job" && args.request.command.pair?.command.type === type)
  .map(([, args]) => args.request.command.pair);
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

async function open(action: LanguageAction = definition, flags = "&header=1") {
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

function choose() {
  expect(id("header-select")).not.toBeChecked();
  expect(id("job-review")).toBeEnabled();
  click("header-select");
  expect(id("job-review")).toBeDisabled();
  set("header-name", "math.hpp");
  click("header-public");
  expect(id("job-review")).toBeEnabled();
}

async function approve() {
  click("job-review");
  const message = await dialog("message");
  expect(message).toHaveTextContent("src/example.cpp → /review/source.cpp");
  expect(message).toHaveTextContent("src/math.hpp → /review/math.hpp");
  expect(message).toHaveTextContent("Selected total on source line 2, column 21");
  expect(message).toHaveTextContent("File names and source text are withheld.");
  expect(await dialog("cancel")).toHaveFocus();
  fireEvent.click(await dialog("confirm"));
}

it("requires the main workspace capability and never enables paired input for rename or forged raw grants", async () => {
  const raw = ["run.plan", "lsp.publicHeader"];
  const settings = { maxConcurrentSlots: 2, activeSlots: 1, publicHeader: true, workspaceActions: [definition, references] };
  expect(localCapabilities(raw, "main", settings)).toContain("lsp.publicHeader");
  expect(localCapabilities(raw, "main", { ...settings, publicHeader: false })).not.toContain("lsp.publicHeader");
  expect(localCapabilities(raw, "other", settings)).not.toContain("lsp.publicHeader");
  expect(localCapabilities(raw, "main", { ...settings, workspaceActions: [rename] })).not.toContain("lsp.publicHeader");
  await open(rename);
  expect(absent("header-select")).toBeNull();
  expect(id("language-replacement")).toHaveValue("");
});

it("leaves an ordinary single-file approval unchanged and does not add header fields", async () => {
  await open(definition, "");
  expect(absent("header-select")).toBeNull();
  click("job-review");
  expect(await dialog("message")).toHaveTextContent("same-file ranges");
  expect(calls("inspect")).toHaveLength(0);
  fireEvent.click(await dialog("cancel"));
  await waitFor(() => expect(id("job-notice")).toHaveTextContent("No command was started"));
});

it("requires the original public decision after every path or position edit and resets it on Escape", async () => {
  await open();
  choose();
  set("language-column", "31");
  expect(id("header-public")).not.toBeChecked();
  set("header-name", "../math.hpp");
  expect(id("header-invalid")).toHaveTextContent("math.hpp");
  expect(id("job-review")).toBeDisabled();
  set("header-name", "math.hpp");
  set("language-line", "1");
  expect(id("header-public")).toBeDisabled();
  set("language-line", "2");
  set("language-column", "21");
  click("header-public");
  fireEvent.keyDown(id("header-public"), { key: "Enter" });
  fireEvent.compositionStart(id("header-name"));
  fireEvent.keyDown(id("header-name"), { key: "Enter" });
  fireEvent.keyDown(id("header-name"), { key: "Escape" });
  fireEvent.compositionEnd(id("header-name"));
  expect(id("header-name")).toHaveValue("math.hpp");
  expect(calls("inspect")).toHaveLength(0);
  fireEvent.keyDown(id("header-name"), { key: "Enter" });
  expect(await dialog("message")).toHaveTextContent("ACP · Gemini");
  fireEvent.keyDown(await dialog("cancel"), { key: "Escape" });
  await waitFor(() => expect(id("header-public")).not.toBeChecked());
  expect(calls("start")).toHaveLength(0);
  set("job-path", "example.cpp");
  expect(id("header-name")).toHaveValue("");
  expect(id("language-identifier")).toHaveValue("");
  fireEvent.keyDown(id("header-name"), { key: "Escape" });
  expect(id("header-select")).not.toBeChecked();
  expect(id("job-path")).toHaveValue("");
});

it("rechecks the exact two-file approval and displays a verified header definition without consuming it", async () => {
  await open();
  choose();
  await approve();
  await screen.findByTestId("fleet-header-locations");
  expect(calls("start")).toHaveLength(1);
  expect(calls("start")[0]).toEqual({
    subscriptionId: fleet.getState().subscriptionId,
    command: { type: "start", confirmed: true, publicSources: true,
      review: expect.any(String), manifestDigest: expect.stringMatching(/^[a-f0-9]{64}$/) },
  });
  expect(id("job-history")).toHaveTextContent("One source and one public header");
  expect(id("job-history")).not.toHaveTextContent("total");
  click("header-locations");
  const snapshot = await screen.findByTestId("fleet-header-snapshot");
  expect(snapshot).toHaveTextContent("Definition in header · line 2, columns 12–16");
  expect(snapshot).not.toHaveTextContent("Reported source references");
  expect(snapshot).not.toHaveTextContent("math.hpp");
  expect(calls("locations")).toHaveLength(1);
  expect(id("job-history")).toHaveTextContent("can collect these positions once");
  fireEvent.keyDown(id("header-locations"), { key: "Escape" });
  expect(absent("header-snapshot")).toBeNull();
  expect(id("header-locations")).toHaveFocus();
  click("job-stop");
  await waitFor(() => expect(id("job-history")).toHaveTextContent("Permission withdrawn"));
  expect(absent("header-locations")).toBeNull();
  expect(JSON.stringify(fleet.getState())).not.toContain("math.hpp");
});

it("shows separate source and header references in UTF-16 and hides the view during a Vault transition", async () => {
  await open(references);
  choose();
  await approve();
  fireEvent.click(await screen.findByTestId("fleet-header-locations"));
  const snapshot = await screen.findByTestId("fleet-header-snapshot");
  expect(snapshot).toHaveTextContent("Selected total on source line 2, column 21");
  expect(snapshot).toHaveTextContent("Reported source references");
  expect(snapshot).toHaveTextContent("line 2, columns 21–25");
  expect(snapshot).toHaveTextContent("line 2, columns 31–35");
  expect(snapshot).toHaveTextContent("Reported header references");
  act(() => setLocale("zh-CN"));
  expect(snapshot).toHaveTextContent("第 2 行第 12 至 16 列");
  act(() => vault.setState({ transitionPending: true }));
  expect(absent("header-snapshot")).toBeNull();
});

it("drops a stale subscriber and an untrusted manifest without launching a single-file fallback", async () => {
  await open(definition, "&header=1&headerStale=1");
  choose();
  click("job-review");
  expect(await screen.findByTestId("fleet-job-notice")).toHaveTextContent("Could not verify");
  expect(calls("start")).toHaveLength(0);
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  click("job-refresh");
  await waitFor(() => expect(id("job-tools")).toBeEnabled());
  click("job-tools");
  await screen.findByTestId("fleet-job-recipe");
  set("job-recipe", "cpp-definition");
  click("header-select");
  act(() => fleet.setState({ subscriptionId: "other" }));
  expect(id("job-review")).toBeDisabled();
  expect(calls("inspect")).toHaveLength(1);
});

it("reads history after a lost start response and withdraws without repeating consent", async () => {
  await open(definition, "&header=1&headerLost=1");
  choose();
  await approve();
  expect(await screen.findByTestId("fleet-job-notice")).toHaveTextContent("Refresh the history");
  click("job-refresh");
  await waitFor(() => expect(id("job-history")).toHaveTextContent("One source and one public header"));
  click("job-stop");
  await waitFor(() => expect(id("job-history")).toHaveTextContent("Permission withdrawn"));
  expect(calls("start")).toHaveLength(1);
});

it("rejects an extra field in a location response and clears a pending dialog when its task changes", async () => {
  await open(references, "&header=1&headerUnsafe=1");
  choose();
  await approve();
  fireEvent.click(await screen.findByTestId("fleet-header-locations"));
  await screen.findByText(/original locations could not be verified/);
  expect(absent("header-snapshot")).toBeNull();
  expect(screen.queryByText(/file:\/\/\//)).toBeNull();
  click("job-stop");
  await waitFor(() => expect(id("job-tools")).toBeEnabled());
  click("job-tools");
  await screen.findByTestId("fleet-job-recipe");
  set("job-recipe", "cpp-references");
  set("job-path", "src/example.cpp");
  set("language-line", "2");
  set("language-column", "21");
  set("language-identifier", "total");
  choose();
  click("job-review");
  await dialog("message");
  act(() => fleet.getState().selectTask("T-143"));
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(calls("start")).toHaveLength(1);
});
