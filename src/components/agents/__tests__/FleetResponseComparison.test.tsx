import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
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
const comparison = "response-comparison";
const openEvidence = () => fireEvent.click(select("evidence-active"));
const provider = (value: string) => fireEvent.change(select("provider"), { target: { value } });
const service = { default: 0, flex: 0, scale: 0, priority: 1, fast: 0, ultrafast: 0, auto: 0 };
const agreed = { agree: 1, partial: 0, different: 1, service };

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vault.setState(vault.getInitialState(), true);
  setLocale(original);
  window.history.replaceState({}, "", url);
});

async function inspect(mode = "contrast", source = "codex") {
  window.history.replaceState({}, "", "/?fleetFixture=account-limits&accountEvidence=1&responseUsage=1"
    + "&responsesCache=split&responsesService=mixed&responseComparison=" + mode);
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("fleet-settings-btn"));
  fireEvent.click(await ready("read"));
  await ready("active");
  if (source !== "claude-code") {
    provider(source);
    fireEvent.click(await ready("read"));
    await ready("evidence-active");
  }
  expect(absent(comparison)).toBeNull();
}

function patch(value: unknown, turn = {}, fields = {}) {
  invoke.mockImplementationOnce(async (cmd, args) => {
    const page = await invokeOrchestration<AccountPage>(cmd, args);
    const row = page.items[0];
    Object.assign(row, turn);
    Object.assign(row.gatewayUsage!, { responsesComparison: value }, fields);
    return page;
  });
}

it("shows only matching service declarations in the comparison and clears them on a Vault lock", async () => {
  await inspect();
  openEvidence();
  const view = await ready(comparison);
  expect(view).toHaveTextContent("Same counts 1 · Different 1 · Incomplete 0 · Unpaired 0");
  expect(view).toHaveTextContent("Default 0 · Flex 0 · Scale 0 · Priority 1");
  expect(view).toHaveTextContent("Check the original session and signed statement");
  expect(select("response-service")).toHaveTextContent("Default 1");
  expect(select("evidence-list")).toHaveTextContent("Input tokens · 83 · Output tokens · 11");
  act(() => setLocale("zh-CN"));
  expect(view).toHaveTextContent("计数一致 1 · 不一致 1 · 数据不全 0 · 未配对 0");
  expect(view).toHaveTextContent("请核对原会话和签名账单。未调整费用。");
  act(() => vault.setState({ state: "locked" }));
  await waitFor(() => expect(absent(comparison)).toBeNull());
  expect(absent("response-service")).toBeNull();
});

it("keeps partial and missing matches separate and removes the evidence on provider change", async () => {
  await inspect("partial");
  openEvidence();
  expect(await ready(comparison)).toHaveTextContent("Same counts 1 · Different 0 · Incomplete 1 · Unpaired 0");
  expect(select(comparison)).toHaveTextContent("Matching counts do not verify a charge");
  provider("claude-code");
  await waitFor(() => expect(absent(comparison)).toBeNull());
});

it("drops the entire account page when the compared subset is not supported by the turn or reported service totals", async () => {
  await inspect();
  for (const bad of [
    null, undefined, {}, { ...agreed, responseId: "hidden" }, { ...agreed, agree: -1 },
    { ...agreed, agree: 0.5 }, { ...agreed, different: "1" }, { ...agreed, different: 2 },
    { ...agreed, partial: 1, different: 0 }, { ...agreed, service: undefined },
    { ...agreed, service: { ...service, auto: 1 } },
    { ...agreed, service: { ...service, priority: 0, fast: 1 } },
    { ...agreed, service: { ...service, tier: "extra" } },
    { agree: 0, partial: 0, different: 0 }, { agree: 1, partial: 0, different: 0 },
  ]) {
    patch(bad);
    openEvidence();
    await ready("evidence-error");
    expect(absent("evidence-list")).toBeNull();
    expect(absent(comparison)).toBeNull();
  }
  for (const turn of [{ records: 1 }, { bound: false, records: 0 }]) {
    patch(agreed, turn);
    openEvidence();
    await ready("evidence-error");
    expect(absent(comparison)).toBeNull();
  }
  patch({ ...agreed, different: 0 });
  openEvidence();
  expect(await ready(comparison)).toHaveTextContent("Incomplete 0 · Unpaired 1");
});

it("rejects even numerically consistent Codex comparisons on another provider", async () => {
  await inspect("contrast", "claude-code");
  patch({ agree: 0, partial: 0, different: 1 }, { records: 1 });
  openEvidence();
  await ready("evidence-error");
  expect(absent("evidence-list")).toBeNull();
});

it("does not insert a missing service declaration into a consistent pair", async () => {
  await inspect();
  patch({ agree: 1, different: 0, partial: 0 }, {}, { responsesService: { ...service } });
  openEvidence();
  const view = await ready(comparison);
  expect(view).toHaveTextContent("Same counts 1 · Different 0 · Incomplete 0 · Unpaired 1");
  expect(view).not.toHaveTextContent("Gateway tiers");
});

const reference = "response-reference";
const priced = {
  agree: 2, partial: 0, different: 0,
  service: { ...service, default: 1 }, referenceNanoUsd: "1311",
};

it("keeps the exact signed response estimate separate from charges and clears it on Vault lock", async () => {
  await inspect("priced");
  openEvidence();
  const view = await ready(reference);
  expect(view).toHaveTextContent("USD 0.000001311");
  expect(view).toHaveTextContent("The budget hold and statement are unchanged");
  expect(select(comparison)).toHaveTextContent("Same counts 2");
  act(() => setLocale("zh-CN"));
  expect(view).toHaveTextContent("0.000001311 美元");
  expect(view).toHaveTextContent("预算预留和账单均未更改");
  act(() => vault.setState({ state: "locked" }));
  await waitFor(() => expect(absent(reference)).toBeNull());
});

it("distinguishes a verified zero from an unavailable price and drops it on provider change", async () => {
  await inspect("unpriced");
  openEvidence();
  expect(await ready(reference)).toHaveTextContent("No estimate available");
  expect(select(reference)).not.toHaveTextContent("USD 0");
  patch({ ...priced, referenceNanoUsd: "0" });
  openEvidence();
  await waitFor(() => expect(select(reference)).toHaveTextContent("USD 0."));
  expect(select(reference)).not.toHaveTextContent("No estimate available");
  provider("claude-code");
  await waitFor(() => expect(absent(reference)).toBeNull());
});

it("rejects a subtotal, incomplete service coverage, malformed money and prices beyond the signed cap", async () => {
  await inspect("badPrice");
  openEvidence();
  await ready("evidence-error");
  for (const bad of [
    ...[undefined, null, 1, "00", "-1", "1.3", "1e3", "94000000001"].map((referenceNanoUsd) => ({ ...priced, referenceNanoUsd })),
    { ...priced, agree: 1, different: 1, service },
    { ...priced, agree: 1, service }, { ...priced, service },
    { ...priced, catalogId: "private" }, { ...priced, service: undefined },
  ]) {
    patch(bad);
    openEvidence();
    await ready("evidence-error");
    expect(absent(reference)).toBeNull();
    expect(absent("evidence-list")).toBeNull();
  }
  for (const incomplete of [service, { ...service, auto: 1 }]) {
    patch({ ...priced, service: incomplete }, {}, { responsesService: incomplete });
    openEvidence();
    await ready("evidence-error");
    expect(absent("evidence-list")).toBeNull();
  }
  patch({ ...priced, referenceNanoUsd: "94000000000" });
  openEvidence();
  expect(await ready(reference)).toHaveTextContent("USD 94.");
});

const budget = "response-budget";
const settledTurn = { status: "settled", heldScopes: 0, maxHoldNano: null, invoice: null };

it.each([
  ["equal", "matches this estimate", "与估算一致"],
  ["higher", "USD 0.000000001 above", "多 0.000000001 美元"],
  ["lower", "USD 0.000001311 below", "少 0.000001311 美元"],
])("compares one %s budget debit with the signed reference without treating it as the invoice", async (mode, en, zh) => {
  await inspect(mode);
  openEvidence();
  const delta = await ready(budget);
  expect(delta).toHaveTextContent(en);
  expect(delta).toHaveTextContent("Check the provider statement for the actual charge");
  expect(select(reference)).toHaveTextContent("0.000001311");
  act(() => setLocale("zh-CN"));
  expect(delta).toHaveTextContent(zh);
  expect(delta).toHaveTextContent("实际收费请以供应方账单为准");
  act(() => vault.setState({ state: "locked" }));
  await waitFor(() => expect(absent(budget)).toBeNull());
});

it("never compares a signed settlement on hold or a released reservation as a zero debit", async () => {
  await inspect("priced");
  openEvidence();
  expect(await ready(budget)).toHaveTextContent("no final budget debit yet");
  expect(select("evidence-list")).toHaveTextContent("Signed settlement USD 0.125");
  patch(priced, { ...settledTurn, status: "released", settledNano: null });
  openEvidence();
  await ready("evidence-error");
  expect(absent(budget)).toBeNull();
  // An unsigned reservation belongs to a different turn.
  const unsigned = { ...settledTurn, turnRef: "f".repeat(64) };
  patch(priced, { ...unsigned, status: "released", settledNano: null });
  openEvidence();
  await waitFor(() => expect(select(budget)).toHaveTextContent("The hold was released"));
  expect(select(budget)).not.toHaveTextContent("below");
  patch({ ...priced, referenceNanoUsd: "0" }, { ...unsigned, settledNano: "0" });
  openEvidence();
  await waitFor(() => expect(select(budget)).toHaveTextContent("matches this estimate"));
});

it("preserves the exact one-nano difference above Number.MAX_SAFE_INTEGER and drops invalid comparison pages", async () => {
  await inspect("equal");
  const large = { ...priced, referenceNanoUsd: "9007199254740992" };
  patch(large, { ...settledTurn, settledNano: "9007199254740993" }, { inputTokens: 12_000_000 });
  openEvidence();
  expect(await ready(budget)).toHaveTextContent("USD 0.000000001 above");
  patch(priced, { ...settledTurn, settledNano: "00" });
  openEvidence();
  await ready("evidence-error");
  expect(absent(budget)).toBeNull();
  expect(absent(reference)).toBeNull();
});

const windows = "response-windows";
const earlier = { requests: 1, referenceNanoUsd: "1060" };
const later = { requests: 1, referenceNanoUsd: "251" };

it("shows the chronological signed windows without replacing the original debit or displaying private keys", async () => {
  await inspect("windows");
  openEvidence();
  const details = await ready(windows);
  expect(details).toHaveTextContent("2 signed price windows");
  expect(details.querySelectorAll("li")).toHaveLength(2);
  expect(details.querySelectorAll("li")[0]).toHaveTextContent("USD 0.00000106");
  expect(details.querySelectorAll("li")[1]).toHaveTextContent("USD 0.000000251");
  expect(select(reference)).toHaveTextContent("USD 0.000001311");
  expect(select(budget)).toHaveTextContent("USD 0.000000001 above");
  expect(details.textContent).not.toContain("signed:");
  act(() => setLocale("zh-CN"));
  expect(details).toHaveTextContent("2 个签名价格窗口");
  expect(details).toHaveTextContent("0.000000251 美元");
  provider("claude-code");
  expect(absent(windows)).toBeNull();
  expect(absent(reference)).toBeNull();
});

it("rejects incomplete or mismatched window counts, unexpected fields and altered subtotals before rendering the page", async () => {
  await inspect("priced");
  for (const referenceWindows of [
    undefined, null, {}, [], [earlier], [earlier, later, later], [earlier, null],
    [earlier, { ...later, requests: 0 }], [earlier, { ...later, requests: 1.5 }],
    [earlier, { ...later, requests: 2 }], [earlier, { ...later, requests: "1" }],
    [earlier, { ...later, referenceNanoUsd: "0251" }], [earlier, { ...later, referenceNanoUsd: "250" }],
    [earlier, { ...later, referenceNanoUsd: 251 }], [earlier, { ...later, windowId: 3 }],
    [{ ...earlier, afterUnusedRefresh: true }, later], [earlier, { ...later, afterUnusedRefresh: false }],
    [earlier, { ...later, afterUnusedRefresh: "true" }], [earlier, { ...later, afterUnusedRefresh: null }],
    [earlier, { ...later, afterUnusedRefresh: true, issuer: "private" }],
    [{ ...earlier, afterIssuerChange: true }, later], [earlier, { ...later, afterIssuerChange: null }],
    [earlier, { ...later, afterIssuerChange: false }], [earlier, { ...later, afterIssuerChange: 1 }],
    [earlier, { ...later, afterIssuerChange: true, issuer: "private" }],
  ]) {
    patch({ ...priced, referenceWindows });
    openEvidence();
    await ready("evidence-error");
    expect(absent("evidence-list")).toBeNull();
    expect(absent(reference)).toBeNull();
    expect(absent(windows)).toBeNull();
  }
  patch({ agree: 2, different: 0, partial: 0, service: priced.service, referenceWindows: [earlier, later] });
  openEvidence();
  await ready("evidence-error");
  expect(absent(windows)).toBeNull();
});

it("distinguishes a verified zero subtotal and removes the entire breakdown on Vault lock", async () => {
  await inspect("priced");
  patch({ ...priced, referenceWindows: [
    { requests: 1, referenceNanoUsd: "0" }, { requests: 1, referenceNanoUsd: "1311" },
  ] });
  openEvidence();
  const details = await ready(windows);
  expect(details.querySelectorAll("li")[0]).toHaveTextContent("USD 0");
  act(() => vault.setState({ state: "locked" }));
  await waitFor(() => expect(absent(windows)).toBeNull());
  expect(absent(reference)).toBeNull();
});

it("keeps single window quotes unchanged and hides invalid multi-window browser evidence", async () => {
  await inspect("badWindows");
  openEvidence();
  await ready("evidence-error");
  expect(absent(windows)).toBeNull();
  patch(priced);
  openEvidence();
  await ready(reference);
  expect(absent(windows)).toBeNull();
});

const estimateId = "response-estimate";
const provisional = {
  referenceNanoUsd: "1562",
  referenceWindows: [{ requests: 1, referenceNanoUsd: "1311" }, { requests: 1, referenceNanoUsd: "251" }],
};

async function unlogged(mode = "windows") {
  vault.setState({ state: "unlocked" });
  await inspect("none&responseEstimate=" + mode);
}

function reviseEstimate(amount: unknown, turn = {}, counts = {}) {
  invoke.mockImplementationOnce(async (cmd, args) => {
    const page = await invokeOrchestration<AccountPage>(cmd, args);
    const row = page.items[0];
    Object.assign(row, turn);
    Object.assign(row.gatewayUsage!, { responsesEstimate: amount }, counts);
    return page;
  });
}

it("keeps the unlogged total and signed windows apart from debit, invoice and matched records", async () => {
  await unlogged();
  openEvidence();
  const value = await ready(estimateId);
  expect(value).toHaveTextContent("Provisional estimate without a local log · USD 0.000001562");
  expect(value).toHaveTextContent("The budget hold stays in place");
  expect(value).toHaveTextContent("USD 0.000001311");
  expect(value).toHaveTextContent("USD 0.000000251");
  expect(select("evidence-list")).toHaveTextContent("Largest hold on one budget · USD 0.125");
  for (const id of [comparison, reference, "response-budget"]) expect(absent(id)).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(value).toHaveTextContent("无本机日志的暂估金额为 0.000001562 美元");
  expect(value).toHaveTextContent("预算预留仍然冻结");
  fireEvent.click(select("evidence-next"));
  expect(await ready("evidence-list")).toHaveTextContent("v6");
  expect(absent(estimateId)).toBeNull();
  expect(absent("response-windows")).toBeNull();
});

it("keeps a reserved zero separate from a missing quote and replaces it with late log evidence", async () => {
  await unlogged("single");
  reviseEstimate({ referenceNanoUsd: "0" }, { status: "reserved" });
  openEvidence();
  expect(await ready(estimateId)).toHaveTextContent("USD 0.");
  expect(absent("response-windows")).toBeNull();
  invoke.mockImplementationOnce(async (cmd, args) => {
    const page = await invokeOrchestration<AccountPage>(cmd, args);
    const row = page.items[0];
    delete row.gatewayUsage!.responsesEstimate;
    row.records = 2;
    row.gatewayUsage!.responsesComparison = priced;
    return page;
  });
  openEvidence();
  expect(await ready(reference)).toHaveTextContent("USD 0.000001311");
  expect(absent(estimateId)).toBeNull();
});

it("refuses unproven holds, incomplete usage, disputed attribution, auto tiers and malformed prices", async () => {
  await unlogged("invalid");
  const reject = async () => {
    openEvidence();
    await ready("evidence-error");
    expect(absent("evidence-list")).toBeNull();
    expect(absent(estimateId)).toBeNull();
  };
  await reject();
  for (const turn of [
    { records: 1 }, { bound: false }, { unassignedOnDispatch: true },
    { status: "released", heldScopes: 0, maxHoldNano: null },
    { status: "settled", heldScopes: 0, maxHoldNano: null, settledNano: "1562" },
    { status: "mixed", heldScopes: 1 },
    { invoice: { meteredAtMs: 1, currency: "USD", revision: "1", budgetNano: "1", totalNano: "1" } },
  ]) {
    reviseEstimate(provisional, turn);
    await reject();
  }
  for (const counts of [
    { responsesComparison: priced }, { responsesCache: undefined }, { cacheRead: null }, { reasoning: null },
    { responsesService: service }, { responsesService: { ...service, auto: 1 } },
    { responsesService: undefined }, { measured: 1 }, { reasoning: 12 },
  ]) {
    reviseEstimate(provisional, {}, counts);
    await reject();
  }
  for (const value of [
    null, undefined, {}, { ...provisional, operationId: "private" },
    ...["01", "-1", "1e2", "94000000001", null, 4].map((referenceNanoUsd) => ({ referenceNanoUsd })),
    ...[undefined, [], null, [provisional.referenceWindows[0]],
      [{ requests: 2, referenceNanoUsd: "1311" }, provisional.referenceWindows[1]],
      [{ requests: 1, referenceNanoUsd: "1311", windowId: 1 }, provisional.referenceWindows[1]],
    ].map((referenceWindows) => ({ ...provisional, referenceWindows })),
  ]) {
    reviseEstimate(value);
    await reject();
  }
  reviseEstimate(provisional);
  openEvidence();
  expect(await ready(estimateId)).toBeVisible();
});

it.each(["provider.accounts", "provider.accountEvidence", "empty", "lock", "epoch", "subscription", "window"])(
  "withdraws the estimate immediately and rejects late results after losing %s", async (loss) => {
    await unlogged();
    openEvidence();
    await ready(estimateId);
    let finish!: () => void;
    const wait = new Promise<void>((resolve) => { finish = resolve; });
    invoke.mockImplementationOnce(async (cmd, args) => {
      const result = await invokeOrchestration<AccountPage>(cmd, args);
      await wait;
      return result;
    });
    openEvidence();
    expect(absent(estimateId)).toBeNull();
    act(() => {
      if (loss === "empty") vault.setState({ state: "empty" });
      else if (loss === "lock") vault.setState({ transitionPending: true });
      else if (loss === "epoch") vault.setState({ securityEpoch: 30 });
      else if (loss === "subscription") fleet.setState({ subscriptionId: "other" });
      else if (loss === "window") fleet.setState({ windowLabel: "detached" });
      else fleet.setState({ capabilities: fleet.getState().capabilities.filter((v) => v !== loss) });
    });
    await act(async () => { finish(); await wait; });
    expect(absent("evidence-list")).toBeNull();
    expect(absent(estimateId)).toBeNull();
    expect(absent("evidence-error")).toBeNull();
  },
);

it("rejects an unlogged estimate before the Vault has been unlocked", async () => {
  await inspect("none&responseEstimate=single");
  openEvidence();
  await ready("evidence-error");
  expect(absent("evidence-list")).toBeNull();
});

it.each(["logged", "unlogged"])("explains a verified unused refresh without a phantom subtotal on a %s turn", async (mode) => {
  if (mode === "logged") await inspect("unused");
  else await unlogged("unused");
  openEvidence();
  const details = await ready(windows);
  const parts = details.querySelectorAll("li");
  expect(parts).toHaveLength(2);
  expect(parts[0]).not.toHaveTextContent("No requests from this turn");
  expect(parts[1]).toHaveTextContent("No requests from this turn used the verified prices");
  expect(parts[1]).toHaveTextContent("Requests · 1 · USD 0.000000251");
  if (mode === "logged") {
    expect(select(reference)).toHaveTextContent("USD 0.000001311");
    expect(select(budget)).toHaveTextContent("USD 0.000000001 above");
    expect(absent(estimateId)).toBeNull();
  } else {
    expect(select(estimateId)).toHaveTextContent("USD 0.000001562");
    expect(select(estimateId)).toHaveTextContent("The budget hold stays in place");
    expect(absent(budget)).toBeNull();
  }
  act(() => setLocale("zh-CN"));
  expect(select("unused-refresh")).toHaveTextContent("本回合没有请求使用这些价格");
  provider("claude-code");
  expect(absent("unused-refresh")).toBeNull();
});

it.each(["logged", "unlogged", "logged chain", "unlogged chain"])("shows the issuer history for %s", async (mode) => {
  const chain = mode.endsWith(" chain");
  const logged = mode.startsWith("logged");
  await (logged ? inspect : unlogged)(chain ? "chain" : "handover");
  openEvidence();
  const parts = (await ready(windows)).querySelectorAll("li");
  expect(parts).toHaveLength(2);
  expect(parts[0]).not.toHaveTextContent("price issuer");
  expect(parts[1]).toHaveTextContent(chain ? "2 changes of price issuer" : "The price issuer changed before this window.");
  expect(parts[1]).toHaveTextContent("USD 0.000000251");
  expect(screen.queryByTestId("fleet-login-unused-refresh") !== null).toBe(!logged || chain);
  expect(select(logged ? budget : estimateId)).toHaveTextContent(logged ? "USD 0.000000001 above" : "The budget hold stays in place");
  act(() => setLocale("zh-CN"));
  expect(select("issuer-change")).toHaveTextContent(chain ? "签发方发生了 2 次变更" : "从这个窗口起，价格由新的签发方提供");
  act(() => vault.setState({ state: "locked" }));
  expect(absent("issuer-change")).toBeNull();
});

it.each([
  ["additional turn records", { records: 3 }],
  ["unassigned dispatch usage", { unassignedOnDispatch: true }],
  ["both gaps", { records: 3, unassignedOnDispatch: true }],
] as const)("does not compare a whole settlement against the gateway subset with %s", async (_name, missing) => {
  await inspect("higher");
  patch(priced, missing);
  openEvidence();
  expect(await ready(reference)).toHaveTextContent("0.000001311");
  expect(select("evidence-list")).toHaveTextContent("0.000001312");
  expect(absent(budget)).toBeNull();
  expect(select(comparison)).not.toHaveTextContent("above this estimate");
  expect(select(comparison)).toHaveTextContent("cannot compare the full turn");
  act(() => setLocale("zh-CN"));
  expect(select(comparison)).toHaveTextContent("无法比较整轮入账");
  fireEvent.click(select("evidence-next"));
  await waitFor(() => expect(absent(comparison)).toBeNull());
});

it("retains the real hold without comparing a partial response set to a later statement", async () => {
  await inspect("priced");
  patch(priced, { records: 3 });
  openEvidence();
  const value = await ready(budget);
  expect(value).toHaveTextContent("no final budget debit yet");
  expect(select("evidence-list")).toHaveTextContent("Signed settlement USD 0.125");
});

it("locates a provisional no-log estimate without adding it to either debit subtotal", async () => {
  await unlogged();
  openEvidence();
  const filter = await ready("page-filter");
  const requests = invoke.mock.calls.length;
  fireEvent.change(filter, { target: { value: "unlogged" } });
  expect(select("evidence-list").children).toHaveLength(1);
  expect(select(estimateId)).toHaveTextContent("0.000001562");
  expect(select("page-debits")).not.toHaveTextContent("0.000001562");
  expect(select("page-debits")).toHaveTextContent("On hold 2");
  expect(invoke.mock.calls).toHaveLength(requests);
  act(() => vault.setState({ transitionPending: true }));
  expect(absent("page-filter")).toBeNull();
  expect(absent("page-debits")).toBeNull();
  expect(absent(estimateId)).toBeNull();
});

it.each(["unlogged", "matched"])("hides a %s page if signed subtotals would reuse one token", async (mode) => {
  if (mode === "unlogged") await unlogged("overlap");
  else await inspect("overlap");
  openEvidence();
  await ready("evidence-error");
  for (const id of ["evidence-list", estimateId, comparison, reference, windows, "response-budget"]) {
    expect(absent(id)).toBeNull();
  }
  expect(select("evidence-active")).toBeEnabled();
});
