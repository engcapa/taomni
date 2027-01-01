import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { moduleActivationCommand, type ActivationTarget } from "../../../lib/orchestration/moduleActivation";
import { PLUGIN_REGISTRY_CHANGED } from "../../../lib/pluginRegistryEvents";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { invokePlugin } from "../../../stubs/commands/plugin";
import { saveStubVault, VAULT_STORAGE_KEY } from "../../../stubs/commands/vault";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const initialLocale = getLocale();
const initialUrl = window.location.href;
const initialVault = localStorage.getItem(VAULT_STORAGE_KEY);
const prefix = "fleet-module-";
const id = (s: string) => prefix + s;
const item = (s: string) => screen.getByTestId(id(s));
const click = (s: string) => fireEvent.click(item(s));
const absent = (s: string) => expect(screen.queryByTestId(id(s))).toBeNull();
const ready = (s: string) => waitFor(() => expect(item(s)).toBeEnabled());
const status = (text: string) => waitFor(() => expect(item("status")).toHaveTextContent(text));
const select = (value: string) => fireEvent.change(item("target"), { target: { value } });
const changed = (slug?: string) => act(() => {
  window.dispatchEvent(new CustomEvent(PLUGIN_REGISTRY_CHANGED, { detail: { slug } }));
});
const operations = (step?: string) => invoke.mock.calls.filter(([command, args]) => command === moduleActivationCommand
  && (!step || args.request.command.type === step)).map(([, args]) => args.request);
const bridge = (command: string, args: Record<string, unknown> = {}) => command.startsWith("plugin_")
  ? invokePlugin(command, args) : invokeOrchestration(command, args);

beforeEach(() => {
  setLocale("en");
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  saveStubVault({ state: "unlocked", entries: [] });
  invoke.mockReset().mockImplementation(bridge);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
  if (initialVault === null) localStorage.removeItem(VAULT_STORAGE_KEY);
  else localStorage.setItem(VAULT_STORAGE_KEY, initialVault);
  setLocale(initialLocale);
  window.history.replaceState({}, "", initialUrl);
});

async function open(mode = "") {
  window.history.replaceState({}, "", "/?fleetFixture=module-activation&activation=" + mode);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  await screen.findByTestId(id("toggle"));
  click("toggle");
  await ready("target");
}

async function check(module: ActivationTarget = "taoffice-image") {
  select(module);
  await ready("check");
  click("check");
  await ready("review");
}

async function preview(module: ActivationTarget = "taoffice-image") {
  await check(module);
  click("review");
  await screen.findByTestId(id("confirm"));
  expect(item("confirm")).not.toBeChecked();
  expect(item("enable")).toBeDisabled();
}

function submit() {
  click("confirm");
  expect(item("enable")).toBeEnabled();
  click("enable");
}

function pause(event: string) {
  let done!: () => void;
  const blocked = new Promise<void>((resolve) => { done = resolve; });
  invoke.mockImplementation(async (command: string, args: Record<string, unknown>) => {
    const value = await bridge(command, args);
    const input = args?.request as { command?: { type: string } } | undefined;
    if (command === moduleActivationCommand && input?.command?.type === event) await blocked;
    return value;
  });
  return async () => { await act(async () => { done(); await blocked; }); };
}

it("opens the owner panel in Fleet without scanning the registry or enabling anything", async () => {
  await open();
  expect(item("target")).toHaveFocus();
  expect(item("toggle")).toHaveAttribute("aria-expanded", "true");
  expect(item("example")).toHaveTextContent("Browser example");
  expect(item("scope")).toHaveTextContent("across windows and restarts");
  expect(item("target")).toHaveValue("");
  expect(item("check")).toBeDisabled();
  expect(item("review")).toBeDisabled();
  absent("enable");
  expect(operations()).toHaveLength(0);
  click("toggle");
  expect(item("toggle")).toHaveFocus();
  expect(item("toggle")).toHaveAttribute("aria-expanded", "false");
});

it("reviews one signed image renderer and discards its approval before switching targets", async () => {
  await open();
  await preview();
  expect(item("identity")).toHaveTextContent("taomni-plugin-taoffice-image");
  expect(item("digest")).toHaveTextContent("a".repeat(64));
  expect(item("permission")).toHaveTextContent("fs.readUserFile");
  expect(item("detail")).toHaveTextContent("image editor");
  expect(item("deadline")).toHaveTextContent("expires");
  expect(item("cancel")).toHaveFocus();
  expect(item("target")).toBeDisabled();
  click("confirm");
  expect(item("enable")).toBeEnabled();
  click("confirm");
  expect(item("enable")).toBeDisabled();
  click("cancel");
  await status("Review cancelled");
  absent("confirm");
  absent("digest");
  expect(item("check")).toHaveFocus();
  expect(operations("cancel")[0].binding).toEqual(operations("review")[0].binding);
  expect(operations("enable")).toHaveLength(0);
  await preview("taoffice-pdf");
  expect(item("digest")).toHaveTextContent("b".repeat(64));
  expect(item("detail")).toHaveTextContent("document versions and drafts");
  expect(operations("review")[1].binding.operation).not.toEqual(operations("review")[0].binding.operation);
});

it("requires one acknowledged PDF package and never uses old plugin lifecycle commands", async () => {
  await open();
  await preview("taoffice-pdf");
  submit();
  await status("Activation verified");
  expect(item("check")).toHaveFocus();
  expect(item("review")).toBeDisabled();
  absent("enable");
  absent("confirm");
  const enable = operations("enable")[0];
  expect(enable.binding).toEqual(operations("review")[0].binding);
  expect(enable.command.approval).toMatchObject({
    moduleId: "taomni-plugin-taoffice-pdf", version: "0.3.47", archiveSha256: "b".repeat(64),
    permission: "fs.readUserFile", confirmed: true,
  });
  expect(invoke.mock.calls.some(([name]) => ["plugin_set_enabled", "plugin_invoke", "plugin_install_archive"].includes(name))).toBe(false);
  click("check");
  await status("found this signed module enabled");
  expect(item("review")).toBeDisabled();
  expect(operations("enable")).toHaveLength(1);
  await check();
  expect(item("identity")).toHaveTextContent("taomni-plugin-taoffice-image");
});

it("rejects missing installations and keeps repeat checks read-only", async () => {
  await open("unavailable");
  select("taoffice-image");
  click("check");
  await status("No eligible signed installation");
  expect(item("check")).toBeEnabled();
  expect(item("review")).toBeDisabled();
  absent("digest");
  absent("confirm");
  expect(operations("review")).toHaveLength(0);
});

it("rejects a different signed archive between inspection and review", async () => {
  await open("changed");
  await check();
  click("review");
  await status("installation or review changed");
  absent("confirm");
  absent("digest");
  expect(operations("cancel")).toHaveLength(1);
  expect(operations("enable")).toHaveLength(0);
});

it("discards a review response that arrives during cancellation", async () => {
  await open("pending");
  await check();
  click("review");
  expect(item("review")).toHaveAttribute("aria-busy", "true");
  click("cancel");
  await status("Review cancelled");
  absent("confirm");
  expect(operations("enable")).toHaveLength(0);
});

it("reports unconfirmed cancellation without recovering an old consent", async () => {
  await open("cancel-lost");
  await preview();
  click("cancel");
  await status("Cancellation could not be confirmed");
  absent("confirm");
  expect(operations("enable")).toHaveLength(0);
  await preview();
});

it("does not infer success from an invalidation while the matching activation is in flight", async () => {
  await open();
  await preview();
  const resume = pause("enable");
  submit();
  changed("taoffice-image");
  expect(item("enable")).toBeDisabled();
  expect(item("cancel")).toBeDisabled();
  expect(item("toggle")).toBeDisabled();
  expect(item("enable")).toHaveAttribute("aria-busy", "true");
  click("enable");
  expect(operations("enable")).toHaveLength(1);
  expect(item("status")).toHaveTextContent("Enabling the reviewed module");
  await resume();
  await status("Activation verified");
});

it("reads the signed state after a lost acknowledgement without replaying enable", async () => {
  await open("lost");
  await preview();
  submit();
  await status("Activation could not be confirmed");
  expect(item("review")).toBeDisabled();
  absent("enable");
  click("check");
  await status("found this signed module enabled");
  expect(operations("enable")).toHaveLength(1);
  expect(operations("inspect")).toHaveLength(2);
});

it("treats an alien archive on readback as unknown even when activation was reported", async () => {
  await open("mismatch");
  await preview();
  submit();
  await status("Activation could not be confirmed");
  absent("digest");
  absent("enable");
  expect(operations("enable")).toHaveLength(1);
});

it("requires a new review and consent after a rejected attempt and a fresh disabled-state read", async () => {
  await open("blocked");
  await preview();
  submit();
  await status("Activation could not be confirmed");
  expect(item("review")).toBeDisabled();
  await preview();
  expect(operations("enable")).toHaveLength(1);
  expect(operations("review")).toHaveLength(2);
});

it("revokes on a target change or general invalidation and ignores unrelated modules", async () => {
  await open();
  await preview();
  changed("calculator");
  expect(item("confirm")).not.toBeChecked();
  changed("taoffice-image");
  await status("installation or review changed");
  absent("enable");
  await preview();
  changed();
  await status("installation or review changed");
  absent("enable");
  expect(operations("cancel")).toHaveLength(2);
});

it("only the focused review handles plain Escape, respecting IME and the original target", async () => {
  await open();
  await preview();
  const cancel = item("cancel");
  const outside = screen.getByTestId("fleet-settings-btn");
  outside.focus();
  fireEvent.keyDown(outside, { key: "Escape" });
  fireEvent.keyDown(cancel, { key: "Escape" });
  cancel.focus();
  for (const event of [{ keyCode: 229 }, { isComposing: true }, { ctrlKey: true }, { repeat: true }, { shiftKey: true },
    { altKey: true }, { metaKey: true }]) {
    fireEvent.keyDown(cancel, { key: "Escape", ...event });
  }
  expect(operations("cancel")).toHaveLength(0);
  expect(fireEvent.keyDown(cancel, { key: "Escape" })).toBe(false);
  await status("Review cancelled");
  expect(operations("cancel")).toHaveLength(1);
  expect(operations("enable")).toHaveLength(0);
  expect(item("check")).toHaveFocus();
});

it("retains focus outside the panel while an inspection completes", async () => {
  await open();
  const resume = pause("inspect");
  select("taoffice-pdf");
  click("check");
  const outside = screen.getByTestId("fleet-settings-btn");
  outside.focus();
  expect(outside).toHaveFocus();
  await resume();
  await ready("review");
  expect(outside).toHaveFocus();
  expect(operations("review")).toHaveLength(0);
});

it("does not send a confirmation once the original review expires", async () => {
  await open();
  await preview();
  const later = Date.now() + 60_001;
  vi.spyOn(Date, "now").mockReturnValue(later);
  submit();
  expect(item("status")).toHaveTextContent("review expired");
  expect(operations("enable")).toHaveLength(0);
  expect(operations("cancel")).toHaveLength(1);
});

it("rejects a late inspection after a synchronous Vault lock and unlock", async () => {
  await open();
  const resume = pause("inspect");
  select("taoffice-image");
  click("check");
  expect(item("check")).toHaveAttribute("aria-busy", "true");
  act(() => {
    vault.setState({ state: "locked" });
    vault.setState({ state: "unlocked" });
  });
  await resume();
  expect(item("toggle")).toHaveAttribute("aria-expanded", "false");
  absent("digest");
  expect(operations("enable")).toHaveLength(0);
});

it("leaves no grant when Fleet refresh replaces the owner subscription", async () => {
  await open();
  await preview();
  const old = fleet.getState().subscriptionId;
  await act(async () => { await fleet.getState().refresh(); });
  expect(fleet.getState().subscriptionId).not.toEqual(old);
  expect(item("toggle")).toHaveAttribute("aria-expanded", "false");
  expect(operations("cancel")).toHaveLength(1);
  expect(operations("enable")).toHaveLength(0);
});

it("hides controls outside the unlocked primary feed and without the dedicated capability", async () => {
  await open();
  await preview();
  click("confirm");
  const previous = operations("review")[0].binding;
  act(() => { vault.setState({ transitionPending: true, securityEpoch: vault.getState().securityEpoch + 1 }); });
  absent("toggle");
  expect(operations("cancel")).toHaveLength(1);
  expect(operations("cancel")[0].binding).toEqual(previous);
  act(() => { vault.setState({ transitionPending: false }); });
  await ready("toggle");
  expect(item("toggle")).toHaveAttribute("aria-expanded", "false");
  click("toggle");
  await ready("target");
  expect(item("target")).toHaveValue("");
  absent("confirm");
  absent("enable");
  expect(operations("enable")).toHaveLength(0);
  expect(operations("review")).toHaveLength(1);
  await preview();
  expect(operations("review")[1].binding.operation).not.toBe(previous.operation);
  expect(item("confirm")).not.toBeChecked();
  expect(item("enable")).toBeDisabled();
  act(() => { fleet.setState({ windowLabel: "detached" }); });
  absent("toggle");
  act(() => { fleet.setState({ windowLabel: "main", capabilities: ["plugin.calculatorRates"] }); });
  absent("toggle");
});

it("removes late results after the panel closes without issuing a second activation", async () => {
  await open();
  await preview();
  const resume = pause("enable");
  submit();
  act(() => { fleet.setState({ page: "usage" }); });
  await resume();
  absent("toggle");
  act(() => { fleet.setState({ page: "feed" }); });
  expect(item("toggle")).toHaveAttribute("aria-expanded", "false");
  expect(operations("enable")).toHaveLength(1);
  expect(operations("cancel")).toHaveLength(0);
});

it("uses translated labels for the selected package without replacing its owner", async () => {
  setLocale("zh-CN");
  await open();
  await preview("taoffice-pdf");
  expect(item("detail")).toHaveTextContent("文档版本和草稿");
  expect(item("status")).toHaveTextContent("勾选本次启用同意项");
  click("cancel");
  await status("已取消核对");
});

it("never reports a lifecycle success outside the explicit browser example", async () => {
  window.history.replaceState({}, "", "/");
  await expect(invokePlugin(moduleActivationCommand)).rejects.toThrow("requires the desktop app");
  await expect(invokePlugin("plugin_set_enabled")).rejects.toThrow("requires the desktop app");
});

it("keeps Visio unavailable on earlier registries and adds no fallback to the document editors", async () => {
  await open();
  expect(item("target").querySelector('option[value="taoffice-visio"]')).toBeNull();
  select("taoffice-visio");
  expect(item("target")).toHaveValue("");
  expect(item("check")).toBeDisabled();
  expect(operations()).toHaveLength(0);
});

it("checks the signed diagram renderer, keeps drafts and never offers Image disable", async () => {
  await open("normal&visioReview=1&imageReview=enabled");
  expect(item("target")).toHaveTextContent("TaOffice Visio 0.4.11");
  await preview("taoffice-visio");
  expect(item("identity")).toHaveTextContent("taomni-plugin-taoffice-visio");
  expect(item("digest")).toHaveTextContent("c".repeat(64));
  expect(item("detail")).toHaveTextContent("diagram editor");
  expect(item("detail")).toHaveTextContent("document versions and drafts");
  act(() => setLocale("zh-CN"));
  expect(item("detail")).toHaveTextContent("图表编辑器");
  act(() => setLocale("en"));
  click("cancel");
  await status("Review cancelled");
  const old = operations("cancel")[0].binding;
  await preview("taoffice-visio");
  expect(operations("review")[1].binding.operation).not.toBe(old.operation);
  submit();
  await status("Activation verified");
  expect(operations("enable")).toHaveLength(1);
  expect(operations("enable")[0].command.approval).toMatchObject({
    moduleId: "taomni-plugin-taoffice-visio", version: "0.4.11", archiveSha256: "c".repeat(64),
    permission: "fs.readUserFile", confirmed: true,
  });
  click("check");
  await status("found this signed module enabled");
  absent("disable-review");
  absent("disable");
  expect(operations("reviewDisable")).toHaveLength(0);
  expect(invoke.mock.calls.some(([name]) => ["plugin_set_enabled", "plugin_invoke", "plugin_install_archive"].includes(name))).toBe(false);
});

it("retires a Visio confirmation across a transient loss of its own capability", async () => {
  await open("normal&visioReview=1");
  expect(item("target")).toHaveTextContent("TaOffice Visio 0.4.11");
  await preview("taoffice-visio");
  click("confirm");
  const capabilities = fleet.getState().capabilities;
  const button = item("enable");
  act(() => {
    fleet.setState({ capabilities: capabilities.filter((cap) => cap !== "plugin.ownerVisioActivation") });
    fleet.setState({ capabilities });
    button.click();
  });
  expect(operations("enable")).toHaveLength(0);
  expect(operations("cancel")).toHaveLength(1);
  absent("confirm");
  click("toggle");
  expect(item("target")).toHaveValue("");
});

it.each([
  ["taoffice-word", "taoffice-ppt", "wordReview", "DOCX", "0.6.55", "d"],
  ["taoffice-ppt", "taoffice-word", "pptReview", "PPTX", "0.3.65", "e"],
] as const)("checks %s independently, without inheriting Image or another editor's rights",
  async (slug, other, flag, format, version, digest) => {
    await open("normal&imageReview=enabled&" + flag + "=1");
    expect(item("target").querySelector('option[value="' + other + '"]')).toBeNull();
    expect(item("target")).toHaveTextContent(version);
    await preview(slug);
    expect(item("detail")).toHaveTextContent(format);
    expect(item("detail")).toHaveTextContent("document versions and drafts");
    expect(item("identity")).toHaveTextContent("taomni-plugin-" + slug);
    expect(item("digest")).toHaveTextContent(digest.repeat(64));
    act(() => setLocale("zh-CN"));
    expect(item("detail")).toHaveTextContent("文档版本和草稿");
    act(() => setLocale("en"));
    submit();
    await status("Activation verified");
    expect(operations("enable")).toHaveLength(1);
    expect(operations("enable")[0].binding.module).toBe(slug);
    click("check");
    await status("found this signed module enabled");
    expect(screen.queryByTestId(id("disable-review"))).toBeNull();
  });
