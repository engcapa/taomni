import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { publicProfile, publicProfiles } from "../../../lib/orchestration/localPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const original = window.location.href;
const locale = getLocale();
const endpoint = "orchestration_browser_session";
const requests = (type: string) => invoke.mock.calls
  .filter(([name, args]) => name === endpoint && args.request.profile?.request?.command.type === type)
  .map(([, args]) => args.request.profile.request);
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
  setLocale(locale);
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  window.history.replaceState({}, "", original);
});


function interrupt(reason: string, capability: string) {
  if (reason === "hidden") {
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    document.dispatchEvent(new Event("visibilitychange"));
    hidden.mockRestore();
    document.dispatchEvent(new Event("visibilitychange"));
  } else if (reason === "vault") {
    const previous = vault.getState();
    vault.setState({ transitionPending: true });
    vault.setState(previous, true);
  } else {
    const previous = fleet.getState();
    if (reason === "permission") fleet.setState({ capabilities: previous.capabilities.filter((c) => c !== capability) });
    if (reason === "subscription") fleet.setState({ subscriptionId: "replaced" });
    if (reason === "run") fleet.setState({ runs: [] });
    if (reason === "task") fleet.setState({ selectedTaskId: "T-142" });
    if (reason === "slot") fleet.setState({ tasks: previous.tasks.map((t) =>
      t.id === "T-141" ? { ...t, slotHeld: false } : t) });
    if (reason === "dispatch") fleet.setState({ tasks: previous.tasks.map((t) =>
      t.id === "T-141" ? { ...t, activeDispatchId: "other" } : t) });
    fleet.setState(previous, true);
  }
}

describe.each(["profile", "profiles"])("%s disclosures", (variant) => {
  const grouped = variant === "profiles";
  const capability = grouped ? publicProfiles : publicProfile;
  const command = grouped ? "startNames" : "start";
  const selector = (key: string) => "fleet-" + variant + "-" + key;
  const id = (key: string) => screen.getByTestId(selector(key));
  const click = (key: string) => fireEvent.click(id(key));
  const shown = (key: string) => screen.findByTestId(selector(key));
  const absent = (key: string) => screen.queryByTestId(selector(key));

  async function consent(extra = "") {
    window.history.replaceState({}, "", "/?fleetFixture=public-" + variant + extra);
    render(<AgentsPlatformView />);
    fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
    await waitFor(() => expect(id("open")).toBeEnabled());
    click("open");
    await shown("choice");
    for (const suffix of grouped ? [2000, 1997] : [1000]) {
      const value = "fd0507ec-a7db-45f2-96d7-" + String(suffix).padStart(12, "0");
      fireEvent.change(id("choice"), { target: { value } });
      if (grouped) click("add");
    }
    click("preview");
    await shown("projection");
    if (grouped) click("public-2");
    click(grouped ? "public-1" : "public");
    expect(id("allow")).toBeEnabled();
  }

  it.each(["hidden", "permission", "vault", "subscription", "run", "task", "dispatch", "slot"])(
    "forgets checked names and blocks stale events after brief %s loss", async (reason) => {
      await consent();
      const approve = id("allow");
      const reads = requests("history").length;
      act(() => {
        interrupt(reason, capability);
        approve.click();
      });
      expect(absent("projection")).toBeNull();
      expect(absent("history")).toBeNull();
      expect(id("open")).toBeDisabled();
      expect(requests("history")).toHaveLength(reads);
      expect(requests("check")).toHaveLength(0);
      expect(requests(command)).toHaveLength(0);
      expect(requests("dismiss")).toHaveLength(1);
      click("refresh");
      await waitFor(() => expect(id("open")).toBeEnabled());
      click("open");
      expect(await shown("choice")).toHaveValue("");
    }
  );

  it("offers history but no new disclosure after the original dispatch releases its slot", async () => {
    await consent();
    act(() => fleet.setState((state) => ({
      tasks: state.tasks.map((t) => t.id === "T-141" ? { ...t, slotHeld: false } : t),
    })));
    await shown("history");
    expect(absent("projection")).toBeNull();
    expect(id("open")).toBeDisabled();
    expect(id("refresh")).toBeEnabled();
    expect(requests(command)).toHaveLength(0);
  });

  it("clears the withdrawal and history before an old click can dispatch", async () => {
    await consent();
    click("allow");
    const withdraw = await shown("withdraw");
    act(() => {
      interrupt("subscription", capability);
      withdraw.click();
    });
    expect(requests("cancel")).toHaveLength(0);
    expect(absent("history")).toBeNull();
    expect(absent("withdraw")).toBeNull();
    click("refresh");
    await shown("withdraw");
    click("withdraw");
    await waitFor(() => expect(id("history")).toHaveTextContent("Access withdrawn"));
    expect(requests("cancel")).toHaveLength(1);
  });

  it.each(["check", command, "cancel"])("discards delayed %s across a Vault transition", async (action) => {
    await consent();
    if (action === "cancel") {
      click("allow");
      await shown("withdraw");
    }
    let settle!: () => void;
    const pending = new Promise<void>((resolve) => { settle = resolve; });
    invoke.mockImplementation(async (name, args) => {
      const response = await invokeOrchestration(name, args);
      if (name === endpoint && args.request.profile?.request?.command.type === action) await pending;
      return response;
    });
    click(action === "cancel" ? "withdraw" : "allow");
    await waitFor(() => expect(requests(action)).toHaveLength(1));
    act(() => interrupt("vault", capability));
    expect(absent("projection")).toBeNull();
    expect(absent("history")).toBeNull();
    if (action !== "check") {
      expect(id("refresh")).toBeDisabled();
      expect(id("notice")).toHaveTextContent("The result is uncertain");
    }
    await act(async () => { settle(); });
    expect(id("refresh")).toBeEnabled();
    expect(id("open")).toBeDisabled();
    expect(absent("history")).toBeNull();
    click("refresh");
    if (action === command) await shown("withdraw");
    else await waitFor(() => expect(id("open")).toBeEnabled());
    expect(requests(command)).toHaveLength(action === "check" ? 0 : 1);
    expect(requests("cancel")).toHaveLength(action === "cancel" ? 1 : 0);
  });

  it("does not trust a mismatched expiry or a contradictory withdrawal receipt", async () => {
    await consent("&profileReceiptDrift=1");
    click("allow");
    expect(await shown("notice")).toHaveTextContent("The result is uncertain");
    expect(absent("history")).toBeNull();
    click("refresh");
    await shown("withdraw");
    click("withdraw");
    expect(await shown("notice")).toHaveTextContent("The result is uncertain");
    expect(absent("history")).toBeNull();
    click("refresh");
    await waitFor(() => expect(id("history")).toHaveTextContent("Access withdrawn"));
    expect(requests(command)).toHaveLength(1);
    expect(requests("cancel")).toHaveLength(1);
  });
});
