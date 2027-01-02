import screenshot from "../../../../src-tauri/plugins/screenshot/module.json";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { localCapabilities } from "../../../lib/orchestration/localPlan";
import { choosePng, readOcr, projectOcr, verifyOcr, type OcrChoice } from "../../../lib/orchestration/localOcr";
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
const id = (key: string) => screen.getByTestId("fleet-ocr-" + key);
const click = (key: string) => fireEvent.click(id(key));
const calls = () => invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_local_ocr")
  .map(([, args]) => args.request.command);

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=personal-ocr");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  window.history.replaceState({}, "", original);
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
});

async function open() {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("fleet-settings-btn"));
  await screen.findByTestId("fleet-ocr-choose");
  expect(calls()).toEqual([]);
}

async function review() {
  id("choose").focus();
  click("choose");
  const text = await screen.findByTestId("confirm-dialog-message");
  expect(text).toHaveTextContent("Museum.png");
  expect(text).toHaveTextContent("640 × 240");
  expect(text).toHaveTextContent("b".repeat(64));
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
}

async function recognize() {
  await review();
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  await screen.findByTestId("fleet-ocr-result");
}

it("only reads one image after approval, removes common private lines and clears the view with focus restored", async () => {
  await open();
  await review();
  expect(calls()).toEqual([{ type: "choose" }]);
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  expect(await screen.findByTestId("fleet-ocr-notice")).toHaveTextContent("cancelled");
  expect(calls()).toEqual([{ type: "choose" }, { type: "clear" }]);
  await waitFor(() => expect(id("choose")).toHaveFocus());
  await recognize();
  expect(id("text")).toHaveTextContent("Museum hours");
  expect(id("text")).toHaveTextContent("周二至周日开放");
  expect(id("text")).not.toHaveTextContent("example.com");
  expect(id("text")).not.toHaveTextContent("1234567890");
  expect(id("result")).toHaveTextContent("lines were hidden");
  expect(id("clear")).toHaveFocus();
  expect(id("choose")).toBeDisabled();
  expect(calls().slice(2).map((cmd) => cmd.type)).toEqual(["choose", "pixels", "check", "reveal"]);
  expect(calls()[3]).toEqual({ type: "pixels", confirmed: true, review: expect.any(String) });
  expect(JSON.stringify(fleet.getState())).not.toContain("Museum");
  expect(JSON.stringify(calls())).not.toContain("Museum");
  act(() => setLocale("zh-CN"));
  expect(id("result")).toHaveTextContent("仍含隐私信息");
  click("clear");
  expect(screen.queryByTestId("fleet-ocr-result")).toBeNull();
  expect(calls().at(-1)).toEqual({ type: "clear" });
  expect(id("choose")).toHaveFocus();
});

it("can cancel recognition and suppresses text returned after cancellation", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=personal-ocr&ocrWait=1");
  await open();
  await review();
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  await screen.findByTestId("fleet-ocr-stop");
  await waitFor(() => expect(calls().at(-1)?.type).toBe("check"));
  expect(id("stop")).toHaveFocus();
  click("stop");
  expect(id("notice")).toHaveTextContent("cancelled");
  expect(id("choose")).toHaveFocus();
  expect(calls().map((command) => command.type)).toEqual(["choose", "pixels", "check", "clear"]);
  await recognize();
  expect(id("result")).not.toHaveTextContent("Obsolete");
});

it("clears a dismissed picker without opening confirmation", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=personal-ocr&dismissChooser=1");
  await open();
  click("choose");
  expect(await screen.findByTestId("fleet-ocr-notice")).toHaveTextContent("cancelled");
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(calls().map((command) => command.type)).toEqual(["choose", "clear"]);
});

it("removes the prior choice on generation change and refuses raw capabilities", async () => {
  await open();
  await review();
  act(() => fleet.setState({ generation: "next" }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-message")).toBeNull());
  expect(calls().map((command) => command.type)).toEqual(["choose", "clear"]);
  const settings = { maxConcurrentSlots: 1, activeSlots: 0, personalOcr: true };
  expect(localCapabilities(["ocr.recognize"], "tools", settings)).not.toContain("ocr.recognize");
  expect(localCapabilities(["ocr.recognize"], "main", { ...settings, personalOcr: false })).not.toContain("ocr.recognize");
  expect(localCapabilities([], "main", settings)).toContain("ocr.recognize");
});

it("treats a registry change as revocation, then clears new results on lock", async () => {
  await open();
  await recognize();
  act(() => signalPluginRegistryChanged("mail"));
  expect(id("text")).toBeInTheDocument();
  act(() => signalPluginRegistryChanged("screenshot"));
  await waitFor(() => expect(screen.queryByTestId("fleet-ocr-result")).toBeNull());
  await screen.findByTestId("fleet-ocr-choose");
  await recognize();
  act(() => vault.setState({ state: "locked" }));
  expect(screen.queryByTestId("fleet-ocr-text")).toBeNull();
  expect(screen.queryByTestId("fleet-ocr-choose")).toBeNull();
  expect(calls().at(-1)).toEqual({ type: "clear" });
});

it("rejects a stale owner, changed digest or lease and never displays an unconfirmed receipt", async () => {
  const owner = { context: crypto.randomUUID(), generation: "example", subscription: "main-review" };
  const item: OcrChoice = {
    context: owner.context, review: crypto.randomUUID(), expiresAtMs: Date.now() + 100000,
    name: "Sample.png", digest: "b".repeat(64), bytes: 300, width: 300, height: 120, version: "0.1.6",
  };
  const signed = { ...item, subscription: owner.subscription };
  invoke.mockResolvedValueOnce({ ...signed, version: screenshot.version });
  await expect(choosePng(owner)).resolves.toEqual(item);
  for (const patch of [
    { subscription: undefined }, { subscription: "other" }, { context: crypto.randomUUID() }, { path: "no" }, { review: "old" }, { name: "../s.png" },
    { name: "s\u202eample.png" }, { bytes: 4194305 }, { width: 3073 }, { height: 0 }, { width: 3000, height: 3000 },
    { version: "0.1.5" }, { version: "0.1.7" }, { version: "0.1.6+other" },
    { expiresAtMs: Date.now() - 10 }, { digest: "b".repeat(63) },
  ]) {
    invoke.mockResolvedValueOnce({ ...signed, ...patch });
    await expect(choosePng(owner)).rejects.toThrow();
  }
  const view = { subscription: owner.subscription, context: owner.context, review: item.review, expiresAtMs: item.expiresAtMs };
  invoke.mockResolvedValueOnce({ ...view, subscription: "other", visible: true, current: true });
  await expect(verifyOcr(owner, item, true, true)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...view, visible: false, current: true });
  await expect(verifyOcr(owner, item, true, true)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...view, current: true, visible: true, png: "wrong" });
  await expect(verifyOcr(owner, item, true)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...view, digest: "e".repeat(64), width: 300, height: 120, png: "bad" });
  await expect(readOcr(owner, item, new AbortController().signal)).rejects.toThrow();
});

it("R2716 rejects absent or malformed PNG bindings before the chooser", async () => {
  for (const subscription of ["", " ", " invalid", "x".repeat(65)]) {
    await expect(choosePng({ context: crypto.randomUUID(), generation: "example", subscription })).rejects.toThrow();
  }
  expect(calls()).toEqual([]);
});

it("R2716 discards a mismatched file receipt before showing metadata and recovers by choosing afresh", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=personal-ocr&ocrStaleOnce=1");
  await open();
  click("choose");
  expect(await screen.findByTestId("fleet-ocr-notice")).toHaveTextContent("Could not verify");
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(screen.queryByText(/Museum/)).toBeNull();
  expect(calls()).toEqual([{ type: "choose" }, { type: "clear" }]);
  await recognize();
  expect(id("text")).toHaveTextContent("Museum hours");
});

const requests = () => invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_local_ocr")
  .map(([, args]) => args.request);

it("R2716 cancels a reviewed PNG on a same-generation subscription replacement and requires a fresh choice", async () => {
  await open();
  await review();
  const original = fleet.getState().subscriptionId;
  const previous = screen.getByTestId("confirm-dialog-confirm");
  act(() => fleet.setState({ subscriptionId: "next" }));
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  fireEvent.click(previous);
  expect(calls().map((c) => c.type)).toEqual(["choose", "clear"]);
  expect(requests().map((r) => r.subscription)).toEqual([original, original]);
  await recognize();
  expect(id("text")).toHaveTextContent("Museum hours");
  expect(requests().slice(2).map((r) => r.subscription)).toEqual(["next", "next", "next", "next"]);
  expect(requests()[0].context).not.toBe(requests()[2].context);
  act(() => fleet.setState({ subscriptionId: original }));
  expect(screen.queryByTestId("fleet-ocr-text")).toBeNull();
  expect(requests().at(-1)).toMatchObject({ subscription: "next", command: { type: "clear" } });
});

it.each(["refresh", "capability", "connection", "window", "epoch"])(
  "R2717 a transient %s loss cannot leave a visible file or reuse a decision", async (change) => {
    await open();
    await recognize();
    const capabilities = fleet.getState().capabilities;
    act(() => {
      if (change === "refresh") {
        fleet.setState({ loading: true });
        fleet.setState({ loading: false });
      } else if (change === "capability") {
        fleet.setState({ capabilities: capabilities.filter((entry) => entry !== "ocr.recognize") });
        fleet.setState({ capabilities });
      } else if (change === "connection") {
        fleet.setState({ connected: false });
        fleet.setState({ connected: true });
      } else if (change === "window") {
        fleet.setState({ windowLabel: "tools" });
        fleet.setState({ windowLabel: "main" });
      } else {
        const current = vault.getState().securityEpoch;
        vault.setState({ securityEpoch: current + 1 });
        vault.setState({ securityEpoch: current });
      }
    });
    expect(screen.queryByTestId("fleet-ocr-result")).toBeNull();
    expect(calls().at(-1)).toEqual({ type: "clear" });
    expect(id("choose")).toBeEnabled();
  },
);

it("R2717 rejects late picker information without cancelling a later subscription's review", async () => {
  await open();
  let deliver!: (value: unknown) => void;
  const choice = new Promise<unknown>((resolve) => { deliver = resolve; });
  let old: unknown;
  invoke.mockImplementationOnce((cmd, args) => {
    old = invokeOrchestration(cmd, args);
    return choice;
  });
  click("choose");
  act(() => fleet.setState({ subscriptionId: "next" }));
  expect(id("choose")).toBeEnabled();
  await review();
  const fresh = screen.getByTestId("confirm-dialog-confirm");
  await act(async () => { deliver(await old); });
  expect(screen.getByTestId("confirm-dialog-confirm")).toBe(fresh);
  fireEvent.click(fresh);
  expect(await screen.findByTestId("fleet-ocr-text")).toHaveTextContent("Museum hours");
  const pixels = requests().filter((r) => r.command.type === "pixels");
  expect(pixels).toHaveLength(1);
  expect(pixels[0]).toMatchObject({ subscription: "next" });
});

it("R2717 aborts local recognition before a replacement can reveal the old text", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=personal-ocr&ocrWait=1");
  await open();
  await review();
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  await waitFor(() => expect(calls().at(-1)?.type).toBe("check"));
  act(() => fleet.setState({ subscriptionId: "next" }));
  expect(screen.queryByTestId("fleet-ocr-stop")).toBeNull();
  expect(calls().map((c) => c.type)).toEqual(["choose", "pixels", "check", "clear"]);
  await recognize();
  expect(id("text")).not.toHaveTextContent("Obsolete");
});

it("limits local results and omits sensitive or misleading lines instead of rendering markup", () => {
  expect(projectOcr("Open\tday\nhttps://example.invalid\nA＠B.com\npassword 12\n验证码 1234\n123 ４５６\nx\u200by\nend"))
    .toEqual({ lines: ["Open day", "end"], omitted: true });
  expect(projectOcr("Line\n".repeat(140)).lines).toHaveLength(128);
  expect(projectOcr(("展".repeat(512) + "\n").repeat(20)).lines.length).toBeLessThan(11);
  expect(projectOcr("a".repeat(513))).toEqual({ lines: [], omitted: true });
  expect(() => projectOcr("x".repeat(262145))).toThrow();
  expect(() => projectOcr({ text: "untrusted" })).toThrow();
});
