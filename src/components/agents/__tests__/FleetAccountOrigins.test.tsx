import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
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
const url = location.href;
const locale = getLocale();
const get = (id: string) => screen.getByTestId("fleet-login-" + id);
const ready = (id: string) => screen.findByTestId("fleet-login-" + id);
const absent = (id: string) => expect(screen.queryByTestId("fleet-login-" + id)).toBeNull();
const click = (id: string) => fireEvent.click(get(id));
const choose = (id: string, value: string) => fireEvent.change(get(id), { target: { value } });
const positions = () => Array.from(get("evidence-list").children, (child) => child.getAttribute("value"));
const reads = () => invoke.mock.calls.filter(([cmd, args]) => cmd === "orchestration_provider_accounts"
  && args.request.evidence).map(([, args]) => args.request.evidence);

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  setLocale("en");
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open(signed = false) {
  const fixture = signed ? "account-rotation&responseComparison=higher&evidenceOrigin=missingStatement"
    : "account-limits&responseEstimate=windows";
  window.history.replaceState({}, "", "/?fleetFixture=" + fixture
    + "&accountEvidence=1&responseUsage=1&responsesCache=split&responsesService=mixed");
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("fleet-settings-btn"));
  choose("provider", "codex");
  click("read");
  await ready("evidence-active");
}

describe("R2301 original credentials on one authorized page", () => {
  it("distinguishes the active and selected logins when the same turn gains a signed statement", async () => {
    await open(true);
    click("evidence-active");
    await ready("evidence-list");
    expect(get("evidence-account")).toHaveTextContent("Active login · Instance 1111111111111111 · Credential v3");
    choose("origin-filter", "1");
    expect(get("origin-summary")).toHaveTextContent("Without a signed statement · Turns 1 · USD 0.000001312");
    choose("page-filter", "local");
    click("evidence-target");
    await ready("response-summary");
    expect(get("evidence-account")).toHaveTextContent("Selected login · Instance 1111111111111111 · Credential v4");
    expect(get("origin-filter")).toHaveValue("all");
    expect(get("page-filter")).toHaveValue("all");
    choose("page-filter", "variance");
    choose("origin-filter", "1");
    expect(positions()).toEqual(["1"]);
    expect(get("origin-summary")).toHaveTextContent("With a matching signed statement · Turns 1 · USD 0.000001312");
    expect(get("origin-summary")).toHaveTextContent("Net difference (debit minus reference) · USD +0.000000001");
    expect(get("origin-summary")).toHaveTextContent("Credential v2");
    expect(get("page-debits")).toHaveTextContent("Turns 2 · USD 0.008001312");
    choose("origin-filter", "2");
    expect(positions()).toEqual([]);
    expect(get("page-filter")).toHaveTextContent("Signed turns with a difference (0)");
    expect(get("page-filter")).toHaveValue("variance");
    expect(get("origin-summary")).toHaveTextContent("Turns 7 · Shown 0");
    expect(get("origin-summary")).toHaveTextContent("No turns match both filters");
    expect(get("origin-summary")).toHaveTextContent("With a matching signed statement · Turns 1 · USD 0.008");
    expect(get("origin-summary")).not.toHaveTextContent("Net difference");
    choose("page-filter", "statement");
    expect(positions()).toEqual(["3"]);
    expect(get("page-filter")).toHaveTextContent("Settled with a signed statement (1)");
    expect(get("origin-summary")).toHaveTextContent("Turns 7 · Shown 1");
    choose("origin-filter", "all");
    expect(get("page-filter")).toHaveTextContent("Settled with a signed statement (2)");
    expect(positions()).toEqual(["1", "3"]);
    absent("origin-summary");
    expect(reads().map(({ slotRef }) => slotRef[0])).toEqual(["a", "b"]);
    click("evidence-next");
    await ready("evidence-count");
    absent("origin-summary");
    absent("origin-filter");
  });

  it("isolates provisional prices by instance and keeps only ordinal choices in the DOM", async () => {
    await open();
    invoke.mockImplementationOnce(async (cmd, args) => {
      const page = await invokeOrchestration<AccountPage>(cmd, args);
      const [first, second] = page.items;
      page.items[1] = { ...first, turnRef: second.turnRef, instanceAlias: "2".repeat(16),
        gatewayUsage: { ...first.gatewayUsage!, responsesEstimate: { referenceNanoUsd: "0" } } };
      return page;
    });
    click("evidence-active");
    await ready("evidence-list");
    const filter = get("origin-filter") as HTMLSelectElement;
    expect(filter).toHaveAccessibleName("Original credential on this page");
    expect(Array.from(filter.options, (option) => option.value)).toEqual(["all", "1", "2", "3"]);
    expect(filter).not.toHaveTextContent(/[a-f\d]{64}/);
    expect(filter.outerHTML).not.toMatch(/[a-f\d]{64}/);
    expect(get("page-filter")).toHaveTextContent("Other credentials (2)");
    filter.focus();
    choose("origin-filter", "1");
    expect(filter).toHaveFocus();
    expect(positions()).toEqual(["1"]);
    expect(get("origin-summary")).toHaveTextContent("Provisional USD 0.000001562");
    expect(get("origin-summary")).not.toHaveTextContent("USD 0.008");
    choose("origin-filter", "2");
    expect(get("origin-summary")).toHaveTextContent("Instance 2222222222222222 · Credential v2");
    expect(get("origin-summary")).toHaveTextContent("Turns 1 · Requests 2 · Provisional USD 0. Excluded");
    expect(get("response-summary")).toHaveTextContent("Turns 2 · Requests 4 · Provisional USD 0.000001562");
    choose("page-filter", "unlogged");
    expect(positions()).toEqual(["2"]);
    choose("origin-filter", "3");
    act(() => setLocale("zh-CN"));
    expect(filter).toHaveAccessibleName("本页回合的原始凭据");
    expect(get("origin-summary")).toHaveTextContent("没有同时符合两项筛选的回合");
    expect(get("origin-summary")).toHaveTextContent("已匹配签名账单 · 1 轮 · 0.008 美元");
    choose("page-filter", "statement");
    expect(positions()).toEqual(["3"]);
    expect(reads()).toHaveLength(1);
    expect(JSON.stringify(reads())).not.toMatch(/instanceAlias|accountAlias|credentialGeneration|Nano|turnRef/);
    choose("choice", "b".repeat(64));
    absent("origin-summary");
    absent("origin-filter");
  });

  it("drops the chosen source on refresh, page changes and a transient grant loss", async () => {
    await open();
    click("evidence-active");
    await ready("evidence-list");
    choose("origin-filter", "1");
    expect(get("origin-summary")).toHaveTextContent("Provisional USD 0.000001562");
    click("evidence-active");
    await ready("evidence-list");
    expect(get("origin-filter")).toHaveValue("all");
    absent("origin-summary");
    choose("origin-filter", "2");
    click("evidence-next");
    await ready("evidence-count");
    absent("origin-filter");
    absent("origin-summary");
    click("evidence-active");
    await ready("evidence-list");
    choose("origin-filter", "1");
    const { capabilities } = fleet.getState();
    act(() => {
      fleet.setState({ capabilities: capabilities.filter((c) => c !== "provider.accountEvidence") });
      fleet.setState({ capabilities });
    });
    absent("origin-filter");
    absent("origin-summary");
    click("evidence-active");
    await ready("evidence-list");
    expect(get("origin-filter")).toHaveValue("all");
    expect(reads().map(({ cursor }) => cursor?.offset ?? null)).toEqual([null, null, 8, null, null]);
  });
});
