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
beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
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
    "response-windows", "response-comparison", "response-budget", "response-summary"]) expect(absent(name)).toBeNull();
}

function attachLogs(comparison = "windows") {
  const logged = new URL(window.location.href);
  logged.searchParams.delete("responseEstimate");
  logged.searchParams.set("responseComparison", comparison);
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

const firstBill = { meteredAtMs: 1, currency: "EUR", revision: "2", totalNano: "1080", budgetNano: "1312" };

it("R2251 separates provisional totals from complete signed turns and reveals cancelling differences", async () => {
  await launch();
  editPage(({ items }) => {
    const { responsesEstimate, ...usage } = items[0].gatewayUsage!;
    items[1] = { ...items[0], turnRef: items[1].turnRef, gatewayUsage: {
      ...usage, responsesEstimate: { referenceNanoUsd: "300" },
    } };
    for (const [i, amount] of ["1563", "1561", "1562", "1562", "1562"].entries()) {
      const invoice = { ...firstBill, budgetNano: amount };
      items[3 + i] = {
        ...items[2], turnRef: items[3 + i].turnRef, records: i === 3 ? 3 : 2, unassignedOnDispatch: i === 4,
        settledNano: amount, invoice: i ? { ...invoice, currency: "USD", totalNano: amount } : invoice,
        gatewayUsage: { ...usage, responsesComparison: {
          agree: 2, different: 0, partial: 0, service: usage.responsesService, ...responsesEstimate,
        } },
      };
    }
  });
  openEvidence();
  const list = await ready("evidence-list");
  const summary = select("response-summary");
  expect(summary).toHaveTextContent("Without local logs · Turns 2 · Requests 4 · Provisional USD 0.000001862");
  expect(summary).toHaveTextContent("Matched logs and prices · 3 of 6 settled turns with signed statements · Requests 6");
  expect(summary).toHaveTextContent("Reference USD 0.000004686 · Budget debit USD 0.000004686");
  expect(summary).toHaveTextContent("Net difference (debit minus reference) · USD 0");
  expect(summary).toHaveTextContent("Above 1 · Below 1 · Equal 1");
  expect(summary).not.toHaveTextContent(/EUR|0\.008/);
  expect(select("page-debits")).toHaveTextContent("Turns 6 · USD 0.00800781");
  const filter = (value: string) => {
    fireEvent.change(select("page-filter"), { target: { value } });
    return [...list.children].map((row) => row.getAttribute("value"));
  };
  expect(filter("compared")).toEqual(["4", "5", "6"]);
  expect(list).toHaveTextContent("EUR 0.00000108");
  expect(filter("variance")).toEqual(["4", "5"]);
  expect(filter("unlogged")).toEqual(["1", "2"]);
  act(() => setLocale("zh-CN"));
  expect(summary).toHaveTextContent("本页 Codex 响应核对");
  expect(summary).toHaveTextContent("高于参考价 1 轮 · 低于 1 轮 · 相同 1 轮");
  expect(calls()).toHaveLength(1);
  fireEvent.click(select("evidence-next"));
  await ready("evidence-count");
  expect(absent("response-summary")).toBeNull();
  expect(absent("page-filter")).toBeNull();
});

it("R2251 replaces an estimate with a successor's signed debit and its later correction to zero", async () => {
  await launch("", "account-rotation");
  editPage(({ items }) => {
    items[0].gatewayUsage!.responsesEstimate = { referenceNanoUsd: "1311" };
  });
  openEvidence();
  await ready("response-estimate");
  expect(select("response-summary")).toHaveTextContent("Provisional USD 0.000001311");
  attachLogs("higher");
  inspectCandidate();
  await ready("response-budget");
  expect(absent("response-summary")).toBeNull();
  editPage(({ items }) => { items[0].invoice = { ...firstBill }; });
  inspectCandidate();
  await ready("response-budget");
  expect(select("response-summary")).toHaveTextContent("Net difference (debit minus reference) · USD +0.000000001");
  expect(select("response-summary")).toHaveTextContent("Reference USD 0.000001311 · Budget debit USD 0.000001312");
  expect(select("response-summary")).not.toHaveTextContent("Provisional");
  editPage(({ items }) => {
    items[0].invoice = { ...firstBill, revision: "3", totalNano: "0", budgetNano: "0" };
    items[0].settledNano = "0";
  });
  openEvidence();
  await ready("response-budget");
  expect(select("response-summary")).toHaveTextContent("Budget debit USD 0");
  expect(select("response-summary")).toHaveTextContent("Net difference (debit minus reference) · USD -0.000001311");
  act(() => withdraw("grant"));
  expect(absent("response-summary")).toBeNull();
});

it("accepts the successor's added statement but rejects a lost invoice from page two", async () => {
  await launch("&evidenceOrigin=missingStatement", "account-rotation");
  attachLogs("higher");
  openEvidence();
  expect(await ready("page-debits")).toHaveTextContent("With a matching signed statement · Turns 1 · USD 0.008");
  expect(select("page-debits")).toHaveTextContent("Without a signed statement · Turns 5 · USD 0.032001312");
  fireEvent.click(select("evidence-next"));
  expect(await ready("evidence-list")).toHaveTextContent("Signed invoice v6");
  fireEvent.click(select("evidence-close"));
  inspectCandidate();
  const matched = "With a matching signed statement · Turns 2 · USD 0.008001312";
  expect(await ready("page-debits")).toHaveTextContent(matched);
  expect(select("page-debits")).toHaveTextContent("Without a signed statement · Turns 4 · USD 0.032");
  expect(select("evidence-list")).toHaveTextContent("Signed invoice v1");
  fireEvent.click(select("evidence-next"));
  await denied();
  inspectCandidate();
  expect(await ready("page-debits")).toHaveTextContent(matched);
  expect(calls().map(({ slotRef, cursor }) => [slotRef[0], cursor?.offset ?? 0]))
    .toEqual([["a", 0], ["a", 8], ["b", 0], ["b", 8], ["b", 0]]);
});

it.each(["missing", "older", "changed"])("keeps a %s signed revision out of local debits after a successor adds a statement", async (fault) => {
  await launch("", "account-rotation");
  openEvidence();
  await ready("response-estimate");
  attachLogs();
  editPage(({ items }) => { items[0].invoice = { ...firstBill }; });
  inspectCandidate();
  expect((await ready("evidence-list")).children[0]).toHaveTextContent("Signed invoice v2");
  expect(select("page-debits")).toHaveTextContent("With a matching signed statement · Turns 2 · USD 0.008001312");
  expect(select("page-debits")).toHaveTextContent("Without a signed statement · Turns 4 · USD 0.032");
  expect(absent("response-estimate")).toBeNull();
  editPage(({ items }) => {
    items[0].invoice = fault === "missing" ? null : { ...firstBill,
      ...(fault === "older" ? { revision: "1" } : { totalNano: "1081" }) };
  });
  openEvidence();
  await denied();
  editPage(({ items }) => {
    const row = items[0];
    row.invoice = { ...firstBill, revision: "5", totalNano: "0", budgetNano: "0" };
    row.settledNano = "0";
  });
  inspectCandidate();
  expect((await ready("evidence-list")).children[0]).toHaveTextContent("Signed invoice v5");
  expect(select("page-debits")).toHaveTextContent("With a matching signed statement · Turns 2 · USD 0.008");
  expect(calls().map(({ slotRef }) => slotRef[0])).toEqual(["a", "b", "a", "b"]);
  expect(JSON.stringify(calls())).not.toMatch(/invoice|revision|meteredAtMs|Nano|turnRef/);
});

it.each(["close", "grant", "hidden"])("discards an invoice check interrupted by %s before publishing its origin", async (reason) => {
  await launch();
  const digest = crypto.subtle.digest.bind(crypto.subtle);
  let started!: () => void;
  const checking = new Promise<void>((resolve) => { started = resolve; });
  let finish!: () => void;
  const pending = new Promise<void>((resolve) => { finish = resolve; });
  vi.spyOn(crypto.subtle, "digest").mockImplementationOnce(async (algorithm, data) => {
    const value = await digest(algorithm, data);
    started();
    await pending;
    return value;
  });
  editPage(({ items }) => {
    delete items[0].gatewayUsage!.responsesEstimate;
    items[0].invoice = firstBill;
  });
  openEvidence();
  await act(async () => { await checking; });
  expect(absent("evidence-list")).toBeNull();
  if (reason === "close") fireEvent.click(select("evidence-close"));
  else act(() => withdraw(reason));
  openEvidence();
  await ready("response-estimate");
  await act(async () => { finish(); await pending; });
  expect(select("response-estimate")).toBeVisible();
  openEvidence();
  expect(await ready("response-estimate")).toBeVisible();
});

it("does not forget an older signed revision when digesting its correction fails", async () => {
  await launch();
  editPage(({ items }) => {
    delete items[0].gatewayUsage!.responsesEstimate;
    items[0].invoice = firstBill;
  });
  openEvidence();
  await ready("evidence-list");
  vi.spyOn(crypto.subtle, "digest").mockRejectedValueOnce(new Error());
  editPage(({ items }) => {
    delete items[0].gatewayUsage!.responsesEstimate;
    items[0].invoice = { ...firstBill, revision: "4" };
  });
  openEvidence();
  await denied();
  openEvidence();
  await denied();
});
