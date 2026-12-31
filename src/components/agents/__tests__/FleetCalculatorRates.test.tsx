import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { calculatorBinding } from "../../../lib/orchestration/calculatorRates";
import { PLUGIN_REGISTRY_CHANGED } from "../../../lib/pluginRegistryEvents";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";
import { FleetCalculatorRates } from "../FleetCalculatorRates";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const originalUrl = window.location.href;
const locale = getLocale();
const id = (key: string) => "fleet-rate-" + key;
const item = (key: string) => screen.getByTestId(id(key));
const find = (key: string) => screen.findByTestId(id(key));
const absent = (key: string) => expect(screen.queryByTestId(id(key))).toBeNull();
const click = (key: string) => fireEvent.click(item(key));
const change = (slug?: string) => {
  act(() => { window.dispatchEvent(new CustomEvent(PLUGIN_REGISTRY_CHANGED, { detail: { slug } })); });
};
const operations = (): Array<Record<string, unknown>> => invoke.mock.calls
  .filter(([name, args]) => name === "orchestration_request" && args.request.params.action === "plugin.invoke")
  .map(([, args]) => args.request.params);
const phases = () => operations().map((params) => params.phase);

beforeEach(() => {
  let serial = 0;
  vi.spyOn(crypto, "randomUUID").mockImplementation(() =>
    ("abf2ef93-ccf9-4f79-906f-" + String(++serial).padStart(12, "0")) as ReturnType<Crypto["randomUUID"]>);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", originalUrl);
});

async function open(mode = "ok") {
  window.history.replaceState({}, "", "/?fleetFixture=calculator-rates&rates=" + mode);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await find("toggle"));
  expect(item("verify")).toHaveFocus();
  expect(operations()).toHaveLength(0);
}

async function verify() {
  click("verify");
  await find("review");
  expect(item("cancel")).toHaveFocus();
  absent("result");
}

function defer(phase: string) {
  let release!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementation(async (name: string, args: Record<string, unknown> = {}) => {
    const value = await invokeOrchestration(name, args);
    const params = (args.request as { params?: Record<string, unknown> } | undefined)?.params;
    if (params?.action === "plugin.invoke" && params.phase === phase) await gate;
    return value;
  });
  return () => act(async () => { release(); await gate; });
}

it("verifies the signed target before a separate one-use read from the real Fleet entry", async () => {
  await open();
  expect(item("scope")).toHaveTextContent("0.1.1");
  expect(item("example")).toHaveTextContent("Browser example");
  await verify();
  expect(phases()).toEqual(["review"]);
  expect(item("binding")).toHaveTextContent("calculator/rates/read");
  expect(item("review")).toHaveTextContent("Workers receive nothing");
  click("confirm");
  expect(await find("result")).toHaveTextContent("Reference date 2026-11-30 · Base EUR · 8 currencies");
  expect(item("clear")).toHaveFocus();
  const [first, last] = operations();
  expect(first).toEqual({ ...calculatorBinding, action: "plugin.invoke", phase: "review",
    operationId: expect.any(String), subscriptionId: fleet.getState().subscriptionId });
  expect(last).toEqual({ ...first, phase: "confirm", approved: true, confirmationId: expect.any(String) });
  expect(item("cache").textContent).not.toContain(String(last.confirmationId));
  click("clear");
  absent("result");
  expect(item("verify")).toHaveFocus();
  click("toggle");
  expect(item("toggle")).toHaveFocus();
  absent("verify");
  expect(phases()).toEqual(["review", "confirm"]);
});

it("cancels without the approval or a host read, then selects a distinct operation", async () => {
  await open();
  await verify();
  click("cancel");
  expect(await find("notice")).toHaveAttribute("data-outcome", "ratesDiscarded");
  absent("confirm");
  expect(operations()[1]).toEqual({ ...operations()[0], phase: "cancel" });
  await verify();
  expect(operations()[2].operationId).not.toBe(operations()[0].operationId);
  click("toggle");
  expect(phases()).toEqual(["review", "cancel", "review", "cancel"]);
});

it("keeps a missing saved cache separate from wrong-version results and recovers on a fresh review", async () => {
  await open("cycle");
  await verify();
  click("confirm");
  expect(await find("result")).toHaveAttribute("data-usable", "true");
  click("clear");
  await verify();
  click("confirm");
  expect(await find("result")).toHaveAttribute("data-usable", "false");
  expect(item("result")).toHaveTextContent("No usable saved cache");
  click("clear");
  await verify();
  click("confirm");
  expect(await find("notice")).toHaveAttribute("data-outcome", "ratesFailed");
  absent("result");
  await verify();
  click("confirm");
  expect(await find("result")).toHaveAttribute("data-usable", "true");
});

it("requires module qualification and never uses the browser's bundled rates as a substitute", async () => {
  await open("disabled");
  click("verify");
  expect(await find("notice")).toHaveTextContent("Could not verify");
  absent("review");
  absent("result");
  expect(phases()).toEqual(["review", "cancel"]);
});

it("revokes only on relevant registry changes and removes even previously received summaries", async () => {
  await open();
  await verify();
  change("mail");
  expect(item("confirm")).toBeEnabled();
  change("calculator");
  absent("review");
  expect(item("notice")).toHaveAttribute("data-outcome", "ratesChanged");
  await verify();
  click("confirm");
  await find("result");
  change();
  absent("result");
  expect(item("notice")).toHaveAttribute("data-outcome", "ratesChanged");
});

it("rejects a late preview after the original application subscription is replaced and restored", async () => {
  await open();
  const release = defer("review");
  click("verify");
  expect(item("verify")).toHaveAttribute("aria-busy", "true");
  const subscriptionId = fleet.getState().subscriptionId;
  act(() => {
    fleet.setState({ subscriptionId: "sub-" + "c".repeat(32) });
    fleet.setState({ subscriptionId });
  });
  await release();
  absent("review");
  absent("result");
  expect(operations()[1]).toEqual({ ...operations()[0], phase: "cancel" });
  expect(item("toggle")).toHaveAttribute("aria-expanded", "false");
});

it("discards the actual cache reply even if it beats the cancellation receipt", async () => {
  await open();
  await verify();
  const release = defer("confirm");
  click("confirm");
  expect(item("confirm")).toBeDisabled();
  click("cancel");
  expect(await find("notice")).toHaveAttribute("data-outcome", "ratesDiscarded");
  await release();
  absent("result");
  absent("review");
  expect(phases()).toEqual(["review", "confirm", "cancel"]);
});

it("keeps cancellation without a receipt uncertain and never surfaces native diagnostics", async () => {
  await open();
  await verify();
  invoke.mockRejectedValueOnce(new Error("/private/very-sensitive-file"));
  click("cancel");
  expect(await find("notice")).toHaveAttribute("data-outcome", "ratesUnknown");
  expect(item("cache").textContent).not.toContain("sensitive");
  absent("review");
  absent("result");
});

it("drops in-flight results after a lock, even if the same window unlocks before arrival", async () => {
  await open();
  await verify();
  const release = defer("confirm");
  click("confirm");
  act(() => {
    vault.setState({ state: "locked", requiresUnlock: true });
    vault.setState({ state: "unlocked", requiresUnlock: false, securityEpoch: vault.getState().securityEpoch + 1 });
  });
  await release();
  absent("result");
  absent("review");
  expect(item("toggle")).toHaveAttribute("aria-expanded", "false");
  expect(phases()).toEqual(["review", "confirm", "cancel"]);
});

it("discards on close or tab navigation and never lends approval to a secondary window", async () => {
  await open();
  await verify();
  fireEvent.click(screen.getByTestId("fleet-tab-usage"));
  await waitFor(() => expect(phases()).toEqual(["review", "cancel"]));
  absent("cache");
  fireEvent.click(screen.getByTestId("fleet-tab-feed"));
  await find("toggle");
  absent("review");
  act(() => fleet.setState({ windowLabel: "other" }));
  absent("cache");
  act(() => fleet.setState({ windowLabel: "main", capabilities: [] }));
  absent("cache");
});

function hideAndReturn() {
  const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
  document.dispatchEvent(new Event("visibilitychange"));
  hidden.mockReturnValue(false);
  document.dispatchEvent(new Event("visibilitychange"));
}

it.each(["hidden", "tab", "settings", "new-run"])(
  "revokes a pending read on a same-turn %s change and requires a new review", async (reason) => {
    await open();
    await verify();
    const confirm = item("confirm");
    await act(async () => {
      if (reason === "hidden") hideAndReturn();
      if (reason === "tab") { fleet.setState({ page: "usage" }); fleet.setState({ page: "feed" }); }
      if (reason === "settings") { fleet.setState({ settingsOpen: true }); fleet.setState({ settingsOpen: false }); }
      if (reason === "new-run") { fleet.setState({ newRunOpen: true }); fleet.setState({ newRunOpen: false }); }
      confirm.click();
    });
    expect(phases()).toEqual(["review", "cancel"]);
    expect(operations()[1].operationId).toBe(operations()[0].operationId);
    expect(item("toggle")).toHaveAttribute("aria-expanded", "false");
    absent("review");
    absent("result");
    click("toggle");
    await verify();
    expect(operations()[2].operationId).not.toBe(operations()[0].operationId);
  },
);

it("discards both pending and completed summaries on hide and never automatically reads again", async () => {
  await open();
  await verify();
  const release = defer("confirm");
  click("confirm");
  act(hideAndReturn);
  await release();
  absent("result");
  expect(phases()).toEqual(["review", "confirm", "cancel"]);
  click("toggle");
  await verify();
  click("confirm");
  await find("result");
  act(hideAndReturn);
  absent("result");
  expect(item("toggle")).toHaveAttribute("aria-expanded", "false");
  expect(phases()).toEqual(["review", "confirm", "cancel", "review", "confirm"]);
});

it("cannot start another package verification with a stale button during a hide and return", async () => {
  await open();
  const verifyButton = item("verify");
  await act(async () => { hideAndReturn(); verifyButton.click(); });
  expect(phases()).toEqual([]);
  absent("review");
  expect(item("toggle")).toHaveAttribute("aria-expanded", "false");
});

it("handles only a focused unmodified Escape outside IME for a pending confirmation", async () => {
  await open();
  await verify();
  const button = item("cancel");
  for (const options of [{ isComposing: true }, { keyCode: 229 }, { ctrlKey: true }, { metaKey: true },
    { shiftKey: true }, { altKey: true }, { repeat: true }]) {
    expect(fireEvent.keyDown(button, { key: "Escape", ...options })).toBe(true);
  }
  expect(phases()).toEqual(["review"]);
  expect(fireEvent.keyDown(button, { key: "Escape" })).toBe(false);
  expect(await find("notice")).toHaveAttribute("data-outcome", "ratesDiscarded");
  expect(item("verify")).toHaveFocus();
  absent("result");
  expect(phases()).toEqual(["review", "cancel"]);
});

it("does not render on older snapshots or with an uninitialized or locked Vault", () => {
  fleet.setState({ connected: true, windowLabel: "main", generation: "current",
    subscriptionId: "sub-" + "a".repeat(32), capabilities: ["run.tools"] });
  render(<FleetCalculatorRates />);
  absent("cache");
  act(() => {
    vault.setState({ transitionPending: true });
    fleet.setState({ capabilities: ["plugin.calculatorRates"] });
  });
  absent("cache");
  act(() => vault.setState({ transitionPending: false, requiresUnlock: true }));
  absent("cache");
  act(() => vault.setState({ state: "locked", requiresUnlock: false }));
  absent("cache");
});

it("expires a review automatically and returns focus to a fresh verification action", async () => {
  await open();
  vi.useFakeTimers();
  await act(async () => { click("verify"); });
  expect(item("confirm")).toBeEnabled();
  await act(async () => { await vi.advanceTimersByTimeAsync(45_001); });
  expect(item("notice")).toHaveAttribute("data-outcome", "ratesExpired");
  absent("confirm");
  expect(item("verify")).toHaveFocus();
  expect(phases()).toEqual(["review", "cancel"]);
});

it("never steals focus the owner moved while waiting for a package verification", async () => {
  await open();
  const release = defer("review");
  click("verify");
  const other = screen.getByTestId("fleet-tab-feed");
  other.focus();
  await release();
  await find("review");
  expect(other).toHaveFocus();
});

it("keeps the same single-use operation in Chinese without changing the host method", async () => {
  setLocale("zh-CN");
  await open("empty");
  expect(item("scope")).toHaveTextContent("需要已签名的计算器 0.1.1");
  await verify();
  expect(item("confirm")).toHaveTextContent("读取一次缓存摘要");
  click("confirm");
  expect(await find("result")).toHaveTextContent("没有可用的已保存缓存");
  expect(operations()[1].command).toBe("calculator/rates/read");
});
