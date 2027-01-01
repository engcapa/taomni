import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const original = getLocale();
const select = (name: string) => screen.getByTestId("fleet-login-" + name);
const ready = (name: string) => screen.findByTestId("fleet-login-" + name);
const absent = (name: string) => screen.queryByTestId("fleet-login-" + name);
const openEvidence = () => fireEvent.click(select("evidence-active"));
const provider = (value: string) => fireEvent.change(select("provider"), { target: { value } });
beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  setLocale(original);
  window.history.replaceState({}, "", url);
});

const calls = () => invoke.mock.calls.filter(([cmd, args]) => cmd === "orchestration_provider_accounts"
  && args.request.evidence).map(([, args]) => args.request.evidence);

async function launch(pages = "") {
  window.history.replaceState({}, "", "/?fleetFixture=account-limits&accountEvidence=1&responseUsage=1"
    + "&responsesCache=split&responsesService=mixed&responseComparison=none&responseEstimate=windows" + pages);
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("fleet-settings-btn"));
  provider("codex");
  fireEvent.click(await ready("read"));
  await ready("evidence-active");
  expect(calls()).toEqual([]);
}

function withdraw(reason: string) {
  const { capabilities, subscriptionId } = fleet.getState();
  if (reason === "hidden") {
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    document.dispatchEvent(new Event("visibilitychange"));
    hidden.mockReturnValue(false);
    document.dispatchEvent(new Event("visibilitychange"));
  }
  if (reason === "grant") {
    fleet.setState({ capabilities: capabilities.filter((name) => name !== "provider.accountEvidence") });
    fleet.setState({ capabilities });
  }
  if (reason === "subscription") {
    fleet.setState({ subscriptionId: "changed" });
    fleet.setState({ subscriptionId });
  }
  if (reason === "settings") {
    fleet.setState({ settingsOpen: false });
    fleet.setState({ settingsOpen: true });
  }
  if (reason === "vault") {
    vault.setState({ transitionPending: true });
    vault.setState({ transitionPending: false });
  }
}

for (const reason of ["hidden", "grant", "settings", "subscription", "vault"]) {
  it("retires the whole unlogged estimate and prevents a stale click after same-turn " + reason + " loss", async () => {
    await launch();
    openEvidence();
    await ready("response-estimate");
    const reload = select("evidence-active");
    await act(async () => { withdraw(reason); reload.click(); });
    expect(calls()).toHaveLength(1);
    expect(absent("response-estimate")).toBeNull();
    expect(absent("evidence-account")).toBeNull();
    expect(absent("evidence-list")).toBeNull();
  });

  it("ignores a delayed unlogged estimate after same-turn " + reason + " loss", async () => {
    await launch();
    let finish!: () => void;
    const wait = new Promise<void>((resolve) => { finish = resolve; });
    invoke.mockImplementationOnce(async (cmd, args) => {
      const result = await invokeOrchestration(cmd, args);
      await wait;
      return result;
    });
    openEvidence();
    expect(select("evidence-active")).toBeDisabled();
    await act(async () => { withdraw(reason); finish(); await wait; });
    expect(absent("response-estimate")).toBeNull();
    expect(absent("evidence-error")).toBeNull();
    expect(absent("evidence-account")).toBeNull();
    expect(calls()).toHaveLength(1);
    if (reason === "grant" || reason === "hidden") {
      openEvidence();
      await ready("response-estimate");
      expect(calls()[1].cursor).toBeNull();
    }
  });
}

it("keeps the reviewed amount across unrelated changes without repeating the request", async () => {
  await launch();
  openEvidence();
  await ready("response-estimate");
  act(() => fleet.setState({ capabilities: [...fleet.getState().capabilities, "other"] }));
  expect(select("response-estimate")).toBeVisible();
  expect(calls()).toHaveLength(1);
});

it("accepts only one click before the loading render and drops its cursor after hiding", async () => {
  await launch();
  const button = select("evidence-active");
  await act(async () => { button.click(); button.click(); });
  expect(calls()).toHaveLength(1);
  await ready("response-estimate");
  const next = select("evidence-next");
  await act(async () => { withdraw("hidden"); next.click(); });
  expect(calls()).toHaveLength(1);
  expect(absent("evidence-next")).toBeNull();
  openEvidence();
  await ready("response-estimate");
  expect(calls()[1].cursor).toBeNull();
});

it.each(["repeat", "cursor"])("clears the Codex estimate on nonadjacent %s reuse and requires page one", async (mode) => {
  await launch("&evidencePages=" + mode);
  openEvidence();
  expect(await ready("response-estimate")).toHaveTextContent("The budget hold stays in place");
  expect(select("evidence-count")).toHaveTextContent("1–8 of 25");
  fireEvent.click(select("evidence-next"));
  expect(await ready("evidence-count")).toHaveTextContent("9–16 of 25");
  expect(absent("response-estimate")).toBeNull();
  fireEvent.click(select("evidence-next"));
  expect(await ready("evidence-error")).toHaveTextContent("Could not verify the complete page");
  for (const name of ["evidence-list", "evidence-count", "evidence-next", "response-estimate", "response-windows"]) {
    expect(absent(name)).toBeNull();
  }
  openEvidence();
  expect(await ready("evidence-count")).toHaveTextContent("1–8 of 25");
  expect(select("response-estimate")).toBeVisible();
  expect(calls().map(({ cursor }) => cursor?.offset ?? null)).toEqual([null, 8, 16, null]);
});

it("allows four distinct pages without resending old usage, and starts a fresh history after dismissal", async () => {
  await launch("&evidencePages=complete");
  openEvidence();
  await ready("response-estimate");
  for (const range of ["9–16", "17–24", "25–25"]) {
    fireEvent.click(select("evidence-next"));
    expect(await ready("evidence-count")).toHaveTextContent(range + " of 25");
    expect(absent("response-estimate")).toBeNull();
  }
  expect(absent("evidence-next")).toBeNull();
  fireEvent.click(select("evidence-close"));
  openEvidence();
  expect(await ready("evidence-count")).toHaveTextContent("1–8 of 25");
  expect(select("response-estimate")).toBeVisible();
  expect(calls().map(({ cursor }) => cursor?.offset ?? null)).toEqual([null, 8, 16, 24, null]);
  expect(JSON.stringify(calls())).not.toMatch(/turnRef|gatewayUsage|invoice|Nano/);
});
