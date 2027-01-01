import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetAgentCapabilities } from "../FleetAgentCapabilities";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => undefined) }));

const previous = { url: location.href, lang: getLocale() };
const tag = (name: string) => "fleet-catalog-" + name;
const element = (name: string) => screen.getByTestId(tag(name));
const absent = (name: string) => expect(screen.queryByTestId(tag(name))).toBeNull();
const change = (value: string) => fireEvent.change(element("query"), { target: { value } });
const key = (value: string, extra = {}) => fireEvent.keyDown(element("query"), { key: value, ...extra });
const queryCalls = () => invoke.mock.calls.map(([, args]) => args?.request?.command);
const path = (suffix = "") => window.history.replaceState({}, "", "/?fleetFixture=catalog-review" + suffix);

beforeEach(() => {
  resetOrchestrationStub();
  setLocale("en");
  path();
  fleet.setState({ ...fleet.getInitialState(), generation: "browser-stub", connected: true,
    windowLabel: "main", subscriptionId: "test-sub", capabilities: ["run.tools", "run.plan"] }, true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
  window.history.replaceState({}, "", previous.url);
  setLocale(previous.lang);
});

async function show() {
  render(<FleetAgentCapabilities selected="Codex" leads={[{ value: "Codex", disabled: false }]} />);
  fireEvent.click(element("check"));
  return await screen.findByRole("searchbox");
}

it("filters all 42 descriptions locally and never uses a typed query as a provider or a lead", async () => {
  const query = await show();
  expect(query).toHaveAccessibleName("Find an agent by name, ID, tier or protocol");
  expect(element("count")).toHaveTextContent("42 of 42 agents");
  expect(within(element("rows")).getAllByRole("listitem")).toHaveLength(42);
  expect(within(element("rows")).getByText("Codex").closest("li")).toHaveAttribute("aria-current", "true");
  expect(queryCalls()).toEqual(["agent.catalog", "platform.probe"]);
  change("Qwen-code PTY");
  key("Enter");
  expect(element("count")).toHaveTextContent("1 of 42 agents");
  expect(element("rows")).toHaveTextContent("Qwen Code");
  expect(element("rows")).toHaveTextContent("Not dispatchable");
  expect(element("rows").querySelector("[aria-current]")).toBeNull();
  change("ACP_V2");
  key("Enter");
  expect(element("rows")).toHaveTextContent("ACP v2 Preview");
  expect(element("rows")).not.toHaveTextContent("Gemini");
  change("ACP · Gemini");
  key("Enter");
  expect(element("rows")).toHaveTextContent("Requires managed isolation and credentials");
  change("qwen-code:other");
  key("Enter");
  expect(element("count")).toHaveTextContent("No matching agents");
  absent("rows");
  key("Escape");
  expect(query).toHaveValue("");
  expect(element("count")).toHaveTextContent("42 of 42 agents");
  expect(within(element("rows")).getByText("Codex").closest("li")).toHaveAttribute("aria-current", "true");
  key("Escape");
  absent("query");
  expect(element("check")).toHaveFocus();
  expect(element("check")).toHaveAttribute("aria-expanded", "false");
  expect(queryCalls()).toEqual(["agent.catalog", "platform.probe"]);
});

it("waits 150 ms after composition, cancels superseded searches and leaves IME keys alone", async () => {
  const query = await show();
  vi.useFakeTimers();
  fireEvent.compositionStart(query);
  change("builtin");
  key("Enter", { isComposing: true });
  expect(key("Escape", { keyCode: 229 })).toBe(false);
  act(() => { vi.advanceTimersByTime(300); });
  expect(element("count")).toHaveTextContent("42 of 42");
  expect(query).toHaveValue("builtin");
  fireEvent.compositionEnd(query);
  act(() => { vi.advanceTimersByTime(149); });
  expect(element("count")).toHaveTextContent("42 of 42");
  change("Codex");
  act(() => { vi.advanceTimersByTime(149); });
  expect(element("count")).toHaveTextContent("42 of 42");
  act(() => { vi.advanceTimersByTime(1); });
  expect(element("rows")).toHaveTextContent("Codex");
  expect(element("count")).toHaveTextContent("1 of 42");
  change("");
  expect(element("count")).toHaveTextContent("42 of 42");
  change("Qwen Code");
  act(() => { vault.setState({ securityEpoch: 2, transitionPending: true }); });
  act(() => { vi.advanceTimersByTime(300); });
  absent("query");
  absent("rows");
  expect(element("check")).toBeDisabled();
  expect(queryCalls()).toHaveLength(2);
});

it("drops every row on duplicate or contradictory evidence and permits an explicit retry", async () => {
  path("&catalogFault=duplicate");
  render(<FleetAgentCapabilities selected="Codex" />);
  fireEvent.click(element("check"));
  expect(await screen.findByRole("alert")).toHaveTextContent("incomplete or inconsistent");
  absent("rows");
  absent("query");
  expect(screen.queryByTestId("fleet-cline-check")).toBeNull();
  fireEvent.click(element("check"));
  expect(screen.queryByRole("alert")).toBeNull();
  path();
  fireEvent.click(element("check"));
  await screen.findByRole("searchbox");
  expect(element("count")).toHaveTextContent("42 of 42");
  expect(queryCalls()).toHaveLength(4);
});

it("does not promote a legacy Cline description to a modern active challenge", async () => {
  invoke.mockImplementation(async (_cmd, { request }) => request.command === "agent.catalog"
    ? { ok: true, requestId: request.requestId, result: { agents: [{
        id: "cline", name: "Cline", transport: "pty", tier: "tier3", support: "unverified",
      }] } }
    : { ok: true, requestId: request.requestId, result: { probe: {
        platform: "linux-x86_64", evidenceVersion: "fixture",
        filesystemSandbox: "supported", networkIsolation: "supported", processTreeControl: "unverified",
      } } });
  await show();
  expect(element("rows")).toHaveTextContent("Not dispatchable");
  expect(screen.queryByTestId("fleet-cline-check")).toBeNull();
  expect(element("coverage")).toHaveTextContent("1 of 42 known presets listed");
  expect(element("coverage")).toHaveTextContent("1 undeclared");
  fireEvent.change(element("status"), { target: { value: "not_dispatchable" } });
  absent("rows");
  fireEvent.change(element("status"), { target: { value: "legacy" } });
  expect(element("rows")).toHaveTextContent("Execution limit not declared");
});

it("clears the filter and the old result when the subscriber changes", async () => {
  setLocale("zh-CN");
  await show();
  change("builtin-llm");
  key("Enter");
  expect(element("count")).toHaveTextContent("已显示 1 个，共 42 个 Agent");
  expect(element("rows")).toHaveTextContent("Taomni Built-in");
  act(() => { fleet.setState({ subscriptionId: "new-sub" }); });
  absent("query");
  absent("rows");
  fireEvent.click(element("check"));
  await waitFor(() => expect(element("query")).toHaveValue(""));
  expect(element("count")).toHaveTextContent("已显示 42 个");
  expect(queryCalls()).toHaveLength(4);
});

it("reports declared limits separately from protocol support and never treats a local inspection as managed", async () => {
  await show();
  expect(element("coverage")).toHaveTextContent("42 of 42 known presets listed");
  expect(element("coverage")).toHaveTextContent("3 managed · 1 local only · 38 unavailable · 0 undeclared");
  const filter = (value: string) => fireEvent.change(element("status"), { target: { value } });
  filter("supported");
  expect(element("count")).toHaveTextContent("4 of 42");
  filter("managed_prerequisites");
  expect(element("count")).toHaveTextContent("3 of 42");
  expect(element("rows")).not.toHaveTextContent("Taomni Built-in");
  filter("local_inspection");
  expect(element("rows")).toHaveTextContent("Taomni Built-in");
  expect(element("count")).toHaveTextContent("1 of 42");
  filter("unverified");
  expect(element("count")).toHaveTextContent("38 of 42");
  change("tier3");
  key("Enter");
  expect(element("count")).toHaveTextContent("37 of 42");
  expect(element("rows")).not.toHaveTextContent("ACP v2 Preview");
  key("Escape");
  expect(element("count")).toHaveTextContent("38 of 42");
  key("Escape");
  expect(element("status")).toHaveValue("all");
  expect(element("count")).toHaveTextContent("42 of 42");
  filter("unsupported");
  absent("rows");
  act(() => setLocale("zh-CN"));
  filter("not_dispatchable");
  expect(element("status")).toHaveAccessibleName("按协议支持或执行状态筛选");
  expect(element("rows")).toHaveTextContent("协议未验证");
  expect(element("coverage")).toHaveTextContent("已列出 42/42 个已知预设");
  expect(queryCalls()).toEqual(["agent.catalog", "platform.probe"]);
});

it.each(["agent.catalog", "platform.probe"])("rejects an unrelated %s reply even from this generation", async (command) => {
  invoke.mockImplementation(async (name, args) => {
    const value = await invokeOrchestration(name, args);
    return args.request?.command === command ? { ...(value as object), requestId: "stale" } : value;
  });
  render(<FleetAgentCapabilities selected="Codex" />);
  fireEvent.click(element("check"));
  await screen.findByRole("alert");
  if (command === "agent.catalog") absent("rows");
  else expect(element("rows")).toHaveTextContent("Codex");
  expect(screen.queryByTestId("fleet-cline-check")).toBeNull();
});

it.each(["subscription", "vault", "hidden"])("discards a late catalog after a transient %s change", async (cause) => {
  let release!: () => void;
  const wait = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementationOnce(async (name, args) => {
    const result = await invokeOrchestration(name, args);
    await wait;
    return result;
  });
  render(<FleetAgentCapabilities selected="Codex" />);
  fireEvent.click(element("check"));
  expect(element("check")).toBeDisabled();
  act(() => {
    if (cause === "subscription") {
      const before = fleet.getState();
      fleet.setState({ subscriptionId: "new" });
      fleet.setState(before, true);
    } else if (cause === "vault") {
      const before = vault.getState();
      vault.setState({ transitionPending: true });
      vault.setState(before, true);
    } else {
      const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
      document.dispatchEvent(new Event("visibilitychange"));
      hidden.mockRestore();
      document.dispatchEvent(new Event("visibilitychange"));
    }
  });
  expect(element("check")).toBeEnabled();
  await act(async () => { release(); await wait; });
  absent("rows");
  expect(element("check")).toHaveAttribute("aria-expanded", "false");
  fireEvent.click(element("check"));
  await screen.findByTestId(tag("rows"));
  expect(queryCalls()).toHaveLength(4);
});

it("keeps the catalog unavailable without read access or a subscriber, and retries only on request", async () => {
  const original = fleet.getState();
  fleet.setState({ capabilities: [] });
  render(<FleetAgentCapabilities selected="Codex" />);
  expect(element("check")).toBeDisabled();
  fireEvent.click(element("check"));
  act(() => fleet.setState({ capabilities: ["run.tools"], subscriptionId: null }));
  expect(element("check")).toBeDisabled();
  fireEvent.click(element("check"));
  act(() => fleet.setState(original, true));
  expect(element("check")).toBeEnabled();
  expect(queryCalls()).toEqual([]);
  fireEvent.click(element("check"));
  await screen.findByRole("searchbox");
  expect(queryCalls()).toEqual(["agent.catalog", "platform.probe"]);
});
