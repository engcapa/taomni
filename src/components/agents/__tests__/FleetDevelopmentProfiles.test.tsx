import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { useSessionStore as sessions } from "../../../stores/sessionStore";
import { devProfileFixture } from "../../../stubs/commands/orchestrationDevProfiles";
import { FleetDevelopmentProfiles } from "../FleetDevelopmentProfiles";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const locale = getLocale();
const url = location.href;
const target = { generation: "g", subscriptionId: "sub" };
const id = (name: string) => screen.getByTestId("fleet-dev-" + name);
const see = (name: string) => screen.findByTestId("fleet-dev-" + name);
const absent = (name: string) => expect(screen.queryByTestId("fleet-dev-" + name)).toBeNull();
const fill = (name: string, value: string) => fireEvent.change(id(name), { target: { value } });
const click = (name: string) => fireEvent.click(id(name));
const calls = () => invoke.mock.calls.map(([, args]) => args.request.profile);
const actions = () => calls().map((profile) => profile.type);
const refresh = vi.fn(async () => undefined);

beforeEach(() => {
  setLocale("en");
  const state = { generation: target.generation };
  window.history.replaceState({}, "", "/?fleetFixture=dev-profiles");
  fleet.setState({ ...fleet.getInitialState(), connected: true, loading: false, windowLabel: "main",
    ...target, capabilities: ["session.devBrowser"] }, true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked", requiresUnlock: false }, true);
  sessions.setState({ ...sessions.getInitialState(), loaded: true, loadSessions: refresh }, true);
  refresh.mockClear();
  invoke.mockReset().mockImplementation((cmd: string, args: Record<string, unknown>) => {
    expect(cmd).toBe("orchestration_browser_session");
    return devProfileFixture(args, state);
  });
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  window.history.replaceState({}, "", url);
  setLocale(locale);
  fleet.setState(fleet.getInitialState(), true);
  sessions.setState(sessions.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
});

function open() {
  render(<FleetDevelopmentProfiles />);
  id("open").focus();
  click("open");
  expect(id("name")).toHaveFocus();
  expect(invoke).not.toHaveBeenCalled();
}

function enter() {
  fill("name", "Atlas");
  fill("port", "5173");
}

async function review() {
  enter();
  click("review");
  await see("preview");
  expect(id("save")).toBeDisabled();
  expect(id("consent")).not.toBeChecked();
  expect(id("close")).toHaveFocus();
}

it("validates the main-window inputs, preserves IME and returns focus after cancellation", async () => {
  open();
  expect(id("scope")).toHaveTextContent("will not open the address");
  click("review");
  expect(id("name")).toHaveFocus();
  expect(id("name")).toHaveAttribute("aria-invalid", "true");
  fill("name", "Atlas");
  fill("port", "08080");
  click("review");
  expect(id("port")).toHaveFocus();
  fill("port", "5173");
  expect(id("port")).toHaveFocus();
  for (const modifiers of [{ isComposing: true }, { keyCode: 229 }, { repeat: true }, { metaKey: true }, { ctrlKey: true }]) {
    fireEvent.keyDown(id("port"), { key: "Enter", ...modifiers });
  }
  expect(invoke).not.toHaveBeenCalled();
  fireEvent.keyDown(id("port"), { key: "Enter" });
  expect(await see("preview")).toHaveTextContent("http://127.0.0.1:5173/");
  expect(id("preview").querySelector("a")).toBeNull();
  click("consent");
  expect(id("save")).toBeEnabled();
  click("back");
  expect(await see("name")).toHaveValue("Atlas");
  expect(id("port")).toHaveValue("5173");
  expect(id("name")).toHaveFocus();
  click("review");
  await see("preview");
  expect(id("save")).toBeDisabled();
  fireEvent.keyDown(id("close"), { key: "Escape" });
  await waitFor(() => absent("modal"));
  expect(id("open")).toHaveFocus();
  expect(actions()).toEqual(["session.create", "dismiss", "session.create", "dismiss"]);
});

it("requires a separate get to duplicate and will not certify a save from the preview renderer", async () => {
  open();
  click("history");
  const select = await see("choice");
  expect(select).toHaveFocus();
  expect(id("get")).toBeDisabled();
  expect(select).toHaveTextContent("Dev · Local demo");
  expect(select.querySelector("option:nth-child(3)")).toBeDisabled();
  expect(id("modal")).not.toHaveTextContent("http://127.0.0.1:5173/");
  click("next");
  await waitFor(() => absent("next"));
  expect(id("choice")).not.toHaveTextContent("Local demo");
  expect(id("get")).toBeDisabled();
  click("history");
  await waitFor(() => expect(id("choice")).toHaveTextContent("Local demo"));
  fill("choice", "10000000-0000-4000-8000-000000000001");
  click("get");
  expect(await see("original")).toHaveTextContent("http://127.0.0.1:5173/");
  expect(id("port")).toBeDisabled();
  fill("name", "LOCAL DEMO");
  click("review");
  expect(id("error")).toHaveTextContent("Check the label");
  fill("name", "本机预览");
  click("review");
  await see("preview");
  expect(calls().at(-1)).not.toHaveProperty("port");
  expect(id("save")).toHaveTextContent("Save copy");
  act(() => setLocale("zh-CN"));
  expect(id("save")).toHaveTextContent("保存副本");
  click("consent");
  click("save");
  expect(await see("uncertain")).toHaveTextContent("无法核实保存结果");
  absent("save");
  absent("review");
  expect(actions()).toEqual(["session.list", "session.list", "session.list", "session.get", "session.duplicate", "confirm"]);
  expect(refresh).not.toHaveBeenCalled();
});

it("sends only the one bound decision and refreshes the normal library on exact readback", async () => {
  open();
  await review();
  const response = await invoke.mock.results[0].value;
  const { operationId, review: ticket, action, entry } = response;
  invoke.mockResolvedValueOnce({ ...target, status: "saved", review: ticket, opened: false, overwroteExisting: false,
    profile: { operationId, originalOperationId: null, action, entry, source: "1".repeat(64), authorizedAtMs: Date.now() } });
  click("consent");
  click("save");
  expect(await see("receipt")).toHaveTextContent("No page was opened");
  expect(id("receipt")).toHaveTextContent("Dev · Atlas");
  expect(calls()[1]).toEqual({ type: "confirm", operationId, action, review: ticket, developmentOnly: true, confirmed: true });
  expect(refresh).toHaveBeenCalledTimes(1);
  expect(sessions.getState().selectedSessionId).toBeNull();
  absent("consent");
  absent("save");
  click("new");
  expect(id("name")).toHaveValue("");
  expect(id("port")).toHaveValue("");
});

it.each(["epoch", "subscription", "vault", "permission", "generation", "connection", "window"])(
  "clears old approval after a change to %s without using it on the next owner", async (change) => {
    open();
    await review();
    click("consent");
    act(() => {
      if (change === "epoch") vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 });
      else if (change === "subscription") fleet.setState({ subscriptionId: "new" });
      else if (change === "vault") vault.setState({ transitionPending: true });
      else if (change === "permission") fleet.setState({ capabilities: ["run.plan"] });
      else if (change === "generation") fleet.setState({ generation: "alternate" });
      else if (change === "connection") fleet.setState({ connected: false });
      else fleet.setState({ windowLabel: "side" });
    });
    absent("modal");
    absent("save");
    expect(actions()).toEqual(["session.create"]);
    expect(refresh).not.toHaveBeenCalled();
  });

it("returns to the original editor on expiry and excludes a late result from the next request", async () => {
  open();
  vi.useFakeTimers();
  enter();
  await act(async () => { click("review"); });
  click("consent");
  await act(async () => { await vi.advanceTimersByTimeAsync(86_000); });
  expect(id("error")).toHaveTextContent("approval expired");
  expect(id("name")).toHaveValue("Atlas");
  absent("save");
  let resolve!: (value: unknown) => void;
  invoke.mockReturnValueOnce(new Promise((done) => { resolve = done; }));
  click("review");
  expect(id("review")).toBeDisabled();
  await act(async () => { await vi.advanceTimersByTimeAsync(15_100); });
  expect(id("error")).toHaveTextContent("could not be verified");
  await act(async () => { resolve(await invoke.mock.results[0].value); });
  absent("save");
  absent("preview");
  expect(actions()).not.toContain("confirm");
});
