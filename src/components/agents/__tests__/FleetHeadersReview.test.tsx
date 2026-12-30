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
const tree = (key: string) => screen.findByTestId("fleet-headers-" + key);
const calls = (type: string) => invoke.mock.calls
  .filter(([cmd, args]) => cmd === "orchestration_workspace_job" && args.request.command.set?.command.type === type)
  .map(([, args]) => args.request.command.set);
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

async function review() {
  click("job-review");
  const panel = await tree("review");
  expect(panel).toHaveTextContent("src/example.cpp → /review/source.cpp");
  expect(panel).toHaveTextContent("Selected total on source line 2, column 21");
  expect(panel).toHaveTextContent("Selection SHA-256");
  expect(panel).toHaveTextContent("The worker receives no file names or code.");
  expect(id("headers-review-cancel")).toHaveFocus();
  expect(id("headers-prev")).toBeDisabled();
  expect(id("headers-member")).toHaveTextContent("src/bridge.hpp → /review/bridge.hpp · 72 bytes");
  expect(id("headers-member")).toHaveTextContent("Included directly by the source");
  expect(id("headers-share")).toBeDisabled();
  expect(id("headers-review-confirm")).toBeDisabled();
}

async function approve() {
  await review();
  click("headers-ack");
  click("headers-next");
  expect(id("headers-member")).toHaveTextContent("src/math.hpp → /review/math.hpp · 46 bytes");
  expect(id("headers-member")).toHaveTextContent("Included by header 1 · src/bridge.hpp");
  expect(id("headers-ack")).toHaveFocus();
  expect(id("headers-ack")).not.toBeChecked();
  expect(id("headers-next")).toBeDisabled();
  expect(id("headers-share")).toBeDisabled();
  click("headers-ack");
  expect(id("headers-review-confirm")).toBeDisabled();
  click("headers-share");
  expect(id("headers-review-confirm")).toBeEnabled();
  click("headers-review-confirm");
}

it("requires a separate main capability and never offers multi-header access for rename or raw grants", async () => {
  const raw = ["run.plan", "lsp.publicHeaders"];
  const settings = { maxConcurrentSlots: 2, activeSlots: 1, publicHeaders: true, workspaceActions: [definition] };
  expect(localCapabilities(raw, "main", settings)).toContain("lsp.publicHeaders");
  expect(localCapabilities(raw, "main", settings)).not.toContain("lsp.publicHeader");
  expect(localCapabilities(raw, "main", { ...settings, publicHeaders: false })).not.toContain("lsp.publicHeaders");
  expect(localCapabilities(raw, "other", settings)).not.toContain("lsp.publicHeaders");
  expect(localCapabilities(raw, "main", { ...settings, workspaceActions: [rename] })).not.toContain("lsp.publicHeaders");
  await open(rename);
  expect(absent("headers-select")).toBeNull();
  expect(id("language-replacement")).toHaveValue("");
});

it("keeps previous grants independent and resets public consent after any edit, cancellation or IME changes", async () => {
  await open(definition, "&header=1&headers=1");
  expect(id("headers-source")).toBeChecked();
  click("header-select");
  expect(id("header-select")).toBeChecked();
  expect(id("header-name")).toHaveValue("");
  expect(absent("headers-names")).toBeNull();
  click("headers-source");
  choose();
  expect(absent("header-name")).toBeNull();
  set("language-column", "31");
  expect(id("headers-public")).not.toBeChecked();
  set("language-column", "21");
  for (const bad of ["bridge.hpp", names + "\nMATH.hpp", names + "\n../math.h"]) {
    set("headers-names", bad);
    expect(id("headers-invalid")).toHaveTextContent("distinct");
    expect(id("headers-public")).toBeDisabled();
  }
  set("headers-names", names);
  click("headers-public");
  fireEvent.keyDown(id("headers-public"), { key: "Enter" });
  fireEvent.keyDown(id("headers-names"), { key: "Enter" });
  fireEvent.compositionStart(id("headers-names"));
  fireEvent.keyDown(id("headers-names"), { key: "Enter", ctrlKey: true });
  fireEvent.keyDown(id("headers-names"), { key: "Escape" });
  fireEvent.compositionEnd(id("headers-names"));
  expect(id("headers-names")).toHaveValue(names);
  expect(calls("inspect")).toHaveLength(0);
  fireEvent.keyDown(id("headers-names"), { key: "Enter", ctrlKey: true });
  expect(await tree("review")).toHaveTextContent("ACP · Gemini");
  fireEvent.keyDown(id("headers-review-cancel"), { key: "Escape" });
  expect(await screen.findByTestId("fleet-job-notice")).toHaveTextContent("No command was started");
  await waitFor(() => expect(id("headers-public")).toHaveFocus());
  expect(id("headers-public")).not.toBeChecked();
  set("job-path", "src/other.cpp");
  expect(id("headers-names")).toHaveValue("");
  fireEvent.keyDown(id("headers-names"), { key: "Escape" });
  expect(id("headers-select")).not.toBeChecked();
  expect(id("job-path")).toHaveValue("");
  expect(calls("start")).toHaveLength(0);
});

it("revokes the final sharing choice if an individual check changes and closes on subscription turnover", async () => {
  await open();
  choose();
  await review();
  click("headers-next");
  click("headers-ack");
  click("headers-prev");
  expect(id("headers-share")).toBeDisabled();
  click("headers-ack");
  click("headers-share");
  expect(id("headers-review-confirm")).toBeEnabled();
  click("headers-ack");
  expect(id("headers-share")).not.toBeChecked();
  expect(id("headers-review-confirm")).toBeDisabled();
  act(() => fleet.setState({ subscriptionId: "other" }));
  await waitFor(() => expect(absent("headers-review")).toBeNull());
  expect(id("job-review")).toBeDisabled();
  expect(calls("start")).toHaveLength(0);
  expect(invoke.mock.calls.some(([cmd, payload]) => cmd === "orchestration_workspace_job"
    && payload.request.command.type === "dismiss")).toBe(true);
});

it("sends just the checked member proofs and shows the definition by ordinal without spending the worker claim", async () => {
  await open();
  choose();
  await approve();
  await screen.findByTestId("fleet-header-locations");
  expect(calls("start")).toEqual([{ subscriptionId: fleet.getState().subscriptionId, command: {
    type: "start", review: expect.any(String), manifestDigest: expect.stringMatching(/^[a-f0-9]{64}$/),
    confirmed: true, publicSources: true, reviewedHeaders: [
      { ordinal: 1, parent: 0, bytes: 72, sha256: expect.stringMatching(/^56022b74[a-f0-9]{56}$/) },
      { ordinal: 2, parent: 1, bytes: 46, sha256: expect.stringMatching(/^24ddf2b4[a-f0-9]{56}$/) },
    ],
  } }]);
  expect(id("job-history")).toHaveTextContent("One source and multiple public headers");
  expect(id("job-history")).not.toHaveTextContent("total");
  expect(absent("headers-snapshot")).toBeNull();
  click("header-locations");
  const view = await tree("snapshot");
  expect(view).toHaveTextContent("Definition in header 2 · line 2, columns 12–16");
  expect(view).not.toHaveTextContent("Reported source references");
  expect(view).not.toHaveTextContent("math.hpp");
  expect(view).not.toHaveTextContent("bridge.hpp");
  expect(view).toHaveTextContent("Header 2 SHA-256 24ddf2b4");
  expect(calls("locations")).toHaveLength(1);
  expect(id("job-history")).toHaveTextContent("can collect these positions once");
  fireEvent.keyDown(id("header-locations"), { key: "Escape" });
  expect(id("header-locations")).toHaveFocus();
  expect(absent("headers-snapshot")).toBeNull();
  click("job-stop");
  await waitFor(() => expect(id("job-history")).toHaveTextContent("Permission withdrawn"));
  expect(absent("header-locations")).toBeNull();
  expect(JSON.stringify(fleet.getState())).not.toContain("bridge.hpp");
});

it("separates references and an empty report per header and clears the snapshot on Vault transition", async () => {
  await open(references);
  choose();
  await approve();
  fireEvent.click(await screen.findByTestId("fleet-header-locations"));
  const view = await tree("snapshot");
  expect(view).toHaveTextContent("Reported source references");
  expect(view).toHaveTextContent("line 2, columns 31–35");
  expect(view).toHaveTextContent("Reported references in header 1");
  expect(view).toHaveTextContent("line 3, columns 29–33");
  expect(view).toHaveTextContent("Reported references in header 2");
  expect(view).toHaveTextContent("No locations were reported for this file");
  act(() => setLocale("zh-CN"));
  expect(view).toHaveTextContent("定义位于第 2 份头文件");
  expect(view).toHaveTextContent("第 3 行第 29 至 33 列");
  act(() => vault.setState({ transitionPending: true }));
  expect(absent("headers-snapshot")).toBeNull();
});

it("never launches after a changed group preview or falls back to the old pair or single-file route", async () => {
  await open(definition, "&headers=1&headersStale=1");
  choose();
  click("job-review");
  expect(await screen.findByTestId("fleet-job-notice")).toHaveTextContent("Could not verify");
  expect(absent("headers-review")).toBeNull();
  expect(calls("start")).toHaveLength(0);
  expect(calls("inspect")).toHaveLength(1);
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
});

it("reconciles an unknown start from history without reissuing the previous consent", async () => {
  await open(definition, "&headers=1&headersLost=1");
  choose();
  await approve();
  expect(await screen.findByTestId("fleet-job-notice")).toHaveTextContent("Refresh the history");
  click("job-refresh");
  await waitFor(() => expect(id("job-history")).toHaveTextContent("One source and multiple public headers"));
  click("job-stop");
  await waitFor(() => expect(id("job-history")).toHaveTextContent("Permission withdrawn"));
  expect(calls("start")).toHaveLength(1);
});

it("does not render an unexpected result field or any leaked URI", async () => {
  await open(references, "&headers=1&headersUnsafe=1");
  choose();
  await approve();
  fireEvent.click(await screen.findByTestId("fleet-header-locations"));
  await screen.findByText(/original locations could not be verified/);
  expect(absent("headers-snapshot")).toBeNull();
  expect(screen.queryByText(/file:\/\/\//)).toBeNull();
});

it("matches the returned file order against the original full approval during the active operation", async () => {
  await open(definition, "&headers=1&headersSwapped=1");
  choose();
  await approve();
  fireEvent.click(await screen.findByTestId("fleet-header-locations"));
  await screen.findByText(/original locations could not be verified/);
  expect(absent("headers-snapshot")).toBeNull();
});

it("dismisses the whole pending review on a change of active task", async () => {
  await open(references);
  choose();
  await review();
  click("headers-ack");
  act(() => fleet.getState().selectTask("T-143"));
  expect(absent("headers-review")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it("preserves the original single-header controls and receipt on installations with both capabilities", async () => {
  await open(definition, "&header=1&headers=1");
  expect(id("header-select")).toHaveAttribute("type", "radio");
  click("header-select");
  set("header-name", "math.hpp");
  click("header-public");
  fireEvent.keyDown(id("header-name"), { key: "Enter" });
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("src/math.hpp → /review/math.hpp");
  fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
  fireEvent.click(await screen.findByTestId("fleet-header-locations"));
  expect(await screen.findByTestId("fleet-header-snapshot")).toHaveTextContent("Definition in header · line 2");
  expect(id("job-history")).toHaveTextContent("One source and one public header");
  expect(calls("start")).toHaveLength(0);
  expect(absent("headers-snapshot")).toBeNull();
});
