import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { OrchestrationSubscriptionSnapshot } from "../../../lib/orchestration/ipc";
import { moduleActivationCommand } from "../../../lib/orchestration/moduleActivation";
import { PLUGIN_REGISTRY_CHANGED } from "../../../lib/pluginRegistryEvents";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { invokePlugin } from "../../../stubs/commands/plugin";
import { saveStubVault, VAULT_STORAGE_KEY } from "../../../stubs/commands/vault";
import { FleetModuleActivation } from "../FleetModuleActivation";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const initialLocale = getLocale();
const initialUrl = window.location.href;
const initialVault = localStorage.getItem(VAULT_STORAGE_KEY);
const item = (s: string) => screen.getByTestId("fleet-module-" + s);
const absent = (s: string) => expect(screen.queryByTestId("fleet-module-" + s)).toBeNull();
const select = (value: string) => fireEvent.change(item("target"), { target: { value } });
const click = async (s: string) => { await act(async () => { fireEvent.click(item(s)); }); };
const calls = (kind: string) => invoke.mock.calls.filter(([name, args]) =>
  name === moduleActivationCommand && args.request.command.type === kind).map(([, args]) => args.request);

beforeEach(() => {
  setLocale("en");
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  saveStubVault({ state: "unlocked", entries: [] });
  invoke.mockReset().mockImplementation(invokePlugin);
});
afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
  if (initialVault === null) localStorage.removeItem(VAULT_STORAGE_KEY);
  else localStorage.setItem(VAULT_STORAGE_KEY, initialVault);
  setLocale(initialLocale);
  window.history.replaceState({}, "", initialUrl);
  expect(invoke.mock.calls.every(([name]) => name === moduleActivationCommand)).toBe(true);
});

async function open(query = "wordDisable=normal") {
  window.history.replaceState({}, "", "/?fleetFixture=module-activation&wordReview=1&pptReview=1&visioReview=1&" + query);
  const snapshot = await invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
  fleet.setState({ connected: true, loading: false, windowLabel: snapshot.windowLabel, generation: snapshot.generation,
    subscriptionId: snapshot.subscriptionId, capabilities: snapshot.capabilities });
  render(<FleetModuleActivation />);
  await click("toggle");
}

async function examine(slug = "taoffice-word") {
  select(slug);
  expect(item("disable-review")).toBeDisabled();
  await click("check");
  expect(item("review")).toBeDisabled();
  expect(item("disable-review")).toBeEnabled();
  expect(item("disable-review")).toHaveFocus();
  await click("disable-review");
}

async function agree() {
  expect(item("disable-session")).not.toBeChecked();
  expect(item("disable-data")).not.toBeChecked();
  expect(item("disable")).toBeDisabled();
  await click("disable-session");
  expect(item("disable")).toBeDisabled();
  await click("disable-data");
  expect(item("disable")).toBeEnabled();
}

it.each([
  ["word", "TaOffice Word", "0.6.55", "d"],
  ["ppt", "TaOffice PowerPoint", "0.3.65", "e"],
  ["visio", "TaOffice Visio", "0.4.11", "c"],
] as const)("deactivates only the separately reviewed %s original and preserves drafts", async (kind, name, version, digest) => {
  const slug = "taoffice-" + kind;
  await open(kind + "Disable=normal&imageReview=normal");
  await examine(slug);
  expect(item("cancel")).toHaveFocus();
  expect(item("identity")).toHaveTextContent("taomni-plugin-" + slug);
  expect(item("identity")).toHaveTextContent(version);
  expect(item("digest")).toHaveTextContent(digest.repeat(64));
  expect(item("permission")).toHaveTextContent("fs.readUserFile");
  expect(item("detail")).toHaveTextContent("document versions and drafts");
  expect(item("disable-scope")).toHaveTextContent("--exclusive-module-review");
  expect(item("disable-scope")).toHaveTextContent(name);
  expect(item("disable-scope")).not.toHaveTextContent("Image");
  absent("confirm");
  absent("enable");
  await agree();
  act(() => setLocale("zh-CN"));
  expect(item("detail")).toHaveTextContent("文档版本和草稿");
  expect(item("disable-session")).toHaveAccessibleName(new RegExp(name));
  act(() => setLocale("en"));
  await click("disable");
  expect(item("status")).toHaveTextContent("Deactivation verified");
  expect(calls("disableEditor")).toHaveLength(1);
  expect(calls("disableEditor")[0]).toMatchObject({
    binding: calls("reviewDisableEditor")[0].binding,
    command: { approval: { exclusiveSession: true, preserveData: true, evidence: {
      moduleId: "taomni-plugin-" + slug, version, archiveSha256: digest.repeat(64),
      permission: "fs.readUserFile", confirmed: true,
    } } },
  });
  expect(calls("disable")).toHaveLength(0);
  expect(calls("enable")).toHaveLength(0);
  await click("check");
  expect(item("review")).toBeEnabled();
  expect(item("disable-review")).toBeDisabled();
  select("taoffice-image");
  await click("check");
  expect(item("disable-review")).toBeEnabled();
});

it("leaves signed activation and Image review distinct on older or partial subscriptions", async () => {
  await open("imageReview=normal&activation=enabled");
  for (const slug of ["taoffice-pdf", "taoffice-word", "taoffice-ppt", "taoffice-visio"]) {
    select(slug);
    await click("check");
    expect(item("status")).toHaveTextContent("found this signed module enabled");
    absent("disable-review");
  }
  expect(calls("reviewDisableEditor")).toHaveLength(0);
});

it("cannot transfer Word review into another editor and resets both consents on Escape", async () => {
  await open();
  select("taoffice-ppt");
  absent("disable-review");
  select("taoffice-visio");
  absent("disable-review");
  await examine();
  await agree();
  fireEvent.keyDown(item("cancel"), { key: "Escape", shiftKey: true });
  expect(calls("cancelDisableEditor")).toHaveLength(0);
  await act(async () => { fireEvent.keyDown(item("cancel"), { key: "Escape" }); });
  expect(item("status")).toHaveTextContent("Deactivation review cancelled");
  expect(calls("cancelDisableEditor")[0].binding).toEqual(calls("reviewDisableEditor")[0].binding);
  await examine();
  expect(calls("reviewDisableEditor")[0].binding.operation).not.toEqual(calls("reviewDisableEditor")[1].binding.operation);
  expect(item("disable-session")).not.toBeChecked();
  expect(item("disable-data")).not.toBeChecked();
  expect(calls("cancelDisable")).toHaveLength(0);
});

it.each(["exclusiveRequired", "alreadyUsed", "busy", "changed"])("withholds the editor when the result is %s", async (mode) => {
  await open("wordDisable=" + mode);
  await examine();
  expect(item("status")).toHaveAttribute("data-outcome", mode);
  expect(item("status")).not.toHaveTextContent("Image");
  absent("disable");
  absent("disable-session");
  expect(calls("disableEditor")).toHaveLength(0);
});

it.each(["lost", "mismatch", "blocked"])("requires a fresh check after %s editor publication", async (mode) => {
  await open("pptDisable=" + mode);
  await examine("taoffice-ppt");
  await agree();
  await click("disable");
  expect(item("status")).toHaveAttribute("data-outcome", "disableUnconfirmed");
  expect(item("status")).not.toHaveTextContent("Image");
  absent("disable");
  expect(calls("disableEditor")).toHaveLength(1);
  await click("check");
  expect(item("status")).toHaveAttribute("data-outcome", mode === "blocked" ? "enabled" : "disabled");
});

it.each(["vault", "active", "review", "window", "subscription", "registry"])(
  "retires temporary consent even if %s recovers before repaint", async (reason) => {
    await open();
    await examine();
    await agree();
    const submit = item("disable");
    const state = fleet.getState();
    await act(async () => {
      if (reason === "vault") {
        vault.setState({ transitionPending: true });
        vault.setState({ transitionPending: false });
      } else if (reason === "registry") {
        window.dispatchEvent(new CustomEvent(PLUGIN_REGISTRY_CHANGED, { detail: { slug: "taoffice-word" } }));
      } else {
        const drop = reason === "active" ? "plugin.ownerWordActivation" : "plugin.ownerWordReview";
        if (reason === "window") fleet.setState({ windowLabel: "detached" });
        else if (reason === "subscription") fleet.setState({ subscriptionId: "other" });
        else fleet.setState({ capabilities: state.capabilities.filter((value) => value !== drop) });
        fleet.setState(state, true);
      }
      submit.click();
    });
    absent("disable");
    expect(calls("cancelDisableEditor")).toHaveLength(1);
    expect(calls("disableEditor")).toHaveLength(0);
  },
);

it("requires a separately approved PDF review and preserves encrypted drafts in both languages", async () => {
  await open("pdfDisable=normal&imageReview=normal&wordDisable=normal");
  await examine("taoffice-pdf");
  expect(item("disable-scope")).toHaveTextContent("TaOffice PDF");
  expect(item("detail")).toHaveTextContent("encrypted drafts");
  expect(item("identity")).toHaveTextContent("0.3.47");
  await agree();
  await act(async () => { fireEvent.keyDown(item("cancel"), { key: "Escape" }); });
  expect(calls("cancelDisablePdf")[0].binding).toEqual(calls("reviewDisablePdf")[0].binding);
  expect(calls("disablePdf")).toHaveLength(0);
  await examine("taoffice-pdf");
  const binding = calls("reviewDisablePdf")[1].binding;
  expect(binding.operation).not.toEqual(calls("reviewDisablePdf")[0].binding.operation);
  act(() => setLocale("zh-CN"));
  expect(item("detail")).toHaveTextContent("加密草稿");
  expect(item("disable-session")).toHaveAccessibleName(/TaOffice PDF/);
  await agree();
  await click("disable");
  expect(calls("disablePdf")).toHaveLength(1);
  expect(calls("disablePdf")[0]).toMatchObject({ binding, command: { approval: {
    preserveData: true, exclusiveSession: true, evidence: {
      confirmed: true, version: "0.3.47", moduleId: "taomni-plugin-taoffice-pdf",
      permission: "fs.readUserFile", archiveSha256: "b".repeat(64),
    },
  } } });
  for (const kind of ["disable", "disableEditor", "enable", "cancelDisableEditor"]) expect(calls(kind)).toEqual([]);
  act(() => setLocale("en"));
  expect(item("status")).toHaveTextContent("Deactivation verified");
  await click("check");
  expect(item("review")).toBeEnabled();
  expect(item("disable-review")).toBeDisabled();
  select("taoffice-word");
  await click("check");
  expect(item("disable-review")).toBeEnabled();
});

it.each(["exclusiveRequired", "alreadyUsed", "busy"])("refuses PDF approval for %s", async (reason) => {
  await open("pdfDisable=" + reason);
  await examine("taoffice-pdf");
  expect(calls("reviewDisablePdf")).toHaveLength(1);
  expect(calls("disablePdf")).toHaveLength(0);
  absent("disable");
  absent("disable-session");
  absent("disable-data");
});

it("drops both PDF decisions when only its review capability is withdrawn", async () => {
  await open("pdfDisable=normal&wordDisable=normal");
  await examine("taoffice-pdf");
  await agree();
  const stale = item("disable");
  act(() => fleet.setState((s) => ({ capabilities: s.capabilities.filter((v) => v !== "plugin.ownerPdfReview") })));
  fireEvent.click(stale);
  absent("disable");
  absent("disable-data");
  expect(calls("disablePdf")).toHaveLength(0);
  expect(calls("disableEditor")).toHaveLength(0);
});
