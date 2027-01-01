import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { ptyPreset } from "../../../stubs/commands/orchestrationAccounts";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const control = (id: string) => screen.getByTestId("fleet-" + id);
const missing = (id: string) => expect(screen.queryByTestId("fleet-" + id)).toBeNull();
const click = (id: string) => fireEvent.click(control(id));
const change = (id: string, value: string) => fireEvent.change(control(id), { target: { value } });
const setFilter = (value: string) => change("catalog-status", value);
const setTier = (value: string) => change("catalog-tier", value);
const rows = () => control("catalog-rows");
const count = () => control("catalog-count");
const commandCalls = (name: string) => invoke.mock.calls.filter(([cmd, args]) => cmd === name || args?.request?.command === name);
const query = () => control("catalog-query");
const key = (key: string) => fireEvent.keyDown(query(), { key });
const search = (text: string) => { change("catalog-query", text); key("Enter"); };

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open(fixture = "pty-review") {
  window.history.replaceState({}, "", "/?fleetFixture=" + fixture);
  render(<AgentsPlatformView />);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  expect(fleet.getState().capabilities).toContain("run.tools");
  change("new-run-project", "example");
  change("new-run-objective", "Describe one public example");
  if (fixture.startsWith("pty-review")) change("new-run-agent", "pty:aider");
}

async function catalog() {
  click("catalog-check");
  await screen.findByTestId("fleet-catalog-status");
  expect(within(rows()).getAllByRole("listitem")).toHaveLength(42);
}

function noDispatch() {
  for (const cmd of ["run.create", "run.plan", "run.approve"]) expect(commandCalls(cmd)).toHaveLength(0);
}

it("exercises the 42-row catalog fixture through the actual lead menu and a keyboard-only search", async () => {
  await open("catalog-review");
  await catalog();
  expect(control("new-run-agent")).not.toHaveTextContent("Taomni Built-in");
  expect(control("catalog-coverage")).toHaveTextContent("3 managed · 1 local only · 38 unavailable");
  setFilter("plan");
  expect(count()).toHaveTextContent("3 of 42 agents");
  expect(rows()).toHaveTextContent("Claude Code");
  expect(rows()).toHaveTextContent("Requires managed isolation and credentials");
  expect(rows()).not.toHaveTextContent("Taomni Built-in");
  expect(rows()).not.toHaveTextContent("ACP v2 Preview");
  query().focus();
  search("Gemini");
  expect(count()).toHaveTextContent("1 of 42 agents");
  expect(rows()).toHaveTextContent("ACP · Gemini");
  search("pty");
  expect(count()).toHaveTextContent("No matching agents");
  missing("catalog-rows");
  key("Escape");
  expect(query()).toHaveFocus();
  expect(count()).toHaveTextContent("3 of 42 agents");
  key("Escape");
  expect(count()).toHaveTextContent("42 of 42 agents");
  setFilter("program");
  expect(count()).toHaveTextContent("No separate PTY programs are listed");
  missing("catalog-rows");
  setFilter("plan");
  key("Escape");
  key("Escape");
  expect(control("catalog-check")).toHaveFocus();
  expect(control("new-run-agent")).toHaveValue("Claude Code");
  expect(commandCalls("agent.catalog")).toHaveLength(1);
  expect(commandCalls("platform.probe")).toHaveLength(1);
  expect(commandCalls("orchestration_pty_review")).toHaveLength(0);
  noDispatch();
});

it("withdraws a selected terminal on replacement and requires an explicit new selection", async () => {
  await open();
  await catalog();
  setFilter("program");
  expect(rows()).toHaveTextContent("Selected PTY program · 1.0-demo");
  act(() => fleet.setState({ ptyPresets: [{ ...ptyPreset, version: "2.0-demo", peerRef: "b".repeat(64) }] }));
  expect(control("new-run-submit")).toBeDisabled();
  expect(rows()).not.toHaveTextContent("Selected PTY program");
  expect(rows()).toHaveTextContent("2.0-demo");
  expect(rows()).not.toHaveTextContent("b".repeat(64));
  setFilter("plan");
  expect(count()).toHaveTextContent("3 of 42 agents");
  expect(rows()).not.toHaveTextContent("Aider");
  change("new-run-agent", "Codex");
  expect(rows()).toHaveTextContent("Separate PTY program · 2.0-demo");
  change("new-run-agent", "pty:aider");
  expect(rows()).toHaveTextContent("Selected PTY program · 2.0-demo");
  expect(count()).toHaveTextContent("4 of 42 agents");
  expect(control("new-run-submit")).toBeEnabled();
  expect(commandCalls("orchestration_pty_review")).toHaveLength(0);
  noDispatch();
});

it("separates the configured terminal from an unsuccessful program check and shows an explicit retry", async () => {
  await open("pty-review&program=cliMismatch");
  await catalog();
  setFilter("plan");
  search("pty");
  expect(rows()).toHaveTextContent("Selected PTY program");
  click("pty-program-check");
  expect(await screen.findByTestId("fleet-pty-program-status")).toHaveTextContent("companion CLI");
  expect(control("new-run-submit")).toBeDisabled();
  missing("catalog-rows");
  setFilter("program");
  expect(rows()).toHaveTextContent("1.0-demo");
  expect(rows()).not.toHaveTextContent("Selected PTY program");
  window.history.replaceState({}, "", "/?fleetFixture=pty-review");
  click("pty-program-check");
  await screen.findByText(/Both files matched/);
  setFilter("plan");
  expect(rows()).toHaveTextContent("Selected PTY program");
  expect(rows()).toHaveTextContent("Protocol unverified");
  expect(rows()).toHaveTextContent("Not dispatchable");
  expect(commandCalls("orchestration_pty_review")).toHaveLength(2);
  noDispatch();
});

it("retains an ordinary refresh, reports empty plan permissions, and restores only effective choices", async () => {
  await open();
  await catalog();
  const { capabilities } = fleet.getState();
  setFilter("plan");
  query().focus();
  search("pty");
  act(() => fleet.setState({ capabilities: [...capabilities].reverse(), ptyPresets: [{ ...ptyPreset }] }));
  expect(query()).toHaveFocus();
  expect(query()).toHaveValue("pty");
  expect(rows()).toHaveTextContent("Selected PTY program");
  act(() => fleet.setState({ capabilities: ["run.tools"] }));
  missing("catalog-rows");
  expect(count()).toHaveTextContent("No presets available for a reviewed plan");
  act(() => setLocale("zh-CN"));
  expect(count()).toHaveTextContent("当前窗口没有可用于待批计划的预设");
  expect(control("catalog-status")).toHaveDisplayValue("待批计划可选的协调者");
  key("Escape");
  act(() => fleet.setState({ capabilities: [...capabilities, "local.inspect"] }));
  expect(count()).toHaveTextContent("已显示 4 个");
  expect(rows()).toHaveTextContent("Taomni Built-in");
  expect(rows()).not.toHaveTextContent("Aider");
  expect(control("new-run-submit")).toBeDisabled();
  change("new-run-agent", "Codex");
  expect(count()).toHaveTextContent("已显示 5 个");
  expect(rows()).toHaveTextContent("独立 PTY 程序");
  expect(count()).toHaveTextContent("启动前仍需核对环境并获得批准");
  expect(commandCalls("agent.catalog")).toHaveLength(1);
  noDispatch();
});

it.each(["other window", "empty vault"])("keeps declarations read-only in an %s", async (cause) => {
  await open();
  await catalog();
  act(() => {
    if (cause === "other window") fleet.setState({ windowLabel: "other" });
    else vault.setState({ state: "empty" });
  });
  missing("catalog");
  await catalog();
  expect(rows()).toHaveTextContent("Protocol supported");
  expect(rows().querySelector("[aria-current]")).toBeNull();
  setFilter("plan");
  expect(count()).toHaveTextContent("No presets available for a reviewed plan");
  missing("catalog-rows");
  setFilter("program");
  expect(count()).toHaveTextContent("No separate PTY programs are listed");
  missing("catalog-rows");
  expect(control("new-run-submit")).toBeDisabled();
  noDispatch();
});

it.each(["reading", "shown"])("invalidates the %s catalog across a transient tools revocation", async (stage) => {
  await open();
  let release!: () => void;
  const wait = new Promise<void>((resolve) => { release = resolve; });
  if (stage === "reading") {
    invoke.mockImplementationOnce(async (cmd, args) => {
      const result = await invokeOrchestration(cmd, args);
      await wait;
      return result;
    });
    click("catalog-check");
    expect(control("catalog-check")).toBeDisabled();
  } else await catalog();
  const { capabilities } = fleet.getState();
  act(() => {
    fleet.setState({ capabilities: capabilities.filter((v) => v !== "run.tools") });
    fleet.setState({ capabilities });
  });
  await act(async () => { release(); await wait; });
  missing("catalog");
  expect(control("catalog-check")).toHaveAttribute("aria-expanded", "false");
  await catalog();
  expect(commandCalls("agent.catalog")).toHaveLength(2);
  expect(commandCalls("platform.probe")).toHaveLength(2);
  noDispatch();
});

it("compares each preset tier with the current coordinator menu without claiming the host was verified", async () => {
  await open("catalog-review");
  await catalog();
  setTier("tier1");
  expect(count()).toHaveTextContent("Tier 1 · Listed 4 · Plan choices 3");
  expect(rows()).toHaveTextContent("Taomni Built-in");
  setFilter("plan");
  expect(count()).toHaveTextContent("3 of 42 agents");
  expect(rows()).not.toHaveTextContent("Taomni Built-in");
  setTier("tier2");
  expect(count()).toHaveTextContent("No plan choices in this tier");
  missing("catalog-rows");
  setFilter("all");
  expect(rows()).toHaveTextContent("ACP v2 Preview");
  expect(count()).toHaveTextContent("separate ACP v2 connection cannot enable this preview");
  setTier("tier3");
  expect(count()).toHaveTextContent("Tier 3 · Listed 37 · Plan choices 0");
  setFilter("program");
  expect(count()).toHaveTextContent("No separate PTY programs are listed");
  expect(control("new-run-agent")).toHaveValue("Claude Code");
  expect(commandCalls("agent.catalog")).toHaveLength(1);
  expect(commandCalls("platform.probe")).toHaveLength(1);
  expect(commandCalls("orchestration_pty_review")).toHaveLength(0);
  noDispatch();
});

it("tracks a separate terminal without changing its tier when file checks fail, recover or lose planning access", async () => {
  await open("pty-review&program=cliMismatch");
  await catalog();
  setTier("tier1");
  setFilter("program");
  expect(count()).toHaveTextContent("Separate PTY programs are listed under Tier 3");
  missing("catalog-rows");
  setTier("tier3");
  setFilter("plan");
  expect(count()).toHaveTextContent("Only separately configured PTY programs can appear as plan choices");
  expect(count()).toHaveTextContent("Tier 3 · Listed 37 · Plan choices 1");
  expect(rows()).toHaveTextContent("Protocol unverified");
  expect(commandCalls("orchestration_pty_review")).toHaveLength(0);
  click("pty-program-check");
  await screen.findByTestId("fleet-pty-program-status");
  expect(count()).toHaveTextContent("Tier 3 · Listed 37 · Plan choices 0");
  expect(count()).toHaveTextContent("No plan choices in this tier");
  missing("catalog-rows");
  window.history.replaceState({}, "", "/?fleetFixture=pty-review");
  click("pty-program-check");
  await screen.findByText(/Both files matched/);
  expect(count()).toHaveTextContent("Tier 3 · Listed 37 · Plan choices 1");
  expect(rows()).toHaveTextContent("Protocol unverified");
  expect(rows()).toHaveTextContent("Not dispatchable");
  query().focus();
  search("Aider");
  const { capabilities } = fleet.getState();
  act(() => fleet.setState({ capabilities: [...capabilities].reverse(), ptyPresets: [{ ...ptyPreset }] }));
  expect(query()).toHaveFocus();
  expect(control("catalog-tier")).toHaveValue("tier3");
  expect(rows()).toHaveTextContent("Aider");
  act(() => fleet.setState({ capabilities: ["run.tools"] }));
  expect(count()).toHaveTextContent("Tier 3 · Listed 37 · Plan choices 0");
  expect(count()).toHaveTextContent("No presets available for a reviewed plan");
  act(() => fleet.setState({ capabilities }));
  expect(count()).toHaveTextContent("Tier 3 · Listed 37 · Plan choices 0");
  expect(control("new-run-submit")).toBeDisabled();
  change("new-run-agent", "Codex");
  expect(count()).toHaveTextContent("Tier 3 · Listed 37 · Plan choices 1");
  expect(rows()).toHaveTextContent("Separate PTY program");
  expect(commandCalls("orchestration_pty_review")).toHaveLength(2);
  noDispatch();
});
