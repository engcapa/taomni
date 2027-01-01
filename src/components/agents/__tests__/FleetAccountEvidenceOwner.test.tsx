import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { AccountPage } from "../../../lib/orchestration/providerAccountEvidence";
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

async function launch(pages = "", fixture = "account-limits") {
  window.history.replaceState({}, "", "/?fleetFixture=" + fixture + "&accountEvidence=1&responseUsage=1"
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

const candidate = () => fireEvent.change(select("choice"), { target: { value: "b".repeat(64) } });
const inspectCandidate = () => fireEvent.click(select("evidence-target"));

function editPage(edit: (page: AccountPage) => void) {
  invoke.mockImplementationOnce(async (cmd, args) => {
    const page = await invokeOrchestration<AccountPage>(cmd, args);
    edit(page);
    return page;
  });
}

async function denied() {
  expect(await ready("evidence-error")).toHaveTextContent("Refresh signed accounts");
  for (const name of ["evidence-list", "evidence-count", "evidence-next", "page-debits", "response-estimate",
    "response-windows", "response-comparison", "response-budget"]) expect(absent(name)).toBeNull();
}

function attachLogs() {
  const logged = new URL(window.location.href);
  logged.searchParams.delete("responseEstimate");
  logged.searchParams.set("responseComparison", "windows");
  window.history.replaceState({}, "", logged);
}

it("refuses the same unlogged turn under a different account after changing the candidate", async () => {
  await launch("&evidenceOrigin=otherAccount");
  openEvidence();
  await ready("response-estimate");
  candidate();
  expect(absent("response-estimate")).toBeNull();
  inspectCandidate();
  await denied();
  expect(select("evidence-account")).toHaveTextContent("b".repeat(16));
  expect(select("active")).toHaveTextContent("a".repeat(16));
  fireEvent.click(select("evidence-close"));
  inspectCandidate();
  await denied();
  openEvidence();
  expect(await ready("response-estimate")).toHaveTextContent("USD 0.000001562");
  expect(calls().map(({ slotRef, cursor }) => [slotRef[0], cursor]))
    .toEqual([["a", null], ["b", null], ["b", null], ["a", null]]);
  expect(JSON.stringify(calls())).not.toMatch(/turnRef|accountAlias|credentialGeneration|instanceAlias|Nano/);
});

it.each(["instance", "credential"])("refuses a changed original %s on page one after a later log", async (field) => {
  await launch();
  openEvidence();
  await ready("response-estimate");
  fireEvent.click(select("evidence-next"));
  await ready("evidence-count");
  attachLogs();
  editPage(({ items }) => {
    if (field === "instance") items[0].instanceAlias = "9".repeat(16);
    else items[0].credentialGeneration = "1";
  });
  openEvidence();
  await denied();
  openEvidence();
  expect(await ready("response-comparison")).toHaveTextContent("Same counts 2");
  expect(select("evidence-list").children[0]).toHaveTextContent("Credential v2");
  expect(absent("response-estimate")).toBeNull();
});

it("does not restore a no-log estimate after a signed invoice, even a correction to zero", async () => {
  await launch();
  openEvidence();
  await ready("response-estimate");
  for (const [revision, totalNano] of [["1", "1562"], ["2", "0"]]) {
    editPage(({ items }) => {
      delete items[0].gatewayUsage!.responsesEstimate;
      items[0].invoice = { revision, meteredAtMs: 1, currency: "USD", totalNano, budgetNano: totalNano };
    });
    openEvidence();
    expect((await ready("evidence-list")).children[0]).toHaveTextContent("Signed invoice v" + revision);
    expect(absent("response-estimate")).toBeNull();
  }
  openEvidence();
  await denied();
});

it("allows a successor login on the same account to see the original credential and a late log", async () => {
  await launch("", "account-rotation");
  openEvidence();
  await ready("response-estimate");
  expect(select("evidence-list").children[2]).not.toHaveTextContent("another credential");
  inspectCandidate();
  await ready("response-estimate");
  expect(select("evidence-list").children[2]).toHaveTextContent("another credential");
  expect(select("evidence-list").children[0]).toHaveTextContent("Credential v2");
  attachLogs();
  inspectCandidate();
  expect(await ready("response-comparison")).toHaveTextContent("Same counts 2");
  expect(select("response-reference")).toHaveTextContent("USD 0.000001311");
  expect(absent("response-estimate")).toBeNull();
  expect(calls().map(({ slotRef }) => slotRef[0])).toEqual(["a", "b", "b"]);
});

it("rejects more origins than the ledger reports and recovers through a fresh signed inventory", async () => {
  await launch();
  openEvidence();
  await ready("response-estimate");
  fireEvent.click(select("evidence-next"));
  await ready("evidence-count");
  const substitute = ({ items }: AccountPage) => { items[0].turnRef = "e".repeat(64); };
  editPage(substitute);
  openEvidence();
  await denied();
  fireEvent.click(select("read"));
  await ready("evidence-active");
  editPage(substitute);
  openEvidence();
  expect(await ready("response-estimate")).toBeVisible();
  expect(calls().map(({ cursor }) => cursor?.offset ?? null)).toEqual([null, 8, null, null]);
});

it.each(["hidden", "grant"])("clears origin checks when the evidence becomes unavailable due to %s", async (reason) => {
  await launch();
  openEvidence();
  await ready("response-estimate");
  act(() => withdraw(reason));
  expect(absent("response-estimate")).toBeNull();
  editPage(({ items }) => { items[0].credentialGeneration = "1"; });
  openEvidence();
  expect((await ready("evidence-list")).children[0]).toHaveTextContent("Credential v1");
});

it("does not register a late origin from a read dismissed before the response", async () => {
  await launch();
  let finish!: () => void;
  const wait = new Promise<void>((resolve) => { finish = resolve; });
  invoke.mockImplementationOnce(async (cmd, args) => {
    const page = await invokeOrchestration<AccountPage>(cmd, args);
    page.items[0].credentialGeneration = "1";
    await wait;
    return page;
  });
  openEvidence();
  fireEvent.click(select("evidence-close"));
  await act(async () => { finish(); await wait; });
  expect(absent("evidence-list")).toBeNull();
  openEvidence();
  expect((await ready("evidence-list")).children[0]).toHaveTextContent("Credential v2");
});
