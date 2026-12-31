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

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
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
