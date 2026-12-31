import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { imageReviewCapability, moduleActivationCapability, moduleActivationCommand } from "../../../lib/orchestration/moduleActivation";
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

async function open(example = "normal") {
  const query = example === "legacy" ? "activation=enabled" : "imageReview=" + example;
  window.history.replaceState({}, "", "/?fleetFixture=module-activation&" + query);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  await screen.findByTestId(id("toggle"));
  click("toggle");
  await ready("target");
}

async function inspect() {
  select("taoffice-image");
  await ready("check");
  click("check");
  await ready("disable-review");
}

async function preview() {
  await inspect();
  click("disable-review");
  await screen.findByTestId(id("disable-session"));
  expect(item("disable-session")).not.toBeChecked();
  expect(item("disable-data")).not.toBeChecked();
  expect(item("disable")).toBeDisabled();
  absent("enable");
  absent("confirm");
}

function agree() {
  click("disable-session");
  click("disable-data");
  expect(item("disable")).toBeEnabled();
}

function closeReview() {
  absent("disable-data");
  absent("disable-session");
  absent("disable");
  absent("enable");
  absent("cancel");
  expect(operations("enable")).toHaveLength(0);
}

it("requires an explicit signed Image inspection before offering the separate review", async () => {
  await open();
  expect(item("target")).toHaveFocus();
  expect(item("scope")).toHaveTextContent("unused Image");
  expect(item("example")).toHaveTextContent("Browser example");
  absent("disable-review");
  select("taoffice-image");
  expect(item("disable-review")).toBeDisabled();
  expect(item("disable-scope")).toHaveTextContent("--exclusive-module-review");
  expect(operations()).toHaveLength(0);
  click("check");
  await ready("disable-review");
  await status("found this signed module enabled");
  expect(item("review")).toBeDisabled();
  expect(item("disable-review")).toHaveFocus();
  expect(operations("reviewDisable")).toHaveLength(0);
  closeReview();
});

it("keeps an earlier server and PDF activation free of any new disable surface", async () => {
  await open("legacy");
  select("taoffice-image");
  click("check");
  await status("found this signed module enabled");
  absent("disable-review");
  absent("disable-scope");
  expect(operations("reviewDisable")).toHaveLength(0);
  expect(item("review")).toBeDisabled();
});

it("keeps PDF and existing activation separate even when the Image contract is available", async () => {
  await open();
  select("taoffice-pdf");
  click("check");
  await ready("review");
  click("review");
  await ready("confirm");
  absent("disable-review");
  absent("disable-session");
  absent("disable-data");
  click("confirm");
  expect(item("enable")).toBeEnabled();
  click("cancel");
  await status("Review cancelled");
  await preview();
  expect(operations("cancel")).toHaveLength(1);
  expect(operations("cancelDisable")).toHaveLength(0);
  expect(operations("disable")).toHaveLength(0);
});

it("records two independent choices after checking the digest and permission for Image", async () => {
  await open();
  await preview();
  expect(item("cancel")).toHaveFocus();
  expect(item("identity")).toHaveTextContent("taomni-plugin-taoffice-image · Version 0.2.4");
  expect(item("digest")).toHaveTextContent("a".repeat(64));
  expect(item("permission")).toHaveTextContent("fs.readUserFile");
  expect(item("detail")).toHaveTextContent("installed version and saved data");
  expect(item("deadline")).toHaveTextContent("expires");
  for (const key of ["target", "review", "check", "disable-review"]) expect(item(key)).toBeDisabled();
  click("disable-session");
  expect(item("disable")).toBeDisabled();
  click("disable-data");
  expect(item("disable")).toBeEnabled();
  click("disable-session");
  expect(item("disable")).toBeDisabled();
  click("disable-session");
  click("disable-data");
  expect(item("disable")).toBeDisabled();
  click("disable-data");
  click("disable");
  await status("Deactivation verified");
  expect(item("check")).toHaveFocus();
  expect(item("review")).toBeDisabled();
  expect(item("disable-review")).toBeDisabled();
  closeReview();
  const approved = operations("disable");
  expect(approved).toHaveLength(1);
  expect(approved[0].binding).toEqual(operations("reviewDisable")[0].binding);
  expect(approved[0].binding.operation).not.toBe(operations("inspect")[0].binding.operation);
  expect(approved[0].command.approval).toEqual({
    evidence: {
      moduleId: "taomni-plugin-taoffice-image", version: "0.2.4", permission: "fs.readUserFile",
      archiveSha256: "a".repeat(64), confirmed: true, confirmation: expect.any(String),
    },
    exclusiveSession: true, preserveData: true,
  });
  expect(invoke.mock.calls.some(([name]) => ["plugin_set_enabled", "plugin_invoke", "plugin_install_archive"].includes(name))).toBe(false);
  click("check");
  await status("signed module is disabled");
  expect(item("disable-review")).toBeDisabled();
  expect(item("review")).toHaveFocus();
  click("review");
  await ready("confirm");
  expect(item("confirm")).not.toBeChecked();
  expect(item("enable")).toBeDisabled();
  absent("disable-data");
  expect(operations("review")[0].binding.operation).not.toBe(approved[0].binding.operation);
});

it("explains how an ordinary desktop can restart without escalating in place", async () => {
  await open("exclusiveRequired");
  await inspect();
  click("disable-review");
  await status("Exclusive startup is required");
  expect(item("disable-scope")).toHaveTextContent("--exclusive-module-review as its only argument");
  expect(item("check")).toHaveFocus();
  expect(item("disable-review")).toBeDisabled();
  closeReview();
  expect(operations("disable")).toHaveLength(0);
});

it("does not invite a user to close a live tab and bypass the sticky used marker", async () => {
  await open("alreadyUsed");
  await inspect();
  click("disable-review");
  await status("Closing a tab cannot reset this check");
  expect(item("check")).toHaveFocus();
  closeReview();
  expect(operations("disable")).toHaveLength(0);
});

it("returns a busy lease to fresh inspection without attempting to stop or evict anything", async () => {
  await open("busy");
  await inspect();
  click("disable-review");
  await status("Finish other module operations");
  closeReview();
  expect(item("check")).toHaveFocus();
  expect(operations("disable")).toHaveLength(0);
});

it("rejects a signed package swap and cancels only the original Image review", async () => {
  await open("changed");
  await inspect();
  click("disable-review");
  await status("installation or review changed");
  closeReview();
  absent("digest");
  expect(operations("cancelDisable")[0].binding).toEqual(operations("reviewDisable")[0].binding);
  expect(operations("cancel")).toHaveLength(0);
});

it("never offers an activation from an opposite state learned during a disable check", async () => {
  await open("disabled");
  await inspect();
  click("disable-review");
  await status("installation or review changed");
  expect(item("review")).toBeDisabled();
  expect(item("disable-review")).toBeDisabled();
  closeReview();
  expect(operations("disable")).toHaveLength(0);
});

it("withdraws a still-checking request before a delayed matching response arrives", async () => {
  await open("pending");
  await inspect();
  click("disable-review");
  expect(item("disable-review")).toHaveAttribute("aria-busy", "true");
  expect(item("review")).toBeDisabled();
  click("cancel");
  await status("Deactivation review cancelled");
  expect(item("check")).toHaveFocus();
  closeReview();
  expect(operations("cancelDisable")).toHaveLength(1);
  expect(operations("disable")).toHaveLength(0);
});

it("uses the focused plain Escape only and never transfers agreement to a replacement review", async () => {
  await open();
  await preview();
  agree();
  const cancel = item("cancel");
  const outside = screen.getByTestId("fleet-settings-btn");
  outside.focus();
  fireEvent.keyDown(cancel, { key: "Escape" });
  cancel.focus();
  for (const options of [{ isComposing: true }, { keyCode: 229 }, { metaKey: true },
    { ctrlKey: true }, { altKey: true }, { shiftKey: true }, { repeat: true }]) {
    fireEvent.keyDown(cancel, { key: "Escape", ...options });
  }
  expect(operations("cancelDisable")).toHaveLength(0);
  expect(fireEvent.keyDown(cancel, { key: "Escape" })).toBe(false);
  await status("Deactivation review cancelled");
  closeReview();
  await preview();
  const reviews = operations("reviewDisable");
  expect(reviews).toHaveLength(2);
  expect(reviews[0].binding.operation).not.toBe(reviews[1].binding.operation);
  expect(operations("cancelDisable")[0].binding).toEqual(reviews[0].binding);
  expect(operations("disable")).toHaveLength(0);
});

it("does not infer a write or recover a stale checkbox after a lost cancellation", async () => {
  await open("cancel-lost");
  await preview();
  agree();
  click("cancel");
  await status("No deactivation approval was sent");
  closeReview();
  await preview();
  expect(operations("disable")).toHaveLength(0);
});

it("discards an expired Image review while keeping both confirmations out of the IPC", async () => {
  await open();
  await preview();
  agree();
  vi.spyOn(Date, "now").mockReturnValue(Date.now() + 60_001);
  click("disable");
  await status("review expired");
  closeReview();
  expect(operations("cancelDisable")).toHaveLength(1);
  expect(operations("disable")).toHaveLength(0);
});

it("cancels an Image or general registry change while preserving unrelated module decisions", async () => {
  await open();
  await preview();
  agree();
  changed("taoffice-pdf");
  expect(item("disable")).toBeEnabled();
  changed("taoffice-image");
  await status("installation or review changed");
  closeReview();
  await preview();
  changed();
  await status("installation or review changed");
  expect(operations("cancelDisable")).toHaveLength(2);
  expect(operations("disable")).toHaveLength(0);
});

it("discards an outstanding signed review on a lock and unlock within a single update", async () => {
  await open();
  await inspect();
  const resume = pause("reviewDisable");
  click("disable-review");
  act(() => {
    vault.setState({ state: "locked" });
    vault.setState({ state: "unlocked" });
  });
  await resume();
  expect(item("toggle")).toHaveAttribute("aria-expanded", "false");
  closeReview();
  expect(operations("disable")).toHaveLength(0);
  expect(operations("cancelDisable")).toHaveLength(1);
});

it("drops reviews when a new subscription, security epoch or primary window replaces the owner", async () => {
  await open();
  await preview();
  const original = operations("reviewDisable")[0].binding;
  await act(async () => { await fleet.getState().refresh(); });
  expect(fleet.getState().subscriptionId).not.toBe(original.subscriptionId);
  expect(operations("cancelDisable")[0].binding).toEqual(original);
  expect(item("toggle")).toHaveAttribute("aria-expanded", "false");
  click("toggle");
  await preview();
  act(() => { vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }); });
  closeReview();
  click("toggle");
  await preview();
  act(() => { fleet.setState({ windowLabel: "detached" }); });
  absent("toggle");
  expect(operations("disable")).toHaveLength(0);
  expect(operations("cancelDisable")).toHaveLength(3);
});

it("revokes synchronous capability removal even if the same capability returns immediately", async () => {
  await open();
  await preview();
  agree();
  act(() => {
    fleet.setState({ capabilities: [moduleActivationCapability] });
    fleet.setState({ capabilities: [moduleActivationCapability, imageReviewCapability] });
  });
  expect(item("toggle")).toHaveAttribute("aria-expanded", "false");
  closeReview();
  expect(operations("cancelDisable")).toHaveLength(1);
  expect(operations("disable")).toHaveLength(0);
  act(() => { fleet.setState({ capabilities: [imageReviewCapability] }); });
  absent("toggle");
});

it("keeps focus outside a late review and drops unsubmitted consent when hidden", async () => {
  await open();
  await inspect();
  const resume = pause("reviewDisable");
  click("disable-review");
  const outside = screen.getByTestId("fleet-settings-btn");
  outside.focus();
  await resume();
  await ready("disable-session");
  expect(outside).toHaveFocus();
  agree();
  vi.spyOn(document, "hidden", "get").mockReturnValue(true);
  fireEvent(document, new Event("visibilitychange"));
  await status("review was closed");
  closeReview();
  expect(operations("cancelDisable")).toHaveLength(1);
  expect(operations("disable")).toHaveLength(0);
});

it("treats the registry event as an invalidation and waits for the matching disabled readback", async () => {
  await open();
  await preview();
  agree();
  const resume = pause("disable");
  click("disable");
  changed("taoffice-image");
  for (const name of ["toggle", "disable", "disable-data", "disable-session", "cancel", "check"]) {
    expect(item(name)).toBeDisabled();
  }
  expect(item("disable")).toHaveAttribute("aria-busy", "true");
  expect(item("status")).toHaveTextContent("Disabling Image and checking");
  click("disable");
  expect(operations("disable")).toHaveLength(1);
  await resume();
  await status("Deactivation verified");
  closeReview();
});

it("requires a fresh inspection after losing the readback and cannot replay the deactivation", async () => {
  await open("lost");
  await preview();
  agree();
  click("disable");
  await status("Image may already be disabled");
  closeReview();
  absent("digest");
  expect(item("review")).toBeDisabled();
  expect(item("disable-review")).toBeDisabled();
  click("check");
  await status("signed module is disabled");
  expect(operations("inspect")).toHaveLength(2);
  expect(operations("disable")).toHaveLength(1);
});

it("does not infer publication when the archive in the reply changes", async () => {
  await open("mismatch");
  await preview();
  agree();
  click("disable");
  await status("Deactivation could not be confirmed");
  absent("digest");
  closeReview();
  expect(operations("disable")).toHaveLength(1);
});

it("requires a new explicit approval after a failed publication leaves Image enabled", async () => {
  await open("blocked");
  await preview();
  agree();
  click("disable");
  await status("Deactivation could not be confirmed");
  await preview();
  expect(operations("reviewDisable")).toHaveLength(2);
  expect(operations("disable")).toHaveLength(1);
});

it("cannot adopt a late successful reply once submission lost its original visible window", async () => {
  await open();
  await preview();
  agree();
  const resume = pause("disable");
  click("disable");
  vi.spyOn(document, "hidden", "get").mockReturnValue(true);
  fireEvent(document, new Event("visibilitychange"));
  await resume();
  await status("Deactivation could not be confirmed");
  closeReview();
  expect(operations("cancelDisable")).toHaveLength(0);
  expect(operations("disable")).toHaveLength(1);
});

it("describes exclusive startup and retaining the package in Chinese", async () => {
  setLocale("zh-CN");
  await open();
  await preview();
  expect(item("status")).toHaveTextContent("本次禁用的两个条件");
  expect(item("disable-scope")).toHaveTextContent("仅带 --exclusive-module-review 参数");
  expect(item("detail")).toHaveTextContent("保留在本机");
  agree();
  click("disable");
  await status("已核实该签名包的禁用结果");
  expect(item("check")).toHaveFocus();
});
