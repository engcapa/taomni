import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { signalPluginRegistryChanged } from "../../../lib/pluginRegistryEvents";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const original = window.location.href;
const locale = getLocale();
const id = (key: string) => screen.getByTestId("fleet-region-" + key);
const query = (key: string) => screen.queryByTestId("fleet-region-" + key);
const wait = (key: string) => screen.findByTestId("fleet-region-" + key);
const click = (key: string) => fireEvent.click(id(key));
const set = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
const calls = () => invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_local_ocr").map(([, args]) => args.request.command);
const answer = (accepted: boolean) => fireEvent.click(screen.getByTestId(accepted ? "confirm-dialog-confirm" : "confirm-dialog-cancel"));

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  window.history.replaceState({}, "", "/?fleetFixture=personal-ocr");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  window.history.replaceState({}, "", original);
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
});

async function open(options = "") {
  window.history.replaceState({}, "", "/?fleetFixture=personal-ocr" + options);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("fleet-settings-btn"));
  await wait("open");
  expect(calls()).toEqual([]);
}

async function choose() {
  id("open").focus();
  click("open");
  const monitor = await wait("monitor") as HTMLSelectElement;
  expect(monitor).toHaveFocus();
  expect(monitor.value).toBe("");
  expect(screen.getByTestId("fleet-ocr-choose")).toBeDisabled();
  set("monitor", monitor.options[1].value);
  expect(id("review")).toBeDisabled();
}

async function review() {
  await choose();
  for (const [name, value] of Object.entries({ x: 30, y: 20, width: 64, height: 24 })) set(name, String(value));
  click("agree");
  click("review");
  const confirmation = await screen.findByTestId("confirm-dialog-message");
  expect(confirmation).toHaveTextContent("Display 1");
  expect(confirmation).toHaveTextContent("Left 30, top 20 · 64 × 24 px");
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  expect(query("result")).toBeNull();
}

async function preview() {
  await review();
  answer(true);
  expect(await wait("result")).toHaveTextContent("Private preview");
  expect(id("clear")).toHaveFocus();
}

it("separates screen selection, pixel disclosure and offline OCR with two cancellable decisions", async () => {
  await open();
  await review();
  expect(calls()).toEqual([{ type: "screens", subscription: fleet.getState().subscriptionId }]);
  answer(false);
  expect(await wait("notice")).toHaveTextContent("cleared");
  expect(calls().map((x) => x.type)).toEqual(["screens", "clear"]);
  await waitFor(() => expect(id("open")).toHaveFocus());
  await preview();
  const pixels = screen.getByAltText("Captured region on this device");
  expect(pixels.getAttribute("src")).toMatch(/^data:image\/png;base64,iVBORw0KGgo/);
  expect(calls().slice(2).map((x) => x.type)).toEqual(["screens", "capture", "check"]);
  expect(calls()[3]).toMatchObject({ confirmed: true, region: { x: 30, y: 20, width: 64, height: 24 } });
  expect(JSON.stringify(fleet.getState())).not.toContain("iVBOR");
  click("read");
  const second = await screen.findByTestId("confirm-dialog-message");
  expect(second).toHaveTextContent("113 bytes");
  expect(second).toHaveTextContent("2144325333ab5152b92da08013baf6cf7508856d6f4a6a31a3501864f1c8a0d6");
  expect(calls().some((x) => x.type === "recognizeRegion")).toBe(false);
  answer(true);
  expect(await wait("text")).toHaveTextContent("Museum hours");
  expect(id("text")).not.toHaveTextContent("example.com");
  expect(query("result")).toBeNull();
  expect(calls().slice(-3).map((x) => x.type)).toEqual(["recognizeRegion", "check", "reveal"]);
  expect(JSON.stringify(calls())).not.toMatch(/iVBOR|Museum/);
  act(() => setLocale("zh-CN"));
  expect(id("clear")).toHaveTextContent("清除私密结果");
  click("clear");
  expect(query("text")).toBeNull();
  expect(id("open")).toHaveFocus();
  expect(screen.getByTestId("fleet-ocr-choose")).toBeEnabled();
});

it("keeps the original display unselected and invalidates consent when correcting coordinates", async () => {
  await open();
  await choose();
  for (const [name, value] of Object.entries({ x: 0, y: 0, width: 640, height: 240 })) set(name, String(value));
  expect(id("bounds")).toBeVisible();
  expect(id("agree")).toBeDisabled();
  set("height", "24");
  click("agree");
  expect(id("review")).toBeEnabled();
  set("x", "50");
  expect(id("agree")).not.toBeChecked();
  expect(id("review")).toBeDisabled();
  set("width", "64");
  set("y", "-1");
  expect(id("agree")).toBeDisabled();
  fireEvent.blur(id("y"));
  expect(id("y")).toHaveValue(0);
  expect(id("adjusted")).toHaveTextContent("Check the coordinates");
  fireEvent.keyDown(id("width"), { key: "Enter", keyCode: 229, isComposing: true });
  expect(id("agree")).not.toHaveFocus();
  fireEvent.keyDown(id("width"), { key: "Enter" });
  expect(id("agree")).toHaveFocus();
  fireEvent.keyDown(id("agree"), { key: "Escape", keyCode: 229, isComposing: true });
  expect(id("agree")).toBeVisible();
  fireEvent.keyDown(id("agree"), { key: "Escape" });
  expect(id("open")).toHaveFocus();
  expect(query("monitor")).toBeNull();
  expect(calls().map((x) => x.type)).toEqual(["screens", "clear"]);
});

it("draws a rectangle in either direction in monitor coordinates and cancels lost pointer capture", async () => {
  await open();
  await choose();
  const canvas = id("diagram");
  Object.defineProperty(canvas, "setPointerCapture", { value: vi.fn() });
  vi.spyOn(canvas, "getBoundingClientRect").mockReturnValue({ left: 10, top: 20, width: 320, height: 120 } as DOMRect);
  const pointer = (clientX: number, clientY: number) => ({ pointerId: 5, isPrimary: true, button: 0, clientX, clientY });
  fireEvent.pointerDown(canvas, pointer(62, 42));
  fireEvent.pointerMove(canvas, pointer(30, 30));
  fireEvent.pointerUp(canvas, pointer(30, 30));
  expect(id("x")).toHaveValue(40);
  expect(id("y")).toHaveValue(20);
  expect(id("width")).toHaveValue(64);
  expect(id("height")).toHaveValue(24);
  click("agree");
  fireEvent.pointerDown(canvas, pointer(30, 30));
  fireEvent.pointerMove(canvas, pointer(62, 42));
  expect(id("width")).toHaveValue(64);
  expect(id("agree")).not.toBeChecked();
  fireEvent.lostPointerCapture(canvas, pointer(62, 42));
  expect(id("width")).toHaveValue(null);
  expect(id("review")).toBeDisabled();
  expect(calls()).toHaveLength(1);
});

it("leaves no preview or reusable decision when the native layout changes", async () => {
  await open("&screenChange=1");
  await review();
  answer(true);
  expect(await wait("notice")).toHaveTextContent("Could not verify");
  expect(query("result")).toBeNull();
  expect(calls().map((x) => x.type)).toEqual(["screens", "capture", "clear"]);
  window.history.replaceState({}, "", "/?fleetFixture=personal-ocr");
  await preview();
  click("read");
  await screen.findByTestId("confirm-dialog-message");
  answer(false);
  await wait("notice");
  expect(calls().some((x) => x.type === "recognizeRegion")).toBe(false);
  expect(query("result")).toBeNull();
});

it("aborts a late reader and removes private pixels when ownership changes", async () => {
  await open("&ocrWait=1");
  await preview();
  click("read");
  await screen.findByTestId("confirm-dialog-message");
  answer(true);
  await waitFor(() => expect(calls().slice(-2).map((c) => c.type)).toEqual(["recognizeRegion", "check"]));
  expect(calls().some((x) => x.type === "recognizeRegion")).toBe(true);
  expect(query("result")).toBeNull();
  act(() => fleet.setState({ subscriptionId: "replacement" }));
  await waitFor(() => expect(calls().at(-1)?.type).toBe("clear"));
  expect(query("text")).toBeNull();
  expect(screen.queryByText("Obsolete text")).toBeNull();
  await preview();
  act(() => vault.setState({ state: "locked", securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(query("result")).toBeNull();
  expect(query("open")).toBeNull();
  expect(calls().at(-1)?.type).toBe("clear");
});

it("withdraws the active review on Screenshot change without granting a new capture", async () => {
  await open();
  await preview();
  act(() => signalPluginRegistryChanged("screenshot"));
  await waitFor(() => expect(query("result")).toBeNull());
  await wait("open");
  expect(calls().filter((c) => c.type === "capture")).toHaveLength(1);
  expect(calls().at(-1)?.type).toBe("clear");
  act(() => fleet.setState({ windowLabel: "tools" }));
  expect(query("open")).toBeNull();
});
