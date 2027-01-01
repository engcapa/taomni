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
const key = "orchestration_provider_accounts";
const id = (name: string) => "fleet-login-" + name;
const item = (name: string) => screen.getByTestId(id(name));
const ready = (name: string) => screen.findByTestId(id(name));
const absent = (name: string) => screen.queryByTestId(id(name));
const click = (name: string) => fireEvent.click(item(name));
const choose = (value = "b".repeat(64)) => fireEvent.change(item("choice"), { target: { value } });
const queries = () => invoke.mock.calls.flatMap(([command, args]) => command === key ? [args.request] : []);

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

async function open(mode = "account-review", feature = "1") {
  window.history.replaceState({}, "", "/?fleetFixture=" + mode + "&accountEvidence=" + feature);
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("fleet-settings-btn"));
  fireEvent.click(await ready("read"));
  await ready("active");
}

it("displays one original turn across its scopes, separate invoiced and held amounts, and a stable cursor", async () => {
  await open();
  expect(queries()).toHaveLength(1);
  expect(absent("evidence-list")).toBeNull();
  expect(absent("evidence-target")).toBeNull();
  click("evidence-active");
  const list = await ready("evidence-list");
  expect(item("evidence-count")).toHaveTextContent("1–8 of 9");
  expect(list.children).toHaveLength(8);
  const first = list.children[0];
  expect(first).toHaveTextContent("Credential v2");
  expect(first).toHaveTextContent("another credential for this account");
  expect(first).toHaveTextContent("Final cost unresolved · Budget scopes 2 · Held 2");
  expect(first).toHaveTextContent("Largest hold on one budget · USD 0.125");
  expect(first).toHaveTextContent("No local usage record linked");
  expect(first).toHaveTextContent("EUR 0.1 · Signed settlement USD 0.125");
  expect(first).not.toHaveTextContent("Recorded budget cost");
  expect(list.children[1]).toHaveTextContent("no verified provider session yet");
  expect(list.children[1]).toHaveTextContent("No signed invoice");
  expect(list.children[2]).toHaveTextContent("Linked local usage records · 2");
  expect(list.children[3]).toHaveTextContent("could not be assigned");
  expect(list.children[7]).toHaveTextContent("Released");
  click("evidence-next");
  expect(await ready("evidence-count")).toHaveTextContent("9–9 of 9");
  expect(item("evidence-list").children).toHaveLength(1);
  expect(item("evidence-list")).toHaveTextContent("Signed invoice v6");
  expect(item("evidence-list")).toHaveTextContent("Recorded budget cost · USD 0.125");
  expect(absent("evidence-next")).toBeNull();
  expect(queries()[1].evidence).toEqual({ slotRef: "a".repeat(64), review: "c".repeat(64), cursor: null });
  expect(queries()[2].evidence.cursor).toEqual({ offset: 8, checkpoint: "e".repeat(64) });
  expect(item("select")).toBeDisabled();
  expect(queries().every((r) => !r.activate && !r.rotate && !r.recheck)).toBe(true);
});

it("checks a different account without carrying the prior list, selecting it or arming a request", async () => {
  await open("account-limits");
  expect(screen.getByTestId("fleet-limit-current")).toHaveTextContent("credit or spending limit");
  click("evidence-active");
  await ready("evidence-list");
  choose();
  expect(absent("evidence-list")).toBeNull();
  expect(screen.getByTestId("fleet-limit-choice")).toHaveTextContent("rate limit");
  click("evidence-target");
  expect(await ready("evidence-count")).toHaveTextContent("No locally verified reservations");
  expect(item("evidence-account")).toHaveTextContent("b".repeat(16));
  expect(item("active")).toHaveTextContent("a".repeat(16));
  expect(screen.getByTestId("fleet-limit-arm")).toBeEnabled();
  expect(queries().at(-1).evidence.slotRef).toBe("b".repeat(64));
  expect(queries().every((r) => !r.activate && !r.rotate && !r.recheck)).toBe(true);
  expect(absent("evidence-list")).toBeNull();
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(item("evidence-count")).toHaveTextContent("此账户暂无可由本机核实的预留");
  click("evidence-close");
  expect(absent("evidence-account")).toBeNull();
});

it("keeps the historic credential version when the selected slot is a same-account successor", async () => {
  await open("account-rotation");
  choose();
  expect(item("schedule")).toBeEnabled();
  click("evidence-target");
  const list = await ready("evidence-list");
  expect(item("evidence-account")).toHaveTextContent("a".repeat(16));
  expect(list.children[2]).toHaveTextContent("Credential v3");
  expect(list.children[2]).toHaveTextContent("another credential for this account");
  expect(item("schedule")).toBeEnabled();
  expect(absent("rotation")).toBeNull();
  expect(queries().at(-1).evidence.slotRef).toBe("b".repeat(64));
  fireEvent.change(item("provider"), { target: { value: "codex" } });
  expect(absent("evidence")).toBeNull();
  click("read");
  await ready("rotation");
  click("evidence-target");
  await ready("evidence-list");
  expect(item("evidence-account")).toHaveTextContent("codex");
  expect(item("unschedule")).toBeEnabled();
  expect(queries().every((r) => !r.activate && !r.rotate && !r.recheck)).toBe(true);
});

it("withdraws details on Escape outside IME and restores focus without closing settings", async () => {
  await open();
  click("evidence-active");
  await ready("evidence-list");
  const close = item("evidence-close");
  close.focus();
  fireEvent.keyDown(close, { key: "Escape", isComposing: true });
  fireEvent.keyDown(close, { key: "Escape", keyCode: 229 });
  fireEvent.keyDown(close, { key: "Escape", repeat: true });
  fireEvent.keyDown(close, { key: "Escape", shiftKey: true });
  fireEvent.keyDown(close, { key: "Escape", metaKey: true });
  fireEvent.keyDown(close, { key: "Escape", altKey: true });
  fireEvent.keyDown(close, { key: "Escape", ctrlKey: true });
  expect(item("evidence-list")).toBeVisible();
  fireEvent.keyDown(close, { key: "Escape" });
  expect(absent("evidence-list")).toBeNull();
  expect(item("evidence-active")).toHaveFocus();
  fireEvent.keyDown(item("evidence-active"), { key: "Escape", repeat: true });
  expect(item("read")).toBeEnabled();
  expect(queries()).toHaveLength(2);
});

it("discards a late projection after withdrawal, switching target, capability loss or a Vault transition", async () => {
  await open();
  for (const action of ["dismiss", "select", "capability", "vault"]) {
    let complete!: () => void;
    invoke.mockImplementationOnce(async (cmd, args) => {
      const response = await invokeOrchestration(cmd, args);
      return new Promise((resolve) => { complete = () => resolve(response); });
    });
    await act(async () => { click("evidence-active"); });
    expect(item("evidence-active")).toBeDisabled();
    const caps = fleet.getState().capabilities;
    if (action === "dismiss") click("evidence-close");
    if (action === "select") choose();
    if (action === "capability") act(() => fleet.setState({ capabilities: caps.filter((v) => v !== "provider.accountEvidence") }));
    if (action === "vault") act(() => vault.setState({ securityEpoch: 11, transitionPending: true }));
    await act(async () => complete());
    expect(absent("evidence-list")).toBeNull();
    expect(absent("evidence-account")).toBeNull();
    if (action === "capability") {
      expect(absent("evidence")).toBeNull();
      act(() => fleet.setState({ capabilities: caps }));
    }
  }
  expect(absent("read")).toBeNull();
});

it("refuses a stale next page, clears old data and permits a new read from the first turn", async () => {
  await open("account-review", "stale");
  click("evidence-active");
  await ready("evidence-next");
  click("evidence-next");
  expect(await ready("evidence-error")).toHaveTextContent("Refresh signed accounts");
  expect(absent("evidence-list")).toBeNull();
  expect(absent("evidence-next")).toBeNull();
  click("read");
  await ready("evidence-active");
  click("evidence-active");
  expect(await ready("evidence-count")).toHaveTextContent("1–8 of 9");
  expect(queries().at(-1).evidence.cursor).toBeNull();
});

it("will not show a wrong login, invalid fixed point, duplicate turn, hidden credential or inconsistent settlement", async () => {
  await open();
  const corrupt: Array<(page: AccountPage) => void> = [
    (p) => { p.generation = "old"; }, (p) => { p.provider = "codex"; },
    (p) => { p.review = "8".repeat(64); }, (p) => { p.slotRef = "b".repeat(64); },
    (p) => { p.accountAlias = "b".repeat(16); }, (p) => { p.items[1].turnRef = p.items[0].turnRef; },
    (p) => { p.items[0].maxHoldNano = "-1"; }, (p) => { p.items[2].settledNano = "1"; },
    (p) => { p.items[1].records = 1; }, (p) => { p.items[0].heldScopes = 3; },
    (p) => { p.items[0].sameCredential = true; }, (p) => { p.items[2].invoice!.currency = "ZZZ"; },
    (p) => { p.items[0].invoice!.revision = "0"; }, (p) => { p.next!.offset = 9; },
    (p) => { p.items[0].invoice!.totalNano = "01"; }, (p) => { p.items[0].invoice!.budgetNano = "-1"; },
    (p) => { Object.assign(p.items[1], { identity: "credential" }); }, (p) => { p.items.pop(); },
  ];
  for (const mutate of corrupt) {
    invoke.mockImplementationOnce(async (cmd, args) => {
      const page = await invokeOrchestration<AccountPage>(cmd, args);
      mutate(page);
      return page;
    });
    click("evidence-active");
    await ready("evidence-error");
    expect(absent("evidence-list")).toBeNull();
  }
  click("evidence-active");
  await waitFor(() => expect(item("evidence-list").children).toHaveLength(8));
  expect(queries().every((r) => !r.activate && !r.rotate && !r.recheck)).toBe(true);
});

it("preserves the original settings surface if the capability is absent", async () => {
  await open("account-review", "0");
  choose();
  expect(item("select")).toBeEnabled();
  expect(absent("evidence")).toBeNull();
  expect(queries()).toHaveLength(1);
});

it("R406 separates the verified Claude counters, missing measurements and original signed charge", async () => {
  await open("account-limits", "1&responseUsage=1");
  click("evidence-active");
  expect(await ready("meter-note")).toHaveTextContent("Local logs may cover the same requests");
  const [first, legacy, partial] = item("evidence-list").children;
  expect(first).toHaveTextContent("2 of 2 recorded");
  expect(first).toHaveTextContent("Input tokens · 83 · Output tokens · 11");
  expect(first).toHaveTextContent("60 tokens read from cache");
  expect(first).toHaveTextContent("12 tokens written to cache");
  expect(first).not.toHaveTextContent("reasoning tokens");
  expect(first).toHaveTextContent("Signed settlement USD 0.125");
  expect(first).toHaveTextContent("Largest hold on one budget");
  expect(legacy).not.toHaveTextContent("reporting token usage");
  expect(partial).toHaveTextContent("2 of 3 recorded");
  expect(partial).toHaveTextContent("Totals are unavailable");
  expect(partial).not.toHaveTextContent("Input tokens");
  act(() => setLocale("zh-CN"));
  expect(first).toHaveTextContent("输入含缓存读取 60 个词元");
  expect(item("meter-note")).toHaveTextContent("请勿重复相加");
  click("evidence-next");
  await ready("evidence-list");
  expect(absent("meter-note")).toBeNull();
  expect(item("evidence-list")).not.toHaveTextContent("缓存读取");
});

it("R406 rebinds the provider, separates reasoning from output and clears counters on Vault lock", async () => {
  await open("account-limits", "1&responseUsage=1");
  click("evidence-active");
  await ready("meter-note");
  fireEvent.change(item("provider"), { target: { value: "codex" } });
  expect(absent("meter-note")).toBeNull();
  click("read");
  await ready("evidence-active");
  click("evidence-active");
  expect(await ready("evidence-list")).toHaveTextContent("Output includes 4 reasoning tokens");
  expect(item("evidence-list")).toHaveTextContent("Input tokens · 83 · Output tokens · 11");
  expect(item("evidence-list")).not.toHaveTextContent("written to cache");
  act(() => vault.setState({ state: "locked", securityEpoch: 15 }));
  expect(absent("meter-note")).toBeNull();
  expect(absent("evidence-list")).toBeNull();
  expect(queries().every((req) => !req.activate && !req.rotate && !req.recheck)).toBe(true);
});

it("R406 rejects out-of-range, mixed-provider and partial counts before showing any row", async () => {
  await open("account-limits", "1&responseUsage=1");
  for (const patch of [
    { requests: 17 }, { measured: 1 }, { measured: 3 }, { inputTokens: "10" }, { inputTokens: 71 },
    { cacheRead: 84 }, { cacheWrite: 24 }, { reasoning: 1 }, { outputTokens: 2 * 65536 + 1 },
    { outputTokens: -1 }, { cacheWrite: 1.5 }, { rawId: "hidden" }, { inputTokens: null },
  ]) {
    invoke.mockImplementationOnce(async (cmd, args) => {
      const page = await invokeOrchestration<AccountPage>(cmd, args);
      Object.assign(page.items[0].gatewayUsage!, patch);
      return page;
    });
    click("evidence-active");
    await ready("evidence-error");
    expect(absent("meter-note")).toBeNull();
    expect(absent("evidence-list")).toBeNull();
  }
  click("evidence-active");
  expect(await ready("meter-note")).toBeVisible();
});

it("R406 cannot substitute cache writes or more reasoning than output in a Responses report", async () => {
  await open("account-limits", "1&responseUsage=1");
  fireEvent.change(item("provider"), { target: { value: "codex" } });
  click("read");
  await ready("evidence-active");
  for (const patch of [{ cacheWrite: 0 }, { reasoning: 12 }, { reasoning: -1 }]) {
    invoke.mockImplementationOnce(async (cmd, args) => {
      const page = await invokeOrchestration<AccountPage>(cmd, args);
      Object.assign(page.items[0].gatewayUsage!, patch);
      return page;
    });
    click("evidence-active");
    await ready("evidence-error");
    expect(absent("meter-note")).toBeNull();
    expect(absent("evidence-list")).toBeNull();
  }
  click("evidence-active");
  expect(await ready("meter-note")).toBeVisible();
});

async function cacheEvidence(example = "split") {
  await open("account-limits", "1&responseUsage=1&responsesCache=" + example);
  fireEvent.change(item("provider"), { target: { value: "codex" } });
  click("read");
  await ready("evidence-active");
}

it("R981 presents Responses writes only as a subset of input and clears them with the account", async () => {
  await cacheEvidence();
  click("evidence-active");
  const details = await ready("response-cache");
  expect(details).toHaveTextContent("23 tokens written to cache");
  expect(details).toHaveTextContent("30 minutes 18 · 12 hours 5");
  expect(details).toHaveTextContent("Already included in the input total");
  expect(item("evidence-list")).toHaveTextContent("Input tokens · 83 · Output tokens · 11");
  expect(item("evidence-list")).toHaveTextContent("60 tokens read from cache");
  expect(item("evidence-list")).toHaveTextContent("Output includes 4 reasoning tokens");
  act(() => setLocale("zh-CN"));
  expect(details).toHaveTextContent("30 分钟 18 · 12 小时 5");
  expect(details).toHaveTextContent("写入量已包含在输入总量中");
  act(() => setLocale("en"));
  fireEvent.change(item("provider"), { target: { value: "claude-code" } });
  expect(absent("response-cache")).toBeNull();
  click("read");
  await ready("evidence-active");
  click("evidence-active");
  expect(await ready("evidence-list")).toHaveTextContent("12 tokens written to cache");
  expect(absent("response-cache")).toBeNull();
  expect(queries().every((row) => !row.activate && !row.rotate && !row.recheck)).toBe(true);
});

it("R981 distinguishes missing lifetime evidence from an explicit zero on a complete measurement", async () => {
  await cacheEvidence("unknown");
  click("evidence-active");
  expect(await ready("response-cache")).toHaveTextContent("23 tokens written to cache");
  expect(item("response-cache")).toHaveTextContent("Only the total writes are available");
  expect(item("response-cache")).not.toHaveTextContent("30 minutes");
  invoke.mockImplementationOnce(async (cmd, args) => {
    const page = await invokeOrchestration<AccountPage>(cmd, args);
    page.items[0].gatewayUsage!.responsesCache = { tokens: 0, ttl30mTokens: 0, ttl12hTokens: 0 };
    return page;
  });
  click("evidence-active");
  await waitFor(() => expect(item("response-cache")).toHaveTextContent("30 minutes 0 · 12 hours 0"));
  act(() => vault.setState({ state: "locked", securityEpoch: 19 }));
  expect(absent("response-cache")).toBeNull();
  expect(absent("evidence-list")).toBeNull();
});

it("R981 rejects incomplete counts, mismatched subtotals, overflow and foreign cache evidence", async () => {
  await cacheEvidence();
  const split = { tokens: 23, ttl30mTokens: 18, ttl12hTokens: 5 };
  for (const change of [
    { responsesCache: null }, { responsesCache: { ...split, ttl12hTokens: null } },
    { responsesCache: { ...split, ttl30mTokens: 0 } }, { responsesCache: { ...split, scope: "other" } },
    { responsesCache: { tokens: 24, ttl30mTokens: 18, ttl12hTokens: 6 } },
    { responsesCache: { tokens: 23, ttl30mTokens: -1, ttl12hTokens: 24 } },
    { responsesCache: { tokens: 1.5, ttl30mTokens: null, ttl12hTokens: null } },
    { cacheWrite: 0 }, { measured: 1, inputTokens: null, outputTokens: null, cacheRead: null, reasoning: null },
  ]) {
    invoke.mockImplementationOnce(async (cmd, args) => {
      const page = await invokeOrchestration<AccountPage>(cmd, args);
      Object.assign(page.items[0].gatewayUsage!, change);
      return page;
    });
    click("evidence-active");
    await ready("evidence-error");
    expect(absent("response-cache")).toBeNull();
    expect(absent("evidence-list")).toBeNull();
  }
  click("evidence-active");
  expect(await ready("response-cache")).toHaveTextContent("30 minutes 18");
  fireEvent.change(item("provider"), { target: { value: "claude-code" } });
  click("read");
  await ready("evidence-active");
  invoke.mockImplementationOnce(async (cmd, args) => {
    const page = await invokeOrchestration<AccountPage>(cmd, args);
    Object.assign(page.items[0].gatewayUsage!, { responsesCache: { tokens: 0, ttl30mTokens: 0, ttl12hTokens: 0 } });
    return page;
  });
  click("evidence-active");
  await ready("evidence-error");
  expect(absent("evidence-list")).toBeNull();
});

it("R1221 keeps both Messages durations inside the input total and removes them on Vault lock", async () => {
  await open("account-limits", "1&responseUsage=1&messagesCache=split");
  click("evidence-active");
  const details = await ready("message-cache");
  expect(details).toHaveTextContent("12 tokens written to cache");
  expect(details).toHaveTextContent("5 minutes 8 · 1 hour 4");
  expect(details).toHaveTextContent("Already included in the input total");
  expect(item("evidence-list")).toHaveTextContent("Input tokens · 83 · Output tokens · 11");
  expect(item("evidence-list")).toHaveTextContent("Signed settlement USD 0.125");
  expect(absent("response-cache")).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(details).toHaveTextContent("5 分钟 8 · 1 小时 4");
  expect(details).toHaveTextContent("写入量已包含在输入总量中");
  act(() => vault.setState({ state: "locked" }));
  await waitFor(() => expect(absent("message-cache")).toBeNull());
  expect(queries().every((row) => !row.activate && !row.rotate && !row.recheck)).toBe(true);
});

it("R1221 distinguishes older Messages totals from a measured zero for the one-hour duration", async () => {
  await open("account-limits", "1&responseUsage=1");
  click("evidence-active");
  expect(await ready("message-cache")).toHaveTextContent("Only the total writes are available");
  expect(item("message-cache")).not.toHaveTextContent("1 hour 0");
  invoke.mockImplementationOnce(async (cmd, args) => {
    const page = await invokeOrchestration<AccountPage>(cmd, args);
    page.items[0].gatewayUsage!.messagesCache = { ttl5mTokens: 12, ttl1hTokens: 0 };
    return page;
  });
  click("evidence-active");
  await waitFor(() => expect(item("message-cache")).toHaveTextContent("5 minutes 12 · 1 hour 0"));
  click("evidence-next");
  await ready("evidence-list");
  expect(absent("message-cache")).toBeNull();
});

it("R1221 rejects partial, unbalanced and foreign cache-creation evidence before displaying the page", async () => {
  await open("account-limits", "1&responseUsage=1");
  const valid = { ttl5mTokens: 10, ttl1hTokens: 2 };
  for (const patch of [
    { messagesCache: null }, { messagesCache: { ttl1hTokens: 12 } }, { messagesCache: { ...valid, ttl1hTokens: null } },
    { messagesCache: { ...valid, ttl1hTokens: 3 } }, { messagesCache: { ...valid, unknown: 0 } },
    { messagesCache: { ttl5mTokens: 13, ttl1hTokens: -1 } }, { messagesCache: { ttl5mTokens: 0.5, ttl1hTokens: 11.5 } },
    { messagesCache: valid, cacheWrite: null }, { messagesCache: valid, measured: 1 },
  ]) {
    invoke.mockImplementationOnce(async (cmd, args) => {
      const page = await invokeOrchestration<AccountPage>(cmd, args);
      Object.assign(page.items[0].gatewayUsage!, patch);
      return page;
    });
    click("evidence-active");
    await ready("evidence-error");
    expect(absent("evidence-list")).toBeNull();
  }
  fireEvent.change(item("provider"), { target: { value: "codex" } });
  click("read");
  await ready("evidence-active");
  invoke.mockImplementationOnce(async (cmd, args) => {
    const page = await invokeOrchestration<AccountPage>(cmd, args);
    page.items[0].gatewayUsage!.messagesCache = valid;
    return page;
  });
  click("evidence-active");
  await ready("evidence-error");
  expect(absent("evidence-list")).toBeNull();
});

it("R1331 shows independent tier and speed counts without adding thinking to billed output", async () => {
  await open("account-limits", "1&responseUsage=1&messagesCache=split&messagesProfile=mixed");
  click("evidence-active");
  const info = await ready("message-profile");
  expect(info).toHaveTextContent("Standard 1 · Priority 1 · Batch 0 · Unknown 0");
  expect(info).toHaveTextContent("Standard 1 · Fast 1 · Unknown 0");
  expect(item("message-cache")).toHaveTextContent("5 minutes 8 · 1 hour 4");
  expect(item("evidence-list")).toHaveTextContent("Output tokens · 11");
  expect(item("evidence-list")).toHaveTextContent("Output includes 4 reasoning tokens.");
  expect(item("evidence-list")).toHaveTextContent("Signed settlement USD 0.125");
  act(() => setLocale("zh-CN"));
  expect(info).toHaveTextContent("优先 1 · 批量 0 · 未知 0");
  expect(info).toHaveTextContent("快速 1 · 未知 0");
  expect(item("evidence-list")).toHaveTextContent("输出含推理词元 4 个。");
  act(() => vault.setState({ state: "locked" }));
  await waitFor(() => expect(absent("message-profile")).toBeNull());
  expect(absent("evidence-list")).toBeNull();
});

it("R1331 keeps missing speed, tier and thinking reports independent from known response totals", async () => {
  await open("account-limits", "1&responseUsage=1&messagesProfile=partial");
  click("evidence-active");
  const info = await ready("message-profile");
  expect(info).toHaveTextContent("Standard 0 · Priority 1 · Batch 0 · Unknown 1");
  expect(info).toHaveTextContent("Standard 0 · Fast 1 · Unknown 1");
  expect(info).toHaveTextContent("Thinking tokens were reported for 1 of 2 requests.");
  expect(item("evidence-list")).not.toHaveTextContent("Output includes");
  expect(item("evidence-list")).toHaveTextContent("Output tokens · 11");
  fireEvent.change(item("provider"), { target: { value: "codex" } });
  await waitFor(() => expect(absent("message-profile")).toBeNull());
});

it("R1331 rejects extra reports, missing fields, overcounts, foreign profiles and partial sums", async () => {
  await open("account-limits", "1&responseUsage=1");
  const valid = { thinkingReports: 2, standardTier: 1, priorityTier: 1, batchTier: 0, standardSpeed: 1, fastSpeed: 1 };
  for (const patch of [
    { messagesProfile: null }, { messagesProfile: { ...valid, extra: 0 } }, { messagesProfile: { thinkingReports: 1 } },
    { messagesProfile: { ...valid, batchTier: 1 } }, { messagesProfile: { ...valid, standardTier: -1 } },
    { messagesProfile: { ...valid, fastSpeed: 2 } }, { messagesProfile: { ...valid, standardSpeed: 0.5 } },
    { messagesProfile: { ...valid, thinkingReports: 1 } }, { messagesProfile: { ...valid, thinkingReports: 3 } },
    { messagesProfile: valid, reasoning: 12 }, { messagesProfile: valid, reasoning: null },
    { messagesProfile: valid, measured: 1 }, { messagesProfile: valid, reasoning: -1 },
  ]) {
    invoke.mockImplementationOnce(async (cmd, args) => {
      const page = await invokeOrchestration<AccountPage>(cmd, args);
      Object.assign(page.items[0].gatewayUsage!, { reasoning: 4 }, patch);
      return page;
    });
    click("evidence-active");
    await ready("evidence-error");
    expect(absent("evidence-list")).toBeNull();
  }
  fireEvent.change(item("provider"), { target: { value: "codex" } });
  click("read");
  await ready("evidence-active");
  invoke.mockImplementationOnce(async (cmd, args) => {
    const page = await invokeOrchestration<AccountPage>(cmd, args);
    page.items[0].gatewayUsage!.messagesProfile = valid;
    return page;
  });
  click("evidence-active");
  await ready("evidence-error");
  expect(absent("evidence-list")).toBeNull();
});

it("R1451 keeps the reported Responses tiers separate from the original usage and clears them on lock", async () => {
  await cacheEvidence("split&responsesService=mixed");
  click("evidence-active");
  const profile = await ready("response-service");
  expect(profile).toHaveTextContent("Default 1 · Flex 0 · Scale 0");
  expect(profile).toHaveTextContent("Priority 1 · Fast 0 · Ultrafast 0");
  expect(profile).toHaveTextContent("Auto 0 · Unreported 0");
  expect(item("response-cache")).toHaveTextContent("23 tokens written to cache");
  expect(item("evidence-list")).toHaveTextContent("Input tokens · 83 · Output tokens · 11");
  act(() => setLocale("zh-CN"));
  expect(profile).toHaveTextContent("按服务档位统计响应 · 默认 1 · 灵活 0 · 规模 0");
  expect(profile).toHaveTextContent("优先 1 · 快速 0 · 超快速 0");
  expect(profile).toHaveTextContent("自动 0 · 未报告 0。仅凭这些次数无法确定实际扣费。");
  act(() => vault.setState({ state: "locked" }));
  await waitFor(() => expect(absent("response-service")).toBeNull());
  expect(absent("evidence-list")).toBeNull();
});

it("R1451 shows auto and missing separately without treating either as default service", async () => {
  await cacheEvidence("split&responsesService=partial");
  click("evidence-active");
  const profile = await ready("response-service");
  expect(profile).toHaveTextContent("Default 0 · Flex 0 · Scale 0");
  expect(profile).toHaveTextContent("Auto 1 · Unreported 1");
  expect(absent("message-profile")).toBeNull();
  fireEvent.change(item("provider"), { target: { value: "claude-code" } });
  await waitFor(() => expect(absent("response-service")).toBeNull());
});

it("R1451 rejects foreign and inconsistent tier counts and can reload the authenticated account", async () => {
  const valid = { default: 0, flex: 1, scale: 0, priority: 0, fast: 1, ultrafast: 0, auto: 0 };
  await open("account-limits", "1&responseUsage=1");
  const patchService = (service: unknown) => {
    invoke.mockImplementationOnce(async (cmd, args) => {
      const page = await invokeOrchestration<AccountPage>(cmd, args);
      Object.assign(page.items[0].gatewayUsage!, { responsesService: service });
      return page;
    });
  };
  patchService(valid);
  click("evidence-active");
  await ready("evidence-error");
  expect(absent("evidence-list")).toBeNull();
  fireEvent.change(item("provider"), { target: { value: "codex" } });
  click("read");
  await ready("evidence-active");
  for (const bad of [
    null, undefined, { ...valid, accountAlias: "other" }, { ...valid, priority: 1 }, { ...valid, default: -1 },
    { ...valid, flex: "1" }, { ...valid, fast: 0.5 }, { ...valid, auto: undefined }, { ...valid, flex: 0, fast: 0 },
  ]) {
    patchService(bad);
    click("evidence-active");
    await ready("evidence-error");
    expect(absent("evidence-list")).toBeNull();
  }
  patchService(valid);
  click("evidence-active");
  expect(await ready("response-service")).toHaveTextContent("Priority 0 · Fast 1 · Ultrafast 0");
});

it("splits actual per-page debits from held and released turns and never sums budget scopes", async () => {
  await open();
  click("evidence-active");
  const summary = await ready("page-debits");
  expect(summary).toHaveTextContent("With a matching signed statement · Turns 1 · USD 0.008");
  expect(summary).toHaveTextContent("Without a signed statement · Turns 4 · USD 0.032");
  expect(summary).toHaveTextContent("On hold 2 · Mixed status 0 · Released 1");
  expect(summary).not.toHaveTextContent("0.125");
  const filter = item("page-filter");
  filter.focus();
  const before = queries().length;
  for (const [group, positions] of [
    ["pending", [1, 2]], ["released", [8]], ["statement", [3]], ["previous", [1]], ["local", [4, 5, 6, 7]],
  ] as const) {
    fireEvent.change(filter, { target: { value: group } });
    expect(filter).toHaveFocus();
    expect(Array.from(item("evidence-list").children, (child) => Number(child.getAttribute("value")))).toEqual(positions);
    expect(summary).toHaveTextContent("USD 0.008");
  }
  expect(queries()).toHaveLength(before);
  act(() => setLocale("zh-CN"));
  expect(summary).toHaveTextContent("已匹配签名账单 · 1 轮 · 0.008 美元");
  expect(item("page-filter")).toHaveValue("local");
  click("evidence-next");
  await waitFor(() => expect(item("page-debits")).toHaveTextContent("已匹配签名账单 · 1 轮 · 0.125 美元"));
  expect(item("page-debits")).not.toHaveTextContent("0.008");
  expect(item("evidence-list")).toHaveTextContent("EUR 0.1");
  expect(absent("page-filter")).toBeNull();
  click("evidence-active");
  expect(await ready("page-filter")).toHaveValue("all");
  act(() => fleet.setState({ settingsOpen: false }));
  expect(absent("page-debits")).toBeNull();
  expect(absent("page-filter")).toBeNull();
});
